//! 共有の予定の編集セッション（`backend/schedule_sync` の `acquire_session`・`take_over_session`・`release_session`・
//! `release_my_sessions` の**書く側**・§9.728）。設備ごとに「いま誰が編集しているか」を `schedule.sessions.json` に置く助言的な錠。
//!
//! **このファイルの書き手はここの1か所**。画面の口もここ（§9.791）で、Python に残るのは書込の入口の確かめ（読むだけ）。データ本体の整合は
//! 書込サイクル（`schedule_cycle`・錠と改訂番号）が最後の防御で、これは「同じ設備を2人が同時にいじり始めない」ための UX の安全策。
//! 画面の口は共有の場所と名乗りを自分で引く。`/__core/…`の口は呼び手が渡す。「いま」・合言葉・確かめの待ちは `Env` で受ける（試験で固定するため）。

use crate::master_http::{body_of, denied};
use crate::master_lock::isoformat;
use crate::presence_files::parse_naive;
use crate::pyish::{py_str_or_empty, py_strip};
use crate::{atomic_io, env, error_reply, master, paths, plan_live, plan_prep, Ask, Reply};
use chrono::{Duration as Span, Local, NaiveDateTime};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const FILENAME: &str = "schedule.sessions.json";
/// 奪う・新しく取るときに、書いたあと読み直すまでの待ち（延長では待たない）。
pub const VERIFY_DELAY: Duration = Duration::from_millis(300);
/// 編集セッションの長さ（秒）。画面は25秒ごとに延ばす。
pub const TTL_SEC: i64 = 90;
/// 終わるときに手放すのを待つ上限（越えたら期限で消えるのに任せる）。
const EXIT_BUDGET: Duration = Duration::from_secs(2);
/// ほかの端末が持っているとき、画面がもう一度試すまでの長さ（秒）。
const RETRY_AFTER_SEC: i64 = 5;

pub struct Env<'a> {
    pub now: NaiveDateTime,
    pub token: String,
    /// 書いたあと読み直すまでの待ち（本番は眠る・試験は「その間に別の端末が書く」を作れる）。
    pub wait: &'a dyn Fn(),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Fail {
    /// 他の端末が持っている（設備・持ち主・端末）。
    Held {
        equipment: String,
        login: String,
        pc: String,
    },
    Error(String),
}

fn other<E: std::fmt::Display>(e: E) -> Fail {
    Fail::Error(e.to_string())
}

type Sessions = Map<String, Value>;

pub fn path_of(shared: &Path) -> PathBuf {
    shared.parent().map_or_else(|| PathBuf::from(FILENAME), |p| p.join(FILENAME))
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

fn read_raw(path: &Path) -> Sessions {
    match std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

/// 期限が切れていない（読める日時が「いま」より後の）辞書だけ残す。
fn prune(sessions: Sessions, now: NaiveDateTime) -> Sessions {
    sessions
        .into_iter()
        .filter(|(_, e)| e.is_object() && e.get("expires_at").and_then(Value::as_str).and_then(parse_naive).is_some_and(|t| t > now))
        .collect()
}

fn read_live(path: &Path, now: NaiveDateTime) -> Sessions {
    prune(read_raw(path), now)
}

/// 自分のものか（**人と端末の組**・名乗れない端末どうしの空も一致とみる・§9.211）。
fn mine(e: &Value, login: &str, pc: &str) -> bool {
    s(e, "login") == login && s(e, "pc") == pc
}

fn own_or_free(entry: Option<&Value>, login: &str, pc: &str) -> bool {
    entry.is_none_or(|e| mine(e, login, pc))
}

/// 一時名へ書いてから置き換える（読まれている最中は粘る）。
fn write(path: &Path, sessions: &Sessions, tag: &str) -> Result<(), Fail> {
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new("."))).map_err(other)?;
    let tmp = path.with_extension(format!("{tag}.tmp"));
    std::fs::write(&tmp, Value::Object(sessions.clone()).to_string()).map_err(other)?;
    let r = atomic_io::replace(&tmp, path, atomic_io::DEFAULT_BUDGET_SEC).map(|_| ()).map_err(other);
    if r.is_err() {
        atomic_io::unlink(&tmp, 0.5, true);
    }
    r
}

