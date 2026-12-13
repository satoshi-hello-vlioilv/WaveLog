//! 共有の予定の編集セッション（`backend/schedule_sync` の `acquire_session`・`take_over_session`・`release_session`・
//! `release_my_sessions` の**書く側**・§9.728）。設備ごとに「いま誰が編集しているか」を `schedule.sessions.json` に置く助言的な錠。
//!
//! **このファイルの書き手はここの1か所**（読む側——状態・一覧・書込の入口の確かめ——は Python のまま）。データ本体の整合は
//! 書込サイクル（`schedule_cycle`・錠と改訂番号）が最後の防御で、これは「同じ設備を2人が同時にいじり始めない」ための UX の安全策。
//! 共有の場所は呼び手が渡す。「いま」・合言葉・確かめの待ちは `Env` で受ける（試験で固定するため）。

use crate::master_lock::isoformat;
use crate::presence_files::parse_naive;
use crate::{atomic_io, error_reply, Ask, Reply};
use chrono::{Duration as Span, Local, NaiveDateTime};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const FILENAME: &str = "schedule.sessions.json";
/// 奪う・新しく取るときに、書いたあと読み直すまでの待ち（延長では待たない）。
pub const VERIFY_DELAY: Duration = Duration::from_millis(300);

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

fn own_or_free(entry: Option<&Value>, login: &str, pc: &str) -> bool {
    entry.is_none_or(|e| s(e, "login") == login && s(e, "pc") == pc)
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
    if sessions.get(equipment).is_some_and(|c| s(c, "login") == login && s(c, "pc") == pc) {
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

fn ttl(b: &Value) -> i64 {
    b.get("ttlSec").and_then(Value::as_i64).unwrap_or(90)
}

/// `POST /__core/schedule/session/acquire`（`{shared, equipment, login, pc, ttlSec}`）→ `{ok, expiresAt}`。
pub fn acquire_post(ask: &Ask) -> Reply {
    door(ask, |p, b, env| {
        acquire(p, &s(b, "equipment"), &s(b, "login"), &s(b, "pc"), ttl(b), env).map(|e| json!({"ok": true, "expiresAt": e}))
    })
}

/// `POST /__core/schedule/session/take-over`→ `{ok, expiresAt, takenFrom}`。
pub fn take_over_post(ask: &Ask) -> Reply {
    door(ask, |p, b, env| {
        take_over(p, &s(b, "equipment"), &s(b, "login"), &s(b, "pc"), ttl(b), env)
            .map(|(e, t)| json!({"ok": true, "expiresAt": e, "takenFrom": t}))
    })
}

/// `POST /__core/schedule/session/release`→ `{ok}`。
pub fn release_post(ask: &Ask) -> Reply {
    door(ask, |p, b, env| release(p, &s(b, "equipment"), &s(b, "login"), &s(b, "pc"), env).map(|()| json!({"ok": true})))
}

/// `POST /__core/schedule/session/release-mine`→ `{ok, released:[設備名]}`。
pub fn release_mine_post(ask: &Ask) -> Reply {
    door(ask, |p, b, env| release_mine(p, &s(b, "login"), &s(b, "pc"), env).map(|r| json!({"ok": true, "released": r})))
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
}
