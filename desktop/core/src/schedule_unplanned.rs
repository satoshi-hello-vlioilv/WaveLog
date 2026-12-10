//! 計画外の実績の合成と、「完了にならない理由」（P5(d)・§9.687）。
//!
//! `backend/schedule_calc.py` の `unplanned_entries`（予定に載っていないのに実績が上がっている記録を、作業スケジュール上でも「作業中」「完了」として
//! 見せる合成の行・§9.33）と `advance_note`（予定が完了に繰り上がらない理由・§9.462）・`_unplanned_detail` を、同じ手順で答える。
//! 実績の索引（`schedule_actuals::Index`）と「いま」を引数で受ける。ファイル・共有は読まない。**まだ誰も呼ばない**。

use crate::pyish::{py_float, py_str_or_empty, py_strip, truthy};
use crate::schedule_actuals::{normalize_match_key, record_finished, Index};
use crate::schedule_calendar::unit_to_us;
use crate::schedule_state::parse_dt;
use crate::textnorm::normalize_equipment_name;
use chrono::{Duration, NaiveDateTime};
use serde_json::{json, Map, Value};

/// 合成の行の ID の頭（`UNPLANNED_ID_PREFIX`）。
pub const UNPLANNED_ID_PREFIX: &str = "actual:";

fn get<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(&Value::Null)
}

fn or_else<'a>(a: &'a Value, b: &'a Value) -> &'a Value {
    if truthy(a) {
        a
    } else {
        b
    }
}

/// 合成の行の `detail`。「内容」欄と換算係数が参照する名前のキーだけを、測定データの `basic` から拾う。
pub fn unplanned_detail(basic: &Value) -> Value {
    let mut m = Map::new();
    for k in
        ["lotNo", "castingNo", "inspectionNo", "mfgMaterial", "mfgTemper", "purposeName", "customer", "delivery", "orderNo", "equipment"]
    {
        let v = get(basic, k);
        if !v.is_null() && !py_strip(&crate::pyish::py_str(v)).is_empty() {
            m.insert(k.into(), v.clone());
        }
    }
    Value::Object(m)
}

/// 「ロット番号だけ → 記録の並び」（3項目の突合で当たらなかった理由を言うためだけに使う）。
pub fn lot_index(index: &Index) -> Vec<(String, Vec<&Value>)> {
    let mut out: Vec<(String, Vec<&Value>)> = Vec::new();
    for e in index {
        match out.iter_mut().find(|(k, _)| *k == e.key[0]) {
            Some((_, l)) => l.push(&e.latest),
            None => out.push((e.key[0].clone(), vec![&e.latest])),
        }
    }
    out
}

fn text(v: &Value) -> String {
    py_strip(&py_str_or_empty(v)).to_string()
}

/// 完了にならない（繰り上がらない）理由。直せば完了になる行にだけ付く。無ければ `None`。
pub fn advance_note(entry: &Value, detail: &Value, lots: &[(String, Vec<&Value>)]) -> Option<Value> {
    if py_str_or_empty(get(entry, "kind")) != "作業" || !get(entry, "parentId").is_null() {
        return None;
    }
    if get(entry, "state").as_str() != Some("予定") || truthy(get(entry, "unplanned")) {
        return None;
    }
    let lot = normalize_match_key(or_else(get(detail, "lotNo"), get(entry, "lotNo")));
    let done: Vec<&Value> = if lot.is_empty() {
        Vec::new()
    } else {
        lots.iter().find(|(k, _)| *k == lot).map(|(_, l)| l.iter().copied().filter(|a| record_finished(a)).collect()).unwrap_or_default()
    };
    if !done.is_empty() {
        let mut a = done[0];
        for x in &done[1..] {
            if py_str_or_empty(get(x, "updatedAt")) > py_str_or_empty(get(a, "updatedAt")) {
                a = x;
            }
        }
        let basic = if truthy(get(a, "basic")) { get(a, "basic").clone() } else { json!({}) };
        let plan = [
            ("castingNo", "鋳造番号", or_else(get(detail, "castingNo"), get(entry, "castingNo"))),
            ("mfgMaterial", "製造材質", get(detail, "mfgMaterial")),
        ];
        let mut bad = Vec::new();
        for (k, label, pv) in plan {
            let (pv, av) = (text(pv), text(get(&basic, k)));
            if normalize_match_key(&json!(pv)) != normalize_match_key(&json!(av)) || pv.is_empty() {
                bad.push(format!(
                    "{label}（予定: {}／測定: {}）",
                    if pv.is_empty() { "空" } else { &pv },
                    if av.is_empty() { "空" } else { &av }
                ));
            }
        }
        if !bad.is_empty() {
            return Some(json!({
                "code": "recordMismatch",
                "label": "測定済み・不一致",
                "text": format!("このロットの測定データは完了していますが、{}が予定と一致しないため完了にできません。予定は「ロット番号・鋳造番号・製造材質」の3つが測定データとそろって一致したときに完了になります。", bad.join("・")),
            }));
        }
    }
    let reason = py_str_or_empty(get(entry, "missingReason"));
    if get(entry, "missingFromWork").is_null() && !reason.is_empty() && !reason.contains("完了突合の設定がありません") {
        return Some(
            json!({"code": "finishUnknown", "label": "完了判定できず", "text": format!("仕掛から消えたかどうかを判定できません: {reason}")}),
        );
    }
    None
}

