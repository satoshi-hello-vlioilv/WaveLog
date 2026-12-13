//! 共有の予定の見張りの状態（`backend/schedule_sync` の `_watch`・§9.729）。**持ち主はここの1か所**（プロセスに1つ）。
//!
//! 「写しを最後に最新だと確かめた時刻・そのときの共有の見かけ・書込役が答えた改訂番号・写した回数・休み」を覚える。
//! 決める（取り直すか・見張り1回ぶんの判断）のは `schedule_snapshot`、ファイルを読むのは呼び手。ここは**覚えるだけ**で、
//! 時計は引数（`now`・エポック秒）で受ける。口（`/__core/schedule/watch/*`）は Python が呼ぶ。

use crate::{Ask, Reply};
use serde_json::{json, Value};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// 共有ファイルの見かけ（更新時刻ns・バイト数）。
pub type Sig = (i64, i64);

#[derive(Debug, Clone, PartialEq)]
pub struct Watch {
    /// 最後に「写しは最新だ」と確かめられた時刻。
    pub verified_at: f64,
    /// そのときの共有ファイルの見かけ。
    pub signature: Option<Sig>,
    /// 最後に写した時刻。
    pub snapshot_at: f64,
    /// そのときの改訂番号。
    pub revision: Option<i64>,
    pub checks: u64,
    pub fetches: u64,
    pub last_error: String,
    /// 共有側の変化を見つけた時刻。
    pub last_change_at: f64,
    /// 写した直後の休み。
    pub paused_until: f64,
    pub running: bool,
    /// 書込役が書いたと答えた改訂番号（写しがここへ届くまでは「古い」）。
    pub expect: i64,
}

impl Watch {
    pub const fn new() -> Self {
        Watch {
            verified_at: 0.0,
            signature: None,
            snapshot_at: 0.0,
            revision: None,
            checks: 0,
            fetches: 0,
            last_error: String::new(),
            last_change_at: 0.0,
            paused_until: 0.0,
            running: false,
            expect: 0,
        }
    }

    /// 「写しは最新」と分かった。`fetched` なら写した記録も付け、`pause_sec` だけ休む。
    pub fn mark_verified(&mut self, now: f64, revision: Option<i64>, fetched: bool, signature: Option<Sig>, pause_sec: f64) {
        self.verified_at = now;
        self.signature = signature;
        if revision.is_some() {
            self.revision = revision;
        }
        if fetched {
            self.snapshot_at = now;
            self.fetches += 1;
            self.paused_until = now + pause_sec;
        }
    }

    /// 書込役が「改訂番号 `rev` まで書いた」と答えた。小さくは戻さない。
    pub fn expect_revision(&mut self, rev: i64) {
        self.expect = self.expect.max(rev);
    }

    /// 見張り1回ぶんを数え、休み中かを返す。
    /// 手元の写しを「確かめた」ことにしない（書込の途中で失敗し、一部だけ写しへ入ったとき・次の読みで取り直す）。
    pub fn invalidate(&mut self) {
        self.verified_at = 0.0;
    }

    pub fn checked(&mut self, now: f64) -> bool {
        self.checks += 1;
        now < self.paused_until
    }

    pub fn to_json(&self, now: f64) -> Value {
        json!({
            "verified_at": self.verified_at,
            "signature": self.signature.map(|(a, b)| json!([a, b])),
            "snapshot_at": self.snapshot_at,
            "revision": self.revision,
            "checks": self.checks,
            "fetches": self.fetches,
            "last_error": self.last_error,
            "last_change_at": self.last_change_at,
            "paused_until": self.paused_until,
            "running": self.running,
            "expect": self.expect,
            "now": now,
        })
    }
}

impl Default for Watch {
    fn default() -> Self {
        Self::new()
    }
}

fn state() -> &'static Mutex<Watch> {
    static S: OnceLock<Mutex<Watch>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(Watch::new()))
}

fn lock() -> MutexGuard<'static, Watch> {
    state().lock().unwrap_or_else(|e| e.into_inner())
}

/// 見張りの状態を1回だけ借りて使う（前ごしらえが読んで書くあいだ他へ渡さない）。
pub fn with<R>(f: impl FnOnce(&mut Watch) -> R) -> R {
    f(&mut lock())
}

/// 見張りの時計（秒）。
pub fn clock() -> f64 {
    now()
}

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn body(ask: &Ask) -> Value {
    serde_json::from_slice(ask.body).unwrap_or(Value::Null)
}

fn sig_of(v: Option<&Value>) -> Option<Sig> {
    let a = v?.as_array()?;
    Some((a.first()?.as_i64()?, a.get(1)?.as_i64()?))
}

fn ok() -> Reply {
    Reply::json(200, &json!({"ok": true}))
}

/// `POST /__core/schedule/watch/get` → いまの状態（`now` つき）。
pub fn get_post(_ask: &Ask) -> Reply {
    let t = now();
    Reply::json(200, &lock().to_json(t))
}

/// `POST /__core/schedule/watch/mark`（`{revision?, fetched, signature?, pauseSec}`）。
pub fn mark_post(ask: &Ask) -> Reply {
    let b = body(ask);
    let revision = b.get("revision").and_then(Value::as_i64);
    let fetched = b.get("fetched").and_then(Value::as_bool).unwrap_or(false);
    let pause = b.get("pauseSec").and_then(Value::as_f64).unwrap_or(0.0).max(0.0);
    let t = now();
    lock().mark_verified(t, revision, fetched, sig_of(b.get("signature")), pause);
    ok()
}

