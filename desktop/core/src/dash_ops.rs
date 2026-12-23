//! 稼働（ガント）・いまの作業・ABC 分析のパネルの答え（§9.628・§9.630・§9.797）。作業の読み方は `dash_work.rs`、ABC の数え方は `dash_abc.rs`。
//!
//! - gantt … {kind, equips: [{name, ops, windows, shiftMin, busyMin, outsideMin, rate, byShift, noEnd, count…}], range, total}
//! - now … 設備ごとの、いま動いている行と予定完了・次の予定（元は作業予定だけ）
//! - abc … {kind, equips: [{name, items, total, base, conv, lots}], all: 全設備を合わせた答え}。期間が無ければ全期間
//!
//! 同じ組み・同じ写し・同じ「今日」なら前の答え（`dash_answer`と同じ控え）。

use crate::dash_abc::{abc, apply_ref, cls_list, lead_ops, Rule, KEY_SEP};
use crate::dash_answer::{files_key, invalid, key_text, names_of, remember, sort_by_hand, strs, text, Answer, Ctx};
use crate::dash_keys::{period_name, stamp_of, Clock, Stop};
use crate::dash_layout::{abc_lims, Obj};
use crate::dash_pivot::{date_of, open, open_table, rows_of, Part};
use crate::dash_sources::PLAN;
use crate::dash_work::{dt, plus_minutes, read_ops, reasons, shift_windows, utilization, work_days, Op, Read, Want};
use crate::filter_sql::{qi, search_filter_where};
use crate::load_factor::round_to;
use crate::pyish::{py_str, py_str_or_empty, truthy};
use chrono::{Duration, NaiveDate, NaiveDateTime};
use serde_json::{json, Map, Value};
use std::sync::Arc;

/// 1台のガントに出す作業の数（答えの大きさ）。超えた分は数には入れ、棒は出さない（truncated）
const MAX_OPS: usize = 1500;
/// ガントの期間の上限（作業日）
const MAX_DAYS: i64 = 62;
/// リードタイムで期間の前後に読む日数（期間をまたぐロットの最初の作業開始・期間の後の作業を知る）
const LEAD_AROUND_DAYS: i64 = 62;

const KIND: &str = "種類";
const STATE: &str = "状態";
const NAME: &str = "作業名";
const PLAN_START: &str = "予定開始";
const PLAN_END: &str = "予定終了";
const START: &str = "作業開始";
const END: &str = "作業終了";
const LATE: &str = "遅れ（分）";
const ELAPSED: &str = "経過（分）";
const ESTIMATE: &str = "見積（分）";
const FROM: &str = "実績の出どころ";
const NOW_COLUMNS: [&str; 9] = [KIND, STATE, NAME, PLAN_START, PLAN_END, START, LATE, ELAPSED, ESTIMATE];
const RUNNING: &str = "着手";
const WAITING: &str = "予定";

/// 稼働・いまの作業・ABC 分析のパネルの答え。
pub fn ops_answer(p: &Value, ctx: &Ctx) -> Answer {
    let found = ctx.src.parts(&text(p, "source"), &strs(p, "equips"), &text(p, "basis"))?;
    let (o, visual, stamp) = (&p["ops"], text(p, "visual"), ctx.stamp());
    let period = match visual.as_str() {
        "now" => Value::Null,
        "gantt" if !truthy(&p["period"]) => json!({"column": "@workday", "kind": "yesterday", "n": 1}),
        _ => p["period"].clone(),
    };
    // 「いま」で変わる物の刻み: いまの作業は1分・ガントは1時間
    let step = [("now", 16), ("gantt", 13)].iter().find(|x| x.0 == visual).map_or("", |x| &stamp[..x.1]);
    let key = json!(["ops", p, period, files_key(&found.parts, &stamp), ctx.now.date().to_string(), step, names_of(&found.failed)]);
    let mut parts = found.parts;
    sort_by_hand(&mut parts, |x| x.name.clone(), &strs(p, "eorder"));
    let hit = remember(key_text(key), || match visual.as_str() {
        "now" => now_count(p, &parts, ctx.now),
        "abc" => abc_count(p, &parts, &period, ctx.now),
        _ => gantt_count(p, &parts, &period, ctx.now),
    })?;
    let (mut out, mut failed, mut name) = ((*hit).clone(), found.failed, found.name);
    failed.extend(out.get("skipped").and_then(Value::as_array).into_iter().flatten().cloned());
    if visual == "gantt" && plan_layer(p, o) {
        // 予定は作業予定・実績の棒は行の実績（測定データ・手入力・取り込み…）。どこから来た時刻かを推測させない
        let from = froms(out.get("equips").unwrap_or(&Value::Null));
        if !from.is_empty() {
            name = format!("{name}（実績: {}）", from.join("・"));
        }
    }
    out.insert("failed".into(), json!(failed));
    out.insert("sourceName".into(), json!(name));
    out.insert("now".into(), json!(stamp));
    Ok(out)
}

