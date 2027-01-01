//! 作業カレンダー（稼働帯・勤務の判定・時刻の繰り上げ）の純粋な計算（P5・§9.684）。
//!
//! 消した `backend/schedule_calc.py` の「稼働カレンダー: 優先順位の解決」の部分と、予定を時刻へ置くときに使う道具
//! （`SlotTimeline`・`snap_to_working`・`consume_minutes`・`_round_up`）を、同じ手順で答える。
//! 受け取った行と時刻だけで決まる（ファイル・共有・「いま」を読まない）。
//!
//! 行は `schedule_repo.calendar_rows()` / `shift_rows()` のタプル列（JSON では配列）:
//! - 稼働カレンダー: `[カレンダーID, 設備名, 区分, 曜日, 日付, 稼働, 開始時刻, 終了時刻, 表示順, 有効]`
//! - 勤務形態: `[勤務ID, 設備名, 名称, 開始時刻, 終了時刻, 表示順, 有効, 日付補正]`
//!
//! 読めない時刻・日付は Python では例外（ValueError）。ここでは `Err`（呼び手が同じ扱いにする）。
//! 日付の字は `YYYY-MM-DD` だけ読む（Python 3.11 以降の `date.fromisoformat` は `YYYYMMDD` 等も読むが、画面が書くのは1つの形）。

use crate::pyish::{py_int_str, py_str, py_strip, truthy};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use serde_json::{json, Value};

pub const MAX_HORIZON_DAYS: i64 = 60;
pub const HORIZON_GROW_FACTOR: i64 = 4;
pub const HORIZON_CAP_DAYS: i64 = 1830;
/// 勤務形態の日付補正の既定（`schedule_repo.SHIFT_DAYOFF_DEFAULT`）。
pub const SHIFT_DAYOFF_DEFAULT: i64 = -1;

pub type Row = Vec<Value>;
pub type Slot = (NaiveDateTime, NaiveDateTime);

pub(crate) fn cell(r: &[Value], i: usize) -> &Value {
    r.get(i).unwrap_or(&Value::Null)
}

/// `"HH:MM"` を（時, 分）へ（`str(s or '00:00').split(':')`・`int()`）。
pub(crate) fn parse_hm(v: &Value) -> Result<(i64, i64), String> {
    let s = if truthy(v) { py_str(v) } else { "00:00".to_string() };
    let refused = || format!("時刻「{s}」を読めません（マスタ管理の「勤務体系」か「稼働カレンダー」で、時:分 の形へ直してください）");
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() != 2 {
        return Err(refused());
    }
    match (py_int_str(parts[0]), py_int_str(parts[1])) {
        (Some(h), Some(m)) => Ok((h, m)),
        _ => Err(refused()),
    }
}

pub(crate) fn hm_time(h: i64, m: i64) -> Result<NaiveTime, String> {
    if !(0..24).contains(&h) || !(0..60).contains(&m) {
        return Err(format!("時刻 {h}:{m} は範囲外です"));
    }
    NaiveTime::from_hms_opt(h as u32, m as u32, 0).ok_or_else(|| "時刻が範囲外です".to_string())
}

/// 日付 d の `HH:MM` を時刻へ。24時以上は翌日（`24:00`＝翌日の0時）。
fn to_dt(d: NaiveDate, hm: &Value) -> Result<NaiveDateTime, String> {
    let (h, m) = parse_hm(hm)?;
    if h >= 24 {
        let next = d.succ_opt().ok_or("日付が範囲外です")?;
        return Ok(next.and_time(hm_time(h - 24, m)?));
    }
    Ok(d.and_time(hm_time(h, m)?))
}

fn rows_by_kind(rows: &[Row]) -> (Vec<&Row>, Vec<&Row>) {
    let kind = |r: &&Row, k: &str| cell(r, 2).as_str() == Some(k);
    (rows.iter().filter(|r| kind(r, "曜日")).collect(), rows.iter().filter(|r| kind(r, "特異日")).collect())
}

fn working(r: &[Value]) -> bool {
    let v = cell(r, 5);
    v.is_null() || truthy(v)
}

fn same_num(v: &Value, n: i64) -> bool {
    v.as_f64() == Some(n as f64)
}

