//! 表示ルール（読み替え）の読む側（`backend/repositories/master_repo.py` の `display_rules`・`normalize_rule_conditions` の写し・§9.657）。
//!
//! 持つのは `表示ルールマスタ`（1行＝ルールの1行分・`[表示順]` の上から最初に当たった行を採る）。
//! 判定そのものは `sort_order::rule_match`（列ごとの並べ替えが表示の値で並べるときに使う）。書き手は `column_prefs.rs`。

use crate::pyish::{py_str, py_str_or_empty, py_strip};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

pub(crate) const TABLE: &str = "表示ルールマスタ";
pub(crate) const RULE_OPS: [&str; 14] =
    ["eq", "ne", "contains", "startsWith", "endsWith", "empty", "notEmpty", "gt", "ge", "lt", "le", "between", "regex", "formula"];
const RULE_OPS_NO_RIGHT: [&str; 3] = ["empty", "notEmpty", "formula"];
pub(crate) const RULE_COLORS: [&str; 5] = ["", "ok", "ng", "warn", "muted"];
const RULE_EXPR_MAX: usize = 2000;
const RULE_GROUP_DEPTH: usize = 2;

fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn text_of(o: &Map<String, Value>, k: &str) -> String {
    py_strip(&py_str_or_empty(o.get(k).unwrap_or(&Value::Null))).to_string()
}

/// 条件の片側。self(この列) / column(他の列) / value(固定値) / calc(式)。
fn operand(raw: Option<&Value>) -> Option<Value> {
    let o = raw?.as_object()?;
    match text_of(o, "kind").as_str() {
        "self" => Some(json!({"kind": "self"})),
        "calc" => {
            let expr = cut(&text_of(o, "expr"), RULE_EXPR_MAX);
            (!expr.is_empty()).then(|| json!({"kind": "calc", "expr": expr}))
        }
        "column" => {
            let col = cut(&text_of(o, "column"), 120);
            (!col.is_empty()).then(|| json!({"kind": "column", "column": col}))
        }
        "value" => {
            let v = o.get("value").filter(|v| !v.is_null()).map(py_str).unwrap_or_default();
            Some(json!({"kind": "value", "value": cut(&v, 120)}))
        }
        _ => None,
    }
}

/// 保存できる条件の配列へ整える。壊れた条件は落とす（全体は捨てない）。
pub fn normalize_conditions(raw: &Value, depth: usize) -> Vec<Value> {
    let Some(items) = raw.as_array() else { return Vec::new() };
    let mut out: Vec<Value> = Vec::new();
    let mut or_next = false;
    for item in items {
        let Some(o) = item.as_object() else { continue };
        or_next = or_next || o.get("join") == Some(&json!("or"));
        if o.get("kind") == Some(&json!("group")) {
            let mut inner = normalize_conditions(o.get("conditions").unwrap_or(&Value::Null), depth + 1);
            if inner.is_empty() {
                continue;
            }
            if depth >= RULE_GROUP_DEPTH {
                // 深すぎる組は平らに並べる。組の頭の「または」は中の1つ目が継ぐ。
                if or_next && !out.is_empty() {
                    inner[0].as_object_mut().map(|m| m.insert("join".into(), json!("or")));
                } else {
                    inner[0].as_object_mut().map(|m| m.remove("join"));
                }
                out.extend(inner);
                or_next = false;
                continue;
            }
            let mut grp = json!({"kind": "group", "conditions": inner});
            if or_next && !out.is_empty() {
                grp["join"] = json!("or");
            }
            or_next = false;
            out.push(grp);
            continue;
        }
        let op = text_of(o, "op");
        if !RULE_OPS.contains(&op.as_str()) {
            continue;
        }
        let Some(left) = operand(o.get("left")) else { continue };
        if op == "formula" && left["kind"] != json!("calc") {
            continue;
        }
        let mut cond = json!({"left": left, "op": op});
        if !RULE_OPS_NO_RIGHT.contains(&op.as_str()) {
            let Some(right) = operand(o.get("right")) else { continue };
            cond["right"] = right;
            if op == "between" {
                let Some(r2) = operand(o.get("right2")) else { continue };
                cond["right2"] = r2;
            }
        }
        if or_next && !out.is_empty() {
            cond["join"] = json!("or");
        }
        or_next = false;
        out.push(cond);
    }
    out
}

