//! ダッシュボードの集計の「段」と期間（§9.628・§9.796）。
//!
//! 段（行・列）は {column, part}。part は 値のまま（""）・日付のまとめ（year・ym・date・month・weekday・hour）・数の区間（bin）。
//! 特別な列: @workday（作業日）・@shift（直）・@equip（設備）・@egroup（設備グループ。part はまとめ方の名前）。
//! 値 → 鍵（鍵の字・並べる鍵・見せる字）を決めるのは `Keyer::make()` の 1 か所。作業日と直は作業スケジュールと同じ
//! `resolve_shift_info()`（勤務体系・日付補正 §9.195）から決める（`Clock`）。

use crate::dash_equip::{Groups, Matcher};
use crate::datetext::{sort_key, to_datetime, SortKey};
use crate::pyish::{py_float_repr, py_int_str, py_str, py_str_or_empty, py_strip, take_chars};
use crate::schedule_calendar::resolve_shift_info;
use crate::sort_order::num_of;
use chrono::{Datelike, Days, Months, NaiveDate, NaiveDateTime};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

pub const WORKDAY: &str = "@workday";
pub const SHIFT: &str = "@shift";
pub const EQUIP: &str = "@equip";
pub const EGROUP: &str = "@egroup";
/// 設備グループの段の part: このパネルで決めたグループ
pub const PANEL_SET: &str = "@panel";
const NO_GROUP: &str = "グループなし";
/// グループに入らない設備の鍵（空の字にしない: 画面は鍵を並べてつなぐので、空だと総計の鍵と同じになる）
const NO_GROUP_KEY: &str = "!none";
const NO_EQUIP: &str = "設備なし";
const BLANK: &str = "（空欄）";
pub const MAX_DIMS: usize = 3;
const PARTS: &[&str] = &["", "year", "ym", "date", "month", "weekday", "hour", "bin"];
const PART_LABEL: &[(&str, &str)] =
    &[("year", "年"), ("ym", "年月"), ("date", "年月日"), ("month", "月"), ("weekday", "曜日"), ("hour", "時"), ("bin", "区間")];

/// 数えられない理由。
#[derive(Debug, Clone, PartialEq)]
pub enum Stop {
    /// 組みが合わない（400。直せるのは組んだ人）
    Invalid(String),
    /// 読めない・壊れている（503）
    Broken(String),
}

impl Stop {
    pub fn text(&self) -> &str {
        match self {
            Stop::Invalid(s) | Stop::Broken(s) => s,
        }
    }
}

impl From<rusqlite::Error> for Stop {
    fn from(e: rusqlite::Error) -> Stop {
        Stop::Broken(e.to_string())
    }
}

pub(crate) fn invalid<T>(why: impl Into<String>) -> Result<T, Stop> {
    Err(Stop::Invalid(why.into()))
}

// ---------------------------------------------------------------- 作業日と直
const OUTSIDE: i64 = -1; // どの直にも入らない時刻
const NO_TIME: i64 = -2; // 時刻の無い値

/// 勤務区分の行（`shift_rows()` の形）→ 日時から（作業日, 直の番号）。
#[derive(Debug, Clone, Default)]
pub struct Clock {
    rows: Vec<Vec<Value>>,
    /// 直の並び（名前・開始・終了）
    pub segments: Vec<(String, String, String)>,
}

impl Clock {
    pub fn new(rows: Vec<Vec<Value>>) -> Clock {
        let get = |r: &Vec<Value>, i: usize| r.get(i).cloned().unwrap_or(Value::Null);
        let segments = rows.iter().map(|r| (py_str(&get(r, 2)), py_str_or_empty(&get(r, 3)), py_str_or_empty(&get(r, 4)))).collect();
        Clock { rows, segments }
    }