fn held(equipment: &str, got: Option<&Value>) -> Fail {
    let g = |k: &str| got.map(|e| s(e, k)).unwrap_or_default();
    Fail::Held { equipment: equipment.into(), login: g("login"), pc: g("pc") }
}

fn entry(login: &str, pc: &str, token: &str, acquired: String, expires: NaiveDateTime, taken_from: Value, taken_at: Value) -> Value {
    json!({"login": login, "pc": pc, "token": token, "acquired_at": acquired, "expires_at": isoformat(expires),
           "taken_from": taken_from, "taken_at": taken_at})
}

/// 取る（自分が持っていなければ新規・持っていれば延長＝ハートビート）。戻りは期限。
pub fn acquire(path: &Path, equipment: &str, login: &str, pc: &str, ttl_sec: i64, env: &Env) -> Result<String, Fail> {
    let mut sessions = read_live(path, env.now);
    let current = sessions.get(equipment).cloned();
    if !own_or_free(current.as_ref(), login, pc) {
        return Err(held(equipment, current.as_ref()));
    }
    let renewing = current.is_some();
    // 延長で監査の跡（誰から奪ったか）を消さない
    let cur = current.unwrap_or(Value::Null);
    let acquired =
        cur.get("acquired_at").and_then(Value::as_str).filter(|t| !t.is_empty()).map_or_else(|| isoformat(env.now), str::to_string);
    let carry = |k: &str| cur.get(k).cloned().unwrap_or(Value::Null);
    sessions.insert(
        equipment.into(),
        entry(login, pc, &env.token, acquired, env.now + Span::seconds(ttl_sec), carry("taken_from"), carry("taken_at")),
    );
    write(path, &sessions, &env.token)?;
    // 取り合いに負けていないか、書いてから待って読み直す（延長は取り合いが起きようがないので待たない）
    if !renewing {
        (env.wait)();
    }
    let live = read_live(path, env.now);
    match live.get(equipment) {
        Some(v) if s(v, "token") == env.token => Ok(s(v, "expires_at")),
        got => Err(held(equipment, got)),
    }
}

/// 持ち主を強制的に入れ替える（誰から奪ったかを残す・奪うときは必ず待って確かめる）。戻りは（期限・奪った相手）。
pub fn take_over(path: &Path, equipment: &str, login: &str, pc: &str, ttl_sec: i64, env: &Env) -> Result<(String, Value), Fail> {
    let mut sessions = read_live(path, env.now);
    let current = sessions.get(equipment).cloned();
    let taken_from = match &current {
        Some(c) if !own_or_free(Some(c), login, pc) => json!({"login": s(c, "login"), "pc": s(c, "pc")}),
        _ => Value::Null,
    };
    let taken_at = if taken_from.is_null() { Value::Null } else { json!(isoformat(env.now)) };
    sessions.insert(
        equipment.into(),
        entry(login, pc, &env.token, isoformat(env.now), env.now + Span::seconds(ttl_sec), taken_from.clone(), taken_at),
    );
    write(path, &sessions, &env.token)?;
    (env.wait)();
    let live = read_live(path, env.now);
    match live.get(equipment) {
        Some(v) if s(v, "token") == env.token => Ok((s(v, "expires_at"), taken_from)),
        got => Err(held(equipment, got)),
    }
}

/// 自分が持っている分だけ手放す（他の端末が上書きしていたら何もしない）。
pub fn release(path: &Path, equipment: &str, login: &str, pc: &str, env: &Env) -> Result<(), Fail> {
    let mut sessions = read_live(path, env.now);
    if sessions.get(equipment).is_some_and(|c| mine(c, login, pc)) {
        sessions.shift_remove(equipment);
        write(path, &sessions, &env.token)?;
    }
    Ok(())
}

/// 自分が持っている編集セッションを全部、1回の書き込みで手放す。戻りは手放した設備名（並べ替え済み）。
pub fn release_mine(path: &Path, login: &str, pc: &str, env: &Env) -> Result<Vec<String>, Fail> {
    let mut sessions = read_live(path, env.now);
    let mut mine: Vec<String> =
        sessions.iter().filter(|(_, v)| s(v, "login") == login && s(v, "pc") == pc).map(|(k, _)| k.clone()).collect();
    if mine.is_empty() {
        return Ok(mine);
    }
    for k in &mine {
        sessions.shift_remove(k);
    }
    write(path, &sessions, &env.token)?;
    mine.sort();
    Ok(mine)
}