/// 実績の出どころ（全設備を足して多い順）。
fn froms(equips: &Value) -> Vec<String> {
    let mut by: Vec<(String, i64)> = Vec::new();
    for (k, n) in equips.as_array().into_iter().flatten().filter_map(|e| e["from"].as_object()).flatten() {
        let n = n.as_i64().unwrap_or(0);
        match by.iter_mut().find(|x| x.0 == *k) {
            Some(x) => x.1 += n,
            None => by.push((k.clone(), n)),
        }
    }
    by.sort_by_key(|x| -x.1);
    by.into_iter().map(|x| x.0).collect()
}

/// 答えの頭。期間はほかのパネルと同じ形（名前と日の範囲）。
fn head(p: &Value, period: &Value, seen: Seen, equips: Vec<Value>) -> Obj {
    let range = seen.range.as_ref();
    let mut per = period.clone();
    if let Some(o) = per.as_object_mut() {
        o.insert("name".into(), json!(period_name(period["kind"].as_str().unwrap_or(""))));
        o.insert("ranges".into(), range.iter().map(|(a, b)| json!({"from": a, "to": b})).collect());
    }
    let mut out = Obj::new();
    for (k, v) in [
        ("kind", p["visual"].clone()),
        ("equips", json!(equips)),
        ("skipped", json!(seen.skipped)),
        ("range", json!(range.map(|(a, b)| [a, b]))),
        ("startColumn", json!(seen.start)),
        ("endColumn", json!(seen.end)),
        ("period", if truthy(period) { per } else { Value::Null }),
        ("basis", p["basis"].clone()),
    ] {
        out.insert(k.into(), v);
    }
    out
}

/// 設備を順に読むあいだに分かったこと（最初に読めた設備の列の名前と範囲・読めなかった設備）。
#[derive(Default)]
struct Seen {
    start: String,
    end: String,
    range: Option<(String, String)>,
    skipped: Vec<Value>,
}

impl Seen {
    fn read(&mut self, r: &Read) {
        if self.start.is_empty() {
            self.start = r.start.clone();
        }
        if self.end.is_empty() {
            self.end = r.end.clone();
        }
        if self.range.is_none() {
            self.range = r.range.clone();
        }
    }

    fn skip(&mut self, name: &str, why: &Stop) {
        self.skipped.push(json!({"name": name, "error": why.text()}));
    }

    fn nobody(&self) -> Answer {
        let why: String = self.skipped.iter().take(3).map(|x| format!(" {}: {}", text(x, "name"), text(x, "error"))).collect();
        Err(invalid(format!("数えられる設備がありません。{why}")))
    }
}

fn want(p: &Value, period: &Value) -> Want {
    Want {
        search: p["search"].clone(),
        filters: p["filters"].clone(),
        calc: p["calc"].clone(),
        period: period.clone(),
        ..Default::default()
    }
}

/// 条件を1つ足した並び。
fn more(filters: &Value, column: &str, op: &str, value: &str) -> Value {
    let mut out = filters.as_array().cloned().unwrap_or_default();
    out.push(json!({"column": column, "op": op, "value": value}));
    json!(out)
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().filter(|c| !c.is_empty()).map(|c| c.to_string()).collect()
}

// ---------------------------------------------------------------- いまの作業（§9.630 ④）
fn now_count(p: &Value, parts: &[Part], now: NaiveDateTime) -> Answer {
    if p["source"] != PLAN {
        return Err(invalid("「いまの作業」は作業予定から数えます（データを「作業予定」にしてください）。"));
    }
    let one = |x: &Part| {
        let mut o = Map::from_iter([("name".to_string(), json!(x.name))]);
        o.extend(now_one(p, x, now).0);
        Value::Object(o)
    };
    let equips: Vec<Value> = parts.iter().map(one).collect();
    let running = equips.iter().filter(|e| truthy(&e["cur"])).count();
    Ok(Map::from_iter([("kind".into(), json!("now")), ("running".into(), json!(running)), ("equips".into(), json!(equips))]))
}

