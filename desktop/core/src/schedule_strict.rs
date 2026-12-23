//! 予定の行の「開始」「終了」と厳密モード（P5(f)・§9.689）。
//!
//! `backend/schedule_calc.py` の `start_flag`／`stop_skips`／`stop_skips_merge`／`_apply_start_flag`・厳密モードの一番上のロット
//! `strict_top`・開始の計画 `strict_start_plan`・行の「開始」「終了」の `progress_caps`／`progress_plan` を、同じ手順で答える。
//! 予定の行は JSON（`Value`）の並び。見積の分は呼び手の関数、「いま」と保存の時刻の字（`at`）は引数（`None` なら書かない）。
//! **まだ誰も呼ばない**。

use crate::pyish::{py_int_str, py_str, py_str_or_empty, truthy};
use crate::schedule_settle::{
    chain_items, entry_start_at, strict_allocate, strict_between, MinutesOf, MANUAL_FROM_PREV_END, START_FLAG_FROM,
};
use crate::schedule_state::{iso_minutes, manual_payload};
use chrono::{NaiveDateTime, Timelike};
use serde_json::{json, Map, Value};

fn get<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(&Value::Null)
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    get(v, k).as_str().unwrap_or("")
}

/// Python の `int(x)`（整数・小数・真偽・字）。読めなければ `None`（Python は例外）。
fn py_int_of(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().filter(|f| f.is_finite() && f.abs() < 9e15).map(|f| f.trunc() as i64)),
        Value::Bool(b) => Some(i64::from(*b)),
        Value::String(s) => py_int_str(s),
        _ => None,
    }
}

/// `[開始判定JSON]` を読む。無い・読めない・時刻が無いなら `None`。
pub fn start_flag(raw: &Value) -> Option<Value> {
    let s = raw.as_str().filter(|_| truthy(raw))?;
    let m: Value = serde_json::from_str(s).ok()?;
    (m.is_object() && truthy(get(&m, "at"))).then_some(m)
}

/// `[停止見送りJSON]` を読む → `[{stopId, prevId}]`。読めない・形の違う物は落とす。
pub fn stop_skips(raw: &Value) -> Vec<Value> {
    let Some(items) = raw.as_str().filter(|_| truthy(raw)).and_then(|s| serde_json::from_str::<Value>(s).ok()) else {
        return Vec::new();
    };
    let Some(items) = items.as_array() else { return Vec::new() };
    items
        .iter()
        .filter_map(|x| {
            let (s, p) = (py_int_of(x.get("stopId")?)?, py_int_of(x.get("prevId")?)?);
            Some(json!({"stopId": s, "prevId": p}))
        })
        .collect()
}

/// 見送りの並びへ1件を足す（`on`）・外す。同じ組は1つ。読めない鍵は断る。
pub fn stop_skips_merge(current: &[Value], stop_id: &Value, prev_id: &Value, on: bool) -> Result<Vec<Value>, String> {
    let (Some(sid), Some(pid)) = (py_int_of(stop_id), py_int_of(prev_id)) else {
        return Err("見送る設備停止（停止理由ID）と前のロット（予定ID）を指定してください。".into());
    };
    let mut rest: Vec<Value> =
        current.iter().filter(|x| !(get(x, "stopId").as_i64() == Some(sid) && get(x, "prevId").as_i64() == Some(pid))).cloned().collect();
    if on {
        rest.push(json!({"stopId": sid, "prevId": pid}));
    }
    Ok(rest)
}

/// 開始判定を持つ予定の作業ロット・設備停止を着手にする。測定の実績（着手・完了）で決まった行は触らない。
pub fn apply_start_flag(entry: &mut Value, actual: &Value, raw: &Value) {
    let flag = start_flag(raw);
    let view = flag.as_ref().map(|f| json!({"at": get(f, "at"), "by": py_str_or_empty(get(f, "by")), "pc": py_str_or_empty(get(f, "pc"))}));
    entry["startFlag"] = view.unwrap_or(Value::Null);
    let Some(flag) = flag else { return };
    if !matches!(text(entry, "kind"), "作業" | "設備停止") || !get(entry, "parentId").is_null() || text(entry, "state") != "予定" {
        return;
    }
    entry["state"] = json!("着手");
    let mut base = if truthy(actual) {
        actual.as_object().cloned().unwrap_or_default()
    } else {
        json!({"id": "", "endAt": null, "status": "", "key": null}).as_object().cloned().unwrap_or_default()
    };
    base.insert("startAt".into(), get(&flag, "at").clone());
    base.insert("startFrom".into(), json!(START_FLAG_FROM));
    entry["actual"] = Value::Object(base);
}

