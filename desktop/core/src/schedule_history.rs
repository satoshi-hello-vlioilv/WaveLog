//! 作業スケジュールの過去履歴 `GET /api/schedule/history`（§9.502・§9.784）。**読むだけ**。
//!
//! 材料は予定の表そのもの（別表を作らない）。`作業予定` は行を物理的に消さない——外した予定は `[有効]=0` で残るので、
//! 外した作業・終わって外した設備停止・申し送りも全部ここにある。**時刻は出どころつきで返す**（推測で埋めない）:
//!   * 作業 … 測定データの実績 → 手で入れた時刻（§9.514）→ 保存した完了突合の完了日時 → 最後に行を変えた日時
//!   * 設備停止 … 手で入れた時刻。無ければ「入れた日時」「外した日時」「見積の分」（実際に止まった時間とは言わない）
//!   * 申し送り … 書いた日時 ／ 計画外の実績 … 測定データの開始〜終了
//!
//! 日付は**現場歴**（勤務の日付補正を当てた1日・§9.195）で束ねる。手で入れた時刻だけは画面から直せる（`timesEditable`・
//! 直す口は予定の更新）。消した Python の `schedule_history.py` の写しで、答えは凍結した試験表（`schedule_read`）で見張る。

use crate::match_io::{work_key, DbsResolve};
use crate::plan_estimate::Kit;
use crate::plan_service::{open, Env, Opened};
use crate::pyish::{py_str, py_str_or_empty, py_strip, truthy};
use crate::schedule_actuals::{match_actual, Index};
use crate::schedule_calendar::{resolve_shift_info, Row};
use crate::schedule_state::{
    derive_state, has_times, manual_times, parse_dt, saved_actual_source, MANUAL_END_FROM_INPUT, PLAN_TERMINAL_STATES,
};
use crate::schedule_unplanned::UNPLANNED_ID_PREFIX;
use crate::textnorm::{normalize_equipment_name, search_fold};
use crate::{schedule_repo as sr, Ask, Reply};
use chrono::{Duration, NaiveDate, NaiveDateTime};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

/// 1回に返す期間の上限（日）。予定の表は年単位で溜まるので青天井にしない。
const MAX_DAYS: i64 = 93;
/// 語で探すときに返す件数の上限（新しい順）。超えたら「もっと絞って」と言う。
const MAX_FOUND: usize = 500;
/// 1回に運ぶ明細の列の数・探す語の字の数の上限。
const MAX_KEYS: usize = 300;
const MAX_QUERY: usize = 100;

/// 区分（鍵・呼び名・一言）。語彙はここ1箇所で、並びは画面の札の並び。
const CATS: [(&str, &str, &str); 6] = [
    ("done", "完了", "作業が終わったロット（測定データ・完了突合）"),
    ("cancel", "取消", "取消にした作業"),
    ("removed", "外した作業", "予定から外した作業（行は残っています）"),
    ("stop", "設備停止", "入れて、外した（終わった）設備停止"),
    ("comment", "申し送り", "予定の中に書いた申し送り"),
    ("unplanned", "計画外の実績", "予定に無いまま測定したロット"),
];

type Entry = Map<String, Value>;

fn get<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(&Value::Null)
}

fn cats() -> Value {
    Value::Array(CATS.iter().map(|(k, l, n)| json!({"key": k, "label": l, "note": n})).collect())
}

/// 日時の字を読む。読めなければ無いもの（落ちない）。
fn dt(v: &Value) -> Option<NaiveDateTime> {
    parse_dt(py_strip(&py_str_or_empty(v))).ok().flatten()
}

fn iso(t: Option<NaiveDateTime>) -> Value {
    t.map_or(Value::Null, |t| json!(t.format("%Y-%m-%dT%H:%M:%S").to_string()))
}

fn minutes(a: Option<NaiveDateTime>, b: Option<NaiveDateTime>) -> Value {
    match (a, b) {
        (Some(a), Some(b)) if b >= a => {
            let us = (b - a).num_microseconds().unwrap_or(0);
            json!(crate::load_factor::round_to(us as f64 / 1e6 / 60.0, 1))
        }
        _ => Value::Null,
    }
}

fn put(e: &mut Entry, pairs: Value) {
    if let Value::Object(m) = pairs {
        e.extend(m);
    }
}

fn text(e: &Entry, k: &str) -> String {
    e.get(k).map(py_str_or_empty).unwrap_or_default()
}

