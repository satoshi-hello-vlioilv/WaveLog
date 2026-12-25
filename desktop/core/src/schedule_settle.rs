//! 予定の「済んだ行の段」（P5(e)・§9.688）。
//!
//! 消した `backend/schedule_calc.py` の `_settle_rows`——始まった設備停止の終わり（§9.611）→ 時間的に終わった設備停止（§9.514・§9.643）→
//! 完了したロットより上の設備停止の時刻（§9.605）→ 時刻の登録を促す行（§9.514）——と、その材料（`entry_start_at`／`entry_end_at`・
//! 厳密モードの「あいだの設備停止」`_strict_between`・見積の比の分け方 `_strict_allocate`）を、同じ手順で答える。
//! 予定の行は JSON（`Value`）の並びで、**手順の途中で行を書き換える**（Python の辞書と同じ）。見積の分は呼び手が `minutes_of` で答える。
//! 「いま」と、保存の時刻の字（`at`）は引数（`at` が `None` なら書かない）。
//!
//! 時刻の字はタイムゾーンの無い形だけ読む（`schedule_state::parse_dt`）。

use crate::pyish::{py_str_or_empty, truthy};
use crate::schedule_state::{has_times, iso_minutes, minutes_delta, parse_dt, seconds_delta};
use chrono::{NaiveDateTime, Timelike};
use serde_json::{json, Map, Value};

pub const START_FLAG_FROM: &str = "開始判定";
pub const MANUAL_SOURCE_DONE: &str = "完了で自動";
pub const MANUAL_SOURCE_RUN: &str = "始めた停止の終わり";
pub const STOP_END_BY_ESTIMATE: &str = "予定の時間";
pub const STOP_END_BY_NEXT_WORK: &str = "次のロットの開始";
pub const STOP_END_BY_NEXT_STOP: &str = "次の設備停止の開始";
pub const STOP_START_BY_PREV: &str = "前の終わり";
pub const MANUAL_FROM_PREV_END: &str = "前のロットの終わり〜開始";
pub const MANUAL_END_FROM_ESTIMATE: &str = "見積";
pub const MANUAL_SOURCE_START: &str = "開始で自動";
pub const DONE_BY_RECORD_SHORT: &str = "測定の記録は完了していますが、作業時間（開始・終了）がそろっていません。";

/// 行の見積の分（呼び手が答える・空は 0）。
pub type MinutesOf<'a> = &'a dyn Fn(&Value) -> f64;

fn get<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(&Value::Null)
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    get(v, k).as_str().unwrap_or("")
}

fn set(e: &mut Value, k: &str, v: Value) {
    if let Some(o) = e.as_object_mut() {
        o.insert(k.into(), v);
    }
}

/// 時刻の字を読む（読めなければ `None`）。
fn dt_of(v: &Value) -> Option<NaiveDateTime> {
    parse_dt(v.as_str()?).ok().flatten()
}

fn or_empty_obj(v: &Value) -> Value {
    if truthy(v) {
        v.clone()
    } else {
        json!({})
    }
}

fn first_truthy<'a>(vs: &[&'a Value]) -> &'a Value {
    vs.iter().copied().find(|v| truthy(v)).unwrap_or(&Value::Null)
}

/// 始まった行の始まりの時刻（測定の実績 → 手で入れた時刻・完了突合の作業時間）。
pub fn entry_start_at(e: &Value) -> Option<NaiveDateTime> {
    let (a, m) = (or_empty_obj(get(e, "actual")), or_empty_obj(get(e, "manual")));
    dt_of(first_truthy(&[get(&a, "startAt"), get(&m, "startAt")]))
}

/// 終わった行の終わりの時刻（測定の実績 → 手で入れた時刻 → 完了突合の完了日時）。
pub fn entry_end_at(e: &Value) -> Option<NaiveDateTime> {
    let (a, m) = (or_empty_obj(get(e, "actual")), or_empty_obj(get(e, "manual")));
    dt_of(first_truthy(&[get(&a, "endAt"), get(&m, "endAt"), get(e, "finishedAt")]))
}

fn is_work_parent(e: &Value) -> bool {
    text(e, "kind") == "作業" && get(e, "parentId").is_null()
}

fn terminal(state: &str) -> bool {
    state == "完了" || state == "取消"
}

fn round_i(x: f64) -> i64 {
    x.round_ties_even() as i64
}

