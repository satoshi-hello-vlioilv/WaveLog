//! パネルの数（§9.628・§9.797）。どの元も `dash_pivot::query_many()` の1か所で数える。ここが持つのはその前後だけ:
//!
//! - [`answer`] … 1つの組み（パネルか、合わせた表の列のまとまり）→ 集計表と同じ形の答え。同じ組み・同じ写し・同じ「今日」なら前の答え
//! - [`split_answer`] … 設備の分け方（esplit: series＝設備ごとの系列／facet＝設備ごとに並べる／sum＝合算）
//! - [`link_answer`] … 別のデータを合わせる（目標と実績・積み上げ・差・達成率）
//! - [`board_answer`] … 合わせた表（visual board）
//!
//! 数えられなければ `{error, kind, status}`（パネルの中に理由を出す。kind=copying は写し終えたら画面が引き直す）。

use crate::dash_aggregate::{self as agg, num_json, Cell};
use crate::dash_equip::{self as equip, norm};
use crate::dash_keys::{dim_name, stamp_of, Stop, EGROUP, EQUIP, MAX_DIMS, PANEL_SET, SHIFT, WORKDAY};
use crate::dash_layout::Obj;
use crate::dash_pivot::{fields, query_many, Part, Query};
use crate::dash_sources::{minutes_of, Fail, Sources, PLAN, REC};
use crate::load_factor::round_to;
use crate::pyish::{py_dumps, py_str_or_empty, truthy};
use chrono::NaiveDateTime;
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

const CACHE_MAX: usize = 96;
/// 行ごとの分かれ方が要る形（箱ひげ・バイオリン・X̄-R 管理図）
const BOX_VISUALS: [&str; 3] = ["box", "violin", "xbar"];
const MAX_FACETS: usize = 24;
const FIELD_PARTS: usize = 12;
static DAY: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^[0-9]{4}(-[0-9]{2}){0,2}$").expect("決まった式"));

pub type Answer = Result<Obj, Fail>;

/// 1回の問い合わせの材料: いま・設備グループの行（マスタ）・元。
pub struct Ctx<'a> {
    pub now: NaiveDateTime,
    pub groups: Vec<Value>,
    pub src: &'a dyn Sources,
}

impl Ctx<'_> {
    pub fn stamp(&self) -> String {
        stamp_of(self.now)
    }
}

pub(crate) fn text(v: &Value, k: &str) -> String {
    py_str_or_empty(&v[k])
}

pub(crate) fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v[k].as_array().map_or(&[], Vec::as_slice)
}

pub(crate) fn strs(v: &Value, k: &str) -> Vec<String> {
    list(v, k).iter().map(py_str_or_empty).collect()
}

pub(crate) fn invalid(error: impl Into<String>) -> Fail {
    Fail { error: error.into(), kind: "invalid", status: 400 }
}

impl From<Stop> for Fail {
    fn from(s: Stop) -> Fail {
        match s {
            Stop::Invalid(m) => invalid(m),
            Stop::Broken(m) => Fail { error: m, kind: "error", status: 503 },
        }
    }
}

/// 断りも答えの形にする（合わせた表・合わせたデータの1つ）。
fn told(a: &Answer) -> Value {
    match a {
        Ok(a) => Value::Object(a.clone()),
        Err(f) => json!({"error": f.error, "kind": f.kind, "status": f.status}),
    }
}

/// 値の一部だけを変えた写し。
fn with(p: &Value, changes: &[(&str, Value)]) -> Value {
    let mut out = p.clone();
    for (k, v) in changes {
        out[*k] = v.clone();
    }
    out
}

// ---------------------------------------------------------------- 答えの控え
type Cached = Arc<Obj>;
static CACHE: Mutex<VecDeque<(String, Cached)>> = Mutex::new(VecDeque::new());
/// 画面は全部のパネルを一度に問い合わせる。重い集計を同時に走らせると取り合って、順に数えるより遅いので、数えるのは1つずつ。
static COUNT: Mutex<()> = Mutex::new(());

fn cached(key: &str) -> Option<Cached> {
    let mut all = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let at = all.iter().position(|(k, _)| k == key)?;
    let hit = all.remove(at)?;
    let out = hit.1.clone();
    all.push_back(hit);
    Some(out)
}

