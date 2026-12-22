//! 帳票の**見本の値**（P4・§9.783）。候補に添える値（[`sample_for`]）と、見本のロット1件（[`sample_record`]・§9.253）。
//!
//! 約束:
//!   * 字で決まる見本は `report_block_vocab.json` の `sampleValues`。測定値・統計・条の並びは**ここで組む**
//!     （統計は見本の測定値から数える——手で書くと、紙が数えた値と候補の見本が食い違う・§9.321）
//!   * 器の上限まで埋める（10丈×40条・子ロット9本・§9.254）。紙に入るかは、いちばん詰まったロットで見る
//!   * 測定値は「いまの入力の決まり」に乗せる（0.5 刻み・測定器が保証する桁・§9.321）。数の持ち主は画面の`base.js`で、
//!     食い違わないことは`tests/test_rbsample.js`が見張る
//!   * **見本は保存しない**（番号も`__sample__`とひと目で分かる物にする）

use crate::operation_read::Row;
use crate::pyish::{py_float, py_float_repr, py_str_or_empty};
use crate::report_block_read::VOCAB;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::LazyLock;

pub const RECORD_ID: &str = "__sample__";
const VERTICAL: usize = 9;
/// 丈の数（`1(頭)…9(頭)`＋`9(尾)`）。
const LENGTHS: usize = VERTICAL + 1;
const STRIPS: usize = 40;
/// ラテラルボー・テレスコープ・巻ずれ・揃いの値の刻み。
const ROUND_UNIT: f64 = 0.5;
/// 見本の器（板厚＝マイクロメータ＝3桁・板幅＝ノギス＝2桁）。`settings.thicknessGauge`／`widthGauge`とそろえる。
const DEVICES: [(&str, &str); 2] = [("thickness", "micrometer"), ("width", "caliper")];

