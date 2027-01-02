//! 写す係の「結果の扱い」（`backend/db_mirror.py` の `refresh_one`・`check_one`・`_unreachable`・`_busy`・`_record`・`_log_change`・
//! `next_wait_sec` の写し・§9.663）。写し取りそのものは [`crate::mirror_copy::refresh_core`]。
//!
//! ここが持つのは**周回をまたぐ状態**——元ごとの直近の結果（`state`）・続けて届かない回数・次の周回を早める時刻・書き手の印の見届け。
//! 時計・待ち・設定は引数で受ける（試験表が時間を固定できる）。ログは `logs` へ積むだけで、出すのは呼ぶ側。
//! 使うのは周回（[`crate::mirror_service`]）。

use crate::mirror::{entry, mirror_path};
use crate::mirror_copy::{refresh_core, remote_stat, whole, MarkTracker, Opts, Signature, STAT_RETRY_SEC};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

/// 書き手が作業中で見送ったとき、少し空けて確かめ直す秒数。
pub const RETRY_AFTER_BUSY_SEC: i64 = 5;
/// 元に届かなくなった最初の1回だけ、早めに取り直す秒数（§9.495）。
pub const RETRY_AFTER_UNREACHABLE_SEC: i64 = 10;

#[derive(Clone, Copy)]
pub struct Cfg {
    /// 更新が自動か（手動は元が変わったことだけ言う）
    pub auto: bool,
    pub interval_sec: i64,
    /// 写して読む設定か（切っていれば周回は何もしない）
    pub enabled: bool,
}