/// 同じ問い合わせなら前の答え。断りは控えない。
pub(crate) fn remember(key: String, make: impl FnOnce() -> Answer) -> Result<Cached, Fail> {
    if let Some(hit) = cached(&key) {
        return Ok(hit);
    }
    let _one = COUNT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(hit) = cached(&key) {
        return Ok(hit); // 待っている間に同じ組みを数え終えていた
    }
    let hit = Arc::new(make()?);
    let mut all = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    all.push_back((key, hit.clone()));
    if all.len() > CACHE_MAX {
        all.pop_front();
    }
    Ok(hit)
}

fn file_sig(p: &Path) -> Value {
    let m = std::fs::metadata(p).ok();
    let t = m.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    json!([p.to_string_lossy(), t.map_or(0, |t| t.as_nanos() as u64), m.map_or(0, |m| m.len())])
}

/// 控えの鍵のうち、読むファイルの分（ファイルの見かけ・表・その元の「今日」）。
pub(crate) fn files_key(parts: &[Part], stamp: &str) -> Value {
    let day = |x: &Part| x.work.as_ref().and_then(|w| Some(w.clock.place(stamp, &w.basis).ok()?.0)).unwrap_or_default();
    parts.iter().map(|x| json!([file_sig(&x.path), x.table, day(x)])).collect()
}

pub(crate) fn key_text(parts: Value) -> String {
    py_dumps(&parts)
}

pub(crate) fn names_of(failed: &[Value]) -> Value {
    failed.iter().map(|f| f["name"].clone()).collect()
}

// ---------------------------------------------------------------- 1つの組みの数
/// 形ごとの数え方（合わせた表のほか）。
pub fn answer_of(p: &Value, ctx: &Ctx) -> Answer {
    if crate::dash_layout::OPS_VISUALS.contains(&p["visual"].as_str().unwrap_or("")) {
        crate::dash_ops::ops_answer(p, ctx)
    } else if truthy(&p["link"]) {
        link_answer(p, ctx)
    } else {
        split_answer(p, ctx)
    }
}

fn box_column(p: &Value) -> String {
    if !BOX_VISUALS.contains(&p["visual"].as_str().unwrap_or("")) {
        return String::new();
    }
    list(&p["body"], "measures")
        .iter()
        .find(|m| truthy(&m["column"]) && m["agg"] != "distinct")
        .map(|m| text(m, "column"))
        .unwrap_or_default()
}

/// 行・列の段の並び。
fn dims_of(p: &Value) -> impl Iterator<Item = &Value> {
    list(&p["body"], "rows").iter().chain(list(&p["body"], "cols"))
}

/// 設備グループの段（@egroup）のまとめ方 → グループ。`PANEL_SET` はこのパネルで決めたグループ。
fn group_sets(p: &Value, ctx: &Ctx) -> Value {
    let mut out = Map::new();
    for d in dims_of(p).filter(|d| d["column"] == EGROUP) {
        let n = text(d, "part");
        let v = if n.is_empty() || n == PANEL_SET {
            let mine = if p["egroup"]["mode"] == "panel" { list(&p["egroup"], "groups") } else { &[] };
            mine.iter().map(|g| json!({"name": g["name"], "members": list(g, "members")})).collect()
        } else {
            equip::groups_for(&ctx.groups, &json!(n))
        };
        out.insert(n, v);
    }
    if out.is_empty() {
        Value::Null
    } else {
        Value::Object(out)
    }
}

/// パネルの設備のまとめ → 数える形 {groups, rest[, other]}（無ければ null）。
fn egroups_of(p: &Value, ctx: &Ctx) -> Value {
    let eg = &p["egroup"];
    let groups = match eg["mode"].as_str() {
        Some("sum") => {
            return json!({"groups": [{"name": eg["name"], "members": list(p, "equips")}], "rest": "other", "other": eg["name"]});
        }
        Some("panel") => eg["groups"].clone(),
        Some(_) => equip::groups_for(&ctx.groups, &eg["set"]),
        None => return Value::Null,
    };
    if truthy(&groups) {
        json!({"groups": groups, "rest": eg["rest"]})
    } else {
        Value::Null
    }
}

/// 値に単位を添える（分の値は unit: min。画面が端末の時間の書き方で書く）。
fn units(ms: &mut Value) {
    for m in ms.as_array_mut().into_iter().flatten().filter(|m| minutes_of(m)) {
        m["unit"] = json!("min");
    }
}

