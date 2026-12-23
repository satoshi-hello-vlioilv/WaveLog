//! 検証用の仕掛と品質データ（`db/test_fixture/`）を読む端末を1台立てる（§9.823）。
//!
//! 元のファイルは読むだけ（製品と同じく、写す係が手元へ写してから読む）。マスタはこの端末の物なので、何を書いても残らない。

use crate::app::{url, App};
use crate::kit::{root, until, Temp};
use rusqlite::{types::ValueRef, Connection, OpenFlags};
use serde_json::{json, Map, Value};
use std::path::PathBuf;

pub const WORK: &str = "SIKALOTNOW";
pub const QUALITY: &str = "SIKALOTDEF";
pub const WORK_TABLE: &str = "仕掛";
pub const QUALITY_TABLE: &str = "品質データ";

/// 元のファイル。
pub fn file(key: &str) -> PathBuf {
    let name = if key == WORK { "sikalotnow" } else { "sikalotdef" };
    root().join(format!("db/test_fixture/{name}_test.sqlite3"))
}

/// 仕掛と品質データを読む端末（編集モード・写し終えてから返す）。
pub fn desk(dir: &Temp) -> App {
    let of = |k: &str| file(k).to_string_lossy().into_owned();
    let mut a = App::new(dir.at("a"), &[("sikalotnow_path", &of(WORK)), ("sikalotdef_path", &of(QUALITY))]);
    a.mode("edit");
    let ready = until(|| [WORK, QUALITY].iter().all(|k| a.call("GET", &format!("/api/tables?db={k}"), Value::Null).0 == 200));
    assert!(ready, "元データを写し終えない");
    a
}

/// 一覧の1ページ（50行・隠れる列も全部）。
pub fn table(a: &mut App, key: &str, more: &[(&str, &str)]) -> Value {
    let name = if key == WORK { WORK_TABLE } else { QUALITY_TABLE };
    let base = [("db", key), ("table", name), ("page", "1"), ("page_size", "50"), ("include_hidden", "1")];
    a.get(&url("/api/table", &[&base, more].concat()))
}

/// 答えの列の名前。
pub fn columns(j: &Value) -> Vec<String> {
    j["columns"].as_array().into_iter().flatten().filter_map(|c| c.as_str()).map(str::to_string).collect()
}

/// 元のファイルの頭の `n` 行（列名つき・書いた順）。
pub fn real(key: &str, n: usize) -> (Vec<String>, Vec<Map<String, Value>>) {
    let c = Connection::open_with_flags(file(key), OpenFlags::SQLITE_OPEN_READ_ONLY).expect("元のファイル");
    let name = if key == WORK { WORK_TABLE } else { QUALITY_TABLE };
    let mut st = c.prepare(&format!("SELECT * FROM [{name}] LIMIT {n}")).expect("元の表");
    let names: Vec<String> = st.column_names().map(str::to_string).collect();
    let one = |r: &rusqlite::Row| {
        let cell = |i: usize| match r.get_ref_unwrap(i) {
            ValueRef::Null => Value::Null,
            ValueRef::Integer(n) => json!(n),
            ValueRef::Real(x) => json!(x),
            ValueRef::Text(t) | ValueRef::Blob(t) => json!(String::from_utf8_lossy(t)),
        };
        Ok(names.iter().enumerate().map(|(i, n)| (n.clone(), cell(i))).collect())
    };
    let rows = st.query_map([], one).expect("元の行").collect::<rusqlite::Result<_>>().expect("元の行");
    (names, rows)
}
