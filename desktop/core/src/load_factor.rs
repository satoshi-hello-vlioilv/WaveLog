//! 換算係数（所要時間の見積）の**純粋な計算**（消した `backend/load_factor.py`・§9.682）: 数の読み方・ビン化・外れ値の判定・係数の推定（`_fit`）。
//!
//! 答えは凍結した試験表（`load_factor`）で見張る。
//! 実績を集める・キャッシュする・見積に当てる側は Python のまま（ここは受け取った行だけで答える）。
//! 小数は対数・指数・合計の順序で最後の桁が Python（`statistics`・3.12 以降の`sum`は補正つき）と変わり得るので、
//! 試験表は**小数を相対 1e-9 で比べる**（`tests/parity.rs`）。それ以外（鍵・字・数え方・並び）は完全に一致させる。

use crate::pyish::{py_float, py_g_prec, py_str, truthy};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

pub const FACTOR_KEYS: [&str; 9] = [
    "purposeName",
    "mfgMaterial",
    "mfgTemper",
    "mfgThickness",
    "mfgWidth",
    "mfgLength",
    "boxHorizontalCount",
    "boxVerticalCount",
    "crewSize",
];
pub const NUMERIC_FACTORS: [&str; 5] = ["mfgThickness", "mfgWidth", "mfgLength", "boxHorizontalCount", "boxVerticalCount"];
const K_SHRINK: f64 = 5.0;
const ITERATIONS: usize = 3;

fn clip_low() -> f64 {
    0.5f64.ln()
}

fn clip_high() -> f64 {
    2.0f64.ln()
}

/// `_numeric`: 数として読めれば数（空・読めない字は None）。
pub fn numeric(v: &Value) -> Option<f64> {
    let s = py_str(v);
    let t = crate::pyish::py_strip(&s);
    if t.is_empty() {
        return None;
    }
    py_float(t)
}

/// `_fmt_num`: 整数なら整数の字、そうでなければ有効数字 3 桁。
pub fn fmt_num(v: f64) -> String {
    if v.is_finite() && v.fract() == 0.0 {
        return format!("{}", v as i128);
    }
    py_g_prec(v, 3)
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    let idx = (sorted.len() - 1) as f64 * p;
    let (lo, hi) = (idx.floor() as usize, idx.ceil() as usize);
    if lo == hi {
        return sorted[lo];
    }
    let frac = idx - lo as f64;
    sorted[lo] * (1.0 - frac) + sorted[hi] * frac
}

fn sorted_f(values: &[f64]) -> Vec<f64> {
    let mut v = values.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    v
}

/// `compute_bin_boundaries`: 4 種超の数値群から四分位の境目（昇順・重複除去）。4 種以下は None。
pub fn compute_bin_boundaries(values: &[f64]) -> Option<Vec<f64>> {
    let sorted = sorted_f(values);
    let mut uniq = sorted.clone();
    uniq.dedup();
    if uniq.len() <= 4 {
        return None;
    }
    let mut b: Vec<f64> = [0.25, 0.5, 0.75].iter().map(|p| percentile(&sorted, *p)).collect();
    b.sort_by(|a, c| a.partial_cmp(c).unwrap_or(std::cmp::Ordering::Equal));
    b.dedup();
    (!b.is_empty()).then_some(b)
}

/// `bin_label`: 値の水準の名前（境目が無ければ値そのもの）。
pub fn bin_label(value: f64, boundaries: Option<&[f64]>) -> String {
    let Some(bs) = boundaries else { return fmt_num(value) };
    let mut edges: Vec<Option<f64>> = vec![None];
    edges.extend(bs.iter().map(|b| Some(*b)));
    edges.push(None);
    for i in 0..edges.len() - 1 {
        let (lo, hi) = (edges[i], edges[i + 1]);
        if hi.is_some_and(|h| value > h) && i < edges.len() - 2 {
            continue;
        }
        if hi.is_none() || hi.is_some_and(|h| value <= h) {
            return match (lo, hi) {
                (None, Some(h)) => format!("〜{}", fmt_num(h)),
                (Some(l), None) => format!("{}〜", fmt_num(l)),
                (Some(l), Some(h)) => format!("{}〜{}", fmt_num(l), fmt_num(h)),
                (None, None) => fmt_num(value),
            };
        }
    }
    fmt_num(value)
}

