//! 予定を書く口（`POST /api/schedule/plan/*` の7本・§9.792）。
//!
//! 1本の道を必ず通る: 門（切断・モード）→ 本文を読む → **書込役が別に居れば頼む** → 書込サイクルの中で決めて書く。
//! 書込役の受け口（[`crate::schedule_owner`]）が頼まれた書込も、[`DOORS`] の同じ関数へ入る——決まりを書き写さない。
//! 誰が・どの端末で・どのモードで書くかは [`Caller`] が運ぶ（ヘッダに載せないので、画面の口から名乗りを偽れない）。
//!
//! 約束:
//!   * 決めるのは**書込サイクルの中**（取り直した写しの上）。画面が見ていた並びで決めない
//!   * 断ったら1行も書かない。まとめ書込だけは、1件の失敗をその1件に留めて残りを書く（権限・編集中・並びの食い違いは全部止める）
//!   * 書込役へ頼めなければ自分で書き、そのことを `relayFallback` で画面へ言う

use crate::lot_equipment;
use crate::match_io::{work_key, DbsResolve};
use crate::plan_estimate::Kit;
use crate::plan_live::{self, Live};
use crate::plan_service::{self, Env};
use crate::plan_spec::{self, text};
use crate::pyish::{py_str_or_empty, truthy};
use crate::schedule_actuals::{match_actual, normalize_match_key, Index};
use crate::schedule_owner::{self, Relayed};
use crate::schedule_plan_write::{self as spw, id_of, ids_of, Who};
use crate::schedule_settle::{settle_passed_stops, settle_started_stops, MinutesOf};
use crate::{line_ops, master_guard, master_http, plan_prep, plan_response, schedule_cycle, schedule_plan, schedule_repo as sr};
use crate::{schedule_sessions, schedule_state, schedule_strict as strict, schedule_unplanned, Ask, Reply};
use chrono::{Local, NaiveDateTime};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::cell::RefCell;

type Body = Map<String, Value>;

/// 書く端末。画面からなら自分、書込役の受け口からなら頼んだ端末。
pub struct Caller {
    pub login: String,
    pub pc: String,
    pub mode: String,
    pub relayed: bool,
}

impl Caller {
    fn me() -> Caller {
        let (login, pc) = plan_live::me();
        Caller { login, pc, mode: crate::access_service::mode(), relayed: false }
    }

    fn flags(&self) -> Value {
        plan_live::flags_of(&json!(self.login), &json!(self.pc))
    }

    fn line_ops(&self, equipment: &Value) -> bool {
        line_ops::line_ops_decide(&self.mode, &self.flags(), equipment)
    }

    fn who(&self, x: &Body) -> Who {
        Who { uid: master_http::user_id_or(x, || self.login.clone()), pc: master_http::pc_name_or(x, &self.pc) }
    }
}

/// 1回の書込が持つもの: 書く端末と、仕掛・測定の記録・権限の読み先。読み先は**1回の書込で1つ**
/// （仕掛の索引を1度だけ作る。まとめ書込の1件ごとに作り直すと、12件で3秒を超えた・§9.792）。
struct Desk<'a> {
    caller: &'a Caller,
    live: &'a Live<'a>,
}

impl std::ops::Deref for Desk<'_> {
    type Target = Caller;
    fn deref(&self) -> &Caller {
        self.caller
    }
}

impl Desk<'_> {
    fn open(caller: &Caller, f: impl FnOnce(&Desk) -> Reply) -> Reply {
        let work = work_key();
        f(&Desk { caller, live: &Live::new(&DbsResolve, &work) })
    }
}

type Handler = fn(&Desk, &str, &Body) -> Reply;

/// 予定を書く口（道・門の名前・関数）。**書込役が頼まれて受けるのもこの表だけ**。
const DOORS: [(&str, &str, &str, Handler); 7] = [
    ("/api/schedule/plan/add", "schedule", "schedule.plan_add", add),
    ("/api/schedule/plan/update", "schedule", "schedule.plan_update", update),
    ("/api/schedule/plan/delete", "schedule", "schedule.plan_delete", delete),
    ("/api/schedule/plan/reorder", "schedule", "schedule.plan_reorder", reorder),
    ("/api/schedule/plan/batch", "schedule", "schedule.plan_batch", batch),
    ("/api/schedule/plan/start", "schedule_start", "schedule_start.plan_start", start),
    ("/api/schedule/plan/progress", "schedule_start", "schedule_start.plan_progress", progress),
];