    /// 'YYYY-MM-DD[ HH:MM:SS]' → (日付, 直の番号)。`cal` は太陽暦（暦の日付のまま）。勤務区分の時刻が読めなければ理由。
    pub fn place(&self, stamp: &str, basis: &str) -> Result<(String, i64), Stop> {
        if stamp.is_empty() {
            return Ok((String::new(), NO_TIME));
        }
        let day = take_chars(stamp, 10);
        if stamp.len() < 16 {
            return Ok((day, NO_TIME));
        }
        if self.rows.is_empty() {
            return Ok((day, OUTSIDE));
        }
        let Some(dt) = parse_minute(stamp) else { return Ok((day, NO_TIME)) };
        let (name, off) = resolve_shift_info(&self.rows, &[], Some(dt)).map_err(Stop::Broken)?;
        let Some(name) = name else { return Ok((day, OUTSIDE)) };
        let day = if off != 0 && basis == "work" { shift_day(dt.date(), off).to_string() } else { day };
        let name = py_str(&name);
        Ok((day, self.segments.iter().rposition(|s| s.0 == name).map_or(OUTSIDE, |i| i as i64)))
    }
}

fn parse_minute(stamp: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(stamp.get(..16)?, "%Y-%m-%d %H:%M").ok()
}

pub(crate) fn shift_day(d: NaiveDate, days: i64) -> NaiveDate {
    let n = Days::new(days.unsigned_abs());
    (if days < 0 { d.checked_sub_days(n) } else { d.checked_add_days(n) }).unwrap_or(d)
}

pub(crate) fn stamp_of(t: NaiveDateTime) -> String {
    t.format("%Y-%m-%d %H:%M:%S").to_string()
}

// ---------------------------------------------------------------- 作業開始の列・1 作業の鍵
/// 作業開始の列（選んだ列 → 既定の名前 → 「作業開始」を含む日付・日時の列）。無ければ ""。
pub fn start_column(cs: &[String], preferred: &str) -> String {
    let has = |n: &str| cs.iter().any(|c| c == n);
    if !preferred.is_empty() && has(preferred) {
        return preferred.to_string();
    }
    if let Some(c) = ["BOX実績_作業開始_日付", "作業開始日時", "作業開始"].into_iter().find(|c| has(c)) {
        return c.to_string();
    }
    cs.iter().find(|c| c.contains("作業開始") && (c.contains("日付") || c.contains("日時"))).cloned().unwrap_or_default()
}

/// 作業開始の時刻が別の列にあるときの列（〜日付 → 〜時刻・〜時間）。
pub fn time_column(cs: &[String], start: &str) -> String {
    let Some(head) = start.strip_suffix("日付") else { return String::new() };
    ["時刻", "時間"].iter().map(|x| format!("{head}{x}")).find(|n| cs.contains(n)).unwrap_or_default()
}

/// 1 作業の鍵: 日時と読めればその字、読めなければ字（前後の空白を除く）、空なら ""（まとめない）。
pub fn work_key(v: &Value, t: &Value) -> String {
    if let Some(stamp) = to_datetime(v, t) {
        return stamp;
    }
    let raw = if v.is_null() { String::new() } else { py_strip(&py_str(v)).to_string() };
    let tail = if t.is_null() { String::new() } else { py_strip(&py_str(t)).to_string() };
    if raw.is_empty() {
        raw
    } else {
        format!("?{raw}|{tail}")
    }
}

// ---------------------------------------------------------------- 段
/// 行・列の 1 段。
#[derive(Debug, Clone, PartialEq)]
pub struct Dim {
    pub column: String,
    pub part: String,
    pub width: f64,
    pub origin: Option<f64>,
    pub auto: bool,
}

impl Dim {
    pub fn plain(column: &str, part: &str) -> Dim {
        Dim { column: column.into(), part: part.into(), width: 0.0, origin: None, auto: false }
    }

    pub fn on_work(&self) -> bool {
        self.column == WORKDAY || self.column == SHIFT
    }

    pub fn on_equip(&self) -> bool {
        self.column == EQUIP || self.column == EGROUP
    }

    fn is_day(&self) -> bool {
        if self.column == WORKDAY {
            self.part.is_empty()
        } else {
            self.part == "date"
        }
    }

