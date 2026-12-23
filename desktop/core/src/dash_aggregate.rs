//! 集計の値の決め方（§9.796。`backend/dashboard/aggregate.py` の写し・試験表で見張る）。値（measures）の種類は、ためる物で分かれる:
//!
//! - 数え方 … count（行の数）・lots（ロット数。鍵の集まりは `dash_pivot.rs` が数える）
//! - 足し算 … sum・avg・min・max・n（数に読める値の数）・range
//! - ばらつき … sd（標本）・var・cv（%）・cpk（規格 lsl・usl）。Welford の方法（大きな値の小さな差でも桁が落ちない）
//! - 並び … median・q1・q3・iqr・pct（p% 点）・mode
//! - 種類 … distinct（空欄は数えない） ／ 比 … ratio（列の合計 ÷ per の合計。両方が数に読める行だけ。行ごとの比の平均にしない・§9.630）
//!
//! 表し方（show: 割合・累計・前との差・順位）と計算（expr）は、数え終えたセルの値から決める（`apply_expr` → `apply_show`）。

use crate::load_factor::round_to;
use crate::num_expr::{compile_expr, Expr};
use crate::pyish::{py_float, py_str, py_str_or_empty, py_strip, take_chars};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

const COUNTS: &[&str] = &["count", "lots"];
const ORDERED: &[&str] = &["median", "q1", "q3", "iqr", "pct", "mode"];
const LABELS: &[(&str, &str)] = &[
    ("count", "件数"),
    ("lots", "ロット数"),
    ("sum", "合計"),
    ("avg", "平均"),
    ("min", "最小"),
    ("max", "最大"),
    ("n", "個数"),
    ("range", "範囲"),
    ("sd", "標準偏差"),
    ("var", "分散"),
    ("cv", "変動係数(%)"),
    ("cpk", "Cpk"),
    ("median", "中央値"),
    ("q1", "25%点"),
    ("q3", "75%点"),
    ("iqr", "四分位範囲"),
    ("pct", "%点"),
    ("mode", "最頻値"),
    ("distinct", "種類の数"),
    ("ratio", "合計の比"),
];
const SHOWS: &[(&str, &str)] = &[
    ("pct_total", "総計に対する%"),
    ("pct_row", "行の計に対する%"),
    ("pct_col", "列の計に対する%"),
    ("cum", "累計"),
    ("diff", "前との差"),
    ("rank", "順位"),
];
const EXPR_MAX: usize = 60;
const DEC_MAX: f64 = 6.0;

