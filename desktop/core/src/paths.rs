//! 置き場の答え（`backend/paths.py` の写し・§9.647）。Python が正（試験表 `tests/fixtures/parity/paths.json`）。
//!
//! 写したのは**純粋に決まる答え**だけ: `config/local.json` の読み方・環境変数の展開・マスタ／DB の置き場・ログと実行時の置き場。
//! 環境変数は引数の関数で受ける（試験が環境を書き換えずに済む）。窓や HTTP の入口が使うときは `std_env`。
//! 作り直せるファイルの置き場（`work_dir`・ネットワーク／クラウド同期の検出）は Windows の API を使うので P3 で移す。
//!
//! 写し方で変えなかった所（Python と同じ）:
//!   * 設定は「その PC の `local.json` → 共有から渡された `install.json` → 既定」の順（`setting`）。
//!   * 読めなかった理由は黙らず返す（`Config::error`）。**文言は Python の例外の字ではなく serde_json の字**（試験は有無だけ見る）。
//!
//! 分からないこと（試験で確かめられていない）: Windows の `os.path.expandvars` だけが扱う `%%`・`$$` の書き方、
//! `~ユーザー名` の展開（Windows の Python は ホームの最後の階層を置き換える）。どちらも設定に書く物ではないので写していない。

use crate::{env, pyish};
use serde_json::{Map, Value};
use std::path::{Component, Path, PathBuf};

pub const SEED_FILE: &str = "install.json";
pub const SEED_KEYS: [&str; 2] = ["master_db_path", "master_share_mode"];
/// 共有のマスタの既定の置き場（利用者の指定・更新の置き場の既定と同じ共有の下）。
pub const DEFAULT_MASTER_PATH: &str = r"\\nlmsrvngy03\工場内共有\検査データ\Masters\master.sqlite3";
pub const DB_FILE_SUFFIXES: [&str; 3] = [".sqlite3", ".db", ".sqlite"];

/// 環境変数の引き方。
pub type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

pub fn std_env(k: &str) -> Option<String> {
    std::env::var(k).ok()
}

// ---------------------------------------------------------------- 環境変数の展開
fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// 設定に書かれた文字列 → 実際のパス文字列（`%VAR%`・`$VAR`・`${VAR}`・先頭の `~`）。
/// **未定義の変数はそのまま残す**（打ち間違えた変数名が「フォルダ名の一部が抜けたパス」に化けないように）。
pub fn expand_path(raw: &str, env: Env) -> String {
    if raw.is_empty() {
        return String::new();
    }
    // 1) %VAR%（名前は先頭が英字か _、あとは英数字か _）
    let cs: Vec<char> = raw.chars().collect();
    let mut a = String::new();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == '%' && i + 1 < cs.len() && (cs[i + 1].is_ascii_alphabetic() || cs[i + 1] == '_') {
            let mut j = i + 1;
            while j < cs.len() && is_word(cs[j]) {
                j += 1;
            }
            if j < cs.len() && cs[j] == '%' {
                let name: String = cs[i + 1..j].iter().collect();
                match env(&name) {
                    Some(v) => a.push_str(&v),
                    None => a.extend(&cs[i..=j]),
                }
                i = j + 1;
                continue;
            }
        }
        a.push(cs[i]);
        i += 1;
    }
    // 2) $VAR・${VAR}（POSIX の `os.path.expandvars`）
    let cs: Vec<char> = a.chars().collect();
    let mut b = String::new();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == '$' && i + 1 < cs.len() {
            if cs[i + 1] == '{' {
                if let Some(rel) = cs[i + 2..].iter().position(|&c| c == '}') {
                    let name: String = cs[i + 2..i + 2 + rel].iter().collect();
                    match env(&name) {
                        Some(v) => b.push_str(&v),
                        None => b.extend(&cs[i..i + 3 + rel]),
                    }
                    i += 3 + rel;
                    continue;
                }
            } else if cs[i + 1].is_ascii_alphanumeric() || cs[i + 1] == '_' {
                let mut j = i + 1;
                while j < cs.len() && is_word(cs[j]) {
                    j += 1;
                }
                let name: String = cs[i + 1..j].iter().collect();
                match env(&name) {
                    Some(v) => b.push_str(&v),
                    None => b.extend(&cs[i..j]),
                }
                i = j;
                continue;
            }
        }
        b.push(cs[i]);
        i += 1;
    }
    // 3) 先頭の ~（`~` だけ・`~/…`・`~\…`。`~名前` は写していない）。POSIX の `expanduser` と同じく末尾の `/` は畳み、空なら `/`
    if b == "~" || b.starts_with("~/") || (cfg!(windows) && b.starts_with("~\\")) {
        if let Some(home) = env("HOME").or_else(|| env("USERPROFILE")) {
            let out = format!("{}{}", home.trim_end_matches('/'), &b[1..]);
            return if out.is_empty() { "/".to_string() } else { out };
        }
    }
    b
}

