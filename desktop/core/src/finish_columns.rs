//! 完了突合で、当たった行から**持ち帰る値**と**開始・完了の日時**を決める（`backend/query_join.py` の `take_columns`・
//! `start_time_of`・`finish_time_of`・`parse_finish_time`・`backend/repositories/master_repo.py` の `take_of`・P5(v)・§9.705）。
//!
//! 日時の読みは WaveLog の現場で来る形だけ: ISO（`YYYY-MM-DD`／`YYYYMMDD`＋`T`か空白＋`HH[:MM[:SS[.f]]]`、時差つき）と、
//! `YYYY/MM/DD`・`YYYY-MM-DD`・`YYYYMMDD(HHMMSS)` の `strptime` の形。Python の `fromisoformat` が読む他の形（区切りが別の字・
//! 週番号・秒の端数が7桁以上）は**読めない物として空**にする——試験表には入れない。時差つきは**この PC の時差**で
//! 地方時へ直す（Python の `astimezone()` と同じ）ので、時差に頼る試験は表に入れない。**まだ誰も呼ばない**。

use crate::actual_source::norm_name;
use crate::pyish::{py_str, py_str_or_empty, py_strip, truthy};
use chrono::{DateTime, Datelike, FixedOffset, Local, NaiveDate, NaiveDateTime};
use regex::Regex;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use unicode_normalization::UnicodeNormalization;

/// 相手の全列を持ち帰るときの設備の印（行に紛れ込む内部の鍵・落とす）。
pub const EQUIP_TAG: &str = "\0設備";

/// 持ち帰る値の鍵（`take_of`・`times`／`some`／`all`）。答えは1箇所。
pub fn take_of(raw: &Value, columns: &Value) -> &'static str {
    let v = py_strip(&py_str_or_empty(raw)).to_string();
    let has_cols = truthy(columns);
    match v.as_str() {
        "some" if !has_cols => "times",
        "times" => "times",
        "some" => "some",
        "all" => "all",
        _ => {
            if has_cols {
                "some"
            } else {
                "all"
            }
        }
    }
}

fn time_columns(d: &Value) -> Vec<Value> {
    ["startColumn", "finishColumn"]
        .iter()
        .filter_map(|k| d.get(*k))
        .filter(|c| !py_strip(&py_str_or_empty(c)).is_empty())
        .cloned()
        .collect()
}

/// 持ち帰る列の名前（正規化した集合）。None＝全列。
pub(crate) fn take_names(d: &Value) -> Option<BTreeSet<String>> {
    let cols = d.get("columns").cloned().unwrap_or(Value::Null);
    let list: Vec<Value> = cols.as_array().cloned().unwrap_or_default();
    let take = take_of(d.get("take").unwrap_or(&Value::Null), &cols);
    if take == "all" {
        return None;
    }
    let mut names = time_columns(d);
    if take == "some" {
        names.extend(list);
    }
    Some(names.iter().map(|n| norm_name(&py_str_or_empty(n))).collect())
}

