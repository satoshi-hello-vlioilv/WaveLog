//! 予定を1本ずつ時刻へ置く段（P5(j)・§9.693）。
//!
//! `backend/schedule_calc.py` の `_finish_join_missing_note`・`_plan_anchor`・`_Placer`（展開の④起点・⑤置く）を、同じ手順で答える。
//! 見積（`resolve_estimate`・設備停止マスタと換算係数を読む）は**呼び手が関数で渡す**。それ以外は稼働カレンダー・勤務形態の行と
//! 時刻だけで決まる。予定の行は JSON（`Value`）で、手順の途中で書き換える。**まだ誰も呼ばない**。
//! 時刻の字はタイムゾーンの無い形だけ読む（`schedule_view::parse_value`）。明細が辞書でない行は想定しない。

use crate::pyish::{py_str, truthy};
use crate::schedule_calendar::{
    consume_minutes, frame_target, iso, minutes_to_us, resolve_shift_info, round_up, snap_to_working, Row, SlotTimeline, HORIZON_CAP_DAYS,
    MAX_HORIZON_DAYS,
};
use crate::schedule_state::PLAN_TERMINAL_STATES;
use crate::schedule_view::{minutes_between, parse_value, round1};
use chrono::{Duration, NaiveDateTime};
use serde_json::{json, Value};

/// 予定の起点を丸める単位（分）。
pub const ANCHOR_ROUND_MIN: i64 = 5;
const REORDERABLE: &str = "予定";

/// 見積（予定の行 → `{minutes, source, low, high, sigmaLog, base, factors}`）。
pub type Estimate<'a> = &'a dyn Fn(&Value) -> Value;

fn get<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(&Value::Null)
}

fn text(v: &Value, k: &str) -> String {
    get(v, k).as_str().unwrap_or("").to_string()
}

fn text_or_empty(v: &Value) -> String {
    if truthy(v) {
        py_str(v)
    } else {
        String::new()
    }
}

fn is_terminal(e: &Value) -> bool {
    PLAN_TERMINAL_STATES.contains(&text(e, "state").as_str())
}

/// 完了突合が無いことは全行に共通。行ではなく1回だけ言う。
pub fn finish_join_missing_note(entries: &[Value]) -> Option<String> {
    let hit = entries.iter().any(|e| {
        text(e, "kind") == "作業"
            && text(e, "state") == REORDERABLE
            && get(e, "parentId").is_null()
            && text_or_empty(get(e, "missingReason")).contains("完了突合の設定がありません")
    });
    hit.then(|| {
        "完了突合が登録されていないため、仕掛から消えたロットを完了にできません（測定データで完了したロットだけが繰り上がります）。\
         「マスタ管理 > クエリ結合」で用途「完了突合」を1件登録すると、消えたロットも完了になります。"
            .to_string()
    })
}

/// ④ 起点（最初の予定を置く時刻）を決める。戻り値は（起点, 丸めた記録 or Null, 着手中の行の添字）。
/// 着手中の作業があれば、その中でいちばん早い開始。無ければ稼働帯へ繰り上げ、5分刻みへ切り上げる（切り上げた先が稼働帯の外なら丸めない）。
pub fn plan_anchor(
    entries: &[Value],
    now: NaiveDateTime,
    tl: &mut SlotTimeline,
    warnings: &mut Vec<String>,
) -> Result<(NaiveDateTime, Value, Vec<usize>), String> {
    let mut ongoing = Vec::new();
    let mut starts = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        if is_terminal(e) || text(e, "state") != "着手" {
            continue;
        }
        let actual = get(e, "actual");
        if truthy(actual) && truthy(get(actual, "startAt")) {
            if let Some(s) = parse_value(get(actual, "startAt"))? {
                ongoing.push(i);
                starts.push(s);
            }
        }
    }
    if let Some(min) = starts.iter().min() {
        return Ok((*min, Value::Null, ongoing));
    }
    let (anchor, _) = snap_to_working(now, tl)?;
    let Some(mut anchor) = anchor else {
        warnings.push("稼働カレンダー上、直近の稼働開始時刻を特定できませんでした。".to_string());
        return Ok((now, Value::Null, ongoing));
    };
    let mut note = Value::Null;
    let snapped = round_up(anchor, ANCHOR_ROUND_MIN);
    if snapped != anchor {
        let (back, _) = snap_to_working(snapped, tl)?;
        if back == Some(snapped) {
            note = json!({"from": iso(anchor), "to": iso(snapped), "unitMinutes": ANCHOR_ROUND_MIN});
            anchor = snapped;
        }
    }
    Ok((anchor, note, ongoing))
}

