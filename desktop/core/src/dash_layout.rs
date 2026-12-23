//! ダッシュボードの組み（グリッド・パネル・値・書式）の決まり（§9.628・§9.795）。**画面から来た組みを置く形へ掃除する1か所**。
//!
//! 知らない物は外し、数と長さを限り、大きさはグリッドに収める。直せない物（元が違う・重なる・多すぎる）だけ理由つきで断る。
//! 置き場（だれの物か・★標準・組み込みとの入れ替え）は `dash_store.rs`、数えるのは `dash_answer.rs`・`dash_ops.rs`。
//!
//! 1つのダッシュボード＝{rows: グリッドの段の数, panels: [パネル]}。横はいつも 12 列、段の高さは窓の高さを段の数で割る（画面は送らない）。
//! パネルの鍵:
//! - id・x・y・w・h・title・frame（見せ方）・fmt（書式。数値ラベル・桁・単位・軸・凡例・線・色・字の大きさ・目標）
//! - visual … グラフの形（`CHARTS`・none は表だけ）・kpi（大きな数）・board（合わせた表）・gantt（稼働）・abc・now（いまの作業）・
//!   slicer（行の段1つの値を並べ、押した値で同じデータのほかのパネルを絞る）
//! - source … 数える元（`dash_sources.rs`）。equips … 数える設備の名前（空はすべて）。basis … 作業日の数え方（work＝現場歴・cal＝太陽暦）
//! - body … 集計の組み方（rows・cols・measures。sub＝小計）。filters・search・period … 数える行の条件と期間（一覧と同じ形）
//! - sort・top … 行の並べ方と上位いくつ（0＝パネルの大きさに合わせる）
//! - calc … 計算列 {formulas, names, own}。組んだ PC の一覧の設定から使う分だけ写す（ほかの PC で開いても同じ数になる）
//! - egroup … 設備のまとめ（合算）{mode, name, groups, set, rest}。esplit … 設備の分け方（series・facet・sum。空は選んだ数で決める）。
//!   eorder … 設備を手で並べた順
//! - link … 別のデータを合わせる（側ごとに元・合わせる段・値・そのまま／積み上げ・役割〈目標／実績／基準〉）
//! - ops … 稼働・ABC のパネルの決めごと。noslice … ダッシュボードのスライサーに従わない

use crate::num_expr::compile_expr;
use crate::pyish::{py_dumps, py_float, py_int_str, py_str, py_str_or_empty, py_strip, take_chars, truthy};
use fancy_regex::Regex;
use serde_json::{json, Map, Value};
use std::sync::LazyLock;

pub(crate) type Obj = Map<String, Value>;

const MAX_BYTES: usize = 128 * 1024;
const GRID_COLS: i64 = 12;
pub const ROWS: (i64, i64, i64) = (4, 16, 8); // 最小・最大・既定
const MAX_PANELS: usize = 24;
const MAX_MEASURES: usize = 6;
const MAX_FILTERS: usize = 20;
/// 値を選ぶ条件（in。値の並びの JSON）の字の長さ
const IN_MAX: usize = 20000;

const CHARTS: &[&str] = &[
    "time",
    "line",
    "area",
    "control",
    "xbar",
    "swimlane",
    "column",
    "bar",
    "lollipop",
    "pareto",
    "stack",
    "stack100",
    "hstack",
    "hstack100",
    "stackarea",
    "donut",
    "treemap",
    "sankey",
    "hist",
    "box",
    "violin",
    "heat",
    "scatter",
    "bubble",
    "diag45",
    "combo",
    "waterfall",
    "none",
];
const EXTRA_VISUALS: &[&str] = &["kpi", "board", "gantt", "abc", "slicer", "now"];
/// 稼働（ガント）・ABC 分析・いまの作業
pub(crate) const OPS_VISUALS: &[&str] = &["gantt", "abc", "now"];
const PERIODS: &[&str] = &["today", "yesterday", "days", "ahead", "this_month", "last_month", "month", "range"];
const FRAMES: &[&str] = &["card", "emph", "accent", "plain", "tint"];

const COUNTS: &[&str] = &["count", "lots"];
const AGGS: &[&str] = &[
    "count", "lots", "sum", "avg", "min", "max", "n", "range", "sd", "var", "cv", "cpk", "median", "q1", "q3", "iqr", "pct", "mode",
    "distinct", "ratio",
];
const SHOWS: &[&str] = &["pct_total", "pct_row", "pct_col", "cum", "diff", "rank"];

