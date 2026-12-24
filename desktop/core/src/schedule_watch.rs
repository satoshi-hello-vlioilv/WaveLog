//! 共有の予定の見張りの状態（§9.729）。**持ち主はここの1か所**（プロセスに1つ）。
//!
//! 「写しを最後に最新だと確かめた時刻・そのときの共有の見かけ・書込役が答えた改訂番号・写した回数・休み」を覚える。
//! 決める（取り直すか・見張り1回ぶんの判断）のは `schedule_snapshot`、ファイルを読むのは呼び手（前ごしらえ`plan_prep`・
//! 書込サイクル`schedule_cycle`・周回`schedule_watcher`）。ここは**覚えるだけ**で、時計は引数（`now`・エポック秒）で受ける。

use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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
    /// いま続いている失敗の理由（確かめられたら空へ戻る）。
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
        self.last_error.clear(); // 確かめられたので、前の失敗を「いまの失敗」として見せ続けない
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

    /// 写し（改訂番号 `mine`）が、書込役の答えた番号へまだ届いていないか。
    pub fn behind(&self, mine: Option<i64>) -> bool {
        self.expect > 0 && mine.is_none_or(|m| m < self.expect)
    }

    /// 手元の写しを「確かめた」ことにしない（書込の途中で失敗し、一部だけ写しへ入ったとき・次の読みで取り直す）。
    pub fn invalidate(&mut self) {
        self.verified_at = 0.0;
    }

    /// 見張り1回ぶんを数え、休み中かを返す。
    pub fn checked(&mut self, now: f64) -> bool {
        self.checks += 1;
        now < self.paused_until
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

/// 手元の写しの改訂番号が変わった合図（§9.841）。
static NEWS: Condvar = Condvar::new();

/// 見張りの状態を1回だけ借りて使う（前ごしらえが読んで書くあいだ他へ渡さない）。改訂番号が変わったら、待っている人を起こす。
pub fn with<R>(f: impl FnOnce(&mut Watch) -> R) -> R {
    let mut w = lock();
    let was = w.revision;
    let got = f(&mut w);
    if w.revision != was {
        NEWS.notify_all();
    }
    got
}

/// 手元の写しの改訂番号が `news` を満たすまで待つ（長くて `limit`）。戻りはいまの番号。
pub fn wait_news(limit: Duration, news: impl Fn(Option<i64>) -> bool) -> Option<i64> {
    let (w, _) = NEWS.wait_timeout_while(lock(), limit, |w| !news(w.revision)).unwrap_or_else(|e| e.into_inner());
    w.revision
}

/// 見張りの時計（秒）。
pub fn clock() -> f64 {
    now()
}

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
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
        w.last_error = "届かない".into();
        w.mark_verified(110.0, None, false, Some((1, 2)), 30.0);
        assert_eq!((w.verified_at, w.snapshot_at, w.fetches, w.paused_until), (110.0, 100.0, 1, 130.0));
        assert_eq!(w.revision, Some(3), "番号を渡さなければ前の番号を残す");
        assert_eq!(w.last_error, "", "確かめられたら前の失敗は消える");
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
    fn invalidate_forgets_when_it_was_verified() {
        let mut w = Watch::new();
        w.mark_verified(100.0, Some(3), true, Some((1, 2)), 30.0);
        w.invalidate();
        assert_eq!(w.verified_at, 0.0);
        assert_eq!(w.revision, Some(3), "改訂番号は変えない");
    }
}