/// 1つの組みの数 → 答え（集計表と同じ形に、元の名前・読めなかった設備）。
pub fn answer(p: &Value, ctx: &Ctx) -> Answer {
    let found = ctx.src.parts(&text(p, "source"), &strs(p, "equips"), &text(p, "basis"))?;
    let (egroups, sets, stamp) = (egroups_of(p, ctx), group_sets(p, ctx), ctx.stamp());
    let key = json!([p, egroups, sets, files_key(&found.parts, &stamp), ctx.now.date().to_string(), names_of(&found.failed)]);
    let hit = remember(key_text(key), || {
        let b = &p["body"];
        let q = Query {
            search: p["search"].clone(),
            filters: p["filters"].clone(),
            rows: b["rows"].clone(),
            cols: b["cols"].clone(),
            measures: b["measures"].clone(),
            month: String::new(),
            spread: box_column(p),
            period: p["period"].clone(),
            calc: p["calc"].clone(),
            equips: strs(p, "equips"),
            egroups: egroups.clone(),
            sets: sets.clone(),
        };
        Ok(query_many(&found.parts, &q, ctx.now)?.as_object().cloned().unwrap_or_default())
    })?;
    let mut out = with_eorder((*hit).clone(), p);
    if let Some(ms) = out.get_mut("measures") {
        units(ms);
    }
    if p["egroup"]["mode"] == "master" && egroups.is_null() {
        let note = format!("設備のまとめのマスタ「{}」にグループがありません（マスタ管理の「設備グループ」）。", text(&p["egroup"], "set"));
        let was = out.get("note").map(py_str_or_empty).unwrap_or_default();
        out.insert("note".into(), json!(joined([was, note], " ")));
    }
    out.insert("sourceName".into(), json!(found.name));
    out.insert("failed".into(), json!(found.failed));
    out.insert("now".into(), json!(stamp));
    Ok(out)
}

/// 空でない字だけをつなぐ。
fn joined(xs: impl IntoIterator<Item = String>, by: &str) -> String {
    xs.into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(by)
}