/// 測定値の並び: 鍵・中心値・ずらす幅（最小単位の何倍か）・小数桁・1丈あたりの本数。**中心値は刻みに乗せる**。
/// バリは 0.00 を出さない（「測っていない」と読めるため、中心を1つ上げてある）。
struct Series(&'static str, f64, f64, usize, usize);
const HALF: f64 = ROUND_UNIT * 10.0;
const SERIES: [Series; 6] = [
    Series("thickness", 0.3, 2.0, 3, 3),
    Series("width", 30.0, 3.0, 2, STRIPS),
    Series("lateral", 1.5, HALF, 1, STRIPS),
    Series("burr", 0.03, 1.0, 2, STRIPS),
    Series("telescope", 1.5, HALF, 1, STRIPS),
    Series("offset", 1.5, HALF, 1, STRIPS),
];

/// 1項目ぶんの測定値（丈 × 条）。上下に振る（同じ値が並ぶと、測っていないように見える）。
fn series_rows(x: &Series) -> Vec<Vec<String>> {
    let step = x.2 * 10f64.powi(-(x.3 as i32));
    let at = |n: usize| format!("{:.*}", x.3, x.1 + step * ((n % 5) as f64 - 2.0));
    (0..LENGTHS).map(|li| (0..x.4).map(|si| at(li * x.4 + si)).collect()).collect()
}

/// 丈ごとのデータ（板丈・肉厚・揃い・外観・巻ズレ）。エッジ形状は3通りを回し、合否の両方が紙に出るようにする（§9.204）。
fn product_rows() -> Vec<Value> {
    let of = |k: usize, a: [&'static str; 3]| a[k];
    (0..LENGTHS)
        .map(|i| {
            let k = i % 3;
            let align = if k == 0 { String::new() } else { format!("{:.1}", ROUND_UNIT * (3 * k) as f64) };
            json!({
                "productLength": (1998 + i % 5).to_string(), "wallThickness": format!("{:.2}", 1.48 + 0.01 * (i % 5) as f64),
                "edgeShape": of(k, ["揃い綺麗", "のこぎり状", "テレスコ状"]), "occurrencePosition": of(k, ["", "端部", "中央"]),
                "regularity": of(k, ["", "一定", "不定"]), "direction": of(k, ["", "OS", "DS"]), "pitch": of(k, ["", "120", "245"]),
                "alignmentValue": align, "appearance": of(k, ["〇", "△", "×"]), "offsetOs": format!("{:.1}", 0.5 + 0.1 * (i % 4) as f64),
                "offsetDs": format!("{:.1}", 0.4 + 0.1 * (i % 3) as f64), "note": of(k, ["良", "要観察", "選別対象"]),
            })
        })
        .collect()
}

/// 1組の統計（桁は記録の小数桁・最大3桁。画面の`rpStatOf()`と同じ作り方）。
pub fn stat_of(raws: &[String]) -> [(&'static str, String); 5] {
    let nums: Vec<f64> = raws.iter().filter_map(|t| py_float(t)).collect();
    if nums.is_empty() {
        return [("min", String::new()), ("max", String::new()), ("avg", String::new()), ("span", String::new()), ("n", "0".into())];
    }
    let d = raws.iter().filter_map(|t| t.split_once('.')).map(|(_, f)| f.len().min(3)).max().unwrap_or(0);
    let f = |n: f64| format!("{n:.d$}");
    let (lo, hi) = nums.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), n| (a.min(*n), b.max(*n)));
    let avg = nums.iter().sum::<f64>() / nums.len() as f64;
    [("min", f(lo)), ("max", f(hi)), ("avg", f(avg)), ("span", f(hi - lo)), ("n", nums.len().to_string())]
}

/// 道 → 見本の値（字で決まる物と、測定値から数えた統計）。
static VALUES: LazyLock<Map<String, Value>> = LazyLock::new(|| {
    let mut out = VOCAB["sampleValues"].as_object().cloned().unwrap_or_default();
    let mut put = |key: &str, raws: Vec<String>| {
        for (agg, v) in stat_of(&raws) {
            out.insert(format!("stat.{key}.{agg}"), json!(v));
        }
    };
    for x in &SERIES {
        put(x.0, series_rows(x).concat());
    }
    let column = |k: &str| product_rows().iter().map(|r| py_str_or_empty(&r[k])).collect::<Vec<_>>();
    put("length", column("productLength"));
    put("wall", column("wallThickness"));
    out
});

fn fixed(path: &str) -> &'static str {
    VALUES.get(path).and_then(Value::as_str).unwrap_or("")
}

fn num(v: Option<&Value>) -> Option<f64> {
    let n = match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(t) => py_float(t),
        _ => None,
    }?;
    n.is_finite().then_some(n)
}

/// 刻みの小数桁（0.025 → 3・1e-05 → 5）。
fn decimals_of(step: f64) -> i64 {
    let t = py_float_repr(step);
    let frac = |s: &str| s.split_once('.').map_or(0, |(_, f)| f.len() as i64);
    match t.split_once("e-") {
        Some((head, exp)) => exp.parse::<i64>().unwrap_or(0) + frac(head),
        None => t.split_once('.').map_or(0, |(_, f)| f.trim_end_matches('0').len() as i64),
    }
}

