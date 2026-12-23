//! SymfoNavi Navigator API（`SymNaviA.dll`）を呼ぶ側（前の `backend/navigator_api.py`・§9.810）。
//!
//! 呼ぶ順番: `NaviOpenSession` → （追加のデータソースへ接続） → `NaviOpenCatalog` → `NaviExecuteCatalog` →
//! `NaviSaveData` → `NaviCloseCatalog` → `NaviCloseSession`。**抽出1件ごとに別のプロセスで使う**（`rne_extract::worker`）——
//! セッションはプロセスの中で1つで、応答が返らないまま止まることもあるため。
//!
//! 本物は Windows にしか無い。Linux でも同じ置き場所の部品を読むのは、試験の代役（`examples/fake_navi.rs`）で
//! 呼ぶ順番と渡す値を最後まで通すため。

use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};

/// Windows の `long`（64bit でも 32bit 幅）。
type Long = i32;
const OK: Long = 0;
const DOWNLOAD_NOW: Long = 0;
const CSV: Long = 1;
const NON_REPEAT: Long = 8;
const DBMS_ANYDB: Long = 8;
const DLL: &str = "SymNaviA.dll";
/// 配られる形のフォルダ名（この順に試す）。
const FOLDERS: [&str; 4] = ["debugdllVC14", "debugdllVC14x64", "dllVC14", "dllVC14x64"];

fn error_name(rc: Long) -> &'static str {
    match rc {
        3 => "NAVI_ERROR_SYMFOWARE",
        4 => "NAVI_ERROR_ORACLE",
        5 => "NAVI_ERROR_SERVERENV",
        6 => "NAVI_ERROR_LOGON",
        7 => "NAVI_ERROR_CONNECT",
        8 => "NAVI_ERROR_SERVER",
        9 => "NAVI_ERROR_SESSION",
        10 => "NAVI_ERROR_OPEN",
        11 => "NAVI_ERROR_CATALOG",
        12 => "NAVI_ERROR_EXECMD",
        13 => "NAVI_ERROR_EXECUTE",
        14 => "NAVI_ERROR_DOWNLOAD",
        15 => "NAVI_ERROR_READ",
        16 => "NAVI_ERROR_SAVEDATA",
        31 => "NAVI_ERROR_SAVE",
        32 => "NAVI_ERROR_FILENOTFOUND",
        33 => "NAVI_ERROR_BADPATH",
        34 => "NAVI_ERROR_ACCESSDENIED",
        35 => "NAVI_ERROR_DISKFULL",
        36 => "NAVI_ERROR_SHARINGVIOLATION",
        _ => "NAVI_ERROR_UNKNOWN",
    }
}

// ---------------------------------------------------------------- どの DLL を読むか
/// 実行ファイルのビット幅（PE の見出しから）。読めなければ None。
fn pe_bits(path: &Path) -> Option<u32> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let mut two = [0u8; 2];
    f.read_exact(&mut two).ok()?;
    if &two != b"MZ" {
        return None;
    }
    let mut four = [0u8; 4];
    f.seek(SeekFrom::Start(0x3c)).ok()?;
    f.read_exact(&mut four).ok()?;
    f.seek(SeekFrom::Start(u64::from(u32::from_le_bytes(four)))).ok()?;
    f.read_exact(&mut four).ok()?;
    if &four != b"PE\0\0" {
        return None;
    }
    f.read_exact(&mut two).ok()?;
    match u16::from_le_bytes(two) {
        0x14c => Some(32),
        0x8664 | 0xaa64 => Some(64),
        _ => None,
    }
}

/// `dllVC14`・`debugdllVC17x64` の形の名前か。
fn is_deploy_folder(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    let Some(rest) = n.strip_prefix("debugdllvc").or_else(|| n.strip_prefix("dllvc")) else { return false };
    let digits = rest.strip_suffix("x64").unwrap_or(rest);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// 1つの置き場の候補（決まった名前が先、次に同じ形の名前のフォルダ）。
fn under(root: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = FOLDERS.iter().map(|n| root.join(n).join(DLL)).collect();
    for e in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let p = e.path().join(DLL);
        if is_deploy_folder(&e.file_name().to_string_lossy()) && e.path().is_dir() && !out.iter().any(|o| same(o, &p)) {
            out.push(p);
        }
    }
    out
}