/// 同じ字は1つにして「・」でつなぐ。
fn unique(xs: impl IntoIterator<Item = String>) -> String {
    let mut out: Vec<String> = Vec::new();
    for x in xs {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out.join("・")
}

// ---------------------------------------------------------------- 設備の分け方
/// パネルの設備の分け方（esplit が空なら決める）→ series・facet・sum・""（分けない: 段に設備・設備グループがある・設備を見分けない形）。
fn split_of(p: &Value) -> String {
    if truthy(&p["link"]) || dims_of(p).any(|d| d["column"] == EQUIP || d["column"] == EGROUP) {
        return String::new();
    }
    let mode = p["egroup"]["mode"].as_str().unwrap_or("");
    let want = text(p, "esplit");
    if mode == "sum" || !want.is_empty() {
        return if mode == "sum" { mode.into() } else { want };
    }
    (if list(p, "equips").len() >= 2 || !mode.is_empty() { "series" } else { "sum" }).to_string()
}

fn equip_dim() -> Value {
    json!({"column": EQUIP, "part": ""})
}

/// 段の頭に設備を足した組み。
fn led(p: &Value, axis: &str) -> Value {
    let dims: Vec<Value> = std::iter::once(equip_dim()).chain(list(&p["body"], axis).iter().cloned()).collect();
    with(p, &[("body", with(&p["body"], &[(axis, json!(dims))]))])
}

/// series … 列の段の頭に設備（グラフは設備ごとの系列）。数字（kpi）と、列の段がいっぱいなら facet
/// facet … 行の段の頭に設備を足して1回数え、設備ごとの答え facets: [{key, name, answer}] に分ける
pub fn split_answer(p: &Value, ctx: &Ctx) -> Answer {
    let mut sp = if ctx.src.equip_ok(&text(p, "source")) { split_of(p) } else { String::new() };
    let b = &p["body"];
    if sp == "series" && (p["visual"] == "kpi" || list(b, "cols").len() >= MAX_DIMS) {
        sp = "facet".into();
    }
    let say = |mut a: Obj, sp: &str| {
        a.insert("esplit".into(), json!(sp));
        a
    };
    if sp == "series" {
        return answer(&led(p, "cols"), ctx).map(|a| say(a, "series"));
    }
    if sp != "facet" || list(b, "rows").len() >= MAX_DIMS {
        let a = answer(p, ctx)?;
        let told = sp == "sum" && (truthy(&p["esplit"]) || list(p, "equips").len() >= 2 || p["egroup"]["mode"] == "sum");
        return Ok(if told { say(a, "sum") } else { a });
    }
    let ms = list(b, "measures");
    let bare = ms.iter().map(|m| {
        let mut m = m.clone();
        m.as_object_mut().and_then(|o| o.remove("show")); // 表し方（割合・累計）は設備ごとに分けてから当てる
        m
    });
    let mut q = led(p, "rows");
    q["body"]["measures"] = bare.collect();
    let mut a = answer(&q, ctx)?;
    let facets = facets_of(&a, ms);
    a.insert("facets".into(), json!(facets));
    Ok(say(a, "facet"))
}

const SUB_KEYS: [&str; 10] = ["table", "lotsBy", "start", "bins", "stats", "box", "truncated", "months", "month", "shifts"];

fn cells_of(a: &Obj) -> &[Value] {
    a.get("cells").and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn order_at(a: &Obj, i: usize) -> Vec<String> {
    a.get("orders").map(|o| o[i].as_array().into_iter().flatten().map(py_str_or_empty).collect()).unwrap_or_default()
}

fn label_at(a: &Obj, i: usize, k: &str) -> String {
    a.get("labels").and_then(|l| l[i].get(k)).map_or_else(|| k.to_string(), py_str_or_empty)
}

fn cell_of(c: &Value) -> Cell {
    Cell { r: strs(c, "r"), c: strs(c, "c"), v: list(c, "v").iter().map(Value::as_f64).collect() }
}

/// 行の段の頭が設備の答え → 設備ごとの答え（行の段・鍵の並びは頭を外す）。
fn facets_of(a: &Obj, measures: &[Value]) -> Vec<Value> {
    let none = Value::Null;
    let get = |k: &str| a.get(k).unwrap_or(&none);
    let rows = list(get("dims"), "rows");
    let nr = rows.len() - 1;
    let total = get("orders").as_array().map_or(0, Vec::len);
    let named: Vec<Value> = measures.iter().map(|m| with(m, &[("name", json!(agg::name(m)))])).collect();
    let one = |k: &String| {
        let mine = |c: &&Value| c["r"][0].as_str() == Some(k);
        let mut cells: Vec<Cell> = cells_of(a).iter().filter(mine).map(cell_of).collect();
        cells.iter_mut().for_each(|c| _ = c.r.remove(0));
        let mut orders: Vec<Vec<String>> = (1..total).map(|i| order_at(a, i)).collect();
        for (i, o) in orders.iter_mut().take(nr).enumerate() {
            o.retain(|x| cells.iter().any(|c| c.r.get(i) == Some(x)));
        }
        agg::apply_show(&mut cells, measures, nr, &orders);
        let boxes = get("boxes").as_array().into_iter().flatten().filter(mine);
        let boxes = boxes.map(|x| with(x, &[("r", json!(list(x, "r")[1..]))]));
        let mut sub: Obj = SUB_KEYS.iter().filter_map(|k| Some((k.to_string(), a.get(*k)?.clone()))).collect();
        sub.extend([
            ("dims".to_string(), json!({"rows": rows[1..], "cols": get("dims")["cols"]})),
            ("measures".to_string(), json!(named)),
            ("orders".to_string(), json!(orders)),
            ("labels".to_string(), json!(get("labels").as_array().map_or(&[][..], |l| &l[1..]))),
            ("cells".to_string(), cells.iter().map(Cell::json).collect()),
            ("count".to_string(), Value::Null),
            ("boxes".to_string(), boxes.collect()),
        ]);
        json!({"key": k, "name": label_at(a, 0, k), "answer": sub})
    };
    order_at(a, 0).iter().filter(|k| !k.is_empty()).take(MAX_FACETS).map(one).collect()
}

// ---------------------------------------------------------------- 設備の手で並べた順
/// 手で並べた順（`eorder` にある名前をその順に先へ・無い名前は今の順のまま後ろへ）。
pub(crate) fn sort_by_hand<T>(xs: &mut [T], name: impl Fn(&T) -> String, eorder: &[String]) {
    let at: HashMap<String, usize> = eorder.iter().enumerate().map(|(i, n)| (norm(n), i)).collect();
    if !at.is_empty() {
        xs.sort_by_key(|x| at.get(&norm(&name(x))).copied().unwrap_or(usize::MAX));
    }
}

/// 答えの設備の段（@equip）の鍵の並びを、パネルの手で並べた順に。
fn with_eorder(mut a: Obj, p: &Value) -> Obj {
    let eo = strs(p, "eorder");
    let dims = a.get("dims").cloned().unwrap_or_default();
    let on: Vec<bool> = list(&dims, "rows").iter().chain(list(&dims, "cols")).map(|d| d["column"] == EQUIP).collect();
    if let Some(orders) = a.get_mut("orders").and_then(Value::as_array_mut).filter(|_| !eo.is_empty()) {
        for o in orders.iter_mut().zip(on).filter(|(_, e)| *e).filter_map(|(o, _)| o.as_array_mut()) {
            sort_by_hand(o, py_str_or_empty, &eo);
        }
    }
    a
}

// ---------------------------------------------------------------- 別のデータを合わせる（link）
/// 合わせるデータ i → ふつうのパネルと同じ形（数えるため）。パネルの絞り込み（設備・条件）は、どのデータにも足す。
fn side_query(link: &Value, i: usize, p: &Value) -> Value {
    let x = &link["sides"][i];
    let mut out = data_of(x);
    let eq = if truthy(&p["equips"]) { &p["equips"] } else { &x["equips"] };
    if truthy(eq) {
        out.insert("equips".into(), eq.clone());
    }
    out.insert("filters".into(), [list(x, "filters"), list(p, "filters")].concat().into());
    counted(out, json!([x["key"]]), json!([]), &x["measure"])
}

/// 数える元と行の決め方（source・equip・search・period・basis・calc）の写し。
fn data_of(x: &Value) -> Obj {
    let keep = |k: &&str| x.get(*k).filter(|v| **k != *"calc" || truthy(v)).map(|v| (k.to_string(), v.clone()));
    ["source", "equip", "search", "period", "basis", "calc"].iter().filter_map(keep).collect()
}

fn counted(mut q: Obj, rows: Value, cols: Value, measure: &Value) -> Value {
    q.insert("visual".into(), json!("none"));
    q.insert("body".into(), json!({"rows": rows, "cols": cols, "measures": [measure], "sub": false, "grand": true}));
    Value::Object(q)
}

/// 軸の鍵 → そろえる鍵（字の値の頭の $・数の # を外し、NFKC・大文字に）。
fn link_key(k: &str) -> String {
    norm(k.strip_prefix(['$', '#']).unwrap_or(k))
}

/// そろえた軸: 鍵 → データごとの値・見せる字と、鍵の並び（どれも日付なら日付の順・ほかは出てきた順）。
struct Axis {
    values: HashMap<String, Vec<Option<f64>>>,
    labels: Obj,
    order: Vec<String>,
}

fn axis_of(answers: &[Answer]) -> Axis {
    let mut x = Axis { values: HashMap::new(), labels: Obj::new(), order: Vec::new() };
    for (i, a) in answers.iter().enumerate() {
        let Ok(a) = a else { continue };
        let at: HashMap<&str, &Value> = cells_of(a)
            .iter()
            .filter(|c| list(c, "r").len() == 1 && list(c, "c").is_empty())
            .map(|c| (c["r"][0].as_str().unwrap_or(""), &c["v"][0]))
            .collect();
        for k in order_at(a, 0).into_iter().filter(|k| !k.is_empty()) {
            let ck = link_key(&k);
            if !x.values.contains_key(&ck) {
                x.values.insert(ck.clone(), vec![None; answers.len()]);
                x.labels.insert(ck.clone(), json!(label_at(a, 0, &k)));
                x.order.push(ck.clone());
            }
            if let Some(v) = x.values.get_mut(&ck) {
                v[i] = at.get(k.as_str()).and_then(|v| v.as_f64());
            }
        }
    }
    if x.order.iter().all(|k| DAY.is_match(k)) {
        x.order.sort();
    }
    x
}

fn grand_of(a: &Answer) -> Option<f64> {
    let cells = cells_of(a.as_ref().ok()?);
    cells.iter().find(|c| list(c, "r").is_empty() && list(c, "c").is_empty())?["v"][0].as_f64()
}

fn role_name(role: &str) -> &'static str {
    match role {
        "target" => "目標",
        "actual" => "実績",
        "base" => "基準",
        _ => "",
    }
}

/// 差・達成率を足したセル。相手は目標、無ければ基準（全設備の平均など・自設備の「全設備との差」）。
fn link_cells(link: &Value, answers: &[Answer], x: &mut Axis) -> (Vec<Value>, Vec<String>) {
    let sides = list(link, "sides");
    let mut grand = Vec::new();
    for (i, s) in sides.iter().enumerate() {
        if s["build"] != "cum" {
            grand.push(grand_of(&answers[i]));
            continue;
        }
        let mut run = 0.0;
        for k in &x.order {
            if let Some(v) = x.values.get_mut(k) {
                run += v[i].unwrap_or(0.0);
                v[i] = Some(run);
            }
        }
        grand.push((!x.order.is_empty()).then_some(run));
    }
    let at = |role: &str| sides.iter().position(|s| s["role"] == role);
    let pair = at("target").or_else(|| at("base")).zip(at("actual"));
    let extra: Vec<String> = pair.map(|_| strs(link, "extra")).unwrap_or_default();
    let full = |v: &[Option<f64>]| -> Value {
        let both = pair.and_then(|(t, r)| v[t].zip(v[r]));
        let more = extra.iter().map(|e| match (e.as_str(), both) {
            ("diff", Some((t, r))) => Some(r - t),
            ("rate", Some((t, r))) if t != 0.0 => Some(round_to(r / t * 100.0, 4)),
            _ => None,
        });
        v.iter().copied().chain(more).map(num_json).collect()
    };
    let mut cells: Vec<Value> = x.order.iter().map(|k| json!({"r": [k], "c": [], "v": full(&x.values[k])})).collect();
    cells.push(json!({"r": [], "c": [], "v": full(&grand)}));
    (cells, extra)
}

/// 値の名前（ロット数は測定データ・作業予定なら作業の本数）。
fn measure_name(m: &Value, source: &Value) -> String {
    match m["agg"].as_str() {
        Some("lots") if source == REC || source == PLAN => "作業の本数".into(),
        Some("lots") => "ロット数".into(),
        _ => agg::name(m),
    }
}

/// 合わせるデータを1つずつ数え、軸の値でそろえて1つの答え（値＝データごと）にする。
pub fn link_answer(p: &Value, ctx: &Ctx) -> Answer {
    let link = &p["link"];
    let sides = list(link, "sides");
    let mut answers: Vec<Answer> = (0..sides.len()).map(|i| answer(&side_query(link, i, p), ctx)).collect();
    if answers.iter().all(Result::is_err) {
        return answers.swap_remove(0);
    }
    let mut x = axis_of(&answers);
    let (cells, extra) = link_cells(link, &answers, &mut x);
    let of = |a: &Answer, k: &str| a.as_ref().ok().and_then(|a| a.get(k).cloned()).unwrap_or(Value::Null);
    let source = |i: usize| py_str_or_empty(&of(&answers[i], "sourceName"));
    let names: Vec<String> = sides
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let title = text(s, "title");
            let base = if title.is_empty() { format!("{}の{}", source(i), measure_name(&s["measure"], &s["source"])) } else { title };
            let role = role_name(&text(s, "role"));
            if role.is_empty() {
                base
            } else {
                format!("{role}：{base}")
            }
        })
        .collect();
    let one = |(i, s): (usize, &Value)| {
        let tail = if s["build"] == "cum" { "（積み上げ）" } else { "" };
        with(&s["measure"], &[("name", json!(format!("{}{tail}", names[i]))), ("role", s["role"].clone()), ("side", json!(i))])
    };
    let mut ms: Value = sides.iter().enumerate().map(one).collect();
    units(&mut ms);
    let minutes = ms.as_array().is_some_and(|l| l.iter().all(|m| m["unit"] == "min")); // 分どうしの差も分
    let other = role_name(if sides.iter().any(|s| s["role"] == "target") { "target" } else { "base" });
    for e in &extra {
        let name = if e == "diff" { format!("差（実績−{other}）") } else { format!("達成率（実績÷{other} %）") };
        let mut m = json!({"agg": "sum", "name": name, "role": e});
        if e == "diff" && minutes {
            m["unit"] = json!("min");
        }
        if let Some(l) = ms.as_array_mut() {
            l.push(m);
        }
    }
    let ok: Vec<&Obj> = answers.iter().filter_map(|a| a.as_ref().ok()).collect();
    let each = |k: &str| ok.iter().map(|a| a.get(k).cloned().unwrap_or_default()).collect::<Vec<_>>();
    // 期間（§9.628）: 合わせるデータがどれも同じ期間ならその期間（画面の添え書きが言える）。違えば言わずに印だけ
    let periods = each("period");
    let period = Some(periods[0].clone()).filter(|x| periods.iter().all(|p| p == x)).unwrap_or_default();
    let why = answers.iter().enumerate().filter_map(|(i, a)| Some(format!("{}: {}", names[i], a.as_ref().err()?.error)));
    let mut note = vec![why.collect::<Vec<_>>().join("　")];
    note.extend(each("note").iter().map(py_str_or_empty));
    let flat = |k: &str| each(k).into_iter().flat_map(|v| v.as_array().cloned().unwrap_or_default()).collect::<Vec<_>>();
    let ignored: BTreeSet<String> = flat("ignoredFilters").iter().map(py_str_or_empty).collect();
    let key_name = |s: &Value| dim_name(&text(&s["key"], "column"), &text(&s["key"], "part"));
    let told = sides.iter().enumerate().map(|(i, s)| {
        let mut o = json!({"role": s["role"], "build": s["build"], "name": names[i], "sourceName": source(i), "keyName": key_name(s)});
        if let Err(f) = &answers[i] {
            o["error"] = json!(f.error);
        }
        o
    });
    let count: i64 = each("count").iter().filter_map(Value::as_i64).sum();
    let head = with(&sides[0]["key"], &[("name", json!(unique(sides.iter().map(key_name))))]);
    let out = json!({
        "table": "", "count": count, "lotsBy": "", "start": "", "bins": [], "stats": {}, "box": "", "boxes": [],
        "dims": {"rows": [head], "cols": []}, "measures": ms, "orders": [x.order], "labels": [x.labels], "cells": cells,
        "truncated": {"rows": false, "cols": false}, "months": [], "month": "",
        "periodMixed": periods.len() > 1 && period.is_null(), "period": period, "ignoredFilters": ignored,
        "equipIgnored": each("equipIgnored").iter().any(truthy), "note": joined(note, " "),
        "sourceName": unique(each("sourceName").iter().map(py_str_or_empty)), "failed": flat("failed"), "now": ctx.stamp(),
        "link": {"sides": told.collect::<Vec<_>>()},
    });
    Ok(out.as_object().cloned().unwrap_or_default())
}