fn word(list: &[(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    list.iter().find(|(k, _)| *k == key).map(|(_, w)| *w)
}

/// 画面から来た値の数（字でもよい。有限でなければ None）。
fn number(v: Option<&Value>) -> Option<f64> {
    let f = match v? {
        Value::Bool(b) => f64::from(u8::from(*b)),
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => py_float(s)?,
        _ => return None,
    };
    f.is_finite().then_some(f)
}

fn text(m: &Value, k: &str) -> String {
    m.get(k).map(py_str_or_empty).unwrap_or_default()
}

/// 数を JSON へ。整数に読める物は整数で書く（件数を `5.0` と書かない）。
pub(crate) fn num_json(x: Option<f64>) -> Value {
    match x {
        Some(f) if f.fract() == 0.0 && f.abs() < 9_007_199_254_740_992.0 => json!(f as i64),
        Some(f) => json!(f),
        None => Value::Null,
    }
}

/// 画面から来た値 → {agg, column, p?, lsl?, usl?, per?, show?, expr?, dec?}。合わなければ理由の字。
pub fn clean(m: &Value, has_column: &dyn Fn(&str) -> bool) -> Result<Value, String> {
    let raw = text(m, "agg");
    let agg = word(LABELS, &raw).map_or("count", |_| raw.as_str());
    let counted = COUNTS.contains(&agg);
    let col = if counted { String::new() } else { text(m, "column") };
    if !counted && !has_column(&col) {
        return Err(format!("値の列「{col}」がありません。"));
    }
    let mut out = Map::new();
    out.insert("agg".into(), json!(agg));
    out.insert("column".into(), json!(col));
    if agg == "pct" {
        let p = number(m.get("p")).map_or(90, |p| p.round_ties_even().clamp(1.0, 99.0) as i64);
        out.insert("p".into(), json!(p));
    }
    if agg == "cpk" {
        let (lsl, usl) = (number(m.get("lsl")), number(m.get("usl")));
        if lsl.is_none() && usl.is_none() {
            return Err(format!("「{col}」の Cpk には、規格の下限か上限が要ります。"));
        }
        if lsl.zip(usl).is_some_and(|(l, u)| l >= u) {
            return Err(format!("「{col}」の Cpk の規格は、下限 < 上限にしてください。"));
        }
        for (k, v) in [("lsl", lsl), ("usl", usl)] {
            if let Some(v) = v {
                out.insert(k.into(), json!(v));
            }
        }
    }
    if agg == "ratio" {
        let per = text(m, "per");
        if !has_column(&per) {
            return Err(format!("「{col}」の合計の比には、割る列（per）が要ります（「{per}」がありません）。"));
        }
        out.insert("per".into(), json!(per));
    }
    let show = text(m, "show");
    if word(SHOWS, &show).is_some() {
        out.insert("show".into(), json!(show));
    }
    let expr = take_chars(py_strip(&text(m, "expr")), EXPR_MAX);
    if !expr.is_empty() {
        let (_, err, _) = compile_expr(&json!(expr));
        if !err.is_empty() {
            return Err(format!("「{}」の計算「{expr}」が読めません（{err}）。", name(&Value::Object(out))));
        }
        out.insert("expr".into(), json!(expr));
    }
    if let Some(d) = number(m.get("dec")) {
        out.insert("dec".into(), json!(d.round_ties_even().clamp(0.0, DEC_MAX) as i64));
    }
    Ok(Value::Object(out))
}

/// 値の見せる名前（件数・〇〇の平均・〇〇の90%点・〇〇の平均（累計））。
pub fn name(m: &Value) -> String {
    let (agg, col) = (text(m, "agg"), text(m, "column"));
    let label = word(LABELS, &agg).unwrap_or("");
    let base = if COUNTS.contains(&agg.as_str()) {
        label.to_string()
    } else if agg == "ratio" {
        format!("{col}÷{}", text(m, "per"))
    } else {
        format!("{col}の{}{label}", if agg == "pct" { m.get("p").map(py_str).unwrap_or_default() } else { String::new() })
    };
    let show = word(SHOWS, &text(m, "show")).map(|w| format!("（{w}）")).unwrap_or_default();
    let expr = m.get("expr").filter(|e| crate::pyish::truthy(e)).map(|e| format!("［{}］", expr_text(e))).unwrap_or_default();
    format!("{base}{show}{expr}")
}

/// 計算の見せ方（÷1000 → 値÷1000）。
fn expr_text(expr: &Value) -> String {
    let t = compile_expr(expr).2;
    if t.is_empty() {
        py_str(expr)
    } else {
        t
    }
}

/// 1 つのセル: 行・列の段の頭の鍵と、値の並び（分からない値は None）。
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub r: Vec<String>,
    pub c: Vec<String>,
    pub v: Vec<Option<f64>>,
}

impl Cell {
    pub fn json(&self) -> Value {
        json!({"r": self.r, "c": self.c, "v": self.v.iter().map(|x| num_json(*x)).collect::<Vec<_>>()})
    }

    /// 足し算の誤差（1248967.0999999992）を丸める。
    pub fn tidy(&mut self) {
        for x in self.v.iter_mut().flatten() {
            *x = clean_num(*x);
        }
    }
}

/// 小数 6 桁で丸める（整数はそのまま）。
pub(crate) fn clean_num(x: f64) -> f64 {
    if x.fract() == 0.0 {
        x
    } else {
        round_to(x, 6)
    }
}

/// 計算（expr）を当てる。数でない値はそのまま。
pub fn apply_expr(cells: &mut [Cell], measures: &[Value]) {
    let fns: Vec<(usize, Expr)> = measures.iter().enumerate().filter_map(|(j, m)| compile_expr(m.get("expr")?).0.map(|f| (j, f))).collect();
    for x in cells.iter_mut() {
        for (j, f) in &fns {
            x.v[*j] = x.v[*j].and_then(|v| f.apply(v));
        }
    }
}

/// 1 つのセル・1 つの値の器（値の種類で、ためる物を決める）。
#[derive(Debug, Clone)]
pub struct Acc {
    n: u64,
    sum: f64,
    lo: f64,
    hi: f64,
    mean: f64,
    m2: f64,
    den: f64,
    vals: Vec<f64>,
    kinds: HashSet<String>,
}

/// 値の種類（文字の突き合わせを 1 行ごとにしない）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hold {
    /// 比（割る列も足す）
    Ratio,
    /// 種類の数
    Kinds,
    /// 値の並びをためる
    Ordered,
    /// 足し算・ばらつき
    Plain,
}