/// その道の見本の値。字で決まる物が無ければ、項目の決まり（最初の選択肢・型・上下限・刻み・桁）から1つ作る。
/// 作れなければ「（値）」。渡す項目は（項目の行・最初の選択肢）。
pub fn sample_for(path: &str, of: Option<(&Row, Option<&str>)>) -> String {
    const NONE: &str = "（値）";
    if let Some(v) = VALUES.get(path).and_then(Value::as_str) {
        return v.to_string();
    }
    let Some((x, first)) = of else { return NONE.into() };
    if let Some(v) = first {
        return v.to_string();
    }
    let kind = x.get("type").and_then(Value::as_str).unwrap_or("");
    let whole = matches!(kind, "整数" | "正の整数");
    if !whole && !matches!(kind, "数値" | "正の数") {
        return NONE.into();
    }
    let step = num(x.get("step")).filter(|s| *s > 0.0);
    let (lo, hi) = (num(x.get("min")), num(x.get("max")));
    let d = if whole {
        0
    } else {
        let own = num(x.get("decimals")).map_or(1, |d| d as i64);
        step.map_or(own, |s| own.max(decimals_of(s))).clamp(0, 4)
    };
    let wide = step.unwrap_or(1.0) * 2.0;
    let n = match (lo, hi) {
        (Some(a), Some(b)) if b > a => a + (b - a) * 0.4,
        (Some(a), _) => a + wide,
        (None, Some(b)) => b - wide,
        (None, None) => [12.0, 12.5][usize::from(d > 0)],
    };
    let n = settle(n, step, lo, hi);
    let n = if kind.starts_with("正の") && n <= 0.0 { step.unwrap_or(if d > 0 { 10f64.powi(-(d as i32)) } else { 1.0 }) } else { n };
    format!("{n:.*}", d as usize)
}

/// 刻みと上下限に乗せる（刻みに乗せたら範囲を出るときは、内側の刻みへ）。
fn settle(n: f64, step: Option<f64>, lo: Option<f64>, hi: Option<f64>) -> f64 {
    const EPS: f64 = 1e-9;
    let Some(step) = step else {
        let n = lo.map_or(n, |a| n.max(a));
        return hi.map_or(n, |b| n.min(b));
    };
    let mut n = (n / step).round_ties_even() * step;
    if let Some(a) = lo.filter(|a| n < a - EPS) {
        n = ((a - EPS) / step).ceil() * step;
    }
    if let Some(b) = hi.filter(|b| n > b + EPS) {
        n = ((b + EPS) / step).floor() * step;
    }
    lo.filter(|a| n < a - EPS).unwrap_or(n)
}

// ---- 見本のロット1件 -----------------------------------------------------------------------------------------------

/// 子ロット（異幅分割）: 番号・条数・幅。**条数の合計は 40**。番号の下3桁は重ねない（条の図の札が下3桁を出す）。
const SPLIT: [(&str, usize, f64); 9] = [
    ("L240816", 6, 32.0),
    ("L240817", 5, 31.5),
    ("L240818", 5, 31.0),
    ("L240819", 4, 30.5),
    ("L240820", 4, 30.0),
    ("L240821", 4, 29.5),
    ("L240822", 4, 29.0),
    ("L240823", 4, 28.5),
    ("L240824", 4, 28.0),
];
/// 屑幅（両耳の合計）と OS 側。片寄せにして、左右を分けて持つ意味が紙で確かめられるようにする（§9.160）。
const SCRAP: f64 = 18.0;
const SCRAP_OS: f64 = 10.5;
/// 異常位置判定の入力（OS 側から 620mm・幅 40mm）。
const DISTANCE: f64 = 620.0;
const DEFECT_WIDTH: f64 = 40.0;
const DEFECT_MEMO: &str = "OS側 620mm付近に連続した打痕。ロール起因の疑い。";

fn round3(n: f64) -> f64 {
    crate::load_factor::round_to(n, 3)
}

/// 条の並び（OS 側から）。
fn lanes() -> Vec<Value> {
    let (mut out, mut acc) = (Vec::new(), 0.0);
    for (lot, count, width) in SPLIT {
        for _ in 0..count {
            out.push(json!({"index": out.len(), "lot": lot, "width": width, "start": round3(acc), "end": round3(acc + width)}));
            acc += width;
        }
    }
    out
}