/// 明細（仕掛の行の写し・200列ほど）から、画面が出す列だけを返す。全部運ぶと重い。
fn project(detail: &Value, keys: &[String]) -> Value {
    let kept = |k: &String| detail.get(k).filter(|v| !v.is_null() && v.as_str() != Some("")).map(|v| (k.clone(), v.clone()));
    Value::Object(keys.iter().filter_map(kept).collect())
}

/// 予定の表の1行と、読み解いた明細・当たった実績。
struct Line<'a> {
    r: Vec<Value>,
    detail: Value,
    actual: Option<&'a Value>,
    active: bool,
}

/// 予定の表の1行の共通部分。
fn base(l: &Line, keys: &[String], children: &[String]) -> Entry {
    let r = &l.r;
    let s = |i: usize| json!(py_str_or_empty(&r[i]));
    let updated = iso(dt(&r[16]));
    let mut e = Map::new();
    put(&mut e, json!({"id": r[0], "kind": s(3), "lotNo": s(4), "castingNo": s(6), "title": s(7), "remark": s(13)}));
    put(&mut e, json!({"createdBy": s(19), "createdPc": s(20), "createdAt": iso(dt(&r[15]))}));
    put(&mut e, json!({"updatedBy": s(17), "updatedPc": s(21), "updatedAt": updated}));
    put(&mut e, json!({"removed": !l.active, "removedAt": if l.active { Value::Null } else { updated.clone() }}));
    put(&mut e, json!({"estimateMinutes": r[10], "start": null, "end": null, "minutes": null, "minutesSource": ""}));
    put(&mut e, json!({"at": null, "atSource": "", "who": "", "recordId": null, "subText": "", "timesEditable": false, "endFrom": ""}));
    put(&mut e, json!({"detail": project(&l.detail, keys), "children": children}));
    e
}

/// 手で入れた時刻（§9.514）を当てる。当てたら真。
fn manual(e: &mut Entry, raw: &Value) -> bool {
    let Some(m) = manual_times(raw) else { return false };
    let (st, en) = (dt(get(&m, "startAt")), dt(get(&m, "endAt")));
    let from = Some(py_str_or_empty(get(&m, "endFrom"))).filter(|t| !t.is_empty()).unwrap_or(MANUAL_END_FROM_INPUT.into());
    // 開始・完了の打刻から自動で入った時刻を「手入力」と言わない（§9.882）
    let auto = Some(py_str_or_empty(get(&m, "source"))).filter(|t| !t.is_empty() && t != MANUAL_END_FROM_INPUT);
    let source = match auto {
        Some(t) => format!("自動（{t}）"),
        None if from == MANUAL_END_FROM_INPUT => "手入力（開始・終了）".into(),
        None => "手入力（開始・終わりは見積）".into(),
    };
    let by = Some(py_str_or_empty(get(&m, "by"))).filter(|t| !t.starts_with("auto:")).unwrap_or_default();
    put(e, json!({"start": iso(st), "end": iso(en), "minutes": minutes(st, en), "at": iso(st), "atSource": source}));
    put(e, json!({"who": by, "timesEditable": true, "endFrom": from}));
    true
}

/// 外した行がこの実績を持つか。**外す前に始まっていて、この設備の実績**のときだけ（入れ直した行・ほかの設備で作業した行にも
/// 同じ実績が当たるので、そのまま当てると同じ作業を2回数える・§9.502）。どちらの時刻も読めなければ当てない。
fn removed_owns(l: &Line, actual: &Value, target: &str) -> bool {
    let eq = normalize_equipment_name(get(actual, "equipment"));
    let began = dt(get(actual, "startAt")).or_else(|| dt(get(actual, "endAt")));
    // 比べるのは画面へ出す「外した日時」（秒まで）
    let removed = dt(&iso(dt(&l.r[16])));
    (eq.is_empty() || eq == target) && matches!((began, removed), (Some(b), Some(r)) if b <= r)
}

/// 時刻の手がかりが無いときの置き場: **最後に行を変えた日時**（出どころを言う）。
fn touched(e: &mut Entry) {
    let source = if e["removed"] == json!(true) { "外した日時" } else { "状態を変えた日時" };
    let at = e["updatedAt"].clone();
    put(e, json!({"at": at, "atSource": source}));
}