    pub fn name(&self) -> String {
        dim_name(&self.column, &self.part)
    }

    /// 答えに出す形（名前つき）。
    pub fn json(&self) -> Value {
        let mut o = json!({"column": self.column, "part": self.part});
        if self.part == "bin" && !self.on_equip() {
            o["width"] = crate::dash_aggregate::num_json(Some(self.width));
            o["origin"] = crate::dash_aggregate::num_json(self.origin);
            if self.auto {
                o["auto"] = json!(true);
            }
        }
        o["name"] = json!(self.name());
        o
    }
}

pub fn dim_name(col: &str, part: &str) -> String {
    let label = PART_LABEL.iter().find(|(k, _)| *k == part).map_or("", |(_, w)| *w);
    match col {
        EQUIP => "設備".into(),
        EGROUP if part.is_empty() || part == PANEL_SET => "設備グループ".into(),
        EGROUP => format!("設備グループ（{part}）"),
        SHIFT => "直".into(),
        WORKDAY if part.is_empty() => "作業日".into(),
        WORKDAY => format!("作業日（{label}）"),
        _ if part.is_empty() => col.into(),
        _ => format!("{col}（{label}）"),
    }
}

/// 組みの並び（JSON の字でもよい）→ 辞書だけ・上限まで。
pub(crate) fn dicts(v: &Value, limit: usize, what: &str) -> Result<Vec<Value>, Stop> {
    let bad = || Stop::Invalid(format!("{what}の形が違います。"));
    let parsed;
    let v = match v {
        Value::String(s) if !s.is_empty() => {
            parsed = serde_json::from_str::<Value>(s).map_err(|_| bad())?;
            &parsed
        }
        v if !crate::pyish::truthy(v) => return Ok(Vec::new()),
        v => v,
    };
    Ok(v.as_array().ok_or_else(bad)?.iter().filter(|x| x.is_object()).take(limit).cloned().collect())
}

/// 行・列を確かめる。work_ok … 作業日・直が使える元か／equip_ok … 設備を見分けられる元か。
pub fn clean_dims(v: &Value, cs: &[String], work_ok: bool, equip_ok: bool) -> Result<Vec<Dim>, Stop> {
    let mut out = Vec::new();
    for d in dicts(v, MAX_DIMS, "行・列")? {
        let get = |k: &str| d.get(k).map(py_str_or_empty).unwrap_or_default();
        let (col, mut part) = (get("column"), get("part"));
        if col == EQUIP || col == EGROUP {
            if !equip_ok {
                return invalid("設備・設備グループの段は、設備を見分けられる元（作業実績・設備の列を決めたデータ元）だけで使えます。");
            }
            out.push(Dim::plain(&col, &if col == EGROUP { take_chars(py_strip(&part), 40) } else { String::new() }));
            continue;
        }
        if col == WORKDAY || col == SHIFT {
            if !work_ok {
                return invalid("作業日・直は作業実績だけで使えます。");
            }
            if col == SHIFT || !matches!(part.as_str(), "ym" | "year") {
                part.clear();
            }
        } else if !cs.contains(&col) {
            return invalid(format!("列「{col}」がありません。"));
        }
        if !PARTS.contains(&part.as_str()) {
            part.clear();
        }
        let mut dim = Dim::plain(&col, &part);
        if part == "bin" {
            dim.width = d.get("width").and_then(num_of).unwrap_or(0.0).max(0.0);
            dim.origin = d.get("origin").and_then(num_of);
        }
        out.push(dim);
    }
    Ok(out)
}

/// 月で絞れる段（行の 1 段目が日の段）の番号。月で区切る（同じ列の年月の段の下に日の段）ときは 2 段目。
pub fn day_dim(dims: &[Dim]) -> Option<usize> {
    if dims.first()?.is_day() {
        return Some(0);
    }
    (dims.len() > 1 && dims[0].part == "ym" && dims[1].column == dims[0].column && dims[1].is_day()).then_some(1)
}