/// `level_for`: 因子の値 → 水準の名前（数の因子は数として読めなければ None・字の因子は空なら None）。
pub fn level_for(key: &str, raw: &Value, boundaries: &BTreeMap<String, Option<Vec<f64>>>) -> Option<String> {
    if NUMERIC_FACTORS.contains(&key) {
        let n = numeric(raw)?;
        return Some(bin_label(n, boundaries.get(key).and_then(|b| b.as_deref())));
    }
    let s = if truthy(raw) { py_str(raw) } else { String::new() };
    let s = crate::pyish::py_strip(&s);
    (!s.is_empty()).then(|| s.to_string())
}

fn median(v: &[f64]) -> f64 {
    let s = sorted_f(v);
    let n = s.len();
    if n % 2 == 1 {
        s[n / 2]
    } else {
        (s[n / 2 - 1] + s[n / 2]) / 2.0
    }
}

/// `outlier_flags`: 対数の所要分が中央値から 3×1.4826×MAD より離れたもの。
pub fn outlier_flags(minutes: &[f64]) -> Vec<bool> {
    let logs: Vec<f64> = minutes.iter().map(|m| m.ln()).collect();
    if logs.is_empty() {
        return vec![];
    }
    let med = median(&logs);
    let mad = median(&logs.iter().map(|x| (x - med).abs()).collect::<Vec<_>>());
    let threshold = (mad > 0.0).then_some(3.0 * 1.4826 * mad);
    logs.iter().map(|y| threshold.is_some_and(|t| (y - med).abs() > t)).collect()
}

fn raw_value<'a>(row: &'a Value, key: &str) -> &'a Value {
    if key == "crewSize" {
        return row.get("crewSize").unwrap_or(&Value::Null);
    }
    row.get("basic").and_then(|b| b.get(key)).unwrap_or(&Value::Null)
}

type Levels = BTreeMap<&'static str, Option<String>>;

fn other_sum(ln_f: &BTreeMap<&str, BTreeMap<String, f64>>, lv: &Levels, skip: Option<&str>) -> f64 {
    FACTOR_KEYS
        .iter()
        .filter(|k| Some(**k) != skip)
        .filter_map(|k| lv.get(k).and_then(|l| l.as_ref()).map(|l| ln_f[k].get(l).copied().unwrap_or(0.0)))
        .sum()
}