fn door(path: &str) -> Option<&'static (&'static str, &'static str, &'static str, Handler)> {
    DOORS.iter().find(|d| d.0 == path)
}

/// 画面から。
pub fn post(ask: &Ask) -> Reply {
    let Some((path, bp, endpoint, run)) = door(ask.path) else { return no(404, "その口はありません。") };
    if let Some(r) = master_http::denied(bp, endpoint) {
        return r;
    }
    let x = match master_http::body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    // サーバーの決まった設備を、ブラウザがほかのサーバーから直すのは断る（書込役へ頼む前に・§9.838）
    crate::equip_servers::denied_body(&x).unwrap_or_else(|| Desk::open(&Caller::me(), |w| run(w, path, &x)))
}

/// 書込役の受け口から。受けない道なら `None`。
pub fn relayed(path: &str, x: &Body, w: Caller) -> Option<Reply> {
    let (path, bp, endpoint, run) = door(path)?;
    Some(match master_guard::relayed(bp, endpoint, &w.login, &w.pc) {
        Some(d) => master_http::refusal(d),
        None => Desk::open(&w, |w| run(w, path, x)),
    })
}

// ---- 断りと書込 ---------------------------------------------------------------------------------------

/// 書くのをやめる理由。
pub enum Stop {
    /// この1件ができない理由（400）。まとめ書込では、その1件だけの失敗にする。
    Item(String),
    /// 全部やめる（答えはこのまま返す）。
    All(Reply),
    Error(String),
}

fn no(status: u16, error: impl Into<String>) -> Reply {
    Reply::json(status, &json!({"error": error.into()}))
}

fn item<T>(t: &str) -> Result<T, Stop> {
    Err(Stop::Item(t.into()))
}

impl From<String> for Stop {
    fn from(e: String) -> Self {
        Stop::Error(e)
    }
}

impl From<rusqlite::Error> for Stop {
    fn from(e: rusqlite::Error) -> Self {
        Stop::Error(e.to_string())
    }
}

impl From<spw::Fail> for Stop {
    fn from(e: spw::Fail) -> Self {
        match e {
            spw::Fail::Value(t) => Stop::Item(t),
            spw::Fail::Db(t) => Stop::Error(t),
            // 顔ぶれは同じなのに並びが違う＝ほかの端末が先に並べ替えた。黙って上書きせず、誰が動かしたかも返す
            spw::Fail::Stale { order, uid, pc } => Stop::All(Reply::json(
                409,
                &json!({"error": STALE, "code": "reorderStale", "currentIds": order, "byLogin": uid, "byPc": pc}),
            )),
        }
    }
}

impl From<schedule_cycle::Fail> for Stop {
    fn from(e: schedule_cycle::Fail) -> Self {
        use schedule_cycle::Fail::*;
        Stop::All(match e {
            Held { login, pc, remaining } => Reply::json(
                423,
                &json!({"error": format!("編集中です: {login}@{pc}"), "lockedBy": {"loginId": login, "pcName": pc}, "retryAfterSec": remaining}),
            ),
            Conflict(rev) => {
                Reply::json(409, &json!({"error": "別の端末の変更と競合しました。最新の状態を読み直してください。", "revision": rev}))
            }
            Unavailable(t) => no(503, t),
        })
    }
}

impl Stop {
    fn reply(self) -> Reply {
        match self {
            Stop::Item(t) => no(400, t),
            Stop::All(r) => r,
            Stop::Error(t) => no(500, t),
        }
    }
}