/// 書式の選び（鍵・選べる値・書かない既定の値）。
const FMT_CHOICES: &[(&str, &[&str], &str)] = &[
    ("labels", &["none", "top", "inside", "both"], "auto"),
    ("xdate", &["md", "mdw", "d", "dw", "ymd", "ym", "w"], "auto"),
    ("xrot", &["0", "45", "90"], "auto"),
    ("unit", &["none", "k", "man", "m", "oku"], "auto"),
    ("legend", &["none", "top", "bottom"], "auto"),
    ("size", &["s", "l"], "m"),
    ("palette", &["vivid", "calm", "cud", "mono", "warm", "cool"], ""),
    ("kpi", &["bar", "gauge"], "num"),
];
const ABC_ITEMS: &[&str] = &["share", "occ", "lshare", "cum", "rank", "avg", "factor", "conv", "chart", "foot", "tabs"];
const ABC_DEFAULT: [f64; 2] = [70.0, 90.0];
const SLICER_PARTS: &[&str] = &["period", "date", "equip"];
const BOARD_LOOKS: &[&str] = &["bar", "heat", "num", "stack", "share", "dot", "signal", "spark"];

macro_rules! pattern {
    ($name:ident, $re:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($re).expect("決まった式"));
    };
}
// 元の名前: src:<データソースのキー>（表を選ぶなら src:<キー>:<表>）・role:<役割>（組み込みが使う）・rec（測定データ）・plan（作業予定）
pattern!(SOURCE, r"^(?:src:[^:\s]{1,40}(?::[^\s]{1,80})?|role:(?:仕掛|品質|実績)|rec|plan)$");
pattern!(ID, r"^[A-Za-z0-9_-]{1,16}$");
pattern!(DAY, r"^\d{4}-\d{2}-\d{2}$");
pattern!(COLOR, r"^#[0-9a-fA-F]{6}$");
pattern!(EXPR, r"^[0-9.xX値ｘＸ+\-*/^()×÷−–✕＋－＊／＾（）０-９．\s]+$");

/// 式に**全部**当たるか（`$` は末尾の改行の手前にも当たる書き方があるので、改行で終わる字は当てない）。
pub(crate) fn full(re: &Regex, s: &str) -> bool {
    !s.ends_with('\n') && re.is_match(s).unwrap_or(false)
}

pub(crate) fn at<'a>(m: &'a Obj, k: &str) -> &'a Value {
    m.get(k).unwrap_or(&Value::Null)
}

/// `str(値 or "")` を先頭 n 字まで（空白は落とさない）。
fn cut(m: &Obj, k: &str, n: usize) -> String {
    take_chars(&py_str_or_empty(at(m, k)), n)
}

/// `str(値 or "").strip()` を先頭 n 字まで。
pub(crate) fn trimmed(m: &Obj, k: &str, n: usize) -> String {
    take_chars(py_strip(&py_str_or_empty(at(m, k))), n)
}

pub(crate) fn list<'a>(m: &'a Obj, k: &str) -> &'a [Value] {
    at(m, k).as_array().map(Vec::as_slice).unwrap_or(&[])
}

fn obj<'a>(m: &'a Obj, k: &str) -> Option<&'a Obj> {
    at(m, k).as_object()
}

/// 選べる値の中に在ればその字。
fn pick<'a>(m: &'a Obj, k: &str, choices: &[&str]) -> Option<&'a str> {
    at(m, k).as_str().filter(|s| choices.contains(s))
}

fn bool_or(m: &Obj, k: &str, default: bool) -> bool {
    m.get(k).map_or(default, truthy)
}

/// Python の `int(v)`（読めなければ既定）を lo〜hi へ収める。
fn int(v: &Value, lo: i64, hi: i64, default: i64) -> i64 {
    let n = match v {
        Value::Bool(b) => Some(i64::from(*b)),
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => py_int_str(s),
        _ => None,
    };
    n.unwrap_or(default).clamp(lo, hi.max(lo))
}

/// Python の `float(v)`（読めない・有限でないは None）。
fn float(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Number(n) => n.as_f64(),
        Value::String(s) => py_float(s),
        _ => None,
    }
    .filter(|f| f.is_finite())
}