// ---- 口 ---------------------------------------------------------------------------------------------

fn body(ask: &Ask) -> Value {
    serde_json::from_slice(ask.body).unwrap_or(Value::Null)
}

fn fail_json(e: &Fail) -> Value {
    match e {
        Fail::Held { equipment, login, pc } => json!({"ok": false, "kind": "held", "equipment": equipment, "login": login, "pc": pc}),
        Fail::Error(t) => json!({"ok": false, "kind": "error", "text": t}),
    }
}

/// 口の共通: 本文から（置き場・設備・名乗り・長さ）を取り、`f` を呼ぶ。
fn door(ask: &Ask, f: impl Fn(&Path, &Value, &Env) -> Result<Value, Fail>) -> Reply {
    let b = body(ask);
    let shared = s(&b, "shared");
    if shared.is_empty() {
        return error_reply(400, "bad_request", "shared が要ります。");
    }
    let sleep = || std::thread::sleep(VERIFY_DELAY);
    let env = Env { now: Local::now().naive_local(), token: crate::master_service::new_token(), wait: &sleep };
    match f(&path_of(Path::new(&shared)), &b, &env) {
        Ok(v) => Reply::json(200, &v),
        Err(e) => Reply::json(200, &fail_json(&e)),
    }
}

/// `POST /__core/schedule/session/check`（`{shared, equipment, login, pc}`）→ `{ok}`（自分が持つ・誰も持たない）か、
/// ほかの端末が持っていれば `{ok:false, kind:"held", …}`。予定を書く口（Python）の入口の確かめ。
pub fn check_post(ask: &Ask) -> Reply {
    door(ask, |p, b, env| {
        let (eq, live) = (s(b, "equipment"), read_live(p, env.now));
        match live.get(&eq) {
            got if own_or_free(got, &s(b, "login"), &s(b, "pc")) => Ok(json!({"ok": true})),
            got => Err(held(&eq, got)),
        }
    })
}

/// `POST /__core/schedule/session/release-mine`→ `{ok, released:[設備名]}`。
pub fn release_mine_post(ask: &Ask) -> Reply {
    door(ask, |p, b, env| release_mine(p, &s(b, "login"), &s(b, "pc"), env).map(|r| json!({"ok": true, "released": r})))
}

// ---- 画面の口（§9.791）--------------------------------------------------------------------------------

/// 自分が取ったことがあるか（終わるときに手放しに行くかを、共有を開かずに決める）。
static TOOK: AtomicBool = AtomicBool::new(false);

/// 編集セッションで操作を止めるか（既定は止めない・§9.291）。呼ぶたびに読み直すので、設定を変えたら次の巡回で効く。
fn blocking() -> bool {
    let cfg = env::root().map(|r| master::path_config(r, &paths::std_env)).unwrap_or_default();
    master::path_config_value(&cfg, "schedule_session_block").is_some_and(|v| v.trim().eq_ignore_ascii_case("on"))
}

fn no(status: u16, error: impl Into<String>) -> Reply {
    Reply::json(status, &json!({"error": error.into()}))
}

fn shared_sessions() -> Option<PathBuf> {
    plan_prep::place()?.shared.as_deref().map(path_of)
}

const WHICH: &str = "どの設備か指定してください(equipment)。";
const NOT_CONFIGURED: &str = "schedule_share_pathが未設定のため、スケジュール機能は無効です。";

/// 1件の答え（持ち主・期限・自分のものか）。
fn seen(e: &Value, login: &str, pc: &str) -> Map<String, Value> {
    let v = json!({"holderLogin": s(e, "login"), "holderPc": s(e, "pc"), "expiresAt": e["expires_at"], "mine": mine(e, login, pc)});
    v.as_object().cloned().unwrap_or_default()
}

