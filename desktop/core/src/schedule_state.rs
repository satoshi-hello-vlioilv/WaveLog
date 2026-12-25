//! 予定の行の状態と時刻の読み書きの純粋な部分（P5(c)・§9.686）。
//!
//! 消した `backend/schedule_calc.py` の `derive_state`・`saved_actual_source`（予定に保存した完了突合を読む）・`join_times`（突合の時刻を作業時間の形へ）・
//! `manual_times`／`manual_payload`（手で入れた実際の時刻を読む・検めて保存する形にする）を、同じ手順で答える。
//! ファイル・共有・「いま」を読まない（`manual_payload` の「いま」は引数）。
//!
//! 日時の字（`_parse_dt`）は `YYYY-MM-DD`・`YYYY-MM-DDTHH[:MM[:SS[.f]]]`（区切りは `T` か空白）。ブラウザが送る `Z` 終わり・`±HH[:MM]` つきの字は
//! Python と同じく端末の時刻（`chrono::Local`）へ直して読む（§9.723）。

use crate::pyish::{py_str_or_empty, py_strip, truthy};
use crate::schedule_calendar::minutes_to_us;
use chrono::{Duration, NaiveDate, NaiveDateTime, Timelike};
use serde_json::{json, Map, Value};

/// 確定した状態（`PLAN_TERMINAL_STATES`）。
pub const PLAN_TERMINAL_STATES: [&str; 2] = ["完了", "取消"];
/// 並べ替えのできる既定の状態（`PLAN_REORDERABLE_STATE`）。
pub const PLAN_REORDERABLE_STATE: &str = "予定";
/// 突合の時刻を作業時間に使うときの出どころ。
pub const JOIN_TIMES_FROM: &str = "実績データ";
pub const MANUAL_END_FROM_INPUT: &str = "手入力";
pub const MANUAL_END_FROM_ESTIMATE: &str = "見積";

fn get<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(&Value::Null)
}

/// 日時の字を読む（空なら `Ok(None)`・読めなければ `Err`）。
pub fn parse_dt(s: &str) -> Result<Option<NaiveDateTime>, String> {
    if s.is_empty() {
        return Ok(None);
    }
    let bad = || format!("Invalid isoformat string: '{s}'");
    let ascii_num = |t: &str| -> Option<u32> { (!t.is_empty() && t.bytes().all(|c| c.is_ascii_digit())).then(|| t.parse().ok()).flatten() };
    let head = s.get(..10).ok_or_else(bad)?;
    let hb = head.as_bytes();
    if hb[4] != b'-' || hb[7] != b'-' {
        return Err(bad());
    }
    let (y, mo, d) =
        (ascii_num(&head[..4]).ok_or_else(bad)?, ascii_num(&head[5..7]).ok_or_else(bad)?, ascii_num(&head[8..]).ok_or_else(bad)?);
    let date = NaiveDate::from_ymd_opt(y as i32, mo, d).filter(|_| y >= 1).ok_or_else(bad)?;
    let mut rest = s[10..].chars();
    if rest.next().is_none() {
        return Ok(date.and_hms_opt(0, 0, 0)); // 日付だけ
    }
    // 区切りは1字ならなんでもよい（Python 3.11 以降）。続きは `HH[:MM[:SS[.f]]]`
    let full = rest.as_str();
    // 時差（`Z`・`±HH`・`±HHMM`・`±HH:MM`）は時刻の後ろ。あれば UTC を挟んで端末の時刻へ直す
    let (time, offset) = match full.find(['Z', '+', '-']) {
        Some(i) if i >= 2 => (&full[..i], Some(parse_offset(&full[i..]).ok_or_else(bad)?)),
        _ => (full, None),
    };
    let b = time.as_bytes();
    if !matches!(b.len(), 2 | 5) && !(b.len() >= 8 && b[5] == b':') {
        return Err(bad());
    }
    if b.len() > 2 && b[2] != b':' {
        return Err(bad());
    }
    let h = ascii_num(time.get(..2).ok_or_else(bad)?).ok_or_else(bad)?;
    let mi = if b.len() >= 5 { ascii_num(time.get(3..5).ok_or_else(bad)?).ok_or_else(bad)? } else { 0 };
    let sec = if b.len() >= 8 { ascii_num(time.get(6..8).ok_or_else(bad)?).ok_or_else(bad)? } else { 0 };
    let mut us = 0;
    if b.len() > 8 {
        let frac = time.get(9..).ok_or_else(bad)?;
        if b[8] != b'.' || frac.is_empty() || !frac.bytes().all(|c| c.is_ascii_digit()) {
            return Err(bad());
        }
        us = frac.chars().chain(std::iter::repeat('0')).take(6).collect::<String>().parse::<u32>().map_err(|_| bad())?;
    }
    let naive = date.and_hms_micro_opt(h, mi, sec, us).ok_or_else(bad)?;
    match offset {
        None => Ok(Some(naive)),
        Some(secs) => {
            use chrono::TimeZone;
            let utc = naive.checked_sub_signed(Duration::seconds(secs)).ok_or_else(bad)?;
            Ok(Some(chrono::Local.from_utc_datetime(&utc).naive_local()))
        }
    }
}