fn minutes_between(a: NaiveDateTime, b: NaiveDateTime) -> i64 {
    round_i((b - a).num_microseconds().expect("範囲内") as f64 / 1e6 / 60.0)
}

fn mdhm(dt: NaiveDateTime) -> String {
    dt.format("%m-%d %H:%M").to_string()
}

fn lot_of(e: &Value) -> String {
    py_str_or_empty(get(e, "lotNo"))
}

/// 時間的に終わったはずの設備停止を完了にする（後ろの作業ロットが始まった／固定した開始＋見積が過ぎた）。
pub fn settle_passed_stops(entries: &mut [Value], now: NaiveDateTime, minutes_of: MinutesOf) {
    let mut next_work: Option<usize> = None;
    for i in (0..entries.len()).rev() {
        let e = &entries[i];
        if !get(e, "parentId").is_null() {
            continue;
        }
        let kind = text(e, "kind");
        if kind == "作業" {
            if !truthy(get(e, "unplanned")) && text(e, "state") != "取消" {
                next_work = Some(i);
            }
            continue;
        }
        if kind != "設備停止" || terminal(text(e, "state")) || text(e, "state") == "着手" {
            continue;
        }
        if let Some(n) = next_work.filter(|&n| matches!(text(&entries[n], "state"), "着手" | "完了")) {
            let reason = format!("すぐ後ろのロット {} が始まっているので、この設備停止は終わっています。", lot_of(&entries[n]));
            let at = entry_start_at(&entries[n]);
            let e = &mut entries[i];
            set(e, "state", json!("完了"));
            set(e, "autoDone", json!(true));
            set(e, "doneReason", json!(reason));
            if let Some(at) = at {
                set(e, "passedAt", json!(iso_minutes(at)));
            }
            continue;
        }
        let fixed = if truthy(get(e, "fixedStart")) { dt_of(get(e, "fixedStart")) } else { None };
        if let Some(fixed) = fixed {
            let mins = minutes_of(e);
            if fixed + minutes_delta(mins) <= now {
                let reason = format!("固定した開始（{}）から見積{}分が過ぎています。", mdhm(fixed), round_i(mins));
                let e = &mut entries[i];
                set(e, "state", json!("完了"));
                set(e, "autoDone", json!(true));
                set(e, "doneReason", json!(reason));
            }
        }
    }
}

/// `target`（`planned` の中の位置）のすぐ上の作業ロットと、そのあいだの**時刻の無い**設備停止（並びの順）と、分け始める時刻。
/// 手で時刻を入れた設備停止が間にあれば、その終わりより後ろから分ける。戻り値の位置は `entries` の添字。
pub fn strict_between(entries: &[Value], planned: &[usize], target: usize) -> (Option<usize>, Vec<usize>, Option<NaiveDateTime>) {
    let (mut prev, mut between) = (None, Vec::new());
    for &i in planned[..target].iter().rev() {
        let e = &entries[i];
        if text(e, "kind") == "作業" && text(e, "state") != "取消" {
            prev = Some(i);
            break;
        }
        if text(e, "kind") == "設備停止" && text(e, "state") != "取消" {
            between.push(i);
        }
    }
    between.reverse();
    let timed = |i: &usize| {
        let e = &entries[*i];
        truthy(get(e, "manual")) || truthy(get(&or_empty_obj(get(e, "actual")), "startAt"))
    };
    let mut prev_end = prev.and_then(|p| entry_end_at(&entries[p]));
    for i in between.iter().filter(|i| timed(i)) {
        if let Some(t) = entry_end_at(&entries[*i]) {
            if prev_end.is_none_or(|p| t > p) {
                prev_end = Some(t);
            }
        }
    }
    let rest = between.into_iter().filter(|i| !timed(i)).collect();
    (prev, rest, prev_end)
}

