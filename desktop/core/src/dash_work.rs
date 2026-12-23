//! 設備の稼働（§9.628・§9.797）: 作業の記録（測定データ・作業予定など）の作業開始・作業終了から、作業の区間・勤務時間・稼働率を出す。
//! ガントと「いまの作業」は `dash_ops.rs`・ABC 分析は `dash_abc.rs` が、ここで読んだ作業から作る。
//!
//! 作業（1本）: 作業開始が同じ行は、その工程で幅・丈で分割したロット（作業は1回）。区間は [作業開始, その行たちの作業終了のいちばん遅い時刻)。
//! 作業終了が無い・作業開始より前・[`MAX_HOURS`]を超える作業は区間を持たない（理由ごとの数を数える）。日を跨いだ作業で作業終了の日付が
//! 作業開始の日のままなら翌日と読む。
//!
//! 稼働率＝稼働時間 ÷ 勤務時間（利用者が決めた: 分母は直の時間）。勤務時間は設備の勤務体系の区分を期間の作業日ごとに並べた時間、
//! 稼働時間は作業の区間を重ねて（同じ時刻に2つ動いても1と数える）勤務時間と重なる分。勤務時間の外の稼働は別に数える。

use crate::dash_keys::{invalid, period_prefilter, shift_day, stamp_of, start_column, time_column, work_key, Clock, Period, Stop};
use crate::dash_pivot::{bad_formula, comma, count_of, date_of, lot_column, open, open_table, rows_of, Opened, Part};
use crate::datetext::to_datetime;
use crate::filter_sql::{qi, search_filter_where};
use crate::load_factor::round_to;
use crate::pyish::{py_float, py_str_or_empty, py_strip};
use chrono::{Duration, NaiveDate, NaiveDateTime, NaiveTime};
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

/// 1作業の長さの上限（これより長いのは読み違い・書き忘れとみなす。焼鈍炉の1回は20〜60時間）
pub const MAX_HOURS: i64 = 168;
const MAX_ROWS: i64 = 400_000;
/// ガントで期間より前に読む長さ（期間に続く作業の始まり）
const BACK_DAYS: i64 = MAX_HOURS / 24 + 1;

/// 1本の作業。
#[derive(Debug, Clone, Default)]
pub struct Op {
    pub start: Option<NaiveDateTime>,
    pub end: Option<NaiveDateTime>,
    /// 行の数
    pub n: i64,
    /// 列の並び（`vals`・`nums`と同じ順）
    pub cols: Arc<Vec<String>>,
    /// 最初の行の値
    pub vals: Vec<Value>,
    /// 数に読めた値の合計
    pub nums: Vec<Option<f64>>,
    /// 区間を出せない理由（空＝出せる）
    pub why: &'static str,
    /// 期間より前に始まった
    pub carry: bool,
    /// 期間の後に始まった（リードタイムのため）
    pub after: bool,
    /// いま動いている（終わりは「いま」）
    pub running: bool,
    /// 入っているロット番号 → その行の値（リードタイムのとき）
    pub lots: Vec<(String, Vec<Value>)>,
}

impl Op {
    fn at(&self, col: &str) -> Option<usize> {
        self.cols.iter().position(|c| c == col)
    }

    pub fn val(&self, col: &str) -> &Value {
        self.at(col).and_then(|i| self.vals.get(i)).unwrap_or(&Value::Null)
    }

    pub fn num(&self, col: &str) -> f64 {
        self.at(col).and_then(|i| *self.nums.get(i)?).unwrap_or(0.0)
    }

    /// 作業時間（分）。区間が分からない・いま動いている作業は None。
    pub fn minutes(&self) -> Option<f64> {
        (!self.running).then_some(minutes(self.start?, self.end?))
    }
}

/// 読んだ1設備の作業。
#[derive(Debug, Default)]
pub struct Read {
    pub ops: Vec<Op>,
    pub start: String,
    pub end: String,
    pub range: Option<(String, String)>,
    /// ロット番号の列
    pub lot: String,
}