/// 作業の行。いまの予定に居る作業（予定・着手）は履歴ではない（`None`）。
fn work(mut e: Entry, l: &Line) -> Option<Entry> {
    let stored = py_str_or_empty(&l.r[11]);
    let state = if let Some(a) = l.actual {
        let (st, en) = (dt(get(a, "startAt")), dt(get(a, "endAt")));
        put(&mut e, json!({"start": iso(st), "end": iso(en), "minutes": minutes(st, en), "at": iso(st.or(en))}));
        put(&mut e, json!({"atSource": "測定データの実績", "who": py_str_or_empty(get(a, "createdBy")), "recordId": get(a, "id")}));
        let state = py_str_or_empty(&derive_state(&json!(stored), Some(a)));
        if state == "完了" && !has_times(a) {
            manual(&mut e, &l.r[23]); // 終えた記録に作業時間がそろっていなければ、人が入れた時刻（いまの予定の表と同じ・§9.847）
        }
        state
    } else if manual(&mut e, &l.r[23]) {
        if stored.is_empty() {
            "完了".into()
        } else {
            stored
        }
    } else if let Some(saved) = saved_actual_source(&l.r[22]).filter(|_| !PLAN_TERMINAL_STATES.contains(&stored.as_str())) {
        let (fin, name) = (iso(dt(get(&saved, "finishedAt"))), py_str_or_empty(get(&saved, "joinName")));
        let source = if name.is_empty() { "完了突合".to_string() } else { format!("完了突合（{name}）") };
        put(&mut e, json!({"end": fin, "at": fin, "atSource": source}));
        "完了".into()
    } else {
        stored
    };
    let cat = match state.as_str() {
        "完了" => "done",
        "取消" => "cancel",
        _ if !l.active => "removed",
        _ => return None,
    };
    e.insert("cat".into(), json!(cat));
    if !truthy(&e["at"]) {
        touched(&mut e);
    }
    Some(e)
}

/// 作業以外の行。いまの予定に居る設備停止・日付と直の枠（並びの目印）は `None`。
fn other(mut e: Entry, l: &Line, kit: &Kit) -> Result<Option<Entry>, String> {
    match text(&e, "kind").as_str() {
        "コメント" => {
            let at = e["createdAt"].clone();
            put(&mut e, json!({"cat": "comment", "at": at, "atSource": "書いた日時"}));
        }
        "設備停止" => {
            if l.active && !PLAN_TERMINAL_STATES.contains(&py_str_or_empty(&l.r[11]).as_str()) {
                return Ok(None);
            }
            let sub = |k: &str| py_strip(&py_str_or_empty(get(&l.detail, k))).to_string();
            let subs: Vec<String> = [sub("stopSub"), sub("stopSub2")].into_iter().filter(|s| !s.is_empty()).collect();
            put(&mut e, json!({"cat": "stop", "subText": subs.join("／"), "minutes": l.r[10]}));
            if manual(&mut e, &l.r[23]) {
                return Ok(Some(e));
            }
            if l.r[10].is_null() {
                // 分を持たずに入れた行は**いまの予定の画面と同じ見積**で数え、出どころを言う（空のままだと合計から黙って抜ける）
                let est = kit.resolve(&json!({"kind": "設備停止", "title": e["title"]}))?;
                let known = est["source"] == json!("stop-reason-master");
                let source = if known {
                    "停止理由の標準（いまのマスタ）"
                } else {
                    "既定の分（停止理由に標準が無い）"
                };
                put(&mut e, json!({"minutes": est["minutes"], "minutesSource": source}));
            }
            touched(&mut e);
        }
        _ => return Ok(None),
    }
    Ok(Some(e))
}

/// 予定に無いまま測定した実績。
fn unplanned(a: &Value, keys: &[String]) -> Entry {
    let (st, en) = (dt(get(a, "startAt")), dt(get(a, "endAt")));
    let basic = get(a, "basic");
    let s = |v: &Value| json!(py_str_or_empty(v));
    let mut e = Map::new();
    let id = format!("{UNPLANNED_ID_PREFIX}{}", py_str_or_empty(get(a, "id")));
    put(
        &mut e,
        json!({"id": id, "kind": "作業", "cat": "unplanned", "lotNo": s(get(basic, "lotNo")), "castingNo": s(get(basic, "castingNo"))}),
    );
    put(&mut e, json!({"title": "", "remark": "", "removed": false, "removedAt": null, "estimateMinutes": null, "minutesSource": ""}));
    for k in ["createdBy", "createdPc", "createdAt", "updatedBy", "updatedPc", "updatedAt"] {
        e.insert(k.into(), s(get(a, k)));
    }
    put(
        &mut e,
        json!({"start": iso(st), "end": iso(en), "minutes": minutes(st, en), "at": iso(st.or(en)), "atSource": "測定データの実績"}),
    );
    put(
        &mut e,
        json!({"who": s(get(a, "createdBy")), "recordId": get(a, "id"), "subText": "", "detail": project(basic, keys), "children": []}),
    );
    e
}