/// 設備停止へ「前の終わり〜開始」を**見積の比で**分ける（最後はちょうど開始で終わる）。前の終わりが分からない・開始より後なら、
/// 開始から見積ぶん遡る。戻り値: （設備停止ごとの時刻の並び・出どころ）。
pub fn strict_allocate(
    entries: &[Value],
    stops: &[usize],
    prev_end: Option<NaiveDateTime>,
    start: NaiveDateTime,
    minutes_of: MinutesOf,
) -> (Vec<Value>, &'static str) {
    let mins: Vec<f64> = stops.iter().map(|&i| minutes_of(&entries[i]).max(0.0)).collect();
    let total: f64 = mins.iter().sum();
    let (origin, end_from) = match prev_end.filter(|p| *p <= start) {
        Some(p) => (p, MANUAL_FROM_PREV_END),
        None => (start - minutes_delta(total), MANUAL_END_FROM_ESTIMATE),
    };
    let gap = (start - origin).num_microseconds().expect("範囲内") as f64 / 1e6;
    let weights: Vec<f64> =
        if total > 0.0 { mins.iter().map(|m| m / total).collect() } else { vec![1.0 / stops.len() as f64; stops.len()] };
    let (mut out, mut acc, mut cur) = (Vec::new(), 0.0, origin);
    for (k, (&i, w)) in stops.iter().zip(&weights).enumerate() {
        acc += w;
        let mut en = if k + 1 < stops.len() {
            let t = origin + seconds_delta(gap * acc);
            t.with_second(0).and_then(|t| t.with_nanosecond(0)).expect("秒を 0 にできる")
        } else {
            start
        };
        if en < cur {
            en = cur;
        }
        out.push(json!({
            "id": get(&entries[i], "id"), "title": py_str_or_empty(get(&entries[i], "title")),
            "startAt": iso_minutes(cur), "endAt": iso_minutes(en), "minutes": minutes_between(cur, en), "endFrom": end_from,
        }));
        cur = en;
    }
    (out, end_from)
}

/// `strict_start_plan()` の設備停止1件 → `[手入力実績JSON]` の形。`at`（保存した時刻）は呼び手が渡す。
pub fn strict_stop_payload(stop: &Value, uid: &str, at: Option<&str>) -> Map<String, Value> {
    let mut m = Map::new();
    for k in ["startAt", "endAt", "endFrom", "minutes"] {
        m.insert(k.into(), get(stop, k).clone());
    }
    m.insert("source".into(), json!(MANUAL_SOURCE_START));
    m.insert("by".into(), json!(uid));
    m.insert("pc".into(), json!(""));
    if let Some(at) = at {
        m.insert("at".into(), json!(at));
    }
    m
}

/// 完了したロットより上の設備停止へ、前のロットの終わり〜このロットの開始を実際の時刻として入れる（時刻の無い停止だけ）。
pub fn settle_stop_times(entries: &mut [Value], minutes_of: MinutesOf, at: Option<&str>) {
    let planned: Vec<usize> =
        (0..entries.len()).filter(|&i| !truthy(get(&entries[i], "unplanned")) && get(&entries[i], "parentId").is_null()).collect();
    let mut done: Vec<usize> = planned
        .iter()
        .copied()
        .filter(|&i| is_work_parent(&entries[i]) && text(&entries[i], "state") == "完了" && entry_start_at(&entries[i]).is_some())
        .collect();
    done.sort_by_key(|&i| {
        let s = entry_start_at(&entries[i]);
        (s, entry_end_at(&entries[i]).or(s))
    });
    let ends: Vec<NaiveDateTime> = done.iter().filter_map(|&i| entry_end_at(&entries[i])).collect();
    for &ei in &done {
        let start = entry_start_at(&entries[ei]).expect("開始がある");
        let target = planned.iter().position(|&p| p == ei).expect("予定の中");
        let (prev, stops, mut prev_end) = strict_between(entries, &planned, target);
        if stops.is_empty() {
            continue;
        }
        if prev.is_some_and(|p| text(&entries[p], "state") != "完了" || entry_end_at(&entries[p]).is_none()) {
            continue;
        }
        if prev_end.is_none_or(|p| p > start) {
            prev_end = ends.iter().copied().filter(|t| *t <= start).max();
        }
        let (out, _) = strict_allocate(entries, &stops, prev_end, start, minutes_of);
        let reason = format!("後ろのロット {} が完了したので、あいだの時刻を入れました。", lot_of(&entries[ei]));
        for (&si, t) in stops.iter().zip(&out) {
            let mut pay = strict_stop_payload(t, "auto:完了で自動", at);
            pay.insert("source".into(), json!(MANUAL_SOURCE_DONE));
            let pay = Value::Object(pay);
            let st = &mut entries[si];
            set(st, "manual", pay.clone());
            set(st, "state", json!("完了"));
            set(st, "autoDone", json!(true));
            set(st, "doneReason", json!(reason));
            set(st, "stopTimesToSave", pay);
        }
    }
}