/// 書込役へ頼むか、自分の書込サイクルで `f` を当てる。成功の答えに書いたあとの改訂番号を付ける（画面はこれより古い読みを当てない）。
fn write(w: &Desk, path: &str, x: &Body, f: impl FnOnce(&Connection) -> Result<Value, Stop>) -> Reply {
    let mut fallback = None;
    // 頼まれたものを頼み返さない（目印が二重に見えると、互いを書込役と思い込んで往復し続ける）
    if !w.relayed {
        match schedule_owner::relay(path, x, w) {
            Relayed::Done(r) => return r,
            Relayed::Failed(why) => fallback = Some(why),
            Relayed::No => {}
        }
    }
    let Some(at) = plan_prep::place() else { return no(503, "アプリの置き場がまだ決まっていません。") };
    let Some(shared) = at.shared else { return no(400, schedule_sessions::NOT_CONFIGURED) };
    let place = schedule_cycle::place_of(&shared, &at.cache, &plan_prep::live_config());
    match schedule_cycle::run(&place, &w.login, &w.pc, &w.who(x).uid, f) {
        Err(stop) => stop.reply(),
        Ok((mut v, revision)) => {
            (v["ok"], v["revision"]) = (json!(true), json!(revision));
            if let Some(why) = fallback {
                (v["relayFallback"], v["relayNote"]) = (json!(true), json!(why));
                // 自分で書いたことを黙らない
            }
            Reply::json(200, &v)
        }
    }
}

// ---- 材料 -------------------------------------------------------------------------------------------

fn master() -> Result<Connection, String> {
    let d = crate::datasource::dbs().ok_or("マスタの置き場がまだ決まっていません。")?;
    crate::master::open(&d.master_path).map_err(|e| format!("マスタを開けません: {e}"))
}

fn plan_master() -> Result<Connection, spw::Fail> {
    master().map_err(spw::Fail::Db)
}

fn now() -> NaiveDateTime {
    Local::now().naive_local()
}

fn sec(t: NaiveDateTime) -> String {
    t.format("%Y-%m-%dT%H:%M:%S").to_string()
}

fn with(v: &Value, more: Value) -> Value {
    let mut m = v.as_object().cloned().unwrap_or_default();
    m.extend(more.as_object().cloned().unwrap_or_default());
    Value::Object(m)
}

/// 時刻を置く前の予定の状態（測定の実績・手で入れた時刻・開始判定・終わった設備停止・計画外の作業中）を組んで `f` へ渡す。
/// 「一番上のロット」と書く物は、画面と同じ段を同じ順で通した答えから決める。
fn with_states<T>(
    live: &dyn Env,
    mc: &Connection,
    c: &Connection,
    equipment: &str,
    now: NaiveDateTime,
    f: impl FnOnce(&[Value], MinutesOf, &Index) -> Result<T, Stop>,
) -> Result<T, Stop> {
    let eq = json!(equipment);
    let records = live.records();
    let (index, defs) = (&records.index, live.finish_defs());
    let model = records.model(&eq, &live.stamp()).unwrap_or(None);
    let kit = Kit::new(mc, &eq, model.as_ref());
    let failed: RefCell<Option<String>> = RefCell::new(None);
    let minutes = |e: &Value| match kit.resolve(e) {
        Ok(v) => v["minutes"].as_f64().unwrap_or(0.0),
        Err(why) => {
            failed.borrow_mut().get_or_insert(why);
            0.0
        }
    };
    let mut rows = sr::plan_rows(c, &eq, false);
    rows.iter_mut().for_each(|r| [15, 16].into_iter().for_each(|i| r[i] = sr::datetime_text(&r[i])));
    let (mut entries, matched) = schedule_plan::plan_entries(&rows, index, &live.conf(), &|d, p| live.lookup(d, p, &defs));
    settle_started_stops(&mut entries, now, &minutes, false, None); // 書いた事実だけで決める（後ろの始まりから起こさない）
    settle_passed_stops(&mut entries, now, &minutes);
    let (mut all, _) = schedule_unplanned::unplanned_entries(index, &eq, &matched, now, &Value::Null)?;
    all.append(&mut entries);
    let out = f(&all, &minutes, index)?;
    match failed.into_inner() {
        Some(why) => Err(Stop::Error(why)), // 見積が読めないまま決めた時刻を書かない
        None => Ok(out),
    }
}

/// 並べ替えてよい予定（実績と突き合わせて、まだ始まっていないもの）。
fn reorderable(live: &Live, c: &Connection, equipment: &str) -> Result<Vec<i64>, Stop> {
    let mc = master()?;
    let hours = plan_response::DEFAULT_HISTORY_HOURS;
    let v = plan_service::expand(live, c, &mc, &json!(equipment), &live.conf(), &live.finish_defs(), None, hours)?;
    let entries = v["entries"].as_array().into_iter().flatten();
    Ok(entries.filter(|e| truthy(&e["reorderable"])).filter_map(|e| e["id"].as_i64()).collect())
}

