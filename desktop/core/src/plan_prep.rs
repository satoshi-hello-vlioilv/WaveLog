//! 予定の応答の前ごしらえ——手元の写しがまだ使えるか確かめ、古ければ共有から取り直す（`schedule_sync.fetch_snapshot`・§9.733）。
//!
//! 決める順は Python と同じ: 見張りが「最新」と言っていて・共有の見かけが変わっておらず・書込役の番号に届いていれば、共有へ触らない
//! （`schedule_snapshot::snapshot_fresh`）。違えば取り直し（`schedule_fetch::fetch`）、取れたら見張りの「確かめた」を更新し、
//! 取れなかったが前の写しがあれば「古い」と言って続ける（`stale`）。写しも無ければ画面へ出す文で断る。
//! 共有の場所は起動してから1回だけ決める（[`place`]。保存した設定は開き直すと効く＝Python の`SCHEDULE_SHARE_PATH`と同じ・§9.791）。

use crate::datasource::{self, Dbs, PURPOSE_SCHEDULE};
use crate::schedule_fetch::{self, Outcome};
use crate::schedule_snapshot::snapshot_fresh;
use crate::schedule_watch::{Sig, Watch};
use crate::{env, master, paths, Ask, Reply};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const WATCH_INTERVAL_DEFAULT: i64 = 15;
pub const WATCH_PAUSE_DEFAULT: i64 = 30;

/// 共有の予定と手元の写しの場所。`shared` が無ければ機能は無効（`schedule_share_path` 未設定）。
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub shared: Option<PathBuf>,
    pub cache: PathBuf,
}

/// 共有の予定の場所。共通設定の`schedule_share_path`が先、無ければ役割「スケジュール」のデータソース。
/// （役割は「まだ設定していない端末のためのもう1本の道」。付けた瞬間に、効いている設定を別の場所へ向けない）
fn place_of(d: &Dbs, work: &Path) -> Place {
    let shared = match master::path_config_value(&d.cfg, "schedule_share_path") {
        Some(raw) => paths::resolve_db_file(&raw, "schedule.sqlite3"),
        None => d.purpose_key(PURPOSE_SCHEDULE).and_then(|k| d.entry(k)?["path"].as_str()).map(PathBuf::from),
    };
    Place { shared, cache: work.join("schedule_cache.sqlite3") }
}

/// このプロセスの場所（最初に聞かれたときに1回だけ決める）。アプリの根が決まっていなければ None。
pub fn place() -> Option<Place> {
    static P: OnceLock<Place> = OnceLock::new();
    let (root, d) = (env::root()?, datasource::dbs()?);
    Some(P.get_or_init(|| place_of(d, &paths::work_dir(root, &paths::std_env))).clone())
}

/// 見張りの設定（パス設定マスタ）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub enabled: bool,
    pub interval_sec: f64,
    pub pause_sec: f64,
}

pub(crate) fn int_of(cfg: &Map<String, Value>, key: &str, default: i64) -> i64 {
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
    if snapshot_fresh(set.enabled, w.verified_at, w.behind(local_rev), sig_now, w.signature, now, set.interval_sec, place.cache.exists()) {
        return Prep::Ready { stale: false };
    }
    settle(set, w, now, sig_now, fetch())
}

/// 取り直した結果を見張りへ覚える（取れなかった理由も）。
fn settle(set: Settings, w: &mut Watch, now: f64, sig_now: Option<Sig>, got: Result<Outcome, schedule_fetch::Unavailable>) -> Prep {
    match got {
        Ok(Outcome::Fresh { revision }) => {
            w.mark_verified(now, Some(revision), true, sig_now, set.pause_sec);
            Prep::Ready { stale: false }
        }
        Ok(Outcome::Empty) => {
            w.mark_verified(now, Some(0), true, None, set.pause_sec);
            Prep::Ready { stale: false }
        }
        Ok(Outcome::Stale { reason }) => {
            crate::mirror_service::app_log(
                crate::mirror_state::Level::Warning,
                &format!("スケジュールデータの取得に失敗しました（前の写しで続けます）: {reason}"),
            );
            w.last_error = reason;
            Prep::Ready { stale: true }
        }
        Err(schedule_fetch::Unavailable(t)) => {
            w.last_error = t.clone();
            Prep::Unavailable(t)
        }
    }
}

/// 共有から必ず取り直す（見張りの「変わっていた」・`sig`は読む前に取った見かけ）。
pub fn refetch(place: &Place, set: Settings, w: &mut Watch, sig: Option<Sig>) -> Prep {
    let Some(shared) = place.shared.as_deref() else { return Prep::NotConfigured };
    settle(set, w, crate::schedule_watch::clock(), sig, fetch_now(shared, &place.cache))
}