/// 予定完了の時刻: 作業中の行は 作業開始＋見積（予定の計算では、作業中の予定終了はいつも「いま」なので）。ほかは予定終了。
fn due_of(x: &Value) -> String {
    if x[STATE] == RUNNING {
        if let (Some(t), Some(m)) = (dt(&text(x, START)), x[ESTIMATE].as_f64()) {
            return stamp_of(plus_minutes(t, m));
        }
    }
    text(x, PLAN_END)
}

/// 作業中の行の後ろの予定をずらす量: 予定完了がいまより先なら、その分だけ後ろへ見せる（作業スケジュールの計算そのものは変えない）。
/// 設備停止は計算が既に見積の終わりから並べる。
fn push_of(x: &Value, now: NaiveDateTime) -> Duration {
    let due = dt(&due_of(x)).filter(|_| x[KIND] != "設備停止");
    due.map_or(Duration::zero(), |t| (t - now).max(Duration::zero()))
}

/// いまより後に始まる予定か（いまより前に始まった・作業中の行は動かさない）。
fn ahead(t: NaiveDateTime, now: NaiveDateTime) -> bool {
    t >= now - Duration::minutes(1)
}

/// 1台のいまの作業（作業中のロットか設備停止・予定完了・次の予定）と、後ろの予定をずらす量。読めない設備は理由つき。
fn now_one(p: &Value, part: &Part, now: NaiveDateTime) -> (Obj, Duration) {
    let items = match plan_rows(p, part, now) {
        Ok(x) => x,
        Err(e) => {
            return (
                Map::from_iter([("error".into(), json!(e.text())), ("cur".into(), Value::Null), ("next".into(), Value::Null)]),
                Duration::zero(),
            )
        }
    };
    let one = |x: &Value| {
        let start = if truthy(&x[START]) { &x[START] } else { &x[PLAN_START] };
        json!({"kind": text(x, KIND), "name": text(x, NAME), "start": py_str_or_empty(start), "end": due_of(x),
               "late": if truthy(&x[LATE]) { x[LATE].clone() } else { json!(0) }, "elapsed": x[ELAPSED], "estimate": x[ESTIMATE]})
    };
    let state = |s: &'static str| items.iter().filter(move |x| x[STATE] == s);
    let mut cur: Vec<&Value> = state(RUNNING).collect();
    cur.sort_by_key(|x| std::cmp::Reverse(text(x, START)));
    let shift = cur.first().map_or(Duration::zero(), |x| push_of(x, now));
    let mut next = state(WAITING).filter(|x| truthy(&x[PLAN_START])).min_by_key(|x| text(x, PLAN_START)).map(one);
    if let Some(n) = next.as_mut().filter(|_| !shift.is_zero()) {
        if let Some(t) = dt(&text(n, "start")).filter(|t| ahead(*t, now)) {
            n["start"] = json!(stamp_of(t + shift));
        }
    }
    let out = [
        ("cur", json!(cur.first().map(|x| one(x)))),
        ("next", json!(next)),
        ("more", json!(cur.len().saturating_sub(1))),
        ("left", json!(state(WAITING).count())),
        ("rows", json!(items.len())), // 予定の行の数（0＝予定が無い・ある＝残りが無い）
        ("shift", json!(round_to(shift.num_milliseconds() as f64 / 60_000.0, 1))),
    ];
    (out.into_iter().map(|(k, v)| (k.to_string(), v)).collect(), shift)
}

fn plan_rows(p: &Value, part: &Part, now: NaiveDateTime) -> Result<Vec<Value>, Stop> {
    let c = open(&part.path)?;
    let o = open_table(&c, part, &Value::Null)?;
    let miss: Vec<&str> = NOW_COLUMNS.into_iter().filter(|x| !o.raw.iter().any(|c| c == x)).collect();
    if !miss.is_empty() {
        return crate::dash_keys::invalid(format!("作業予定に列「{}」がありません。", miss.join("」「")));
    }
    let (parts, params) = search_filter_where(&o.raw, &p["search"], &p["filters"], date_of(now), &o.calc.exprs);
    let filter = if parts.is_empty() { String::new() } else { format!(" WHERE {}", parts.join(" AND ")) };
    let cols: Vec<String> = NOW_COLUMNS.iter().map(|c| qi(c)).collect();
    let rows = rows_of(&c, &format!("SELECT {} FROM {}{filter}", cols.join(", "), qi(&o.table)), &params)?;
    let named = |r: Vec<Value>| Value::Object(NOW_COLUMNS.iter().map(|c| c.to_string()).zip(r).collect());
    Ok(rows.into_iter().map(named).collect())
}