/// ほかの端末が編集中なら止める（止める設定のときだけ）。
fn check_session(w: &Desk, equipment: &str) -> Result<(), Stop> {
    schedule_sessions::blocked(equipment, &w.mode, &w.login, &w.pc).map_or(Ok(()), |r| Err(Stop::All(r)))
}

/// 更新・削除の相手の行（無ければ `None`。無いことは書く側が言う）。編集中の確かめもここで。
fn target(w: &Desk, c: &Connection, id: i64) -> Result<Option<Vec<Value>>, Stop> {
    let row = sr::plan_row(c, id);
    if let Some(r) = &row {
        check_session(w, crate::pyish::py_strip(&py_str_or_empty(&r[1])))?;
    }
    Ok(row)
}

fn id_in(x: &Body, what: &str) -> Result<(Value, i64), Stop> {
    match x.get("id").filter(|v| !v.is_null()) {
        None => Err(Stop::Item(format!("{what}対象の予定IDがありません。"))),
        Some(v) => Ok((v.clone(), id_of(v).unwrap_or(0))), // 予定でない番号（計画外の作業）は 0＝どの行でもない
    }
}

// ---- 1件ずつの操作（1本ずつの口とまとめ書込が同じ関数を通る）------------------------------------------------

/// 分割ありの親ロットにぶら下げる子ロット（ロット番号のある物だけ・分割の上限の9本まで）。
fn children(x: &Body) -> Vec<Value> {
    let raw = x.get("children").and_then(Value::as_array).into_iter().flatten().take(9).filter_map(Value::as_object);
    raw.filter(|c| !text(c, "lotNo").is_empty())
        .map(|c| {
            let detail = c.get("detail").filter(|d| d.is_object()).cloned().unwrap_or_else(|| json!({}));
            json!({"lotNo": text(c, "lotNo"), "inspectionNo": text(c, "inspectionNo"), "castingNo": text(c, "castingNo"), "detail": detail})
        })
        .collect()
}

fn add_op(w: &Desk, c: &Connection, x: &Body, who: &Who) -> Result<Value, Stop> {
    let equipment = text(x, "equipment");
    if equipment.is_empty() {
        return item(WHICH_ADD);
    }
    check_session(w, &equipment)?;
    let (kids, s) = (children(x), |k: &str| json!(text(x, k)));
    // 使用設備の予定に、ほかの設備のロットを入れない。予定へロットが入る道はここだけ
    let detail = x.get("detail").filter(|d| truthy(d)).cloned().unwrap_or_else(|| json!({}));
    let why = if text(x, "kind") == "作業" {
        lot_equipment::add_issue(w.live.lot_rows(), &json!(equipment), &s("kind"), &s("lotNo"), &detail, &s("castingNo"), &kids)
    } else {
        String::new()
    };
    if !why.is_empty() {
        return Err(Stop::Item(why));
    }
    let mut x = x.clone();
    x.insert("children".into(), json!(kids));
    Ok(json!({"id": plan_spec::add(c, &plan_master, who, &x)?}))
}

/// 見積の分（読めなければ空＝終了も入れてもらう）。
fn estimate(live: &Live, row: &[Value]) -> Value {
    let detail = row[8].as_str().and_then(|t| serde_json::from_str::<Value>(t).ok()).unwrap_or_else(|| json!({}));
    let Ok(mc) = master() else { return Value::Null };
    let model = live.records().model(&row[1], &live.stamp()).unwrap_or(None);
    let e = json!({"kind": row[3], "title": row[7], "estimateMinutes": row[10], "detail": detail});
    Kit::new(&mc, &row[1], model.as_ref()).resolve(&e).map(|v| v["minutes"].clone()).unwrap_or(Value::Null)
}