/// 作業の読み方。
#[derive(Debug, Clone, Default)]
pub struct Want {
    pub search: Value,
    pub filters: Value,
    pub calc: Value,
    pub period: Value,
    /// 作業開始・作業終了の列（空は見つける）
    pub start: String,
    pub end: String,
    /// 作業ごとに持たせる列
    pub cols: Vec<String>,
    /// ガント: 期間より前に始まって期間にも動いている作業と、いま動いている作業も読む
    pub reach: bool,
    /// リードタイム: ロットごとの値を持ち、期間の前後この日数の作業も読む
    pub lots: bool,
    pub around: i64,
}

pub fn minutes(a: NaiveDateTime, b: NaiveDateTime) -> f64 {
    (b - a).num_milliseconds() as f64 / 60_000.0
}

pub(crate) fn plus_minutes(t: NaiveDateTime, m: f64) -> NaiveDateTime {
    t + Duration::milliseconds((m * 60_000.0).round() as i64)
}

/// 'YYYY-MM-DD HH:MM[:SS]' → 日時（時刻の無い日付・読めない字は None）。
pub(crate) fn dt(stamp: &str) -> Option<NaiveDateTime> {
    let s = stamp.replacen('T', " ", 1);
    ["%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M"].iter().find_map(|f| NaiveDateTime::parse_from_str(&s, f).ok())
}

fn day(s: &str) -> Result<NaiveDate, Stop> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|e| Stop::Broken(e.to_string()))
}

fn at_minute(d: NaiveDate, m: i64) -> NaiveDateTime {
    d.and_time(NaiveTime::MIN) + Duration::minutes(m)
}

// ---------------------------------------------------------------- 勤務時間（直の時間帯）
/// '8:15' → 495（0時からの分）。読めなければ 0（勤務区分の時刻はマスタが確かめてある）。
fn hm(v: &str) -> i64 {
    let v = py_strip(v);
    let Some((h, m)) = v.split_once(':') else { return 0 };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    match m.get(..2) {
        Some(m) if h.len() <= 2 && digits(h) && digits(m) => h.parse::<i64>().unwrap_or(0) * 60 + m.parse::<i64>().unwrap_or(0),
        _ => 0,
    }
}

/// 勤務時間の1つ: 始め・終わり・直の名前・作業日。
pub type Window = (NaiveDateTime, NaiveDateTime, String, String);

/// 作業日 first〜last（両端を含む）の勤務時間（始めの順）。日を跨ぐ区分は0時で分け、それぞれの作業日を`Clock::place`で決める。
pub fn shift_windows(clock: &Clock, first: &str, last: &str, basis: &str) -> Result<Vec<Window>, Stop> {
    let mut out: Vec<Window> = Vec::new();
    let (mut d, hi) = (shift_day(day(first)?, -1), shift_day(day(last)?, 1));
    while d <= hi {
        for (name, start, end) in &clock.segments {
            let (s, e) = (hm(start), hm(end));
            let pieces = if e > s { vec![(s, e)] } else { vec![(s, 24 * 60), (24 * 60, 24 * 60 + e)] };
            for (a, b) in pieces.into_iter().filter(|(a, b)| a < b) {
                let (x, y) = (at_minute(d, a), at_minute(d, b));
                let (on, _) = clock.place(&stamp_of(x), basis)?;
                if *first <= *on && *on <= *last {
                    out.push((x, y, name.clone(), on));
                }
            }
        }
        d = shift_day(d, 1);
    }
    out.sort_by_key(|w| w.0);
    Ok(out)
}