fn same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// 試す順。`C:\NAVIAP` に使える（ビット幅の合う）物があれば、アプリの中の物には触れない。
fn candidates(local: &Path, base: &Path) -> Vec<PathBuf> {
    let bits = usize::BITS;
    let (usable, other): (Vec<PathBuf>, Vec<PathBuf>) = under(local).into_iter().partition(|p| p.is_file() && pe_bits(p) == Some(bits));
    if !usable.is_empty() {
        return usable.into_iter().chain(other).collect();
    }
    other.into_iter().chain(under(&base.join("config").join("rne_extract").join("NAVIAP"))).chain([PathBuf::from(DLL)]).collect()
}

// ---------------------------------------------------------------- OS の部品を読む・呼ぶ
#[cfg(windows)]
mod os {
    use super::{c_void, CStr, Path};
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{BOOL, PCSTR, PCWSTR};
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Globalization::{
        GetACP, MultiByteToWideChar, WideCharToMultiByte, CP_ACP, CP_UTF8, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, WC_NO_BEST_FIT_CHARS,
    };
    use windows::Win32::System::LibraryLoader::{
        AddDllDirectory, GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
    };

    pub struct Lib(HMODULE);

    fn wide(p: &Path) -> Vec<u16> {
        p.as_os_str().encode_wide().chain([0]).collect()
    }

    /// 隣の部品（同じフォルダの DLL）も引けるようにして読む。名前だけなら OS の決まった場所から。
    pub fn load(p: &Path) -> Result<Lib, String> {
        let mut flags = LOAD_LIBRARY_SEARCH_DEFAULT_DIRS;
        if p.is_absolute() {
            flags |= LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR;
            if let Some(dir) = p.parent().filter(|d| d.is_dir()) {
                unsafe { AddDllDirectory(PCWSTR(wide(dir).as_ptr())) };
            }
        }
        unsafe { LoadLibraryExW(PCWSTR(wide(p).as_ptr()), None, flags) }.map(Lib).map_err(|e| e.message().trim().to_string())
    }

    impl Lib {
        pub fn find(&self, name: &CStr) -> Option<*const c_void> {
            unsafe { GetProcAddress(self.0, PCSTR(name.as_ptr().cast())) }.map(|f| f as *const c_void)
        }
    }

    /// この PC の「ANSI」の字へ。表せない字があれば断る（別の字に化けたまま送らない）。
    pub fn ansi(s: &str) -> Option<Vec<u8>> {
        if s.is_empty() || unsafe { GetACP() } == CP_UTF8 {
            return Some(s.as_bytes().to_vec());
        }
        let w: Vec<u16> = s.encode_utf16().collect();
        let mut out = vec![0u8; w.len() * 4];
        let mut lost = BOOL(0);
        let n = unsafe { WideCharToMultiByte(CP_ACP, WC_NO_BEST_FIT_CHARS, &w, Some(&mut out), PCSTR::null(), Some(&mut lost)) };
        out.truncate(usize::try_from(n).ok()?);
        (n > 0 && !lost.as_bool()).then_some(out)
    }

    pub fn from_ansi(b: &[u8]) -> String {
        if b.is_empty() {
            return String::new();
        }
        let mut w = vec![0u16; b.len() * 2];
        let n = unsafe { MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut w)) };
        String::from_utf16_lossy(&w[..usize::try_from(n).unwrap_or(0)])
    }
}

#[cfg(not(windows))]
mod os {
    use super::{c_char, c_void, CStr, CString, Path};

    extern "C" {
        fn dlopen(name: *const c_char, flags: i32) -> *mut c_void;
        fn dlsym(lib: *mut c_void, name: *const c_char) -> *mut c_void;
        fn dlerror() -> *const c_char;
    }

    pub struct Lib(*mut c_void);