pub fn is_work_parent(e: &Value) -> bool {
    text(e, "kind") == "作業" && get(e, "parentId").is_null()
}

/// 作業中のロットがあって開始できないときの字。
pub fn busy_error(busy: &Value) -> String {
    format!(
        "{} {} が作業中です。測定画面で完了するか、実際の時刻を入れて終えてから開始してください。",
        if truthy(get(busy, "unplanned")) { "予定に無いロット" } else { "ロット" },
        text(busy, "lotNo")
    )
}

/// 厳密モードの「一番上のロット」。作業ロットが無ければ `None`。
pub fn strict_top(entries: &[Value]) -> Option<Value> {
    let ti =
        entries.iter().position(|e| is_work_parent(e) && !truthy(get(e, "unplanned")) && !matches!(text(e, "state"), "完了" | "取消"))?;
    let top = &entries[ti];
    let lot = py_str_or_empty(get(top, "lotNo"));
    let mut out = json!({"id": get(top, "id"), "lotNo": lot, "state": get(top, "state"), "startable": false, "reason": "", "busy": null});
    if let Some(bi) = entries.iter().position(|e| is_work_parent(e) && text(e, "state") == "着手") {
        let b = &entries[bi];
        let busy = json!({"id": get(b, "id"), "lotNo": py_str_or_empty(get(b, "lotNo")), "unplanned": truthy(get(b, "unplanned"))});
        out["reason"] = json!(if bi == ti { format!("ロット {lot} は作業中です。") } else { busy_error(&busy) });
        out["busy"] = busy;
        return Some(out);
    }
    if text(top, "state") != "予定" {
        out["reason"] = json!(format!("ロット {lot} は{}です。", py_str(get(top, "state"))));
        return Some(out);
    }
    out["startable"] = json!(true);
    Some(out)
}

/// 厳密モードで `target_id` を開始するときに書く物（純粋な関数）。
pub fn strict_start_plan(entries: &[Value], target_id: &Value, now: NaiveDateTime, minutes_of: MinutesOf) -> Value {
    let start = now.with_second(0).and_then(|t| t.with_nanosecond(0)).expect("秒を 0 にできる");
    let ti = entries.iter().position(|e| get(e, "id") == target_id && !truthy(get(e, "unplanned")));
    let top = strict_top(entries);
    let mut base = Map::new();
    for (k, v) in [
        ("ok", json!(false)),
        ("code", json!("")),
        ("error", json!("")),
        ("already", json!(false)),
        ("top", top.clone().unwrap_or(Value::Null)),
        ("start", json!(iso_minutes(start))),
        ("stops", json!([])),
        ("prev", Value::Null),
    ] {
        base.insert(k.into(), v);
    }
    let fail = |code: &str, error: String| {
        let mut m = base.clone();
        m.insert("code".into(), json!(code));
        m.insert("error".into(), json!(error));
        Value::Object(m)
    };
    let Some(ti) = ti.filter(|&i| is_work_parent(&entries[i])) else {
        return fail(
            "notPlanned",
            "このロットは作業スケジュールにありません。厳密モードでは、予定に入れて一番上へ並べてから開始します。".into(),
        );
    };
    let target = &entries[ti];
    if matches!(text(target, "state"), "着手" | "完了") {
        let mut m = base.clone();
        m.insert("ok".into(), json!(true));
        m.insert("already".into(), json!(true));
        return Value::Object(m);
    }
    if text(target, "state") == "取消" {
        return fail("cancelled", "このロットの予定は取り消されています。".into());
    }
    if let Some(top) = &top {
        if !get(top, "busy").is_null() {
            return fail("busy", busy_error(get(top, "busy")));
        }
    }
    let Some(top) = top.filter(|t| get(t, "id") == target_id) else {
        let name = base["top"].get("lotNo").map(py_str).unwrap_or_default();
        return fail("notTop", format!("厳密モードでは、一番上のロット（{name}）から開始します。このロットを始めるときは、作業スケジュールで一番上へ並べ替えてください。"));
    };
    if !truthy(get(&top, "startable")) {
        return fail("notStartable", py_str(get(&top, "reason")));
    }
    let planned: Vec<usize> =
        (0..entries.len()).filter(|&i| !truthy(get(&entries[i], "unplanned")) && get(&entries[i], "parentId").is_null()).collect();
    let pos = planned.iter().position(|&i| i == ti).expect("予定の中");
    let (prev, stops, prev_end) = strict_between(entries, &planned, pos);
    let (out, end_from) = strict_allocate(entries, &stops, prev_end, start, minutes_of);
    let prev_view = prev.map(|p| {
        let end = prev_end.filter(|_| end_from == MANUAL_FROM_PREV_END).map(iso_minutes);
        json!({"id": get(&entries[p], "id"), "lotNo": py_str_or_empty(get(&entries[p], "lotNo")), "endAt": end})
    });
    let mut m = base;
    m.insert("ok".into(), json!(true));
    m.insert("stops".into(), json!(out));
    m.insert("prev".into(), prev_view.unwrap_or(Value::Null));
    Value::Object(m)
}

