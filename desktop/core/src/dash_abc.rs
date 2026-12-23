//! 品種ごとの ABC 分析と換算係数（§9.628・§9.797）。作業（`dash_work::Op`）の並びから数える。
//!
//! - 品種 … 選んだ列の値か、いくつかの列の値の組み合わせ（用途 × 丈数 × 条数 など）
//! - ABC … 品種を量（本数・占有時間・数の列の合計）の大きい順に並べ、累積構成比の線で段に分ける。いちばん大きい品種は、それだけで線を超えても A
//! - 占有時間 … 本数 × 平均作業時間（区間の分からない作業も、その品種の平均で見積もる）
//! - 換算係数 … 1本あたりの平均作業時間 ÷ 基準の作業時間。換算本数 ＝ 本数 × 係数（計 × 基準 ＝ 占有時間の計）
//! - リードタイム … 同じロットの、全設備の作業開始のいちばん早い時刻〜作業終了のいちばん遅い時刻。1本＝1ロット

use crate::dash_aggregate::num_json;
use crate::dash_work::{number, reasons, sort_by_start, Op, Read};
use crate::load_factor::round_to;
use crate::pyish::{py_str, py_str_or_empty, py_strip};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// 品種を複数の列の組み合わせで分けるときの鍵の区切り
pub const KEY_SEP: &str = "／";
const MAX_CLS: usize = 4;

/// 数え方。
pub struct Rule {
    /// 品種の列
    pub cls: Vec<String>,
    /// 量: lots（本数）・time（占有時間）・数の列の名前
    pub qty: String,
    /// 換算の基準: avg（全作業の平均）・top（いちばん多い品種）・品種の値
    pub base: String,
    /// 累積構成比の線（昇順）
    pub limits: Vec<f64>,
    /// 品種ごとに1段（A, B, C, …）
    pub each: bool,
}

impl Rule {
    /// 量が数の列か（本数・作業時間でない）。
    pub fn on_column(&self) -> bool {
        self.qty != "lots" && self.qty != "time"
    }
}

/// 品種の列（字か列の並び）→ 列の並び（空は除く・同じ列は1つ・4つまで）。
pub fn cls_list(v: &Value) -> Vec<String> {
    let one = std::slice::from_ref(v);
    let mut out: Vec<String> = Vec::new();
    for x in v.as_array().map_or(one, Vec::as_slice) {
        let x = py_strip(&py_str_or_empty(x)).to_string();
        if !x.is_empty() && !out.contains(&x) && out.len() < MAX_CLS {
            out.push(x);
        }
    }
    out
}

/// 段の番号（0から）→ 段の名前 A, B, …, Z, AA, AB, …（Excel の列の名前と同じ数え方）。
fn rank_name(i: usize) -> String {
    let (mut out, mut i) = (Vec::new(), i + 1);
    while i > 0 {
        out.push((b'A' + ((i - 1) % 26) as u8) as char);
        i = (i - 1) / 26;
    }
    out.iter().rev().collect()
}

/// 1つの品種。
#[derive(Default)]
struct Kind {
    key: String,
    parts: Vec<String>,
    lots: i64,
    timed: i64,
    minutes: f64,
    sum: f64,
    qty: f64,
}

impl Kind {
    /// 1本の平均作業時間
    fn avg(&self) -> Option<f64> {
        (self.timed > 0).then(|| self.minutes / self.timed as f64)
    }

    /// 占有時間
    fn occ(&self) -> Option<f64> {
        self.avg().map(|a| self.lots as f64 * a)
    }
}