// ---------------------------------------------------------------- config/local.json
/// `config/local.json`。読めなかったときは空の設定と理由（**「無い」と「読めない」は別のこと**）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Config {
    pub values: Map<String, Value>,
    pub error: Option<String>,
}

/// UTF-8（BOM があってもなくても）→ CP932 の順に読む。どちらでも読めなければ `None`。
pub fn decode_config(raw: &[u8]) -> Option<String> {
    if let Ok(s) = std::str::from_utf8(raw) {
        return Some(s.strip_prefix('\u{feff}').unwrap_or(s).to_string());
    }
    let (s, _, bad) = encoding_rs::SHIFT_JIS.decode(raw);
    (!bad).then(|| s.into_owned())
}

/// デモモードの印（`<ローカル領域>/runtime/demo.json`・書き手は [`set_demo`] だけ・§9.736）。
pub fn demo_flag_path() -> PathBuf {
    env::local_root().join("runtime").join("demo.json")
}

/// デモの置き場の根（マスタ・仮の元データ・共有の予定の複製が全部この中）。
pub fn demo_root() -> PathBuf {
    env::local_root().join("demo")
}

/// 印を書く（デモの入切）。効くのは開き直したとき（動いている間は変えない）。
pub fn set_demo(on: bool) -> std::io::Result<()> {
    let path = demo_flag_path();
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::json!({"on": on}).to_string())?;
    crate::atomic_io::replace(&tmp, &path, 1.0).map(drop)
}

/// 印と今の動作がずれているか（開き直すと入る／抜ける）。
pub fn demo_pending() -> bool {
    read_demo_flag() != demo_active()
}

/// 端末の控え（`terminal/terminal.sqlite3`）を置く根。**デモ中はデモの置き場の中**（デモで作った測定の記録・設定が、
/// 通常へ戻ったあとの実運用の控えへ混ざらない・§9.765）。通常は`local_root`そのもの。
pub fn terminal_root() -> PathBuf {
    if demo_active() {
        demo_root()
    } else {
        env::local_root()
    }
}

/// この端末がデモモードか。印が読めない・壊れているときは通常の運用（共有を指さない側へは倒さない＝通常のまま）。
pub fn demo_active() -> bool {
    // 起動した時点の印で決まる（Python と同じ・動いている間に切り替えると両者がずれる）。試験は毎回読む。
    #[cfg(not(test))]
    {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(read_demo_flag)
    }
    #[cfg(test)]
    read_demo_flag()
}

fn read_demo_flag() -> bool {
    std::fs::read(demo_flag_path()).map(|b| parse_demo_flag(&b)).unwrap_or(false)
}

/// 印の中身（`{"on":true}`）。読めない・形が違うは通常の運用。
pub fn parse_demo_flag(raw: &[u8]) -> bool {
    serde_json::from_slice::<Value>(raw).ok().and_then(|v| v.get("on").and_then(Value::as_bool)).unwrap_or(false)
}

