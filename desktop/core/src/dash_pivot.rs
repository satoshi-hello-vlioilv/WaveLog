//! ダッシュボードのピボット集計（§9.796。`backend/dashboard/pivot.py` の写し・試験表で見張る。まだ呼ばない＝答えるのは Python）。
//!
//! 一覧と同じ絞り込み（検索・条件・計算列）に当たる全件を数える。いくつかのファイル（`Part`）を 1 つの集計にまとめる
//! （測定データの全設備など）。小計・総計は、行・列の段の頭（0〜n 段）の組すべてを数える——ロット数・平均は下の段から
//! 足し合わせられないので、組ごとに数える。段と期間の決め方は `dash_keys.rs`、値の決め方は `dash_aggregate.rs`。
//!
//! 答え: {dims: {rows, cols}, measures, orders（段ごとの鍵の並び）, labels（鍵 → 見せる字）, cells: [{r, c, v}], count, truncated,
//! bins, stats, boxes, months, period, ignoredFilters …}。

use crate::dash_aggregate::{self as agg, clean_num, num_json, quantile, Acc, Cell, Hold};
use crate::dash_equip::{norm, Groups};
use crate::dash_keys::{
    clean_dims, day_dim, dicts, invalid, period_prefilter, start_column, time_column, work_key, Clock, Dim, Equip, Key, Keyer, Memo,
    Period, Stop, EQUIP, SHIFT, WORKDAY,
};
use crate::datetext::to_date;
use crate::filter_sql::{qi, search_filter_where};
use crate::formula::{CalcColumns, V};
use crate::pyish::{py_str_or_empty, py_strip, Date};
use crate::sort_order::num_of;
use crate::sqlfn::{json_of, sql_of};
use chrono::{Datelike, NaiveDateTime};
use rusqlite::functions::FunctionFlags;
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub const TABLES: &[&str] = &["仕掛", "品質データ", "品質情報", "品質", "実績"];
const LOT_COLUMNS: &[&str] = &["ロット番号", "ﾛｯﾄ番号", "ロット№", "LTNO"];
const DATE_SAMPLE: usize = 60; // 日付の列か見分けるときに読む値の数
const DATE_RATIO: f64 = 0.8; // そのうち日付と読める割合がこれ以上なら日付の列
const MAX_MEASURES: usize = 6;
const MAX_ROW_KEYS: usize = 2000; // 行のいちばん下の段の鍵の数（超えたら先頭から。truncated）
const MAX_COL_KEYS: usize = 120;
const MAX_ROWS: i64 = 1_000_000;

/// 作業の記録（測定データ・作業予定）の決め方。
#[derive(Debug, Clone)]
pub struct Work {
    pub clock: Arc<Clock>,
    /// work（現場歴）か cal（太陽暦）
    pub basis: String,
    pub start: String,
}

/// 数える 1 つのファイル（作業の記録なら 1 設備の表）。
#[derive(Debug, Clone, Default)]
pub struct Part {
    pub path: PathBuf,
    pub table: String,
    pub preferred: String,
    pub candidates: Option<Vec<String>>,
    pub work: Option<Work>,
    pub equip: Option<Equip>,
    pub name: String,
}

impl Part {
    /// 読む表（決めた表 → 既定の表 → 候補の名前 → 先頭）。無ければ None。
    pub(crate) fn pick(&self, names: &[String]) -> Option<String> {
        let has = |t: &str| !t.is_empty() && names.iter().any(|n| n == t);
        if has(&self.table) {
            return Some(self.table.clone());
        }
        if has(&self.preferred) {
            return Some(self.preferred.clone());
        }
        let listed = match &self.candidates {
            Some(c) => c.iter().find(|t| has(t)).cloned(),
            None => TABLES.iter().find(|t| has(t)).map(|t| t.to_string()),
        };
        listed.or_else(|| names.first().cloned())
    }
}

/// 問い合わせ（段・値・条件・期間・設備のまとめ）。
#[derive(Debug, Clone, Default)]
pub struct Query {
    pub search: Value,
    pub filters: Value,
    pub rows: Value,
    pub cols: Value,
    pub measures: Value,
    /// "YYYY-MM"（日の段があるときだけ効く）
    pub month: String,
    /// 箱ひげの列
    pub spread: String,
    pub period: Value,
    pub calc: Value,
    /// 数える設備の名前（空はすべて）
    pub equips: Vec<String>,
    /// 設備のまとめ {groups, rest, other}
    pub egroups: Value,
    /// 設備グループの段のまとめ方の名前 → [{name, members, rules, except}]
    pub sets: Value,
}

// ---------------------------------------------------------------- 開く・列・計算列
fn broken(e: crate::tables::Fail) -> Stop {
    Stop::Broken(e.msg)
}

pub(crate) fn open(path: &Path) -> Result<Connection, Stop> {
    let c = crate::tables::open_ro(path).map_err(broken)?;
    crate::sqlfn::register(&c)?;
    Ok(c)
}

/// 開いた表: 表の名前・列（計算列を後ろに足した並び）・計算列の式。
pub(crate) struct Opened {
    pub table: String,
    pub raw: Vec<String>,
    pub cs: Vec<String>,
    pub calc: Calc,
}

/// 接続に登録した計算列。
#[derive(Default)]
pub(crate) struct Calc {
    /// 名前 → SQL の式
    pub exprs: BTreeMap<String, String>,
    pub broken: Vec<String>,
    pub columns: Option<Arc<CalcColumns>>,
}

pub(crate) fn open_table(c: &Connection, part: &Part, calc: &Value) -> Result<Opened, Stop> {
    let names = crate::tables::table_names(c).map_err(broken)?;
    let table = part.pick(&names).ok_or_else(|| Stop::Broken("表が 1 つもありません。".into()))?;
    let raw: Vec<String> = c.prepare(&format!("SELECT * FROM {} LIMIT 0", qi(&table)))?.column_names().map(str::to_string).collect();
    let calc = register_calc(c, calc, &raw)?;
    let mut cs = raw.clone();
    if let Some(cc) = &calc.columns {
        cs.extend(cc.calcs.iter().filter(|n| calc.exprs.contains_key(*n)).cloned());
    }
    Ok(Opened { table, raw, cs, calc })
}

