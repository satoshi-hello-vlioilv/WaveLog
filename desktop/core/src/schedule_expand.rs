//! 予定の展開の全体（P5(k)・§9.694）。
//!
//! `backend/schedule_calc.py` の `_expand_plan_with` を、段ごとの Rust（`schedule_plan`・`schedule_settle`・`schedule_unplanned`・
//! `schedule_strict`・`schedule_placer`・`schedule_view`・`schedule_lookback`）を**同じ順に呼ぶだけ**で答える。
//! DB・共有・換算係数のモデルを読むもの（見積・実績の突合・運用モード・換算係数）は**呼び手が値か関数で渡す**。**まだ誰も呼ばない**。

use crate::lot_identity::Conf;
use crate::schedule_actuals::Index;
use crate::schedule_calendar::{iso, Row};
use crate::schedule_lookback::{history_from, history_mode};
use crate::schedule_placer::{finish_join_missing_note, place_all, Estimate};
use crate::schedule_plan::{plan_entries, Lookup};
use crate::schedule_settle::settle_rows;
use crate::schedule_strict::strict_top;
use crate::schedule_unplanned::unplanned_entries;
use crate::schedule_view::{assign_work_dates, copy_parent_times, finalize_actuals};
use chrono::NaiveDateTime;
use serde_json::{json, Value};

/// 厳密モードの運用モードの字（`schedule_calc.RUN_MODE_STRICT`）。
pub const RUN_MODE_STRICT: &str = "strict";

/// 展開に渡す材料。読む必要のあるもの（DB・共有）は呼び手が用意する。
pub struct Inputs<'a> {
    pub rows: &'a [Vec<Value>],
    pub index: &'a Index,
    pub conf: &'a Conf,
    pub lookup: Lookup<'a>,
    pub estimate: Estimate<'a>,
    pub equipment: &'a Value,
    pub now: NaiveDateTime,
    pub specific_cal: &'a [Row],
    pub global_cal: &'a [Row],
    pub specific_shift: &'a [Row],
    pub global_shift: &'a [Row],
    /// さかのぼりの種類（`None` なら制限しない扱いの既定の時間をそのまま使う）。
    pub history: Option<&'a Value>,
    /// 計画外実績をさかのぼる時間（`None` は null）。`history` があれば上書きされる。
    pub history_hours: Value,
    pub include_unplanned: bool,
    /// `read_equipment_run_mode()` の答え。
    pub run_mode: &'a Value,
    /// `load_factor.get_model()` の答え（無ければ `None`）。
    pub load_factor_model: Option<&'a Value>,
    /// 設備停止を終わらせる時刻の字（`None` は現在時刻）。
    pub at: Option<&'a str>,
}

fn get<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(&Value::Null)
}

fn round3(x: f64) -> f64 {
    format!("{x:.3}").parse().unwrap_or(x)
}

/// 換算係数の要約（`loadFactor`）。
fn load_factor_info(model: Option<&Value>) -> Value {
    let Some(m) = model else { return Value::Null };
    let sigma = get(m, "sigmaLog").as_f64().unwrap_or(0.0);
    json!({"basis": get(m, "basis"), "n": get(m, "n"), "sigmaLog": round3(sigma), "calculatedAt": get(m, "calculatedAt")})
}

/// 予定の行を時刻へ展開する。戻り値は `{entries, warnings, anchor, anchorRounded, loadFactor, historyKey, historyFrom, historyHours, runMode, strictTop}`。
pub fn expand_plan(i: &Inputs) -> Result<Value, String> {
    let mut history_hours = i.history_hours.clone();
    let mut history_from_at: Option<NaiveDateTime> = None;
    let mut history_note = String::new();
    if let Some(h) = i.history {
        let (at, hours, note) = history_from(h, i.now, i.specific_shift, i.global_shift)?;
        history_from_at = at;
        history_hours = json!(hours);
        history_note = note;
    }
    let mut warnings: Vec<String> = Vec::new();

    let (mut entries, matched) = plan_entries(i.rows, i.index, i.conf, i.lookup);
    if let Some(n) = finish_join_missing_note(&entries) {
        warnings.push(n);
    }

    let minutes_of = |e: &Value| get(&(i.estimate)(e), "minutes").as_f64().unwrap_or(0.0);
    settle_rows(&mut entries, i.now, &minutes_of, i.at)?;

    if i.include_unplanned {
        let (running, done) = unplanned_entries(i.index, i.equipment, &matched, i.now, &history_hours)?;
        let mut all = running;
        all.append(&mut entries);
        all.extend(done);
        entries = all;
    }
    let strict_top_v = if i.run_mode.as_str() == Some(RUN_MODE_STRICT) { strict_top(&entries).unwrap_or(Value::Null) } else { Value::Null };

    let placed = place_all(&mut entries, i.now, i.specific_cal, i.global_cal, i.specific_shift, i.global_shift, i.estimate)?;
    warnings.extend(placed.warnings);

    assign_work_dates(&mut entries, i.specific_shift, i.global_shift)?;
    copy_parent_times(&mut entries);
    finalize_actuals(&mut entries, i.now);

    if !history_note.is_empty() {
        warnings.push(history_note);
    }
    Ok(json!({
        "entries": entries,
        "warnings": warnings,
        "anchor": iso(placed.anchor),
        "anchorRounded": placed.anchor_note,
        "loadFactor": load_factor_info(i.load_factor_model),
        "historyKey": match i.history { Some(h) => json!(history_mode(h).key), None => Value::Null },
        "historyFrom": history_from_at.map(iso),
        "historyHours": history_hours,
        "runMode": i.run_mode,
        "strictTop": strict_top_v,
    }))
}