// ---------------------------------------------------------------- ガントチャート
/// 予定と実績を重ねるガントか（§9.630 ②）。作業予定の元のときだけ（ほかの元は予定の時刻を持たない）。
fn plan_layer(p: &Value, o: &Value) -> bool {
    truthy(&o["plan"]) && p["source"] == PLAN
}

fn gantt_count(p: &Value, parts: &[Part], period: &Value, now: NaiveDateTime) -> Answer {
    let (mut equips, mut seen) = (Vec::new(), Seen::default());
    for part in parts {
        match gantt_one(p, part, period, now) {
            Ok((r, g)) => {
                if r.range.as_ref().is_some_and(|(a, b)| days_between(a, b) > MAX_DAYS) {
                    return Err(invalid(format!("ガントチャートの期間は {MAX_DAYS} 日までです（期間を短くしてください）。")));
                }
                seen.read(&r);
                equips.push(Value::Object(g));
            }
            Err(e) => {
                // 読めない設備も行に出す（理由をガントの行・知らせに）
                seen.skip(&part.name, &e);
                equips.push(
                    json!({"name": part.name, "error": e.text(), "ops": [], "windows": [], "view": null, "rate": null, "shiftMin": 0,
                                   "busyMin": 0, "outsideMin": 0, "byShift": [], "noEnd": 0, "why": {}, "count": 0, "carry": 0,
                                   "truncated": false, "pattern": ""}),
                );
            }
        }
    }
    if equips.iter().all(|e| truthy(&e["error"])) {
        return seen.nobody();
    }
    let sum = |k: &str| equips.iter().filter_map(|e| e[k].as_f64()).sum::<f64>();
    let (shift, busy, no_end) = (sum("shiftMin"), sum("busyMin"), sum("noEnd") as i64);
    let bare: Vec<&Value> = equips.iter().filter(|e| !truthy(&e["pattern"]) && !truthy(&e["error"])).map(|e| &e["name"]).collect();
    let total = json!({"shiftMin": round_to(shift, 2), "busyMin": round_to(busy, 2), "noPattern": bare, "noEnd": no_end,
                       "rate": if shift > 0.0 { json!(round_to(busy / shift, 4)) } else { Value::Null }});
    let mut out = head(p, period, seen, equips);
    out.insert("total".into(), total);
    Ok(out)
}

fn days_between(a: &str, b: &str) -> i64 {
    let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok();
    d(a).zip(d(b)).map_or(0, |(a, b)| (b - a).num_days() + 1)
}

/// 棒の字（値が無ければ空）。
fn word(o: &Op, col: &str) -> String {
    Some(o.val(col)).filter(|v| !v.is_null()).map(py_str).filter(|s| s != "None").unwrap_or_default()
}