/// 保存された異常位置判定（保存した時点の答えを凍らせた1件。画面の`defect-locator.js`がそのまま描く）。
fn defect_saved() -> Value {
    let slit = round3(SPLIT.iter().map(|(_, n, w)| *n as f64 * w).sum());
    let original = round3(slit + SCRAP);
    let pos = round3(DISTANCE - SCRAP_OS);
    let (lo, hi) = (round3(pos - DEFECT_WIDTH / 2.0), round3(pos + DEFECT_WIDTH / 2.0));
    let lanes = lanes();
    let f = |l: &Value, k: &str| l[k].as_f64().unwrap_or(0.0);
    let hits: Vec<Value> = lanes
        .iter()
        .filter(|l| f(l, "end") > lo && f(l, "start") < hi)
        .map(|l| {
            let mut h = l.clone();
            h["fromLaneOs"] = json!(round3((pos - f(l, "start")).min(f(l, "width")).max(0.0)));
            h
        })
        .collect();
    json!({
        "savedAt": fixed("updatedAt"), "input": defect_input(), "basis": "os", "widthBasis": "original", "distance": DISTANCE,
        "defectWidth": DEFECT_WIDTH, "memo": DEFECT_MEMO, "baseWidth": original, "original": original, "scrap": SCRAP, "scrapOs": SCRAP_OS,
        "scrapDs": round3(SCRAP - SCRAP_OS), "scrapBiased": true, "slit": slit, "pos": pos, "lo": lo, "hi": hi, "lanes": lanes, "hits": hits,
    })
}

fn defect_input() -> Value {
    json!({"basis": "os", "distance": py_float_repr(DISTANCE), "widthBasis": "original", "defectWidth": py_float_repr(DEFECT_WIDTH), "memo": DEFECT_MEMO})
}

fn defect_location() -> Value {
    let saved = defect_saved();
    let none = Vec::new();
    let hits = saved["hits"].as_array().unwrap_or(&none);
    let mut out = defect_input();
    out["lanes"] = hits.iter().map(|h| json!({"index": h["index"], "lot": h["lot"], "width": h["width"]})).collect();
    out["position"] = saved["pos"].clone();
    out["updatedAt"] = json!(fixed("updatedAt"));
    out["saved"] = saved;
    out
}