fn kinds(ops: &[&Op], r: &Rule) -> Vec<Kind> {
    let (mut out, mut at) = (Vec::<Kind>::new(), HashMap::<String, usize>::new());
    for o in ops {
        let word = |c: &String| Some(o.val(c)).filter(|v| !v.is_null()).map(|v| py_strip(&py_str(v)).to_string()).unwrap_or_default();
        let mut parts: Vec<String> = r.cls.iter().map(word).collect();
        if parts.is_empty() {
            parts.push(String::new());
        }
        let key = parts.join(KEY_SEP);
        let i = *at.entry(key.clone()).or_insert_with(|| {
            out.push(Kind { key, parts, ..Default::default() });
            out.len() - 1
        });
        let x = &mut out[i];
        x.lots += 1;
        if let Some(m) = o.minutes() {
            x.timed += 1;
            x.minutes += m;
        }
        if r.on_column() {
            x.sum += o.num(&r.qty);
        }
    }
    for x in &mut out {
        x.qty = match r.qty.as_str() {
            "lots" => x.lots as f64,
            "time" => x.occ().unwrap_or(0.0),
            _ => x.sum,
        };
    }
    out.sort_by(|a, b| b.qty.total_cmp(&a.qty).then_with(|| a.key.cmp(&b.key)));
    out
}

/// 換算の基準（1本の作業時間・名前）。
fn base_of(items: &[Kind], base: &str) -> (Option<f64>, String) {
    let timed = || items.iter().filter(|x| x.timed > 0);
    match base {
        "avg" => {
            let n: i64 = timed().map(|x| x.timed).sum();
            ((n > 0).then(|| timed().map(|x| x.minutes).sum::<f64>() / n as f64), "全作業の平均".into())
        }
        "top" => match timed().reduce(|a, b| if b.lots > a.lots { b } else { a }) {
            Some(x) => (x.avg(), format!("いちばん多い品種「{}」", if x.key.is_empty() { "（空欄）" } else { &x.key })),
            None => (None, String::new()),
        },
        _ => match timed().find(|x| x.key == base) {
            Some(x) => (x.avg(), format!("品種「{base}」")),
            None => (None, format!("品種「{base}」（作業がありません）")),
        },
    }
}

fn percent(x: f64, total: f64) -> f64 {
    if total == 0.0 {
        0.0
    } else {
        round_to(x / total * 100.0, 4)
    }
}

/// 作業の並び → 品種ごとの {key, parts, lots, timed, minutes, avg, occ, qty, share, cum, rank, ri, factor, conv, …}（量の大きい順）と計。
/// noEnd・why … 作業時間の分からない本数と理由（換算係数に入らない作業。黙って捨てない）。
pub fn abc(ops: &[&Op], r: &Rule) -> Value {
    let items = kinds(ops, r);
    let total: f64 = items.iter().map(|x| x.qty).sum();
    let lots: i64 = items.iter().map(|x| x.lots).sum();
    let occ: f64 = items.iter().filter_map(Kind::occ).sum();
    let mut lims = r.limits.clone();
    lims.sort_by(f64::total_cmp);
    let (base, base_name) = base_of(&items, &r.base);
    let (mut run, mut conv_all, mut out) = (0.0, 0.0, Vec::new());
    for (i, x) in items.iter().enumerate() {
        run += x.qty;
        let cum = percent(run, total);
        let ri = match (r.each, i) {
            (true, _) => i,
            (_, 0) => 0,
            _ => lims.iter().position(|l| cum <= l + 1e-9).unwrap_or(lims.len()),
        };
        let factor = base.filter(|b| *b != 0.0).and_then(|b| Some(round_to(x.avg()? / b, 4)));
        let conv = factor.map(|f| round_to(x.lots as f64 * f, 4));
        conv_all += conv.unwrap_or(0.0);
        let r2 = |v: Option<f64>| num_json(v.map(|v| round_to(v, 2)));
        out.push(json!({
            "key": x.key, "parts": x.parts, "lots": x.lots, "timed": x.timed, "minutes": round_to(x.minutes, 2), "avg": r2(x.avg()),
            "occ": r2(x.occ()), "qty": num_json(Some(x.qty)), "share": percent(x.qty, total), "cum": cum, "ri": ri, "rank": rank_name(ri),
            "lotShare": percent(x.lots as f64, lots as f64), "occShare": percent(x.occ().unwrap_or(0.0), occ),
            "factor": num_json(factor), "conv": num_json(conv),
        }));
    }
    let n = if r.each { out.len() } else { lims.len() + 1 };
    json!({"items": out, "total": num_json(Some(total)), "base": {"minutes": num_json(base.filter(|b| *b != 0.0).map(|b| round_to(b, 2))), "name": base_name},
           "conv": round_to(conv_all, 4), "lots": lots, "occ": round_to(occ, 2), "noEnd": ops.iter().filter(|o| o.minutes().is_none()).count(),
           "why": reasons(ops.iter().copied()), "cls": r.cls, "ranks": {"each": r.each, "lims": if r.each { Vec::new() } else { lims }, "count": n}})
}

