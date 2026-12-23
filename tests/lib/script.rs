//! 筋書きどおりに画面の口を押していく道具（§9.821）。
//!
//! 筋書き（`tests/fixtures/steps/<名前>.json`）は、マスタを書く口ごとの「この順に押すと、答えはこう・表はこうなる」。**答えは Python 版が
//! 書いていた頃の物**で、Rust へ移したときに同じになることを確かめてから凍結した（作り直さない）。決まりを変えたときと、足すときは、その行を
//! 手で直す。1行＝1手:
//!   * `name`・`path`・`body` … 何を・どの口へ・何を送るか（`path` は POST）
//!   * `status`・`answer` … 状態コードと答え。日時（[`WHEN`]）は比べない
//!   * `rows` … 押した後の表の中身（**前の手から変わった表だけ**。空の列は書かない・日時の列は比べない）
//!   * `sql`・`args` … 口では作れない前提を、マスタへ直に置く
//!
//! `{me}` は、この端末のログイン ID。

use crate::app::App;
use crate::kit::{read, Net};
use rusqlite::types::Value as Sql;
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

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

/// 表の全部の行（1つ目の列の順。表が無ければ空）。
fn rows(c: &Connection, table: &str) -> Vec<Value> {
    let Ok(mut st) = c.prepare(&format!("SELECT * FROM [{table}] ORDER BY 1")) else { return Vec::new() };
    let names: Vec<String> = st.column_names().map(|n| n.to_string()).collect();
    let one = |r: &rusqlite::Row| {
        let mut m = Map::new();
        for (i, name) in names.iter().enumerate().filter(|(_, n)| !n.ends_with("日時")) {
            match r.get::<_, Sql>(i)? {
                Sql::Null => None,
                Sql::Integer(n) => m.insert(name.clone(), json!(n)),
                Sql::Real(x) => m.insert(name.clone(), json!(x)),
                Sql::Text(s) => m.insert(name.clone(), json!(s)),
                Sql::Blob(b) => m.insert(name.clone(), json!(String::from_utf8_lossy(&b))),
            };
        }
        Ok(Value::Object(m))
    };
    let got = st.query_map([], one).expect("表の行");
    got.collect::<rusqlite::Result<_>>().expect("表の行")
}

/// 食い違いを1つだけ言う（表は、違う行だけ）。
fn differs(what: &str, want: &Value, got: &Value) -> Option<String> {
    if want == got {
        return None;
    }
    if let (Some(w), Some(g)) = (want.as_array(), got.as_array()) {
        let at = (0..w.len().max(g.len())).find(|i| w.get(*i) != g.get(*i)).unwrap_or(0);
        return Some(format!(
            "{what} {}件目: 筋書き={:?} 製品={:?}",
            at + 1,
            w.get(at).map(Value::to_string),
            g.get(at).map(Value::to_string)
        ));
    }
    Some(format!("{what}: 筋書き={want} 製品={got}"))
}

/// 筋書きを頭から順に押す。1手＝1つの判定。
pub fn play(t: &mut Net, a: &mut App, name: &str) {
    let steps: Value = serde_json::from_str(&read(&format!("tests/fixtures/steps/{name}.json"))).expect("筋書き");
    let me = a.me().0;
    let mut want: BTreeMap<String, Value> = BTreeMap::new();
    for s in steps.as_array().expect("筋書きの並び") {
        if let Some(sql) = s["sql"].as_str() {
            let args = s["args"].as_array().into_iter().flatten().map(crate::desk::sql_value);
            a.master().execute(sql, params_from_iter(args)).expect("前提を置く");
            continue;
        }
        let (code, got) = a.post(s["path"].as_str().expect("口"), s["body"].clone());
        want.extend(s["rows"].as_object().into_iter().flatten().map(|(k, v)| (k.clone(), v.clone())));
        let c = a.master();
        let tables = want.iter().map(|(k, v)| differs(k, v, &plain(&json!(rows(&c, k)), &me)));
        let all = [differs("状態コード", &s["status"], &json!(code)), differs("答え", &s["answer"], &plain(&got, &me))];
        let bad: Vec<String> = all.into_iter().chain(tables).flatten().collect();
        t.rec(s["name"].as_str().expect("名前"), bad.is_empty(), if bad.is_empty() { code.to_string() } else { bad.join(" / ") });
    }
}