/// 計算列を接続に SQLite の関数として登録する（同じ値の組は 1 回だけ計算する）。
fn register_calc(c: &Connection, calc: &Value, cs: &[String]) -> Result<Calc, Stop> {
    let pairs = |k: &str| -> Vec<(String, String)> {
        calc[k].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect()
    };
    let formulas = pairs("formulas");
    if formulas.is_empty() {
        return Ok(Calc::default());
    }
    let cc = Arc::new(CalcColumns::new(&formulas, &pairs("names"), cs));
    let mut out = Calc { columns: Some(cc.clone()), ..Default::default() };
    for (i, name) in cc.calcs.iter().enumerate() {
        if cc.broken(name) {
            out.broken.push(name.clone());
            continue;
        }
        let deps = cc.raw_deps(name);
        let (run, me, memo) = (cc.clone(), name.clone(), Mutex::new(HashMap::<Vec<Value>, Value>::new()));
        let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
        c.create_scalar_function(format!("TpaCalc{i}").as_str(), deps.len() as i32, flags, move |ctx| {
            let vals: Vec<Value> = (0..ctx.len()).map(|i| json_of(ctx.get_raw(i))).collect();
            let mut memo = memo.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(hit) = memo.get(&vals) {
                return Ok(sql_of(hit));
            }
            let args: Vec<V> = vals.iter().map(V::from_json).collect();
            let got = run.run(&me, &args).to_json();
            if memo.len() > 200_000 {
                memo.clear();
            }
            let out = sql_of(&got);
            memo.insert(vals, got);
            Ok(out)
        })?;
        out.exprs.insert(name.clone(), format!("TpaCalc{i}({})", deps.iter().map(|d| qi(d)).collect::<Vec<_>>().join(", ")));
    }
    Ok(out)
}

pub(crate) fn bad_formula<T>(names: &[String]) -> Result<T, Stop> {
    invalid(format!("計算列「{}」の式が読めません（一覧の「表示列」で式を直してください）。", names.join("」「")))
}

/// ロット番号の列（ロット数を数える鍵）。無ければ ""。
pub(crate) fn lot_column(cs: &[String]) -> String {
    LOT_COLUMNS.iter().find(|c| cs.iter().any(|x| x == *c)).map(|c| c.to_string()).unwrap_or_default()
}

pub(crate) fn date_of(now: NaiveDateTime) -> Date {
    Date { y: i64::from(now.year()), m: i64::from(now.month()), d: i64::from(now.day()) }
}

pub(crate) fn rows_of(c: &Connection, sql: &str, params: &[Value]) -> Result<Vec<Vec<Value>>, Stop> {
    let mut st = c.prepare(sql)?;
    let n = st.column_count();
    let got = st.query_map(params_from_iter(params.iter().map(sql_of)), |r| (0..n).map(|i| Ok(json_of(r.get_ref(i)?))).collect())?;
    Ok(got.collect::<Result<_, _>>()?)
}

pub(crate) fn count_of(c: &Connection, sql: &str, params: &[Value]) -> Result<i64, Stop> {
    Ok(c.query_row(sql, params_from_iter(params.iter().map(sql_of)), |r| r.get(0))?)
}

