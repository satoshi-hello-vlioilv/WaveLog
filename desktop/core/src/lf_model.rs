//! 換算係数のモデルを作る側（P5(y)・§9.708）。
//!
//! `backend/load_factor.py` の `completed_training_rows`（完了した測定の記録から学習に使う行を集める）と
//! `_compute_model`（設備ごと → 全設備まとめ の順で `_fit`）を、測定バックアップの行（`merge_backup_rows` の答え）から作る。
//! 推定の計算そのもの（`load_factor::fit`）は §9.682。**読むだけ・キャッシュは持たない・まだ誰も呼ばない**。

use crate::finish_columns::iso_raw;
use crate::load_factor::fit;
use crate::pyish::{py_str, truthy};
use crate::textnorm::normalize_equipment_name;
use serde_json::{json, Value};

/// これ未満の有効な記録しかない設備は、全設備まとめのモデルを使う（`config.MIN_SAMPLES`）。
pub const MIN_SAMPLES: usize = 20;

fn get<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(&Value::Null)
}

/// Python の `x or {}` のあとの `.get` ——真で辞書でない値は `AttributeError`（ここでは Err）。
fn dict_of<'a>(v: &'a Value, empty: &'a Value, what: &str) -> Result<&'a Value, String> {
    if !truthy(v) {
        Ok(empty)
    } else if v.is_object() {
        Ok(v)
    } else {
        Err(format!("{what} が辞書ではありません"))
    }
}

/// 記録の設備名（`_record_equipment`）。
fn record_equipment(payload: &Value, empty: &Value) -> Result<String, String> {
    let settings = dict_of(get(payload, "settings"), empty, "settings")?;
    for v in [get(settings, "registeredEquipment"), get(payload, "registeredEquipment")] {
        if truthy(v) {
            return Ok(crate::pyish::py_strip(&py_str(v)).to_string());
        }
    }
    let basic = dict_of(get(payload, "basic"), empty, "basic")?;
    let e = get(basic, "equipment");
    Ok(if truthy(e) { crate::pyish::py_strip(&py_str(e)).to_string() } else { String::new() })
}

/// 2つの日時の差の分（素どうし・時差つきどうしだけ引ける。混ざると Python は `TypeError`＝Err）。
fn minutes_between(start: &str, end: &str) -> Result<Option<f64>, String> {
    let (Some((s, so)), Some((e, eo))) = (iso_raw(start), iso_raw(end)) else { return Ok(None) };
    let micros = match (so, eo) {
        (None, None) => (e - s).num_microseconds(),
        (Some(a), Some(b)) => (e - s).num_microseconds().map(|d| d - (i64::from(b) - i64::from(a)) * 1_000_000),
        _ => return Err("can't subtract offset-naive and offset-aware datetimes".into()),
    };
    Ok(micros.map(|us| us as f64 / 1e6 / 60.0))
}

/// 学習に使う実績を集める（状態が「完了」・開始と終了が読めて差が正・設備名が空でない）。`equipment` が真ならその設備だけ。
pub fn completed_training_rows(rows: &[Value], equipment: &Value) -> Result<Vec<Value>, String> {
    let empty = json!({});
    let no_payload = json!("{}");
    let mut out = Vec::new();
    for row in rows {
        let raw = get(row, "payload");
        let text = if truthy(raw) { raw } else { &no_payload };
        let Some(payload) = text.as_str().and_then(|t| serde_json::from_str::<Value>(t).ok()) else { continue };
        if !truthy(&payload) {
            continue;
        }
        if !payload.is_object() {
            return Err("payload が辞書ではありません".into());
        }
        if get(&payload, "status").as_str() != Some("完了") {
            continue;
        }
        let wt = dict_of(get(&payload, "workTime"), &empty, "workTime")?;
        let (start, end) = (get(wt, "startAt"), get(wt, "endAt"));
        if !truthy(start) || !truthy(end) {
            continue;
        }
        let (Some(ss), Some(es)) = (start.as_str(), end.as_str()) else { continue };
        let Some(minutes) = minutes_between(ss, es)? else { continue };
        if minutes <= 0.0 {
            continue;
        }
        let eq = record_equipment(&payload, &empty)?;
        if eq.is_empty() {
            continue;
        }
        if truthy(equipment) && normalize_equipment_name(&json!(eq)) != normalize_equipment_name(equipment) {
            continue;
        }
        let basic = get(&payload, "basic");
        let basic = if truthy(basic) { basic.clone() } else { json!({}) };
        let settings = dict_of(get(&payload, "settings"), &empty, "settings")?;
        let lot_src = |v: &Value| if truthy(v) { Some(py_str(v)) } else { None };
        if !basic.is_object() {
            return Err("basic が辞書ではありません".into());
        }
        let lot = lot_src(get(&basic, "lotNo")).or_else(|| lot_src(get(&payload, "lotNo"))).unwrap_or_default();
        out.push(
            json!({"minutes": minutes, "equipment": eq, "basic": basic, "crewSize": get(settings, "crewSize"), "lot": lot, "at": start}),
        );
    }
    Ok(out)
}

/// 換算係数のモデル（`_compute_model`）。その設備の実績が `MIN_SAMPLES` 以上ならその設備、足りなければ全設備まとめ
/// （係数はまとめ・基準 `T0` はその設備に実績があればその設備の物）。作れなければ `None`。`calculated_at` は呼び手が渡す。
pub fn compute_model(rows: &[Value], equipment: &Value, calculated_at: &str) -> Result<Option<Value>, String> {
    let stamp = |m: Option<Value>| {
        m.map(|mut m| {
            m["calculatedAt"] = json!(calculated_at);
            m
        })
    };
    let own = stamp(fit(&completed_training_rows(rows, equipment)?));
    if let Some(o) = &own {
        if o["n"].as_u64().unwrap_or(0) as usize >= MIN_SAMPLES {
            let mut m = o.clone();
            m["basis"] = json!("equipment");
            m["equipment"] = equipment.clone();
            return Ok(Some(m));
        }
    }
    let Some(mut model) = stamp(fit(&completed_training_rows(rows, &Value::Null)?)) else { return Ok(None) };
    model["equipment"] = equipment.clone();
    if let Some(o) = own.filter(|o| o["n"].as_u64().unwrap_or(0) > 0) {
        model["T0"] = o["T0"].clone();
    }
    model["basis"] = json!("pooled");
    Ok(Some(model))
}