/// デモ中の起動の設定（Python の`demo_config()`と同じ3つ）。この PC の`local.json`も共有から渡された設定も見ない。
pub fn demo_config() -> Map<String, Value> {
    let root = demo_root().join("db");
    let s = |p: PathBuf| Value::String(p.to_string_lossy().into_owned());
    let mut m = Map::new();
    m.insert("db_dir".into(), s(root.clone()));
    m.insert("master_db_path".into(), s(root.join("master.sqlite3")));
    m.insert("records_db_path".into(), s(root));
    m
}

pub fn load_local_config(root: &Path) -> Config {
    if demo_active() {
        return Config { values: demo_config(), error: None };
    }
    let path = root.join("config").join("local.json");
    if !path.exists() {
        return Config::default();
    }
    let fail = |m: String| Config { values: Map::new(), error: Some(m) };
    let raw = match std::fs::read(&path) {
        Ok(r) => r,
        Err(e) => return fail(format!("{} を開けませんでした（{e}）。", path.display())),
    };
    let Some(text) = decode_config(&raw) else {
        return fail(format!("{} の文字コードを判別できませんでした。UTF-8 で保存し直してください。", path.display()));
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(m)) => Config { values: m, error: None },
        Ok(_) => fail(format!("{} は {{ }} で囲んだ設定の並びである必要があります。", path.display())),
        Err(e) => fail(format!(
            "{} の書き方に誤りがあります（{e}）。カンマの打ち過ぎ・引用符の閉じ忘れ・`\\` の重ね忘れがよくある原因です。直すまで、このファイルに書いた設定は1つも効きません。",
            path.display()
        )),
    }
}

/// 窓が写した「共有の置き場から渡す設定」。写しが無い（共有の置き場から入れた PC ではない）・読めなければ `None`。
pub fn seed_config(root: &Path) -> Option<Map<String, Value>> {
    if demo_active() {
        return None;
    }
    let path = root.join("config").join(SEED_FILE);
    if !path.is_file() {
        return None;
    }
    let raw = std::fs::read(&path).ok()?;
    let text = std::str::from_utf8(&raw).ok()?;
    match serde_json::from_str::<Value>(text.strip_prefix('\u{feff}').unwrap_or(text)).ok()? {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

/// 値の出どころ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Local,
    Seed,
    Default,
    None,
}

impl Source {
    pub fn word(self) -> &'static str {
        match self {
            Source::Local => "local",
            Source::Seed => "seed",
            Source::Default => "default",
            Source::None => "",
        }
    }
}

/// 起動の設定1つ → (書いた値, 出どころ)。**答えはここ1か所**。その PC で決めた値が先、無ければ共有の置き場から渡された値。
/// 共有から入れた PC でどちらも無ければ、マスタの置き場は既定の共有の場所。
pub fn setting(root: &Path, key: &str) -> (Option<String>, Source) {
    let cfg = load_local_config(root);
    if let Some(v) = cfg.values.get(key).filter(|v| pyish::truthy(v)) {
        return (Some(pyish::py_str(v)), Source::Local);
    }
    if !SEED_KEYS.contains(&key) {
        return (None, Source::None);
    }
    let Some(seed) = seed_config(root) else { return (None, Source::None) };
    if let Some(v) = seed.get(key).filter(|v| !pyish::py_str_or_empty(v).trim().is_empty()) {
        return (Some(pyish::py_str(v).trim().to_string()), Source::Seed);
    }
    if key == "master_db_path" {
        return (Some(DEFAULT_MASTER_PATH.to_string()), Source::Default);
    }
    (None, Source::None)
}