fn update_op(w: &Desk, c: &Connection, x: &Body, who: &Who) -> Result<Value, Stop> {
    let (said, id) = id_in(x, "更新")?;
    let row = target(w, c, id)?;
    let gone = || Stop::Item("指定の予定が見つかりません。".into());
    let mut n = 0;
    if x.contains_key("actualStart") {
        let row = row.as_ref().ok_or_else(gone)?;
        if w.mode == "edit" && !w.line_ops(&row[1]) {
            return Err(Stop::All(no(403, plan_response::TIMES_DENIED)));
        }
        let at = |k: &str| x.get(k).cloned().unwrap_or(Value::Null);
        let t = now();
        let pay = schedule_state::manual_payload(&at("actualStart"), &at("actualEnd"), &estimate(w.live, row), &who.uid, &who.pc, t);
        n += spw::set_manual_times(c, id, who, &with(&pay.map_err(Stop::Item)?, json!({"at": sec(t)})), false)?;
    }
    if let Some(f) = x.get("frame").filter(|f| f.is_object()) {
        n += plan_spec::set_frame(c, who, id, f)?;
    }
    // 空の字は「内訳なしへ戻す」。送っていないのとは違う
    if let Some(sub) = x.get("stopSubId") {
        n += plan_spec::set_stop_sub(c, &plan_master, who, id, sub)?;
    }
    if let Some(d) = x.get("detail").filter(|d| d.is_object()) {
        let (m, broken) = spw::merge_detail(c, id, who, d)?;
        if let Some(why) = broken {
            let t = format!("予定の明細JSONを読めない（空から組み直す・予定ID {id}）: {why}");
            crate::mirror_service::app_log(crate::mirror_state::Level::Warning, &t);
        }
        n += m;
    }
    if let Some(sk) = x.get("stopSkip").filter(|s| s.is_object()) {
        let cur = strict::stop_skips(&row.as_ref().ok_or_else(gone)?[25]);
        let next = strict::stop_skips_merge(&cur, &sk["stopId"], &sk["prevId"], sk["skip"] != json!(false)).map_err(Stop::Item)?;
        n += spw::set_stop_skips(c, id, who, &json!(next))?;
    }
    let fields: Body = FIELDS.iter().filter_map(|k| x.get(*k).map(|v| (k.to_string(), v.clone()))).collect();
    if !fields.is_empty() {
        n += spw::update(c, id, who, &fields)?;
    }
    if n == 0 {
        return item("指定の予定が見つからないか、更新項目がありません。");
    }
    Ok(json!({"id": said}))
}

fn delete_op(w: &Desk, c: &Connection, x: &Body, who: &Who) -> Result<Value, Stop> {
    let (said, id) = id_in(x, "削除")?;
    target(w, c, id)?;
    if spw::delete(c, id, who)? == 0 {
        return item("指定の予定が見つかりません。");
    }
    Ok(json!({"id": said}))
}

fn reorder_op(w: &Desk, c: &Connection, x: &Body, who: &Who) -> Result<Value, Stop> {
    let equipment = text(x, "equipment");
    if equipment.is_empty() {
        return item(WHICH_REORDER);
    }
    if let Some(r) = reorder_denied(w, &equipment) {
        return Err(Stop::All(r));
    }
    check_session(w, &equipment)?;
    let given = ["orderedIds", "planIds"].iter().find_map(|k| ids_of(x.get(*k)).filter(|v| !v.is_empty())).unwrap_or_default();
    let base = ids_of(x.get("baseOrderedIds")); // 掴む前に画面が見ていた並び（送られたときだけ見る）
    let n = spw::reorder(c, &equipment, &given, who, Some(&reorderable(w.live, c, &equipment)?), base.as_deref())?;
    Ok(json!({"equipment": equipment, "reordered": n}))
}

/// 編集モード（現場段取り）で並べ替えてよいのは、持っている設備だけ。
fn reorder_denied(w: &Desk, equipment: &str) -> Option<Reply> {
    if w.mode != "edit" {
        return None;
    }
    let f = w.flags();
    let ok = truthy(&f["canFieldReorder"]) && line_ops::field_reorder_equipment_allows(&f["fieldReorderEquipment"], &json!(equipment));
    (!ok).then(|| no(403, "この端末には、この設備の現場段取り(並べ替え)権限がありません。"))
}

