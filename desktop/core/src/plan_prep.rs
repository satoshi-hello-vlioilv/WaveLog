//! 予定の応答の前ごしらえ——手元の写しがまだ使えるか確かめ、古ければ共有から取り直す（`schedule_sync.fetch_snapshot`・§9.733）。
//!
//! 決める順は Python と同じ: 見張りが「最新」と言っていて・共有の見かけが変わっておらず・書込役の番号に届いていれば、共有へ触らない
//! （`schedule_snapshot::snapshot_fresh`）。違えば取り直し（`schedule_fetch::fetch`）、取れたら見張りの「確かめた」を更新し、
//! 取れなかったが前の写しがあれば「古い」と言って続ける（`stale`）。写しも無ければ画面へ出す文で断る。
//! **共有の場所は Python が起動時に1回決めて渡す**（`POST /__core/schedule/config`・データソースの役割までたどる決めは Python に在る）。

use crate::schedule_fetch::{self, Outcome};
use crate::schedule_snapshot::snapshot_fresh;
use crate::schedule_watch::{Sig, Watch};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const WATCH_INTERVAL_DEFAULT: i64 = 15;
pub const WATCH_PAUSE_DEFAULT: i64 = 30;

/// Python が渡す場所。`shared` が無ければ機能は無効（`schedule_share_path` 未設定）。
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub shared: Option<PathBuf>,
    pub cache: PathBuf,
}

fn registered() -> &'static Mutex<Option<Place>> {
    static R: Mutex<Option<Place>> = Mutex::new(None);
    &R
}

pub fn place() -> Option<Place> {
    registered().lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// 見張りの設定（パス設定マスタ）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub enabled: bool,
    pub interval_sec: f64,
    pub pause_sec: f64,
}

fn int_of(cfg: &Map<String, Value>, key: &str, default: i64) -> i64 {
    match cfg.get(key) {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(default),
        Some(Value::String(s)) if !s.trim().is_empty() => s.trim().parse().unwrap_or(default),
        _ => default,
    }
}

/// `watch_enabled`（`off` 以外は有効）・`watch_interval_sec`（5秒以上）・`watch_pause_sec`（0秒以上）。
pub fn settings_of(cfg: &Map<String, Value>) -> Settings {
    let on = cfg.get("schedule_watch_enabled").and_then(Value::as_str).map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty());
    Settings {
        enabled: on.as_deref() != Some("off"),
        interval_sec: int_of(cfg, "schedule_watch_interval_sec", WATCH_INTERVAL_DEFAULT).max(5) as f64,
        pause_sec: int_of(cfg, "schedule_watch_pause_sec", WATCH_PAUSE_DEFAULT).max(0) as f64,
    }
}

/// 前ごしらえの結果。
#[derive(Debug, PartialEq)]
pub enum Prep {
    /// 読んでよい。`stale` は取り直せず前の写しを使うとき。
    Ready { stale: bool },
    /// 共有の予定が設定されていない（機能が無効）。
    NotConfigured,
    /// 写せず、使える写しも無い（画面へ出す文）。
    Unavailable(String),
}

pub fn sig_of(shared: &Path) -> Option<Sig> {
    let m = std::fs::metadata(shared).ok()?;
    let ns = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as i64;
    Some((ns, m.len() as i64))
}

/// 取り直す道を渡せる形（試験で共有を作らずに分岐を確かめる）。
#[allow(clippy::too_many_arguments)]
pub fn prepare_with(
    place: &Place,
    set: Settings,
    w: &mut Watch,
    now: f64,
    sig_now: Option<Sig>,
    local_rev: Option<i64>,
    fetch: &dyn Fn() -> Result<Outcome, schedule_fetch::Unavailable>,
) -> Prep {
    if place.shared.is_none() {
        return Prep::NotConfigured;
    }
    let behind = w.expect > 0 && local_rev.is_none_or(|m| m < w.expect);
    if snapshot_fresh(set.enabled, w.verified_at, behind, sig_now, w.signature, now, set.interval_sec, place.cache.exists()) {
        return Prep::Ready { stale: false };
    }
    match fetch() {
        Ok(Outcome::Fresh { revision }) => {
            w.mark_verified(now, Some(revision), true, sig_now, set.pause_sec);
            Prep::Ready { stale: false }
        }
        Ok(Outcome::Empty) => {
            w.mark_verified(now, Some(0), true, None, set.pause_sec);
            Prep::Ready { stale: false }
        }
        Ok(Outcome::Stale { .. }) => Prep::Ready { stale: true },
        Err(schedule_fetch::Unavailable(t)) => Prep::Unavailable(t),
    }
}

/// 本番の前ごしらえ（登録された場所・設定・見張りの状態・実際の共有）。
pub fn prepare_live(cfg: &Map<String, Value>) -> Prep {
    let Some(place) = place() else {
        return Prep::Unavailable("起動の途中です。少し待ってからもう一度開いてください。".into());
    };
    let Some(shared) = place.shared.clone() else { return Prep::NotConfigured };
    let set = settings_of(cfg);
    let sig = sig_of(&shared); // **写す前に**取る（写しているあいだの他の端末の変更を見落とさない）
    let now_s = chrono::Local::now().naive_local().format("%Y-%m-%d %H:%M:%S%.6f").to_string();
    let tag = format!("{}.{}", std::process::id(), chrono::Local::now().timestamp_nanos_opt().unwrap_or(0));
    let local_rev = schedule_fetch::local_revision(&place.cache);
    crate::schedule_watch::with(|w| {
        let now = crate::schedule_watch::clock();
        prepare_with(&place, set, w, now, sig, local_rev, &|| schedule_fetch::fetch(&shared, &place.cache, &tag, &now_s))
    })
}