// ---------------------------------------------------------------- 期間
/// 期間（日付の列か作業日の「いま」から決める日の範囲）。
#[derive(Debug, Clone, PartialEq)]
pub struct Period {
    pub column: String,
    pub kind: String,
    pub n: i64,
    pub from: String,
    pub to: String,
}

const PERIODS: &[(&str, &str)] = &[
    ("today", "今日"),
    ("yesterday", "前日"),
    ("days", "直近 n 日"),
    ("ahead", "今日から n 日"),
    ("this_month", "今月"),
    ("last_month", "先月"),
    ("month", "n か月前"),
    ("range", "日付で決める"),
];
/// 期間の種類の呼び名。
pub fn period_name(kind: &str) -> &'static str {
    PERIODS.iter().find(|(k, _)| *k == kind).map_or("", |(_, w)| *w)
}

const PERIOD_MAX_DAYS: i64 = 3660;

/// 'YYYY-MM-DD…' → 日付の字（読めなければ ""）。
fn iso_day(v: Option<&Value>) -> String {
    let s = take_chars(&v.map(py_str_or_empty).unwrap_or_default(), 10);
    NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok().filter(|_| s.len() == 10).map(|d| d.to_string()).unwrap_or_default()
}

impl Period {
    /// {column, kind, n} を確かめる（無い・kind が空なら None）。
    pub fn clean(v: &Value) -> Result<Option<Period>, Stop> {
        let get = |k: &str| v.get(k).map(py_str_or_empty).unwrap_or_default();
        let (kind, column) = (get("kind"), get("column"));
        if !v.is_object() || kind.is_empty() {
            return Ok(None);
        }
        if !PERIODS.iter().any(|(k, _)| *k == kind) {
            return invalid("期間の種類が違います。");
        }
        if column.is_empty() {
            return invalid("期間で絞る日付の列を選んでください。");
        }
        let n = match v.get("n").filter(|n| crate::pyish::truthy(n)) {
            Some(Value::String(s)) => py_int_str(s).unwrap_or(7),
            Some(n) => n.as_f64().map_or(7, |f| f.trunc() as i64),
            None => 7,
        };
        let range = kind == "range";
        let day = |k: &str| if range { iso_day(v.get(k)) } else { String::new() };
        Ok(Some(Period { column, n, from: day("from"), to: day("to"), kind }))
    }

    pub fn on_work(&self) -> bool {
        self.column == WORKDAY
    }

    /// (はじめ, おわり)（両端を含む）。today はその元の「今日」（作業日なら勤務体系で決めた現場歴の日）。
    pub fn range(&self, today: &str) -> Result<(String, String), Stop> {
        let s = |d: NaiveDate| d.to_string();
        if self.kind == "range" {
            let or = |a: &String, b: &String| if a.is_empty() { b.clone() } else { a.clone() };
            let (a, b) = (or(&self.from, &self.to), or(&self.to, &self.from));
            if a.is_empty() {
                return invalid("期間の日付（から・まで）を入れてください。");
            }
            return Ok(if a <= b { (a, b) } else { (b, a) });
        }
        let d = NaiveDate::parse_from_str(today, "%Y-%m-%d").map_err(|e| Stop::Broken(e.to_string()))?;
        let first = d.with_day(1).unwrap_or(d);
        let count = |or: i64| (if self.n == 0 { or } else { self.n }).clamp(1, PERIOD_MAX_DAYS);
        Ok(match self.kind.as_str() {
            "today" => (s(d), s(d)),
            "yesterday" => (s(shift_day(d, -1)), s(shift_day(d, -1))),
            "days" => (s(shift_day(d, 1 - count(7))), s(d)),
            "ahead" => (s(d), s(shift_day(d, count(2) - 1))),
            "this_month" => (s(first), s(d)),
            _ => {
                let back = if self.kind == "last_month" { 1 } else { (if self.n == 0 { 1 } else { self.n }).clamp(1, 120) } as u32;
                let from = first.checked_sub_months(Months::new(back)).unwrap_or(first);
                let next = from.checked_add_months(Months::new(1)).unwrap_or(from);
                (s(from), s(shift_day(next, -1)))
            }
        })
    }

