//! 換算係数のモデルを作る側（P5(y)・§9.708）。
//!
//! 消した `backend/load_factor.py` の `completed_training_rows`（完了した測定の記録から学習に使う行を集める）と
//! `_compute_model`（設備ごと → 全設備まとめ の順で `_fit`）を、測定バックアップの行（`merge_backup_rows` の答え）から作る。
//! 推定の計算そのもの（`load_factor::fit`）は §9.682。**読むだけ・キャッシュは持たない**（いつも今の記録から作る）。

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

/// 設備の実績だけのモデル（`own`）と全設備まとめ（`pooled`・要るときだけ作る）から、使うモデルを決める（`_compute_model`）。
/// その設備の実績が `MIN_SAMPLES` 以上ならその設備、足りなければ全設備まとめ（係数はまとめ・基準 `T0` はその設備に実績があればその設備の物）。
fn choose(
    own: Option<Value>,
    pooled: impl FnOnce() -> Result<Option<Value>, String>,
    equipment: &Value,
    calculated_at: &str,
) -> Result<Option<Value>, String> {
    let count = |m: &Value| m["n"].as_u64().unwrap_or(0) as usize;
    let (mut model, basis) = match own {
        Some(o) if count(&o) >= MIN_SAMPLES => (o, "equipment"),
        own => {
            let Some(mut all) = pooled()? else { return Ok(None) };
            if let Some(o) = own.filter(|o| count(o) > 0) {
                all["T0"] = o["T0"].clone();
            }
            (all, "pooled")
        }
    };
    model["calculatedAt"] = json!(calculated_at);
    model["equipment"] = equipment.clone();
    model["basis"] = json!(basis);
    Ok(Some(model))
}

/// 1つの設備の換算係数のモデル。作れなければ `None`。`calculated_at` は呼び手が渡す。
pub fn compute_model(rows: &[Value], equipment: &Value, calculated_at: &str) -> Result<Option<Value>, String> {
    let own = fit(&completed_training_rows(rows, equipment)?);
    choose(own, || Ok(fit(&completed_training_rows(rows, &Value::Null)?)), equipment, calculated_at)
}

/// 何台もの設備のモデルを、記録を1回だけ読んで作る（俯瞰ボード）。答えは1台ずつの [`compute_model`] と同じ。
pub struct Models<'a> {
    all: Vec<Value>,
    pooled: std::cell::OnceCell<Option<Value>>,
    calculated_at: &'a str,
}

impl<'a> Models<'a> {
    pub fn new(rows: &[Value], calculated_at: &'a str) -> Result<Self, String> {
        Ok(Models { all: completed_training_rows(rows, &Value::Null)?, pooled: Default::default(), calculated_at })
    }

    pub fn of(&self, equipment: &Value) -> Option<Value> {
        let want = normalize_equipment_name(equipment);
        let own: Vec<Value> = self.all.iter().filter(|r| normalize_equipment_name(&r["equipment"]) == want).cloned().collect();
        let pooled = || Ok(self.pooled.get_or_init(|| fit(&self.all)).clone());
        choose(fit(&own), pooled, equipment, self.calculated_at).unwrap_or(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 何台もまとめて作る道と1台ずつ作る道が同じ答え（実績の足りる・足りない・無い設備）。
    #[test]
    fn many_at_once_equals_one_by_one() {
        let row = |i: usize| {
            let eq = if i.is_multiple_of(4) { "設備Ｂ" } else { "設備A" };
            let p = json!({"status": "完了", "workTime": {"startAt": "2026-12-01T08:00:00", "endAt": format!("2026-12-01T09:{:02}:00", i % 50)},
                           "basic": {"purposeName": if i.is_multiple_of(2) { "x" } else { "y" }}, "settings": {"registeredEquipment": eq}});
            json!({"payload": p.to_string()})
        };
        let rows: Vec<Value> = (0..40).map(row).collect();
        let models = Models::new(&rows, "T").unwrap();
        for eq in ["設備A", "設備B", "設備C"] {
            let eq = json!(eq);
            let one = compute_model(&rows, &eq, "T").unwrap();
            assert!(one.is_some());
            assert_eq!(models.of(&eq), one);
        }
        assert_eq!(Models::new(&[], "T").unwrap().of(&json!("設備A")), None);
    }
}