// ---------------------------------------------------------------- 合わせた表・設備の見分け
/// 合わせた表の列のまとまり i → ふつうのパネルと同じ形。表全体の設備の選び・まとめ・条件は、どのまとまりにも効く（条件は足す）。
fn board_query(b: &Value, i: usize) -> Value {
    let g = &b["groups"][i];
    let mut out = data_of(g);
    for (k, v) in [("equips", &g["equips"]), ("equips", &b["equips"]), ("egroup", &b["egroup"])] {
        if truthy(v) {
            out.insert(k.into(), v.clone());
        }
    }
    out.insert("filters".into(), [list(g, "filters"), list(b, "filters")].concat().into());
    counted(out, json!([b["rows"]]), g["cols"].clone(), &g["measure"])
}

/// 設備グループのまとめ方ごとに、names の設備がどのグループに入るか → [{name, groups: [{name, members}]}]。
pub fn equip_tree(names: &[String], groups: &[Value]) -> Vec<Value> {
    let one = |st: &Value| {
        let inside = |g: &Value| json!({"name": g["name"], "members": equip::members_in(g, names)});
        json!({"name": st["name"], "groups": list(st, "groups").iter().map(inside).collect::<Vec<_>>()})
    };
    equip::sets(groups).iter().map(one).collect()
}