/// 「次の項目」を数える並び（表示順・親の作業と設備停止・取消と計画外を除く）。
pub fn chain_items(entries: &[Value]) -> Vec<usize> {
    (0..entries.len())
        .filter(|&i| {
            let e = &entries[i];
            get(e, "parentId").is_null()
                && !truthy(get(e, "unplanned"))
                && matches!(text(e, "kind"), "作業" | "設備停止")
                && text(e, "state") != "取消"
        })
        .collect()
}

/// 測定の記録（このアプリの測定画面）で終えた作業ロットの終わりの時刻。
fn measured_end(e: &Value) -> Option<NaiveDateTime> {
    let a = or_empty_obj(get(e, "actual"));
    if text(e, "kind") != "作業" || text(e, "state") != "完了" || !truthy(get(&a, "id")) || !truthy(get(&a, "endAt")) {
        return None;
    }
    entry_end_at(e)
}

/// 始まった設備停止の終わりを決める。`derive` のときは、表示順の前のロットを測定画面で終えた時刻からも始まったとみなす。
pub fn settle_started_stops(entries: &mut [Value], now: NaiveDateTime, minutes_of: MinutesOf, derive: bool, at: Option<&str>) {
    let items = chain_items(entries);
    for (k, &ei) in items.iter().enumerate() {
        let e = &entries[ei];
        if text(e, "kind") != "設備停止" || truthy(get(e, "manual")) || !matches!(text(e, "state"), "予定" | "着手") {
            continue;
        }
        let a = or_empty_obj(get(e, "actual"));
        let (mut t0, mut from) = (None, START_FLAG_FROM);
        if truthy(get(&a, "startAt")) {
            t0 = dt_of(get(&a, "startAt"));
        } else if derive && k > 0 {
            let next_work = items[k + 1..].iter().find(|&&x| text(&entries[x], "kind") == "作業");
            if next_work.is_none_or(|&x| text(&entries[x], "state") == "予定") {
                t0 = measured_end(&entries[items[k - 1]]);
                from = STOP_START_BY_PREV;
                if let Some(t) = t0 {
                    set(
                        &mut entries[ei],
                        "startFlagToSave",
                        json!({"at": iso_minutes(t), "by": format!("auto:{STOP_START_BY_PREV}"), "pc": ""}),
                    );
                }
            }
        }
        let Some(t0) = t0.filter(|t| *t <= now) else { continue };
        let mut ends: Vec<(NaiveDateTime, &str)> = Vec::new();
        let est_end = t0 + minutes_delta(minutes_of(&entries[ei]));
        if est_end <= now {
            ends.push((est_end, STOP_END_BY_ESTIMATE));
        }
        for &x in &items[k + 1..] {
            if let Some(xs) = entry_start_at(&entries[x]).filter(|xs| *xs >= t0) {
                ends.push((xs, if text(&entries[x], "kind") == "作業" { STOP_END_BY_NEXT_WORK } else { STOP_END_BY_NEXT_STOP }));
                break;
            }
        }
        let e = &mut entries[ei];
        let Some(&(end, why)) = ends.iter().min() else {
            let mut base = if truthy(&a) {
                a.as_object().cloned().unwrap_or_default()
            } else {
                json!({"id": "", "endAt": null, "status": "", "key": null}).as_object().cloned().unwrap_or_default()
            };
            base.insert("startAt".into(), json!(iso_minutes(t0)));
            base.insert("startFrom".into(), json!(from));
            set(e, "state", json!("着手"));
            set(e, "actual", Value::Object(base));
            continue;
        };
        let mut pay = Map::new();
        pay.insert("startAt".into(), json!(iso_minutes(t0)));
        pay.insert("endAt".into(), json!(iso_minutes(end)));
        pay.insert("endFrom".into(), json!(why));
        pay.insert("minutes".into(), json!(minutes_between(t0, end)));
        pay.insert("source".into(), json!(MANUAL_SOURCE_RUN));
        pay.insert("by".into(), json!(format!("auto:{MANUAL_SOURCE_RUN}")));
        pay.insert("pc".into(), json!(""));
        if let Some(at) = at {
            pay.insert("at".into(), json!(at));
        }
        let pay = Value::Object(pay);
        set(e, "manual", pay.clone());
        set(e, "actual", Value::Null);
        set(e, "state", json!("完了"));
        set(e, "autoDone", json!(true));
        set(e, "doneReason", json!(format!("始めた設備停止を「{why}」で終えました。")));
        set(e, "stopTimesToSave", pay);
    }
}