/// §5.2 の優先順位（特異日 > 設備別の曜日 > 全設備既定の曜日）で日付 d の稼働帯 `[(開始, 終了)]`。
/// 設備・全体とも1件も無ければ24時間稼働、設定はあるが該当が無ければ空（休業）。
pub fn working_slots_for_date(specific: &[Row], global: &[Row], d: NaiveDate) -> Vec<(Value, Value)> {
    if specific.is_empty() && global.is_empty() {
        return vec![(json!("00:00"), json!("24:00"))];
    }
    let date_str = d.format("%Y-%m-%d").to_string();
    let wd = d.weekday().num_days_from_sunday() as i64; // 日=0..土=6（DB の曜日）
    let (spec_w, spec_d) = rows_by_kind(specific);
    let (glob_w, glob_d) = rows_by_kind(global);
    let pick = |a: &[&Row], b: &[&Row], hit: &dyn Fn(&Row) -> bool| -> Vec<(Value, Value)> {
        let first: Vec<&&Row> = a.iter().filter(|r| hit(r)).collect();
        let hits = if first.is_empty() { b.iter().filter(|r| hit(r)).collect() } else { first };
        hits.iter().filter(|r| working(r)).map(|r| (cell(r, 6).clone(), cell(r, 7).clone())).collect()
    };
    let is_date = |r: &Row| cell(r, 4).as_str() == Some(date_str.as_str());
    let is_wd = |r: &Row| same_num(cell(r, 3), wd);
    // 該当する行があれば（稼働が0でも）その行の答えで止まる（上の優先順位を飛び越えない）
    if spec_d.iter().any(|r| is_date(r)) || glob_d.iter().any(|r| is_date(r)) {
        return pick(&spec_d, &glob_d, &is_date);
    }
    if spec_w.iter().any(|r| is_wd(r)) || glob_w.iter().any(|r| is_wd(r)) {
        return pick(&spec_w, &glob_w, &is_wd);
    }
    vec![]
}

/// 日付 d の稼働帯を絶対時刻で。開始 >= 終了は翌日またぎ。
pub fn slots_for_date_abs(specific: &[Row], global: &[Row], d: NaiveDate) -> Result<Vec<Slot>, String> {
    working_slots_for_date(specific, global, d)
        .iter()
        .map(|(s, e)| {
            let (start, mut end) = (to_dt(d, s)?, to_dt(d, e)?);
            if end <= start {
                end += Duration::days(1);
            }
            Ok((start, end))
        })
        .collect()
}

fn int_of(v: &Value) -> Result<i64, String> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f.trunc() as i64)).ok_or_else(|| "日付補正を読めません".to_string()),
        Value::Bool(b) => Ok(*b as i64),
        Value::String(s) => py_int_str(s).ok_or_else(|| format!("日付補正「{s}」を読めません")),
        _ => Err("日付補正を読めません".to_string()),
    }
}

/// §5.5 の勤務形態。dt の時刻（日付は見ない）が該当する勤務の（名称, 日付補正）。該当が無ければ（None, 0）。
/// 終了 <= 開始は日またぎ。**日付補正は「またいだ後の時間帯」にだけ当てる**（§9.195）。
pub fn resolve_shift_info(specific: &[Row], global: &[Row], dt: Option<NaiveDateTime>) -> Result<(Option<Value>, i64), String> {
    let Some(dt) = dt else { return Ok((None, 0)) };
    let rows = if specific.is_empty() { global } else { specific };
    let t = dt.time();
    for r in rows {
        if r.len() < 5 {
            return Err("勤務形態の行の列が足りません".to_string());
        }
        let (sh, sm) = parse_hm(cell(r, 3))?;
        let (eh, em) = parse_hm(cell(r, 4))?;
        let (start_t, end_t) = (hm_time(sh.rem_euclid(24), sm)?, hm_time(eh.rem_euclid(24), em)?);
        let off = match r.get(7) {
            Some(v) if !v.is_null() => int_of(v)?,
            _ => SHIFT_DAYOFF_DEFAULT,
        };
        let name = Some(cell(r, 2).clone());
        if eh * 60 + em <= sh * 60 + sm {
            if t >= start_t {
                return Ok((name, 0));
            }
            if t < end_t {
                return Ok((name, off));
            }
        } else if start_t <= t && t < end_t {
            return Ok((name, 0));
        }
    }
    Ok((None, 0))
}