    /// その元の「今日」: 作業日なら勤務体系で決めた現場歴の日、ほかは暦の日。
    pub fn today(&self, clock: Option<(&Clock, &str)>, now: NaiveDateTime) -> Result<String, Stop> {
        let day = match clock.filter(|_| self.on_work()) {
            Some((c, basis)) => c.place(&stamp_of(now), basis)?.0,
            None => String::new(),
        };
        Ok(if day.is_empty() { now.date().to_string() } else { day })
    }

    /// 答えに出す形（名前・範囲つき）。
    pub fn json(&self, ranges: &[(String, String)]) -> Value {
        let mut o = json!({"column": self.column, "kind": self.kind, "n": self.n});
        if self.kind == "range" {
            o["from"] = json!(self.from);
            o["to"] = json!(self.to);
        }
        let name = period_name(&self.kind).to_string();
        o["name"] = json!(match ranges.first().filter(|_| self.kind == "month") {
            Some((a, _)) => format!("{}年{}月", year_text(a), a[5..7].trim_start_matches('0')),
            None => name,
        });
        o["ranges"] = ranges.iter().map(|(a, b)| json!({"from": a, "to": b})).collect();
        o
    }
}

fn year_text(day: &str) -> &str {
    day[..4].trim_start_matches('0')
}

/// 期間の先絞り: 「YYYY/MM/DD…」「YYYY-MM-DD…」の形の行だけを SQLite で期間の前後 2 日に絞る（作業日が暦から 1 日ずれる直のため）。
/// 形の違う行はそのまま読み、`Keyer` が日付を読み解いて決める（答えは変わらず、読む行だけが減る）。
pub fn period_prefilter(col: &str, span: &(String, String)) -> (String, [Value; 2]) {
    const GLOB: &str = "[0-9][0-9][0-9][0-9][-/.][0-9][0-9][-/.][0-9][0-9]*";
    let move_day =
        |s: &str, n: i64| NaiveDate::parse_from_str(s, "%Y-%m-%d").map_or_else(|_| s.to_string(), |d| shift_day(d, n).to_string());
    let q = crate::filter_sql::qi(col);
    let t = format!("CAST({q} AS TEXT)");
    let day = format!("(substr({t}, 1, 4) || '-' || substr({t}, 6, 2) || '-' || substr({t}, 9, 2))");
    (
        format!("({q} IS NULL OR NOT ({t} GLOB '{GLOB}') OR {day} BETWEEN ? AND ?)"),
        [json!(move_day(&span.0, -2)), json!(move_day(&span.1, 2))],
    )
}

// ---------------------------------------------------------------- 値 → 鍵
/// 設備の段の決め方: ファイルが 1 設備か、列の値から見分けるか。
#[derive(Debug, Clone)]
pub enum Equip {
    Name(String),
    Column(String, Arc<Matcher>),
}

impl Equip {
    pub fn column(&self) -> &str {
        match self {
            Equip::Name(_) => "",
            Equip::Column(c, _) => c,
        }
    }

    pub fn name(&self, v: &Value) -> String {
        match self {
            Equip::Name(n) => n.clone(),
            Equip::Column(_, m) => m.name(v),
        }
    }
}

/// 値（と時刻の値）→ 答えの控え。同じ値を何度も読み解かない。
#[derive(Debug)]
pub struct Memo<T>(HashMap<Value, HashMap<Value, T>>);

impl<T> Default for Memo<T> {
    fn default() -> Self {
        Memo(HashMap::new())
    }
}