const STALE: &str = "この設備の並び順は、ほかの端末が先に変更しています。最新の並びを読み直してから、もう一度お願いします。";
const WHICH_ADD: &str = "どの設備の予定か指定してください。";
const WHICH_REORDER: &str = "どの設備の並べ替えか指定してください。";
const FIELDS: [&str; 5] = ["estimateMinutes", "fixedStart", "remark", "state", "title"];
/// 編集モードの端末が触れない鍵（予定そのものを書き換える道にしない）。
const NOT_IN_EDIT: [&str; 9] = ["frame", "estimateMinutes", "fixedStart", "remark", "state", "title", "detail", "stopSubId", "stopSkip"];
const BATCH_MAX: usize = 200;

// ---- 口 ---------------------------------------------------------------------------------------------

fn add(w: &Desk, path: &str, x: &Body) -> Reply {
    if text(x, "equipment").is_empty() {
        return no(400, WHICH_ADD);
    }
    write(w, path, x, |c| add_op(w, c, x, &w.who(x)))
}

fn update(w: &Desk, path: &str, x: &Body) -> Reply {
    if let Err(s) = id_in(x, "更新") {
        return s.reply();
    }
    if w.mode == "edit" && (!x.contains_key("actualStart") || NOT_IN_EDIT.iter().any(|k| x.contains_key(*k))) {
        return no(403, "編集モードの端末で直せるのは、実際の時刻だけです。");
    }
    write(w, path, x, |c| update_op(w, c, x, &w.who(x)))
}

fn delete(w: &Desk, path: &str, x: &Body) -> Reply {
    if let Err(s) = id_in(x, "削除") {
        return s.reply();
    }
    write(w, path, x, |c| delete_op(w, c, x, &w.who(x)))
}

fn reorder(w: &Desk, path: &str, x: &Body) -> Reply {
    let equipment = text(x, "equipment");
    if equipment.is_empty() {
        return no(400, WHICH_REORDER);
    }
    if let Some(r) = reorder_denied(w, &equipment) {
        return r;
    }
    write(w, path, x, |c| reorder_op(w, c, x, &w.who(x)))
}

/// まとめ書込（§9.45）。書込サイクルは1回の固定費が大きいので、続けて打った操作を1サイクルで当てる。結果は送った順。
/// **スケジュールモードだけ**（追加・削除も運べるので、編集モードへ開くと「並べ替えだけ」の決まりを迂回できる）。
fn batch(w: &Desk, path: &str, x: &Body) -> Reply {
    let Some(ops) = x.get("ops").and_then(Value::as_array).filter(|o| !o.is_empty()) else {
        return no(400, "適用する操作がありません。");
    };
    if ops.len() > BATCH_MAX {
        return no(400, format!("一度にまとめられる操作は{BATCH_MAX}件までです。"));
    }
    write(w, path, x, |c| {
        let (who, empty) = (w.who(x), Map::new());
        let mut results = Vec::with_capacity(ops.len());
        for op in ops {
            let op = op.as_object().unwrap_or(&empty);
            c.execute_batch("SAVEPOINT [op]")?;
            let r = match text(op, "op").as_str() {
                "add" => add_op(w, c, op, &who),
                "update" => update_op(w, c, op, &who),
                "delete" => delete_op(w, c, op, &who),
                "reorder" => reorder_op(w, c, op, &who),
                other => Err(Stop::Item(format!("不明な操作です: {other}"))),
            };
            results.push(match r {
                Ok(v) => with(&json!({"ok": true}), v),
                Err(Stop::All(r)) => return Err(Stop::All(r)),
                // その1件が途中まで書いた分も残さない
                Err(Stop::Item(t) | Stop::Error(t)) => {
                    c.execute_batch("ROLLBACK TO [op]")?;
                    json!({"ok": false, "error": t})
                }
            });
            c.execute_batch("RELEASE [op]")?;
        }
        Ok(json!({"results": results}))
    })
}

// ---- 厳密モードの開始（§9.588）・行の「開始」「終了」（§9.611）---------------------------------------------