/// 測定の記録で完了したのに、その記録に作業時間がそろっていない行か（測定画面は確かめたうえで未記録のまま完了できる・§9.848）。
fn record_lacks_times(e: &Value) -> bool {
    let a = get(e, "actual");
    text(e, "kind") == "作業" && text(e, "state") == "完了" && truthy(get(a, "id")) && !has_times(a)
}

/// 時刻の登録を促す行と、入力の手がかり（`timesNeeded`・`timesHint`）。読めない時刻は Python では例外（ここでは `Err`）。
pub fn times_prompts(entries: &mut [Value], minutes_of: MinutesOf) -> Result<(), String> {
    let mut prev_end: Option<NaiveDateTime> = None;
    #[allow(clippy::needless_range_loop)] // 後ろで同じ行へ書き込む（読む借用と分けるため添字で回す）
    for i in 0..entries.len() {
        if !get(&entries[i], "parentId").is_null() {
            continue;
        }
        let e = &entries[i];
        let (a, man) = (or_empty_obj(get(e, "actual")), or_empty_obj(get(e, "manual")));
        let short = record_lacks_times(e);
        let needed = !truthy(&man) && (short || (truthy(get(e, "autoDone")) && !truthy(&a)));
        let mut hint = None;
        if needed {
            let mins = minutes_of(e);
            let strict = |v: &Value| -> Result<Option<NaiveDateTime>, String> {
                match v {
                    Value::String(s) => parse_dt(s),
                    _ => Err("fromisoformat: argument must be str".into()),
                }
            };
            let mut h =
                json!({"minutes": (format!("{mins:.1}").parse::<f64>().unwrap_or(mins)), "start": null, "startFrom": "", "end": null});
            let back = |t: NaiveDateTime| iso_minutes(t - minutes_delta(mins));
            if let Some(st) = dt_of(get(&a, "startAt")) {
                h["start"] = json!(iso_minutes(st));
                h["startFrom"] = json!("測定の記録の開始");
            } else if let Some(en) = dt_of(get(&a, "endAt")) {
                h["end"] = json!(iso_minutes(en));
                h["start"] = json!(back(en));
                h["startFrom"] = json!("測定の記録の終了から見積を引いた時刻");
            } else if truthy(get(e, "finishedAt")) {
                let fin = strict(get(e, "finishedAt"))?;
                if let Some(fin) = fin {
                    h["end"] = json!(iso_minutes(fin));
                    h["start"] = json!(back(fin));
                    h["startFrom"] = json!("完了突合の完了日時から見積を引いた時刻");
                }
            } else if truthy(get(e, "passedAt")) {
                let end = strict(get(e, "passedAt"))?.ok_or("passedAt")?;
                h["end"] = json!(iso_minutes(end));
                h["start"] = json!(back(end));
                h["startFrom"] = json!("すぐ後ろのロットの開始から見積を引いた時刻");
            } else if let Some(p) = prev_end {
                h["start"] = json!(iso_minutes(p));
                h["startFrom"] = json!("前の行の終わり");
            } else if truthy(get(e, "fixedStart")) {
                if let Some(fx) = strict(get(e, "fixedStart"))? {
                    h["start"] = json!(iso_minutes(fx));
                    h["startFrom"] = json!("固定した開始");
                }
            }
            hint = Some(h);
        }
        let end = entry_end_at(e);
        set(&mut entries[i], "timesNeeded", json!(needed));
        if needed && short {
            set(&mut entries[i], "doneReason", json!(DONE_BY_RECORD_SHORT));
        }
        if let Some(h) = hint {
            set(&mut entries[i], "timesHint", h);
        }
        if end.is_some() {
            prev_end = end;
        }
    }
    Ok(())
}

/// ② 済んだ行の段（この順で）: 始まった設備停止の終わり → 時間的に終わった設備停止 → 完了したロットより上の設備停止の時刻 → 時刻の登録を促す行。
pub fn settle_rows(entries: &mut [Value], now: NaiveDateTime, minutes_of: MinutesOf, at: Option<&str>) -> Result<(), String> {
    settle_started_stops(entries, now, minutes_of, true, at);
    settle_passed_stops(entries, now, minutes_of);
    settle_stop_times(entries, minutes_of, at);
    times_prompts(entries, minutes_of)
}