/// 区切りの重なり・`.` の階層を畳む（Python の `Path(text)` が文字列に戻るときと同じ）。空は `.`。
pub(crate) fn normal(text: &str) -> PathBuf {
    let p: PathBuf = Path::new(text).components().filter(|c| *c != Component::CurDir).collect();
    if p.as_os_str().is_empty() {
        return PathBuf::from(".");
    }
    // POSIX の Python（`PurePosixPath`）は、ちょうど2つの先頭の `/` だけ残す（3つ以上は1つ）。Windows は UNC として畳まれる
    #[cfg(not(windows))]
    if text.starts_with("//") && !text.starts_with("///") {
        return PathBuf::from(format!("/{}", p.to_string_lossy()));
    }
    p
}

/// `Path(基準) / 名前`。基準が `.` だけなら名前だけ（Python の `Path('.') / 'x'` は `x`）。
pub(crate) fn join(base: &Path, name: &str) -> PathBuf {
    if base == Path::new(".") {
        PathBuf::from(name)
    } else {
        base.join(name)
    }
}

/// `config/local.json` でのパス上書き値（`db_dir`／`master_db_path`／`records_db_path`）。未設定は `None`。環境変数は展開して返す。
pub fn configured_path(root: &Path, key: &str, env: Env) -> Option<PathBuf> {
    let (value, _) = setting(root, key);
    let text = expand_path(&value?, env);
    (!text.is_empty()).then(|| normal(&text))
}

pub fn db_dir(root: &Path, env: Env) -> PathBuf {
    configured_path(root, "db_dir", env).unwrap_or_else(|| root.join("db"))
}

/// 設定値 → 実際の DB ファイル。**フォルダを書いてもよい**。判定は綴りだけ（共有越しの `is_dir()` を避ける）。
pub fn resolve_db_file(raw: &str, filename: &str) -> Option<PathBuf> {
    let text = raw.trim().trim_end_matches(['\\', '/']);
    if text.is_empty() {
        return None;
    }
    let p = normal(text);
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase()));
    Some(if ext.is_some_and(|e| DB_FILE_SUFFIXES.contains(&e.as_str())) { p } else { join(&p, filename) })
}

/// `db/` 導入より前の置き場とファイル名からの引き継ぎ（新規環境では使わない）。
pub fn resolve_local_db(root: &Path, env: Env, name: &str, legacy_names: &[&str]) -> PathBuf {
    let path = join(&db_dir(root, env), name);
    if path.exists() {
        return path;
    }
    for base in [root.join("data"), root.to_path_buf()] {
        for old in legacy_names {
            let p = base.join(old);
            if p.exists() {
                return p;
            }
        }
    }
    join(&db_dir(root, env), name)
}

/// マスタ DB の設定どおりの置き場。**答えはここ1箇所**。
pub fn master_db_file(root: &Path, env: Env) -> PathBuf {
    configured_path(root, "master_db_path", env)
        .and_then(|p| resolve_db_file(&p.to_string_lossy(), "master.sqlite3"))
        .unwrap_or_else(|| resolve_local_db(root, env, "master.sqlite3", &["マスタ.sqlite3", "マスタデータ.sqlite3", "Master.sqlite3"]))
}

// ---------------------------------------------------------------- 作り直せるファイルの置き場（work_dir）
/// クラウド同期フォルダの見分け（名前だけ・確証ではない）。(目印の小文字, 呼び名)
const CLOUD_MARKERS: [(&str, &str); 9] = [
    ("boxdrive", "Box Drive"),
    ("/box/", "Box"),
    ("\\box\\", "Box"),
    ("onedrive", "OneDrive"),
    ("dropbox", "Dropbox"),
    ("google drive", "Google ドライブ"),
    ("googledrive", "Google ドライブ"),
    ("icloud", "iCloud"),
    ("nextcloud", "Nextcloud"),
];

/// そのパスがクラウド同期フォルダの中に見えるなら、その名前（見えなければ空）。
pub fn cloud_sync_hint(path: &str) -> &'static str {
    let s = path.to_lowercase();
    CLOUD_MARKERS.iter().find(|(m, _)| s.contains(m)).map_or("", |(_, name)| name)
}