/// 開始するロットの予定の行（計画外を除く親の作業）。番号があればそれ、無ければ ロット番号＋鋳造番号＋製造材質
/// （実績の突き合わせと同じ読み方）、鍵が欠けていれば、ロット番号が1本だけ合うとき。
fn find_target(entries: &[Value], x: &Body) -> Option<Value> {
    let work: Vec<&Value> = entries.iter().filter(|e| strict::is_work_parent(e) && !truthy(&e["unplanned"])).collect();
    let id = x.get("id").map(py_str_or_empty).unwrap_or_default();
    if !id.is_empty() {
        return work.iter().find(|e| py_str_or_empty(&e["id"]) == id).map(|e| e["id"].clone());
    }
    let key = |k: &str| normalize_match_key(&json!(text(x, k)));
    let (lot, casting, material) = (key("lotNo"), key("castingNo"), key("mfgMaterial"));
    if lot.is_empty() {
        return None;
    }
    let of = |e: &Value, k: &str| normalize_match_key(if truthy(&e["detail"][k]) { &e["detail"][k] } else { &e[k] });
    let same: Vec<&&Value> = work.iter().filter(|e| of(e, "lotNo") == lot).collect();
    let exact = same.iter().find(|e| {
        !casting.is_empty()
            && !material.is_empty()
            && of(e, "castingNo") == casting
            && normalize_match_key(&e["detail"]["mfgMaterial"]) == material
    });
    exact.or(if same.len() == 1 { same.first() } else { None }).map(|e| e["id"].clone())
}

/// 開始してよいか・何を書くか（読むだけの下見も、書く直前の決め直しも同じ1本）。書かない。
pub fn decide_start(live: &dyn Env, mc: &Connection, c: &Connection, equipment: &str, x: &Body, now: NaiveDateTime) -> Result<Value, Stop> {
    with_states(live, mc, c, equipment, now, |entries, minutes_of, index| {
        let id = find_target(entries, x);
        // 予定に無くても、**既に始めた記録**（計画外の作業・前に開いた下書き）の続きは開ける。止めるのは「新しく始めること」
        let s = |k: &str| json!(text(x, k));
        if id.is_none() && match_actual(index, &s("lotNo"), &s("castingNo"), &s("mfgMaterial")).is_some() {
            return Ok(json!({"ok": true, "already": true, "top": strict::strict_top(entries), "id": null}));
        }
        let plan = strict::strict_start_plan(entries, id.as_ref().unwrap_or(&Value::Null), now, minutes_of);
        Ok(with(&plan, json!({"id": id})))
    })
}

/// 行の「開始」「終了」で何を書くか。書かない。
pub fn decide_progress(
    live: &dyn Env,
    mc: &Connection,
    c: &Connection,
    equipment: &str,
    id: &Value,
    action: &str,
    now: NaiveDateTime,
) -> Result<Value, Stop> {
    with_states(live, mc, c, equipment, now, |entries, minutes_of, _| {
        strict::progress_plan(entries, id, action, now, minutes_of, Some(&sec(now))).map_err(Stop::Item)
    })
}

fn start_refused(plan: &Value) -> Reply {
    Reply::json(409, &json!({"error": plan["error"], "code": plan["code"], "top": plan["top"], "strict": true}))
}

fn started_already(plan: &Value) -> Reply {
    Reply::json(200, &json!({"ok": true, "strict": true, "already": true, "top": plan["top"]}))
}

fn start(w: &Desk, path: &str, x: &Body) -> Reply {
    let equipment = text(x, "equipment");
    if equipment.is_empty() {
        return no(400, "設備名がありません（測定画面の「使用設備」を選んでください）。");
    }
    match master() {
        Err(e) => return no(500, e),
        // 通常モードの設備では何も書かない
        Ok(mc) if sr::equipment_run_mode(&mc, &json!(equipment)) != "strict" => {
            return Reply::json(200, &json!({"ok": true, "strict": false}))
        }
        Ok(_) => {}
    }
    // 断るなら錠を取る前に。頼まれた書込は、頼んだ端末が自分の写しで見てから来ている
    if !w.relayed {
        let seen = plan_service::try_open(w.live);
        let shared = match seen {
            Ok(Some(o)) => o.shared,
            other => {
                let why = other.err().unwrap_or_else(|| schedule_sessions::NOT_CONFIGURED.into());
                let t = format!("作業スケジュールを読めないため、厳密モードの開始を確かめられません: {why}");
                return Reply::json(503, &json!({"error": t, "strict": true}));
            }
        };
        match master().map_err(Stop::from).and_then(|mc| decide_start(w.live, &mc, &shared, &equipment, x, now())) {
            Err(s) => return s.reply(),
            Ok(p) if !truthy(&p["ok"]) => return start_refused(&p),
            Ok(p) if truthy(&p["already"]) => return started_already(&p),
            Ok(_) => {}
        }
    }
    write(w, path, x, |c| {
        let t = now();
        // 読んでから書くまでに、別の端末が開始・並べ替えをしているかもしれない
        let p = decide_start(w.live, &master()?, c, &equipment, x, t)?;
        if !truthy(&p["ok"]) {
            return Err(Stop::All(start_refused(&p)));
        }
        if truthy(&p["already"]) {
            return Err(Stop::All(started_already(&p))); // 書くことが無い
        }
        let (who, id) = (w.who(x), p["id"].as_i64().unwrap_or(0));
        spw::set_start_flag(c, id, &who, &json!({"at": p["start"], "by": who.uid, "pc": who.pc}))?;
        for st in p["stops"].as_array().into_iter().flatten() {
            let pay = crate::schedule_settle::strict_stop_payload(st, &who.uid, Some(&sec(t)));
            spw::set_manual_times(c, st["id"].as_i64().unwrap_or(0), &who, &with(&Value::Object(pay), json!({"pc": who.pc})), false)?;
        }
        Ok(json!({"strict": true, "id": p["id"], "startAt": p["start"], "stops": p["stops"], "prev": p["prev"]}))
    })
}