fn fetch_now(shared: &Path, cache: &Path) -> Result<Outcome, schedule_fetch::Unavailable> {
    let now = chrono::Local::now();
    let tag = format!("{}.{}", std::process::id(), now.timestamp_nanos_opt().unwrap_or(0));
    schedule_fetch::fetch(shared, cache, &tag, &now.naive_local().format("%Y-%m-%d %H:%M:%S%.6f").to_string())
}

/// 本番の前ごしらえ（登録された場所・設定・見張りの状態・実際の共有）。
pub fn prepare_live(cfg: &Map<String, Value>) -> Prep {
    let Some(place) = place() else {
        return Prep::Unavailable("アプリの置き場がまだ決まっていません。".into());
    };
    prepare_at(&place, settings_of(cfg))
}

/// いまのパス設定マスタ（呼ぶたびに読み直すので、変えたら次から効く）。
pub fn live_config() -> Map<String, Value> {
    env::root().map(|r| master::path_config(r, &paths::std_env)).unwrap_or_default()
}

/// いまの見張りの設定。
pub fn live_settings() -> Settings {
    settings_of(&live_config())
}

fn prepare_at(place: &Place, set: Settings) -> Prep {
    let Some(shared) = place.shared.clone() else { return Prep::NotConfigured };
    let sig = sig_of(&shared); // **写す前に**取る（写しているあいだの他の端末の変更を見落とさない）
    let local_rev = schedule_fetch::local_revision(&place.cache);
    crate::schedule_watch::with(|w| {
        let now = crate::schedule_watch::clock();
        prepare_with(place, set, w, now, sig, local_rev, &|| fetch_now(&shared, &place.cache))
    })
}

/// `POST /__core/schedule/prepare`（`{shared, cache, force?}`）→ `{ok, stale}`か`{ok:false, text}`。
///
/// 手元の写しを開く Python（予定を書く前の下見・裏の見回り・ダッシュボード）が、開く前に通す。場所は呼び手が渡す。
pub fn prepare_post(ask: &Ask) -> Reply {
    let b: Value = serde_json::from_slice(ask.body).unwrap_or(Value::Null);
    let at = |k: &str| b.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(PathBuf::from);
    let (Some(shared), Some(cache)) = (at("shared"), at("cache")) else {
        return crate::error_reply(400, "bad_request", "shared と cache が要ります。");
    };
    let place = Place { shared: Some(shared), cache };
    let set = live_settings();
    let prep = if b.get("force").and_then(Value::as_bool).unwrap_or(false) {
        let sig = place.shared.as_deref().and_then(sig_of);
        crate::schedule_watch::with(|w| refetch(&place, set, w, sig))
    } else {
        prepare_at(&place, set)
    };
    let v = match prep {
        Prep::Ready { stale } => json!({"ok": true, "stale": stale}),
        Prep::Unavailable(t) => json!({"ok": false, "text": t}),
        Prep::NotConfigured => json!({"ok": false, "text": ""}),
    };
    Reply::json(200, &v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn 共有の場所は設定が先で_無ければ役割のデータソース() {
        let d = std::env::temp_dir().join(format!("wl-prep-{}", std::process::id()));
        std::fs::create_dir_all(d.join("db")).unwrap();
        let at = |set: Option<&str>, role: bool| {
            let _ = std::fs::remove_file(d.join("db/master.sqlite3"));
            let c = rusqlite::Connection::open(d.join("db/master.sqlite3")).unwrap();
            c.execute_batch("CREATE TABLE [パス設定マスタ] ([設定キー] TEXT, [設定値] TEXT)").unwrap();
            for (k, v) in [("schedule_share_path", set), ("SCH_path", role.then_some("/r/s.sqlite3"))] {
                if let Some(v) = v {
                    c.execute("INSERT INTO [パス設定マスタ] VALUES (?1,?2)", [k, v]).unwrap();
                }
            }
            drop(c);
            let mut dbs = datasource::build(&d, &|_: &str| None);
            if role {
                dbs.sources[0].key = "SCH".into();
                dbs.sources[0].purpose = PURPOSE_SCHEDULE.into();
                dbs.entries.push(("SCH".into(), json!({"path": "/r/s.sqlite3"})));
            }
            place_of(&dbs, Path::new("/w"))
        };
        let shared = |p: Place| p.shared.map(|s| s.to_string_lossy().replace('\\', "/"));
        assert_eq!(at(None, false).shared, None);
        assert_eq!(shared(at(Some("/x/share"), false)).as_deref(), Some("/x/share/schedule.sqlite3"), "フォルダならファイル名を足す");
        assert_eq!(shared(at(Some("/x/my.db"), true)).as_deref(), Some("/x/my.db"), "設定が先");
        let p = at(None, true);
        assert_eq!(p.cache, Path::new("/w").join("schedule_cache.sqlite3"));
        assert_eq!(shared(p).as_deref(), Some("/r/s.sqlite3"));
        let _ = std::fs::remove_dir_all(&d);
    }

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