/// ⑤ 予定を1本ずつ時刻へ置く。`cursor`（次に置ける時刻・空は稼働帯が尽きた）と打ち切りの印を持ち回る。
pub struct Placer<'a> {
    est: Estimate<'a>,
    now: NaiveDateTime,
    specific_shift: &'a [Row],
    global_shift: &'a [Row],
    pub warnings: Vec<String>,
    pub cursor: Option<NaiveDateTime>,
    truncated: bool,
}

impl<'a> Placer<'a> {
    pub fn new(
        est: Estimate<'a>,
        now: NaiveDateTime,
        specific_shift: &'a [Row],
        global_shift: &'a [Row],
        warnings: Vec<String>,
        anchor: NaiveDateTime,
    ) -> Self {
        Self { est, now, specific_shift, global_shift, warnings, cursor: Some(anchor), truncated: false }
    }

    fn shift(&self, at: NaiveDateTime) -> Result<Value, String> {
        Ok(resolve_shift_info(self.specific_shift, self.global_shift, Some(at))?.0.unwrap_or(Value::Null))
    }

    fn no_room(&mut self, e: &Value, tl: &SlotTimeline) {
        self.warnings.push(format!("予定ID {} は稼働カレンダー上、{}日先までに置ける稼働帯がありません。", py_str(get(e, "id")), tl.days));
    }

    fn no_time(e: &mut Value) {
        for k in ["plannedStart", "plannedEnd", "startsInMinutes", "estimate", "shift"] {
            e[k] = Value::Null;
        }
        e["reorderable"] = json!(false);
        e["spansNonWorking"] = json!(false);
        e["overdueMinutes"] = json!(0);
    }

    /// 1本を置く。`ongoing`は着手中（現在時刻から置き直す）の行か。
    pub fn place(&mut self, e: &mut Value, ongoing: bool, tl: &mut SlotTimeline) -> Result<(), String> {
        if !get(e, "parentId").is_null() || is_terminal(e) {
            Self::no_time(e);
            return Ok(());
        }
        let est = (self.est)(e);
        let kind = text(e, "kind");
        if self.cursor.is_none() && kind != "コメント" && !ongoing {
            self.unplaced(e, &est, tl)
        } else if kind == "枠" {
            self.frame(e, &est, tl)
        } else if kind == "コメント" {
            self.comment(e, &est)
        } else if ongoing {
            self.ongoing(e, &est, tl)
        } else {
            self.timed(e, &est, tl)
        }
    }

    fn with_minutes(est: &Value, minutes: Value) -> Value {
        let mut v = est.clone();
        v["minutes"] = minutes;
        v
    }

    fn frame_block(e: &Value, target: Option<NaiveDateTime>, gap: Value, reached: bool, note: &str) -> Value {
        let detail = if truthy(get(e, "detail")) { get(e, "detail").clone() } else { json!({}) };
        json!({"date": text_or_empty(get(&detail, "frameDate")), "shift": text_or_empty(get(&detail, "frameShift")),
               "note": text_or_empty(get(&detail, "frameNote")), "target": target.map_or(Value::Null, |t| json!(iso(t))),
               "gapMinutes": gap, "reached": reached, "warning": note})
    }