    pub fn load(p: &Path) -> Result<Lib, String> {
        let name = CString::new(p.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        let h = unsafe { dlopen(name.as_ptr(), 2) };
        if h.is_null() {
            let e = unsafe { dlerror() };
            return Err(if e.is_null() {
                String::from("読めません")
            } else {
                unsafe { CStr::from_ptr(e) }.to_string_lossy().into_owned()
            });
        }
        Ok(Lib(h))
    }

    impl Lib {
        pub fn find(&self, name: &CStr) -> Option<*const c_void> {
            let f = unsafe { dlsym(self.0, name.as_ptr()) };
            (!f.is_null()).then_some(f.cast_const())
        }
    }

    pub fn ansi(s: &str) -> Option<Vec<u8>> {
        Some(s.as_bytes().to_vec())
    }

    pub fn from_ansi(b: &[u8]) -> String {
        String::from_utf8_lossy(b).into_owned()
    }
}

fn ansi(s: &str) -> Result<CString, String> {
    let b = os::ansi(s).ok_or_else(|| format!("この PC の文字コードで表せない字があります: {s}"))?;
    CString::new(b).map_err(|_| "途中に区切り（NUL）のある字は渡せません".to_string())
}

type S = *const c_char;
type P = *mut Long;

/// 使う関数の一覧（名前・引数・返り値）。足りなければ名前を言って断る。
macro_rules! api {
    ($($field:ident = $name:literal : fn($($a:ty),*) $(-> $r:ty)?;)*) => {
        struct Funcs { $($field: unsafe extern "system" fn($($a),*) $(-> $r)?,)* }
        impl Funcs {
            fn bind(lib: &os::Lib) -> Result<Funcs, String> {
                Ok(Funcs { $($field: {
                    let f = lib.find($name).ok_or_else(|| format!("{DLL} に {} がありません", $name.to_string_lossy()))?;
                    // 形は Navigator API の公開の説明のとおり（前の Python も同じ形で呼んでいた）
                    unsafe { std::mem::transmute::<*const c_void, unsafe extern "system" fn($($a),*) $(-> $r)?>(f) }
                },)* })
            }
        }
    };
}

api! {
    open_session = c"NaviOpenSession": fn(P, S, S, S);
    close_session = c"NaviCloseSession": fn();
    is_opened = c"NaviIsSessionOpened": fn() -> Long;
    open_catalog = c"NaviOpenCatalog": fn(P, S) -> Long;
    close_catalog = c"NaviCloseCatalog": fn(Long);
    execute = c"NaviExecuteCatalog": fn(Long, P, P, Long, Long);
    save_data = c"NaviSaveData": fn(Long, P, S, Long, Long);
    field_number = c"NaviGetFieldNumber": fn(Long, P, P);
    record_number = c"NaviGetRecordNumber": fn(Long, P, P);
    error_code = c"NaviGetErrorCode": fn(P);
    error_message = c"NaviGetErrorMessage": fn(P, *mut S);
    connect_oracle = c"NaviConnectOracle": fn(P, S, S);
    connect_sqlserver = c"NaviConnectSQLServer": fn(P, S, S);
    connect_rda = c"NaviConnectRDA": fn(P, S, S, S);
    connect_dbms = c"NaviConnectBaseDBMS": fn(P, Long, S, S, S);
}

/// 追加のデータソース1件（`symnavim.conf` の `[ApiOracle]` など）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Profile {
    pub section: String,
    pub kind: &'static str,
    pub user: String,
    pub password: String,
    pub server: String,
    pub option: String,
    pub resource: String,
    pub resource_kind: String,
}

pub struct Navigator {
    lib: os::Lib,
    f: Funcs,
    opened: bool,
    catalog: Long,
}

impl Navigator {
    /// 使える DLL を探して読む。`base` はアプリの根（中の `config/rne_extract/NAVIAP` も候補）。
    pub fn load(base: &Path) -> Result<Navigator, String> {
        let mut errors = vec![];
        for p in candidates(Path::new(r"C:\NAVIAP"), base) {
            if let Some(b) = pe_bits(&p).filter(|b| *b != usize::BITS) {
                errors.push(format!("{}: DLL={b}bit / アプリ={}bit のため対象外", p.display(), usize::BITS));
                continue;
            }
            match os::load(&p) {
                Ok(lib) => {
                    let f = Funcs::bind(&lib)?;
                    return Ok(Navigator { lib, f, opened: false, catalog: 0 });
                }
                Err(e) => errors.push(format!("{}: {e}", p.display())),
            }
        }
        Err(format!("SymNaviA.dllを読み込めません。config/rne_extract/NAVIAP配下のDLL配置を確認してください。{}", errors.join(" | ")))
    }

