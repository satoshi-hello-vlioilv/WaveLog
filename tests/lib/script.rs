//! 筋書きどおりに画面の口を押していく道具（§9.821・§9.822）。
//!
//! 筋書き（`tests/fixtures/steps/<名前>.json`）は、マスタを書く口ごとの「この順に押すと、答えはこう・表はこうなる」。**答えは Python 版が
//! 書いていた頃の物**で、Rust へ移したときに同じになることを確かめてから凍結した（作り直さない）。決まりを変えたときと、足すときは、その行を
//! 手で直す。1行＝1手:
//!   * `name`・`path`・`body` … 何を・どの口へ・何を送るか（`body` が無い・`null` なら読む口）
//!   * `status`・`answer` … 状態コードと答え。日時（[`WHEN`]）は比べない（`answer` を書かなければ答えは見ない）
//!   * `rows` … 押した後に**変わった行だけ**（表 → 1列目の番号 → 行。消えた行は `null`・空の列は書かない・日時の列は比べない）。
//!     比べるのは表の全部の行なので、書いていない行が変わっても落ちる
//!   * `put` … 口では作れない前提（前の版の行など）を、マスタへ直に置く（`rows` と同じ形）
//!   * `base`（頭の1行だけ）… 表ごとの「ふだんの行」。`rows`・`put` の行は、ここと違う列だけを書く（`null` は空）
//!
//! `{me}` は、この端末のログイン ID。

use crate::app::App;
use crate::kit::{read, Net};
use rusqlite::types::Value as Sql;
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// 答えの中の日時と置き場（いつ・どこで回したかで変わる）。
const WHEN: [&str; 3] = ["updatedAt", "updated_at", "master_path"];

/// 比べる形: 日時を外し、この端末のログイン ID を `{me}` にする。
fn plain(v: &Value, me: &str) -> Value {
    match v {
        Value::Object(m) => m.iter().filter(|(k, _)| !WHEN.contains(&k.as_str())).map(|(k, v)| (k.clone(), plain(v, me))).collect(),
        Value::Array(a) => a.iter().map(|v| plain(v, me)).collect(),
        Value::String(s) if s == me => json!("{me}"),
        _ => v.clone(),
    }
}

/// 表の全部の行（1つ目の列の値 → 残りの列。表が無ければ空）。
type Table = BTreeMap<String, Value>;

fn rows(c: &Connection, table: &str, me: &str) -> Table {
    let Ok(mut st) = c.prepare(&format!("SELECT * FROM [{table}]")) else { return Table::new() };
    let names: Vec<String> = st.column_names().map(|n| n.to_string()).collect();
    let one = |r: &rusqlite::Row| {
        let mut m = Map::new();
        for (i, name) in names.iter().enumerate().skip(1).filter(|(_, n)| !n.ends_with("日時")) {
            match r.get::<_, Sql>(i)? {
                Sql::Null => None,
                Sql::Integer(n) => m.insert(name.clone(), json!(n)),
                Sql::Real(x) => m.insert(name.clone(), json!(x)),
                Sql::Text(s) => m.insert(name.clone(), json!(s)),
                Sql::Blob(b) => m.insert(name.clone(), json!(String::from_utf8_lossy(&b))),
            };
        }
        Ok((r.get::<_, i64>(0)?.to_string(), plain(&Value::Object(m), me)))
    };
    let got = st.query_map([], one).expect("表の行");
    got.collect::<rusqlite::Result<_>>().expect("表の行")
}

/// 食い違いを1つだけ言う（表は、違う行だけ）。
fn differs(what: &str, want: &Value, got: &Value) -> Option<String> {
    (want != got).then(|| format!("{what}: 筋書き={want} 製品={got}"))
}

fn table_differs(what: &str, want: &Table, got: &Table) -> Option<String> {
    let id = want.keys().chain(got.keys()).find(|k| want.get(*k) != got.get(*k))?;
    let say = |t: &Table| t.get(id).map_or("（行が無い）".to_string(), Value::to_string);
    Some(format!("{what} の{id}番: 筋書き={} 製品={}", say(want), say(got)))
}

