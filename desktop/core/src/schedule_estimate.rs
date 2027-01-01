//! 予定1本の見積の解決（P5(l)・§9.695）。
//!
//! 消した `backend/schedule_calc.py` の `resolve_estimate` を、同じ分岐の順で答える。設備停止マスタの標準時間と
//! 換算係数モデルによる作業の見積（`load_factor.estimate_work`）は**呼び手が関数で渡す**。同じ展開のあいだは
//! 設備停止の標準時間を停止内容ごとに1回しか引かない（Python の `memo['stopMinutes']` と同じ）。

use crate::pyish::{py_float, py_str, truthy};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;

/// 設備停止の標準時間が無いときの既定の分。
pub const DEFAULT_ESTIMATE_MINUTES: f64 = 120.0;

/// 設備停止マスタの標準時間（停止内容 → 分・無ければ `None`）。
pub type StopMinutes<'a> = &'a dyn Fn(&str) -> Option<f64>;
/// 作業の見積（明細 → `{minutes, basis, low, high, sigmaLog, base, factors}`）。
pub type WorkEstimate<'a> = &'a dyn Fn(&Value) -> Value;

fn get<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(&Value::Null)
}

fn extras() -> Value {
    json!({"low": null, "high": null, "sigmaLog": null, "base": null, "factors": []})
}

fn with_extras(minutes: f64, source: &str) -> Value {
    let mut m = extras();
    m["minutes"] = json!(minutes);
    m["source"] = json!(source);
    m
}

/// Python の `float(x)`（数・真偽・数の字だけ。読めなければ `Err`）。
fn to_float(v: &Value) -> Result<f64, String> {
    match v {
        Value::Number(n) => n.as_f64().ok_or_else(|| "float: 数が範囲外です".to_string()),
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::String(s) => py_float(s).ok_or_else(|| format!("could not convert string to float: {s:?}")),
        _ => Err("float() argument must be a string or a real number".into()),
    }
}

pub struct Resolver<'a> {
    stop: StopMinutes<'a>,
    work: WorkEstimate<'a>,
    stops: RefCell<HashMap<String, Option<f64>>>,
}

impl<'a> Resolver<'a> {
    pub fn new(stop: StopMinutes<'a>, work: WorkEstimate<'a>) -> Self {
        Self { stop, work, stops: RefCell::new(HashMap::new()) }
    }

    /// 予定の行（`kind`・`title`・`estimateMinutes`・`detail`）の見積。
    pub fn resolve(&self, row: &Value) -> Result<Value, String> {
        let est = get(row, "estimateMinutes");
        // 読めない見積は「上書き無し」と読む（1行で設備の予定ぜんぶを止めない・§9.898）
        if let Some(n) = to_float(est).ok().filter(|_| !est.is_null()) {
            return Ok(with_extras(n, "override"));
        }
        let kind = get(row, "kind").as_str().unwrap_or("");
        match kind {
            "コメント" => return Ok(with_extras(0.0, "comment")),
            "枠" => return Ok(with_extras(0.0, "frame")),
            "設備停止" => {
                let t = get(row, "title");
                let title = if truthy(t) { py_str(t) } else { String::new() };
                let cached = self.stops.borrow().get(&title).copied();
                let minutes = match cached {
                    Some(m) => m,
                    None => {
                        let m = (self.stop)(&title);
                        self.stops.borrow_mut().insert(title, m);
                        m
                    }
                };
                return Ok(match minutes {
                    Some(m) => with_extras(m, "stop-reason-master"),
                    None => with_extras(DEFAULT_ESTIMATE_MINUTES, "default"),
                });
            }
            _ => {}
        }
        let d = get(row, "detail");
        let detail = if truthy(d) { d.clone() } else { json!({}) };
        let r = (self.work)(&detail);
        let source = match get(&r, "basis").as_str() {
            Some("equipment") | Some("pooled") => "model",
            Some("equipment-standard") => "equipment-standard",
            _ => "default",
        };
        let f = get(&r, "factors");
        Ok(json!({
            "minutes": get(&r, "minutes"), "source": source, "low": get(&r, "low"), "high": get(&r, "high"),
            "sigmaLog": get(&r, "sigmaLog"), "base": get(&r, "base"), "factors": if truthy(f) { f.clone() } else { json!([]) },
        }))
    }
}