/// 条件が見る列の値（`{ルール名: {"self": "raw"|"shown"}}`・§9.474）。列がまだ無い古い表・表が無いときは空（全部 raw）。
pub fn options(c: &Connection) -> rusqlite::Result<BTreeMap<String, Value>> {
    let mut out: BTreeMap<String, Value> = BTreeMap::new();
    let has: i64 = c.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1", [TABLE], |r| r.get(0))?;
    if has == 0 {
        return Ok(out);
    }
    let mut cols = c.prepare(&format!("PRAGMA table_info([{TABLE}])"))?;
    let names = cols.query_map([], |r| r.get::<_, String>(1))?.collect::<Result<Vec<_>, _>>()?;
    if !names.iter().any(|n| n == "列の値") {
        return Ok(out);
    }
    let mut st = c.prepare(&format!("SELECT [ルール名],[列の値] FROM [{TABLE}] ORDER BY [ルール名],[表示順],[ID]"))?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let g = |i: usize| crate::sqlfn::json_of(r.get_ref(i).unwrap_or(rusqlite::types::ValueRef::Null));
        let name = py_strip(&py_str_or_empty(&g(0))).to_string();
        if name.is_empty() || out.contains_key(&name) {
            continue;
        }
        let mode = py_strip(&py_str_or_empty(&g(1))).to_string();
        let mode = if mode == "shown" { "shown" } else { "raw" };
        out.insert(name, json!({"self": mode}));
    }
    Ok(out)
}

/// いま効いている表示ルール。一瞬開けないときは前に読めた物（[`crate::master::Kept`]・§9.910）、1度も読めていなければ`None`。
pub fn known() -> Option<crate::tabledata::RuleBook> {
    static SEEN: crate::master::Kept<crate::tabledata::RuleBook> = crate::master::Kept::new();
    let at = &crate::datasource::dbs()?.master_path;
    SEEN.settle(at, crate::master::open(at).and_then(|c| read(&c)).ok())
}

/// `{ルール名: [{conditions, text, color}…]}`。壊れた JSON の行はその行だけ落とす。表が無ければ空。
pub fn read(c: &Connection) -> rusqlite::Result<BTreeMap<String, Vec<Value>>> {
    let has: i64 = c.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1", [TABLE], |r| r.get(0))?;
    let mut out: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    if has == 0 {
        return Ok(out);
    }
    let mut st =
        c.prepare(&format!("SELECT [ルール名],[表示順],[条件JSON],[表示値],[色] FROM [{TABLE}] ORDER BY [ルール名],[表示順],[ID]"))?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let g = |i: usize| crate::sqlfn::json_of(r.get_ref(i).unwrap_or(rusqlite::types::ValueRef::Null));
        let name = py_strip(&py_str_or_empty(&g(0))).to_string();
        if name.is_empty() {
            continue;
        }
        let cond = g(2);
        let parsed: Value = match &cond {
            Value::String(s) if !s.is_empty() => match serde_json::from_str(s) {
                Ok(v) => v,
                Err(_) => continue,
            },
            v if crate::pyish::truthy(v) => continue, // `json.loads` が数などを断る
            _ => json!([]),
        };
        let color = py_strip(&py_str_or_empty(&g(4))).to_string();
        out.entry(name).or_default().push(json!({
            "conditions": normalize_conditions(&parsed, 0),
            "text": py_str_or_empty(&g(3)),
            "color": if RULE_COLORS.contains(&color.as_str()) { color } else { String::new() },
        }));
    }
    Ok(out)
}
