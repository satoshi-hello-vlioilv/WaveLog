//! 共有マスタの書込サイクルの口（`/__core/master/*`・Python の呼び手が `core_call` で叩く・§9.673）。
//!
//! 状態（共有の元と手元の写しの場所・取ってある書込サイクル）はここの1か所が持つ。**どこを共有とみなすか**（`master_share_mode`・
//! 置き場の綴り）は呼び手が決めて`configure`で渡す（設定の読み出しまで移すのは次の小段）。ファイルと SQLite を動かすのは
//! [`crate::master_cycle`]（§9.672・Python と同じ答えを場面の表で確かめた物）。
//! 同じ端末の中の同時書込を1本にする（Python の`_write_lock`）は呼び手が持つ。ここは取ってある書込サイクルを番号で預かる。

use crate::master_cycle::{self as mc, Cycle, Env, Fail, Share};
use crate::{error_reply, paths, Ask, Reply};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// 確かめの待ち（クラウド同期は結果整合なので長く・ファイルサーバーは書いた直後に読み返せる）。Python の`LOCK_VERIFY_DELAY_*`。
pub const VERIFY_DELAY_CLOUD_SEC: f64 = 1.5;
pub const VERIFY_DELAY_NETWORK_SEC: f64 = 0.3;

#[derive(Default)]
struct State {
    share: Option<Share>,
    next_id: u64,
    cycles: HashMap<u64, Cycle>,
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(State { next_id: 1, ..State::default() }))
}

fn lock() -> std::sync::MutexGuard<'static, State> {
    state().lock().unwrap_or_else(|e| e.into_inner())
}

/// いま決めてある共有（共有でなければ`None`）。書き手が書込サイクルを使うための口（[`crate::master_write`]）。
pub fn current_share() -> Option<Share> {
    lock().share.clone()
}

fn body(ask: &Ask) -> Value {
    serde_json::from_slice(ask.body).unwrap_or(Value::Null)
}