/// 合わせた表 → {groups: [列のまとまりごとの答え], equipOrder: 設備の並び, now[, tree]}。
pub fn board_answer(p: &Value, ctx: &Ctx) -> Obj {
    let groups: Vec<Answer> = (0..list(p, "groups").len()).map(|i| answer(&board_query(p, i), ctx)).collect();
    let mut out = Obj::new();
    out.insert("groups".into(), groups.iter().map(told).collect());
    out.insert("equipOrder".into(), json!(ctx.src.equipment_names()));
    out.insert("now".into(), json!(ctx.stamp()));
    if truthy(&p["order"]["tree"]) {
        // 行をグループの見出しの下にまとめる: 表に出る行の名前で、グループの入り方を決める
        let mut keys: Vec<String> = Vec::new();
        for a in groups.iter().flatten() {
            for k in order_at(a, 0).iter().filter(|k| !k.is_empty()).map(|k| label_at(a, 0, k)) {
                if !keys.contains(&k) {
                    keys.push(k);
                }
            }
        }
        let tree = equip_tree(&keys, &ctx.groups).into_iter().find(|s| s["name"] == p["order"]["tree"]);
        out.insert("tree".into(), tree.map_or(json!([]), |s| s["groups"].clone()));
    }
    out
}

/// 実際に出てくる設備 → [{name, from: [どこで見たか], n: 件数}]。設備マスタ → 設備の段が使える元（測定データ・作業予定・データソース）の値。
pub fn equipment_seen(ctx: &Ctx) -> Vec<Value> {
    let mut out: Vec<(String, String, Vec<String>, f64)> = Vec::new();
    let mut add = |name: &str, at: &str, n: f64| {
        let name = crate::pyish::py_strip(name);
        if name.is_empty() {
            return;
        }
        let k = norm(name);
        let i = out.iter().position(|x| x.0 == k).unwrap_or_else(|| {
            out.push((k, name.to_string(), Vec::new(), 0.0));
            out.len() - 1
        });
        if !out[i].2.iter().any(|x| x == at) {
            out[i].2.push(at.to_string());
        }
        out[i].3 += n;
    };
    for n in ctx.src.equipment_names() {
        add(&n, "設備マスタ", 0.0);
    }
    for s in ctx.src.items() {
        let source = text(&s, "key");
        if !truthy(&s["equip"]) && !ctx.src.equip_ok(&source) {
            continue;
        }
        let data = json!({"source": source, "equip": "", "search": "", "period": null, "basis": "work"});
        let q = with(&counted(data_of(&data), json!([equip_dim()]), json!([]), &json!({"agg": "count"})), &[("filters", json!([]))]);
        let Ok(a) = answer(&q, ctx) else { continue };
        let counts: HashMap<String, f64> = cells_of(&a)
            .iter()
            .filter(|c| list(c, "r").len() == 1)
            .map(|c| (text(&json!({"k": c["r"][0]}), "k"), c["v"][0].as_f64().unwrap_or(0.0)))
            .collect();
        for k in order_at(&a, 0).iter().filter(|k| !k.is_empty()) {
            add(&label_at(&a, 0, k), &text(&s, "name"), counts.get(k).copied().unwrap_or(0.0));
        }
    }
    out.into_iter().map(|(_, name, from, n)| json!({"name": name, "from": from, "n": num_json(Some(n))})).collect()
}