/// `_fit`: 外れ値を除いて反復推定し、モデル（`calculatedAt`を除く）を返す。行（`minutes`・`basic`・`crewSize`）が空なら None。
pub fn fit(rows: &[Value]) -> Option<Value> {
    if rows.is_empty() {
        return None;
    }
    let minutes: Vec<f64> = rows.iter().map(|r| r.get("minutes").and_then(Value::as_f64).unwrap_or(0.0)).collect();
    let flags = outlier_flags(&minutes);
    let excluded = flags.iter().filter(|f| **f).count();
    let kept: Vec<(&Value, f64)> = rows.iter().zip(&minutes).zip(&flags).filter(|(_, f)| !**f).map(|((r, m), _)| (r, m.ln())).collect();
    if kept.is_empty() {
        return None;
    }
    let mut boundaries: BTreeMap<String, Option<Vec<f64>>> = BTreeMap::new();
    for key in NUMERIC_FACTORS {
        let vals: Vec<f64> = kept.iter().filter_map(|(r, _)| numeric(raw_value(r, key))).collect();
        boundaries.insert(key.to_string(), if vals.is_empty() { None } else { compute_bin_boundaries(&vals) });
    }
    let (mut levels, mut ys): (Vec<Levels>, Vec<f64>) = (vec![], vec![]);
    for (r, y) in &kept {
        levels.push(FACTOR_KEYS.iter().map(|k| (*k, level_for(k, raw_value(r, k), &boundaries))).collect());
        ys.push(*y);
    }
    let n = ys.len();
    let mut ln_t0 = median(&ys);
    let mut ln_f: BTreeMap<&str, BTreeMap<String, f64>> = FACTOR_KEYS.iter().map(|k| (*k, BTreeMap::new())).collect();
    let mut counts: BTreeMap<&str, BTreeMap<String, i64>> = FACTOR_KEYS.iter().map(|k| (*k, BTreeMap::new())).collect();
    for key in FACTOR_KEYS {
        for lv in &levels {
            if let Some(Some(v)) = lv.get(key) {
                *counts.get_mut(key).unwrap().entry(v.clone()).or_insert(0) += 1;
            }
        }
    }
    for _ in 0..ITERATIONS {
        for key in FACTOR_KEYS {
            let mut sums: BTreeMap<String, f64> = BTreeMap::new();
            let mut cnts: BTreeMap<String, i64> = BTreeMap::new();
            for (lv, y) in levels.iter().zip(&ys) {
                let Some(Some(v)) = lv.get(key) else { continue };
                let resid = y - ln_t0 - other_sum(&ln_f, lv, Some(key));
                *sums.entry(v.clone()).or_insert(0.0) += resid;
                *cnts.entry(v.clone()).or_insert(0) += 1;
            }
            for (v, total) in sums {
                let n_v = cnts[&v] as f64;
                let shrunk = (total / n_v) * n_v / (n_v + K_SHRINK);
                ln_f.get_mut(key).unwrap().insert(v, shrunk.min(clip_high()).max(clip_low()));
            }
        }
        let resid_all: Vec<f64> = levels.iter().zip(&ys).map(|(lv, y)| y - other_sum(&ln_f, lv, None)).collect();
        ln_t0 = median(&resid_all);
    }
    let resids: Vec<f64> = levels.iter().zip(&ys).map(|(lv, y)| y - ln_t0 - other_sum(&ln_f, lv, None)).collect();
    let sigma_log = if resids.len() > 1 {
        let mean = resids.iter().sum::<f64>() / resids.len() as f64;
        (resids.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / resids.len() as f64).sqrt()
    } else {
        0.0
    };
    let crew: Vec<&String> = levels.iter().filter_map(|lv| lv.get("crewSize").and_then(|l| l.as_ref())).collect();
    let crew_mode = mode_first(&crew);

    let obj = |m: &BTreeMap<String, f64>, f: &dyn Fn(f64) -> f64| {
        Value::Object(m.iter().map(|(k, v)| (k.clone(), json!(f(*v)))).collect::<Map<_, _>>())
    };
    let factors: Map<String, Value> = ln_f.iter().map(|(k, d)| (k.to_string(), obj(d, &f64::exp))).collect();
    let counts_v: Map<String, Value> = counts.iter().map(|(k, d)| (k.to_string(), json!(d))).collect();
    let bounds_v: Map<String, Value> = boundaries.iter().map(|(k, b)| (k.clone(), json!(b))).collect();
    Some(json!({"n": n, "excluded": excluded, "T0": ln_t0.exp(), "factors": factors, "counts": counts_v,
                "boundaries": bounds_v, "sigmaLog": sigma_log, "crewSizeMode": crew_mode}))
}

/// `statistics.mode`: 最も多い値（同数なら先に出た物）。空なら None。
fn mode_first(values: &[&String]) -> Option<String> {
    let mut best: Option<(&String, usize)> = None;
    for v in values {
        let c = values.iter().filter(|x| *x == v).count();
        if best.is_none_or(|(_, bc)| c > bc) {
            best = Some((v, c));
        }
    }
    best.map(|(v, _)| v.clone())
}

