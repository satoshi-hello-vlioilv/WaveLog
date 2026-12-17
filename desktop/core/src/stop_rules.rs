//! 設備停止の挿入条件（停止内容ごとの判定表）を書く側（§9.750・`stop_master`と同じ塊）。
//!
//! Python の `repositories/stop_rule_repo.py`（書く側）と `rule_cells.py` の整え方の写し。**この表を書くのはここの1か所**。
//! 判定そのものは画面（`WL.ruleCells.firstRule()`）の1本で、ここは**保存の前に整える**だけ。読む側（`rules_all`）は Python のまま。

use crate::master_http::{blank, body_of, int_of, reply, tx, user_id, write};
use crate::pyish::{py_float, py_str, py_str_or_empty, truthy};
use crate::table_def::Fail;
use crate::{Ask, Reply};
use rusqlite::{params, Connection};
use serde_json::{json, Map, Value};

pub const TABLE: &str = "設備停止挿入条件マスタ";
/// 列（データ）の接頭辞。**Python の`STOP_RULE_SETS`と同じ**（`tests/test_stopmaster.py`が見張る）。
const PREFIXES: [&str; 4] = ["prev.", "next.", "chg.", "diff."];
/// 比べ方。**Python の`rule_cells.RULE_OPS`と同じ**。
const OPS: [&str; 16] = [
    "eq",
    "ne",
    "ge",
    "gt",
    "le",
    "lt",
    "between",
    "contains",
    "startsWith",
    "endsWith",
    "notContains",
    "notStartsWith",
    "notEndsWith",
    "empty",
    "notEmpty",
    "regex",
];
const OPS_NO_VALUE: [&str; 2] = ["empty", "notEmpty"];
const COLS_MAX: usize = 40;
const VALUE_MAX: usize = 120;
const PREFIXED_MAX: usize = 80;
const COUNT_MAX: i64 = 9;
const MINUTES_MAX: i64 = 1440;
const FORMULA_MAX: usize = 2000;
const BUILD_MAX: usize = 4000;
const FAIL: &str = "";

fn trim(s: &str) -> &str {
    crate::pyish::py_strip(s)
}

/// `str(v if v is not None else '').strip()`
fn txt(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(v) => trim(&py_str(v)).to_string(),
    }
}