/// 1台のガント: 棒 [[始め, 終わり, 字, 色の値, 本数, 印]]（印: c＝期間より前から続く・r＝いま動いている）・勤務時間・作業日の区切り・稼働率。
fn gantt_one(p: &Value, part: &Part, period: &Value, now: NaiveDateTime) -> Result<(Read, Obj), Stop> {
    let o = &p["ops"];
    let (layered, mut label, color) = (plan_layer(p, o), text(o, "label"), text(o, "color"));
    if label.is_empty() && layered {
        label = NAME.into();
    }
    let mut w = want(p, period);
    w.reach = true;
    w.cols = names(&[&label, &color, if layered { FROM } else { "" }]);
    if layered {
        // 実績の棒は作業開始のある行だけ（予定のままの行を「区間が分からない作業」に数えない）
        (w.filters, w.start, w.end) = (more(&p["filters"], START, "not_empty", ""), START.into(), END.into());
    } else {
        (w.start, w.end) = (text(o, "start"), text(o, "end"));
    }
    let r = read_ops(part, &w, now)?;
    let (clock, basis) = part.work.as_ref().map_or_else(|| (Arc::<Clock>::default(), "work"), |x| (x.clock.clone(), x.basis.as_str()));
    let (windows, days) = match &r.range {
        Some((a, b)) => (shift_windows(&clock, a, b, basis)?, work_days(&clock, a, b, basis)?),
        None => Default::default(),
    };
    let view = days.first().zip(days.last()).map(|(a, b)| (a.0, b.1));
    let label = if label.is_empty() { r.lot.clone() } else { label };
    let shown = |o: &&Op| o.end.is_some() && view.is_none_or(|(lo, hi)| o.end > Some(lo) && o.start < Some(hi));
    let bar = |o: &Op| {
        let mark = if o.running { "r" } else { ["", "c"][usize::from(o.carry)] };
        json!([stamp(o.start), stamp(o.end), word(o, &label), py_str_or_empty(o.val(&color)), o.n, mark])
    };
    let mine = || r.ops.iter().filter(|o| !o.carry);
    let st = |t: &NaiveDateTime| stamp_of(*t);
    let mut g = Map::from_iter([("name".to_string(), json!(part.name))]);
    g.extend(utilization(&r.ops, &windows, view));
    for (k, v) in [
        ("ops", r.ops.iter().filter(shown).take(MAX_OPS).map(bar).collect()),
        ("windows", windows.iter().map(|(a, b, s, d)| json!([st(a), st(b), s, d])).collect()),
        ("view", view.map_or(Value::Null, |(a, b)| json!([st(&a), st(&b)]))),
        ("days", days.iter().map(|(a, b, d)| json!([st(a), st(b), d])).collect()),
        ("noEnd", json!(mine().filter(|o| o.end.is_none()).count())),
        ("why", reasons(mine())),
        ("count", json!(mine().count())),
        ("carry", json!(r.ops.iter().filter(|o| o.carry).count())),
        ("truncated", json!(r.ops.iter().filter(|o| o.end.is_some()).count() > MAX_OPS)),
        ("pattern", json!(if clock.segments.is_empty() { "" } else { "勤務体系" })),
    ] {
        g.insert(k.into(), v);
    }
    if layered {
        let (now_is, shift) = now_one(p, part, now);
        g.insert("plans".into(), json!(plan_bars(p, part, period, now, &label, view, shift)?));
        g.insert("from".into(), from_counts(&r));
        if o["nowRow"] != false {
            g.insert("now".into(), Value::Object(now_is)); // いまの作業を行の名前の下に（「いまの作業」のパネルと同じ答え）
        }
    }
    Ok((r, g))
}

fn stamp(t: Option<NaiveDateTime>) -> String {
    t.map(stamp_of).unwrap_or_default()
}

/// まだ終わっていない行（予定・作業中）の予定の棒 [[始め, 終わり, 字, 状態, 遅れ（分）]]（見る範囲に掛かる物だけ）。
/// 稼働率・本数には入れない（予定は稼働していない）。
fn plan_bars(
    p: &Value,
    part: &Part,
    period: &Value,
    now: NaiveDateTime,
    label: &str,
    view: Option<(NaiveDateTime, NaiveDateTime)>,
    shift: Duration,
) -> Result<Vec<Value>, Stop> {
    let mut w = want(p, period);
    w.reach = true;
    w.filters = more(&p["filters"], STATE, "neq", "完了");
    (w.start, w.end) = (PLAN_START.into(), PLAN_END.into());
    w.cols = names(&[label, STATE, LATE, ESTIMATE]);
    let mut out = Vec::new();
    for x in &read_ops(part, &w, now)?.ops {
        let (Some(mut start), Some(mut end)) = (x.start, x.end) else { continue };
        if x.running || view.is_some_and(|(lo, hi)| end <= lo || start >= hi) {
            continue;
        }
        match x.val(ESTIMATE).as_f64().filter(|_| x.val(STATE) == RUNNING) {
            Some(m) => end = plus_minutes(start, m), // 作業中の予定は 始まり＋見積（予定終了は「いま」なので）
            None if ahead(start, now) => (start, end) = (start + shift, end + shift), // 作業中の作業の予定完了の後ろへ
            None => {}
        }
        if view.is_some_and(|(_, hi)| start >= hi) {
            continue;
        }
        let late = Some(x.val(LATE)).filter(|v| truthy(v)).cloned().unwrap_or(json!(0));
        out.push(json!([stamp_of(start), stamp_of(end), py_str_or_empty(x.val(label)), py_str_or_empty(x.val(STATE)), late]));
        if out.len() >= MAX_OPS {
            break;
        }
    }
    Ok(out)
}

