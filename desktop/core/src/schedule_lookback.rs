//! 作業スケジュールの「さかのぼり」（済んだ行をどこまで出すか）の起点の計算（P5・§9.691）。
//!
//! `backend/schedule_calc.py` の `HISTORY_MODES`・`history_mode`・`_shift_starts`・`history_from` を、同じ手順で答える。
//! 受け取った行と時刻だけで決まる（共有・「いま」を読まない）。**まだ誰も呼ばない**。
//! 勤務形態の行は `schedule_calendar` と同じ（`[勤務ID, 設備名, 名称, 開始時刻, 終了時刻, 表示順, 有効, 日付補正]`）。

use crate::pyish::{py_str, truthy};
use crate::schedule_calendar::{cell, hm_time, parse_hm, resolve_shift_info, Row};
use chrono::{Duration, NaiveDateTime};
use serde_json::Value;

/// さかのぼりの1件（`hours` が `None` は「時間では言えない」＝現場の区切り・すべて）。
pub struct Mode {
    pub key: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub hours: Option<f64>,
    pub note: Option<&'static str>,
}

const fn m(key: &'static str, group: &'static str, label: &'static str, hours: Option<f64>, note: Option<&'static str>) -> Mode {
    Mode { key, group, label, hours, note }
}

pub const HISTORY_DEFAULT: &str = "h8";
/// 「すべて」で計画外実績をさかのぼる上限（90日）。
pub const HISTORY_ALL_HOURS: f64 = 24.0 * 90.0;

pub const HISTORY_MODES: [Mode; 13] = [
    m("none", "off", "済んだ行を出さない", Some(0.0), Some("完了・取消の行を1件も出しません。これからの予定だけになります。")),
    m("h1", "hours", "1時間", Some(1.0), None),
    m("h2", "hours", "2時間", Some(2.0), None),
    m("h4", "hours", "4時間", Some(4.0), None),
    m("h8", "hours", "8時間", Some(8.0), None),
    m("h12", "hours", "12時間", Some(12.0), None),
    m("h24", "hours", "24時間", Some(24.0), None),
    m("d3", "days", "3日", Some(72.0), None),
    m("d7", "days", "7日", Some(168.0), None),
    m("d30", "days", "30日", Some(720.0), None),
    m("today", "field", "今日ぶん（現場歴）", None, Some("勤務の日付補正を当てた「現場の1日」の始まりから。暦の0時ではありません。")),
    m("shift", "field", "今の直から", None, Some("いま動いている勤務が始まった時刻から。")),
    m("all", "all", "すべて残す", None, Some("完了・取消をすべて出します（計画外の実績は最大90日ぶん）。")),
];

fn by_key(key: &str) -> Option<&'static Mode> {
    HISTORY_MODES.iter().find(|x| x.key == key)
}

/// さかのぼりの1件。知らない値・未設定は既定（いまから過去8時間）。`str(key or '')` で引く。
pub fn history_mode(key: &Value) -> &'static Mode {
    let k = if truthy(key) { py_str(key) } else { String::new() };
    by_key(&k).or_else(|| by_key(HISTORY_DEFAULT)).expect("既定のさかのぼりがある")
}

/// いまの前後にある「直の始まり」を古い順に（前日・当日・翌日の3日ぶん・重なりは1つ）。
/// 読めない開始時刻の行は飛ばす。範囲外の時刻（分が60以上など）は Python が `ValueError` を投げるので `Err`。
pub fn shift_starts(specific: &[Row], global: &[Row], now: NaiveDateTime) -> Result<Vec<NaiveDateTime>, String> {
    let rows = if specific.is_empty() { global } else { specific };
    let mut out: Vec<NaiveDateTime> = Vec::new();
    for r in rows {
        if r.len() < 4 {
            continue;
        }
        let Ok((sh, sm)) = parse_hm(cell(r, 3)) else { continue };
        let time = hm_time(sh.rem_euclid(24), sm)?;
        for d in [-1i64, 0, 1] {
            let base = now.checked_add_signed(Duration::days(d)).ok_or("日付が範囲外です")?.date();
            out.push(base.and_time(time));
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}

/// さかのぼりの起点（この日時より後の済んだ行だけを出す）。戻り値は（起点 or None＝制限しない, 計画外実績をさかのぼる時間, 但し書き）。
pub fn history_from(
    key: &Value,
    now: NaiveDateTime,
    specific: &[Row],
    global: &[Row],
) -> Result<(Option<NaiveDateTime>, f64, String), String> {
    let mode = history_mode(key);
    if mode.key == "all" {
        return Ok((None, HISTORY_ALL_HOURS, String::new()));
    }
    let back = |hours: f64| now - Duration::seconds((hours * 3600.0) as i64);
    if let Some(h) = mode.hours {
        return Ok((Some(back(h)), h, String::new()));
    }
    let starts: Vec<NaiveDateTime> = shift_starts(specific, global, now)?.into_iter().filter(|s| *s <= now).collect();
    if starts.is_empty() {
        // 勤務区分マスタが無い現場では「現場の区切り」を言えない。暦の0時で代用せず、既定へ戻して但し書きで言う。
        let d = by_key(HISTORY_DEFAULT).and_then(|x| x.hours).unwrap_or(8.0);
        let note = format!("勤務区分マスタが無いため、いまから過去{}時間で出しています。", d as i64);
        return Ok((Some(back(d)), d, note));
    }
    let last = *starts.last().expect("空でない");
    let at = if mode.key == "shift" {
        last
    } else {
        // 今日ぶん＝いまと同じ現場歴の日付になる直のうち、いちばん古い始まり。
        let day_of = |t: NaiveDateTime| -> Result<chrono::NaiveDate, String> {
            let off = resolve_shift_info(specific, global, Some(t))?.1;
            Ok(t.checked_add_signed(Duration::days(off)).ok_or("日付が範囲外です")?.date())
        };
        let today = day_of(now)?;
        let mut same = Vec::new();
        for s in &starts {
            if day_of(*s)? == today {
                same.push(*s);
            }
        }
        same.into_iter().min().unwrap_or(last)
    };
    let hours = ((now - at).num_seconds() as f64 / 3600.0).max(0.0);
    Ok((Some(at), hours, String::new()))
}