pub(crate) fn round_to(x: f64, digits: usize) -> f64 {
    format!("{x:.digits$}").parse().unwrap_or(x) + 0.0 // 「-0」を 0 にする（空の小数の合計は -0 になり、画面に「-0h」と出る・§9.919）
}

fn finite(x: f64) -> Result<f64, String> {
    if x.is_finite() {
        Ok(x)
    } else {
        Err("数が範囲外です".into())
    }
}

/// `estimate_work`（予定の作業1本の見積・§9.696）。モデル・設備の標準時間・係数の上書きは呼び手が値で渡す
/// （DB と実績を読む側は Python のまま）。`overrides` は（因子, 水準）→ 値で、基準の上書きは（`BASE`, 空）。
/// 戻り値は `{minutes, low, high, sigmaLog, basis, base, factors}`。対数が取れない値（0 以下）は `Err`。
pub fn estimate_work(
    model: Option<&Value>,
    std: Option<f64>,
    overrides: &BTreeMap<(String, String), f64>,
    detail: &Value,
    crew_size: &Value,
) -> Result<Value, String> {
    let basis_of = |m: &Value| m.get("basis").and_then(Value::as_str).unwrap_or("").to_string();
    if model.is_none() || (std.is_some() && model.is_some_and(|m| basis_of(m) != "equipment")) {
        if let Some(s) = std {
            return Ok(
                json!({"minutes": round_to(finite(s)?, 1), "low": null, "high": null, "sigmaLog": null, "basis": "equipment-standard", "base": null, "factors": []}),
            );
        }
        if model.is_none() {
            return Ok(
                json!({"minutes": 120.0, "low": null, "high": null, "sigmaLog": null, "basis": "default", "base": null, "factors": []}),
            );
        }
    }
    let model = model.ok_or("モデルがありません")?;
    let get = |k: &str| model.get(k).unwrap_or(&Value::Null);
    let t0 = match overrides.get(&("BASE".to_string(), String::new())) {
        Some(v) => *v,
        None => get("T0").as_f64().ok_or("T0 が数ではありません")?,
    };
    let boundaries: BTreeMap<String, Option<Vec<f64>>> = get("boundaries")
        .as_object()
        .map(|o| {
            o.iter().map(|(k, v)| (k.clone(), v.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect::<Vec<f64>>()))).collect()
        })
        .unwrap_or_default();
    let mut ln_total = 0.0_f64;
    let mut out = Vec::new();
    for key in FACTOR_KEYS {
        let mut raw = if key == "crewSize" { crew_size.clone() } else { detail.get(key).cloned().unwrap_or(Value::Null) };
        if key == "crewSize" && (raw.is_null() || matches!(crate::pyish::py_strip(&py_str(&raw)), "" | "-")) {
            raw = get("crewSizeMode").clone();
        }
        let Some(level) = level_for(key, &raw, &boundaries) else { continue };
        let override_val = overrides.get(&(key.to_string(), level.clone())).copied();
        let auto_val = get("factors").get(key).and_then(|f| f.get(level.as_str())).filter(|v| !v.is_null());
        let n = get("counts").get(key).and_then(|c| c.get(level.as_str())).cloned().unwrap_or(json!(0));
        let (value, source) = match (override_val, auto_val) {
            (Some(v), _) => (v, "override"),
            (None, Some(a)) => (a.as_f64().ok_or("係数が数ではありません")?, "auto"),
            _ => (1.0, "unknown"),
        };
        if value <= 0.0 {
            return Err("math domain error".into());
        }
        ln_total += value.ln();
        out.push(json!({"key": key, "level": level, "value": round_to(value, 3), "n": n, "source": source}));
    }
    let minutes = finite(t0 * ln_total.exp())?;
    let s = get("sigmaLog").as_f64().unwrap_or(0.0);
    let low = if s != 0.0 { minutes * (-1.96 * s).exp() } else { minutes };
    let high = if s != 0.0 { minutes * (1.96 * s).exp() } else { minutes };
    Ok(json!({
        "minutes": round_to(minutes, 1), "low": round_to(finite(low)?, 1), "high": round_to(finite(high)?, 1),
        "sigmaLog": round_to(s, 3), "basis": get("basis"), "base": {"T0": round_to(t0, 1), "n": get("n")}, "factors": out,
    }))
}

