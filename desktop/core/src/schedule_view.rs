//! 予定の行を画面へ渡す形にする段（P5(g)・§9.690）。
//!
//! `backend/schedule_calc.py` の `_record_key`・`_entry_of_row`・`_assign_work_dates`（現場歴の日付）・`_copy_parent_times`・
//! `_finalize_actuals`／`_actual_view`（実績の見せ方）・`find_plan_target` を、同じ手順で答える。
//! 予定の行は JSON（`Value`）の並びで、手順の途中で行を書き換える。**まだ誰も呼ばない**。
//! 時刻の字はタイムゾーンの無い形だけ読む（`schedule_state::parse_dt`）。

use crate::pyish::{py_str, py_str_or_empty, py_strip, truthy};
use crate::schedule_actuals::{normalize_match_key, Key};
use crate::schedule_calendar::{resolve_shift_info, Row};
use crate::schedule_state::{parse_dt, JOIN_TIMES_FROM, MANUAL_END_FROM_INPUT};
use crate::schedule_strict::progress_caps;
use chrono::{Duration, NaiveDateTime};
use serde_json::{json, Value};

fn get<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(&Value::Null)
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    get(v, k).as_str().unwrap_or("")
}

fn cell(r: &[Value], i: usize) -> &Value {
    r.get(i).unwrap_or(&Value::Null)
}

/// Python の `a or b or c`: 最初の真の値、無ければ最後の値。
fn first_truthy<'a>(vs: &[&'a Value]) -> &'a Value {
    vs.iter().copied().find(|v| truthy(v)).or_else(|| vs.last().copied()).unwrap_or(&Value::Null)
}

fn or_empty_obj(v: &Value) -> Value {
    if truthy(v) {
        v.clone()
    } else {
        json!({})
    }
}

/// `_parse_dt(value)`: 空は `None`・読めなければ `Err`。
pub(crate) fn parse_value(v: &Value) -> Result<Option<NaiveDateTime>, String> {
    if !truthy(v) {
        return Ok(None);
    }
    match v {
        Value::String(s) => parse_dt(s),
        _ => Err("fromisoformat: argument must be str".into()),
    }
}

/// `DATETIME` 列の字（空は空・読めなければ `str(v)`）。
fn iso_cell(v: &Value) -> String {
    if truthy(v) {
        py_str(v)
    } else {
        String::new()
    }
}

/// 測定の記録と突き合わせる鍵（ロット番号・鋳造番号・製造材質）。欠ければ `None`。
pub fn record_key(detail: &Value, r: &[Value]) -> Option<Key> {
    let t = |a: &Value, b: &Value| py_strip(&py_str_or_empty(first_truthy(&[a, b]))).to_string();
    let lot = t(get(detail, "lotNo"), cell(r, 4));
    let cast = t(get(detail, "castingNo"), cell(r, 6));
    let mat = py_strip(&py_str_or_empty(get(detail, "mfgMaterial"))).to_string();
    if lot.is_empty() || cast.is_empty() || mat.is_empty() {
        return None;
    }
    Some([normalize_match_key(&json!(lot)), normalize_match_key(&json!(cast)), normalize_match_key(&json!(mat))])
}

/// 予定表の1行 → （予定, 明細）。明細が読めなければ空で続ける。
pub fn entry_of_row(r: &[Value]) -> (Value, Value) {
    let detail = match cell(r, 8) {
        v if !truthy(v) => json!({}),
        Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| json!({})),
        _ => json!({}),
    };
    let entry = json!({
        "id": cell(r, 0), "order": cell(r, 2), "kind": cell(r, 3), "lotNo": cell(r, 4), "inspectionNo": cell(r, 5), "castingNo": cell(r, 6),
        "title": cell(r, 7), "detail": detail, "fixedStart": cell(r, 9), "estimateMinutes": cell(r, 10),
        "storedState": cell(r, 11), "actualRecordId": cell(r, 12), "remark": cell(r, 13),
        "parentId": cell(r, 18),
        "createdBy": py_str_or_empty(cell(r, 19)), "createdPc": py_str_or_empty(cell(r, 20)),
        "updatedBy": py_str_or_empty(cell(r, 17)), "updatedPc": py_str_or_empty(cell(r, 21)),
        "createdAt": iso_cell(cell(r, 15)), "updatedAt": iso_cell(cell(r, 16)),
        "equipment": py_str_or_empty(cell(r, 1)),
    });
    (entry, detail)
}