/// 時差の字（`Z`・`+09`・`+0900`・`+09:00`・`+09:00:30`）を秒へ。
fn parse_offset(t: &str) -> Option<i64> {
    if t == "Z" {
        return Some(0);
    }
    let sign = match t.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let digits: String = t[1..].chars().filter(|c| *c != ':').collect();
    if !digits.bytes().all(|c| c.is_ascii_digit()) || ![2, 4, 6].contains(&digits.len()) {
        return None;
    }
    let part = |i: usize| digits.get(i..i + 2).map_or(Some(0), |x| x.parse::<i64>().ok());
    let (h, m, sec) = (part(0)?, part(2)?, part(4)?);
    (h < 24 && m < 60 && sec < 60).then_some(sign * (h * 3600 + m * 60 + sec))
}

/// 分までの字（`isoformat(timespec='minutes')`）。
fn iso_min(dt: NaiveDateTime) -> String {
    dt.format("%Y-%m-%dT%H:%M").to_string()
}

fn floor_minute(dt: NaiveDateTime) -> NaiveDateTime {
    dt.with_second(0).and_then(|d| d.with_nanosecond(0)).expect("秒を 0 にできる")
}

/// §7.4。計画者が明示的に確定した完了／取消は実績突合より優先する。`actual` が無ければ `None`。
pub fn derive_state(stored: &Value, actual: Option<&Value>) -> Value {
    if let Value::String(s) = stored {
        if PLAN_TERMINAL_STATES.contains(&s.as_str()) {
            return stored.clone();
        }
    }
    let base = || if truthy(stored) { stored.clone() } else { json!(PLAN_REORDERABLE_STATE) };
    match actual {
        None => base(),
        Some(a) if crate::schedule_actuals::record_finished(a) => json!("完了"),
        Some(a) if truthy(get(a, "startAt")) => json!("着手"),
        Some(_) => base(),
    }
}

/// 予定に保存した完了突合（`[実績JSON]`）を読む。読めない・空・辞書でなければ `None`。
/// 保存の形は2つ: 素の行そのもの（古い形）と、完了時刻・定義名を添えた入れ物（`values`）。
pub fn saved_actual_source(stored: &Value) -> Option<Value> {
    if !truthy(stored) {
        return None;
    }
    let saved: Value = serde_json::from_str(stored.as_str()?).ok()?;
    let obj = saved.as_object().filter(|o| !o.is_empty())?;
    let values = match obj.get("values") {
        Some(v) if v.is_object() => v.clone(),
        _ => saved.clone(),
    };
    let text_or_null = |k: &str| {
        let t = py_str_or_empty(get(&saved, k));
        if t.is_empty() {
            Value::Null
        } else {
            json!(t)
        }
    };
    Some(json!({
        "values": values,
        "finishedAt": text_or_null("finishedAt"),
        "startedAt": text_or_null("startedAt"),
        "joinName": py_str_or_empty(get(&saved, "joinName")),
        "finishWhen": py_str_or_empty(get(&saved, "finishWhen")),
    }))
}

/// 突合が持ち帰った開始・完了の時刻を、作業時間の形（手で入れた時刻と同じ形）にする。両方読めて終わりが始まりより前でないときだけ。
pub fn join_times(entry: &Value) -> Option<Value> {
    let (st, en) = (get(entry, "startedAt"), get(entry, "finishedAt"));
    if !truthy(st) || !truthy(en) {
        return None;
    }
    let (a, b) = (parse_dt(st.as_str()?).ok()??, parse_dt(en.as_str()?).ok()??);
    if b < a {
        return None;
    }
    let name = py_str_or_empty(get(entry, "finishedBy"));
    Some(json!({
        "startAt": iso_min(floor_minute(a)),
        "endAt": iso_min(floor_minute(b)),
        "endFrom": JOIN_TIMES_FROM,
        "source": if name.is_empty() { JOIN_TIMES_FROM.to_string() } else { format!("{JOIN_TIMES_FROM}（{name}）") },
        "by": name,
    }))
}

/// その測定の記録は作業時間（開始と終了）がそろっているか。そろっていなければ、人が入れた時刻のほうを使う（§9.847）。
pub fn has_times(actual: &Value) -> bool {
    truthy(get(actual, "startAt")) && truthy(get(actual, "endAt"))
}

