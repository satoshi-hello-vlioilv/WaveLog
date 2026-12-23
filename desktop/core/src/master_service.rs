//! 共有マスタの状態（共有の元と手元の写しの場所）を持つ1か所（§9.673・§9.807）。
//!
//! 起動のときに [`crate::startup`] が1回決める。書き手は [`crate::master_write::run`] が [`current_share`] を読んで
//! 書込サイクル（錠 → 送り直し → 取り直し → 書く → 押し出す）で挟む。ファイルと SQLite を動かすのは [`crate::master_cycle`]。

use crate::master_cycle::{self as mc, Env, Fail, Share};
use crate::paths;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// 確かめの待ち（クラウド同期は結果整合なので長く・ファイルサーバーは書いた直後に読み返せる）。Python の`LOCK_VERIFY_DELAY_*`。
pub const VERIFY_DELAY_CLOUD_SEC: f64 = 1.5;
pub const VERIFY_DELAY_NETWORK_SEC: f64 = 0.3;

fn state() -> std::sync::MutexGuard<'static, Option<Share>> {
    static S: OnceLock<Mutex<Option<Share>>> = OnceLock::new();
    S.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// いま決めてある共有（共有でなければ`None`）。書き手が書込サイクルを使うための口（[`crate::master_write`]）。
pub fn current_share() -> Option<Share> {
    state().clone()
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

/// 共有の元と手元の写しを決める（`mirror` が無ければ共有ではない）。起動のときに [`crate::startup`] が1回決める。
pub fn configure(src: PathBuf, mirror: Option<PathBuf>) {
    *state() = mirror.map(|mirror| Share { src, mirror });
}

/// 状態（ログの「共有の状態」と起動の記録が読む）。
pub fn status() -> Value {
    let Some(sh) = current_share() else { return json!({"shared": false}) };
    let lock = crate::master_lock::lock_status(sh.read_lock().as_ref(), chrono::Local::now().naive_local());
    let rev = mc::read_revision(&sh.mirror, false).unwrap_or(0);
    json!({"shared": true, "source": sh.src.to_string_lossy(), "mirror": sh.mirror.to_string_lossy(), "revision": rev,
           "lock": lock, "pending": sh.pending().map(Value::Object).unwrap_or(Value::Null)})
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

#[cfg(test)]
mod tests {
    use super::*;

    fn make_db(p: &std::path::Path, rows: &[(&str, &str)]) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let c = rusqlite::Connection::open(p).unwrap();
        c.execute("CREATE TABLE t (k TEXT PRIMARY KEY, v TEXT)", []).unwrap();
        for (k, v) in rows {
            c.execute("INSERT INTO t VALUES (?,?)", [k, v]).unwrap();
        }
    }

    /// 一巡: 共有でない → 決める → 最初の取り込み → 書く（押し出す）→ 状態。状態は1か所なので1本の試験にまとめる。
    #[test]
    fn 決めた共有で書くと押し出され_状態に出る() {
        let d = std::env::temp_dir().join(format!("wl-master-svc-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        let (src, mirror) = (d.join("share").join("master.sqlite3"), d.join("work").join("master.local.sqlite3"));
        assert_eq!(status(), json!({"shared": false}));
        assert!(!first_pull().unwrap(), "共有でなければ取り込まない");
        make_db(&src, &[("a", "1")]);
        configure(src.clone(), Some(mirror.clone()));
        assert!(first_pull().unwrap());
        let add = || rusqlite::Connection::open(&mirror).unwrap().execute("INSERT INTO t VALUES ('b','2')", []).unwrap();
        crate::master_write::run("a", "P", "u", add).unwrap();
        let shared: i64 = rusqlite::Connection::open(&src).unwrap().query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap();
        assert_eq!(shared, 2);
        let st = status();
        assert_eq!(
            (&st["shared"], &st["revision"], &st["lock"]["locked"], &st["pending"]),
            (&json!(true), &json!(1), &json!(false), &Value::Null),
            "{st}"
        );
        configure(src, None);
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