fn progress(w: &Desk, path: &str, x: &Body) -> Reply {
    let (equipment, action) = (text(x, "equipment"), text(x, "action"));
    let id = x.get("id").filter(|v| !v.is_null() && v.as_str() != Some(""));
    let Some(id) = id.filter(|_| !equipment.is_empty()) else { return no(400, "どの設備のどの行か指定してください。") };
    if !w.line_ops(&json!(equipment)) {
        return no(403, plan_response::TIMES_DENIED);
    }
    write(w, path, x, |c| {
        let (t, who) = (now(), w.who(x));
        let p = decide_progress(w.live, &master()?, c, &equipment, id, &action, t)?;
        if !truthy(&p["ok"]) {
            return Err(Stop::Item(py_str_or_empty(&p["error"])));
        }
        let (row, by) = (id_of(&p["id"]).unwrap_or(0), json!({"by": who.uid, "pc": who.pc}));
        if truthy(&p["flag"]) {
            spw::set_start_flag(c, row, &who, &with(&p["flag"], by.clone()))?;
        }
        if truthy(&p["manual"]) {
            spw::set_manual_times(c, row, &who, &with(&p["manual"], by.clone()), false)?;
        }
        if let Some(next) = id_of(&p["next"]["id"]) {
            spw::set_start_flag(c, next, &who, &with(&json!({"at": p["next"]["at"]}), by))?;
            // 終わりが次の設備停止の始まり
        }
        Ok(json!({"id": p["id"], "action": action, "manual": p["manual"], "next": p["next"], "flag": p["flag"]}))
    })
}

const RUN_MODE_DENIED: &str = "この端末では運用モードを切り替えられません。切り替えられるのは、この設備を並べ替えられる端末（スケジュールモード、またはアクセス権限マスタの「現場段取り」でこの設備を持つ端末）です。";

/// `POST /api/schedule/run-mode`: 運用モード（通常／厳密）を作業スケジュールから切り替える（§9.592）。その設備の全端末に効く
/// （設備マスタの1列）ので、共有の予定ではなくマスタの書込サイクルを通る。
pub fn run_mode_post(ask: &Ask) -> Reply {
    let x = match master_http::body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let (equipment, mode) = (text(&x, "equipment"), text(&x, "mode"));
    let endpoint = "schedule_start.run_mode_set";
    if let Some(r) = master_http::denied("schedule_start", endpoint) {
        return r;
    }
    if equipment.is_empty() {
        return no(400, "どの設備の運用モードか指定してください。");
    }
    if let Some(r) = crate::equip_servers::denied(&equipment) {
        return r;
    }
    if !Caller::me().line_ops(&json!(equipment)) {
        return no(403, RUN_MODE_DENIED);
    }
    let uid = master_http::user_id(&x);
    let r = master_http::write_in("schedule_start", endpoint, &uid, |c| {
        let n = crate::equipment_master::set_run_mode(c, &uid, &equipment, &mode)?;
        Ok(json!({"ok": true, "equipment": equipment, "runMode": mode, "updated": n}))
    });
    master_http::reply(r, "")
}
