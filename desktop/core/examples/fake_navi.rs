//! `SymNaviA.dll` の代役（試験だけが使う・§9.810）。本物と同じ名前の関数を持ち、渡された物と順番を書き残す。
//!
//! 定義（RNE）のファイルが筋書き: 1行目 `行数 列数 [実行にかかるミリ秒]`、2行目から先が書き出す CSV（バイト列のまま）。
//! 接続のサーバー名が `NG` ならログオンを断る。書き残しは定義の隣の `<名前>.log`。
#![allow(non_snake_case, clippy::missing_safety_doc)]

use std::ffi::{c_char, CStr};
use std::sync::Mutex;

type Long = i32;
type S = *const c_char;
type P = *mut Long;

struct Seen {
    log: Vec<String>,
    path: String,
    size: (Long, Long),
    csv: Vec<u8>,
    ng: bool,
    wait: u64,
}

static SEEN: Mutex<Seen> = Mutex::new(Seen { log: vec![], path: String::new(), size: (0, 0), csv: vec![], ng: false, wait: 0 });

unsafe fn t(s: S) -> String {
    String::from_utf8_lossy(CStr::from_ptr(s).to_bytes()).into_owned()
}

fn note(s: String) {
    let mut seen = SEEN.lock().unwrap();
    seen.log.push(s);
    if !seen.path.is_empty() {
        let _ = std::fs::write(format!("{}.log", seen.path), seen.log.join("\n"));
    }
}

#[no_mangle]
pub unsafe extern "system" fn NaviOpenSession(rc: P, u: S, p: S, s: S) {
    let server = t(s);
    *rc = Long::from(server == "NG");
    SEEN.lock().unwrap().ng = server == "NG";
    note(format!("open_session {} {} {server}", t(u), t(p)));
}
#[no_mangle]
pub extern "system" fn NaviCloseSession() {
    note("close_session".into());
}
#[no_mangle]
pub extern "system" fn NaviIsSessionOpened() -> Long {
    Long::from(!SEEN.lock().unwrap().ng)
}
#[no_mangle]
pub unsafe extern "system" fn NaviOpenCatalog(rc: P, path: S) -> Long {
    // 名前だけで開く＝開くあいだ、作業フォルダが定義のフォルダになっていること
    let path = t(path);
    let name = std::path::Path::new(&path).file_name().unwrap().to_owned();
    let raw = std::fs::read(&name).unwrap_or_default();
    let cut = raw.iter().position(|b| *b == b'\n').unwrap_or(0);
    let head = String::from_utf8_lossy(&raw[..cut]).into_owned();
    let mut n = head.split_whitespace().filter_map(|x| x.parse().ok());
    {
        let mut seen = SEEN.lock().unwrap();
        seen.size = (n.next().unwrap_or(0), n.next().unwrap_or(0));
        seen.wait = u64::try_from(n.next().unwrap_or(0)).unwrap_or(0);
        seen.csv = raw.get(cut + 1..).unwrap_or_default().to_vec();
        seen.path = path;
    }
    *rc = Long::from(raw.is_empty());
    note(format!("open_catalog {}", name.to_string_lossy()));
    7
}
#[no_mangle]
pub extern "system" fn NaviCloseCatalog(h: Long) {
    note(format!("close_catalog {h}"));
}
#[no_mangle]
pub unsafe extern "system" fn NaviExecuteCatalog(h: Long, rc: P, n: P, now: Long, reserve: Long) {
    (*rc, *n) = (0, 1);
    note(format!("execute {h} {now} {reserve}"));
    let wait = SEEN.lock().unwrap().wait;
    std::thread::sleep(std::time::Duration::from_millis(wait));
}
#[no_mangle]
pub unsafe extern "system" fn NaviSaveData(h: Long, rc: P, path: S, kind: Long, repeat: Long) {
    let csv = SEEN.lock().unwrap().csv.clone();
    *rc = Long::from(std::fs::write(t(path), csv).is_err());
    note(format!("save {h} {kind} {repeat}"));
}
#[no_mangle]
pub unsafe extern "system" fn NaviGetFieldNumber(_h: Long, rc: P, n: P) {
    (*rc, *n) = (0, SEEN.lock().unwrap().size.1);
}
#[no_mangle]
pub unsafe extern "system" fn NaviGetRecordNumber(_h: Long, rc: P, n: P) {
    (*rc, *n) = (0, SEEN.lock().unwrap().size.0);
}
#[no_mangle]
pub unsafe extern "system" fn NaviGetErrorCode(code: P) {
    *code = 6;
}
#[no_mangle]
pub unsafe extern "system" fn NaviGetErrorMessage(rc: P, message: *mut S) {
    (*rc, *message) = (0, c"logon denied".as_ptr());
}
#[no_mangle]
pub unsafe extern "system" fn NaviConnectOracle(rc: P, u: S, p: S) {
    *rc = 0;
    note(format!("oracle {} {}", t(u), t(p)));
}
#[no_mangle]
pub unsafe extern "system" fn NaviConnectSQLServer(rc: P, u: S, p: S) {
    *rc = 0;
    note(format!("sqlserver {} {}", t(u), t(p)));
}
#[no_mangle]
pub unsafe extern "system" fn NaviConnectRDA(rc: P, u: S, p: S, s: S) {
    *rc = 0;
    note(format!("rda {} {} {}", t(u), t(p), t(s)));
}
#[no_mangle]
pub unsafe extern "system" fn NaviConnectBaseDBMS(rc: P, dbms: Long, u: S, p: S, o: S) {
    *rc = 0;
    note(format!("dbms {dbms} {} {} {}", t(u), t(p), t(o)));
}
#[no_mangle]
pub unsafe extern "system" fn NaviConnectResource(rc: P, r: S, kind: Long, u: S, p: S, o: S) {
    *rc = 0;
    note(format!("resource {} {kind} {} {} {}", t(r), t(u), t(p), t(o)));
}