impl<T: Clone> Memo<T> {
    pub fn get(&mut self, v: &Value, t: &Value, make: impl FnOnce() -> Result<T, Stop>) -> Result<T, Stop> {
        if let Some(hit) = self.0.get(v).and_then(|m| m.get(t)) {
            return Ok(hit.clone());
        }
        let x = make()?;
        self.0.entry(v.clone()).or_default().insert(t.clone(), x.clone());
        Ok(x)
    }
}

/// 並べる鍵（塊の番号・数・字の順に比べる）。
#[derive(Debug, Clone, PartialEq)]
pub struct Order(i64, f64, String);

impl Order {
    pub fn compare(&self, o: &Order) -> std::cmp::Ordering {
        self.0.cmp(&o.0).then(self.1.total_cmp(&o.1)).then_with(|| self.2.cmp(&o.2))
    }
}

/// 1 つの鍵: 鍵の字・並べる鍵・見せる字。
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub key: String,
    pub order: Order,
    pub label: String,
}

fn key(key: impl Into<String>, group: i64, at: f64, text: impl Into<String>, label: impl Into<String>) -> Key {
    Key { key: key.into(), order: Order(group, at, text.into()), label: label.into() }
}

/// 1 つの段の鍵の作り方。
pub struct Keyer<'a> {
    pub dim: &'a Dim,
    pub clock: Option<&'a Clock>,
    pub basis: &'a str,
    pub equip: Option<&'a Equip>,
    /// そのファイルの並び（設備の段の並べる順）
    pub at: usize,
    /// 直を名前で見分ける（いくつかのファイルをまとめるとき。設備で勤務体系が違うと、同じ番号が違う直になる）
    pub by_name: bool,
    pub groups: Option<&'a Groups>,
    pub sets: &'a BTreeMap<String, Groups>,
    /// (作業開始, 時刻) → (作業日, 直) の控え。1 つのファイルの段どうし・期間の絞り込みで分け合う
    pub places: &'a RefCell<Memo<(String, i64)>>,
}

fn day_label(day: &str) -> String {
    let wd = NaiveDate::parse_from_str(day, "%Y-%m-%d").map_or("", |d| WEEK[d.weekday().num_days_from_monday() as usize]);
    format!("{}/{}/{}({wd})", &day[..4], &day[5..7], &day[8..10])
}

const WEEK: [&str; 7] = ["月", "火", "水", "木", "金", "土", "日"];

/// 数の鍵の字（1.0 → "1"・0.1+0.2 → "0.3"）。
pub(crate) fn num_text(f: f64) -> String {
    let r = crate::load_factor::round_to(f, 10);
    if r.fract() == 0.0 {
        format!("{}", if r == 0.0 { 0.0 } else { r })
    } else {
        py_float_repr(r)
    }
}

