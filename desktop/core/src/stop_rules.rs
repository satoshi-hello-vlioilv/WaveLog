//! 設備停止の挿入条件（停止内容ごとの判定表）の読み書き（§9.750・§9.781）。
//!
//! 整え方は判定表の共通の部品（`rule_cells`）。**この表を書くのはここの1か所**。
//! 判定そのものは画面（`WL.ruleCells.firstRule()`）の1本で、ここは**保存の前に整える**だけ。読む口は `stop_read`（[`all`] を呼ぶ）。

use crate::master_http::{blank, body_of, int_of, reply, tx, user_id, write};
use crate::pyish::{py_float, py_str, py_str_or_empty, truthy};
use crate::rule_cells;
use crate::table_def::Fail;
use crate::{Ask, Reply};
use rusqlite::{params, Connection};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

pub const TABLE: &str = "設備停止挿入条件マスタ";
/// 列の群（鍵・接頭辞・呼び名・説明・型・選択肢）。**顔ぶれはここ1箇所**（画面は [`vocab`] を読むだけ）。
type Set = (&'static str, &'static str, &'static str, &'static str, &'static str, &'static [&'static str]);
const SETS: [Set; 4] = [
    ("prev", "prev.", "前のロット", "境目の前（先に流す）ロットの値", "auto", &[]),
    ("next", "next.", "後ろのロット", "境目の後ろ（次に流す）ロットの値", "auto", &[]),
    ("chg", "chg.", "変わったか", "前のロットと後ろのロットで値が「変わる」か「同じ」か", "choice", &["変わる", "同じ"]),
    ("diff", "diff.", "差（後ろ−前）", "後ろのロットの値から前のロットの値を引いた数（どちらかが数でなければ空）", "num", &[]),
];
/// 式（§9.590）の名前の頭。
const FORMULA_PREFIXES: [(&str, &str); 2] = [("前.", "前のロット"), ("後.", "後ろのロット")];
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

/// この表が受ける列か（4つの群＋仕掛の列名）。
fn field_ok(f: &str) -> bool {
    SETS.iter().any(|set| rule_cells::prefixed_field(&json!(f), set.1))
}

/// 画面へ渡す語彙（列の群・答えの選び方・比べ方・上限・式の名前の頭）。
pub(crate) fn vocab() -> Value {
    let sets: Vec<Value> =
        SETS.iter().map(|(k, p, l, d, t, o)| json!({"key": k, "prefix": p, "label": l, "desc": d, "kind": t, "options": o})).collect();
    let ops: Vec<Value> =
        rule_cells::RULE_OPS.iter().map(|(o, l)| json!({"op": o, "label": l, "two": rule_cells::RULE_OPS_2.contains(o)})).collect();
    let heads: Vec<Value> = FORMULA_PREFIXES.iter().map(|(p, l)| json!({"prefix": p, "label": l})).collect();
    json!({"sets": sets, "actions": [{"key": "warn", "label": "知らせる"}, {"key": "auto", "label": "自動で入れる"}], "ops": ops,
           "countMax": COUNT_MAX, "minutesMax": MINUTES_MAX, "formulaPrefixes": heads})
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
            Value::Array(if formula.is_empty() {
                rule_cells::normalize_conditions(r.get("conditions").unwrap_or(&Value::Null), &field_ok)
            } else {
                Vec::new()
            }),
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

/// 表の列の並び（保存した並び＋条件にあるのに並びに無い列）。
fn cols_of(stored: &Value, rows: &[Map<String, Value>]) -> Vec<String> {
    rule_cells::table_cols(stored, &Value::Array(rows.iter().cloned().map(Value::Object).collect()), &field_ok)
}

/// 1つの停止内容の表を丸ごと置き換える。戻り値は行数。
pub fn replace(c: &Connection, stop_id: i64, rows: &Value, cols: Option<&Value>, uid: &str) -> Result<usize, Fail> {
    ensure(c)?;
    let t = tidy(rows);
    let cj = serde_json::to_string(&cols_of(cols.unwrap_or(&Value::Null), &t)).unwrap_or_else(|_| "[]".into());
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

/// 停止内容ごとの保存済みの表（行と列・まだ整えていない）。登録が無い停止内容は入らない。
fn stored(c: &Connection) -> Result<BTreeMap<i64, (Vec<Value>, Value)>, Fail> {
    let mut out: BTreeMap<i64, (Vec<Value>, Value)> = BTreeMap::new();
    if !crate::master::has_table(c, TABLE)? {
        return Ok(out);
    }
    // 後から足した列（列の並び・式）は、無ければ空として読む
    let have = crate::master::columns(c, TABLE)?;
    let col = |n: &str| if have.iter().any(|h| h == n) { format!("[{n}]") } else { "''".into() };
    let sql = format!(
        "SELECT [停止理由ID],[条件JSON],[挿入数],[時間JSON],[動作],[備考],{},{},{} FROM [{TABLE}] WHERE [有効] IS NULL OR [有効]<>0 ORDER BY [停止理由ID],[表示順],[条件ID]",
        col("列JSON"),
        col("式"),
        col("組立JSON")
    );
    for r in crate::filter_preset::fetch(c, &sql, vec![], 9)? {
        let Some(id) = r[0].as_i64() else { continue };
        let build = loads(&r[8], false);
        // 列の並びは表の最初の行が持つ
        out.entry(id).or_insert_with(|| (Vec::new(), loads(&r[6], true))).0.push(json!({
            "conditions": loads(&r[1], true), "formula": py_str_or_empty(&r[7]),
            "build": if build.as_object().is_some_and(|o| !o.is_empty()) { build } else { Value::Null },
            "count": r[2], "minutes": loads(&r[3], true), "action": r[4], "note": py_str_or_empty(&r[5]),
        }));
    }
    Ok(out)
}

/// 停止理由ID → 画面へ渡す表（`{rows, cols, stored:true}`・整えた形）。
pub(crate) fn all(c: &Connection) -> Result<BTreeMap<i64, Value>, Fail> {
    let one = |(id, (rows, cols)): (i64, (Vec<Value>, Value))| {
        let t = tidy(&Value::Array(rows));
        let cols = cols_of(&cols, &t);
        (id, json!({"rows": t, "cols": cols, "stored": true}))
    };
    Ok(stored(c)?.into_iter().map(one).collect())
}

/// 停止内容を複製したときに表も写す（「持っているもの全部」）。登録が無ければ何もしない。
pub fn copy(c: &Connection, src: i64, dst: i64, uid: &str) -> Result<(), Fail> {
    if let Some((rows, cols)) = stored(c)?.remove(&src) {
        replace(c, dst, &Value::Array(rows), Some(&cols), uid)?;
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
        assert!(stored(&c).unwrap().contains_key(&7));
        copy(&c, 7, 8, "u").unwrap();
        assert!(stored(&c).unwrap().contains_key(&8), "複製で表も写る");
        copy(&c, 99, 100, "u").unwrap();
        assert!(!stored(&c).unwrap().contains_key(&100), "登録が無ければ何も作らない");
        reset(&c, 7).unwrap();
        assert!(!stored(&c).unwrap().contains_key(&7));
    }
}
