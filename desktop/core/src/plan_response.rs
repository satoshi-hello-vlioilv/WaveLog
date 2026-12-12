//! 予定の応答（`GET /api/schedule/plan`）を組み立てる純粋な部分（P5(ac)・§9.712）。
//!
//! `backend/plan_response.py` と同じ手順で答える。共有の読み出し・実績を予定へ残す書込・端末の権限は
//! 呼び手が済ませて渡す（ここは何も読まない・書かない）。**まだ誰も呼ばない**。

use crate::lot_identity::Conf;
use crate::pyish::{py_float, py_str, truthy};
use crate::schedule_lookback::{HISTORY_DEFAULT, HISTORY_MODES};
use serde_json::{json, Map, Value};

pub const STALE_WARNING: &str = "スケジュールデータの取得に失敗したため、直前のローカルキャッシュを表示しています。";
pub const TIMES_DENIED: &str = "この端末では実際の時刻を入れられません。アクセス権限マスタで「スケジュール可否」を可にするか、「現場段取り」でこの設備を持たせると入れられます（スケジュールモードの端末なら入れられます）。";
pub const DEFAULT_HISTORY_HOURS: f64 = 8.0;
pub const MAX_HISTORY_HOURS: f64 = 24.0 * 90.0;

/// 運用モードの語彙（鍵・呼び名・一言）。`master_repo.RUN_MODES` と同じ。
const RUN_MODES: [(&str, &str, &str); 2] =
    [("normal", "通常", "どのロットからでも開始できます"), ("strict", "厳密", "一番上のロットからだけ開始します")];

const HISTORY_GROUPS: [(&str, &str); 5] =
    [("off", "出さない"), ("hours", "時間で"), ("days", "日で"), ("field", "現場の区切りで"), ("all", "すべて")];

/// `history_hours` の問い合わせ値。無い・読めないときは既定（`max(0, min(float, 2160))`・nan は 0）。
pub fn history_hours_arg(raw: Option<&str>) -> f64 {
    match raw.and_then(py_float) {
        Some(f) => {
            let m = if MAX_HISTORY_HOURS < f { MAX_HISTORY_HOURS } else { f }; // min(f, 上限): nan は f のまま
            if m > 0.0 {
                m
            } else {
                0.0
            }
        }
        None => DEFAULT_HISTORY_HOURS,
    }
}

/// 元データが変わったときの扱い。知らない値は自動。
pub fn sync_mode_of(raw: &Value) -> &'static str {
    let v = if truthy(raw) { py_str(raw) } else { String::new() };
    match crate::pyish::py_strip(&v).to_lowercase().as_str() {
        "confirm" => "confirm",
        _ => "auto",
    }
}

/// ロットの見分け方の応答の形（`lot_identity._read` の答え）。
pub fn conf_json(c: &Conf) -> Value {
    json!({"keys": c.keys, "pass": c.pass, "note": c.note, "isDefault": c.is_default})
}

fn history_modes() -> Value {
    Value::Array(
        HISTORY_MODES
            .iter()
            .map(|m| {
                let mut o = Map::new();
                o.insert("key".into(), json!(m.key));
                o.insert("group".into(), json!(m.group));
                o.insert("label".into(), json!(m.label));
                o.insert("hours".into(), m.hours.map_or(Value::Null, |h| json!(h)));
                if let Some(n) = m.note {
                    o.insert("note".into(), json!(n));
                }
                Value::Object(o)
            })
            .collect(),
    )
}

/// 呼び手が集めた材料。
pub struct Input<'a> {
    pub equipment: &'a str,
    /// `expand_plan` の答え。
    pub result: &'a Value,
    pub history: Option<&'a str>,
    pub history_hours: f64,
    pub revision: &'a Value,
    pub stale: bool,
    pub persist_note: &'a Value,
    pub lot_warning: &'a Value,
    pub finish_columns: &'a [String],
    /// `conf_json` の答え。
    pub lot_conf: &'a Value,
    pub sync_raw: &'a Value,
    pub times_ok: bool,
    pub timings: &'a Map<String, Value>,
    pub total_ms: f64,
}

/// Python の `round(x, 1)`（2進の厳密な値で丸め、ちょうど半分は偶数へ）。
fn round1(x: f64) -> f64 {
    format!("{x:.1}").parse().unwrap_or(x)
}

/// 応答の本体。`result['entries']` が配列でなければ Python は例外なので Err。
pub fn payload(i: &Input) -> Result<Value, String> {
    let res = i.result.as_object().ok_or("result が辞書ではありません")?;
    let entries = res.get("entries").ok_or("KeyError: 'entries'")?;
    let n = entries.as_array().ok_or("entries の長さを数えられません")?.len();
    let get = |k: &str| res.get(k).cloned().unwrap_or(Value::Null);
    let mut warnings: Vec<Value> = match res.get("warnings") {
        Some(Value::Array(a)) => a.clone(),
        _ => Vec::new(),
    };
    warnings.push(i.lot_warning.clone());
    warnings.retain(truthy);
    if i.stale {
        warnings.push(json!(STALE_WARNING));
    }
    if truthy(i.persist_note) {
        warnings.push(i.persist_note.clone());
    }
    let mut cols: Vec<String> = i.finish_columns.to_vec();
    for e in entries.as_array().into_iter().flatten() {
        if let Some(Value::Object(src)) = e.get("actualSource") {
            for k in src.keys() {
                if !cols.contains(k) {
                    cols.push(k.clone());
                }
            }
        }
    }
    let mut timings = i.timings.clone();
    if let Some(Value::Object(t)) = res.get("timings") {
        for (k, v) in t {
            timings.insert(k.clone(), v.clone());
        }
    }
    timings.insert("total".into(), json!(round1(i.total_ms)));
    timings.insert("rowCount".into(), json!(n));
    let times_ok = i.times_ok;
    let groups: Vec<Value> = HISTORY_GROUPS.iter().map(|(k, l)| json!({"key": k, "label": l})).collect();
    let modes: Vec<Value> = RUN_MODES.iter().map(|(k, l, n)| json!({"key": k, "label": l, "note": n})).collect();
    Ok(json!({
        "ok": true, "configured": true, "equipment": i.equipment, "entries": entries, "anchor": get("anchor"),
        "anchorRounded": get("anchorRounded"), "revision": i.revision, "loadFactor": get("loadFactor"),
        "historyHours": if i.history.is_some() { get("historyHours") } else { json!(i.history_hours) },
        "historyKey": get("historyKey"), "historyFrom": get("historyFrom"),
        "actualColumns": cols, "lotIdentity": i.lot_conf,
        "historyModes": history_modes(), "historyGroups": groups, "historyDefault": HISTORY_DEFAULT,
        "sourceSyncMode": sync_mode_of(i.sync_raw),
        "canEnterTimes": times_ok, "timesDenied": if times_ok { "" } else { TIMES_DENIED },
        "runMode": get("runMode"), "strictTop": get("strictTop"),
        "canSetRunMode": times_ok, "runModes": modes,
        "warnings": warnings, "timings": timings,
    }))
}