pub(crate) fn minutes_between(a: NaiveDateTime, b: NaiveDateTime) -> f64 {
    (b - a).num_microseconds().expect("範囲内") as f64 / 1e6 / 60.0
}

/// `round(x, 1)`。
pub(crate) fn round1(x: f64) -> f64 {
    format!("{x:.1}").parse().unwrap_or(x)
}

/// 見積の分（数でなければ `Err`＝Python の `TypeError`）。
fn estimate_of(e: &Value) -> Result<Option<f64>, ()> {
    let holder = or_empty_obj(get(e, "estimate"));
    if !holder.is_object() {
        return Err(());
    }
    match get(&holder, "minutes").clone() {
        Value::Null => Ok(None),
        Value::Number(n) => Ok(n.as_f64()),
        Value::Bool(b) => Ok(Some(f64::from(u8::from(b)))),
        _ => Err(()),
    }
}

fn variance(mins: f64, est: Option<f64>) -> Value {
    est.map_or(Value::Null, |x| json!(round1(mins - x)))
}

/// 1行ぶんの実績（着手中は経過分・完了は所要と見積との差・手入力は出どころつき）。無ければ `Null`。
pub fn actual_view(e: &Value, actual: &Value, now: NaiveDateTime) -> Value {
    let state = text(e, "state");
    if state == "着手" && truthy(actual) && truthy(get(actual, "startAt")) {
        return match parse_value(get(actual, "startAt")) {
            Ok(Some(started)) => {
                json!({"startAt": get(actual, "startAt"), "endAt": null, "elapsedMinutes": round1(minutes_between(started, now).max(0.0)), "startFrom": py_str_or_empty(get(actual, "startFrom"))})
            }
            _ => json!({"startAt": get(actual, "startAt"), "endAt": null, "elapsedMinutes": null}),
        };
    }
    if state == "完了" && truthy(actual) && truthy(get(actual, "startAt")) && truthy(get(actual, "endAt")) {
        let body = || -> Result<Value, ()> {
            let started = parse_value(get(actual, "startAt")).ok().flatten().ok_or(())?;
            let ended = parse_value(get(actual, "endAt")).ok().flatten().ok_or(())?;
            let mins = minutes_between(started, ended).max(0.0);
            let est = estimate_of(e)?;
            Ok(
                json!({"startAt": get(actual, "startAt"), "endAt": get(actual, "endAt"), "minutes": round1(mins), "varianceMinutes": variance(mins, est)}),
            )
        };
        return body().unwrap_or(Value::Null);
    }
    if state == "完了" && actual.is_null() && truthy(get(e, "manual")) {
        let m = get(e, "manual");
        let body = || -> Result<Value, ()> {
            let started = parse_value(m.get("startAt").ok_or(())?).ok().flatten().ok_or(())?;
            let ended = parse_value(m.get("endAt").ok_or(())?).ok().flatten().ok_or(())?;
            let mins = round1(minutes_between(started, ended).max(0.0));
            let est = estimate_of(e)?;
            let end_from = first_truthy(&[get(m, "endFrom"), &json!(MANUAL_END_FROM_INPUT)]).clone();
            Ok(json!({
                "startAt": get(m, "startAt"), "endAt": get(m, "endAt"), "minutes": mins, "varianceMinutes": variance(mins, est),
                "source": first_truthy(&[get(m, "source"), &json!(MANUAL_END_FROM_INPUT)]), "endFrom": end_from,
                "manual": get(m, "endFrom").as_str() != Some(JOIN_TIMES_FROM), "by": first_truthy(&[get(m, "by"), &json!("")]),
            }))
        };
        return body().unwrap_or(Value::Null);
    }
    Value::Null
}

/// ⑦ 実績を画面へ渡す形にする（内部で使った控え `storedState`・`manual`・`equipment` は外す）。
pub fn finalize_actuals(entries: &mut [Value], now: NaiveDateTime) {
    for e in entries {
        let caps = progress_caps(e);
        e["progress"] = json!(caps);
        let actual = e.as_object_mut().and_then(|o| o.remove("actual")).unwrap_or(Value::Null);
        if let Some(o) = e.as_object_mut() {
            o.remove("storedState");
        }
        e["actual"] = actual_view(e, &actual, now);
        if let Some(o) = e.as_object_mut() {
            o.remove("manual");
            o.remove("equipment");
        }
        let id = first_truthy(&[get(&or_empty_obj(&actual), "id"), get(e, "actualRecordId")]).clone();
        e["actualRecordId"] = id;
    }
}