impl Hold {
    pub fn of(m: &Value) -> Hold {
        match m["agg"].as_str().unwrap_or("") {
            "ratio" => Hold::Ratio,
            "distinct" => Hold::Kinds,
            a if ORDERED.contains(&a) => Hold::Ordered,
            _ => Hold::Plain,
        }
    }
}

impl Default for Acc {
    fn default() -> Self {
        Acc {
            n: 0,
            sum: 0.0,
            lo: f64::INFINITY,
            hi: f64::NEG_INFINITY,
            mean: 0.0,
            m2: 0.0,
            den: 0.0,
            vals: Vec::new(),
            kinds: HashSet::new(),
        }
    }
}

impl Acc {
    /// f … 数に読めた値・raw … 元の値（種類の数）・den … 合計の比の割る列の値（数に読めた物）
    pub fn add(&mut self, hold: Hold, f: Option<f64>, raw: &Value, den: Option<f64>) {
        match hold {
            Hold::Ratio => {
                if let Some((f, d)) = f.zip(den) {
                    self.n += 1;
                    self.sum += f;
                    self.den += d;
                }
                return;
            }
            Hold::Kinds => {
                if !raw.is_null() {
                    let t = py_str(raw);
                    let t = py_strip(&t);
                    if !t.is_empty() && !self.kinds.contains(t) {
                        self.kinds.insert(t.to_string());
                    }
                }
                return;
            }
            _ => {}
        }
        let Some(f) = f else { return };
        self.n += 1;
        self.sum += f;
        self.lo = self.lo.min(f);
        self.hi = self.hi.max(f);
        let d = f - self.mean;
        self.mean += d / self.n as f64;
        self.m2 += d * (f - self.mean);
        if hold == Hold::Ordered {
            self.vals.push(f);
        }
    }

    fn sd(&self) -> Option<f64> {
        (self.n > 1).then(|| (self.m2 / (self.n - 1) as f64).sqrt())
    }

    /// 値の種類ごとの答え（count・lots は呼ぶ側が数える）。
    pub fn value(&self, m: &Value) -> Option<f64> {
        let agg = m["agg"].as_str().unwrap_or("");
        match agg {
            "distinct" => return Some(self.kinds.len() as f64),
            "n" => return Some(self.n as f64),
            _ if self.n == 0 => return None,
            "sum" => return Some(self.sum),
            "ratio" => return (self.den != 0.0).then(|| self.sum / self.den),
            "avg" => return Some(self.sum / self.n as f64),
            "min" => return Some(self.lo),
            "max" => return Some(self.hi),
            "range" => return Some(self.hi - self.lo),
            "sd" => return self.sd(),
            "var" => return self.sd().map(|s| s * s),
            "cv" => return self.sd().filter(|_| self.mean != 0.0).map(|s| s / self.mean.abs() * 100.0),
            "cpk" => return self.cpk(m),
            _ => {}
        }
        let mut xs = self.vals.clone();
        xs.sort_by(f64::total_cmp);
        Some(match agg {
            "mode" => mode(&xs),
            "median" => quantile(&xs, 0.5),
            "q1" => quantile(&xs, 0.25),
            "q3" => quantile(&xs, 0.75),
            "pct" => quantile(&xs, m.get("p").and_then(Value::as_f64).unwrap_or(90.0) / 100.0),
            _ => quantile(&xs, 0.75) - quantile(&xs, 0.25),
        })
    }

    fn cpk(&self, m: &Value) -> Option<f64> {
        let sd = self.sd().filter(|s| *s != 0.0)?;
        let side = |k: &str| m.get(k).and_then(Value::as_f64);
        let up = side("usl").map(|u| (u - self.mean) / (3.0 * sd));
        let lo = side("lsl").map(|l| (self.mean - l) / (3.0 * sd));
        match (up, lo) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }
}