/// 作業日 first〜last の区切り → [(始め, 終わり, 作業日)]。現場歴はその作業日に入る時刻の始め〜次の作業日の始め（交替勤務なら7:00〜翌7:00）、
/// 太陽暦・勤務体系が無ければ0時〜翌0時。区分の始め・終わりのあいだは作業日が変わらないので、その時刻だけを調べる。
pub fn work_days(clock: &Clock, first: &str, last: &str, basis: &str) -> Result<Vec<(NaiveDateTime, NaiveDateTime, String)>, Stop> {
    let mut marks = BTreeSet::from([0]);
    if basis == "work" {
        marks.extend(clock.segments.iter().flat_map(|(_, s, e)| [hm(s), hm(e)]));
    }
    let begin = |d: NaiveDate| -> Result<NaiveDateTime, Stop> {
        for c in [-1, 0, 1].map(|n| shift_day(d, n)) {
            for m in &marks {
                let t = at_minute(c, *m);
                if clock.place(&stamp_of(t), basis)?.0 == d.to_string() {
                    return Ok(t);
                }
            }
        }
        Ok(at_minute(d, 0))
    };
    let (mut d, hi, mut out) = (day(first)?, day(last)?, Vec::new());
    while d <= hi {
        out.push((begin(d)?, begin(shift_day(d, 1))?, d.to_string()));
        d = shift_day(d, 1);
    }
    Ok(out)
}

type Span = (NaiveDateTime, NaiveDateTime);

/// 区間を重ねる（同じ時刻に2つの作業が動いても1と数える）。
fn merge(mut spans: Vec<Span>) -> Vec<Span> {
    spans.sort();
    let mut out: Vec<Span> = Vec::new();
    for (a, b) in spans {
        match out.last_mut().filter(|l| a <= l.1) {
            Some(l) => l.1 = l.1.max(b),
            None => out.push((a, b)),
        }
    }
    out
}

/// 作業の並びと勤務時間 → {shiftMin, busyMin, outsideMin, rate, byShift}。clip … 勤務時間の外の稼働を、この範囲の中だけで数える。
pub fn utilization(ops: &[Op], windows: &[Window], clip: Option<Span>) -> Map<String, Value> {
    let mut spans = merge(ops.iter().filter_map(|o| Some((o.start?, o.end?))).collect());
    if let Some((lo, hi)) = clip {
        spans = spans.into_iter().filter(|(a, b)| *b > lo && *a < hi).map(|(a, b)| (a.max(lo), b.min(hi))).collect();
    }
    let mut by: Vec<(&str, &str, f64, f64)> = Vec::new();
    for (a, b, name, on) in windows {
        let i = by.iter().position(|x| x.0 == on && x.1 == name).unwrap_or_else(|| {
            by.push((on, name, 0.0, 0.0));
            by.len() - 1
        });
        by[i].2 += minutes(*a, *b);
        by[i].3 += spans.iter().map(|(x, y)| minutes(*x.max(a), *y.min(b)).max(0.0)).sum::<f64>();
    }
    let (shift, busy): (f64, f64) = by.iter().fold((0.0, 0.0), |t, x| (t.0 + x.2, t.1 + x.3));
    let total: f64 = spans.iter().map(|(a, b)| minutes(*a, *b)).sum();
    let rate = |b: f64, m: f64| if m > 0.0 { json!(round_to(b / m, 4)) } else { Value::Null };
    let one = |(day, name, m, b): &(&str, &str, f64, f64)| json!({"day": day, "shift": name, "min": round_to(*m, 2), "busy": round_to(*b, 2), "rate": rate(*b, *m)});
    let out = json!({"shiftMin": round_to(shift, 2), "busyMin": round_to(busy, 2), "outsideMin": round_to((total - busy).max(0.0), 2),
                     "rate": rate(busy, shift), "byShift": by.iter().map(one).collect::<Vec<_>>()});
    out.as_object().cloned().unwrap_or_default()
}