/// パスが UNC またはネットワークドライブ上か。**UNC は解決の前に、渡された字そのもので見る**
/// （共有が落ちていると解決が失敗するし、Linux では `\\server\share` がただの名前になる）。
pub fn is_network_path(path: &str) -> bool {
    path.starts_with("\\\\") || path.starts_with("//") || on_remote_drive(path)
}

/// ドライブの文字がネットワークドライブを指すか（ドライブの文字は Windows にしか無い）。
#[cfg(not(windows))]
fn on_remote_drive(_path: &str) -> bool {
    false
}

#[cfg(windows)]
fn on_remote_drive(path: &str) -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    const DRIVE_REMOTE: u32 = 4;
    // 解決できなければ絶対にした字で見る。それも出来ないなら「手元ではない」（確かめられないものを手元と見ない）
    let full = match std::fs::canonicalize(path).or_else(|_| std::path::absolute(path)) {
        Ok(p) => p,
        Err(_) => return true,
    };
    let text = full.to_string_lossy().into_owned();
    if text.starts_with("\\\\?\\UNC\\") {
        return true;
    }
    let text = text.strip_prefix("\\\\?\\").unwrap_or(&text);
    if text.starts_with("\\\\") || text.starts_with("//") {
        return true;
    }
    let b = text.as_bytes();
    if b.len() < 2 || !b[0].is_ascii_alphabetic() || b[1] != b':' {
        return false;
    }
    let root: Vec<u16> = format!("{}:\\", b[0] as char).encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: root は NUL で終わる有効な UTF-16。GetDriveTypeW は読むだけ
    unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_REMOTE }
}

/// 同じ PC に複数のインストールがあっても混ざらないための短い印（置き場の字の SHA-1 の先頭 8 字）。
pub fn install_id(db_dir: &str) -> String {
    use sha1::{Digest, Sha1};
    let sum = Sha1::digest(db_dir.as_bytes());
    sum.iter().take(4).map(|b| format!("{b:02x}")).collect()
}

/// 作り直せるファイルをどこへ置くか → (置き場, 手元へ移した理由)。クラウド同期・ネットワークの上なら手元の領域へ逃がす。
pub fn decide_work_dir(root: &Path, env: Env, local_root: &Path, is_remote: &dyn Fn(&str) -> bool) -> (PathBuf, String) {
    let base = db_dir(root, env);
    let text = base.to_string_lossy().into_owned();
    let moved = || local_root.join("work").join(install_id(&text));
    let cloud = cloud_sync_hint(&text);
    if !cloud.is_empty() {
        return (moved(), format!("{cloud}の中のため手元へ移しました"));
    }
    if is_remote(&text) {
        return (moved(), "ネットワーク上のため手元へ移しました".into());
    }
    (base, String::new())
}

/// 写し・作業コピーなど作り直せるファイルの置き場。**判定は1回だけ**（`is_network_path` は共有が不調だとそれ自体が詰まる）。
pub fn work_dir(root: &Path, env: Env) -> PathBuf {
    let (path, _) = work_dir_decision(root, env);
    let _ = std::fs::create_dir_all(path); // 作れなくてもパスを返す
    path.clone()
}

/// 手元へ逃がした理由（逃がしていなければ空）。
pub fn work_dir_reason(root: &Path, env: Env) -> String {
    work_dir_decision(root, env).1.clone()
}

fn work_dir_decision(root: &Path, env: Env) -> &'static (PathBuf, String) {
    static DECIDED: std::sync::OnceLock<(PathBuf, String)> = std::sync::OnceLock::new();
    DECIDED.get_or_init(|| decide_work_dir(root, env, &crate::env::local_root(), &is_network_path))
}