// ---------------------------------------------------------------- 組む所の札
/// パネルを組む所の左のカラムの札: 列ごとの手がかり（種類の数・数・日付）と、特別な段（設備・設備グループ・作業日・直）。
pub fn fields_answer(source: &str, equips: &[String], calc: &Value, src: &dyn Sources) -> Result<Value, Fail> {
    let mut found = src.parts(source, equips, "work")?;
    let (mut merged, mut table): (Vec<Value>, String) = (Vec::new(), String::new());
    for x in found.parts.iter().take(FIELD_PARTS) {
        let d = match fields(x, calc) {
            Ok(d) => d,
            Err(e) => {
                found.failed.push(json!({"name": x.name, "error": e.text(), "kind": "error"}));
                continue;
            }
        };
        if table.is_empty() {
            table = text(&d, "table");
        }
        for f in list(&d, "fields") {
            match merged.iter_mut().find(|m| m["column"] == f["column"]) {
                Some(m) => merge_field(m, f),
                None => merged.push(f.clone()),
            }
        }
    }
    Ok(json!({"fields": merged, "special": special(&found.parts), "table": table, "sourceName": found.name, "failed": found.failed}))
}

fn merge_field(m: &mut Value, f: &Value) {
    let both = |k: &str| truthy(&m[k]) && truthy(&f[k]);
    let any = |k: &str| truthy(&m[k]) || truthy(&f[k]);
    let (many, numeric, date) = (any("many"), both("numeric"), any("date"));
    let kinds = m["kinds"].as_i64().max(f["kinds"].as_i64());
    m["kinds"] = json!(kinds);
    m["many"] = json!(many);
    m["numeric"] = json!(numeric);
    m["date"] = json!(date);
    if !truthy(&f["error"]) {
        m.as_object_mut().and_then(|o| o.remove("error"));
    }
}

fn special(parts: &[Part]) -> Vec<Value> {
    let mut out = Vec::new();
    let Some(first) = parts.first() else { return out };
    if let Some(e) = first.equip.as_ref().filter(|_| parts.iter().all(|x| x.equip.is_some())) {
        let hint = match e.column() {
            "" => "設備ごとの表・ファイル".to_string(),
            c => format!("「{c}」の値から見分けた設備"),
        };
        out.push(json!({"column": EQUIP, "name": "設備", "hint": hint}));
        out.push(json!({"column": EGROUP, "name": "設備グループ", "hint": "設備が入るグループ（マスタ管理の「設備グループ」のまとめ方）"}));
    }
    if let Some(w) = &first.work {
        let start = if w.start.is_empty() { "作業開始" } else { &w.start };
        out.push(json!({"column": WORKDAY, "name": "作業日", "hint": format!("「{start}」の日（現場歴／太陽暦）"), "date": true}));
        out.push(json!({"column": SHIFT, "name": "直", "hint": format!("「{start}」の時刻が入る直（マスタ管理の勤務体系）")}));
    }
    out
}