/// 完了突合が持ち帰る列の名前（`finish_column_names`・予定の応答の内容欄の候補）。「相手の全列」の定義は相手を読まないと分からないので入れない。
/// 開始・終了の列はいつも持ち帰る（接頭辞つき）。
pub fn finish_column_names(defs: &[Value]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for d in defs {
        let pref = d.get("prefix").map(py_str_or_empty).unwrap_or_default();
        if take_of(d.get("take").unwrap_or(&Value::Null), d.get("columns").unwrap_or(&Value::Null)) == "all" {
            continue;
        }
        let times = time_columns(d);
        let mut cols = times.clone();
        for c in d.get("columns").and_then(Value::as_array).into_iter().flatten() {
            if !times.contains(c) {
                cols.push(c.clone());
            }
        }
        for c in cols {
            let c = py_str_or_empty(&c);
            let name = if pref.is_empty() { c } else { format!("{pref}{c}") };
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

/// 当たった行から持ち帰る値（`take_columns`）。接頭辞があれば必ず付ける。
pub fn take_columns(d: &Value, row: &Map<String, Value>) -> Map<String, Value> {
    let want = take_names(d);
    let pref = d.get("prefix").map(py_str_or_empty).unwrap_or_default();
    let mut out = Map::new();
    for (name, v) in row {
        if want.as_ref().is_some_and(|w| !w.contains(&norm_name(name))) || name == EQUIP_TAG {
            continue;
        }
        out.insert(if pref.is_empty() { name.clone() } else { format!("{pref}{name}") }, v.clone());
    }
    out
}

/// 日時を ISO の字へ（`parse_finish_time`）。読めなければ空。
pub fn parse_finish_time(v: &Value) -> String {
    if v.is_null() || v == &Value::String(String::new()) {
        return String::new();
    }
    let s: String = py_str(v).nfkc().collect();
    let t = py_strip(&s);
    if t.is_empty() {
        return String::new();
    }
    if let Some(dt) = from_iso(t) {
        return iso(dt);
    }
    for f in DATE_FORMATS {
        if let Some(dt) = strptime(t, f) {
            return iso(dt);
        }
    }
    String::new()
}

fn iso(t: NaiveDateTime) -> String {
    crate::master_lock::isoformat(t)
}

const DATE_FORMATS: [&str; 8] =
    ["%Y/%m/%d %H:%M:%S", "%Y/%m/%d %H:%M", "%Y/%m/%d", "%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M", "%Y-%m-%d", "%Y%m%d%H%M%S", "%Y%m%d"];

fn digits(s: &str, n: usize) -> Option<u32> {
    (s.len() == n && s.bytes().all(|c| c.is_ascii_digit())).then(|| s.parse().ok()).flatten()
}

/// `datetime.fromisoformat`（読む形は冒頭のとおり）。時差つきはこの PC の地方時の素の日時へ。
fn from_iso(t: &str) -> Option<NaiveDateTime> {
    let (naive, offset) = iso_raw(t)?;
    match offset {
        None => Some(naive),
        Some(off) => {
            let aware: DateTime<FixedOffset> = naive.and_local_timezone(FixedOffset::east_opt(off)?).single()?;
            Some(aware.with_timezone(&Local).naive_local())
        }
    }
}

/// `datetime.fromisoformat` の読み取り（素の日時と、時差があればその秒数）。時差の扱いは呼び手が決める。
pub fn iso_raw(t: &str) -> Option<(NaiveDateTime, Option<i32>)> {
    let b = t.as_bytes();
    let (date, rest) = if b.len() >= 10 && b[4] == b'-' && b[7] == b'-' && t.is_char_boundary(10) {
        (NaiveDate::from_ymd_opt(digits(&t[0..4], 4)? as i32, digits(&t[5..7], 2)?, digits(&t[8..10], 2)?)?, &t[10..])
    } else if b.len() >= 8 && t.is_char_boundary(8) && b[..8].iter().all(u8::is_ascii_digit) {
        (NaiveDate::from_ymd_opt(digits(&t[0..4], 4)? as i32, digits(&t[4..6], 2)?, digits(&t[6..8], 2)?)?, &t[8..])
    } else {
        return None;
    };
    if date.year() < 1 {
        return None;
    }
    if rest.is_empty() {
        return Some((date.and_hms_opt(0, 0, 0)?, None));
    }
    // 日付と時刻の区切りは**どんな1字でもよい**（Python の `fromisoformat` と同じ）。
    let body = &rest[rest.chars().next()?.len_utf8()..];
    // 時差
    let (clock, offset) = match body.find(['Z', '+', '-']) {
        Some(i) => {
            let (c, z) = body.split_at(i);
            let off = if z == "Z" {
                0
            } else {
                let sign = if z.starts_with('-') { -1 } else { 1 };
                let o = &z[1..];
                let (h, m) = match o.len() {
                    2 => (digits(o, 2)?, 0),
                    5 if o.as_bytes()[2] == b':' => (digits(&o[0..2], 2)?, digits(&o[3..5], 2)?),
                    4 => (digits(&o[0..2], 2)?, digits(&o[2..4], 2)?),
                    _ => return None,
                };
                if h > 23 || m > 59 {
                    return None;
                }
                sign * (h as i32 * 3600 + m as i32 * 60)
            };
            (c, Some(off))
        }
        None => (body, None),
    };
    let (hms, frac) = match clock.split_once(['.', ',']) {
        Some((h, f)) => (h, Some(f)),
        None => (clock, None),
    };
    let (h, m, sec) = if hms.contains(':') {
        let p: Vec<&str> = hms.split(':').collect();
        match p.len() {
            2 => (digits(p[0], 2)?, digits(p[1], 2)?, 0),
            3 => (digits(p[0], 2)?, digits(p[1], 2)?, digits(p[2], 2)?),
            _ => return None,
        }
    } else {
        match hms.len() {
            2 => (digits(hms, 2)?, 0, 0),
            4 => (digits(&hms[0..2], 2)?, digits(&hms[2..4], 2)?, 0),
            6 => (digits(&hms[0..2], 2)?, digits(&hms[2..4], 2)?, digits(&hms[4..6], 2)?),
            _ => return None,
        }
    };
    // 秒の端数は `.` か `,` のあとの数字（何桁でもよく、7桁目からは切り捨てる）。どの形の時刻にも付けられる。
    let micro = match frac {
        None => 0,
        Some(f) if !f.is_empty() && f.bytes().all(|c| c.is_ascii_digit()) => format!("{:0<6}", &f[..f.len().min(6)]).parse::<u32>().ok()?,
        Some(_) => return None,
    };
    let naive = date.and_hms_micro_opt(h, m, sec, micro)?;
    if let Some(off) = offset {
        FixedOffset::east_opt(off)?;
    }
    Some((naive, offset))
}

/// 読み取りの正規表現と、出てくる項目（`%Y` なら `Y`）の順。
type DatePattern = Arc<(Regex, Vec<char>)>;

/// 書式 → 読み取りの正規表現と、出てくる項目の順。**組み立ては1回だけ**（行ごとに作ると、2万行の表で秒の単位になる）。
fn strptime_pattern(fmt: &str) -> Option<DatePattern> {
    static MADE: Mutex<BTreeMap<String, DatePattern>> = Mutex::new(BTreeMap::new());
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(x) = made.get(fmt) {
        return Some(x.clone());
    }
    let mut pat = String::from("^");
    let mut order: Vec<char> = Vec::new();
    let mut chars = fmt.chars();
    while let Some(c) = chars.next() {
        match c {
            '%' => {
                let d = chars.next()?;
                order.push(d);
                pat.push_str(match d {
                    'Y' => r"(\d\d\d\d)",
                    'm' => r"(1[0-2]|0[1-9]|[1-9])",
                    'd' => r"(3[0-1]|[1-2]\d|0[1-9]|[1-9]| [1-9])",
                    'H' => r"(2[0-3]|[0-1]\d|\d)",
                    'M' => r"([0-5]\d|\d)",
                    'S' => r"(6[0-1]|[0-5]\d|\d)",
                    _ => return None,
                });
            }
            ' ' => pat.push_str(r"\s+"),
            '/' | '-' | ':' => pat.push(c),
            _ => return None,
        }
    }
    let x = Arc::new((Regex::new(&pat).ok()?, order));
    made.insert(fmt.to_string(), x.clone());
    Some(x)
}

/// `datetime.strptime(字, 書式)`（`%Y %m %d %H %M %S` と空白・区切りの字だけ。Python の正規表現と同じ優先順で、全部読み切れなければ読めない）。
pub(crate) fn strptime(t: &str, fmt: &str) -> Option<NaiveDateTime> {
    let made = strptime_pattern(fmt)?;
    let (re, order) = (&made.0, &made.1);
    let m = re.captures(t)?;
    if m.get(0)?.end() != t.len() {
        return None;
    }
    let (mut y, mut mo, mut d, mut h, mut mi, mut s) = (1900, 1, 1, 0, 0, 0);
    for (i, k) in order.iter().enumerate() {
        let n: i64 = m.get(i + 1)?.as_str().trim().parse().ok()?;
        match k {
            'Y' => y = n,
            'm' => mo = n,
            'd' => d = n,
            'H' => h = n,
            'M' => mi = n,
            _ => s = n,
        }
    }
    let date = NaiveDate::from_ymd_opt(y as i32, mo as u32, d as u32)?;
    if y < 1 || s > 59 {
        return None;
    }
    date.and_hms_opt(h as u32, mi as u32, s as u32)
}

/// 列名を引く（`_resolve_key_column`・完全一致 → ゆれ吸収）。
pub(crate) fn resolve_key_column(columns: &[String], name: &str) -> Option<String> {
    if columns.iter().any(|c| c == name) {
        return Some(name.to_string());
    }
    let mut m: BTreeMap<String, &String> = BTreeMap::new();
    for c in columns {
        m.insert(norm_name(c), c);
    }
    m.get(&norm_name(name)).filter(|c| !c.is_empty()).map(|c| (*c).clone())
}

/// 当たった行の、その列の日時を ISO へ（`_time_of`）。列が未指定・空・読めない書式なら空。
fn time_of(row: &Map<String, Value>, col: &Value) -> String {
    let col = py_strip(&py_str_or_empty(col)).to_string();
    if col.is_empty() {
        return String::new();
    }
    let blank = |v: Option<&Value>| matches!(v, None | Some(Value::Null)) || v == Some(&Value::String(String::new()));
    let mut v = row.get(&col).cloned();
    if blank(v.as_ref()) {
        let keys: Vec<String> = row.keys().cloned().collect();
        v = resolve_key_column(&keys, &col).and_then(|h| row.get(&h).cloned());
    }
    parse_finish_time(&v.unwrap_or(Value::Null))
}

/// 当たった行の「開始日時」。
pub fn start_time_of(d: &Value, row: &Map<String, Value>) -> String {
    time_of(row, d.get("startColumn").unwrap_or(&Value::Null))
}

/// 当たった行の「完了日時」。列が未指定・空・読めない書式なら空（推測しない）。
pub fn finish_time_of(d: &Value, row: &Map<String, Value>) -> String {
    time_of(row, d.get("finishColumn").unwrap_or(&Value::Null))
}