fn measurements() -> Value {
    const FLATNESS: [&str; 8] = ["〇", "〇", "〇", "△", "〇", "〇", "×", "〇"];
    const COMMENTS: [&str; 8] = ["", "軽微キズ", "", "端部ダレ", "", "", "色ムラ", ""];
    let words =
        |a: [&'static str; 8]| -> Vec<Vec<&str>> { (0..LENGTHS).map(|li| (0..STRIPS).map(|si| a[(li + si) % 8]).collect()).collect() };
    let mut out: Map<String, Value> = SERIES.iter().map(|x| (x.0.to_string(), json!(series_rows(x)))).collect();
    out.insert("flatness".into(), json!(words(FLATNESS)));
    out.insert("comments".into(), json!(words(COMMENTS)));
    Value::Object(out)
}

/// 仕掛の行の見本（在る列の先頭1件＋公差）。
fn source_row(columns: &[(String, String)]) -> Map<String, Value> {
    let mut out: Map<String, Value> = columns.iter().filter(|(_, v)| !v.is_empty()).map(|(n, v)| (n.clone(), json!(v))).collect();
    for (what, tol) in [("板厚公差_製造", 0.005), ("板幅公差_製造", 0.05), ("板厚公差_オーダー", 0.008), ("板幅公差_オーダー", 0.08)]
    {
        for side in ["プラス", "マイナス"] {
            out.insert(format!("{what}_{side}"), json!(tol));
        }
    }
    out
}

/// 帳票の見本に使うロット1件。操業データの欄はマスタから引いて埋める（項目を足せば見本にも増える）。
pub fn sample_record(c: &Connection, eq: &str, columns: &[(String, String)]) -> Value {
    // `calc.*`・`stat.*`・`lot.*` は記録から導く値なので入れない。それ以外は「群.鍵」か「鍵」（鍵に`.`は無い）
    let mut rec = Map::new();
    for (path, v) in VALUES.iter() {
        match path.split_once('.') {
            Some(("calc" | "stat" | "lot", _)) => {}
            Some((group, key)) => {
                let slot = rec.entry(group).or_insert_with(|| json!({}));
                slot[key] = v.clone();
            }
            None => {
                rec.insert(path.clone(), v.clone());
            }
        }
    }
    let settings = rec.entry("settings").or_insert_with(|| json!({}));
    if !eq.is_empty() {
        settings["registeredEquipment"] = json!(eq);
    }
    let equipment = settings["registeredEquipment"].clone();
    let tol = json!({"width": {"manufacturing": {"plus": 0.05, "minus": 0.05}, "order": {"plus": 0.08, "minus": 0.08}}});
    let groups: Vec<Value> = SPLIT
        .iter()
        .map(|(lot, n, w)| json!({"lot": lot, "count": n, "base": {"width": w, "lotNo": lot}, "tol": tol, "missing": false}))
        .collect();
    let positions: Vec<usize> = SPLIT.iter().enumerate().flat_map(|(i, x)| std::iter::repeat_n(i, x.1)).collect();
    let extra = json!({
        "verticalCount": VERTICAL, "horizontalCount": STRIPS, "splitGroups": groups, "splitPositionGroup": positions, "scrapOsWidth": SCRAP_OS,
        "deviceOf": HashMap::from(DEVICES), "defectLocation": defect_location(), "opData": op_data(c, eq),
        "defectRoll": {"pitch": 314.2, "tol": 3, "face": "上面", "harmonics": 3, "memo": "打痕の繰り返し間隔（実測3点の平均）",
                       "updatedAt": fixed("updatedAt")},
    });
    if let (Some(s), Some(x)) = (settings.as_object_mut(), extra.as_object()) {
        s.extend(x.clone());
    }
    for (k, v) in [
        ("registeredEquipment", equipment),
        ("source", json!(source_row(columns))),
        ("qualityInfo", json!("OS側 620mm付近に打痕（19〜21条）。ロール起因の疑いで異常位置判定を保存済み。該当条は要選別。")),
        ("status", json!("完了")),
        ("id", json!(RECORD_ID)),
        ("createdAt", json!(fixed("updatedAt"))),
        ("measurements", measurements()),
        ("product", json!({"rows": product_rows()})),
    ] {
        rec.insert(k.into(), v);
    }
    Value::Object(rec)
}

/// 操業データの見本（その設備の項目ぶん・同じ名前は先の行）。項目を読めなければ空で出す。
fn op_data(c: &Connection, eq: &str) -> Map<String, Value> {
    let mut out = Map::new();
    for x in crate::operation_read::items_for(c, eq, false).unwrap_or_default() {
        let name = x["name"].as_str().unwrap_or("").to_string();
        if !name.is_empty() && !out.contains_key(&name) {
            let v = sample_for(&format!("settings.opData.{name}"), Some((&x, None)));
            out.insert(name, json!(v));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 見本のロットは条数と幅の辻褄が合う() {
        assert_eq!(SPLIT.iter().map(|x| x.1).sum::<usize>(), STRIPS);
        let d = defect_saved();
        assert_eq!(d["original"].as_f64().unwrap(), d["slit"].as_f64().unwrap() + SCRAP);
        // 異常の幅 40mm は隣り合う条にまたがる（1条だけだと「何条ぶん」を確かめられない）
        assert!(d["hits"].as_array().unwrap().len() >= 2);
        assert_eq!(d["lanes"].as_array().unwrap().len(), STRIPS);
    }

    #[test]
    fn 統計は桁を記録に合わせる() {
        let s = |a: &[&str]| stat_of(&a.iter().map(|x| x.to_string()).collect::<Vec<_>>()).map(|x| x.1);
        assert_eq!(s(&["1.5", "2.25", "3"]), ["1.50", "3.00", "2.25", "1.50", "3"]);
        assert_eq!(s(&[]), ["", "", "", "", "0"]);
    }
}