/// 空白で区切った語が**すべて**当たるか。見るのはロット番号・名称・内訳・備考・担当・端末・明細の値。
fn matches(e: &Entry, words: &[String]) -> bool {
    const PARTS: [&str; 10] =
        ["lotNo", "castingNo", "title", "subText", "remark", "who", "createdBy", "createdPc", "updatedBy", "updatedPc"];
    let mut parts: Vec<String> = PARTS.iter().map(|k| text(e, k)).collect();
    parts.push(e["children"].as_array().into_iter().flatten().map(py_str).collect::<Vec<_>>().join(" "));
    parts.extend(e["detail"].as_object().into_iter().flatten().map(|(_, v)| py_str(v)));
    parts.retain(|p| !p.is_empty());
    let all = search_fold(&json!(parts.join("\n")));
    words.iter().all(|w| all.contains(w.as_str()))
}

/// 予定の表と実績から、履歴になる行を全部組む（期間・語で絞る前）。
fn entries(shared: &Connection, master: &Connection, equipment: &str, index: &Index, keys: &[String]) -> Result<Vec<Entry>, String> {
    let (eq, target) = (json!(equipment), normalize_equipment_name(&json!(equipment)));
    let rows = sr::plan_rows(shared, &eq, true);
    // 子ロット（§9.83）は親の明細行。**親の1件に束ねる**
    let mut children: HashMap<i64, Vec<String>> = HashMap::new();
    let (kids, tops): (Vec<_>, Vec<_>) = rows.into_iter().partition(|r| !r[18].is_null());
    for r in &kids {
        children.entry(r[18].as_i64().unwrap_or(-1)).or_default().push(py_str_or_empty(&r[4]));
    }
    let mut lines: Vec<Line> = tops.into_iter().map(|r| line(r, index)).collect();
    // **実績1件は予定の行1本にだけ当たる**。いまの予定に居る行が先に取り、外した行は理由があるときだけ
    let key = |a: &Value| get(a, "key").to_string();
    let mut taken: HashSet<String> = lines.iter().filter(|l| l.active).filter_map(|l| l.actual.map(key)).collect();
    let kit = Kit::new(master, &eq, None);
    let mut out = Vec::new();
    for l in lines.iter_mut() {
        if let Some(a) = l.actual.filter(|_| !l.active) {
            if taken.contains(&key(a)) || !removed_owns(l, a, &target) {
                l.actual = None;
            } else {
                taken.insert(key(a));
            }
        }
        let kids = l.r[0].as_i64().and_then(|id| children.get(&id)).map_or(&[][..], Vec::as_slice);
        let e = base(l, keys, kids);
        let done = if text(&e, "kind") == "作業" { work(e, l) } else { other(e, l, &kit)? };
        out.extend(done);
    }
    let free =
        |a: &&Value| !taken.contains(&key(a)) && truthy(get(a, "startAt")) && normalize_equipment_name(get(a, "equipment")) == target;
    out.extend(index.iter().map(|x| &x.latest).filter(free).map(|a| unplanned(a, keys)));
    Ok(out)
}

fn line(r: Vec<Value>, index: &Index) -> Line<'_> {
    let detail = r[8].as_str().and_then(|t| serde_json::from_str::<Value>(t).ok()).filter(Value::is_object).unwrap_or(json!({}));
    let active = r[14].is_null() || truthy(&r[14]);
    let actual = (r[3].as_str() == Some("作業")).then(|| {
        let or = |k: &str, i: usize| if truthy(get(&detail, k)) { get(&detail, k).clone() } else { r[i].clone() };
        match_actual(index, &or("lotNo", 4), &or("castingNo", 6), get(&detail, "mfgMaterial"))
    });
    Line { actual: actual.flatten(), detail, active, r }
}

/// 期間・列・語（画面から）。
struct Want {
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    keys: Vec<String>,
    query: String,
    anywhere: bool,
}

fn want_of(args: &dyn Fn(&str) -> String) -> Want {
    let day = |k: &str| NaiveDate::parse_from_str(py_strip(&args(k)), "%Y-%m-%d").ok();
    let keys = match serde_json::from_str::<Value>(&args("keys")) {
        Ok(Value::Array(v)) => v.iter().take(MAX_KEYS).map(py_str).filter(|k| !k.is_empty()).collect(),
        _ => Vec::new(),
    };
    let query: String = py_strip(&args("q")).chars().take(MAX_QUERY).collect();
    let query = py_strip(&query).to_string();
    Want { from: day("from"), to: day("to"), keys, query, anywhere: args("scope") == "all" }
}