    fn frame(&mut self, e: &mut Value, est: &Value, tl: &mut SlotTimeline) -> Result<(), String> {
        let cursor = self.cursor.ok_or("起点がありません")?;
        let (target, note) = frame_target(get(e, "detail"), self.specific_shift, self.global_shift)?;
        let mut at = cursor;
        if let Some(t) = target.filter(|t| *t > cursor) {
            match snap_to_working(t, tl)?.0 {
                None => {
                    at = t;
                    self.warnings.push(format!(
                        "予定ID {} の枠は稼働カレンダー上、{}日先までに置ける稼働帯がありません。",
                        py_str(get(e, "id")),
                        tl.days
                    ));
                }
                Some(s) => at = s,
            }
        }
        let gap = minutes_between(cursor, at).max(0.0);
        e["plannedStart"] = json!(iso(at));
        e["plannedEnd"] = e["plannedStart"].clone();
        e["startsInMinutes"] = json!(round1(minutes_between(self.now, at)));
        e["estimate"] = Self::with_minutes(est, json!(0.0));
        e["reorderable"] = json!(text(e, "state") == REORDERABLE);
        e["spansNonWorking"] = json!(false);
        e["overdueMinutes"] = json!(0);
        e["shift"] = self.shift(at)?;
        e["frame"] = Self::frame_block(e, target, json!(round1(gap)), gap <= 0.0, &note);
        if !note.is_empty() {
            self.warnings.push(format!("予定ID {}: {}", py_str(get(e, "id")), note));
        }
        self.cursor = Some(at);
        Ok(())
    }

    fn unplaced(&mut self, e: &mut Value, est: &Value, tl: &SlotTimeline) -> Result<(), String> {
        let frame = text(e, "kind") == "枠";
        for k in ["plannedStart", "plannedEnd", "startsInMinutes", "shift"] {
            e[k] = Value::Null;
        }
        e["estimate"] = if frame { Self::with_minutes(est, json!(0.0)) } else { Self::with_minutes(est, get(est, "minutes").clone()) };
        e["reorderable"] = json!(text(e, "state") == REORDERABLE);
        e["spansNonWorking"] = json!(false);
        e["overdueMinutes"] = json!(0);
        if frame {
            let (target, note) = frame_target(get(e, "detail"), self.specific_shift, self.global_shift)?;
            e["frame"] = Self::frame_block(e, target, Value::Null, false, &note);
        }
        self.no_room(e, tl);
        Ok(())
    }

    fn comment(&mut self, e: &mut Value, est: &Value) -> Result<(), String> {
        let at = self.cursor;
        e["plannedStart"] = at.map_or(Value::Null, |t| json!(iso(t)));
        e["plannedEnd"] = e["plannedStart"].clone();
        e["startsInMinutes"] = at.map_or(Value::Null, |t| json!(round1(minutes_between(self.now, t))));
        e["estimate"] = Self::with_minutes(est, json!(0.0));
        e["reorderable"] = json!(text(e, "state") == REORDERABLE);
        e["spansNonWorking"] = json!(false);
        e["overdueMinutes"] = json!(0);
        e["shift"] = match at {
            Some(t) => self.shift(t)?,
            None => Value::Null,
        };
        Ok(())
    }

    fn ongoing(&mut self, e: &mut Value, est: &Value, tl: &mut SlotTimeline) -> Result<(), String> {
        let now = self.now;
        let actual = get(e, "actual");
        let started = if truthy(actual) { parse_value(get(actual, "startAt"))? } else { None }.unwrap_or(now);
        let elapsed = minutes_between(started, now).max(0.0);
        let minutes = get(est, "minutes").as_f64().unwrap_or(0.0);
        e["plannedStart"] = json!(iso(started));
        let end = if text(e, "kind") == "設備停止" { now.max(started + Duration::microseconds(minutes_to_us(minutes))) } else { now };
        e["plannedEnd"] = json!(iso(end));
        e["ongoing"] = json!(true);
        e["startsInMinutes"] = json!(round1(minutes_between(now, started)));
        e["estimate"] = Self::with_minutes(est, json!(round1(minutes)));
        e["reorderable"] = json!(false);
        e["spansNonWorking"] = json!(false);
        e["overdueMinutes"] = json!(round1((elapsed - minutes).max(0.0)));
        e["shift"] = self.shift(started)?;
        self.cursor = Some(snap_to_working(end, tl)?.0.unwrap_or(now));
        Ok(())
    }