// ---------------------------------------------------------------- 日時を読む
/// 作業終了の列: 選んだ列 → 既定の名前 → 作業開始の列の「開始」を「終了」にした名前 → 「作業終了」を含む日付・日時の列。無ければ空。
fn end_column(cs: &[String], preferred: &str, start: &str) -> String {
    let has = |c: &str| cs.iter().any(|x| x == c);
    if !preferred.is_empty() && has(preferred) {
        return preferred.into();
    }
    if let Some(c) = ["BOX実績_作業終了_日付", "作業終了日時", "作業終了"].into_iter().find(|c| has(c)) {
        return c.into();
    }
    let pair = start.replace("開始", "終了");
    if start.contains("開始") && has(&pair) {
        return pair;
    }
    cs.iter().find(|c| c.contains("作業終了") && (c.contains("日付") || c.contains("日時"))).cloned().unwrap_or_default()
}

/// 日時を読む列の順 [(列, 時刻の列 か 空)]: first → 同じ言葉（作業開始・作業終了）を持つほかの日付・日時の列。
fn stamp_columns(cs: &[String], first: &str, word: &str) -> Vec<(String, String)> {
    let mine = |c: &&String| *c != first && c.contains(word) && ["日付", "日時", "時分秒"].iter().any(|k| c.contains(k));
    let mut out: Vec<(String, String)> = Vec::new();
    for c in std::iter::once(first).chain(cs.iter().filter(mine).map(String::as_str)) {
        if !out.iter().any(|x| x.0 == c) {
            out.push((c.to_string(), time_column(cs, c)));
        }
    }
    out
}

/// 日時の数（1899/12/30 からの日数。小数は時刻・1954〜2119年）→ 日時の字。範囲の外・数でない字は None。
fn serial(v: &Value) -> Option<String> {
    let f = match v {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) if s.contains('.') => py_float(s)?,
        _ => return None,
    };
    if !(20_000.0..80_000.0).contains(&f) {
        return None;
    }
    let base = NaiveDate::from_ymd_opt(1899, 12, 30)?.and_time(NaiveTime::MIN);
    Some(stamp_of(base + Duration::seconds((f * 86_400.0).round_ties_even() as i64)))
}

/// 列の組の値 [(値, 時刻の値)] → (日時, 日付だけの字, 何が読めなかったか)。選んだ列で時刻まで読めない行は、次の列で読む。
fn read_stamp(row: &[Value], from: usize, pairs: usize) -> (Option<NaiveDateTime>, String, &'static str) {
    let (mut date, mut why) = (String::new(), "blank");
    for i in 0..pairs {
        let (v, t) = (&row[from + 2 * i], &row[from + 2 * i + 1]);
        if v.is_null() || v.as_str().is_some_and(|s| py_strip(s).is_empty()) {
            continue;
        }
        let read = || to_datetime(v, t);
        let mut stamp = if v.is_string() || crate::pyish::truthy(t) { read() } else { serial(v).or_else(read) };
        if stamp.as_ref().is_some_and(|s| s.len() == 10) && v.as_str().is_some_and(|s| s.contains('.')) {
            stamp = serial(v).or(stamp);
        }
        let Some(s) = stamp else {
            if why == "blank" {
                why = "unread";
            }
            continue;
        };
        if let Some(t) = dt(&s) {
            return (Some(t), s[..10].to_string(), "");
        }
        if date.is_empty() {
            date = s;
        }
        why = "notime";
    }
    (None, date, why)
}

/// 分割した行のうち、いちばん分かることの多い理由（時刻が無い ＞ 読めない ＞ 空）。
fn why_rank(w: &str) -> i32 {
    ["blank", "unread", "notime"].iter().position(|x| *x == w).map_or(0, |i| i as i32 + 1)
}

fn why_text(w: &str) -> String {
    match w {
        "blank" => "作業終了が空".into(),
        "notime" => "作業終了に時刻が無い".into(),
        "unread" => "作業終了が日時と読めない".into(),
        "before" => "作業終了が作業開始より前".into(),
        "long" => format!("{} 日より長い", MAX_HOURS / 24),
        "nostart" => "作業開始が日時と読めない".into(),
        "last" => "最後の作業の作業終了が空".into(),
        other => other.into(),
    }
}