/// 因子の呼び名と単位（§9.543・画面へ英字の鍵を出さない）。因子を足したら直すのはここだけ。
pub const FACTOR_LABELS: [(&str, &str, &str); 9] = [
    ("purposeName", "用途", ""),
    ("mfgMaterial", "材質", ""),
    ("mfgTemper", "調質", ""),
    ("mfgThickness", "板厚", "mm"),
    ("mfgWidth", "板幅", "mm"),
    ("mfgLength", "板丈", "mm"),
    ("boxHorizontalCount", "条数", "条"),
    ("boxVerticalCount", "丈割数", "丈"),
    ("crewSize", "作業人数", "人"),
];
/// 見積の帯（§9.543）。予測区間は対数の正規分布で、帯は真ん中の80%（±1.2816σ）。
const BAND_Z: f64 = 1.2816;
/// 1件ごとの点は新しい順にここまで（多すぎると図が塗り潰れ、応答も重くなる）。
pub const POINTS_MAX: usize = 1000;

/// 1件ごとの実績と見積、その要約（§9.543）。`rows` は `completed_training_rows` の1台ぶん、`estimate` は**予定と同じ見積**
/// （明細・作業人数 → `estimate_work` の答え）。外れ値の判定は推定と同じ [`outlier_flags`]。
/// 要約（±20%に入った割合・実績÷見積の中央値・帯に入った数）は点を切り詰める前の全件で数える。
pub fn points(
    model: &Value,
    rows: &[Value],
    estimate: &dyn Fn(&Value, &Value) -> Result<Value, String>,
) -> Result<(Vec<Value>, Value), String> {
    let of = |v: &Value, k: &str| v.get(k).cloned().unwrap_or(Value::Null);
    let minutes: Vec<f64> = rows.iter().map(|r| of(r, "minutes").as_f64().unwrap_or(0.0)).collect();
    let mut out = Vec::with_capacity(rows.len());
    let (mut ratios, mut live) = (Vec::new(), 0usize);
    for ((r, m), outlier) in rows.iter().zip(&minutes).zip(outlier_flags(&minutes)) {
        let est = estimate(&of(r, "basic"), &of(r, "crewSize"))?;
        let (actual, guess) = (round_to(*m, 1), est["minutes"].as_f64().unwrap_or(0.0));
        if !outlier && guess != 0.0 {
            live += 1;
            ratios.push(actual / guess);
        }
        out.push(json!({"lot": r["lot"], "at": r["at"], "actual": actual, "estimate": est["minutes"], "base": est["base"]["T0"],
                        "factors": est["factors"], "basis": est["basis"], "outlier": outlier}));
    }
    out.sort_by(|a, b| b["at"].as_str().cmp(&a["at"].as_str()));
    let total = out.len();
    out.truncate(POINTS_MAX);
    let sigma = model.get("sigmaLog").and_then(Value::as_f64).unwrap_or(0.0);
    let band = (sigma != 0.0).then(|| (BAND_Z * sigma).exp());
    let logs: Vec<f64> = ratios.iter().map(|r| r.ln()).collect();
    let near = ratios.iter().filter(|r| (*r - 1.0).abs() <= 0.2).count();
    let summary = json!({
        "n": live, "outliers": total - live, "shown": out.len(), "total": total,
        "within20": (live > 0).then(|| round_to(near as f64 / live as f64, 4)),
        "ratio": (!logs.is_empty()).then(|| round_to(median(&logs).exp(), 4)),
        "band": band.map(|b| round_to(b, 4)),
        "inBand": band.map(|b| logs.iter().filter(|x| x.abs() <= b.ln()).count()),
    });
    Ok((out, summary))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_and_numbers() {
        assert_eq!(json!(round_to(Vec::<f64>::new().iter().sum(), 2)).to_string(), "0.0");
        assert_eq!(json!(round_to(-0.001, 2)).to_string(), "0.0");
        assert_eq!(round_to(-1.25, 1), -1.2);
        assert_eq!(fmt_num(2.0), "2");
        assert_eq!(fmt_num(2.5), "2.5");
        assert_eq!(fmt_num(1234.5), "1.23e+03");
        assert_eq!(numeric(&json!(" 3 ")), Some(3.0));
        assert_eq!(numeric(&json!("")), None);
        assert_eq!(bin_label(5.0, Some(&[2.0, 4.0, 6.0])), "4〜6");
        assert_eq!(bin_label(1.0, Some(&[2.0, 4.0, 6.0])), "〜2");
        assert_eq!(bin_label(9.0, Some(&[2.0, 4.0, 6.0])), "6〜");
        assert!(compute_bin_boundaries(&[1.0, 2.0, 3.0, 4.0]).is_none());
    }

    /// 因子の呼び名は因子を全部覆う（画面へ英字の鍵を出さない）。
    #[test]
    fn every_factor_has_a_name() {
        assert_eq!(FACTOR_LABELS.map(|l| l.0), FACTOR_KEYS);
        assert!(FACTOR_LABELS.iter().all(|l| !l.1.is_empty()));
    }

    /// 1件ごとの点（§9.543）: 外れ値は推定と同じ判定・見積は基準時間×係数の積（上書きも効く）・要約は全件で数える・新しい順。
    #[test]
    fn points_agree_with_the_model() {
        let rows: Vec<Value> = (0..60)
            .map(|i| {
                let who = ["一般", "自動車", "電機"][i as usize % 3];
                let slow = if i % 3 == 1 { 1.2 } else { 1.0 };
                let m = 40.0 * slow * (1.0 + f64::from(i % 7) * 0.04) * if i % 17 == 5 { 4.0 } else { 1.0 };
                json!({"minutes": m, "basic": {"purposeName": who}, "crewSize": "2",
                       "lot": format!("L{i:03}"), "at": format!("2026-07-{:02}T08:00:00", 1 + i / 3)})
            })
            .collect();
        let mut model = fit(&rows).unwrap();
        model["basis"] = json!("equipment");
        let run =
            |ov: &BTreeMap<(String, String), f64>| points(&model, &rows, &|d, c| estimate_work(Some(&model), None, ov, d, c)).unwrap();
        let (pts, sum) = run(&BTreeMap::new());
        let f = |v: &Value| v.as_f64().unwrap();
        let live: Vec<&Value> = pts.iter().filter(|p| p["outlier"] == json!(false)).collect();
        assert!(model["excluded"].as_u64().unwrap() > 0);
        assert_eq!(sum["outliers"], model["excluded"]);
        assert_eq!((&sum["n"], &sum["total"]), (&json!(live.len()), &json!(60)));
        for p in &pts {
            let product: f64 = p["factors"].as_array().unwrap().iter().map(|x| f(&x["value"])).product();
            assert!((f(&p["base"]) * product - f(&p["estimate"])).abs() <= 0.3, "{p}");
        }
        let near = live.iter().filter(|p| (f(&p["actual"]) / f(&p["estimate"]) - 1.0).abs() <= 0.2).count();
        assert_eq!(f(&sum["within20"]), round_to(near as f64 / live.len() as f64, 4));
        assert!(pts.windows(2).all(|w| w[0]["at"].as_str() >= w[1]["at"].as_str()));
        // 上書きが点の見積にも効く
        let (more, _) = run(&BTreeMap::from([(("purposeName".into(), "自動車".into()), 1.5)]));
        let car = |ps: &[Value]| ps.iter().find(|p| p["lot"] == "L001").cloned().unwrap();
        assert!(f(&car(&more)["estimate"]) > f(&car(&pts)["estimate"]) * 1.1);
        assert!(car(&more)["factors"].as_array().unwrap().iter().any(|x| x["source"] == "override"));
    }
}