fn parse_iso_date(s: &str) -> Option<NaiveDate> {
    let b = s.as_bytes();
    let ok = b.len() == 10 && b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() });
    if !ok {
        return None;
    }
    NaiveDate::from_ymd_opt(s[0..4].parse().ok()?, s[5..7].parse().ok()?, s[8..10].parse().ok()?)
}

fn text_of(v: &Value) -> String {
    if truthy(v) {
        py_strip(&py_str(v)).to_string()
    } else {
        String::new()
    }
}

/// 枠（空の日付・直）の行き先を実時刻へ。戻り値は（時刻 or None, 理由）。
/// 直を選んでいない枠は0:00。直の名前が見つからなければ0:00へ落とし、理由を返す（黙ってその日の頭にしない）。
pub fn frame_target(detail: &Value, specific: &[Row], global: &[Row]) -> Result<(Option<NaiveDateTime>, String), String> {
    let get = |k: &str| detail.get(k).cloned().unwrap_or(Value::Null);
    let d = text_of(&get("frameDate"));
    if d.is_empty() {
        return Ok((None, "枠に日付が入っていません。".to_string()));
    }
    let Some(day) = parse_iso_date(&d) else {
        return Ok((None, format!("枠の日付「{d}」を読めません。")));
    };
    let midnight = day.and_time(NaiveTime::MIN);
    let name = text_of(&get("frameShift"));
    if name.is_empty() {
        return Ok((Some(midnight), String::new()));
    }
    let rows = if specific.is_empty() { global } else { specific };
    for r in rows {
        if text_of(cell(r, 2)) == name {
            return Ok((Some(to_dt(day, cell(r, 3))?), String::new()));
        }
    }
    Ok((Some(midnight), format!("勤務「{name}」が勤務形態マスタにありません。その日の頭として扱いました。")))
}

/// from_date の前日から from_date＋horizon＋1日までの稼働帯を、時系列に並べて隣り合う帯をつないだ絶対時刻の並び。
pub fn build_slot_timeline(specific: &[Row], global: &[Row], from: NaiveDate, horizon_days: i64) -> Result<Vec<Slot>, String> {
    let mut out: Vec<Slot> = vec![];
    let mut d = from - Duration::days(1);
    let end_d = from + Duration::days(horizon_days + 1);
    while d <= end_d {
        out.extend(slots_for_date_abs(specific, global, d)?);
        d += Duration::days(1);
    }
    out.sort();
    let mut merged: Vec<Slot> = vec![];
    for (s, e) in out {
        match merged.last_mut() {
            Some(last) if s <= last.1 => last.1 = last.1.max(e),
            _ => merged.push((s, e)),
        }
    }
    Ok(merged)
}

/// 稼働帯の並び。**足りなくなったら自分で伸びる**（§9.291）。上限に達したら伸ばさない。
pub struct SlotTimeline<'a> {
    specific: &'a [Row],
    global: &'a [Row],
    from: NaiveDate,
    pub cap_days: i64,
    pub days: i64,
    pub grown: i64,
    pub slots: Vec<Slot>,
}

impl<'a> SlotTimeline<'a> {
    pub fn new(specific: &'a [Row], global: &'a [Row], from: NaiveDate, horizon_days: i64, cap_days: i64) -> Result<Self, String> {
        let days = std::cmp::max(1, if horizon_days == 0 { MAX_HORIZON_DAYS } else { horizon_days });
        let slots = build_slot_timeline(specific, global, from, days)?;
        Ok(Self { specific, global, from, cap_days: std::cmp::max(horizon_days, cap_days), days, grown: 0, slots })
    }

    /// 日数を増やして組み直す。伸ばせたら true。
    pub fn grow(&mut self) -> Result<bool, String> {
        if self.days >= self.cap_days {
            return Ok(false);
        }
        self.days = std::cmp::min(self.cap_days, std::cmp::max(self.days + 1, self.days * HORIZON_GROW_FACTOR));
        self.slots = build_slot_timeline(self.specific, self.global, self.from, self.days)?;
        self.grown += 1;
        Ok(true)
    }
}