/// `float(history_hours)`（読めなければ `None`）。
fn hours_of(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::String(s) => py_float(s),
        _ => None,
    }
}

fn delta_hours(x: f64) -> Duration {
    let us = if x < 0.0 { -unit_to_us(-x, 3_600_000_000) } else { unit_to_us(x, 3_600_000_000) };
    Duration::microseconds(us)
}

fn read_dt(v: &Value) -> Result<Option<NaiveDateTime>, String> {
    let t = py_str_or_empty(v);
    parse_dt(&t)
}

/// 時刻つきの行（並べ替えの材料）。
type Timed = (NaiveDateTime, Value);

/// 予定の行に紐づかない実績から合成の行を作る。`matched` はすでに予定の行が突合に使った鍵。
/// 戻り値は（作業中の行・完了の行）。完了の行は `history_hours`（無ければ作らない）さかのぼった分だけ。
pub fn unplanned_entries(
    index: &Index,
    equipment: &Value,
    matched: &[[String; 3]],
    now: NaiveDateTime,
    history_hours: &Value,
) -> Result<(Vec<Value>, Vec<Value>), String> {
    let target = normalize_equipment_name(equipment);
    let cutoff = if history_hours.is_null() { None } else { hours_of(history_hours).map(|h| now - delta_hours(h)) };
    let mut running: Vec<Timed> = Vec::new();
    let mut done: Vec<Timed> = Vec::new();
    for e in index {
        let a = &e.latest;
        if matched.contains(&e.key) || !truthy(get(a, "startAt")) {
            continue;
        }
        if normalize_equipment_name(get(a, "equipment")) != target {
            continue;
        }
        let basic = if truthy(get(a, "basic")) { get(a, "basic").clone() } else { json!({}) };
        let mut full = a.as_object().cloned().unwrap_or_default();
        full.insert("history".into(), Value::Array(e.history.clone()));
        let t = |k: &str| json!(py_str_or_empty(get(&basic, k)));
        let s = |k: &str| json!(py_str_or_empty(get(a, k)));
        let mut m = Map::new();
        m.insert("id".into(), json!(format!("{UNPLANNED_ID_PREFIX}{}", py_str_or_empty(get(a, "id")))));
        m.insert("order".into(), Value::Null);
        m.insert("kind".into(), json!("作業"));
        m.insert("lotNo".into(), t("lotNo"));
        m.insert("inspectionNo".into(), t("inspectionNo"));
        m.insert("castingNo".into(), t("castingNo"));
        m.insert("title".into(), json!(""));
        m.insert("detail".into(), unplanned_detail(&basic));
        m.insert("fixedStart".into(), Value::Null);
        m.insert("estimateMinutes".into(), Value::Null);
        m.insert("storedState".into(), Value::Null);
        m.insert("actualRecordId".into(), get(a, "id").clone());
        m.insert("remark".into(), json!(""));
        m.insert("unplanned".into(), json!(true));
        m.insert("actual".into(), Value::Object(full));
        for k in ["createdBy", "createdPc", "updatedBy", "updatedPc"] {
            m.insert(k.into(), s(k));
        }
        m.insert("createdAt".into(), or_else(get(a, "createdAt"), &json!("")).clone());
        m.insert("updatedAt".into(), or_else(get(a, "updatedAt"), &json!("")).clone());
        if record_finished(a) {
            let Some(cutoff) = cutoff else { continue };
            let ended = match read_dt(or_else(get(a, "endAt"), &json!("")))? {
                Some(t) => Some(t),
                None => read_dt(or_else(get(a, "startAt"), &json!("")))?,
            };
            match ended {
                Some(t) if t >= cutoff => {
                    m.insert("state".into(), json!("完了"));
                    done.push((t, Value::Object(m)));
                }
                _ => {}
            }
        } else {
            m.insert("state".into(), json!("着手"));
            running.push((read_dt(get(a, "startAt"))?.unwrap_or(now), Value::Object(m)));
        }
    }
    running.sort_by_key(|x| x.0);
    done.sort_by_key(|x| x.0);
    Ok((running.into_iter().map(|x| x.1).collect(), done.into_iter().map(|x| x.1).collect()))
}