pub(crate) fn comma(n: i64) -> String {
    let s = n.to_string();
    let head = s.len() % 3;
    let mut out = s[..head].to_string();
    for (i, ch) in s[head..].chars().enumerate() {
        if i % 3 == 0 && !out.is_empty() {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

// ---------------------------------------------------------------- 1 つのファイルを読む
type At = (Option<usize>, Option<usize>);

/// 開いて読んだ 1 つのファイル。列の位置は読んだ行の中の番号。
struct State {
    name: String,
    table: String,
    rd: Vec<Dim>,
    cd: Vec<Dim>,
    measures: Vec<Value>,
    pos: Vec<At>,
    mpos: Vec<Option<usize>>,
    dpos: Vec<Option<usize>>,
    bpos: Option<usize>,
    lots_by: &'static str,
    kpos: At,
    ppos: At,
    epos: Option<usize>,
    start: String,
    data: Vec<Vec<Value>>,
    work: Option<Work>,
    equip: Option<Equip>,
    ignored: Vec<String>,
    places: RefCell<Memo<(String, i64)>>,
}

impl State {
    fn clock(&self) -> Option<(&Clock, &str)> {
        self.work.as_ref().map(|w| (w.clock.as_ref(), w.basis.as_str()))
    }

    fn dims(&self) -> impl Iterator<Item = &Dim> {
        self.rd.iter().chain(&self.cd)
    }

    fn keyer<'a>(&'a self, dim: &'a Dim, sets: &'a BTreeMap<String, Groups>) -> Keyer<'a> {
        Keyer {
            dim,
            clock: self.work.as_ref().map(|w| w.clock.as_ref()),
            basis: self.work.as_ref().map_or("work", |w| &w.basis),
            equip: self.equip.as_ref(),
            at: 0,
            by_name: false,
            groups: None,
            sets,
            places: &self.places,
        }
    }

    /// 1 つの段の鍵から決めた答え（`pick`）を、行ごとに並べる。
    fn each<T: Clone>(&self, dim: &Dim, at: At, pick: impl Fn(Key) -> T) -> Result<Vec<T>, Stop> {
        let sets = BTreeMap::new();
        let (k, mut memo) = (self.keyer(dim, &sets), Memo::default());
        let get = |r: &Vec<Value>| {
            let (v, t) = cells_at(r, at);
            memo.get(v, t, || k.make(v, t).map(&pick))
        };
        self.data.iter().map(get).collect()
    }

    /// 印の立った行だけを残す。
    fn keep(&mut self, marks: &[bool]) {
        let mut it = marks.iter();
        self.data.retain(|_| *it.next().unwrap_or(&false));
    }
}

const NONE: &Value = &Value::Null;

fn cells_at(r: &[Value], at: At) -> (&Value, &Value) {
    (at.0.map_or(NONE, |i| &r[i]), at.1.map_or(NONE, |i| &r[i]))
}

/// 読む列の並び（同じ列は 1 回だけ）。
#[derive(Default)]
struct Need(Vec<String>);

impl Need {
    fn take(&mut self, col: &str) -> Option<usize> {
        if col.is_empty() {
            return None;
        }
        Some(self.0.iter().position(|c| c == col).unwrap_or_else(|| {
            self.0.push(col.to_string());
            self.0.len() - 1
        }))
    }
}

fn str_at(v: &Value, k: &str) -> String {
    v.get(k).map(py_str_or_empty).unwrap_or_default()
}

/// 段・値に使った計算列のうち、式の読めない物。
fn broken_used(q: &Query, calc: &Calc) -> Vec<String> {
    let mut used = BTreeSet::new();
    for (v, keys) in [(&q.rows, &["column"][..]), (&q.cols, &["column"]), (&q.measures, &["column", "per"])] {
        for x in dicts(v, usize::MAX, "").unwrap_or_default() {
            used.extend(keys.iter().map(|k| str_at(&x, k)));
        }
    }
    used.into_iter().filter(|x| calc.broken.contains(x)).collect()
}

fn clean_measures(v: &Value, cs: &[String]) -> Result<Vec<Value>, Stop> {
    let has = |c: &str| cs.iter().any(|x| x == c);
    let out: Vec<Value> =
        dicts(v, MAX_MEASURES, "値")?.iter().map(|m| agg::clean(m, &has).map_err(Stop::Invalid)).collect::<Result<_, _>>()?;
    Ok(if out.is_empty() { vec![json!({"agg": "count", "column": ""})] } else { out })
}

/// 箱ひげ・期間の列があるか。
fn check_columns(q: &Query, period: Option<&Period>, cs: &[String], start: &str) -> Result<(), Stop> {
    if !q.spread.is_empty() && !cs.contains(&q.spread) {
        return invalid(format!("箱ひげの列「{}」がありません。", q.spread));
    }
    match period {
        Some(p) if !p.on_work() && !cs.contains(&p.column) => invalid(format!("期間で絞る列「{}」がありません。", p.column)),
        Some(p) if p.on_work() && start.is_empty() => invalid("作業日の期間は作業実績だけで使えます。"),
        _ => Ok(()),
    }
}

/// 1 つのファイルを読む: 表と列を決め、段・値を確かめ、絞り込みに当たる行の要る列だけを読む。
fn open_part(part: &Part, q: &Query, period: Option<&Period>, now: NaiveDateTime, need_equip: bool) -> Result<State, Stop> {
    let c = open(&part.path)?;
    let o = open_table(&c, part, &q.calc)?;
    let bad = broken_used(q, &o.calc);
    if !bad.is_empty() {
        return bad_formula(&bad);
    }
    let start = part.work.as_ref().map(|w| start_column(&o.cs, &w.start)).unwrap_or_default();
    let tcol = if start.is_empty() { String::new() } else { time_column(&o.cs, &start) };
    let equip = part.equip.clone().filter(|e| e.column().is_empty() || o.cs.iter().any(|c| c == e.column()));
    let rd = clean_dims(&q.rows, &o.cs, !start.is_empty(), equip.is_some())?;
    let cd = clean_dims(&q.cols, &o.cs, !start.is_empty(), equip.is_some())?;
    let measures = clean_measures(&q.measures, &o.cs)?;
    check_columns(q, period, &o.cs, &start)?;
    let clock = part.work.as_ref().map(|w| (w.clock.as_ref(), w.basis.as_str()));
    let (filter, params) = where_of(&o, q, period, clock, now, &start)?;
    let lot = lot_column(&o.cs);
    let mut need = Need::default();
    let ecol = equip.as_ref().map_or("", |e| e.column());
    let epos = if need_equip { need.take(ecol) } else { None };
    let mut pos = Vec::new();
    for d in rd.iter().chain(&cd) {
        pos.push(if d.on_work() {
            (need.take(&start), need.take(&tcol))
        } else {
            (need.take(if d.on_equip() { ecol } else { &d.column }), None)
        });
    }
    let mpos = measures.iter().map(|m| need.take(&str_at(m, "column"))).collect();
    let dpos = measures.iter().map(|m| need.take(&str_at(m, "per"))).collect();
    let bpos = need.take(&q.spread);
    let lots_by = if !start.is_empty() { "work" } else { ["lot", ""][usize::from(lot.is_empty())] };
    let kpos = if lots_by == "work" { (need.take(&start), need.take(&tcol)) } else { (need.take(&lot), None) };
    let ppos = match period {
        Some(p) if p.on_work() => (need.take(&start), need.take(&tcol)),
        Some(p) => (need.take(&p.column), None),
        None => (None, None),
    };
    let data = read_rows(&c, &o, &need.0, &filter, &params)?;
    Ok(State {
        name: part.name.clone(),
        ignored: ignored(&q.filters, &o.cs),
        table: o.table,
        rd,
        cd,
        measures,
        pos,
        mpos,
        dpos,
        bpos,
        lots_by,
        kpos,
        ppos,
        epos,
        start,
        data,
        work: part.work.clone(),
        equip,
        places: RefCell::default(),
    })
}

/// 一覧と同じ絞り込み（検索・条件）＋期間の先絞り → (WHERE の句, 値)。
fn where_of(
    o: &Opened,
    q: &Query,
    period: Option<&Period>,
    clock: Option<(&Clock, &str)>,
    now: NaiveDateTime,
    start: &str,
) -> Result<(String, Vec<Value>), Stop> {
    let (mut parts, mut params) = search_filter_where(&o.raw, &q.search, &q.filters, date_of(now), &o.calc.exprs);
    if let Some(p) = period {
        let span = p.range(&p.today(clock, now)?)?;
        let col = if p.on_work() { start } else { &p.column };
        if o.raw.iter().any(|c| c == col) {
            let (w, ps) = period_prefilter(col, &span);
            parts.push(w);
            params.extend(ps);
        }
    }
    Ok((if parts.is_empty() { String::new() } else { format!(" WHERE {}", parts.join(" AND ")) }, params))
}

fn read_rows(c: &Connection, o: &Opened, need: &[String], filter: &str, params: &[Value]) -> Result<Vec<Vec<Value>>, Stop> {
    let t = qi(&o.table);
    let total = count_of(c, &format!("SELECT COUNT(*) FROM {t}{filter}"), params)?;
    if total > MAX_ROWS {
        return invalid(format!(
            "当たる行が多すぎます（{} 行。{} 行まで）。条件で絞ってから集計してください。",
            comma(total),
            comma(MAX_ROWS)
        ));
    }
    if need.is_empty() {
        return Ok(vec![Vec::new(); total as usize]);
    }
    let cols: Vec<String> = need.iter().map(|x| o.calc.exprs.get(x).cloned().unwrap_or_else(|| qi(x))).collect();
    rows_of(c, &format!("SELECT {} FROM {t}{filter}", cols.join(", ")), params)
}

/// 表に無い列の条件（効かないので知らせる）。
fn ignored(filters: &Value, cs: &[String]) -> Vec<String> {
    let all = dicts(filters, usize::MAX, "").unwrap_or_default();
    all.iter().filter(|f| f["op"] != "tuple_in").map(|f| str_at(f, "column")).filter(|c| !c.is_empty() && !cs.contains(c)).collect()
}

// ---------------------------------------------------------------- 数える
/// いくつかのファイルを 1 つの集計にまとめる。2 つ以上なら、読めない・列が無いファイルは飛ばして skipped に出す（1 つなら断る）。
pub fn query_many(parts: &[Part], q: &Query, now: NaiveDateTime) -> Result<Value, Stop> {
    let t0 = Instant::now();
    let period = Period::clean(&q.period)?;
    let multi = parts.len() > 1;
    let pick: HashSet<String> = q.equips.iter().filter(|x| !py_strip(x).is_empty()).map(|x| norm(x)).collect();
    let groups = Some(&q.egroups).filter(|g| crate::pyish::truthy(g)).map(Groups::of).filter(|g| !g.is_empty());
    let sets = q.sets.as_object().into_iter().flatten().map(|(k, v)| (k.clone(), Groups::new(v, "keep", ""))).collect();
    let need_equip = !pick.is_empty() || groups.as_ref().is_some_and(Groups::hides);
    let (mut states, skipped) = open_states(parts, q, period.as_ref(), now, need_equip)?;
    let equip_ignored = need_equip && keep_equips(&mut states, &pick, groups.as_ref())?;
    let ranges = match &period {
        Some(p) => keep_period(&mut states, p, now)?,
        None => Vec::new(),
    };
    let (months, month) = keep_month(&mut states, &q.month)?;
    let (bins, stats) = fix_bins(&mut states);
    let mut n = Counter::new(states[0].rd.len(), states[0].cd.len(), &states[0].measures);
    for (at, s) in states.iter().enumerate() {
        n.count(s, at, multi, groups.as_ref(), &sets)?;
    }
    let mut out = n.answer(&states, !q.spread.is_empty());
    out.extend([
        ("bins".to_string(), json!(bins)),
        ("stats".to_string(), Value::Object(stats)),
        ("box".to_string(), json!(q.spread)),
        ("months".to_string(), json!(months)),
        ("month".to_string(), json!(month)),
        ("equipIgnored".to_string(), json!(equip_ignored)),
    ]);
    if let Some(p) = &period {
        out.insert("period".into(), p.json(&ranges));
    }
    extra(&mut out, &states, multi.then_some(skipped));
    out.insert("timing".into(), json!({"server": t0.elapsed().as_millis() as u64}));
    Ok(Value::Object(out))
}

fn open_states(
    parts: &[Part],
    q: &Query,
    period: Option<&Period>,
    now: NaiveDateTime,
    need_equip: bool,
) -> Result<(Vec<State>, Vec<Value>), Stop> {
    let (mut states, mut skipped) = (Vec::new(), Vec::new());
    for part in parts {
        match open_part(part, q, period, now, need_equip) {
            Ok(s) => states.push(s),
            Err(e) if parts.len() > 1 => skipped.push(json!({"name": part.name, "error": e.text()})),
            Err(e) => return Err(e),
        }
    }
    if states.is_empty() {
        let why: String =
            skipped.iter().take(3).map(|x| format!(" {}: {}", py_str_or_empty(&x["name"]), py_str_or_empty(&x["error"]))).collect();
        return invalid(format!("数えられるファイルがありません。{why}"));
    }
    Ok((states, skipped))
}

/// 設備で絞る（選んだ設備・まとめで数えない設備）。設備を見分けられない元は絞れない → true（知らせる）。
fn keep_equips(states: &mut [State], pick: &HashSet<String>, groups: Option<&Groups>) -> Result<bool, Stop> {
    let (mut ignored, dim) = (false, Dim::plain(EQUIP, ""));
    for s in states {
        if s.equip.is_none() {
            ignored = true;
            continue;
        }
        let ok = |k: Key| (pick.is_empty() || pick.contains(&norm(&k.label))) && groups.is_none_or(|g| g.keeps(&k.label));
        let marks = s.each(&dim, (s.epos, None), ok)?;
        s.keep(&marks);
    }
    Ok(ignored)
}

/// 期間で絞る: その元の「今日」から範囲を決め、範囲の日の行だけにする → 範囲の並び。
fn keep_period(states: &mut [State], p: &Period, now: NaiveDateTime) -> Result<Vec<(String, String)>, Stop> {
    let dim = Dim::plain(&p.column, if p.on_work() { "" } else { "date" });
    let mut ranges = Vec::new();
    for s in states {
        let span = p.range(&p.today(s.clock(), now)?)?;
        let marks = s.each(&dim, s.ppos, |k| !k.key.is_empty() && span.0 <= k.key && k.key <= span.1)?;
        s.keep(&marks);
        if !ranges.contains(&span) {
            ranges.push(span);
        }
    }
    Ok(ranges)
}

/// 月で絞る: 日の段の鍵の頭 7 字で月を決め、選んだ月の行だけにする → (段に現れる月〈絞る前〉, 効いた月)。
fn keep_month(states: &mut [State], month: &str) -> Result<(BTreeSet<String>, String), Stop> {
    let mut months = BTreeSet::new();
    let Some(at) = day_dim(&states[0].rd) else { return Ok((months, String::new())) };
    for s in states {
        let got = s.each(&s.rd[at], s.pos[at], |k| crate::pyish::take_chars(&k.key, 7))?;
        if !month.is_empty() {
            s.keep(&got.iter().map(|m| m == month).collect::<Vec<_>>());
        }
        months.extend(got.into_iter().filter(|m| !m.is_empty()));
    }
    Ok((months, month.to_string()))
}

/// 区間の幅・起点を決める（幅 0 は自動）。全部のファイルの値で決め、どのファイルにも同じ幅を当てる。傾向の数も出す。
fn fix_bins(states: &mut [State]) -> (Vec<Value>, Map<String, Value>) {
    let (mut bins, mut stats) = (Vec::new(), Map::new());
    let nr = states[0].rd.len();
    let dims: Vec<Dim> = states[0].dims().cloned().collect();
    for (i, mut d) in dims.into_iter().enumerate().filter(|(_, d)| d.part == "bin" && !d.on_equip()) {
        let vals: Vec<f64> = states.iter().flat_map(|s| s.data.iter().filter_map(|r| num_of(cells_at(r, s.pos[i]).0))).collect();
        let (lo, hi) = if vals.is_empty() { (0.0, 1.0) } else { (fold(&vals, f64::min), fold(&vals, f64::max)) };
        if d.width == 0.0 {
            d.width = nice_width(lo, hi, vals.len());
            d.auto = true;
        }
        let origin = *d.origin.get_or_insert((lo / d.width).floor() * d.width);
        bins.push(json!({"dim": i, "column": d.column, "width": num_json(Some(d.width)), "origin": num_json(Some(origin)), "auto": d.auto,
                         "min": num_json(Some(lo)), "max": num_json(Some(hi))}));
        stats.insert(d.column.clone(), describe(vals).map_or(Value::Null, |s| Value::Object(s.json())));
        for s in states.iter_mut() {
            let list = if i < nr { &mut s.rd[i] } else { &mut s.cd[i - nr] };
            *list = d.clone();
        }
    }
    (bins, stats)
}

fn fold(xs: &[f64], f: fn(f64, f64) -> f64) -> f64 {
    xs.iter().copied().reduce(f).unwrap_or(0.0)
}

/// ヒストグラムの区間の幅: スタージェスの公式の区間の数（5〜40）で範囲を割り、いちばん近い 1・2・2.5・5 × 10^k にする。
pub fn nice_width(lo: f64, hi: f64, n: usize) -> f64 {
    let span = hi - lo;
    if span <= 0.0 {
        return 1.0;
    }
    let k = ((n.max(1) as f64).log2().ceil() + 1.0).clamp(5.0, 40.0);
    let raw = span / k;
    let e = 10f64.powf(raw.log10().floor());
    let far = |m: f64| (m * e / raw).ln().abs();
    [1.0, 2.0, 2.5, 5.0, 10.0].into_iter().reduce(|a, b| if far(b) < far(a) { b } else { a }).unwrap_or(1.0) * e
}

/// 数の並びの傾向（n・平均・標準偏差・四分位）。
struct Stats {
    /// 小さい順
    xs: Vec<f64>,
    mean: f64,
    sd: f64,
    q1: f64,
    median: f64,
    q3: f64,
}

fn describe(mut xs: Vec<f64>) -> Option<Stats> {
    if xs.is_empty() {
        return None;
    }
    xs.sort_by(f64::total_cmp);
    let n = xs.len() as f64;
    let mean = xs.iter().sum::<f64>() / n;
    let sd = if xs.len() > 1 { (xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt() } else { 0.0 };
    let (q1, median, q3) = (quantile(&xs, 0.25), quantile(&xs, 0.5), quantile(&xs, 0.75));
    Some(Stats { xs, mean, sd, q1, median, q3 })
}

impl Stats {
    fn ends(&self) -> (f64, f64) {
        (self.xs[0], self.xs[self.xs.len() - 1])
    }

    fn json(&self) -> Map<String, Value> {
        let (lo, hi) = self.ends();
        let mut o = Map::new();
        o.insert("n".into(), json!(self.xs.len()));
        for (k, v) in
            [("mean", self.mean), ("sd", self.sd), ("min", lo), ("q1", self.q1), ("median", self.median), ("q3", self.q3), ("max", hi)]
        {
            o.insert(k.into(), json!(v));
        }
        o
    }

    /// 箱ひげの数: ひげの端（四分位の範囲の 1.5 倍の内側でいちばん外の値）と外れ値（多ければ外側から 30 個）を足す。
    fn spread(&self) -> Map<String, Value> {
        let iqr = self.q3 - self.q1;
        let (a, b) = (self.q1 - 1.5 * iqr, self.q3 + 1.5 * iqr);
        let inside: Vec<f64> = self.xs.iter().copied().filter(|x| (a..=b).contains(x)).collect();
        let mut out: Vec<f64> = self.xs.iter().copied().filter(|x| !(a..=b).contains(x)).collect();
        let count = out.len();
        out.sort_by(|x, y| (y - self.median).abs().total_cmp(&(x - self.median).abs()));
        out.truncate(30);
        out.sort_by(f64::total_cmp);
        let (lo, hi) = self.ends();
        let mut o = self.json();
        o.insert("lo".into(), json!(inside.first().unwrap_or(&lo)));
        o.insert("hi".into(), json!(inside.last().unwrap_or(&hi)));
        o.insert("out".into(), json!(out));
        o.insert("outN".into(), json!(count));
        o.insert("dens".into(), self.density());
        o
    }

    /// 分布の形（バイオリン図）: ガウスの核で見積もった密度を、最小〜最大の 24 点で（いちばん高い所を 1 に）。幅はシルバーマンの目安。
    fn density(&self) -> Value {
        const POINTS: usize = 24;
        const SAMPLE: usize = 2000;
        let (lo, hi) = self.ends();
        if self.xs.len() < 2 || hi <= lo {
            return Value::Null;
        }
        let step = self.xs.len() as f64 / SAMPLE as f64;
        let xs: Vec<f64> = if step > 1.0 { (0..SAMPLE).map(|i| self.xs[(i as f64 * step) as usize]).collect() } else { self.xs.clone() };
        let some = |x: f64| Some(x).filter(|x| *x != 0.0);
        let spread = some(self.sd.min((self.q3 - self.q1) / 1.34)).or(some(self.sd)).unwrap_or((hi - lo) / 4.0);
        let h = 0.9 * spread * (xs.len() as f64).powf(-0.2);
        let at = |i: usize| lo + (hi - lo) * i as f64 / (POINTS - 1) as f64;
        let ys: Vec<f64> = (0..POINTS).map(|i| xs.iter().map(|x| (-0.5 * ((at(i) - x) / h).powi(2)).exp()).sum()).collect();
        let top = some(fold(&ys, f64::max)).unwrap_or(1.0);
        json!({"lo": lo, "hi": hi, "d": ys.iter().map(|y| crate::load_factor::round_to(y / top, 4)).collect::<Vec<_>>()})
    }
}

const NO: u32 = u32::MAX;
/// セルの鍵: 行の段（3 つまで）と列の段（3 つまで）の鍵の番号。頭より下の段は `NO`。
type Ids = [u32; 6];

/// 段に現れた鍵（最初に見た並べる鍵・見せる字を使う）。
#[derive(Default)]
struct Seen {
    ids: HashMap<String, u32>,
    keys: Vec<Key>,
}

impl Seen {
    fn id(&mut self, k: Key) -> u32 {
        if let Some(i) = self.ids.get(&k.key) {
            return *i;
        }
        let i = self.keys.len() as u32;
        self.ids.insert(k.key.clone(), i);
        self.keys.push(k);
        i
    }
}

/// 1 つのセルにためた物。
struct Bucket {
    rows: u64,
    lots: HashSet<u32>,
    accs: Vec<Acc>,
}

struct Counter<'a> {
    nr: usize,
    nc: usize,
    measures: &'a [Value],
    holds: Vec<Hold>,
    lots_on: bool,
    seen: Vec<Seen>,
    at: HashMap<Ids, usize>,
    cells: Vec<(Ids, Bucket)>,
    spread: Vec<([u32; 3], Vec<f64>)>,
    spread_at: HashMap<[u32; 3], usize>,
    lot: u32,
    count: usize,
}

/// 1 行ぶんの値。
struct Line<'a> {
    lot: Option<u32>,
    raws: Vec<&'a Value>,
    nums: Vec<Option<f64>>,
    dens: Vec<Option<f64>>,
}