/// 区間を出せない作業の理由ごとの数 → {理由の字: 本数}（多い順）。
pub fn reasons<'a>(ops: impl IntoIterator<Item = &'a Op>) -> Value {
    let mut by: Vec<(&str, i64)> = Vec::new();
    for o in ops.into_iter().filter(|o| o.end.is_none() && !o.why.is_empty()) {
        match by.iter_mut().find(|x| x.0 == o.why) {
            Some(x) => x.1 += 1,
            None => by.push((o.why, 1)),
        }
    }
    by.sort_by_key(|x| -x.1);
    Value::Object(by.into_iter().map(|(k, n)| (why_text(k), json!(n))).collect())
}

// ---------------------------------------------------------------- 作業を読む
/// 読む列の並びと、期間・列の決めごと。
struct Plan {
    starts: Vec<(String, String)>,
    ends: Vec<(String, String)>,
    want: Arc<Vec<String>>,
    lot: Option<usize>,
    span: Option<(String, String)>,
    /// 期間が作業開始以外の日付の列のとき、その列
    by_date: String,
    /// 期間の前（carry）・後（after）として拾う日の端
    edge: (String, String),
}

/// 1つの表（1設備）の作業。期間は作業日（@workday）か日付の列で、作業開始の作業日が入る作業だけ。
pub fn read_ops(part: &Part, w: &Want, now: NaiveDateTime) -> Result<Read, Stop> {
    let (clock, basis) = part.work.as_ref().map_or_else(|| (Arc::default(), "work"), |x| (x.clock.clone(), x.basis.as_str()));
    let c = open(&part.path)?;
    let o = open_table(&c, part, &w.calc)?;
    let hint = if w.start.is_empty() { part.work.as_ref().map_or("", |x| &x.start) } else { &w.start };
    let start = start_column(&o.cs, hint);
    if start.is_empty() {
        return invalid("作業開始の列がありません（測定データ・作業予定で使えます。組む所の「作業開始」で選んでください）。");
    }
    let end = end_column(&o.cs, &w.end, &start);
    if end.is_empty() {
        return invalid("作業終了の列が見つかりません（組む所の「作業終了の列」で選んでください）。");
    }
    let lot = lot_column(&o.cs);
    let mut want: Vec<String> = Vec::new();
    for x in w.cols.iter().chain([&lot]).filter(|x| o.cs.contains(x)) {
        if !want.contains(x) {
            want.push(x.clone());
        }
    }
    let bad: Vec<String> = want.iter().filter(|x| o.calc.broken.contains(x)).cloned().collect();
    if !bad.is_empty() {
        return bad_formula(&bad);
    }
    let period = Period::clean(&w.period)?;
    let span = match &period {
        Some(p) => Some(p.range(&p.today(Some((&clock, basis)), now)?)?),
        None => None,
    };
    let back = if w.around > 0 { w.around } else { BACK_DAYS };
    let edge = match &span {
        Some((a, b)) => {
            (shift_day(day(a)?, -back).to_string(), if w.around > 0 { shift_day(day(b)?, back).to_string() } else { String::new() })
        }
        None => Default::default(),
    };
    let plan = Plan {
        starts: stamp_columns(&o.cs, &start, "作業開始"),
        ends: stamp_columns(&o.cs, &end, "作業終了"),
        lot: want.iter().position(|x| *x == lot).filter(|_| w.lots),
        want: Arc::new(want),
        by_date: period.as_ref().filter(|p| !p.on_work() && p.column != start).map(|p| p.column.clone()).unwrap_or_default(),
        span,
        edge,
    };
    let data = read_rows(&c, &o, w, &plan, period.as_ref(), &start, now)?;
    let (ops, newest) = gather(&data, &plan, &clock, basis, w)?;
    Ok(Read { ops: settle(ops, w.reach, newest, now), start, end, range: plan.span, lot })
}