/// 期間を決める。無ければ「現場歴の今日」（夜中の3直は前の日）。長すぎれば終わりの側へ切り詰める（切ったかも返す）。
fn period(w: &Want, today: NaiveDate) -> (NaiveDate, NaiveDate, bool) {
    let to = w.to.or(w.from).unwrap_or(today);
    let from = w.from.unwrap_or(to);
    let (from, to) = if from > to { (to, from) } else { (from, to) };
    if (to - from).num_days() + 1 > MAX_DAYS {
        (to - Duration::days(MAX_DAYS - 1), to, true)
    } else {
        (from, to, false)
    }
}

/// 履歴の本文。**`days` は期間に関係なく全日ぶん**（暦に件数を出す）、`undated` は日時の手がかりが無い記録の数（黙って落とさない）。
pub fn history(
    shared: &Connection,
    master: &Connection,
    index: &Index,
    now: NaiveDateTime,
    stale: bool,
    equipment: &str,
    args: &dyn Fn(&str) -> String,
) -> Result<Value, String> {
    let w = want_of(args);
    let (own, all): (Vec<Row>, Vec<Row>) = (sr::shift_rows(master, &json!(equipment))?, sr::shift_rows(master, &json!(""))?);
    let field = |t: NaiveDateTime| -> Result<(NaiveDate, Value), String> {
        let (name, off) = resolve_shift_info(&own, &all, Some(t))?;
        Ok(((t + Duration::days(off)).date(), name.unwrap_or(Value::Null)))
    };
    let shifts: Vec<String> = if own.is_empty() { &all } else { &own }.iter().map(|r| py_str(&r[2])).collect();
    let today = field(now)?.0;
    let (from, to, clipped) = period(&w, today);
    let words: Vec<String> = search_fold(&json!(w.query)).split_whitespace().map(String::from).collect();
    let searching = !w.query.is_empty();
    let mut days: Map<String, Value> = Map::new();
    let (mut out, mut undated) = (Vec::new(), 0);
    for mut e in entries(shared, master, equipment, index, &w.keys)? {
        let Some(at) = dt(&e["at"]) else {
            undated += 1;
            continue;
        };
        let (day, shift) = field(at)?;
        put(&mut e, json!({"fieldDate": day.to_string(), "shift": shift}));
        let counts = days.entry(day.to_string()).or_insert_with(|| json!({}));
        let cat = text(&e, "cat");
        counts[&cat] = json!(counts[&cat].as_i64().unwrap_or(0) + 1);
        let inside = from <= day && day <= to;
        if inside && !searching || searching && (w.anywhere || inside) && matches(&e, &words) {
            out.push(e);
        }
    }
    let found = if searching { out.len() } else { 0 };
    out.sort_by_cached_key(|e| (text(e, "at"), py_str(&e["id"])));
    if searching {
        out.drain(..found.saturating_sub(MAX_FOUND));
    }
    let clipped = clipped && !(searching && w.anywhere);
    Ok(json!({
        "ok": true, "configured": true, "equipment": equipment, "notes": notes(stale, clipped, from, to, &w.query, found),
        "entries": out, "days": days, "undated": undated, "shifts": shifts, "cats": cats(), "from": from.to_string(), "to": to.to_string(),
        "today": today.to_string(), "clipped": clipped, "query": w.query, "found": found,
    }))
}

/// 答えに付ける断り（古い写し・切り詰め・多すぎる）。
fn notes(stale: bool, clipped: bool, from: NaiveDate, to: NaiveDate, query: &str, found: usize) -> Vec<String> {
    let mut out = Vec::new();
    if stale {
        out.push("共有スケジュールを取り込めなかったため、直前の写しで出しています。".to_string());
    }
    if clipped {
        out.push(format!("1回に出せるのは{MAX_DAYS}日までです。{from}〜{to}を出しています。"));
    }
    if found > MAX_FOUND {
        out.push(format!("「{query}」に当たる記録は{found}件あります。新しい{MAX_FOUND}件を出しています（語を足すと絞れます）。"));
    }
    out
}

/// 引数を読んで答える。設備が無ければ 400、機能が設定されていなければ空の履歴。
pub fn answer(env: &dyn Env, args: &dyn Fn(&str) -> String) -> Result<(u16, Value), Reply> {
    let equipment = py_strip(&args("equipment")).to_string();
    if equipment.is_empty() {
        return Ok((400, json!({"error": "どの設備の履歴か指定してください(equipment)。"})));
    }
    let Some(Opened { shared, master, stale }) = open(env)? else {
        let empty = json!({"ok": true, "configured": false, "equipment": equipment, "entries": [], "days": {}, "undated": 0, "shifts": [],
                           "cats": cats(), "notes": []});
        return Ok((200, empty));
    };
    history(&shared, &master, &env.records().index, env.now(), stale, &equipment, args)
        .map(|v| (200, v))
        .map_err(|e| Reply::json(500, &json!({"error": format!("過去履歴を読めません: {e}")})))
}