/// 設備ごとの作業（ロットごとの値を持つ）→ ロットごとの作業1本の並び。
/// いちばん後に始まった作業の作業終了が分からなければ、区間を持たない。品種・数の列の値は、いちばん早い作業の行の値（同じロットを
/// 設備ごとに足さない）。最後の工程が期間に入るロットだけ（その期間にできあがったロット）を数える。
pub fn lead_ops(reads: &[Read]) -> Vec<Op> {
    type Step<'a> = (&'a Op, &'a Vec<Value>);
    let (mut by, mut at) = (Vec::<Vec<Step>>::new(), HashMap::<&str, usize>::new());
    for o in reads.iter().flat_map(|r| &r.ops) {
        for (lot, vals) in &o.lots {
            let i = *at.entry(lot).or_insert_with(|| {
                by.push(Vec::new());
                by.len() - 1
            });
            by[i].push((o, vals));
        }
    }
    let one = |(o, vals): Step, why: &'static str| Op {
        n: 1,
        cols: Arc::clone(&o.cols),
        nums: vals.iter().map(number).collect(),
        vals: vals.clone(),
        why,
        ..Default::default()
    };
    let outside = |o: &Op| o.carry || o.after;
    let mut out = Vec::new();
    for steps in by {
        let mut timed: Vec<Step> = steps.iter().filter(|x| x.0.start.is_some()).copied().collect();
        timed.sort_by_key(|x| x.0.start);
        let (Some(first), Some(last)) = (timed.first().copied(), timed.last().copied()) else {
            if !steps.iter().all(|x| outside(x.0)) {
                out.push(one(steps[0], "nostart"));
            }
            continue;
        };
        if outside(last.0) {
            continue;
        }
        let (mut end, mut why) = (None, "");
        if last.0.end.is_some() {
            end = timed.iter().filter_map(|x| x.0.end).max();
        } else if timed.len() > 1 {
            why = "last";
        } else {
            why = if last.0.why.is_empty() { "blank" } else { last.0.why };
        }
        if end.is_some() && end <= first.0.start {
            (end, why) = (None, "before");
        }
        out.push(Op { start: first.0.start, end, ..one(first, why) });
    }
    sort_by_start(&mut out);
    out
}

/// いまの期間（地点 B）の答えに、基準の期間（地点 A）の換算係数を当てる: 品種ごとに refFactor・refConv、全体に ref。
/// A に無い品種は 1.00 で数え、その本数を missing に。
pub fn apply_ref(cur: &mut Value, base: &Value, range: Option<&(String, String)>) {
    let list = |v: &Value| v["items"].as_array().cloned().unwrap_or_default();
    let factors: HashMap<String, f64> =
        list(base).iter().filter_map(|x| Some((py_str_or_empty(&x["key"]), x["factor"].as_f64()?))).collect();
    let (mut conv, mut missing) = (0.0, 0);
    for x in cur["items"].as_array_mut().into_iter().flatten() {
        let (f, lots) = (factors.get(&py_str_or_empty(&x["key"])).copied(), x["lots"].as_i64().unwrap_or(0));
        let one = round_to(lots as f64 * f.unwrap_or(1.0), 4);
        conv += one;
        missing += if f.is_none() { lots } else { 0 };
        x["refFactor"] = num_json(f);
        x["refConv"] = num_json(Some(one));
    }
    let lots = cur["lots"].as_i64().unwrap_or(0);
    cur["ref"] =
        json!({"range": range.map(|(a, b)| [a, b]), "base": base["base"], "conv": round_to(conv, 4), "missing": missing, "lots": lots});
}