/// 表を開いて、作業を組み立てるのに要る列だけを読む。
fn read_rows(
    c: &rusqlite::Connection,
    o: &Opened,
    w: &Want,
    plan: &Plan,
    period: Option<&Period>,
    start: &str,
    now: NaiveDateTime,
) -> Result<Vec<Vec<Value>>, Stop> {
    let (mut parts, mut params) = search_filter_where(&o.raw, &w.search, &w.filters, date_of(now), &o.calc.exprs);
    if let (Some(p), Some(span)) = (period, &plan.span) {
        let col = if p.on_work() { start } else { &p.column };
        if !o.cs.iter().any(|x| x == col) {
            return invalid(format!("期間で絞る列「{col}」がありません。"));
        }
        if o.raw.iter().any(|x| x == col) {
            let lo = if w.reach || w.around > 0 { &plan.edge.0 } else { &span.0 };
            let hi = if w.around > 0 { &plan.edge.1 } else { &span.1 };
            let (q, ps) = period_prefilter(col, &(lo.clone(), hi.clone()));
            parts.push(q);
            params.extend(ps);
        }
    }
    let filter = if parts.is_empty() { String::new() } else { format!(" WHERE {}", parts.join(" AND ")) };
    let t = qi(&o.table);
    let n = count_of(c, &format!("SELECT COUNT(*) FROM {t}{filter}"), &params)?;
    if n > MAX_ROWS {
        return invalid(format!("当たる行が多すぎます（{} 行。{} 行まで）。期間・条件で絞ってください。", comma(n), comma(MAX_ROWS)));
    }
    let pairs = plan.starts.iter().chain(&plan.ends).flat_map(|(a, b)| [a, b]);
    let one = |x: &String| if x.is_empty() { "NULL".into() } else { o.calc.exprs.get(x).cloned().unwrap_or_else(|| qi(x)) };
    let mut sel: Vec<String> = pairs.chain(plan.want.iter()).map(one).collect();
    if !plan.by_date.is_empty() {
        sel.push(one(&plan.by_date));
    }
    rows_of(c, &format!("SELECT {} FROM {t}{filter}", sel.join(", ")), &params)
}

/// 期間のどこか。
enum When {
    Inside,
    Before,
    After,
}

impl Plan {
    fn when(&self, day: &str, w: &Want, timed: bool) -> Option<When> {
        let Some((lo, hi)) = &self.span else { return Some(When::Inside) };
        if day.is_empty() {
            return None;
        }
        if lo.as_str() <= day && day <= hi {
            return Some(When::Inside);
        }
        if (w.reach || w.around > 0) && self.edge.0.as_str() <= day && day < lo && timed {
            return Some(When::Before);
        }
        (w.around > 0 && hi.as_str() < day && day <= self.edge.1.as_str() && timed).then_some(When::After)
    }
}

/// 読んだ行 → 作業（作業開始が同じ行は1作業）と、読んだ行でいちばん新しい作業開始（いま動いている作業を決める）。
fn gather(data: &[Vec<Value>], p: &Plan, clock: &Clock, basis: &str, w: &Want) -> Result<(Vec<Op>, Option<NaiveDateTime>), Stop> {
    let (ns, ne) = (p.starts.len(), p.ends.len());
    let vals = 2 * (ns + ne);
    let (mut ops, mut at, mut newest) = (Vec::<Op>::new(), HashMap::<String, usize>::new(), None);
    let mut days: HashMap<String, String> = HashMap::new();
    for row in data {
        let (s, date, _) = read_stamp(row, 0, ns);
        let stamp = s.map_or(date, stamp_of);
        newest = newest.max(s);
        let mut when = When::Inside;
        if p.span.is_some() {
            let on = if !p.by_date.is_empty() {
                let d = to_datetime(&row[vals + p.want.len()], &Value::Null).unwrap_or_default();
                d.get(..10).unwrap_or("").to_string()
            } else if let Some(d) = days.get(&stamp) {
                d.clone()
            } else {
                let d = if stamp.is_empty() { String::new() } else { clock.place(&stamp, basis)?.0 };
                days.insert(stamp.clone(), d.clone());
                d
            };
            let Some(x) = p.when(&on, w, s.is_some()) else { continue };
            when = x;
        }
        let key = if s.is_some() { stamp } else { work_key(&row[0], &row[1]) };
        let key = if key.is_empty() { format!("#{}", ops.len()) } else { key }; // 作業開始が空の行は1行で1作業
        let i = *at.entry(key).or_insert_with(|| {
            ops.push(Op {
                start: s,
                cols: p.want.clone(),
                vals: row[vals..vals + p.want.len()].to_vec(),
                nums: vec![None; p.want.len()],
                why: if s.is_some() { "" } else { "nostart" },
                carry: matches!(when, When::Before),
                after: matches!(when, When::After),
                ..Default::default()
            });
            ops.len() - 1
        });
        take_row(&mut ops[i], row, 2 * ns, ne, p.lot);
    }
    Ok((ops, newest))
}