/// 1回の呼び出しの「いま」と設定。
#[derive(Clone, Copy)]
pub struct Ctx {
    pub cfg: Cfg,
    pub now: f64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Level {
    Info,
    Warning,
}

pub type Item = Map<String, Value>;
/// 写す対象（鍵・元のパス）。
pub type Target = (String, PathBuf);

#[derive(Default)]
pub struct Book {
    state: BTreeMap<String, Item>,
    retry_at: Option<f64>,
    tracker: MarkTracker,
    logs: Vec<(Level, String)>,
}

fn text(it: &Item, k: &str) -> String {
    match it.get(k) {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

fn flag(it: &Item, k: &str) -> bool {
    match it.get(k) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        _ => false,
    }
}

fn fails_of(it: &Item) -> i64 {
    // Python は `int(x or 1)`（0・無しは 1）
    it.get("fails").and_then(Value::as_i64).filter(|n| *n != 0).unwrap_or(1)
}

fn ok(it: &Item) -> bool {
    flag(it, "updated") || flag(it, "skipped")
}

impl Book {
    /// 直近の結果（画面・診断用）。
    pub fn status(&self) -> &BTreeMap<String, Item> {
        &self.state
    }

    /// 積んだログを取り出す（呼ぶ側がログへ出す）。
    pub fn take_logs(&mut self) -> Vec<(Level, String)> {
        std::mem::take(&mut self.logs)
    }

    /// 次の周回を早める時刻（自動のときだけ立つ）。
    pub fn retry_at(&self) -> Option<f64> {
        self.retry_at
    }

    pub fn clear_retry(&mut self) {
        self.retry_at = None;
    }

    /// 待って取り直す値打ちがあるか——**この元がこのプロセスで前に届いていた**とき（§9.495の追補）。
    pub fn known_good(&self, key: &str, remote: &Path) -> bool {
        self.state.get(key).is_some_and(|p| text(p, "remote") == remote.to_string_lossy() && !flag(p, "unreachable"))
    }

    fn warn(&mut self, s: String) {
        self.logs.push((Level::Warning, s));
    }

    fn note_retry(&mut self, c: Ctx) {
        if c.cfg.auto {
            self.retry_at = Some(c.now + RETRY_AFTER_UNREACHABLE_SEC as f64);
        }
    }

    /// 届かなかったことを、どの元へ・OS が何と答えたかまで残す（§9.495）。同じ理由が続くあいだはログを重ねない。
    fn unreachable(&mut self, key: &str, remote: &Path, result: &mut Item, head: &str, err: &str, c: Ctx) {
        let cfg = c.cfg;
        let empty = Item::new();
        let prev = self.state.get(key).unwrap_or(&empty);
        let same = flag(prev, "unreachable") && text(prev, "remote") == remote.to_string_lossy();
        let fails = if same { fails_of(prev) + 1 } else { 1 };
        let prev_error = prev.get("error").cloned().unwrap_or(Value::Null);
        let name = remote.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut reason = format!("{head}（{name}: {}）", if err.is_empty() { "理由が分かりません" } else { err });
        if cfg.auto {
            if fails == 1 {
                reason += &format!("。{RETRY_AFTER_UNREACHABLE_SEC}秒後に自動でもう一度取りに行きます");
            } else {
                reason += &format!("。{}秒ごとに確かめています", cfg.interval_sec);
            }
        }
        result.insert("fails".into(), json!(fails));
        result.insert("reason".into(), json!(reason));
        result.insert("unreachable".into(), json!(true));
        result.insert("error".into(), json!(err));
        if !(same && prev_error == json!(err)) {
            self.warn(format!("{key}: {reason} — 元: {}", remote.to_string_lossy()));
        }
        if fails == 1 {
            self.note_retry(c);
        }
    }

    /// 結果を控える。写せない理由が変わったときだけログへ1行（§9.619）。
    fn record(&mut self, key: &str, result: Item) {
        let prev = self.state.insert(key.to_string(), result.clone()).unwrap_or_default();
        self.log_change(key, &prev, &result);
    }

    fn log_change(&mut self, key: &str, prev: &Item, result: &Item) {
        if flag(result, "unreachable") {
            return;
        }
        let remote = text(result, "remote");
        if ok(result) {
            if !prev.is_empty() && !ok(prev) && flag(prev, "reason") {
                self.logs.push((Level::Info, format!("{key}: 写せるようになりました（前の理由: {}）— 元: {remote}", text(prev, "reason"))));
            }
            let note = result.get("note").cloned().unwrap_or(Value::Null);
            if flag(result, "note") && note != prev.get("note").cloned().unwrap_or(Value::Null) {
                self.warn(format!("{key}: {} — 元: {remote}", text(result, "note")));
            }
            return;
        }
        let why = text(result, "reason");
        if !why.is_empty() && (ok(prev) || why != text(prev, "reason")) {
            self.warn(format!("{key}: 写せません: {why} — 元: {remote}"));
        }
    }

    /// 書き手が作業中・写す間に元が変わった（R3・R5）。今回は見送り、少し空けて確かめ直す（自動のとき）。
    fn busy(&mut self, key: &str, mut result: Item, reason: &str, c: Ctx) -> Item {
        result.insert("busy".into(), json!(true));
        result.insert("reason".into(), json!(reason));
        if c.cfg.auto {
            self.retry_at = Some(c.now + RETRY_AFTER_BUSY_SEC as f64);
        }
        self.record(key, result.clone());
        result
    }

    /// 全部の対象を確かめて写す（自動）。
    pub fn refresh_all(&mut self, cache: &Path, targets: &[Target], cfg: Cfg, clock: &dyn Fn() -> f64, sleep: &dyn Fn(f64)) -> Vec<Item> {
        targets.iter().map(|(k, r)| self.refresh_one(cache, k, r, None, Ctx { cfg, now: clock() }, sleep)).collect()
    }

    /// 全部の対象を、写さずに新しい版があるかだけ確かめる（手動）。
    pub fn check_all(&mut self, cache: &Path, targets: &[Target], cfg: Cfg, clock: &dyn Fn() -> f64, sleep: &dyn Fn(f64)) -> Vec<Item> {
        targets.iter().map(|(k, r)| self.check_one(cache, k, r, Ctx { cfg, now: clock() }, sleep)).collect()
    }

    /// 1周ぶん。早める時刻を捨て、写す設定でなければ何もしない。手動なら確かめるだけ、自動なら写し直す（§9.463）。
    pub fn cycle(&mut self, cache: &Path, targets: &[Target], cfg: Cfg, clock: &dyn Fn() -> f64, sleep: &dyn Fn(f64)) -> Vec<Item> {
        self.retry_at = None;
        if !cfg.enabled {
            return vec![];
        }
        if cfg.auto {
            self.refresh_all(cache, targets, cfg, clock, sleep)
        } else {
            self.check_all(cache, targets, cfg, clock, sleep)
        }
    }

    /// ほかの端末が書く測定データの写しを**いま**確かめる（§9.618）。写し直したファイルの数。
    /// 手動の設定でも `manual`（人が「写し直す」を押した）なら写す。届かない元は待たない。
    pub fn refresh_records(
        &mut self,
        cache: &Path,
        manual: bool,
        targets: &[Target],
        cfg: Cfg,
        clock: &dyn Fn() -> f64,
        sleep: &dyn Fn(f64),
    ) -> usize {
        if !cfg.enabled || (!cfg.auto && !manual) {
            return 0;
        }
        targets
            .iter()
            .filter(|(k, r)| flag(&self.refresh_one(cache, k, r, Some(false), Ctx { cfg, now: clock() }, sleep), "updated"))
            .count()
    }

    /// 次の周回まで何秒待つか。**届かなくなったばかりの元が1つでもあれば早める**（§9.495）。早めるのは自動のときだけ。
    pub fn next_wait_sec(&self, cfg: Cfg) -> i64 {
        let base = cfg.interval_sec;
        if !cfg.auto {
            return base;
        }
        if self.state.values().any(|r| flag(r, "busy")) {
            return base.min(RETRY_AFTER_BUSY_SEC);
        }
        if self.state.values().any(|r| flag(r, "unreachable") && fails_of(r) == 1) {
            return base.min(RETRY_AFTER_UNREACHABLE_SEC);
        }
        base
    }

    /// 1つのデータソースを確かめ、元が変わっていれば写し直す（「再読込」も同じ道）。**例外は投げない**。
    /// `retry` が `None` なら、前に届いていた元だけ待って取り直す。
    pub fn refresh_one(&mut self, cache: &Path, key: &str, remote: &Path, retry: Option<bool>, c: Ctx, sleep: &dyn Fn(f64)) -> Item {
        let now = c.now;
        let retry = retry.unwrap_or_else(|| self.known_good(key, remote));
        let tracker = &mut self.tracker;
        let mut stale = |marks: &[String], sig: &Signature| {
            let left = tracker.check(key, remote, marks, sig, now);
            if left {
                crate::broken_db::roll_back(remote); // 途中まで書かれた中身を写さない。戻れば元が変わるので、次の回に写る（§9.908）
            }
            left
        };
        let mut o = Opts { retry, sleep, stale: &mut stale };
        let r = refresh_core(cache, key, remote, &mut o);
        let mut result = r.result;
        result.insert("at".into(), json!(now));
        for line in r.info {
            self.logs.push((Level::Info, line));
        }
        for line in r.warnings {
            self.warn(line);
        }
        if let Some((head, err)) = r.unreachable {
            self.unreachable(key, remote, &mut result, head, &err, c);
            self.record(key, result.clone());
            return result;
        }
        if r.busy {
            let why = text(&result, "reason");
            return self.busy(key, result, &why, c);
        }
        self.record(key, result.clone());
        result
    }

    /// 写さずに、元に新しい版があるかだけ確かめる（手動のとき・§9.463）。
    pub fn check_one(&mut self, cache: &Path, key: &str, remote: &Path, c: Ctx, sleep: &dyn Fn(f64)) -> Item {
        let now = c.now;
        let waits: &[f64] = if self.known_good(key, remote) { &STAT_RETRY_SEC } else { &[] };
        let (sig, err) = remote_stat(remote, waits, sleep);
        let stored = entry(cache, key).and_then(|e| e.get("signature").cloned());
        if sig.as_ref().is_some_and(|s| stored.as_ref() == Some(&s.to_value()) && !whole(&mirror_path(cache, key), s.size)) {
            // 写しそのものが壊れている・無い。新しい版を取るのではなく今の版を取り直すだけなので、手動でも写す（§9.903）
            return self.refresh_one(cache, key, remote, Some(false), c, sleep);
        }
        let mut result = self.state.get(key).cloned().unwrap_or_default();
        result.insert("key".into(), json!(key));
        result.insert("remote".into(), json!(remote.to_string_lossy()));
        result.insert("at".into(), json!(now));
        result.insert("unreachable".into(), json!(false));
        result.insert("error".into(), json!(""));
        match sig {
            None => {
                self.unreachable(key, remote, &mut result, "共有の元ファイルへ到達できません（前の写しを使い続けます）", &err, c);
            }
            Some(sig) => {
                let newer = stored.as_ref() != Some(&sig.to_value());
                result.insert("newer".into(), json!(newer));
                let why = if newer {
                    "元に新しい版があります（手動のため写していません）"
                } else {
                    "元ファイルは変わっていません"
                };
                result.insert("reason".into(), json!(why));
            }
        }
        self.record(key, result.clone());
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(auto: bool) -> Cfg {
        Cfg { auto, interval_sec: 60, enabled: true }
    }

    fn ctx(auto: bool, now: f64) -> Ctx {
        Ctx { cfg: cfg(auto), now }
    }

    #[test]
    fn manual_mode_still_repairs_a_spoiled_copy() {
        let d = std::env::temp_dir().join(format!("wl-mspoil-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (cache, remote) = (d.join("cache"), d.join("s.sqlite3"));
        rusqlite::Connection::open(&remote).unwrap().execute_batch("CREATE TABLE t(a)").unwrap();
        let mut b = Book::default();
        b.refresh_one(&cache, "K", &remote, Some(false), ctx(false, 1.0), &|_| {});
        std::fs::write(mirror_path(&cache, "K"), vec![0u8; 8192]).unwrap();
        assert_eq!(b.check_one(&cache, "K", &remote, ctx(false, 2.0), &|_| {})["updated"], json!(true));
        let size = std::fs::metadata(&remote).unwrap().len();
        assert!(whole(&mirror_path(&cache, "K"), size));
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn unreachable_counts_and_waits() {
        let d = std::env::temp_dir().join(format!("wl-mstate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (cache, remote) = (d.join("cache"), d.join("gone.db"));
        let mut b = Book::default();
        let r = b.refresh_one(&cache, "K", &remote, Some(false), ctx(true, 100.0), &|_| {});
        assert_eq!(r["fails"], json!(1));
        assert_eq!(b.next_wait_sec(cfg(true)), 10);
        assert_eq!(b.retry_at(), Some(110.0));
        let r = b.refresh_one(&cache, "K", &remote, Some(false), ctx(true, 101.0), &|_| {});
        assert_eq!(r["fails"], json!(2));
        assert_eq!(b.next_wait_sec(cfg(true)), 60);
        assert_eq!(b.next_wait_sec(cfg(false)), 60);
        // 同じ理由の2回目はログを重ねない
        assert_eq!(b.take_logs().len(), 1);
        std::fs::remove_dir_all(&d).ok();
    }
}
