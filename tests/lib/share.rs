//! 共有のスケジュール（`schedule.sqlite3`）を何台かのアプリで使う網の道具（§9.819）。
//!
//! 同じ共有を指すアプリを立てる（[`Share::pc`]）・画面の口で予定を読む（[`rows`]・[`titles`]）・共有のファイルを直に覗く。

use crate::app::App;
use crate::kit::Temp;
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::path::PathBuf;

pub const PLAN: &str = "/api/schedule/plan";
pub const SYNC: &str = "/api/schedule/sync-status";
/// 同期の途中で、中身が壊れて見えるファイル。
pub const SYNCING: &[u8] = b"not a database: this file is being synced ...................................";

/// 1つの共有のフォルダ。手を離したら、指していたアプリの置き場ごと消える。
pub struct Share {
    dir: Temp,
}

impl Share {
    pub fn new(what: &str) -> Share {
        let dir = Temp::new(what);
        std::fs::create_dir_all(dir.at("share")).expect("共有のフォルダ");
        Share { dir }
    }

    /// 共有のフォルダの外（端末の側）の物。
    pub fn at(&self, name: &str) -> PathBuf {
        self.dir.at(name)
    }

    /// 共有のフォルダの中の物。
    pub fn file(&self, name: &str) -> PathBuf {
        self.dir.at("share").join(name)
    }

    pub fn plan(&self) -> PathBuf {
        self.file("schedule.sqlite3")
    }

    /// この共有を指す1台（端末の名前＝置き場の名前）。書いたすぐ後に確かめ合う待ちは0。
    pub fn pc(&self, name: &str, conf: &[(&str, &str)]) -> App {
        let path = self.plan().to_string_lossy().into_owned();
        let base = [("schedule_share_path", &*path), ("pc_name", name), ("schedule_lock_verify_delay_ms", "0")];
        App::new(self.at(name), &[&base, conf].concat())
    }

    /// 共有のファイルを直に開いて（読むだけ）1列めを読む。
    pub fn column(&self, sql: &str) -> Vec<String> {
        let c = Connection::open_with_flags(self.plan(), OpenFlags::SQLITE_OPEN_READ_ONLY).expect("共有のファイル");
        let mut st = c.prepare(sql).unwrap_or_else(|e| panic!("{sql}: {e}"));
        let got = st.query_map([], |r| r.get::<_, rusqlite::types::Value>(0)).expect("共有の行");
        got.map(|v| match v.expect("共有の値") {
            rusqlite::types::Value::Null => String::new(),
            rusqlite::types::Value::Text(t) => t,
            rusqlite::types::Value::Integer(n) => n.to_string(),
            other => format!("{other:?}"),
        })
        .collect()
    }
}

/// 画面が読む、その設備の予定ぜんたい。
pub fn plan(app: &mut App, equipment: &str) -> Value {
    app.get(&format!("{PLAN}?equipment={equipment}"))
}

pub fn rows(app: &mut App, equipment: &str) -> Vec<Value> {
    plan(app, equipment)["entries"].as_array().cloned().unwrap_or_default()
}

/// 名称の並び。
pub fn titles(app: &mut App, equipment: &str) -> Vec<String> {
    rows(app, equipment).iter().map(|e| e["title"].as_str().unwrap_or("").to_string()).collect()
}