/// dt を `minutes` 分の刻みへ切り上げる。ちょうど刻みの上ならそのまま。0 や負は丸めない。
pub fn round_up(dt: NaiveDateTime, minutes: i64) -> NaiveDateTime {
    if minutes <= 0 {
        return dt;
    }
    let base = dt.with_second(0).and_then(|d| d.with_nanosecond(0)).unwrap_or(dt);
    let over = (dt - base).num_microseconds().unwrap_or(0);
    let rem = base.minute() as i64 % minutes;
    if rem == 0 && over <= 0 {
        return base;
    }
    let add = (minutes - rem) % minutes;
    base + Duration::minutes(if add == 0 { minutes } else { add })
}

/// cursor が稼働帯の中ならそのまま、外ならその時点以降で最も早い稼働開始へ繰り上げる。
/// 戻り値は（新 cursor or None＝打ち切り, 待ちが発生したか）。並びの終わりまで来たら伸ばして探し直す。
pub fn snap_to_working(cursor: NaiveDateTime, tl: &mut SlotTimeline) -> Result<(Option<NaiveDateTime>, bool), String> {
    loop {
        for &(s, e) in &tl.slots {
            if s <= cursor && cursor < e {
                return Ok((Some(cursor), false));
            }
            if s > cursor {
                return Ok((Some(s), true));
            }
        }
        if !tl.grow()? {
            return Ok((None, true));
        }
    }
}

/// Python の `timedelta(minutes=x)` と同じ丸め（マイクロ秒へ。ちょうど半分は**合計が偶数になる側**へ）。x >= 0。
/// CPython の `delta_new` は、整数部と小数部の切り捨て分（`x`）を足したあと、残りの端数を丸める。半分のときは `x` が奇数なら上へ・偶数なら下へ。
pub(crate) fn minutes_to_us(x: f64) -> i64 {
    unit_to_us(x, 60_000_000)
}

/// `timedelta(<単位>=x)` と同じ丸め。`per` は単位1つのマイクロ秒（分＝6千万・時間＝36億）。
pub(crate) fn unit_to_us(x: f64, per: i64) -> i64 {
    let int = x.trunc();
    let frac = x - int;
    let mut us = int as i64 * per;
    if frac != 0.0 {
        let prod = frac * per as f64;
        let whole = prod.trunc();
        let left = prod - whole;
        us += whole as i64;
        let mut r = left.round();
        if (r - left).abs() == 0.5 {
            let odd = (us & 1) as f64;
            r = 2.0 * ((left + odd) * 0.5).round() - odd;
        }
        us += r as i64;
    }
    us
}

/// cursor から minutes 分の稼働時間を使って進める。戻り値は（終了 cursor or None＝打ち切り, 非稼働帯をまたいだか, 打ち切られたか）。
pub fn consume_minutes(cursor: NaiveDateTime, minutes: f64, tl: &mut SlotTimeline) -> Result<(Option<NaiveDateTime>, bool, bool), String> {
    let mut spans = false;
    let mut remaining = if minutes.is_nan() { 0.0 } else { minutes.max(0.0) };
    let mut cur = cursor;
    loop {
        let (cur2, waited) = snap_to_working(cur, tl)?;
        let Some(cur2) = cur2 else { return Ok((None, true, true)) };
        if waited {
            spans = true;
        }
        cur = cur2;
        let Some(&(_, e)) = tl.slots.iter().find(|(s, e)| *s <= cur && cur < *e) else {
            if tl.grow()? {
                continue;
            }
            return Ok((None, spans, true));
        };
        let avail = (e - cur).num_microseconds().unwrap_or(0) as f64 / 1e6 / 60.0;
        if remaining <= avail + 1e-9 {
            return Ok((Some(cur + Duration::microseconds(minutes_to_us(remaining))), spans, false));
        }
        cur = e;
        remaining -= avail;
        spans = true;
    }
}

/// Python の `datetime.isoformat()`（マイクロ秒が0でなければ `.ffffff`）。
pub fn iso(dt: NaiveDateTime) -> String {
    let us = dt.nanosecond() / 1000;
    let base = dt.format("%Y-%m-%dT%H:%M:%S").to_string();
    if us == 0 {
        base
    } else {
        format!("{base}.{us:06}")
    }
}