/// 1行を作業へ足す（作業終了のいちばん遅い時刻・理由・ロットごとの値・数の合計）。
fn take_row(o: &mut Op, row: &[Value], ends: usize, ne: usize, lot: Option<usize>) {
    o.n += 1;
    let (mut e, _, why) = read_stamp(row, ends, ne);
    if let (Some(x), Some(s)) = (e, o.start) {
        if x < s && x.date() == s.date() {
            e = Some(x + Duration::days(1)); // 日を跨いだ作業で、作業終了の日付が作業開始の日のまま（時刻だけが翌日）
        }
    }
    if e.is_some() && e > o.end {
        o.end = e;
    } else if e.is_none() && o.end.is_none() && why_rank(why) > why_rank(o.why) {
        o.why = why;
    }
    let vals = &row[ends + 2 * ne..][..o.cols.len()];
    if let Some(i) = lot {
        let n = py_strip(&py_str_or_empty(&vals[i])).to_string();
        if !n.is_empty() && !o.lots.iter().any(|x| x.0 == n) {
            o.lots.push((n, vals.to_vec()));
        }
    }
    for (n, v) in o.nums.iter_mut().zip(vals) {
        if let Some(f) = number(v) {
            *n = Some(n.unwrap_or(0.0) + f);
        }
    }
}

/// `float(値)`（読めなければ None）。
pub(crate) fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => py_float(s),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    }
}

/// 作業の区間を決める（作業終了が無い・前・長すぎる作業は区間を持たない）→ 作業開始の順。
fn settle(mut ops: Vec<Op>, reach: bool, newest: Option<NaiveDateTime>, now: NaiveDateTime) -> Vec<Op> {
    let most = Duration::hours(MAX_HOURS);
    for o in &mut ops {
        match (o.start, o.end) {
            (None, _) => (o.end, o.why) = (None, "nostart"),
            (Some(s), Some(e)) => {
                o.why = if e <= s {
                    "before"
                } else if e - s > most {
                    "long"
                } else {
                    ""
                };
                if !o.why.is_empty() {
                    o.end = None;
                }
            }
            _ if o.why.is_empty() => o.why = "blank",
            _ => {}
        }
    }
    sort_by_start(&mut ops);
    if !reach {
        return ops;
    }
    // いま動いている作業: 読んだ中でいちばん新しく始まり、作業終了がまだ空で、始まって MAX_HOURS 以内（いままでの区間にする）
    if let Some(o) = ops.iter_mut().rev().find(|o| o.start.is_some()) {
        let since = o.start.map_or(Duration::zero(), |s| now - s);
        if o.end.is_none() && o.why == "blank" && o.start == newest && since > Duration::zero() && since <= most {
            (o.end, o.running, o.why) = (Some(now), true, "");
        }
    }
    ops.retain(|o| !(o.carry && o.end.is_none())); // 期間より前に始まり、区間の分からない作業は出さない（数にも入れない）
    ops
}

/// 作業開始の順（分からない作業は後ろ）。
pub(crate) fn sort_by_start(ops: &mut [Op]) {
    ops.sort_by_key(|o| (o.start.is_none(), o.start));
}