/// 最頻値（同じ数なら小さいほう）。xs は小さい順。
fn mode(xs: &[f64]) -> f64 {
    let (mut best, mut top, mut run) = (f64::NAN, 0, 0);
    for (i, x) in xs.iter().enumerate() {
        run = if i > 0 && xs[i - 1] == *x { run + 1 } else { 1 };
        if run > top {
            (best, top) = (*x, run);
        }
    }
    best
}

/// 並べた値の p 点（両端を含む直線の補い。Excel の PERCENTILE.INC と同じ）。
pub fn quantile(xs: &[f64], p: f64) -> f64 {
    let i = (xs.len() - 1) as f64 * p;
    let lo = i.floor() as usize;
    xs[lo] + (xs[(lo + 1).min(xs.len() - 1)] - xs[lo]) * (i - lo as f64)
}

/// 表し方（show）を当てる。orders … 段ごとの鍵の並び（行は 0〜nr-1）。
pub fn apply_show(cells: &mut [Cell], measures: &[Value], nr: usize, orders: &[Vec<String>]) {
    let shows: Vec<(usize, String)> =
        measures.iter().enumerate().filter_map(|(j, m)| Some((j, text(m, "show"))).filter(|(_, s)| !s.is_empty())).collect();
    if shows.is_empty() {
        return;
    }
    let raw: Vec<Cell> = cells.to_vec(); // 割合・累計は、当てる前の値から
    for (j, show) in &shows {
        if show.starts_with("pct_") {
            percent(cells, &raw, *j, show);
        } else {
            along_rows(cells, &raw, *j, show, nr, orders);
        }
    }
}

type Head<'a> = (&'a [String], &'a [String]);

fn percent(cells: &mut [Cell], raw: &[Cell], j: usize, show: &str) {
    let at: HashMap<Head, &Cell> = raw.iter().map(|x| ((x.r.as_slice(), x.c.as_slice()), x)).collect();
    for (x, was) in cells.iter_mut().zip(raw) {
        let base = match show {
            "pct_total" => at.get(&(&[][..], &[][..])),
            "pct_row" => at.get(&(was.r.as_slice(), &[][..])),
            _ => at.get(&(&[][..], was.c.as_slice())),
        };
        let b = base.and_then(|b| b.v[j]).filter(|b| *b != 0.0);
        x.v[j] = x.v[j].zip(b).map(|(v, b)| v / b * 100.0);
    }
}

/// 累計・差・順位: 行の段の深さごと、同じ親・同じ列の中で、行の並びの順に。
fn along_rows(cells: &mut [Cell], raw: &[Cell], j: usize, show: &str, nr: usize, orders: &[Vec<String>]) {
    let rank: Vec<HashMap<&str, usize>> =
        orders.iter().take(nr).map(|o| o.iter().enumerate().map(|(i, k)| (k.as_str(), i)).collect()).collect();
    let mut groups: BTreeMap<(usize, Head), Vec<usize>> = BTreeMap::new();
    for (i, x) in raw.iter().enumerate() {
        if let Some((_, parent)) = x.r.split_last() {
            groups.entry((x.r.len(), (parent, x.c.as_slice()))).or_default().push(i);
        }
    }
    for ((depth, _), mut ids) in groups {
        ids.sort_by_key(|i| rank.get(depth - 1).and_then(|r| r.get(raw[*i].r[depth - 1].as_str())).copied().unwrap_or(usize::MAX));
        let vals: Vec<Option<f64>> = ids.iter().map(|i| raw[*i].v[j]).collect();
        for (i, v) in ids.iter().zip(in_order(show, &vals)) {
            cells[*i].v[j] = v;
        }
    }
    if show == "rank" {
        cells.iter_mut().filter(|x| x.r.is_empty()).for_each(|x| x.v[j] = None);
    }
}

fn in_order(show: &str, vals: &[Option<f64>]) -> Vec<Option<f64>> {
    match show {
        "cum" => {
            let mut s = 0.0;
            vals.iter()
                .map(|v| {
                    s += v.unwrap_or(0.0);
                    v.map(|_| s)
                })
                .collect()
        }
        "diff" => (0..vals.len()).map(|i| if i == 0 { None } else { vals[i - 1].zip(vals[i]).map(|(a, b)| b - a) }).collect(),
        _ => vals.iter().map(|v| v.map(|v| 1.0 + vals.iter().flatten().filter(|x| **x > v).count() as f64)).collect(),
    }
}