fn take(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn prefixed_field(f: &str, prefix: &str) -> bool {
    let f = trim(f);
    f.starts_with(prefix)
        && f.chars().count() > prefix.chars().count()
        && f.chars().count() <= PREFIXED_MAX
        && !f.chars().any(|ch| "[]\r\n\t".contains(ch))
}

fn field_ok(f: &str) -> bool {
    PREFIXES.iter().any(|p| prefixed_field(f, p))
}

/// 保存できる条件の配列へ整える（壊れた条件は1件だけ落とす）。
fn normalize_conditions(raw: Option<&Value>) -> Vec<Value> {
    let Some(Value::Array(items)) = raw else { return Vec::new() };
    let mut out: Vec<Map<String, Value>> = Vec::new();
    for item in items {
        let Value::Object(m) = item else { continue };
        let field = txt(m.get("field"));
        let op = txt(m.get("op"));
        if !OPS.contains(&op.as_str()) || !field_ok(&field) {
            continue;
        }
        let mut cond = Map::new();
        cond.insert("field".into(), json!(field));
        cond.insert("op".into(), json!(op));
        cond.insert(
            "value".into(),
            json!(if OPS_NO_VALUE.contains(&op.as_str()) { String::new() } else { take(&txt(m.get("value")), VALUE_MAX) }),
        );
        if op == "between" {
            cond.insert("value2".into(), json!(take(&txt(m.get("value2")), VALUE_MAX)));
        }
        // 1つのセルの中の「または」。同じ列の前の条件があるときだけ（列の頭の`or`は意味を持たない）
        if m.get("or") == Some(&Value::Bool(true)) && out.iter().any(|c| c.get("field").and_then(Value::as_str) == Some(field.as_str())) {
            cond.insert("or".into(), json!(true));
        }
        out.push(cond);
    }
    out.into_iter().map(Value::Object).collect()
}

/// 表の列の並び。保存した並びを先に、条件にあるのに並びに無い列を後ろへ足す。
fn table_cols(stored: Option<&Value>, rows: &[Map<String, Value>]) -> Vec<String> {
    let mut cols: Vec<String> = Vec::new();
    if let Some(Value::Array(a)) = stored {
        for f in a {
            let f = txt(Some(f));
            if field_ok(&f) && !cols.contains(&f) {
                cols.push(f);
            }
        }
    }
    cols.truncate(COLS_MAX);
    for r in rows {
        if let Some(Value::Array(cs)) = r.get("conditions") {
            for c in cs {
                let f = c.get("field").and_then(Value::as_str).unwrap_or("").to_string();
                if !cols.contains(&f) {
                    cols.push(f);
                }
            }
        }
    }
    cols
}

/// `int(float(str(v).strip()))` を範囲へ寄せる（読めなければ`None`）。
fn int_in(v: &Value, lo: i64, hi: i64) -> Option<i64> {
    let f = py_float(trim(&py_str(v)))?;
    if !f.is_finite() {
        return None;
    }
    Some((f.trunc() as i64).clamp(lo, hi))
}

/// 1行の答え（挿入数・それぞれの時間・動作）。
fn normalize_answer(r: &Map<String, Value>) -> (i64, Vec<Value>, &'static str) {
    let count = r.get("count").and_then(|v| int_in(v, 0, COUNT_MAX)).unwrap_or(0);
    let raw = r.get("minutes");
    let items: Vec<Value> = match raw {
        Some(Value::Array(a)) => a.clone(),
        Some(v) if !blank(Some(v)) => {
            let s = py_str_or_empty(v).replace('、', ",");
            s.split(',').map(|x| Value::String(x.to_string())).collect()
        }
        _ => Vec::new(),
    };
    let mut mins: Vec<Value> = items
        .iter()
        .map(|x| {
            let s = trim(&py_str(x)).to_string();
            if s.is_empty() || s == "None" {
                Value::Null
            } else {
                int_in(x, 1, MINUTES_MAX).map(Value::from).unwrap_or(Value::Null)
            }
        })
        .take(count as usize)
        .collect();
    while (mins.len() as i64) < count {
        mins.push(Value::Null);
    }
    let action = match r.get("action").and_then(Value::as_str) {
        Some("auto") => "auto",
        _ => "warn",
    };
    (count, mins, action)
}

fn normalize_formula(v: Option<&Value>) -> String {
    let s = v.map(py_str_or_empty).unwrap_or_default();
    take(&s.split_whitespace().collect::<Vec<_>>().join(" "), FORMULA_MAX)
}

fn normalize_build(v: Option<&Value>) -> Value {
    match v {
        Some(o @ Value::Object(_)) if crate::pyish::py_dumps(o).chars().count() <= BUILD_MAX => o.clone(),
        _ => Value::Null,
    }
}

fn seed() -> Map<String, Value> {
    let mut m = Map::new();
    for (k, v) in [
        ("conditions", json!([])),
        ("formula", json!("")),
        ("build", Value::Null),
        ("count", json!(0)),
        ("minutes", json!([])),
        ("action", json!("warn")),
        ("note", json!("")),
    ] {
        m.insert(k.into(), v);
    }
    m
}

/// 条件のある行を上から、条件の無い行は最後の1つだけ既定として残す（無ければ0本の既定を足す）。
fn tidy(rows: &Value) -> Vec<Map<String, Value>> {
    let mut out = Vec::new();
    let mut default: Option<Map<String, Value>> = None;
    for r in rows.as_array().map(Vec::as_slice).unwrap_or(&[]) {
        let Value::Object(r) = r else { continue };
        let formula = normalize_formula(r.get("formula"));
        let (count, minutes, action) = normalize_answer(r);
        let mut row = Map::new();
        row.insert(
            "conditions".into(),
            Value::Array(if formula.is_empty() { normalize_conditions(r.get("conditions")) } else { Vec::new() }),
        );
        row.insert("build".into(), if formula.is_empty() { Value::Null } else { normalize_build(r.get("build")) });
        row.insert("formula".into(), json!(formula));
        row.insert("count".into(), json!(count));
        row.insert("minutes".into(), Value::Array(minutes));
        row.insert("action".into(), json!(action));
        row.insert("note".into(), json!(take(&txt(r.get("note")), 200)));
        let has = row["conditions"].as_array().is_some_and(|a| !a.is_empty()) || !formula.is_empty();
        if has {
            out.push(row);
        } else {
            default = Some(row);
        }
    }
    out.push(default.unwrap_or_else(seed));
    out
}

fn add_column(c: &Connection, name: &str, ty: &str) -> Result<(), Fail> {
    if crate::master::columns(c, TABLE)?.iter().any(|h| h == name) {
        return Ok(());
    }
    match c.execute(&format!("ALTER TABLE [{TABLE}] ADD COLUMN [{name}] {ty}"), []) {
        Ok(_) => Ok(()),
        Err(e) if e.to_string().to_lowercase().contains("duplicate column name") => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// 表を作る（無ければ）・後から足した列と記録者の列を足す。
pub fn ensure(c: &Connection) -> Result<(), Fail> {
    if !crate::master::has_table(c, TABLE)? {
        c.execute(
            &format!(
                "CREATE TABLE [{TABLE}] ([条件ID] INTEGER PRIMARY KEY AUTOINCREMENT, [停止理由ID] INTEGER, [条件JSON] TEXT, [挿入数] INTEGER, \
                 [時間JSON] TEXT, [動作] TEXT, [備考] TEXT, [列JSON] TEXT, [表示順] INTEGER, [有効] INTEGER, [登録日時] DATETIME, [更新日時] DATETIME)"
            ),
            [],
        )?;
        c.execute(&format!("CREATE INDEX [IX_{TABLE}_停止] ON [{TABLE}] ([停止理由ID],[表示順])"), [])?;
    }
    for (n, t) in [("列JSON", "TEXT"), ("式", "TEXT"), ("組立JSON", "TEXT"), ("登録者ID", "TEXT"), ("更新者ID", "TEXT")] {
        add_column(c, n, t)?;
    }
    Ok(())
}

/// 1つの停止内容の表を丸ごと置き換える。戻り値は行数。
pub fn replace(c: &Connection, stop_id: i64, rows: &Value, cols: Option<&Value>, uid: &str) -> Result<usize, Fail> {
    ensure(c)?;
    let t = tidy(rows);
    let cj = serde_json::to_string(&table_cols(cols, &t)).unwrap_or_else(|_| "[]".into());
    c.execute(&format!("DELETE FROM [{TABLE}] WHERE [停止理由ID]=?"), params![stop_id])?;
    for (i, r) in t.iter().enumerate() {
        let build = if r["build"].is_null() { String::new() } else { serde_json::to_string(&r["build"]).unwrap_or_default() };
        c.execute(
            &format!(
                "INSERT INTO [{TABLE}] ([停止理由ID],[条件JSON],[式],[組立JSON],[挿入数],[時間JSON],[動作],[備考],[列JSON],[表示順],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) \
                 VALUES (?,?,?,?,?,?,?,?,?,?,-1,?,?,Now(),Now())"
            ),
            params![
                stop_id,
                serde_json::to_string(&r["conditions"]).unwrap_or_default(),
                r["formula"].as_str().unwrap_or(""),
                build,
                r["count"].as_i64().unwrap_or(0),
                serde_json::to_string(&r["minutes"]).unwrap_or_default(),
                r["action"].as_str().unwrap_or("warn"),
                r["note"].as_str().unwrap_or(""),
                cj,
                (i as i64 + 1) * 10,
                uid,
                uid
            ],
        )?;
    }
    Ok(t.len())
}

/// 未登録に戻す（既定の1行＝要らない）。
pub fn reset(c: &Connection, stop_id: i64) -> Result<(), Fail> {
    ensure(c)?;
    c.execute(&format!("DELETE FROM [{TABLE}] WHERE [停止理由ID]=?"), params![stop_id])?;
    Ok(())
}

fn loads(v: &Value, want_array: bool) -> Value {
    let parsed = serde_json::from_str::<Value>(trim(&py_str_or_empty(v))).ok();
    match parsed {
        Some(x) if x.is_array() == want_array && (want_array || x.is_object()) => x,
        _ => {
            if want_array {
                json!([])
            } else {
                json!({})
            }
        }
    }
}

/// 1つの停止内容の保存済みの表（行と列）。登録が無ければ`None`。
fn stored(c: &Connection, stop_id: i64) -> Result<Option<(Value, Value)>, Fail> {
    if !crate::master::has_table(c, TABLE)? {
        return Ok(None);
    }
    let have = crate::master::columns(c, TABLE)?;
    let fx = if have.iter().any(|h| h == "式") { "[式]" } else { "''" };
    let bj = if have.iter().any(|h| h == "組立JSON") { "[組立JSON]" } else { "''" };
    let cj = if have.iter().any(|h| h == "列JSON") { "[列JSON]" } else { "''" };
    let sql = format!(
        "SELECT [条件JSON],[挿入数],[時間JSON],[動作],[備考],{cj},{fx},{bj} FROM [{TABLE}] WHERE ([有効] IS NULL OR [有効]<>0) AND [停止理由ID]=? ORDER BY [表示順],[条件ID]"
    );
    let mut st = c.prepare(&sql)?;
    let got = st
        .query_map(params![stop_id], |r| {
            let g = |i: usize| crate::sqlfn::json_of(r.get_ref(i).unwrap_or(rusqlite::types::ValueRef::Null));
            Ok((g(0), g(1), g(2), g(3), g(4), g(5), g(6), g(7)))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if got.is_empty() {
        return Ok(None);
    }
    let cols = loads(&got[0].5, true);
    let rows: Vec<Value> = got
        .iter()
        .map(|(cj, n, mj, act, note, _c, fv, bv)| {
            let build = loads(bv, false);
            json!({"conditions": loads(cj, true), "formula": if truthy(fv) { py_str(fv) } else { String::new() },
                   "build": if build.as_object().is_some_and(|o| !o.is_empty()) { build } else { Value::Null },
                   "count": n, "minutes": loads(mj, true), "action": act, "note": if truthy(note) { py_str(note) } else { String::new() }})
        })
        .collect();
    Ok(Some((Value::Array(rows), cols)))
}

/// 停止内容を複製したときに表も写す（「持っているもの全部」）。登録が無ければ何もしない。
pub fn copy(c: &Connection, src: i64, dst: i64, uid: &str) -> Result<(), Fail> {
    if let Some((rows, cols)) = stored(c, src)? {
        // 読むときも整える（保存済みの行を`tidy`に通した形が、画面が見ている表）
        let t = Value::Array(tidy(&rows).into_iter().map(Value::Object).collect());
        replace(c, dst, &t, Some(&cols), uid)?;
    }
    Ok(())
}

/// `POST /api/schedule/stop-rule`（`{stopId, rows, cols}` を丸ごと保存・`{stopId, reset:true}` で未登録へ）。
pub fn save_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if blank(x.get("stopId")) {
        return Reply::json(400, &json!({"error": "どの設備停止の条件か（停止理由ID）がありません。"}));
    }
    let uid = user_id(&x);
    let sid = x["stopId"].clone();
    let do_reset = x.get("reset").is_some_and(truthy);
    let rows = x.get("rows").cloned().unwrap_or(Value::Null);
    let cols = x.get("cols").cloned();
    let r = write("masters.stop_rule_save", &uid, |c| {
        let id = int_of(&sid).map_err(Fail::Value)?;
        tx(c, || {
            if do_reset {
                reset(c, id)?;
                return Ok(json!({"ok": true, "stopId": sid, "reset": true}));
            }
            let n = replace(c, id, &rows, cols.as_ref(), &uid)?;
            Ok(json!({"ok": true, "stopId": sid, "rows": n}))
        })
    });
    reply(r, FAIL)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sqlfn;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        sqlfn::register(&c).unwrap();
        c
    }

    #[test]
    fn tidy_keeps_conditional_rows_and_one_default_last() {
        let rows = json!([
            {"conditions": [], "count": 0, "action": "warn"},
            {"conditions": [{"field": "next.製造板厚", "op": "gt", "value": "1"}], "count": 2, "minutes": [10, 20], "action": "auto"},
            "garbage"
        ]);
        let t = tidy(&rows);
        assert_eq!(t.len(), 2);
        assert_eq!(t[0]["count"], json!(2));
        assert_eq!(t[1]["conditions"], json!([]));
        assert_eq!(tidy(&json!([])).len(), 1, "空なら既定の1行");
    }

    #[test]
    fn replace_reset_and_copy_round_trip() {
        let c = db();
        ensure(&c).unwrap();
        let rows =
            json!([{"conditions": [{"field": "chg.製造材質", "op": "eq", "value": "1"}], "count": 1, "minutes": [30], "action": "auto"}]);
        assert_eq!(replace(&c, 7, &rows, None, "u").unwrap(), 2);
        assert!(stored(&c, 7).unwrap().is_some());
        copy(&c, 7, 8, "u").unwrap();
        assert!(stored(&c, 8).unwrap().is_some(), "複製で表も写る");
        copy(&c, 99, 100, "u").unwrap();
        assert!(stored(&c, 100).unwrap().is_none(), "登録が無ければ何も作らない");
        reset(&c, 7).unwrap();
        assert!(stored(&c, 7).unwrap().is_none());
    }
}