/// 表 → 番号 → 行（消えた行は `None`）。
type Changes = Vec<(String, Vec<(String, Option<Map<String, Value>>)>)>;

/// 筋書きの行を、「ふだんの行」を重ねた全部の列にする。
fn whole(base: &Value, rows: &Value) -> Changes {
    let one = |table: &str, row: &Value| {
        let mut m = base[table].as_object().cloned().unwrap_or_default();
        m.extend(row.as_object()?.clone());
        m.retain(|_, v| !v.is_null());
        Some(m)
    };
    let list = |t: &String, d: &Value| d.as_object().into_iter().flatten().map(|(id, r)| (id.clone(), one(t, r))).collect();
    rows.as_object().into_iter().flatten().map(|(t, d)| (t.clone(), list(t, d))).collect()
}

/// 前提をマスタへ直に置く（1列目が番号の表だけ）。
fn put(c: &Connection, changes: &Changes) {
    for (table, rows) in changes {
        let key: String =
            c.query_row(&format!("SELECT name FROM pragma_table_info('{table}') LIMIT 1"), [], |r| r.get(0)).expect("前提の表");
        for (id, row) in rows {
            c.execute(&format!("DELETE FROM [{table}] WHERE [{key}]=?"), [id]).expect("前提の行を外す");
            let Some(row) = row else { continue };
            let names: String = row.keys().map(|k| format!(",[{k}]")).collect();
            let sql = format!("INSERT INTO [{table}] ([{key}]{names}) VALUES (?{})", ",?".repeat(row.len()));
            let args = std::iter::once(Sql::Text(id.clone())).chain(row.values().map(crate::desk::sql_value));
            c.execute(&sql, params_from_iter(args)).expect("前提の行を置く");
        }
    }
}

/// 比べる側の表を、変わった行のぶん進める（比べない表の前提は見ない）。
fn follow(want: &mut BTreeMap<String, Table>, changes: &Changes) {
    for (table, rows) in changes {
        let Some(t) = want.get_mut(table) else { continue };
        for (id, row) in rows {
            match row {
                Some(row) => t.insert(id.clone(), Value::Object(row.clone())),
                None => t.remove(id),
            };
        }
    }
}

/// 筋書きを頭から順に押す。1手＝1つの判定。
pub fn play(t: &mut Net, a: &mut App, name: &str) {
    let steps: Value = serde_json::from_str(&read(&format!("tests/fixtures/steps/{name}.json"))).expect("筋書き");
    let me = a.me().0;
    let steps = steps.as_array().expect("筋書きの並び");
    // 始める前の行は、製品が用意した種（筋書きは、そこから変わった行だけを書く）
    let names: BTreeSet<&String> = steps.iter().filter_map(|s| s["rows"].as_object()).flat_map(Map::keys).collect();
    let mut want: BTreeMap<String, Table> = names.into_iter().map(|n| (n.clone(), rows(&a.master(), n, &me))).collect();
    let (base, steps) = match steps[0]["base"].is_object() {
        true => (steps[0]["base"].clone(), &steps[1..]),
        false => (Value::Null, steps.as_slice()),
    };
    let full = |rows: &Value| whole(&base, rows);
    for s in steps {
        if s["put"].is_object() {
            put(&a.master(), &full(&s["put"]));
            follow(&mut want, &full(&s["put"]));
            continue;
        }
        let method = if s["body"].is_null() { "GET" } else { "POST" };
        let (code, got) = a.call(method, s["path"].as_str().expect("口"), s["body"].clone());
        follow(&mut want, &full(&s["rows"]));
        let c = a.master();
        let tables = want.iter().map(|(k, v)| table_differs(k, v, &rows(&c, k, &me)));
        let answer = s.get("answer").and_then(|want| differs("答え", want, &plain(&got, &me)));
        let all = [differs("状態コード", &s["status"], &json!(code)), answer];
        let bad: Vec<String> = all.into_iter().chain(tables).flatten().collect();
        t.rec(s["name"].as_str().expect("名前"), bad.is_empty(), if bad.is_empty() { code.to_string() } else { bad.join(" / ") });
    }
}