/// 実績の棒の出どころごとの本数（凡例と説明に）。
fn from_counts(r: &Read) -> Value {
    let mut by = Obj::new();
    for x in r.ops.iter().filter(|x| x.end.is_some()) {
        let k = Some(py_str_or_empty(x.val(FROM))).filter(|s| !s.is_empty()).unwrap_or_else(|| "測定データ".into());
        let n = by.get(&k).and_then(Value::as_i64).unwrap_or(0);
        by.insert(k, json!(n + 1));
    }
    Value::Object(by)
}

// ---------------------------------------------------------------- ABC 分析と換算係数
fn rule_of(o: &Value) -> Rule {
    let or = |k: &str, d: &str| Some(text(o, k)).filter(|s| !s.is_empty()).unwrap_or_else(|| d.into());
    let none = Obj::new();
    Rule {
        cls: cls_list(&o["cls"]),
        qty: or("qty", "lots"),
        base: or("base", "avg"),
        limits: abc_lims(o.as_object().unwrap_or(&none)),
        each: o["rankBy"] == "each",
    }
}

/// 1つの期間で数える → (設備ごとの答え, 全設備の答え, 読んで分かったこと)。
fn abc_pass(
    p: &Value,
    parts: &[Part],
    rule: &Rule,
    period: &Value,
    now: NaiveDateTime,
) -> Result<(Vec<Value>, Value, Seen), crate::dash_sources::Fail> {
    let o = &p["ops"];
    let lead = o["span"] == "lead";
    let mut w = want(p, period);
    (w.start, w.end) = (text(o, "start"), text(o, "end"));
    w.cols = rule.cls.iter().chain(rule.on_column().then_some(&rule.qty)).cloned().collect();
    w.lots = lead;
    w.around = if lead && truthy(period) { LEAD_AROUND_DAYS } else { 0 };
    let (mut reads, mut seen, mut equips) = (Vec::new(), Seen::default(), Vec::new());
    for part in parts {
        match read_ops(part, &w, now) {
            Ok(r) => {
                seen.read(&r);
                let mine: Vec<&Op> = inside(&r).collect();
                let mut e = abc(&mine, rule);
                e["name"] = json!(part.name);
                equips.push(e);
                reads.push(r);
            }
            Err(e) => seen.skip(&part.name, &e), // 読めない設備は飛ばし、理由を知らせに出す
        }
    }
    if equips.is_empty() {
        return seen.nobody().map(|_| Default::default());
    }
    if lead && reads.iter().all(|r| r.lot.is_empty()) {
        return Err(invalid("ロット番号の列が無いので、リードタイム（同じロットの最初の作業開始〜最後の作業終了）を出せません。"));
    }
    let made = if lead { lead_ops(&reads) } else { Vec::new() };
    let every: Vec<&Op> = if lead { made.iter().collect() } else { reads.iter().flat_map(inside).collect() };
    Ok((equips, abc(&every, rule), seen))
}

/// 設備ごとの答えは、期間の中の作業だけ。
fn inside(r: &Read) -> impl Iterator<Item = &Op> {
    r.ops.iter().filter(|x| !x.carry && !x.after)
}

/// 基準の期間（ops.refPeriod。地点 A）があれば、その期間の換算係数で、いまの期間（地点 B）の本数を換算する。
fn abc_count(p: &Value, parts: &[Part], period: &Value, now: NaiveDateTime) -> Answer {
    let (o, rule) = (&p["ops"], rule_of(&p["ops"]));
    let (mut equips, mut every, seen) = abc_pass(p, parts, &rule, period, now)?;
    if truthy(&o["refPeriod"]) {
        let (base, all, at) = abc_pass(p, parts, &rule, &o["refPeriod"], now).map_err(|mut f| {
            f.error = format!("基準の期間（地点 A）: {}", f.error);
            f
        })?;
        for e in &mut equips {
            let b = base.iter().find(|b| b["name"] == e["name"]).cloned().unwrap_or_default();
            apply_ref(e, &b, at.range.as_ref());
        }
        apply_ref(&mut every, &all, at.range.as_ref());
    }
    let mut out = head(p, period, seen, equips);
    out.insert("all".into(), every);
    out.insert("span".into(), json!(if o["span"] == "lead" { "lead" } else { "sum" }));
    out.insert("cls".into(), json!(rule.cls.join(KEY_SEP)));
    out.insert("clsList".into(), json!(rule.cls));
    out.insert("qty".into(), json!(rule.qty));
    Ok(out)
}