/// 設備1つの状態。`path`が無ければ共有の予定が未設定。
pub fn status(path: Option<&Path>, equipment: &str, login: &str, pc: &str, now: NaiveDateTime) -> Value {
    let Some(path) = path else { return json!({"ok": true, "configured": false}) };
    match read_live(path, now).get(equipment) {
        None => json!({"ok": true, "configured": true, "held": false}),
        Some(e) => {
            let mut m = seen(e, login, pc);
            m.extend([("ok".into(), json!(true)), ("configured".into(), json!(true)), ("held".into(), json!(true))]);
            Value::Object(m)
        }
    }
}

/// いま生きている編集セッションの全部（在席の帯が読む・設備の名前の順）。
pub fn all(path: Option<&Path>, login: &str, pc: &str, blocking: bool, now: NaiveDateTime) -> Value {
    let me = json!({"loginId": login, "pcName": pc});
    let Some(path) = path else {
        return json!({"ok": true, "blocking": blocking, "configured": false, "sessions": [], "me": me});
    };
    let live = read_live(path, now);
    let mut names: Vec<&String> = live.keys().collect();
    names.sort();
    let row = |eq: &String| {
        let e = &live[eq];
        let mut m = seen(e, login, pc);
        let from = Some(e["taken_from"].clone()).filter(crate::pyish::truthy).unwrap_or(Value::Null);
        m.extend([("equipment".into(), json!(eq)), ("acquiredAt".into(), e["acquired_at"].clone()), ("takenFrom".into(), from)]);
        Value::Object(m)
    };
    let rows: Vec<Value> = names.into_iter().map(row).collect();
    json!({"ok": true, "blocking": blocking, "configured": true, "sessions": rows, "ttlSec": TTL_SEC, "me": me})
}

/// `GET /api/schedule/session-status?equipment=…`。
pub fn status_get(ask: &Ask) -> Reply {
    let eq = crate::query::get(ask.query, "equipment").unwrap_or_default();
    let (login, pc) = plan_live::me();
    match py_strip(&eq) {
        "" => no(400, WHICH),
        eq => Reply::json(200, &status(shared_sessions().as_deref(), eq, &login, &pc, Local::now().naive_local())),
    }
}

/// `GET /api/schedule/sessions`。
pub fn all_get(_ask: &Ask) -> Reply {
    let (login, pc) = plan_live::me();
    Reply::json(200, &all(shared_sessions().as_deref(), &login, &pc, blocking(), Local::now().naive_local()))
}

/// 書く口の共通: 書込ガード → 設備 → 共有の場所の順に確かめてから `f`。
fn change(ask: &Ask, endpoint: &str, f: impl Fn(&Path, &str, &str, &str, &Env) -> Reply) -> Reply {
    if let Some(r) = denied("schedule", endpoint) {
        return r;
    }
    let x = match body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let eq = x.get("equipment").map(py_str_or_empty).unwrap_or_default();
    let eq = py_strip(&eq);
    if eq.is_empty() {
        return no(400, WHICH);
    }
    let Some(path) = shared_sessions() else { return no(400, NOT_CONFIGURED) };
    let (login, pc) = plan_live::me();
    let sleep = || std::thread::sleep(VERIFY_DELAY);
    f(&path, eq, &login, &pc, &Env { now: Local::now().naive_local(), token: crate::master_service::new_token(), wait: &sleep })
}

/// 断りの答え。持ち主が居れば名指す（423）。
fn refused(e: Fail) -> (u16, Value) {
    match e {
        Fail::Error(t) => (500, json!({"error": t})),
        Fail::Held { equipment, login, pc } => {
            let or = |t: &str| if t.is_empty() { "?".to_string() } else { t.to_string() };
            let text = format!("{equipment}は{}@{}が編集中です。", or(&login), or(&pc));
            (423, json!({"error": text, "sessionLockedBy": {"loginId": login, "pcName": pc}}))
        }
    }
}

fn take(ask: &Ask, endpoint: &str) -> Reply {
    change(ask, endpoint, |path, eq, login, pc, env| {
        // 止めるかどうかも毎回答える（画面が既定を書き写さない）
        let (status, mut v) = match acquire(path, eq, login, pc, TTL_SEC, env) {
            Ok(until) => {
                TOOK.store(true, Ordering::Relaxed);
                (200, json!({"ok": true, "equipment": eq, "expiresAt": until}))
            }
            Err(e) => refused(e),
        };
        if status != 500 {
            v["blocking"] = json!(blocking());
        }
        if status == 423 {
            v["retryAfterSec"] = json!(RETRY_AFTER_SEC);
        }
        Reply::json(status, &v)
    })
}