/// `POST /__core/schedule/config`（`{shared: 文字|null, cache}`）。Python が起動時に決めた場所を預かる。
pub fn config_post(ask: &crate::Ask) -> crate::Reply {
    let b: Value = serde_json::from_slice(ask.body).unwrap_or(Value::Null);
    let Some(cache) = b.get("cache").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
        return crate::error_reply(400, "bad_request", "cache が要ります。");
    };
    let shared = b.get("shared").and_then(Value::as_str).filter(|s| !s.is_empty()).map(PathBuf::from);
    *registered().lock().unwrap_or_else(|e| e.into_inner()) = Some(Place { shared, cache: PathBuf::from(cache) });
    crate::Reply::json(200, &json!({"ok": true}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn place(shared: bool) -> Place {
        Place { shared: shared.then(|| PathBuf::from("/nonexistent/s.sqlite3")), cache: std::env::temp_dir() }
    }
    fn set() -> Settings {
        Settings { enabled: true, interval_sec: 15.0, pause_sec: 30.0 }
    }

    #[test]
    fn settings_default_and_clamp() {
        let m = |v: Value| v.as_object().unwrap().clone();
        assert_eq!(settings_of(&m(json!({}))), Settings { enabled: true, interval_sec: 15.0, pause_sec: 30.0 });
        let s = settings_of(&m(json!({"schedule_watch_enabled":" OFF ","schedule_watch_interval_sec":"2","schedule_watch_pause_sec":-4})));
        assert_eq!(s, Settings { enabled: false, interval_sec: 5.0, pause_sec: 0.0 }, "間隔は5秒以上・休みは0秒以上");
        let s = settings_of(&m(json!({"schedule_watch_enabled":"auto","schedule_watch_interval_sec":"x"})));
        assert!(s.enabled && s.interval_sec == 15.0, "読めない数は既定");
    }

    #[test]
    fn not_configured_never_touches_the_shared_side() {
        let mut w = Watch::new();
        let called = Cell::new(0);
        let r = prepare_with(&place(false), set(), &mut w, 100.0, None, None, &|| {
            called.set(called.get() + 1);
            Ok(Outcome::Empty)
        });
        assert_eq!((r, called.get()), (Prep::NotConfigured, 0));
    }

    #[test]
    fn a_verified_recent_copy_is_used_without_fetching() {
        let mut w = Watch::new();
        w.mark_verified(95.0, Some(3), true, Some((1, 2)), 30.0);
        let called = Cell::new(0);
        let f = || {
            called.set(called.get() + 1);
            Ok(Outcome::Fresh { revision: 9 })
        };
        let r = prepare_with(&place(true), set(), &mut w, 100.0, Some((1, 2)), Some(3), &f);
        assert_eq!((r, called.get()), (Prep::Ready { stale: false }, 0), "5秒前に確かめた・見かけも同じ");
        // 見かけが変わっていたら間隔の内側でも取り直す
        let r = prepare_with(&place(true), set(), &mut w, 100.0, Some((9, 2)), Some(3), &f);
        assert_eq!((r, called.get()), (Prep::Ready { stale: false }, 1));
        assert_eq!((w.revision, w.signature, w.verified_at), (Some(9), Some((9, 2)), 100.0), "取れたら確かめた印と見かけを更新");
    }

    #[test]
    fn a_copy_behind_the_expected_revision_is_refetched() {
        let mut w = Watch::new();
        w.mark_verified(99.0, Some(3), true, Some((1, 2)), 30.0);
        w.expect_revision(5);
        let called = Cell::new(0);
        let f = || {
            called.set(called.get() + 1);
            Ok(Outcome::Fresh { revision: 5 })
        };
        prepare_with(&place(true), set(), &mut w, 100.0, Some((1, 2)), Some(4), &f);
        assert_eq!(called.get(), 1, "書込役の答えた番号に届いていない");
        prepare_with(&place(true), set(), &mut w, 100.5, Some((1, 2)), Some(5), &f);
        assert_eq!(called.get(), 1, "届いたら共有へ触らない");
    }

    #[test]
    fn stale_when_the_fetch_fell_back_and_error_when_nothing_to_use() {
        let mut w = Watch::new();
        let stale = |_: ()| Ok(Outcome::Stale { reason: "x".into() });
        let r = prepare_with(&place(true), set(), &mut w, 100.0, None, None, &|| stale(()));
        assert_eq!(r, Prep::Ready { stale: true });
        assert_eq!(w.verified_at, 0.0, "取れなかったときは確かめた事にしない");
        let r = prepare_with(&place(true), set(), &mut w, 100.0, None, None, &|| Err(schedule_fetch::Unavailable("だめ".into())));
        assert_eq!(r, Prep::Unavailable("だめ".into()));
    }

    #[test]
    fn an_empty_share_marks_revision_zero_without_a_signature() {
        let mut w = Watch::new();
        let r = prepare_with(&place(true), set(), &mut w, 100.0, Some((1, 2)), None, &|| Ok(Outcome::Empty));
        assert_eq!(r, Prep::Ready { stale: false });
        assert_eq!((w.revision, w.signature), (Some(0), None));
    }

    #[test]
    fn disabled_watch_always_fetches() {
        let mut w = Watch::new();
        w.mark_verified(100.0, Some(1), true, Some((1, 2)), 30.0);
        let called = Cell::new(0);
        let f = || {
            called.set(called.get() + 1);
            Ok(Outcome::Fresh { revision: 1 })
        };
        let off = Settings { enabled: false, ..set() };
        prepare_with(&place(true), off, &mut w, 100.0, Some((1, 2)), Some(1), &f);
        assert_eq!(called.get(), 1);
    }
}