// ---------------------------------------------------------------- ローカル領域の下
fn sub_dir(name: &str) -> PathBuf {
    let p = env::local_root().join(name);
    let _ = std::fs::create_dir_all(&p); // 作れなくてもパスを返す（起動を止めない）
    p
}

pub fn logs_dir() -> PathBuf {
    sub_dir("logs")
}

pub fn runtime_dir() -> PathBuf {
    sub_dir("runtime")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(k: &str) -> Option<String> {
        match k {
            "A" => Some("値A".into()),
            "HOME" => Some("/home/u".into()),
            _ => None,
        }
    }

    #[test]
    fn work_dir_moves_off_clouds_and_shares() {
        let none = |_: &str| None;
        let lr = Path::new("/lr");
        let (p, why) = decide_work_dir(Path::new("/app"), &none, lr, &|_| false);
        assert_eq!((p, why.as_str()), (PathBuf::from("/app/db"), ""));
        // db_dir の上書きは設定ファイルから来る（試験表が通しで見る）。ここは判定の部品だけ
        assert_eq!(cloud_sync_hint("C:\\Users\\a\\OneDrive - X\\db"), "OneDrive");
        assert_eq!(cloud_sync_hint("/x/Box/y"), "Box");
        assert_eq!(cloud_sync_hint("D:\\Box\\y"), "Box");
        assert_eq!(cloud_sync_hint("/plain/db"), "");
        assert!(is_network_path("\\\\srv\\share") && is_network_path("//srv/share") && !is_network_path("/plain"));
        assert_eq!(install_id("/data/db").len(), 8);
    }

    #[test]
    fn dot_dir_joins_like_python() {
        assert_eq!(join(Path::new("."), "m.sqlite3"), PathBuf::from("m.sqlite3"));
        assert_eq!(join(Path::new("/a"), "m"), PathBuf::from("/a/m"));
        assert_eq!(normal("./a//b/"), PathBuf::from("a/b"));
        assert_eq!(normal(""), PathBuf::from("."));
    }

    #[test]
    fn expands_both_styles_and_keeps_unknown() {
        assert_eq!(expand_path("%A%\\x", &e), "値A\\x");
        assert_eq!(expand_path("$A/x ${A}", &e), "値A/x 値A");
        assert_eq!(expand_path("%NOPE%/$NOPE/${NOPE}", &e), "%NOPE%/$NOPE/${NOPE}", "未定義は書いたまま");
        assert_eq!(expand_path("~/x", &e), "/home/u/x");
        assert_eq!(expand_path("", &e), "");
        assert_eq!(expand_path("100%", &e), "100%");
        assert_eq!(expand_path("$", &e), "$");
    }

    #[test]
    fn decodes_bom_utf8_and_cp932() {
        assert_eq!(decode_config("\u{feff}{\"a\":1}".as_bytes()).unwrap(), "{\"a\":1}");
        let (sj, _, _) = encoding_rs::SHIFT_JIS.encode("{\"a\":\"日本語\"}");
        assert_eq!(decode_config(&sj).unwrap(), "{\"a\":\"日本語\"}");
        assert!(decode_config(&[0x81]).is_none(), "読めない並びは None");
    }

    fn root(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wl-paths-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("config")).unwrap();
        d
    }

    #[test]
    fn demo_flag_reads_only_a_true_on() {
        assert!(parse_demo_flag(br#"{"on":true}"#));
        for bad in [&br#"{"on":false}"#[..], br#"{"on":1}"#, b"{", b"", br#"[true]"#] {
            assert!(!parse_demo_flag(bad), "{bad:?}");
        }
    }

    #[test]
    fn demo_config_points_only_under_the_demo_dir() {
        let c = demo_config();
        assert_eq!(c.len(), 3, "マスタの置き場を決める3つだけ");
        let base = env::local_root().join("demo").join("db");
        for k in ["db_dir", "records_db_path"] {
            assert_eq!(c[k].as_str().unwrap(), base.to_string_lossy());
        }
        assert_eq!(c["master_db_path"].as_str().unwrap(), base.join("master.sqlite3").to_string_lossy());
    }

    #[test]
    fn terminal_root_is_inside_the_demo_dir_only_while_demo() {
        // 試験は印を毎回読む。この環境では印が無い＝通常（local_root そのもの）。デモ中は`demo`の中（印を立てた置き場で確かめる）。
        let r = root("terminal-root");
        let flag = r.join("runtime");
        std::fs::create_dir_all(&flag).unwrap();
        std::fs::write(flag.join("demo.json"), br#"{"on":true}"#).unwrap();
        assert!(parse_demo_flag(&std::fs::read(flag.join("demo.json")).unwrap()));
        assert_eq!(terminal_root(), if demo_active() { env::local_root().join("demo") } else { env::local_root() });
        assert!(terminal_root().starts_with(env::local_root()), "控えの根は端末の置き場の中");
    }

    #[test]
    fn setting_order_local_then_seed_then_default() {
        let r = root("setting");
        assert_eq!(setting(&r, "master_db_path"), (None, Source::None), "共有から入れた PC ではない");
        std::fs::write(r.join("config").join("install.json"), "{\"master_share_mode\":\" x \"}").unwrap();
        assert_eq!(setting(&r, "master_db_path"), (Some(DEFAULT_MASTER_PATH.into()), Source::Default));
        assert_eq!(setting(&r, "master_share_mode"), (Some("x".into()), Source::Seed), "前後の空白は削る");
        assert_eq!(setting(&r, "db_dir"), (None, Source::None), "渡せる鍵は2つだけ");
        std::fs::write(r.join("config").join("local.json"), "{\"master_db_path\":\"D:\\\\m\"}").unwrap();
        assert_eq!(setting(&r, "master_db_path"), (Some("D:\\m".into()), Source::Local));
        std::fs::write(r.join("config").join("local.json"), "{\"master_db_path\":0,\"db_dir\":\"\"}").unwrap();
        assert_eq!(setting(&r, "master_db_path").1, Source::Default, "空・0 は未設定と同じ");
        std::fs::remove_dir_all(&r).ok();
    }

    #[test]
    fn broken_config_says_why_and_settles_nothing() {
        let r = root("broken");
        std::fs::write(r.join("config").join("local.json"), "{\"db_dir\": \"x\",}").unwrap();
        let c = load_local_config(&r);
        assert!(c.values.is_empty() && c.error.as_deref().unwrap().contains("書き方に誤りがあります"));
        std::fs::write(r.join("config").join("local.json"), "[1]").unwrap();
        assert!(load_local_config(&r).error.unwrap().contains("{ } で囲んだ"));
        assert_eq!(load_local_config(&root("none")).error, None, "無いのは問題ではない");
        std::fs::remove_dir_all(&r).ok();
    }

    #[test]
    fn master_file_follows_the_folder_or_file_spelling() {
        assert_eq!(resolve_db_file(" /x/y/ ", "master.sqlite3"), Some(PathBuf::from("/x/y/master.sqlite3")));
        assert_eq!(resolve_db_file("/x/M.DB", "master.sqlite3"), Some(PathBuf::from("/x/M.DB")));
        assert_eq!(resolve_db_file("  ", "master.sqlite3"), None);
        let r = root("master");
        assert_eq!(master_db_file(&r, &e), r.join("db").join("master.sqlite3"));
        std::fs::write(r.join("Master.sqlite3"), b"").unwrap();
        assert_eq!(master_db_file(&r, &e), r.join("Master.sqlite3"), "db/ に無ければ前の置き場から引き継ぐ");
        std::fs::write(r.join("config").join("local.json"), "{\"db_dir\":\"/elsewhere\"}").unwrap();
        assert_eq!(db_dir(&r, &e), PathBuf::from("/elsewhere"));
        std::fs::remove_dir_all(&r).ok();
    }
}