/// 名前の並び（前後の空白を落とし・空と重なりを除き・先頭から max 個のうち）。
fn names(v: &Value, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in v.as_array().map(Vec::as_slice).unwrap_or(&[]).iter().take(max) {
        let t = take_chars(py_strip(&py_str_or_empty(x)), 120);
        if !t.is_empty() && !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

const MAX_EQUIPS: usize = 200;

/// 段（行・列。3つまで）。
fn dims(v: &[Value]) -> Vec<Value> {
    v.iter()
        .take(3)
        .filter_map(Value::as_object)
        .filter(|d| at(d, "column").as_str().is_some_and(|s| !s.is_empty()))
        .map(|d| {
            let mut x = json!({"column": cut(d, "column", 200), "part": cut(d, "part", 10)});
            for k in ["width", "origin"] {
                if at(d, k).is_number() {
                    x[k] = at(d, k).clone();
                }
            }
            x
        })
        .collect()
}

fn filters(v: &Value) -> Vec<Value> {
    let all = v.as_array().map(Vec::as_slice).unwrap_or(&[]);
    all.iter()
        .take(MAX_FILTERS)
        .filter_map(Value::as_object)
        .filter(|f| !trimmed(f, "column", 1).is_empty() && !trimmed(f, "op", 1).is_empty())
        .map(|f| {
            let op = trimmed(f, "op", 20);
            let is_in = op == "in";
            let value = if at(f, "value").is_null() { String::new() } else { py_str(at(f, "value")) };
            let mut x =
                json!({"column": trimmed(f, "column", 200), "op": op, "value": take_chars(&value, if is_in { IN_MAX } else { 400 })});
            if let (true, Some(k)) = (is_in, pick(f, "key", &["date", "month", "year"])) {
                x["key"] = json!(k);
            }
            x
        })
        .collect()
}

fn day(v: &Value) -> Option<String> {
    let t = take_chars(&py_str_or_empty(v), 10);
    full(&DAY, &t).then_some(t)
}

/// 期間（`range` は日付で決める。日付が1つも無ければ期間なし）。
fn period(v: &Value) -> Value {
    let Some(p) = v.as_object() else { return Value::Null };
    let (Some(kind), column) = (pick(p, "kind", PERIODS), trimmed(p, "column", 200)) else { return Value::Null };
    if column.is_empty() {
        return Value::Null;
    }
    let mut out = json!({"column": column, "kind": kind, "n": int(at(p, "n"), 1, 3660, 7)});
    if kind == "range" {
        let days: Vec<String> = [at(p, "from"), at(p, "to")].into_iter().filter_map(day).collect();
        let (Some(a), Some(b)) = (days.iter().min(), days.iter().max()) else { return Value::Null };
        out["from"] = json!(a);
        out["to"] = json!(b);
    }
    out
}

/// 値（集計の種類・列・表し方・計算・桁）。形が合わなければ None。読めない計算は外して値そのものは残す。
fn measure(v: &Value) -> Option<Value> {
    let m = v.as_object()?;
    let agg = pick(m, "agg", AGGS)?;
    let mut out = json!({"agg": agg});
    if !COUNTS.contains(&agg) {
        let col = cut(m, "column", 200);
        if col.is_empty() {
            return None;
        }
        out["column"] = json!(col);
    }
    match agg {
        "pct" => out["p"] = json!(float(at(m, "p")).map_or(90, |p| p.round_ties_even().clamp(1.0, 99.0) as i64)),
        "cpk" => {
            let (lo, hi) = (float(at(m, "lsl")), float(at(m, "usl")));
            if (lo.is_none() && hi.is_none()) || matches!((lo, hi), (Some(a), Some(b)) if a >= b) {
                return None;
            }
            for (k, f) in [("lsl", lo), ("usl", hi)] {
                if let Some(f) = f {
                    out[k] = json!(f);
                }
            }
        }
        "ratio" => {
            let per = cut(m, "per", usize::MAX);
            if per.is_empty() {
                return None;
            }
            out["per"] = json!(per);
        }
        _ => {}
    }
    if let Some(s) = pick(m, "show", SHOWS) {
        out["show"] = json!(s);
    }
    let expr = trimmed(m, "expr", 60);
    if !expr.is_empty() && compile_expr(&json!(expr)).1.is_empty() {
        out["expr"] = json!(expr);
    }
    if let Some(d) = float(at(m, "dec")) {
        out["dec"] = json!(d.round_ties_even().clamp(0.0, 6.0) as i64);
    }
    Some(out)
}

fn lots() -> Value {
    json!({"agg": "lots"})
}

/// 設備のまとめ（合算・このパネルのグループ・マスタのまとめ方）。まとめないなら None。
fn egroup(v: &Value) -> Option<Value> {
    let g = v.as_object()?;
    let mode = pick(g, "mode", &["sum", "panel", "master"])?;
    let mut out = json!({"mode": mode, "rest": pick(g, "rest", &["keep", "other", "hide"]).unwrap_or("keep")});
    match mode {
        "sum" => {
            let n = trimmed(g, "name", 40);
            out["name"] = json!(if n.is_empty() { "選んだ設備の計".to_string() } else { n });
        }
        "panel" => {
            let gs: Vec<Value> = list(g, "groups")
                .iter()
                .take(24)
                .filter_map(Value::as_object)
                .filter(|x| !trimmed(x, "name", 1).is_empty())
                .map(|x| json!({"name": trimmed(x, "name", 40), "members": names(at(x, "members"), MAX_EQUIPS)}))
                .collect();
            if gs.is_empty() {
                return None;
            }
            out["groups"] = json!(gs);
        }
        _ => {
            let set = trimmed(g, "set", 40);
            if set.is_empty() {
                return None;
            }
            out["set"] = json!(set);
        }
    }
    Some(out)
}

fn color(v: &Value) -> Option<String> {
    Some(py_str_or_empty(v)).filter(|s| full(&COLOR, s))
}

/// 系列ごとの見せ方（数値ラベル・破線・形・軸）。何も決めていなければ None。
fn series_look(v: &Value) -> Option<Value> {
    let x = v.as_object()?;
    let mut one = Obj::new();
    for (k, choices) in [("label", &["top", "below", "off"][..]), ("kind", &["bar", "line", "area"][..]), ("axis", &["left", "right"][..])]
    {
        if let Some(s) = pick(x, k, choices) {
            one.insert(k.into(), json!(s));
        }
    }
    if at(x, "dash") == &json!(true) {
        one.insert("dash".into(), json!(true));
    }
    (!one.is_empty()).then_some(Value::Object(one))
}

/// 名前 → 値の辞書を先頭から 40 個まで掃除する（名前が空・値が合わない物は外す）。
fn named(m: Option<&Obj>, f: impl Fn(&Value) -> Option<Value>) -> Obj {
    m.map(|m| {
        m.iter().take(40).filter(|(k, _)| !py_strip(k).is_empty()).filter_map(|(k, v)| f(v).map(|v| (take_chars(k, 120), v))).collect()
    })
    .unwrap_or_default()
}

/// 書式 → 既定と違う物だけ（無ければ None）。
fn fmt(v: &Value) -> Option<Value> {
    let f = v.as_object()?;
    let mut out = Obj::new();
    for (k, choices, default) in FMT_CHOICES {
        let x = py_str_or_empty(at(f, k));
        if x != *default && choices.contains(&x.as_str()) {
            out.insert((*k).into(), json!(x));
        }
    }
    let digits = int(at(f, "digits"), -1, 4, -1);
    if digits >= 0 {
        out.insert("digits".into(), json!(digits));
    }
    let (lo, hi) = (float(at(f, "ymin")), float(at(f, "ymax")));
    let hi = hi.filter(|h| lo.is_none_or(|l| l < *h));
    for (k, x) in [("ymin", lo), ("ymax", hi), ("target", float(at(f, "target")))] {
        if let Some(x) = x {
            out.insert(k.into(), json!(x));
        }
    }
    if at(f, "grid") == &json!(false) {
        out.insert("grid".into(), json!(false));
    }
    let refs: Vec<Value> = list(f, "refs")
        .iter()
        .take(4)
        .filter_map(Value::as_object)
        .filter_map(|r| {
            let value = float(at(r, "value"))?;
            Some(json!({"value": value, "label": trimmed(r, "label", 20), "color": color(at(r, "color")).unwrap_or_default()}))
        })
        .collect();
    if !refs.is_empty() {
        out.insert("refs".into(), json!(refs));
    }
    let colors = named(obj(f, "colors"), |c| color(c).map(Value::from));
    if !colors.is_empty() {
        out.insert("colors".into(), Value::Object(colors));
    }
    let series = named(obj(f, "series"), series_look);
    if !series.is_empty() {
        out.insert("series".into(), Value::Object(series));
    }
    number_look(f, &mut out);
    (!out.is_empty()).then_some(Value::Object(out))
}

/// 値の表示形式（Excel の書式コードとその選び）・配置・字の大きさ・数の計算と単位の字。
fn number_look(f: &Obj, out: &mut Obj) {
    let code = trimmed(f, "num", 160);
    if !code.is_empty() {
        out.insert("num".into(), json!(code));
        if let Some((ui, cat)) = obj(f, "numUi").and_then(|u| pick(u, "cat", &["num", "cur", "pct", "sci", "custom"]).map(|c| (u, c))) {
            out.insert(
                "numUi".into(),
                json!({"cat": cat, "dec": int(at(ui, "dec"), 0, 6, 0), "sep": at(ui, "sep") != &json!(false),
                       "neg": pick(ui, "neg", &["minus", "tri", "paren", "red", "redtri"]).unwrap_or("minus"),
                       "pre": cut(ui, "pre", 12), "suf": cut(ui, "suf", 12)}),
            );
        }
    }
    for (k, choices) in [
        ("align", &["left", "center", "right"][..]),
        ("valign", &["top", "middle", "bottom"][..]),
        ("nsize", &["s", "l", "xl"][..]),
        ("bold", &["off"][..]),
    ] {
        if let Some(s) = pick(f, k, choices) {
            out.insert(k.into(), json!(s));
        }
    }
    if let Some(c) = color(at(f, "ncolor")) {
        out.insert("ncolor".into(), json!(c));
    }
    let e = trimmed(f, "expr", 60);
    if !e.is_empty() && full(&EXPR, &e) {
        out.insert("expr".into(), json!(e));
    }
    if let Some(t) = at(f, "utext").as_str() {
        out.insert("utext".into(), json!(take_chars(py_strip(t), 12)));
    }
}

/// 数える元と行の決め方（パネル・合わせるデータ・合わせた表の列のまとまりで同じ形）。
fn data(p: &Obj, what: &str) -> Result<Obj, String> {
    let src = cut(p, "source", usize::MAX);
    if !full(&SOURCE, &src) {
        return Err(format!("{what}のデータ（src:<キー>・rec・plan）が違います。"));
    }
    let mut out = Obj::new();
    let mut put = |k: &str, v: Value| out.insert(k.into(), v);
    put("source", json!(src));
    put("equip", json!(cut(p, "equip", 40)));
    put("filters", json!(filters(at(p, "filters"))));
    put("search", json!(trimmed(p, "search", 200)));
    put("period", period(at(p, "period")));
    put("basis", json!(if at(p, "basis") == "cal" { "cal" } else { "work" }));
    let eq = names(at(p, "equips"), MAX_EQUIPS);
    if !eq.is_empty() {
        put("equips", json!(eq));
    }
    if let Some(c) = at(p, "calc").as_object().and_then(|_| crate::formula::clean_calc(at(p, "calc"))) {
        put("calc", c);
    }
    Ok(out)
}

/// 別のデータを合わせる（45度線管理図の目標と実績など）。データごとに軸・値・作り方・役割を決める。
fn link(v: &Value, what: &str) -> Result<Option<Value>, String> {
    let Some(l) = v.as_object() else { return Ok(None) };
    let raw = list(l, "sides");
    if raw.is_empty() {
        return Ok(None);
    }
    if !(2..=4).contains(&raw.len()) {
        return Err(format!("{what}の合わせるデータは 2〜4 つです。"));
    }
    let mut sides = Vec::new();
    for (i, x) in raw.iter().enumerate() {
        let x = x.as_object().ok_or_else(|| format!("{what}の合わせるデータの形が違います。"))?;
        let key = dims(std::slice::from_ref(at(x, "key")))
            .pop()
            .ok_or_else(|| format!("{what}の合わせるデータ {} に、軸（合わせる段）がありません。", i + 1))?;
        let mut m = measure(at(x, "measure")).unwrap_or_else(lots);
        if let Some(o) = m.as_object_mut() {
            o.shift_remove("show"); // 表し方（割合・累計など）は使わない（積み上げは build で決める）
        }
        let mut side = data(x, &format!("{what}の合わせるデータ {}", i + 1))?;
        side.insert("title".into(), json!(trimmed(x, "title", 40)));
        side.insert("role".into(), json!(pick(x, "role", &["target", "actual", "base"]).unwrap_or("")));
        side.insert("build".into(), json!(pick(x, "build", &["as", "cum"]).unwrap_or("as")));
        side.insert("key".into(), key);
        side.insert("measure".into(), m);
        sides.push(Value::Object(side));
    }
    let mut out = json!({"sides": sides});
    let extra: Vec<&str> = ["diff", "rate"].into_iter().filter(|e| list(l, "extra").iter().any(|x| x == e)).collect();
    if !extra.is_empty() {
        out["extra"] = json!(extra);
    }
    Ok(Some(out))
}

/// 合わせた表の列のまとまり1つ。
fn board_group(v: &Value, i: usize) -> Result<Value, String> {
    let g = v.as_object().ok_or("列のまとまりの形が違います。")?;
    let title = trimmed(g, "title", 40);
    let name = if title.is_empty() { (i + 1).to_string() } else { title.clone() };
    let mut out = data(g, &format!("列のまとまり「{name}」"))?;
    let mut put = |k: &str, v: Value| out.insert(k.into(), v);
    put("title", json!(title));
    put("measure", measure(at(g, "measure")).unwrap_or_else(lots));
    put("cols", json!(dims(list(g, "cols")).into_iter().take(2).collect::<Vec<_>>()));
    put("look", json!(pick(g, "look", BOARD_LOOKS).unwrap_or("num")));
    put("total", json!(bool_or(g, "total", true)));
    put("zero", json!(bool_or(g, "zero", false)));
    put("color", json!(color(at(g, "color")).unwrap_or_default()));
    if let Some(l) = obj(g, "limits") {
        let mut lim = Obj::new();
        for k in ["warn", "alert"] {
            if let Some(f) = float(at(l, k)) {
                lim.insert(k.into(), json!(f));
            }
        }
        if !lim.is_empty() {
            lim.insert("dir".into(), json!(if at(l, "dir") == "low" { "low" } else { "high" }));
            put("limits", Value::Object(lim));
        }
    }
    Ok(Value::Object(out))
}

/// 行の鍵の並び（手で並べた順・隠す行）。
fn keys(m: &Obj, k: &str) -> Vec<String> {
    list(m, k).iter().take(200).map(py_str).filter(|s| !py_strip(s).is_empty()).map(|s| take_chars(&s, 120)).collect()
}

/// 合わせた表: 行の段（既定は設備）を共通にして、列のまとまり（1〜4）を横に並べる1枚の表。
fn board(p: &Obj, what: &str) -> Result<Obj, String> {
    let groups = list(p, "groups");
    if groups.is_empty() {
        return Ok(builtins()["board"].as_object().cloned().unwrap_or_default());
    }
    if groups.len() > 4 {
        return Err(format!("{what}の列のまとまりは 4 つまでです。"));
    }
    let row = dims(std::slice::from_ref(at(p, "rows"))).pop().unwrap_or_else(|| json!({"column": "@equip", "part": ""}));
    let gs = groups.iter().enumerate().map(|(i, g)| board_group(g, i)).collect::<Result<Vec<_>, _>>()?;
    let none = Obj::new();
    let o = obj(p, "order").unwrap_or(&none);
    let mut order = json!({"by": pick(o, "by", &["value", "name", "equip", "manual"]).unwrap_or("value"),
                           "group": int(at(o, "group"), 0, gs.len() as i64 - 1, 0),
                           "dir": if at(o, "dir") == "asc" { "asc" } else { "desc" }, "list": keys(o, "list"), "hide": keys(o, "hide")});
    let tree = trimmed(o, "tree", 40);
    if row["column"] == "@equip" && !tree.is_empty() {
        order["tree"] = json!(tree); // 行を設備グループの見出しの下にまとめる。glist … 手で並べたグループの順
        order["glist"] = json!(keys(o, "glist"));
    }
    let mut out = Obj::new();
    let equips = names(at(p, "equips"), MAX_EQUIPS);
    if !equips.is_empty() {
        out.insert("equips".into(), json!(equips));
    }
    if let Some(g) = egroup(at(p, "egroup")) {
        out.insert("egroup".into(), g);
    }
    let fs = filters(at(p, "filters"));
    if !fs.is_empty() {
        out.insert("filters".into(), json!(fs));
    }
    if at(p, "noTotal") == &json!(true) {
        out.insert("noTotal".into(), json!(true)); // 見出しの「計」を出さない（同じ数を上の数字のパネルが言うとき・§9.628）
    }
    out.insert("rows".into(), row);
    out.insert("groups".into(), json!(gs));
    out.insert("order".into(), order);
    Ok(out)
}

/// ABC の線（累積構成比 %）: 0 より大きく 100 以下・同じ線は1本・昇順。1本も無ければ既定。
pub(crate) fn abc_lims(o: &Obj) -> Vec<f64> {
    let (a, b) = (json!(ABC_DEFAULT[0]), json!(ABC_DEFAULT[1]));
    let raw: Vec<&Value> = match at(o, "lims").as_array() {
        Some(l) => l.iter().collect(),
        None => vec![o.get("a").unwrap_or(&a), o.get("b").unwrap_or(&b)],
    };
    let mut xs: Vec<f64> =
        raw.into_iter().filter_map(float).filter(|x| *x > 0.0).filter_map(|x| format!("{:.4}", x.min(100.0)).parse().ok()).collect();
    xs.sort_by(f64::total_cmp);
    xs.dedup();
    xs.truncate(50);
    if xs.is_empty() {
        ABC_DEFAULT.to_vec()
    } else {
        xs
    }
}

/// 稼働（ガント）・ABC 分析の決まり（作業開始・終了の列、棒の字と色、品種の列、量、基準、線…）。
fn ops(v: &Value) -> Value {
    let none = Obj::new();
    let o = v.as_object().unwrap_or(&none);
    let mut out = Obj::new();
    let mut put = |k: &str, v: Value| out.insert(k.into(), v);
    for k in ["start", "end", "label", "color"] {
        let c = trimmed(o, k, 200);
        if !c.is_empty() {
            put(k, json!(c));
        }
    }
    if at(o, "span") == "lead" {
        put("span", json!("lead"));
    }
    if at(o, "plan") == &json!(true) {
        put("plan", json!(true)); // 予定と実績を1つのガントに（§9.630 ②）
    }
    if at(o, "nowRow") == &json!(false) {
        put("nowRow", json!(false)); // 行の名前の下にいまの作業を書かない（同じ組みに「いまの作業」のパネルがあるとき）
    }
    if let Some(r) = obj(o, "refPeriod") {
        let mut r = r.clone();
        r.insert("column".into(), json!("@workday"));
        let p = period(&Value::Object(r));
        if !p.is_null() {
            put("refPeriod", p);
        }
    }
    let hide: Vec<&&str> = ABC_ITEMS.iter().filter(|x| list(o, "hide").iter().any(|h| h == **x)).collect();
    if !hide.is_empty() {
        put("hide", json!(hide));
    }
    let raw: Vec<String> = match at(o, "cls").as_array() {
        Some(l) => l.iter().map(|x| take_chars(py_strip(&py_str_or_empty(x)), 200)).collect(),
        None => vec![trimmed(o, "cls", 200)],
    };
    let mut cls: Vec<String> = Vec::new();
    for x in raw {
        if !x.is_empty() && !cls.contains(&x) && cls.len() < 4 {
            cls.push(x);
        }
    }
    match cls.as_slice() {
        [] => {}
        [one] => _ = put("cls", json!(one)),
        many => _ = put("cls", json!(many)),
    }
    let or = |s: String, d: &str| if s.is_empty() { d.to_string() } else { s };
    put("qty", json!(or(trimmed(o, "qty", 200), "lots")));
    put("base", json!(or(trimmed(o, "base", 120), "avg")));
    let lims = abc_lims(o);
    if lims != ABC_DEFAULT {
        put("lims", json!(lims));
    }
    if at(o, "rankBy") == "each" {
        put("rankBy", json!("each"));
    }
    Value::Object(out)
}

/// 画面から来たパネル → 置く形。合わなければ理由。
pub fn clean_panel(v: &Value, i: usize, rows: i64) -> Result<Value, String> {
    let p = v.as_object().ok_or("パネルの形が違います。")?;
    let id = Some(py_str_or_empty(at(p, "id"))).filter(|s| full(&ID, s)).unwrap_or_else(|| format!("p{}", i + 1));
    let (w, h) = (int(at(p, "w"), 1, GRID_COLS, 4), int(at(p, "h"), 1, rows, 2));
    let title = trimmed(p, "title", 60);
    let visual = [CHARTS, EXTRA_VISUALS].iter().find_map(|c| pick(p, "visual", c)).unwrap_or("column");
    let frame = pick(p, "frame", FRAMES).unwrap_or(if truthy(at(p, "emph")) { "emph" } else { "card" });
    let what = format!("パネル「{}」", if title.is_empty() { &id } else { &title });
    let mut out = Obj::new();
    let mut put = |k: &str, v: Value| out.insert(k.into(), v);
    put("id", json!(id));
    put("x", json!(int(at(p, "x"), 0, GRID_COLS - w, 0)));
    put("y", json!(int(at(p, "y"), 0, rows - h, 0)));
    put("w", json!(w));
    put("h", json!(h));
    put("title", json!(title));
    put("visual", json!(visual));
    put("emph", json!(frame == "emph")); // 前の版の画面のため（frame と同じ物）
    if frame != "card" {
        put("frame", json!(frame));
    }
    if let Some(f) = fmt(at(p, "fmt")) {
        put("fmt", f);
    }
    if at(p, "noslice") == &json!(true) {
        put("noslice", json!(true)); // ダッシュボードのスライサーに従わない
    }
    if visual == "board" {
        out.extend(board(p, &what)?);
        return Ok(Value::Object(out));
    }
    let none = Obj::new();
    let body = obj(p, "body").unwrap_or(&none);
    let ms: Vec<Value> = list(body, "measures").iter().take(MAX_MEASURES).filter_map(measure).collect();
    let (mut r, mut c) = (dims(list(body, "rows")), dims(list(body, "cols")));
    let is_ops = OPS_VISUALS.contains(&visual);
    let sub = truthy(at(body, "sub")) && visual == "none" && r.len() > 1; // 小計は表で行の段が2つ以上のとき
    if is_ops {
        (r, c) = (vec![], vec![]);
    }
    let no_rows = r.is_empty();
    out.extend(data(p, &what)?);
    let mut put = |k: &str, v: Value| out.insert(k.into(), v);
    put(
        "body",
        json!({"rows": r, "cols": c, "measures": if ms.is_empty() { vec![lots()] } else { ms }, "sub": sub,
               "grand": bool_or(body, "grand", matches!(visual, "none" | "kpi")), "chartAt": int(at(body, "chartAt"), 0, 3, 0),
               "labels": bool_or(body, "labels", true)}),
    );
    put("sort", json!(pick(p, "sort", &["desc", "asc"]).unwrap_or("")));
    put("top", json!(int(at(p, "top"), 0, 60, 0)));
    let eorder = names(at(p, "eorder"), MAX_EQUIPS);
    if !eorder.is_empty() {
        put("eorder", json!(eorder)); // 設備を手で並べた順
    }
    if is_ops {
        put("ops", ops(at(p, "ops"))); // 作業開始と作業終了の列が要る（無ければ数えるときに断る）
        return Ok(Value::Object(out));
    }
    if let Some(g) = egroup(at(p, "egroup")) {
        put("egroup", g);
    }
    if let Some(s) = pick(p, "esplit", &["series", "facet", "sum"]) {
        put("esplit", json!(s));
    }
    if let Some(l) = link(at(p, "link"), &what)? {
        put("link", l);
    } else if !matches!(visual, "kpi" | "none") && no_rows {
        return Err(format!("{what}は行の段が要ります（大きな数にするなら「数字」の形を選んでください）。"));
    }
    Ok(Value::Object(out))
}

/// 道具の行のスライサーの設定。既定（出す・期間と日付と設備）なら空。
fn slicer(v: &Value) -> Obj {
    let none = Obj::new();
    let s = v.as_object().unwrap_or(&none);
    let mut out = Obj::new();
    if at(s, "off") == &json!(true) {
        out.insert("off".into(), json!(true));
    }
    if let Some(l) = at(s, "parts").as_array() {
        let parts: Vec<&&str> = SLICER_PARTS.iter().filter(|x| l.iter().any(|y| y == **x)).collect();
        if parts.len() != SLICER_PARTS.len() {
            out.insert("parts".into(), json!(parts));
        }
    }
    out
}

fn overlaps(a: &Value, b: &Value) -> bool {
    let n = |v: &Value, k: &str| v[k].as_i64().unwrap_or(0);
    let hit = |p: &str, s: &str| n(a, p) < n(b, p) + n(b, s) && n(b, p) < n(a, p) + n(a, s);
    hit("x", "w") && hit("y", "h")
}

fn panel_name(p: &Value) -> &str {
    p["title"].as_str().filter(|t| !t.is_empty()).or(p["id"].as_str()).unwrap_or("")
}

/// 中身の字か辞書 → 辞書。
pub(crate) fn body_object(v: &Value, broken: &str) -> Result<Obj, String> {
    match v {
        Value::Object(o) => Ok(o.clone()),
        Value::String(s) => serde_json::from_str::<Value>(s).ok().and_then(|v| v.as_object().cloned()).ok_or_else(|| broken.into()),
        _ => Err(broken.into()),
    }
}

/// ダッシュボードの中身（辞書か JSON の字）→ 置く形。
pub fn clean_layout(v: &Value) -> Result<Value, String> {
    let body = body_object(v, "中身の形が違います。")?;
    let rows = int(at(&body, "rows"), ROWS.0, ROWS.1, ROWS.2);
    let raw = list(&body, "panels");
    if raw.len() > MAX_PANELS {
        return Err(format!("パネルは {MAX_PANELS} 枚までです。"));
    }
    let mut panels: Vec<Value> = Vec::new();
    for (i, p) in raw.iter().enumerate() {
        let mut x = clean_panel(p, i, rows)?;
        // 同じ鍵が2つあれば、空いている名前へ（前の Python は候補が1つだけで、それも使われていると終わらなかった）
        let mut n = panels.len() + i + 2;
        while panels.iter().any(|q| q["id"] == x["id"]) {
            x["id"] = json!(format!("p{n}"));
            n += 1;
        }
        if let Some(hit) = panels.iter().find(|q| overlaps(q, &x)) {
            return Err(format!("パネル「{}」と「{}」が重なっています。", panel_name(&x), panel_name(hit)));
        }
        panels.push(x);
    }
    let mut out = json!({"rows": rows, "panels": panels});
    let s = slicer(at(&body, "slicer"));
    if !s.is_empty() {
        out["slicer"] = Value::Object(s);
    }
    let replaces = py_str_or_empty(at(&body, "replaces"));
    if is_builtin(&replaces) {
        out["replaces"] = json!(replaces); // 組み込みのダッシュボードと入れ替えた物（その組み込みの代わりに出す）
    }
    if py_dumps(&out).len() > MAX_BYTES {
        return Err("ダッシュボードが大きすぎます。".into());
    }
    Ok(out)
}

/// 何も置いていない組み（中身が読めないとき）。
pub(crate) fn empty_layout() -> Value {
    json!({"rows": ROWS.2, "panels": []})
}

pub(crate) fn grid() -> Value {
    json!({"cols": GRID_COLS, "rowsRange": [ROWS.0, ROWS.1]})
}

/// 組み込みのダッシュボード（`dash_builtins.json`）: `default`＝★標準が無いときに開く物・`layouts`＝{key, name, body}・`board`＝合わせた表の既定。
/// 元は鍵ではなく役割（role:仕掛）と rec・plan で書く——データソースのキーを変えても同じ組みが開く。
pub(crate) fn builtins() -> &'static Value {
    static B: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(include_str!("dash_builtins.json")).expect("dash_builtins.json"));
    &B
}

pub(crate) fn builtin_list() -> impl Iterator<Item = (&'static str, &'static str, &'static Value)> {
    let l = builtins()["layouts"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    l.iter().map(|b| (b["key"].as_str().unwrap_or(""), b["name"].as_str().unwrap_or(""), &b["body"]))
}

pub(crate) fn is_builtin(key: &str) -> bool {
    builtin_list().any(|b| b.0 == key)
}