    /// 結果の番号を確かめる。失敗なら Navigator の側の言い分（番号・名前・文）を添える。
    fn check(&self, op: &str, rc: Long, detail: &str) -> Result<(), String> {
        if rc == OK {
            return Ok(());
        }
        // 公式の見本と同じく、細かい番号より先にサーバーの文を引く
        let (mut message_rc, mut ptr, mut code) = (0, std::ptr::null(), 0);
        unsafe { (self.f.error_message)(&mut message_rc, &mut ptr) };
        let message =
            if ptr.is_null() { String::new() } else { os::from_ansi(unsafe { CStr::from_ptr(ptr) }.to_bytes()).trim().to_string() };
        unsafe { (self.f.error_code)(&mut code) };
        let shown = if code == 0 { rc } else { code };
        let message = if message.is_empty() { "(なし)" } else { &message };
        Err(format!(
            "{op}失敗 rc=0x{shown:X} name={} api_rc=0x{rc:X} detail_code=0x{code:X} detail_name={} server_message_rc=0x{message_rc:X} server_message={message} {detail}",
            error_name(shown),
            error_name(code)
        )
        .trim()
        .to_string())
    }

    pub fn open_session(&mut self, user: &str, password: &str, server: &str) -> Result<(), String> {
        let (u, p, s) = (ansi(user)?, ansi(password)?, ansi(server)?);
        let mut rc = 0;
        unsafe { (self.f.open_session)(&mut rc, u.as_ptr(), p.as_ptr(), s.as_ptr()) };
        self.check("NaviOpenSession", rc, "")?;
        let state = unsafe { (self.f.is_opened)() };
        if state != 1 {
            return Err(format!("NaviIsSessionOpened失敗 rc=0x{state:X} name={} NaviOpenSession後もセッション未接続", error_name(state)));
        }
        self.opened = true;
        Ok(())
    }

    pub fn connect(&self, x: &Profile) -> Result<(), String> {
        let (user, password, server) = (ansi(&x.user)?, ansi(&x.password)?, ansi(&x.server)?);
        let (option, resource) = (ansi(&x.option)?, ansi(&x.resource)?);
        let (u, p) = (user.as_ptr(), password.as_ptr());
        let mut rc = 0;
        // この2つは古い DLL に無いことがあるので、使うときに探す
        let extra = |name: &CStr| self.lib.find(name).ok_or_else(|| format!("このDLLは{}を公開していません", name.to_string_lossy()));
        match x.kind {
            "oracle" => unsafe { (self.f.connect_oracle)(&mut rc, u, p) },
            "sqlserver" => unsafe { (self.f.connect_sqlserver)(&mut rc, u, p) },
            "rda" => unsafe { (self.f.connect_rda)(&mut rc, u, p, server.as_ptr()) },
            "postgres" => unsafe { (self.f.connect_dbms)(&mut rc, DBMS_ANYDB, u, p, option.as_ptr()) },
            "resource" => {
                let kind = crate::pyish::py_int_str(if x.resource_kind.is_empty() { "0" } else { &x.resource_kind })
                    .and_then(|n| Long::try_from(n).ok())
                    .ok_or_else(|| format!("resource_kind は数で書いてください: {}", x.resource_kind))?;
                let f = extra(c"NaviConnectResource")?;
                type F = unsafe extern "system" fn(P, S, Long, S, S, S);
                unsafe { std::mem::transmute::<*const c_void, F>(f)(&mut rc, resource.as_ptr(), kind, u, p, option.as_ptr()) }
            }
            _ => {
                let f = extra(c"NaviConnectResourceNoAuth")?;
                unsafe { std::mem::transmute::<*const c_void, unsafe extern "system" fn(P)>(f)(&mut rc) }
            }
        }
        self.check(&format!("NaviConnect{}", x.kind), rc, &format!("kind={} server={} resource={}", x.kind, x.server, x.resource))
    }