impl<'a> Counter<'a> {
    fn new(nr: usize, nc: usize, measures: &'a [Value]) -> Counter<'a> {
        Counter {
            nr,
            nc,
            measures,
            holds: measures.iter().map(Hold::of).collect(),
            lots_on: measures.iter().any(|m| m["agg"] == "lots"),
            seen: (0..nr + nc).map(|_| Seen::default()).collect(),
            at: HashMap::new(),
            cells: Vec::new(),
            spread: Vec::new(),
            spread_at: HashMap::new(),
            lot: 0,
            count: 0,
        }
    }

    /// 1 つのファイルの行を数える（ロット数はファイルごとに見分ける: 別の設備の同じ作業開始は別の作業）。
    fn count(&mut self, s: &State, at: usize, multi: bool, groups: Option<&Groups>, sets: &BTreeMap<String, Groups>) -> Result<(), Stop> {
        let dims: Vec<&Dim> = s.dims().collect();
        let keyers: Vec<Keyer> = dims.iter().map(|d| Keyer { at, by_name: multi, groups, ..s.keyer(d, sets) }).collect();
        let mut memos: Vec<Memo<u32>> = dims.iter().map(|_| Memo::default()).collect();
        let (mut lots, mut lot_memo) = (HashMap::<String, u32>::new(), Memo::<String>::default());
        self.count += s.data.len();
        for row in &s.data {
            let mut ids = [NO; 6];
            for (i, k) in keyers.iter().enumerate() {
                let (v, t) = cells_at(row, s.pos[i]);
                let seen = &mut self.seen[i];
                ids[if i < self.nr { i } else { 3 + i - self.nr }] = memos[i].get(v, t, || k.make(v, t).map(|k| seen.id(k)))?;
            }
            let lot = if self.lots_on && !s.lots_by.is_empty() {
                let (v, t) = cells_at(row, s.kpos);
                let key = lot_memo.get(v, t, || Ok(lot_key(s.lots_by, v, t)))?;
                Some(self.lot_id(&mut lots, key))
            } else {
                None
            };
            let get = |p: &Option<usize>| p.map_or(NONE, |p| &row[p]);
            let raws: Vec<&Value> = s.mpos.iter().map(get).collect();
            let line =
                Line { lot, nums: raws.iter().map(|v| num_of(v)).collect(), raws, dens: s.dpos.iter().map(|p| num_of(get(p))).collect() };
            if let Some(f) = s.bpos.and_then(|b| num_of(&row[b])) {
                self.take_spread([ids[0], ids[1], ids[2]], f);
            }
            self.add(&ids, &line);
        }
        Ok(())
    }

    /// 鍵が空の行は 1 行ずつ数える。
    fn lot_id(&mut self, lots: &mut HashMap<String, u32>, key: String) -> u32 {
        if !key.is_empty() {
            if let Some(i) = lots.get(&key) {
                return *i;
            }
        }
        self.lot += 1;
        if !key.is_empty() {
            lots.insert(key, self.lot);
        }
        self.lot
    }

    fn take_spread(&mut self, k: [u32; 3], f: f64) {
        let i = *self.spread_at.entry(k).or_insert(self.spread.len());
        if i == self.spread.len() {
            self.spread.push((k, Vec::new()));
        }
        self.spread[i].1.push(f);
    }

    /// 行・列の段の頭の組（小計・総計）ごとに足す。
    fn add(&mut self, ids: &Ids, line: &Line) {
        for a in 0..=self.nr {
            for b in 0..=self.nc {
                let mut k = [NO; 6];
                k[..a].copy_from_slice(&ids[..a]);
                k[3..3 + b].copy_from_slice(&ids[3..3 + b]);
                let n = self.cells.len();
                let i = *self.at.entry(k).or_insert(n);
                if i == n {
                    self.cells.push((k, self.bucket()));
                }
                let cell = &mut self.cells[i].1;
                cell.rows += 1;
                cell.lots.extend(line.lot);
                for (j, acc) in cell.accs.iter_mut().enumerate() {
                    acc.add(self.holds[j], line.nums[j], line.raws[j], line.dens[j]);
                }
            }
        }
    }

    fn bucket(&self) -> Bucket {
        Bucket { rows: 0, lots: HashSet::new(), accs: vec![Acc::default(); self.measures.len()] }
    }

    fn value(&self, b: &Bucket, j: usize, by_lot: bool) -> Option<f64> {
        let m = &self.measures[j];
        match m["agg"].as_str().unwrap_or("") {
            "sum" if b.rows == 0 => Some(0.0),
            "lots" if by_lot => Some(b.lots.len() as f64),
            "count" | "lots" => Some(b.rows as f64),
            _ => b.accs[j].value(m).map(clean_num),
        }
    }

    /// 段ごとの鍵の番号の並び（並べる鍵の順）と、番号 → 並びの位置。
    fn orders(&self) -> (Vec<Vec<u32>>, Vec<Vec<usize>>) {
        let one = |s: &Seen| {
            let mut ids: Vec<u32> = (0..s.keys.len() as u32).collect();
            ids.sort_by(|a, b| s.keys[*a as usize].order.compare(&s.keys[*b as usize].order));
            let mut rank = vec![0; ids.len()];
            ids.iter().enumerate().for_each(|(at, i)| rank[*i as usize] = at);
            (ids, rank)
        };
        self.seen.iter().map(one).unzip()
    }

    /// いちばん下の段の鍵の数が上限を越えたら、並びの先頭から上限まで → 越えた数（越えなければ None）。
    fn truncate(&mut self, base: usize, n: usize, limit: usize, rank: &[Vec<usize>]) -> Option<usize> {
        if n == 0 {
            return None;
        }
        let leaf = |k: &Ids| (self.nr == 0 || k[self.nr - 1] != NO) && (self.nc == 0 || k[2 + self.nc] != NO);
        let part = |k: &Ids| [k[base], k[base + 1], k[base + 2]];
        let leaves: HashSet<[u32; 3]> = self.cells.iter().filter(|(k, _)| leaf(k)).map(|(k, _)| part(k)).collect();
        if leaves.len() <= limit {
            return None;
        }
        let count = leaves.len();
        let first = if base == 0 { 0 } else { self.nr };
        let mut list: Vec<[u32; 3]> = leaves.into_iter().collect();
        list.sort_by_key(|k| (0..n).map(|i| rank[first + i][k[i] as usize]).collect::<Vec<_>>());
        let keep: HashSet<[u32; 3]> = list.into_iter().take(limit).collect();
        self.cells.retain(|(k, _)| k[base + n - 1] == NO || keep.contains(&part(k)));
        Some(count)
    }

    /// 数え終えたセル → 答えの形（集計表と同じ）。
    fn answer(mut self, states: &[State], spread: bool) -> Map<String, Value> {
        let (nr, nc) = (self.nr, self.nc);
        let (ids, rank) = self.orders();
        let truncated =
            json!({"rows": over(self.truncate(0, nr, MAX_ROW_KEYS, &rank)), "cols": over(self.truncate(3, nc, MAX_COL_KEYS, &rank))});
        if self.count == 0 && nr + nc == 0 {
            // 1 行も当たらないときの総計（§9.628）: 数える物（件数・ロット数・種類）と合計は 0。マスごと無くすと画面が「–」（分からない）と出す
            self.cells.push(([NO; 6], self.bucket()));
        }
        let lots_by = if states.iter().all(|s| !s.lots_by.is_empty()) { states[0].lots_by } else { "" };
        let word = |i: usize, id: u32| self.seen[i].keys[id as usize].key.clone();
        let head = |from: usize, first: usize, n: usize, k: &Ids| {
            (0..n).filter(|i| k[from + i] != NO).map(|i| word(first + i, k[from + i])).collect()
        };
        let one = |(k, b): &(Ids, Bucket)| Cell {
            r: head(0, 0, nr, k),
            c: head(3, nr, nc, k),
            v: (0..self.measures.len()).map(|j| self.value(b, j, !lots_by.is_empty())).collect(),
        };
        let mut cells: Vec<Cell> = self.cells.iter().map(one).collect();
        let orders: Vec<Vec<String>> = ids.iter().enumerate().map(|(i, o)| o.iter().map(|id| word(i, *id)).collect()).collect();
        agg::apply_expr(&mut cells, self.measures);
        agg::apply_show(&mut cells, self.measures, nr, &orders);
        cells.iter_mut().for_each(Cell::tidy);
        let labels = self.seen.iter().map(|s| s.keys.iter().map(|k| (k.key.clone(), json!(k.label))).collect::<Map<_, _>>());
        let dims = |list: &[Dim]| list.iter().map(Dim::json).collect::<Vec<_>>();
        let measures = self.measures.iter().map(|m| {
            let mut o = m.clone();
            o["name"] = json!(agg::name(m));
            o
        });
        let note = if lots_by.is_empty() && self.lots_on {
            "ロットを見分ける列（作業開始・ロット番号）が無いので、ロット数は行の数です。"
        } else {
            ""
        };
        let ignored: BTreeSet<&String> = states.iter().flat_map(|s| &s.ignored).collect();
        let out = json!({
            "table": states[0].table, "count": self.count, "dims": {"rows": dims(&states[0].rd), "cols": dims(&states[0].cd)},
            "measures": measures.collect::<Vec<_>>(), "orders": orders, "labels": labels.collect::<Vec<_>>(),
            "cells": cells.iter().map(Cell::json).collect::<Vec<_>>(), "truncated": truncated,
            "boxes": if spread { self.boxes() } else { Vec::new() }, "lotsBy": lots_by, "start": states[0].start, "note": note,
            "ignoredFilters": ignored,
        });
        out.as_object().cloned().unwrap_or_default()
    }

    /// 箱ひげ: 行の段の葉ごとの傾向（上限で外した行は出さない）。
    fn boxes(&self) -> Vec<Value> {
        let left: HashSet<[u32; 3]> = self.cells.iter().map(|(k, _)| [k[0], k[1], k[2]]).collect();
        let one = |(k, xs): &([u32; 3], Vec<f64>)| {
            let mut o = Map::new();
            o.insert("r".into(), (0..self.nr).map(|i| json!(self.seen[i].keys[k[i] as usize].key)).collect());
            o.append(&mut describe(xs.clone())?.spread());
            Some(Value::Object(o))
        };
        self.spread.iter().filter(|(k, _)| left.contains(k)).filter_map(one).collect()
    }
}

fn over(n: Option<usize>) -> Value {
    n.map_or(json!(false), |n| json!(n))
}

/// ロット数の鍵（作業の記録は作業開始・ほかはロット番号）。
fn lot_key(by: &str, v: &Value, t: &Value) -> String {
    if by == "work" {
        work_key(v, t)
    } else {
        py_strip(&py_str_or_empty(v)).to_uppercase()
    }
}

/// 勤務体系の直の名前（行の無い直も列に並べるため）と、ファイルごとの内訳。
fn extra(out: &mut Map<String, Value>, states: &[State], skipped: Option<Vec<Value>>) {
    let shifts =
        |s: &State| -> Vec<String> { s.clock().map(|(c, _)| c.segments.iter().map(|x| x.0.clone()).collect()).unwrap_or_default() };
    if states.iter().any(|s| s.work.is_some()) {
        let mut all: Vec<String> = Vec::new();
        for n in states.iter().flat_map(shifts) {
            if !all.contains(&n) {
                all.push(n);
            }
        }
        out.insert("shifts".into(), json!(all));
    }
    if let Some(skipped) = skipped {
        let one = |s: &State| json!({"name": s.name, "table": s.table, "count": s.data.len(), "shifts": shifts(s)});
        out.insert("parts".into(), states.iter().map(one).collect());
        out.insert("skipped".into(), json!(skipped));
    }
}

// ---------------------------------------------------------------- パネルを組む所の手がかり
/// 列ごとの値の種類の数（多ければ 1000+）と、数の列か（読める値がみな数）・日付の列か。計算列も後ろに並べる。
pub fn fields(part: &Part, calc: &Value) -> Result<Value, Stop> {
    const SAMPLE: usize = 300;
    let c = open(&part.path)?;
    let o = open_table(&c, part, calc)?;
    let t = qi(&o.table);
    let hint = |col: &str, sql: &str| -> Result<(Value, Vec<Value>), Stop> {
        let kinds = count_of(&c, &format!("SELECT COUNT(*) FROM (SELECT DISTINCT {sql} FROM {t} LIMIT 1001)"), &[])?;
        let rows = rows_of(&c, &format!("SELECT {sql} FROM {t} WHERE TRIM(CStr({sql})) <> '' LIMIT {SAMPLE}"), &[])?;
        let vals: Vec<Value> = rows.into_iter().flatten().collect();
        let numeric = !vals.is_empty() && vals.iter().all(|v| num_of(v).is_some());
        Ok((json!({"column": col, "kinds": kinds, "many": kinds > 1000, "numeric": numeric}), vals))
    };
    let dated =
        |vals: &[Value]| !vals.is_empty() && vals.iter().filter(|v| to_date(v).is_some()).count() as f64 / vals.len() as f64 >= DATE_RATIO;
    let mut out = Vec::new();
    for col in &o.raw {
        let (mut h, _) = hint(col, &qi(col))?;
        let q = qi(col);
        let vals = rows_of(&c, &format!("SELECT {q} FROM {t} WHERE {q} IS NOT NULL AND CStr({q})<>'' LIMIT {DATE_SAMPLE}"), &[])?;
        h["date"] = json!(dated(&vals.into_iter().flatten().collect::<Vec<_>>()));
        out.push(h);
    }
    for col in o.calc.columns.iter().flat_map(|cc| &cc.calcs) {
        let Some(sql) = o.calc.exprs.get(col) else {
            out.push(
                json!({"column": col, "calc": true, "kinds": 0, "many": false, "numeric": false, "date": false, "error": "式が読めません"}),
            );
            continue;
        };
        let (mut h, vals) = hint(col, sql)?;
        h["date"] = json!(h["numeric"] == false && dated(&vals[..vals.len().min(DATE_SAMPLE)]));
        h["calc"] = json!(true);
        h["deps"] = json!(o.calc.columns.as_ref().map(|cc| cc.raw_deps(col)));
        out.push(h);
    }
    Ok(json!({"table": o.table, "fields": out}))
}

/// 段が作業の記録の物か（画面へ出す札の決め方が読む）。
pub fn on_work(column: &str) -> bool {
    column == WORKDAY || column == SHIFT
}