/// 予定の行が「開始」「終了」を出すか。戻り値は `start`／`end`／空。
pub fn progress_caps(e: &Value) -> &'static str {
    if !get(e, "parentId").is_null() || truthy(get(e, "unplanned")) || !matches!(text(e, "kind"), "作業" | "設備停止") {
        return "";
    }
    let a = get(e, "actual");
    let state = text(e, "state");
    if text(e, "kind") == "設備停止" {
        if state == "予定" && !truthy(get(e, "manual")) {
            return "start";
        }
        return if state == "着手" { "end" } else { "" };
    }
    if state == "着手" && get(a, "startFrom").as_str() == Some(START_FLAG_FROM) && !truthy(get(a, "id")) {
        "end"
    } else {
        ""
    }
}

/// `datetime.isoformat()`（秒まで・小数があれば6桁）。
fn iso_full(t: NaiveDateTime) -> String {
    if t.nanosecond() == 0 {
        t.format("%Y-%m-%dT%H:%M:%S").to_string()
    } else {
        t.format("%Y-%m-%dT%H:%M:%S%.6f").to_string()
    }
}

/// 「開始」「終了」で書く物を決める（純粋な関数）。手入力の時刻が検めに通らないとき（Python は例外）は `Err`。
pub fn progress_plan(
    entries: &[Value],
    target_id: &Value,
    action: &str,
    now: NaiveDateTime,
    minutes_of: MinutesOf,
    at_text: Option<&str>,
) -> Result<Value, String> {
    let at = now.with_second(0).and_then(|t| t.with_nanosecond(0)).expect("秒を 0 にできる");
    let base = |ok: bool, error: String, flag: Value, manual: Value, next: Value| json!({"ok": ok, "error": error, "id": target_id, "action": action, "flag": flag, "manual": manual, "next": next});
    let fail = |e: &str| Ok(base(false, e.to_string(), Value::Null, Value::Null, Value::Null));
    if action != "start" && action != "end" {
        return fail("「開始」か「終了」を指定してください。");
    }
    let Some(ti) = entries.iter().position(|e| py_str(get(e, "id")) == py_str(target_id) && !truthy(get(e, "unplanned"))) else {
        return fail("指定の予定が見つかりません。");
    };
    let target = &entries[ti];
    if progress_caps(target) != action {
        let word = if action == "start" { "開始" } else { "終了" };
        return fail(&format!(
            "この行は{word}できません（いまは「{}」です）。表を読み直してから押してください。",
            py_str(get(target, "state"))
        ));
    }
    if action == "start" {
        return Ok(base(true, String::new(), json!({"at": iso_minutes(at)}), Value::Null, Value::Null));
    }
    let Some(start) = entry_start_at(target) else {
        return fail("始まりの時刻が分からないため終了できません。「時刻入力」で始まりと終わりを入れてください。");
    };
    let at = at.max(start);
    let mut pay = manual_payload(&json!(iso_full(start)), &json!(iso_full(at)), &json!(minutes_of(target)), "", "", now)?;
    if let (Some(t), Some(o)) = (at_text, pay.as_object_mut()) {
        o.insert("at".into(), json!(t));
    }
    let items = chain_items(entries);
    let nxt = items.iter().position(|&x| x == ti).and_then(|k| items.get(k + 1)).map(|&x| &entries[x]);
    let next = nxt
        .filter(|n| text(n, "kind") == "設備停止" && progress_caps(n) == "start" && !truthy(get(n, "startFlag")))
        .map_or(Value::Null, |n| json!({"id": get(n, "id"), "at": get(&pay, "endAt")}));
    Ok(base(true, String::new(), Value::Null, pay, next))
}