/// `POST /api/schedule/session/acquire`（自分が持っていれば延長）。
pub fn take_post(ask: &Ask) -> Reply {
    take(ask, "schedule.session_acquire")
}

/// `POST /api/schedule/session/heartbeat`（acquire と同じ）。
pub fn heartbeat_post(ask: &Ask) -> Reply {
    take(ask, "schedule.session_heartbeat")
}

/// `POST /api/schedule/session/take-over`（強制的に引き継ぐ。奪われた側は次の延長で 423 になり、読み取り専用へ落ちる）。
pub fn seize_post(ask: &Ask) -> Reply {
    change(ask, "schedule.session_take_over", |path, eq, login, pc, env| match take_over(path, eq, login, pc, TTL_SEC, env) {
        Ok((until, from)) => {
            TOOK.store(true, Ordering::Relaxed);
            let text = format!("スケジュール編集権を引き継ぎました: {eq} <- {from} ({login}@{pc})");
            crate::mirror_service::app_log(crate::mirror_state::Level::Info, &text);
            Reply::json(200, &json!({"ok": true, "equipment": eq, "expiresAt": until, "takenFrom": from}))
        }
        Err(e) => {
            let (status, v) = refused(e);
            Reply::json(status, &v)
        }
    })
}

/// `POST /api/schedule/session/release`。**消せなくても断らない**（期限で消える）。
pub fn drop_post(ask: &Ask) -> Reply {
    let r = change(ask, "schedule.session_release", |path, eq, login, pc, env| {
        if let Err(Fail::Error(e)) = release(path, eq, login, pc, env) {
            let text = format!("スケジュール編集セッションの解放に失敗しました: {e}");
            crate::mirror_service::app_log(crate::mirror_state::Level::Warning, &text);
        }
        Reply::json(200, &json!({"ok": true}))
    });
    // 設備も置き場も無いなら、手放す物が無いだけ
    if r.status == 400 {
        return Reply::json(200, &json!({"ok": true}));
    }
    r
}