    /// 定義（RNE）を開く。**必ず在る物の絶対の道を渡す**（名前だけだと作業フォルダしだいで別の物を開く）。
    pub fn open_catalog(&mut self, path: &Path) -> Result<(), String> {
        let shown = path.to_string_lossy().into_owned();
        let name = ansi(&shown)?;
        let mut rc = 0;
        let h = unsafe { (self.f.open_catalog)(&mut rc, name.as_ptr()) };
        self.check("NaviOpenCatalog", rc, &shown)?;
        self.catalog = h;
        Ok(())
    }

    pub fn execute(&self) -> Result<(), String> {
        let (mut rc, mut number) = (0, 0);
        unsafe { (self.f.execute)(self.catalog, &mut rc, &mut number, DOWNLOAD_NOW, 0) };
        self.check("NaviExecuteCatalog", rc, "")
    }

    /// 答えの（行数, 列数）。
    pub fn dimensions(&self) -> Result<(usize, usize), String> {
        let ask = |op: &str, f: unsafe extern "system" fn(Long, P, P)| -> Result<usize, String> {
            let (mut rc, mut n) = (0, 0);
            unsafe { f(self.catalog, &mut rc, &mut n) };
            self.check(op, rc, "")?;
            usize::try_from(n).map_err(|_| format!("{op}: 数が負です（{n}）"))
        };
        Ok((ask("NaviGetRecordNumber", self.f.record_number)?, ask("NaviGetFieldNumber", self.f.field_number)?))
    }

    pub fn save_csv(&self, path: &Path) -> Result<(), String> {
        let shown = path.to_string_lossy().into_owned();
        let name = ansi(&shown)?;
        let mut rc = 0;
        unsafe { (self.f.save_data)(self.catalog, &mut rc, name.as_ptr(), CSV, NON_REPEAT) };
        self.check("NaviSaveData", rc, &shown)
    }

    pub fn close_catalog(&mut self) {
        if self.catalog != 0 {
            unsafe { (self.f.close_catalog)(self.catalog) };
            self.catalog = 0;
        }
    }
}

impl Drop for Navigator {
    fn drop(&mut self) {
        self.close_catalog();
        if self.opened {
            unsafe { (self.f.close_session)() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn ansi_text_round_trips_or_is_refused() {
        assert_eq!(os::ansi(r"C:\a b\x.RNE").unwrap(), br"C:\a b\x.RNE");
        assert_eq!(os::from_ansi(b"abc"), "abc");
        // 表せる字だけを送る（化けた字で別のファイルを開かない）。UTF-8 を「ANSI」にした PC ではそのまま通る
        for s in ["日本", "\u{1F600}"] {
            if let Some(b) = os::ansi(s) {
                assert_eq!(os::from_ansi(&b), s);
            }
        }
    }

    #[test]
    fn folder_names() {
        for (n, want) in [("dllVC14", true), ("DEBUGDLLVC17X64", true), ("dllVC", false), ("dllVC14x32", false), ("xdllVC14", false)] {
            assert_eq!(is_deploy_folder(n), want, "{n}");
        }
    }

    #[test]
    fn local_dll_wins_only_when_bits_match() {
        let d = std::env::temp_dir().join(format!("wl-navi-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let pe = |machine: u16| {
            let mut b = b"MZ".to_vec();
            b.resize(0x3c, 0);
            b.extend(0x40u32.to_le_bytes());
            b.extend(b"PE\0\0");
            b.extend(machine.to_le_bytes());
            b
        };
        let put = |p: PathBuf, m: u16| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, pe(m)).unwrap();
            p
        };
        let (local, base) = (d.join("NAVIAP"), d.join("app"));
        put(local.join("dllVC14").join(DLL), 0x14c);
        let first = candidates(&local, &base);
        assert!(first.iter().any(|p| p.starts_with(&base)), "使える物が無ければアプリの中も候補にする");
        assert_eq!(first.last().unwrap(), Path::new(DLL));
        let good = put(local.join("dllVC17x64").join(DLL), 0x8664);
        let c = candidates(&local, &base);
        assert_eq!(c[0], good, "合う物を先に試す");
        assert!(!c.iter().any(|p| p.starts_with(&base)), "合う物があればアプリの中の物には触れない");
        let _ = std::fs::remove_dir_all(&d);
    }
}