    fn timed(&mut self, e: &mut Value, est: &Value, tl: &mut SlotTimeline) -> Result<(), String> {
        let minutes = get(est, "minutes").as_f64().unwrap_or(0.0);
        let mut cursor = self.cursor.ok_or("起点がありません")?;
        let fixed = if truthy(get(e, "fixedStart")) { parse_value(get(e, "fixedStart")).ok().flatten() } else { None };
        let mut overdue = 0.0;
        let mut resume_from = None;
        if let Some(f) = fixed {
            if f < cursor {
                overdue = minutes_between(f, cursor);
                resume_from = Some(cursor);
            }
            cursor = f;
        }
        let snapped = snap_to_working(cursor, tl)?.0;
        self.cursor = snapped;
        if snapped.is_none() {
            self.truncated = true;
        }
        let Some(start) = snapped.filter(|_| !self.truncated) else {
            return self.unplaced(e, est, tl);
        };
        let (end, spans, _) = consume_minutes(start, minutes, tl)?;
        let Some(end) = end else {
            self.truncated = true;
            e["plannedStart"] = json!(iso(start));
            e["plannedEnd"] = Value::Null;
            e["startsInMinutes"] = json!(round1(minutes_between(self.now, start)));
            e["estimate"] = Self::with_minutes(est, json!(minutes));
            e["reorderable"] = json!(text(e, "state") == REORDERABLE);
            e["spansNonWorking"] = json!(spans);
            e["overdueMinutes"] = json!(round1(overdue));
            e["shift"] = self.shift(start)?;
            self.no_room(e, tl);
            return Ok(());
        };
        e["plannedStart"] = json!(iso(start));
        e["plannedEnd"] = json!(iso(end));
        let mut next = end;
        if let Some(r) = resume_from.filter(|r| *r > next) {
            next = r;
        }
        self.cursor = Some(next);
        e["startsInMinutes"] = json!(round1(minutes_between(self.now, start)));
        e["estimate"] = Self::with_minutes(est, json!(round1(minutes)));
        e["reorderable"] = json!(text(e, "state") == REORDERABLE && !truthy(get(e, "unplanned")));
        e["spansNonWorking"] = json!(spans);
        e["overdueMinutes"] = json!(round1(overdue));
        e["shift"] = self.shift(start)?;
        Ok(())
    }
}

/// 展開の④⑤（起点を決めて、全部の行を置く）。戻り値は（警告・起点・丸めた記録・着手中の行の添字・稼働帯の日数・伸ばした回数）。
pub struct Placed {
    pub warnings: Vec<String>,
    pub anchor: NaiveDateTime,
    pub anchor_note: Value,
    pub ongoing: Vec<usize>,
    pub days: i64,
    pub grown: i64,
}

#[allow(clippy::too_many_arguments)]
pub fn place_all(
    entries: &mut [Value],
    now: NaiveDateTime,
    specific_cal: &[Row],
    global_cal: &[Row],
    specific_shift: &[Row],
    global_shift: &[Row],
    est: Estimate,
) -> Result<Placed, String> {
    let mut tl = SlotTimeline::new(specific_cal, global_cal, now.date(), MAX_HORIZON_DAYS, HORIZON_CAP_DAYS)?;
    let mut warnings = Vec::new();
    let (anchor, anchor_note, ongoing) = plan_anchor(entries, now, &mut tl, &mut warnings)?;
    let mut placer = Placer::new(est, now, specific_shift, global_shift, warnings, anchor);
    for (i, e) in entries.iter_mut().enumerate() {
        placer.place(e, ongoing.contains(&i), &mut tl)?;
    }
    Ok(Placed { warnings: placer.warnings, anchor, anchor_note, ongoing, days: tl.days, grown: tl.grown })
}