impl Keyer<'_> {
    pub fn make(&self, v: &Value, tv: &Value) -> Result<Key, Stop> {
        let part = self.dim.part.as_str();
        Ok(match self.dim.column.as_str() {
            EGROUP => self.egroup(v),
            EQUIP => self.equip(v),
            WORKDAY | SHIFT => return self.work(v, tv),
            _ if part.is_empty() => plain(v),
            _ if part == "bin" => self.bin(v),
            _ => date_part(part, v),
        })
    }

    fn equip_name(&self, v: &Value) -> String {
        self.equip.map_or_else(|| py_strip(&py_str_or_empty(v)).to_string(), |e| e.name(v))
    }

    /// 設備グループの段: 設備（まとめる前の 1 台）が入るグループ。入らない設備は「グループなし」（後ろ）
    fn egroup(&self, v: &Value) -> Key {
        let name = self.equip_name(v);
        let hit = self.sets.get(&self.dim.part).filter(|s| !name.is_empty() && !s.is_empty()).map(|s| s.place(&name));
        match hit {
            Some((g, Some(at))) => key(g.clone(), 0, at as f64, g.clone(), g),
            _ => key(NO_GROUP_KEY, 1, 0.0, "", NO_GROUP),
        }
    }

    fn equip(&self, v: &Value) -> Key {
        let name = self.equip_name(v);
        if name.is_empty() {
            return key("", 1, 0.0, "", NO_EQUIP);
        }
        let file = if matches!(self.equip, Some(Equip::Name(_))) { self.at as f64 } else { 0.0 };
        match self.groups.filter(|g| !g.is_empty()) {
            Some(g) => {
                let (g, at) = g.place(&name);
                key(g.clone(), 0, at.map_or(10_000.0 + file, |a| a as f64), g.clone(), g)
            }
            None => key(name.clone(), 0, file, name.clone(), name),
        }
    }

    fn work(&self, v: &Value, tv: &Value) -> Result<Key, Stop> {
        let empty = Clock::default();
        let clock = self.clock.unwrap_or(&empty);
        let (day, idx) = self.places.borrow_mut().get(v, tv, || clock.place(&to_datetime(v, tv).unwrap_or_default(), self.basis))?;
        if self.dim.column == WORKDAY {
            if day.is_empty() {
                return Ok(key("", 1, 0.0, "", "日付なし"));
            }
            let (k, label) = match self.dim.part.as_str() {
                "ym" => (day[..7].to_string(), format!("{}/{}", &day[..4], &day[5..7])),
                "year" => (day[..4].to_string(), format!("{}年", &day[..4])),
                _ => (day.clone(), day_label(&day)),
            };
            return Ok(key(k.clone(), 0, 0.0, k, label));
        }
        if idx >= 0 {
            let name = clock.segments[idx as usize].0.clone();
            return Ok(key(if self.by_name { name.clone() } else { idx.to_string() }, 0, idx as f64, name.clone(), name));
        }
        let name = if idx == OUTSIDE { "直の外" } else { "時刻なし" };
        Ok(key(idx.to_string(), 1, -idx as f64, name, name))
    }

    fn bin(&self, v: &Value) -> Key {
        let Some(f) = num_of(v) else { return key("", 1, 0.0, "", BLANK) };
        let (w, o) = (self.dim.width, self.dim.origin.unwrap_or(0.0));
        let s = o + ((f - o) / w + 1e-9).floor() * w;
        key(num_text(s), 0, s, "", format!("{}〜{}", num_text(s), num_text(s + w)))
    }
}

/// 値のまま: 数に読める字は数として 1 つ・空欄は 1 つ。
fn plain(v: &Value) -> Key {
    let num = |f: f64| {
        let t = num_text(f);
        key(format!("#{t}"), 0, f, "", t)
    };
    match sort_key(v) {
        SortKey::Empty => key("", 2, 0.0, "", BLANK),
        SortKey::Num(f) => num(f),
        SortKey::Same(x) => num(x.as_f64().unwrap_or(0.0)),
        SortKey::Text(s) => key(format!("${s}"), 1, 0.0, s.clone(), s),
    }
}

fn date_part(part: &str, v: &Value) -> Key {
    let Some(stamp) = to_datetime(v, &Value::Null) else { return key("", 1, 0.0, "", BLANK) };
    let trimmed = |s: &str, unit: &str| format!("{}{unit}", s.parse::<i64>().unwrap_or(0));
    let (k, label) = match part {
        "year" => (&stamp[..4], format!("{}年", &stamp[..4])),
        "ym" => (&stamp[..7], format!("{}/{}", &stamp[..4], &stamp[5..7])),
        "date" => (&stamp[..10], day_label(&stamp[..10])),
        "month" => (&stamp[5..7], trimmed(&stamp[5..7], "月")),
        "hour" if stamp.len() < 13 => return key("", 1, 0.0, "", "時刻なし"),
        "hour" => (&stamp[11..13], trimmed(&stamp[11..13], "時")),
        _ => {
            let n = NaiveDate::parse_from_str(&stamp[..10], "%Y-%m-%d").map_or(0, |d| d.weekday().num_days_from_monday());
            return key(n.to_string(), 0, f64::from(n), "", WEEK[n as usize]);
        }
    };
    key(k, 0, 0.0, k, label)
}
