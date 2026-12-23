//! 一覧の絞り込みを製品の Rust で組み、一時の表に当てる（§9.799）。
//!
//! WHERE を組むのは `filter_sql`、数の読み方などの SQL の関数は `sqlfn`。どちらも製品と同じ物。

use rusqlite::{params_from_iter, Connection};
use serde_json::Value;
use std::collections::BTreeMap;
use wavelog_core::filter_sql::{qi, search_filter_where};
use wavelog_core::pyish::Date;
use wavelog_core::sqlfn;

pub struct List {
    db: Connection,
    columns: Vec<String>,
}

impl List {
    /// 記憶の中の表。`rows` は列の順の並び。絞った結果は1列目で見る。
    pub fn new(columns: &[&str], rows: &[Value]) -> List {
        let db = Connection::open_in_memory().expect("一時の表");
        sqlfn::register(&db).expect("SQL の関数");
        let heads: Vec<String> = columns.iter().map(|c| qi(c)).collect();
        db.execute_batch(&format!("CREATE TABLE t ({})", heads.join(","))).expect("一時の表");
        let add = format!("INSERT INTO t VALUES ({})", vec!["?"; columns.len()].join(","));
        for r in rows {
            db.execute(&add, params_from_iter(r.as_array().expect("行は並び").iter().map(sqlfn::sql_of))).expect("行");
        }
        List { db, columns: columns.iter().map(|c| c.to_string()).collect() }
    }

    /// 絞った行の1列目（書いた順）。`filters`＝画面から来る条件の並び。「N日以内」の基準の日は 2026-10-16。
    pub fn picked(&self, filters: &Value, q: &str) -> Vec<String> {
        let today = Date::parse_iso("2026-10-16").expect("日");
        let (parts, params) = search_filter_where(&self.columns, &q.into(), &filters.to_string().into(), today, &BTreeMap::new());
        let cond = if parts.is_empty() { String::new() } else { format!(" WHERE {}", parts.join(" AND ")) };
        let sql = format!("SELECT CStr({}) FROM t{cond} ORDER BY rowid", qi(&self.columns[0]));
        let mut st = self.db.prepare(&sql).unwrap_or_else(|e| panic!("{sql}: {e}"));
        let rows = st.query_map(params_from_iter(params.iter().map(sqlfn::sql_of)), |r| r.get(0)).expect("絞り込み");
        rows.collect::<Result<_, _>>().expect("絞った行")
    }
}