fn text(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

/// 合言葉（32桁の16進）。時刻・プロセス・通し番号から作る（錠の持ち主を見分けるだけで、秘密ではない）。
pub fn new_token() -> String {
    use sha1::{Digest, Sha1};
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let h = Sha1::digest(format!("{nanos}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)).as_bytes());
    h.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// 本物の「いま」・合言葉・確かめの待ち。
pub fn live_env(share: &Share) -> Env {
    let hinted = !paths::cloud_sync_hint(&share.src.to_string_lossy()).is_empty();
    let sec = if hinted { VERIFY_DELAY_CLOUD_SEC } else { VERIFY_DELAY_NETWORK_SEC };
    Env { now: chrono::Local::now().naive_local(), token: new_token(), verify_delay: Duration::from_secs_f64(sec) }
}

fn fail_json(e: &Fail) -> Value {
    match e {
        Fail::Held { login, pc, remaining } => json!({"ok": false, "kind": "held", "login": login, "pc": pc, "remaining": remaining}),
        Fail::Unavailable(t) => json!({"ok": false, "kind": "unavailable", "text": t}),
        Fail::Other(t) => json!({"ok": false, "kind": "error", "text": t}),
    }
}

fn not_shared() -> Reply {
    Reply::json(200, &json!({"ok": false, "kind": "not_shared", "text": "共有のマスタではありません。"}))
}

/// 共有の元と手元の写しを決める（`mirror` が無ければ共有ではない）。起動のときに [`crate::startup`] が1回決める。
pub fn configure(src: PathBuf, mirror: Option<PathBuf>) {
    lock().share = mirror.map(|mirror| Share { src, mirror });
}

/// 網が一時の共有を渡す口（製品は起動のときに決める）。
pub fn configure_post(ask: &Ask) -> Reply {
    let b = body(ask);
    let src = text(&b, "src");
    let mirror = b.get("mirror").and_then(Value::as_str).filter(|s| !s.is_empty()).map(PathBuf::from);
    let mut s = lock();
    s.share = mirror.map(|m| Share { src: PathBuf::from(&src), mirror: m });
    Reply::json(200, &json!({"ok": true, "shared": s.share.is_some()}))
}

/// 状態（画面の共通設定・ログの「共有の状態」が読む）。
pub fn status_get(_ask: &Ask) -> Reply {
    let share = lock().share.clone();
    let Some(sh) = share else { return Reply::json(200, &json!({"shared": false})) };
    let lockst = crate::master_lock::lock_status(sh.read_lock().as_ref(), chrono::Local::now().naive_local());
    let rev = mc::read_revision(&sh.mirror, false).unwrap_or(0);
    Reply::json(
        200,
        &json!({"shared": true, "source": sh.src.to_string_lossy(), "mirror": sh.mirror.to_string_lossy(), "revision": rev,
                "lock": lockst, "pending": sh.pending().map(Value::Object).unwrap_or(Value::Null)}),
    )
}

/// 書込サイクルを始める（錠→送り直し→取り直し）。取れたら番号を返す。
pub fn begin_post(ask: &Ask) -> Reply {
    let b = body(ask);
    let Some(share) = lock().share.clone() else { return not_shared() };
    let env = live_env(&share);
    match Cycle::begin(&share, &text(&b, "login"), &text(&b, "pc"), &env) {
        Err(e) => Reply::json(200, &fail_json(&e)),
        Ok(cyc) => {
            let notice = cyc.notice.clone();
            let mut s = lock();
            let id = s.next_id;
            s.next_id += 1;
            s.cycles.insert(id, cyc);
            Reply::json(200, &json!({"ok": true, "id": id, "notice": notice}))
        }
    }
}

/// 書込サイクルを終える（変わっていれば番号を進めて共有へ押し出す）。錠は必ず返す。
pub fn end_post(ask: &Ask) -> Reply {
    let b = body(ask);
    let Some(cyc) = b.get("id").and_then(Value::as_u64).and_then(|id| lock().cycles.remove(&id)) else {
        return error_reply(404, "no_cycle", "その書込サイクルはありません。");
    };
    let env = live_env(&cyc.share_ref());
    let notice = cyc.notice.clone();
    match cyc.end(&text(&b, "uid"), &env) {
        Ok(pushed) => Reply::json(200, &json!({"ok": true, "pushed": pushed, "notice": notice})),
        Err(e) => {
            let mut v = fail_json(&e);
            v["notice"] = json!(mc::push_failed_note(&e));
            Reply::json(200, &v)
        }
    }
}

/// 押し出さずに錠だけ返す（途中で落ちた・断った後片付け）。
pub fn abort_post(ask: &Ask) -> Reply {
    if let Some(cyc) = body(ask).get("id").and_then(Value::as_u64).and_then(|id| lock().cycles.remove(&id)) {
        cyc.abort();
    }
    Reply::json(200, &json!({"ok": true}))
}

/// 共有 → 手元の写し（読む前の取り込み。変わっていなければ写さない）。失敗は理由を返す（呼び手は写しで続ける）。
pub fn refresh_post(ask: &Ask) -> Reply {
    let force = body(ask).get("force").map(crate::pyish::truthy).unwrap_or(false);
    let Some(share) = lock().share.clone() else { return Reply::json(200, &json!({"ok": true, "pulled": false})) };
    match share.pull(force, &new_token()) {
        Ok(p) => Reply::json(200, &json!({"ok": true, "pulled": p})),
        Err(e) => Reply::json(200, &fail_json(&e)),
    }
}

/// 起動時の最初の取り込み（書き出せていない変更があれば先に送り直す）。取り込んだら true。
pub fn first_pull() -> Result<bool, Fail> {
    let Some(share) = current_share() else { return Ok(false) };
    let env = live_env(&share);
    if share.pending().is_none() {
        return share.pull(true, &env.token);
    }
    let token = share.acquire_lock("", "", None, &env)?;
    let r = share.settle_pending(&env).and_then(|(settled, _)| if settled { Ok(true) } else { share.pull(true, &env.token) });
    share.release_lock(&token);
    r
}

/// 口 `POST /__core/master/startup`（網が最初の取り込みをもう一度走らせる）。
pub fn startup_post(_ask: &Ask) -> Reply {
    match first_pull() {
        Ok(p) => Reply::json(200, &json!({"ok": true, "pulled": p})),
        Err(e) => Reply::json(200, &fail_json(&e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(h: fn(&Ask) -> Reply, v: Value) -> Value {
        let body = serde_json::to_vec(&v).unwrap();
        let ask = Ask { method: "POST", path: "", query: "", headers: vec![], body: &body };
        serde_json::from_slice(&h(&ask).body).unwrap()
    }

    fn make_db(p: &std::path::Path, rows: &[(&str, &str)]) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let c = rusqlite::Connection::open(p).unwrap();
        c.execute("CREATE TABLE t (k TEXT PRIMARY KEY, v TEXT)", []).unwrap();
        for (k, v) in rows {
            c.execute("INSERT INTO t VALUES (?,?)", [k, v]).unwrap();
        }
    }

    /// 口の一巡: 共有でないと断る→決める→始める（錠）→終える（変更があれば押し出す）。状態は1か所なので1本の試験にまとめる。
    #[test]
    fn a_write_cycle_goes_through_the_doors() {
        let d = std::env::temp_dir().join(format!("wl-master-svc-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        let (src, mirror) = (d.join("share").join("master.sqlite3"), d.join("work").join("master.local.sqlite3"));
        assert_eq!(post(begin_post, json!({}))["kind"], json!("not_shared"));
        make_db(&src, &[("a", "1")]);
        assert_eq!(post(configure_post, json!({"src": src.to_string_lossy(), "mirror": mirror.to_string_lossy()}))["shared"], json!(true));
        assert_eq!(post(startup_post, json!({}))["pulled"], json!(true));
        let b = post(begin_post, json!({"login": "a", "pc": "P"}));
        assert_eq!(b["ok"], json!(true), "{b}");
        // 他の端末は錠が切れるまで入れない
        let held = post(begin_post, json!({"login": "b", "pc": "Q"}));
        assert_eq!(held["kind"], json!("held"));
        assert_eq!(held["login"], json!("a"));
        rusqlite::Connection::open(&mirror).unwrap().execute("INSERT INTO t VALUES ('b','2')", []).unwrap();
        let e = post(end_post, json!({"id": b["id"], "uid": "u"}));
        assert_eq!((e["ok"].clone(), e["pushed"].clone()), (json!(true), json!(true)), "{e}");
        let shared: i64 = rusqlite::Connection::open(&src).unwrap().query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap();
        assert_eq!(shared, 2);
        // 錠は返してある（次の人が入れる）・終えた番号は二度使えない
        let again = post(begin_post, json!({"login": "b", "pc": "Q"}));
        assert_eq!(again["ok"], json!(true));
        assert_eq!(post(abort_post, json!({"id": again["id"]}))["ok"], json!(true));
        assert_eq!(post(end_post, json!({"id": b["id"]}))["kind"], json!("no_cycle"));
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn tokens_are_32_hex_and_distinct() {
        let (a, b) = (new_token(), new_token());
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }
}