/// ⑥ 子ロットへ親の予定時刻を写す。
pub fn copy_parent_times(entries: &mut [Value]) {
    if !entries.iter().any(|e| !get(e, "parentId").is_null()) {
        return;
    }
    for i in 0..entries.len() {
        let pid = get(&entries[i], "parentId").clone();
        let Some(pi) = (0..entries.len()).rev().find(|&j| *get(&entries[j], "id") == pid) else { continue };
        let vals: Vec<Value> =
            ["plannedStart", "plannedEnd", "startsInMinutes", "shift", "workDate"].iter().map(|k| get(&entries[pi], k).clone()).collect();
        let off = if truthy(get(&entries[pi], "shiftDayOffset")) { get(&entries[pi], "shiftDayOffset").clone() } else { json!(0) };
        for (k, v) in ["plannedStart", "plannedEnd", "startsInMinutes", "shift", "workDate"].iter().zip(vals) {
            entries[i][*k] = v;
        }
        entries[i]["shiftDayOffset"] = off;
    }
}

/// ⑥ 現場歴の日付。行の代表時刻の決め方は画面の `rowTimeOf()` と同じ。読めない時刻は `Err`（Python は例外）。
pub fn assign_work_dates(entries: &mut [Value], specific: &[Row], global: &[Row]) -> Result<(), String> {
    for e in entries {
        let mut reference = get(e, "plannedStart").clone();
        if matches!(text(e, "state"), "完了" | "取消") {
            let a = or_empty_obj(get(e, "actual"));
            let m = or_empty_obj(get(e, "manual"));
            reference = first_truthy(&[get(&a, "startAt"), get(&a, "endAt"), get(&m, "startAt"), get(e, "finishedAt")]).clone();
        }
        let dt = if truthy(&reference) { parse_value(&reference)? } else { None };
        let Some(dt) = dt else {
            e["shiftDayOffset"] = json!(0);
            e["workDate"] = Value::Null;
            continue;
        };
        let (_, off) = resolve_shift_info(specific, global, Some(dt))?;
        e["shiftDayOffset"] = json!(off);
        e["workDate"] = json!((dt + Duration::days(off)).date().format("%Y-%m-%d").to_string());
    }
    Ok(())
}

fn strict_work(e: &Value) -> bool {
    text(e, "kind") == "作業" && get(e, "parentId").is_null()
}

/// 開始するロットの予定の行（計画外を除く親の作業）。IDがあればそれ、無ければロット番号＋鋳造番号＋製造材質、鍵が欠けていればロット番号が1本だけ合うとき。
pub fn find_plan_target(entries: &[Value], plan_id: &Value, lot_no: &Value, casting_no: &Value, mfg_material: &Value) -> Option<Value> {
    let work: Vec<&Value> = entries.iter().filter(|e| strict_work(e) && !truthy(get(e, "unplanned"))).collect();
    if !plan_id.is_null() && plan_id.as_str() != Some("") {
        return work.into_iter().find(|e| py_str(get(e, "id")) == py_str(plan_id)).cloned();
    }
    let lot = normalize_match_key(lot_no);
    if lot.is_empty() {
        return None;
    }
    let keys = |e: &Value| -> Key {
        let d = or_empty_obj(get(e, "detail"));
        [
            normalize_match_key(first_truthy(&[get(&d, "lotNo"), get(e, "lotNo")])),
            normalize_match_key(first_truthy(&[get(&d, "castingNo"), get(e, "castingNo")])),
            normalize_match_key(get(&d, "mfgMaterial")),
        ]
    };
    let (cast, mat) = (normalize_match_key(casting_no), normalize_match_key(mfg_material));
    if !cast.is_empty() && !mat.is_empty() {
        if let Some(h) = work.iter().find(|e| keys(e) == [lot.clone(), cast.clone(), mat.clone()]) {
            return Some((*h).clone());
        }
    }
    let same: Vec<&&Value> = work.iter().filter(|e| keys(e)[0] == lot).collect();
    (same.len() == 1).then(|| (*same[0]).clone())
}