/// `[手入力実績JSON]` を読む。無い・読めない・開始か終了が無いなら `None`。
pub fn manual_times(raw: &Value) -> Option<Value> {
    if !truthy(raw) {
        return None;
    }
    let m: Value = serde_json::from_str(raw.as_str()?).ok()?;
    (m.is_object() && truthy(get(&m, "startAt")) && truthy(get(&m, "endAt"))).then_some(m)
}

fn minute_of(v: &Value, what: &str) -> Result<NaiveDateTime, String> {
    let text = py_str_or_empty(v);
    match parse_dt(py_strip(&text)) {
        Ok(Some(dt)) => Ok(floor_minute(dt)),
        _ => Err(format!("{what}の時刻を読めません（例: 2026-09-26T08:30）。")),
    }
}

fn mdhm(dt: NaiveDateTime) -> String {
    dt.format("%m-%d %H:%M").to_string()
}

/// `timedelta(minutes=x)`（負の値は符号を外して丸める）。
pub(crate) fn minutes_delta(x: f64) -> Duration {
    let us = if x < 0.0 { -minutes_to_us(-x) } else { minutes_to_us(x) };
    Duration::microseconds(us)
}

/// `timedelta(seconds=x)`（同じ丸め）。
pub(crate) fn seconds_delta(x: f64) -> Duration {
    let us =
        if x < 0.0 { -crate::schedule_calendar::unit_to_us(-x, 1_000_000) } else { crate::schedule_calendar::unit_to_us(x, 1_000_000) };
    Duration::microseconds(us)
}

/// `isoformat(timespec='minutes')`。
pub(crate) fn iso_minutes(dt: NaiveDateTime) -> String {
    iso_min(dt)
}

/// 画面から来た開始・終了を検めて保存する形にする（分単位）。保存する時刻（`at`）は呼び手が足す。
/// 終了が空なら「開始だけ」＝開始＋見積（登録済みの時間）で終わる。終わりが始まりより前・未来の時刻は断る。
pub fn manual_payload(start: &Value, end: &Value, estimate: &Value, uid: &str, pc: &str, now: NaiveDateTime) -> Result<Value, String> {
    let st = minute_of(start, "開始")?;
    let (en, end_from) = if end.is_null() || end.as_str() == Some("") {
        let Some(est) = estimate.as_f64() else {
            return Err("見積の分が分からないため、終了の時刻も入れてください。".into());
        };
        (st + minutes_delta(est), MANUAL_END_FROM_ESTIMATE)
    } else {
        (minute_of(end, "終了")?, MANUAL_END_FROM_INPUT)
    };
    if en < st {
        return Err(format!("終わりが始まりより前です（開始 {}・終了 {}）。終了を開始より後にしてください。", mdhm(st), mdhm(en)));
    }
    if st > now + Duration::minutes(1) {
        return Err(format!("開始が未来の時刻です（{}）。終わった作業の時刻を入れてください。", mdhm(st)));
    }
    let secs = (en - st).num_microseconds().expect("範囲内") as f64 / 1e6;
    let mut m = Map::new();
    m.insert("startAt".into(), json!(iso_min(st)));
    m.insert("endAt".into(), json!(iso_min(en)));
    m.insert("endFrom".into(), json!(end_from));
    m.insert("minutes".into(), json!((secs / 60.0).round_ties_even() as i64));
    m.insert("by".into(), json!(uid));
    m.insert("pc".into(), json!(pc));
    Ok(Value::Object(m))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn a_zone_is_turned_into_local_time() {
        let local = |utc: NaiveDateTime| chrono::Local.from_utc_datetime(&utc).naive_local();
        let utc = NaiveDate::from_ymd_opt(2026, 12, 12).unwrap().and_hms_milli_opt(16, 53, 46, 824).unwrap();
        assert_eq!(parse_dt("2026-12-12T16:53:46.824Z").unwrap(), Some(local(utc)), "Z は UTC");
        let nine = utc - Duration::hours(9);
        assert_eq!(parse_dt("2026-12-12T16:53:46.824+09:00").unwrap(), Some(local(nine)));
        assert_eq!(parse_dt("2026-12-12T16:53:46.824+0900").unwrap(), Some(local(nine)));
        assert_eq!(parse_dt("2026-12-12T16:53:46.824+09").unwrap(), Some(local(nine)));
        assert!(parse_dt("2026-12-12T16:53:46Zx").is_err() && parse_dt("2026-12-12T16:53:46+9").is_err());
        assert_eq!(parse_dt("2026-12-12T16:53").unwrap().unwrap().to_string(), "2026-12-12 16:53:00", "時差が無ければそのまま");
    }
}