/// 窓が終わるとき: この端末が取った編集セッションを全部手放す。ふだんは画面が閉じる前に自分で返すので、これは届かなかった
/// ときの受け皿（Python の片付けは窓の入力が閉じた後で、もう口に届かない）。共有が遅くても閉じるのを待たせない。
pub fn release_at_exit() {
    if !TOOK.swap(false, Ordering::Relaxed) {
        return;
    }
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if let Some(path) = shared_sessions() {
            let (login, pc) = plan_live::me();
            let env = Env { now: Local::now().naive_local(), token: crate::master_service::new_token(), wait: &|| {} };
            let _ = release_mine(&path, &login, &pc, &env);
        }
        let _ = done.send(());
    });
    let _ = wait.recv_timeout(EXIT_BUDGET);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> NaiveDateTime {
        parse_naive(s).unwrap()
    }

    fn env(now: &str, token: &str) -> Env<'static> {
        Env { now: at(now), token: token.into(), wait: &|| {} }
    }

    fn file(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wl-sess-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        d.join("share").join(FILENAME)
    }

    fn live(p: &Path, now: &str) -> Sessions {
        read_live(p, at(now))
    }

    #[test]
    fn a_free_equipment_is_taken_renewed_and_kept_from_others() {
        let p = file("a");
        let t0 = "2026-12-13T10:00:00";
        let exp = acquire(&p, "EQ1", "a", "PC-A", 90, &env(t0, "t1")).unwrap();
        assert_eq!(exp, "2026-12-13T10:01:30");
        // 他の端末は持ち主を名指されて断られる
        let r = acquire(&p, "EQ1", "b", "PC-B", 90, &env("2026-12-13T10:00:10", "t2"));
        assert_eq!(r, Err(Fail::Held { equipment: "EQ1".into(), login: "a".into(), pc: "PC-A".into() }));
        // 別の設備は取れる
        assert!(acquire(&p, "EQ2", "b", "PC-B", 90, &env("2026-12-13T10:00:10", "t3")).is_ok());
        // 自分の延長は期限が伸びる・最初に取った時刻は変わらない
        let again = acquire(&p, "EQ1", "a", "PC-A", 90, &env("2026-12-13T10:00:30", "t4")).unwrap();
        assert_eq!(again, "2026-12-13T10:02:00");
        let l = live(&p, "2026-12-13T10:00:31");
        assert_eq!(s(&l["EQ1"], "acquired_at"), "2026-12-13T10:00:00");
        assert_eq!(l.len(), 2);
        // 期限が切れたら誰でも取れる
        assert!(acquire(&p, "EQ1", "b", "PC-B", 90, &env("2026-12-13T10:05:00", "t5")).is_ok());
        std::fs::remove_dir_all(p.parent().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn taking_over_records_whom_it_was_taken_from_and_a_renewal_keeps_the_trace() {
        let p = file("b");
        acquire(&p, "EQ1", "a", "PC-A", 90, &env("2026-12-13T10:00:00", "t1")).unwrap();
        let (_, from) = take_over(&p, "EQ1", "b", "PC-B", 90, &env("2026-12-13T10:00:20", "t2")).unwrap();
        assert_eq!(from, json!({"login": "a", "pc": "PC-A"}));
        // 奪われた側はもう取れない（持ち主が替わった）
        assert!(matches!(acquire(&p, "EQ1", "a", "PC-A", 90, &env("2026-12-13T10:00:30", "t3")), Err(Fail::Held { .. })));
        // 奪った側の延長で跡が消えない
        acquire(&p, "EQ1", "b", "PC-B", 90, &env("2026-12-13T10:00:40", "t4")).unwrap();
        let l = live(&p, "2026-12-13T10:00:41");
        assert_eq!(l["EQ1"]["taken_from"], json!({"login": "a", "pc": "PC-A"}));
        assert_eq!(s(&l["EQ1"], "taken_at"), "2026-12-13T10:00:20");
        // 自分の持っている設備を「奪う」と相手は無し（自分から奪ったと書かない）
        let (_, mine) = take_over(&p, "EQ1", "b", "PC-B", 90, &env("2026-12-13T10:00:45", "t6")).unwrap();
        assert!(mine.is_null());
        // 空きの設備を「奪う」と相手は無し
        let (_, none) = take_over(&p, "EQ9", "b", "PC-B", 90, &env("2026-12-13T10:00:50", "t5")).unwrap();
        assert!(none.is_null());
        std::fs::remove_dir_all(p.parent().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn release_only_gives_back_my_own_and_release_mine_writes_once() {
        let p = file("c");
        let n = "2026-12-13T10:00:00";
        for (eq, who, pc) in [("EQ1", "a", "PC-A"), ("EQ2", "a", "PC-A"), ("EQ3", "b", "PC-B")] {
            acquire(&p, eq, who, pc, 90, &env(n, "t")).unwrap();
        }
        // 他人の分は手放せない
        release(&p, "EQ3", "a", "PC-A", &env(n, "t")).unwrap();
        assert_eq!(live(&p, n).len(), 3);
        release(&p, "EQ1", "a", "PC-A", &env(n, "t")).unwrap();
        assert_eq!(live(&p, n).keys().collect::<Vec<_>>(), ["EQ2", "EQ3"]);
        // 全部手放す（自分の分だけ・並べ替え済み）。何も無ければ書かない
        acquire(&p, "EQ0", "a", "PC-A", 90, &env(n, "t")).unwrap();
        assert_eq!(release_mine(&p, "a", "PC-A", &env(n, "t")).unwrap(), ["EQ0", "EQ2"]);
        assert_eq!(live(&p, n).keys().collect::<Vec<_>>(), ["EQ3"]);
        assert!(release_mine(&p, "z", "PC-Z", &env(n, "t")).unwrap().is_empty());
        // 同じ人でも別の端末の分は手放さない（持ち主は人と端末の組）
        assert!(release_mine(&p, "b", "PC-OTHER", &env(n, "t")).unwrap().is_empty());
        assert_eq!(live(&p, n).len(), 1);
        std::fs::remove_dir_all(p.parent().unwrap().parent().unwrap()).ok();
    }

    /// 書いて待っている間に、ほぼ同時に取った別の端末が上書きしたら、読み直しで気づいて譲る（取った・奪ったの両方）。
    #[test]
    fn a_session_overwritten_during_the_wait_is_noticed() {
        let p = file("d");
        let n = "2026-12-13T10:00:00";
        let steal = || {
            let mut m = read_raw(&p);
            m.insert("EQ1".into(), entry("b", "PC-B", "theirs", isoformat(at(n)), at("2026-12-13T10:01:30"), Value::Null, Value::Null));
            write(&p, &m, "x").unwrap();
        };
        let e = Env { now: at(n), token: "mine".into(), wait: &steal };
        let r = acquire(&p, "EQ1", "a", "PC-A", 90, &e);
        assert_eq!(r, Err(Fail::Held { equipment: "EQ1".into(), login: "b".into(), pc: "PC-B".into() }));
        let r = take_over(&p, "EQ1", "c", "PC-C", 90, &Env { now: at(n), token: "mine2".into(), wait: &steal });
        assert!(matches!(r, Err(Fail::Held { ref login, .. }) if login == "b"), "{r:?}");
        // 延長は待たない（取り合いが起きようがない）ので、待ちの間の書き換えは見に行かない
        let r = acquire(&p, "EQ1", "b", "PC-B", 90, &Env { now: at(n), token: "again".into(), wait: &|| panic!("延長で待った") });
        assert!(r.is_ok());
        std::fs::remove_dir_all(p.parent().unwrap().parent().unwrap()).ok();
    }

    /// 画面の口の答え: 未設定・空き・自分の・ほかの端末の（奪った相手も）。
    #[test]
    fn the_answers_say_who_holds_it_and_whether_it_is_mine() {
        let p = file("e");
        let n = "2026-12-13T10:00:00";
        assert_eq!(status(None, "EQ1", "a", "PC-A", at(n)), json!({"ok": true, "configured": false}));
        assert_eq!(status(Some(&p), "EQ1", "a", "PC-A", at(n)), json!({"ok": true, "configured": true, "held": false}));
        let none = all(None, "a", "PC-A", true, at(n));
        assert_eq!((&none["configured"], &none["sessions"], &none["blocking"]), (&json!(false), &json!([]), &json!(true)));
        acquire(&p, "EQ2", "a", "PC-A", 90, &env(n, "t1")).unwrap();
        acquire(&p, "EQ1", "b", "PC-B", 90, &env(n, "t2")).unwrap();
        take_over(&p, "EQ1", "c", "PC-C", 90, &env(n, "t3")).unwrap();
        let st = |eq: &str, pc: &str| status(Some(&p), eq, "a", pc, at(n));
        assert_eq!((&st("EQ2", "PC-A")["mine"], &st("EQ2", "PC-X")["mine"]), (&json!(true), &json!(false)), "持ち主は人と端末の組");
        let v = all(Some(&p), "a", "PC-A", false, at("2026-12-13T10:01:00"));
        let rows = v["sessions"].as_array().unwrap();
        assert_eq!(rows.iter().map(|r| r["equipment"].as_str().unwrap()).collect::<Vec<_>>(), ["EQ1", "EQ2"], "名前の順");
        assert_eq!(
            (&rows[0]["holderLogin"], &rows[0]["mine"], &rows[0]["takenFrom"]),
            (&json!("c"), &json!(false), &json!({"login": "b", "pc": "PC-B"}))
        );
        assert_eq!(
            (&rows[1]["mine"], &rows[1]["takenFrom"], &rows[1]["expiresAt"]),
            (&json!(true), &Value::Null, &json!("2026-12-13T10:01:30"))
        );
        assert_eq!((&v["ttlSec"], &v["me"]), (&json!(90), &json!({"loginId": "a", "pcName": "PC-A"})));
        assert_eq!(all(Some(&p), "a", "PC-A", false, at("2026-12-13T10:01:30"))["sessions"], json!([]), "期限が切れたら出さない");
        let (code, why) = refused(held("EQ1", None));
        assert_eq!((code, &why["error"]), (423, &json!("EQ1は?@?が編集中です。")));
        std::fs::remove_dir_all(p.parent().unwrap().parent().unwrap()).ok();
    }
}