/// `GET /api/schedule/history`。
pub fn history_get(ask: &Ask) -> Reply {
    let resolve = DbsResolve;
    let wk = work_key();
    let arg = |k: &str| crate::query::get(ask.query, k).unwrap_or_default();
    match answer(&crate::plan_live::Live::new(&resolve, &wk), &arg) {
        Ok((status, mut body)) => {
            crate::records_read::tell_missing(&mut body, py_strip(&arg("equipment")));
            Reply::json(status, &body)
        }
        Err(r) => r,
    }
}

#[cfg(test)]
mod tests {
    //! 履歴の約束（利用者の指示「設備停止も含んだ形で記録のすべてを残し、検索しやすいように」・§9.502）。値ごとの突き合わせは試験表。
    use super::*;

    const EQ: &str = "履歴試験設備";

    /// 作業予定の1行（鍵: 列名）。登録は 12/09 10:00。
    fn row(c: &Connection, id: i64, kind: &str, lot: &str, more: Value) {
        let mut m = json!({"予定ID": id, "設備名": EQ, "表示順": id, "種別": kind, "ロット番号": lot, "鋳造番号": "C", "状態": "予定", "有効": 1,
                           "登録日時": "2026-12-09 10:00:00", "更新日時": "2026-12-09 10:00:00", "登録者ID": "u_add",
                           "明細JSON": json!({"lotNo": lot, "castingNo": "C", "mfgMaterial": "A5052"}).to_string()});
        m.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default());
        let m = m.as_object().unwrap();
        let cols = m.keys().map(|k| format!("[{k}]")).collect::<Vec<_>>().join(",");
        let vals = m.values().map(|v| if v.is_i64() { v.to_string() } else { format!("'{}'", py_str(v)) }).collect::<Vec<_>>().join(",");
        c.execute_batch(&format!("INSERT INTO [作業予定] ({cols}) VALUES ({vals})")).unwrap();
    }

    fn record(id: &str, lot: &str, eq: &str, start: &str, end: &str) -> Value {
        let payload = json!({"basic": {"lotNo": lot, "castingNo": "C", "mfgMaterial": "A5052"}, "workTime": {"startAt": start, "endAt": end},
                             "settings": {"registeredEquipment": eq}, "createdBy": "tanaka", "status": "完了"});
        json!({"id": id, "payload": payload.to_string(), "updated_at": end})
    }

    /// 3交代（3直は日を跨ぐ・跨いだ後は前の日の現場歴）。
    fn dbs() -> (Connection, Connection) {
        let (c, m) = (Connection::open_in_memory().unwrap(), Connection::open_in_memory().unwrap());
        let cols = sr::PLAN_COLUMNS[1..].iter().map(|n| format!("[{n}]")).collect::<Vec<_>>().join(",");
        c.execute_batch(&format!("CREATE TABLE [作業予定] ([予定ID] INTEGER PRIMARY KEY,{cols})")).unwrap();
        crate::config_master::ensure_shift(&m).unwrap();
        m.execute_batch(
            "INSERT INTO [勤務体系マスタ] ([勤務体系ID],[適用設備],[名称],[表示順],[有効]) VALUES (1,'','3交代',10,-1);
             INSERT INTO [勤務区分マスタ] ([勤務体系ID],[名称],[開始時刻],[終了時刻],[表示順],[有効],[日付補正]) VALUES
             (1,'1直','07:00','15:00',10,-1,NULL),(1,'2直','15:00','23:00',20,-1,NULL),(1,'3直','23:00','07:00',30,-1,-1);",
        )
        .unwrap();
        (c, m)
    }

    fn ask(c: &Connection, m: &Connection, recs: &[Value], now: &str, q: Value) -> Value {
        history(c, m, &crate::schedule_actuals::build_actual_index(recs), now.parse().unwrap(), false, EQ, &|k| {
            q[k].as_str().unwrap_or("").to_string()
        })
        .unwrap()
    }

    fn of(v: &Value, id: i64) -> Value {
        v["entries"].as_array().unwrap().iter().find(|e| e["id"] == json!(id)).cloned().unwrap_or(Value::Null)
    }

    const WIDE: [&str; 2] = ["2026-11-20", "2026-12-10"];
    const NOW: &str = "2026-12-10T10:00:00";

    #[test]
    fn every_record_is_in_the_history_and_nothing_else() {
        let (c, m) = dbs();
        let off = |at: &str| json!({"有効": 0, "更新日時": at});
        row(&c, 1, "作業", "H001", json!({}));
        row(&c, 2, "作業", "H002", json!({"状態": "取消"}));
        row(&c, 3, "作業", "H003", off("2026-12-09 12:00:00"));
        let mut stop = off("2026-12-09 13:00:00");
        stop.as_object_mut().unwrap().extend([
            ("見積分".to_string(), json!(30)),
            ("明細JSON".to_string(), json!(json!({"stopSub": "上刃", "stopSub2": "研磨済み"}).to_string())),
        ]);
        row(&c, 4, "設備停止", "", stop);
        row(&c, 5, "コメント", "", json!({"予定名称": "次は幅狭"}));
        row(
            &c,
            6,
            "作業",
            "H004",
            json!({"実績JSON": json!({"values": {"a": 1}, "finishedAt": "2026-12-05T11:00:00", "joinName": "前工程実績"}).to_string()}),
        );
        row(&c, 7, "設備停止", "", off("2026-12-05 11:00:00"));
        // 履歴に出さないもの: いまの予定・いまの設備停止・枠・子ロット
        row(&c, 8, "作業", "H006", json!({}));
        row(&c, 9, "設備停止", "", json!({}));
        row(&c, 10, "枠", "", json!({}));
        row(&c, 11, "作業", "H001-1", json!({"親予定ID": 1}));
        let recs = [
            record("R1", "H001", EQ, "2026-12-09T10:00:00", "2026-12-09T11:45:00"),
            record("R2", "H099", EQ, "2026-12-09T17:00:00", "2026-12-09T18:00:00"),
            record("R3", "H098", "ほかの設備", "2026-12-09T10:00:00", "2026-12-09T11:00:00"),
        ];
        let v = ask(&c, &m, &recs, NOW, json!({"from": WIDE[0], "to": WIDE[1], "keys": "[\"lotNo\"]"}));
        let got: Vec<String> =
            v["entries"].as_array().unwrap().iter().map(|e| format!("{}:{}", py_str(&e["id"]), text_of(&e["cat"]))).collect();
        let mut want = ["1:done", "2:cancel", "3:removed", "4:stop", "5:comment", "6:done", "7:stop", "actual:R2:unplanned"]
            .map(String::from)
            .to_vec();
        let mut sorted = got.clone();
        sorted.sort();
        want.sort();
        assert_eq!(sorted, want);
        assert_eq!(v["undated"], 0);
        let done = of(&v, 1);
        assert_eq!((&done["minutes"], &done["who"], &done["children"]), (&json!(105.0), &json!("tanaka"), &json!(["H001-1"])));
        assert_eq!(done["detail"], json!({"lotNo": "H001"}));
        let stop = of(&v, 4);
        assert_eq!((&stop["subText"], &stop["minutes"], &stop["start"]), (&json!("上刃／研磨済み"), &json!(30), &Value::Null));
        assert_eq!(of(&v, 6)["atSource"], "完了突合（前工程実績）");
        // 分を持たない設備停止も、いまの予定と同じ見積で数えて出どころを言う
        assert_eq!(of(&v, 7)["minutesSource"], "既定の分（停止理由に標準が無い）");
        assert!(of(&v, 7)["minutes"].as_f64().is_some_and(|x| x > 0.0));
        // 期間の外の日も暦の件数には数える
        let one = ask(&c, &m, &recs, NOW, json!({"from": "2026-12-05", "to": "2026-12-05"}));
        assert_eq!(one["entries"].as_array().unwrap().len(), 2);
        assert_eq!(one["days"], v["days"]);
        // 探す: 空白で区切った語は全部当たるもの・内訳・担当・全角。既定は期間の中だけ
        let ids = |q: &str, scope: &str| {
            let v = ask(&c, &m, &recs, NOW, json!({"q": q, "scope": scope, "keys": "[\"lotNo\"]"}));
            v["entries"].as_array().unwrap().iter().map(|e| py_str(&e["id"])).collect::<Vec<_>>()
        };
        assert_eq!(ids("上刃 研磨", "all"), ["4"]);
        assert_eq!(ids("Ｈ００１", "all"), ["1"]);
        assert_eq!(ids("tanaka", "all"), ["1", "actual:R2"]);
        assert!(ids("上刃", "").is_empty());
    }

    fn text_of(v: &Value) -> String {
        py_str_or_empty(v)
    }

    /// 完了した測定の記録に作業時間がそろっていなければ、人が入れた時刻で出す（いまの予定の表と同じ・§9.847）。
    #[test]
    fn a_record_without_times_keeps_the_times_a_person_entered() {
        let (c, m) = dbs();
        let own = json!({"startAt": "2026-12-09T10:00", "endAt": "2026-12-09T11:00", "endFrom": "手入力", "by": "suzuki"}).to_string();
        for (id, lot) in [(1, "H001"), (2, "H002"), (3, "H003")] {
            row(&c, id, "作業", lot, json!({"状態": "完了", "手入力実績JSON": own}));
        }
        let recs = [
            record("R1", "H001", EQ, "", ""),
            record("R2", "H002", EQ, "2026-12-09T10:05:00", ""),
            record("R3", "H003", EQ, "2026-12-09T10:05:00", "2026-12-09T10:25:00"),
        ];
        let v = ask(&c, &m, &recs, NOW, json!({"from": WIDE[0], "to": WIDE[1]}));
        let got: Vec<Value> =
            [1, 2, 3].map(|i| of(&v, i)).iter().map(|e| json!([e["minutes"], e["recordId"], e["who"], e["timesEditable"]])).collect();
        assert_eq!(json!(got), json!([[60.0, "R1", "suzuki", true], [60.0, "R2", "suzuki", true], [20.0, "R3", "tanaka", false]]));
    }

    /// 自動で入った設備停止の時刻を「手入力」と言わない（§9.882）。
    #[test]
    fn times_set_by_the_machine_are_not_called_manual() {
        let (c, m) = dbs();
        let t = |source: &str, by: &str| {
            let j = json!({"startAt": "2026-12-09T10:00", "endAt": "2026-12-09T10:30", "endFrom": "見積", "source": source, "by": by});
            json!({"状態": "完了", "手入力実績JSON": j.to_string()})
        };
        row(&c, 1, "設備停止", "", t("完了で自動", "auto:完了で自動"));
        row(&c, 2, "設備停止", "", t("手入力", "suzuki"));
        row(&c, 3, "設備停止", "", t("開始で自動", "tanaka"));
        let v = ask(&c, &m, &[], NOW, json!({"from": WIDE[0], "to": WIDE[1]}));
        let got: Vec<Value> = [1, 2, 3].map(|i| of(&v, i)).iter().map(|e| json!([e["atSource"], e["who"]])).collect();
        let want = json!([["自動（完了で自動）", ""], ["手入力（開始・終わりは見積）", "suzuki"], ["自動（開始で自動）", "tanaka"]]);
        assert_eq!(json!(got), want);
    }

    /// 期間を渡さなければ「現場歴の今日」（夜中の2時＝3直の途中は前の日）。長すぎる期間は切り詰めて言う。
    #[test]
    fn the_default_day_is_the_field_day_and_long_periods_are_clipped() {
        let (c, m) = dbs();
        let v = ask(&c, &m, &[], "2026-12-10T02:00:00", json!({}));
        assert_eq!((&v["from"], &v["to"], &v["today"]), (&json!("2026-12-09"), &json!("2026-12-09"), &json!("2026-12-09")));
        let v = ask(&c, &m, &[], NOW, json!({"from": "2026-01-01", "to": "2026-12-10"}));
        assert_eq!((&v["clipped"], &v["from"]), (&json!(true), &json!("2026-09-09")));
        assert_eq!(v["notes"].as_array().unwrap().len(), 1);
    }

    /// 実績1件は予定の行1本にだけ当たる（外して入れ直した行・ほかの設備へ移した行で、同じ作業を2回数えない）。
    #[test]
    fn one_record_belongs_to_one_row() {
        let (c, m) = dbs();
        let off = json!({"有効": 0, "更新日時": "2026-12-09 11:00:00"});
        row(&c, 1, "作業", "K007", off.clone());
        row(&c, 2, "作業", "K007", json!({}));
        row(&c, 3, "作業", "K008", off);
        let recs = [
            record("A", "K007", EQ, "2026-12-09T12:00:00", "2026-12-09T13:00:00"),
            record("B", "K008", "ほかの設備", "2026-12-09T10:00:00", "2026-12-09T10:30:00"),
        ];
        let v = ask(&c, &m, &recs, NOW, json!({"from": WIDE[0], "to": WIDE[1]}));
        assert_eq!([1, 2, 3].map(|i| text_of(&of(&v, i)["cat"])), ["removed", "done", "removed"]);
        assert_eq!(of(&v, 2)["minutes"], 60.0);
        assert_eq!(v["entries"].as_array().unwrap().len(), 3);
    }
}