/// `POST /__core/schedule/watch/expect`（`{rev}`）。
pub fn expect_post(ask: &Ask) -> Reply {
    if let Some(rev) = body(ask).get("rev").and_then(Value::as_i64) {
        lock().expect_revision(rev);
    }
    ok()
}

/// `POST /__core/schedule/watch/checked` → `{ok, paused}`（見張り1回を数える）。
pub fn checked_post(_ask: &Ask) -> Reply {
    let t = now();
    let paused = lock().checked(t);
    Reply::json(200, &json!({"ok": true, "paused": paused}))
}

/// `POST /__core/schedule/watch/note`（`{error?: 文字, changed?: true, running?: 真偽}`）。
pub fn note_post(ask: &Ask) -> Reply {
    let b = body(ask);
    let t = now();
    let mut w = lock();
    if let Some(e) = b.get("error").and_then(Value::as_str) {
        w.last_error = e.to_string();
    }
    if b.get("changed").and_then(Value::as_bool).unwrap_or(false) {
        w.last_change_at = t;
    }
    if let Some(r) = b.get("running").and_then(Value::as_bool) {
        w.running = r;
    }
    if b.get("invalidate").and_then(Value::as_bool).unwrap_or(false) {
        w.invalidate();
    }
    ok()
}

/// `POST /__core/schedule/watch/reset`（`{pausedOnly?: true}`）。試験が白紙から始める・休みだけ解く口。
pub fn reset_post(ask: &Ask) -> Reply {
    let paused_only = body(ask).get("pausedOnly").and_then(Value::as_bool).unwrap_or(false);
    let mut w = lock();
    if paused_only {
        w.paused_until = 0.0;
    } else {
        *w = Watch::new();
    }
    ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fetch_records_the_time_the_count_and_a_pause() {
        let mut w = Watch::new();
        w.mark_verified(100.0, Some(3), true, Some((1, 2)), 30.0);
        assert_eq!((w.verified_at, w.snapshot_at, w.fetches, w.paused_until), (100.0, 100.0, 1, 130.0));
        assert_eq!((w.revision, w.signature), (Some(3), Some((1, 2))));
    }

    #[test]
    fn a_check_without_a_fetch_changes_neither_the_count_nor_the_pause() {
        let mut w = Watch::new();
        w.mark_verified(100.0, Some(3), true, Some((1, 2)), 30.0);
        w.mark_verified(110.0, None, false, Some((1, 2)), 30.0);
        assert_eq!((w.verified_at, w.snapshot_at, w.fetches, w.paused_until), (110.0, 100.0, 1, 130.0));
        assert_eq!(w.revision, Some(3), "番号を渡さなければ前の番号を残す");
    }

    #[test]
    fn the_signature_is_replaced_even_when_unknown() {
        let mut w = Watch::new();
        w.mark_verified(1.0, Some(1), false, Some((1, 2)), 0.0);
        w.mark_verified(2.0, Some(1), false, None, 0.0);
        assert_eq!(w.signature, None, "確かめられなかった見かけを前の見かけで残さない");
    }

    #[test]
    fn the_expected_revision_only_goes_up() {
        let mut w = Watch::new();
        w.expect_revision(5);
        w.expect_revision(3);
        assert_eq!(w.expect, 5);
        w.expect_revision(7);
        assert_eq!(w.expect, 7);
    }

    #[test]
    fn a_check_is_counted_and_says_whether_it_is_paused() {
        let mut w = Watch::new();
        w.paused_until = 130.0;
        assert!(w.checked(120.0));
        assert!(!w.checked(130.0), "休みの終わりちょうどは休みではない");
        assert_eq!(w.checks, 2);
    }

    #[test]
    fn the_json_keeps_the_names_the_python_side_read() {
        let mut w = Watch::new();
        w.mark_verified(100.0, Some(3), true, Some((7, 8)), 5.0);
        let j = w.to_json(101.0);
        assert_eq!(j["signature"], json!([7, 8]));
        assert_eq!(j["verified_at"], json!(100.0));
        assert_eq!(j["revision"], json!(3));
        assert_eq!(j["fetches"], json!(1));
        assert_eq!(j["now"], json!(101.0));
        assert_eq!(Watch::new().to_json(0.0)["signature"], Value::Null);
    }

    #[test]
    fn invalidate_forgets_when_it_was_verified() {
        let mut w = Watch::new();
        w.mark_verified(100.0, Some(3), true, Some((1, 2)), 30.0);
        w.invalidate();
        assert_eq!(w.verified_at, 0.0);
        assert_eq!(w.revision, Some(3), "改訂番号は変えない");
    }

    #[test]
    fn a_signature_comes_only_from_a_two_number_array() {
        assert_eq!(sig_of(Some(&json!([1, 2]))), Some((1, 2)));
        assert_eq!(sig_of(Some(&json!([1]))), None);
        assert_eq!(sig_of(Some(&json!("x"))), None);
        assert_eq!(sig_of(None), None);
    }
}
