//! 共有の予定の見張り（§9.188・§9.791）: 裏の周回・「いま取り込む」・画面へ出す状態。
//!
//! 共有を読むのは**改訂番号だけ**で、変わったときだけ手元へ写す。写したらしばらく休む（更新が続くあいだ共有を掴み続けない）。
//! 決めるのは [`crate::schedule_snapshot::check_plan`]、写すのは [`crate::plan_prep::refetch`]、覚えるのは [`crate::schedule_watch`]。
//! ここは順番だけを持つ。見張りが止まっていても、読む側が間隔を過ぎたら自分で写し直す。

use crate::plan_prep::{self, live_settings, Place, Prep, Settings};
use crate::schedule_cycle::LOCK_FILENAME;
use crate::schedule_fetch::{self, local_revision};
use crate::schedule_snapshot::{check_plan, Check};
use crate::schedule_watch::{self as watch, Watch};
use crate::{master_lock, mirror_service, Ask, Reply};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::sync::{Condvar, Mutex, Once};
use std::time::Duration;

/// 起動の直後、ほかの用意と重ならないように待つ長さ。
const FIRST_WAIT_SEC: f64 = 3.0;
/// 見張らない設定のとき、設定を見に来る間隔の下限（戻したときに再起動なしで効かせる）。
const OFF_WAIT_SEC: f64 = 30.0;

/// 1回ぶんの見張り: `fetched`（写した）／`same`（変化なし）／`paused`（休み中）／`unknown`（確かめられない）／`off`（見張らない）。
pub fn check(place: &Place, set: Settings) -> &'static str {
    // 周回と「いま取り込む」を重ねない（先に始まったほうの成功が、後の失敗の理由を消す・共有も2重に読む）
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(shared) = place.shared.as_deref().filter(|_| set.enabled) else { return Check::Off.word() };
    let paused = watch::with(|w| w.checked(watch::clock()));
    let (got, _) = decide(place, shared, paused);
    if got != Check::Fetch {
        return got.word();
    }
    // 写すのは番を取ってから（書込の途中の写しを置き換えない・§9.826）。待つあいだに書込が終わっていれば、写し直さない
    let Some(_turn) = schedule_fetch::turn() else { return Check::Unknown.word() };
    let (got, sig) = decide(place, shared, false);
    if got != Check::Fetch {
        return got.word();
    }
    watch::with(|w| {
        // 取れずに前の写しで続けるときは「写した」と言わない（理由は見張りが覚える）
        if plan_prep::refetch(place, set, w, sig) != (Prep::Ready { stale: false }) {
            return Check::Unknown.word();
        }
        w.last_change_at = watch::clock();
        "fetched"
    })
}

/// 共有と手元の写しを見比べて決める。→（決め, 読む前に取った共有の見かけ）。変わっていなければ「確かめた」と覚える。
fn decide(place: &Place, shared: &Path, paused: bool) -> (Check, Option<watch::Sig>) {
    let mine = local_revision(&place.cache);
    let (behind, known) = watch::with(|w| (w.behind(mine), w.signature));
    if paused && !behind {
        return (Check::Paused, None);
    }
    let sig = plan_prep::sig_of(shared); // **読む前に**取る（読んでいるあいだの他の端末の変更を見落とさない）
    let rev = schedule_fetch::shared_revision(shared).map_err(|e| watch::with(|w| w.last_error = e)).ok();
    let got = check_plan(true, true, false, behind, rev, sig, known, mine);
    if got == Check::Same {
        watch::with(|w| w.mark_verified(watch::clock(), rev, false, sig, 0.0));
    }
    (got, sig) // 共有が読めなければ `Unknown`。写しがあるなら黙って使い続ける
}

/// 画面へ出す状態。**覚えていることは画面に書く**——黙って古い写しを見せると「他の PC の変更が来ない」と受け取られる。
pub fn status_of(w: &Watch, set: Settings, configured: bool, now: f64) -> Value {
    let tenth = |x: f64| (x * 10.0).round() / 10.0;
    let age = |t: f64| (t != 0.0).then(|| tenth(now - t));
    json!({
        "enabled": set.enabled, "running": w.running, "intervalSec": set.interval_sec as i64, "pauseSec": set.pause_sec as i64,
        "revision": w.revision, "snapshotAgeSec": age(w.snapshot_at), "verifiedAgeSec": age(w.verified_at),
        "lastChangeAgeSec": age(w.last_change_at), "pausedForSec": Some(tenth(w.paused_until - now)).filter(|s| *s > 0.0),
        "checks": w.checks, "fetches": w.fetches, "lastError": w.last_error, "configured": configured,
    })
}

fn live_status() -> Map<String, Value> {
    let configured = plan_prep::place().is_some_and(|p| p.shared.is_some());
    let mut v = watch::with(|w| status_of(w, live_settings(), configured, watch::clock()));
    v["recordsPending"] = json!(crate::mirror_service::settling());
    v.as_object().cloned().unwrap_or_default()
}

// ---------------------------------------------------------------- 周回
static WAKE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

/// 次の周回をすぐ始めさせる。
pub fn wake() {
    *WAKE.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
    WAKE.1.notify_all();
}

fn wait(sec: f64) {
    let g = WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
    let (mut g, _) = WAKE.1.wait_timeout_while(g, Duration::from_secs_f64(sec), |woken| !*woken).unwrap_or_else(|e| e.into_inner());
    *g = false;
}

/// この結果のあと、次に確かめるまでの長さ（休み中は休みが明けるまで・`paused_for`＝残りの秒）。
fn next_wait(result: &str, set: Settings, paused_for: f64) -> f64 {
    match result {
        "paused" => if paused_for > 0.0 { paused_for } else { set.interval_sec }.max(1.0),
        "fetched" => if set.pause_sec > 0.0 { set.pause_sec } else { set.interval_sec }.max(1.0),
        "off" => set.interval_sec.max(OFF_WAIT_SEC),
        _ => set.interval_sec,
    }
}

/// 見張りを始める（窓の exe と HTTP の入口が起動時に呼ぶ。2回目以降は何もしない）。共有の場所が無ければ始めない。
pub fn start() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(|| {
            let Some(place) = plan_prep::place().filter(|p| p.shared.is_some()) else { return };
            let set = live_settings();
            watch::with(|w| w.running = true);
            if set.enabled {
                let text = format!("共有スケジュールの見張り: {}秒ごとに確かめ、取り込んだら{}秒休みます", set.interval_sec, set.pause_sec);
                mirror_service::app_log(crate::mirror_state::Level::Info, &text);
            }
            wait(FIRST_WAIT_SEC);
            loop {
                let set = live_settings();
                let got = check(&place, set);
                wait(next_wait(got, set, watch::with(|w| w.paused_until - watch::clock())));
            }
        });
    });
}

// ---------------------------------------------------------------- 口
fn ok_with(mut m: Map<String, Value>, more: Value) -> Reply {
    m.insert("ok".into(), json!(true));
    m.extend(more.as_object().cloned().unwrap_or_default());
    Reply::json(200, &Value::Object(m))
}

/// `GET /api/schedule/sync-status`。
pub fn status_get(_ask: &Ask) -> Reply {
    ok_with(live_status(), json!({}))
}

/// 画面が待つ長さの上限（窓も LAN のブラウザも、この間は答えを返さずに待つ）。
const HOLD: Duration = Duration::from_secs(20);

/// `GET /api/schedule/news?after=<改訂番号>`（§9.841）。手元の写しがその番号から変わるまで待って、いまの番号を答える。
pub fn news_get(ask: &Ask) -> Reply {
    let after = crate::query::get(ask.query, "after").and_then(|v| v.parse::<i64>().ok());
    Reply::json(200, &json!({"ok": true, "revision": watch::wait_news(HOLD, |rev| rev != after)}))
}

/// `POST /api/schedule/sync-now`（いま取り込む）。**読むだけ**なのでどのモードからも通す。
pub fn now_post(_ask: &Ask) -> Reply {
    let got = plan_prep::place().map_or(Check::Off.word(), |p| check(&p, live_settings()));
    wake();
    ok_with(live_status(), json!({"result": got}))
}

/// 書込役が「改訂番号 `rev` まで書いた」と答えた（§9.613）。覚えて、すぐ取り込みに行く。
///
/// 頼んで書いたあと、手元の写しは**まだ書く前のまま**のことがある。覚えた番号に写しが届くまでは、休みも見かけも当てにしない。
pub fn caught(rev: Option<i64>) {
    if let Some(rev) = rev {
        watch::with(|w| w.expect_revision(rev));
    }
    if let Some(p) = plan_prep::place() {
        check(&p, live_settings());
    }
    wake();
}

/// `GET /api/schedule/lock-status`（書込の錠をいま誰が持っているか・読むだけ）。
pub fn lock_get(_ask: &Ask) -> Reply {
    let Some(shared) = plan_prep::place().and_then(|p| p.shared) else {
        return Reply::json(200, &json!({"ok": true, "configured": false}));
    };
    let text = std::fs::read_to_string(shared.with_file_name(LOCK_FILENAME)).ok();
    let lock = master_lock::read_lock(text.as_deref());
    ok_with(lock_of(lock.as_ref(), chrono::Local::now().naive_local()), json!({"configured": true}))
}

fn lock_of(lock: Option<&Map<String, Value>>, now: chrono::NaiveDateTime) -> Map<String, Value> {
    let v = match lock.filter(|l| !master_lock::expired(Some(l), now)) {
        None => json!({"locked": false}),
        Some(l) => {
            let t = |k: &str| l.get(k).cloned().unwrap_or(json!(""));
            json!({"locked": true, "holderLogin": t("holder_login"), "holderPc": t("holder_pc"), "expiresAt": l.get("expires_at")})
        }
    };
    v.as_object().cloned().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SET: Settings = Settings { enabled: true, interval_sec: 15.0, pause_sec: 30.0 };

    #[test]
    fn 次に確かめるまでの長さは結果で決まる() {
        let set = |pause_sec: f64, interval_sec: f64| Settings { enabled: true, interval_sec, pause_sec };
        assert_eq!(next_wait("same", SET, 0.0), 15.0);
        assert_eq!(next_wait("unknown", SET, 9.0), 15.0);
        assert_eq!(next_wait("paused", SET, 12.5), 12.5, "休みが明けるまで");
        assert_eq!(next_wait("paused", SET, 0.2), 1.0, "細かく起きない");
        assert_eq!(next_wait("paused", SET, -1.0), 15.0);
        assert_eq!(next_wait("fetched", SET, 0.0), 30.0);
        assert_eq!(next_wait("fetched", set(0.0, 15.0), 0.0), 15.0, "休まない設定");
        assert_eq!((next_wait("off", SET, 0.0), next_wait("off", set(0.0, 90.0), 0.0)), (30.0, 90.0));
    }

    #[test]
    fn 状態は覚えた時刻を今からの秒で言う() {
        let mut w = Watch::new();
        let v = status_of(&w, SET, false, 100.0);
        assert_eq!((&v["verifiedAgeSec"], &v["pausedForSec"], &v["revision"]), (&Value::Null, &Value::Null, &Value::Null));
        assert_eq!((&v["configured"], &v["enabled"], &v["intervalSec"]), (&json!(false), &json!(true), &json!(15)));
        w.mark_verified(100.0, Some(4), true, None, 30.0);
        w.last_change_at = 99.94;
        w.last_error = "e".into();
        let v = status_of(&w, SET, true, 102.26);
        assert_eq!((&v["verifiedAgeSec"], &v["snapshotAgeSec"], &v["lastChangeAgeSec"]), (&json!(2.3), &json!(2.3), &json!(2.3)));
        assert_eq!(
            (&v["pausedForSec"], &v["fetches"], &v["lastError"], &v["configured"]),
            (&json!(27.7), &json!(1), &json!("e"), &json!(true))
        );
        assert_eq!(status_of(&w, SET, true, 130.0)["pausedForSec"], Value::Null, "明けたら言わない");
    }

    #[test]
    fn 錠は期限が切れていれば持ち主を言わない() {
        let now = crate::presence_files::parse_naive("2026-12-22T10:00:00").unwrap();
        let lock = |until: &str| json!({"holder_login": "u", "holder_pc": "PC", "expires_at": until}).as_object().cloned();
        assert_eq!(json!(lock_of(lock("2026-12-22T09:59:59").as_ref(), now)), json!({"locked": false}));
        assert_eq!(json!(lock_of(None, now)), json!({"locked": false}));
        let v = lock_of(lock("2026-12-22T10:00:10").as_ref(), now);
        assert_eq!(json!(v), json!({"locked": true, "holderLogin": "u", "holderPc": "PC", "expiresAt": "2026-12-22T10:00:10"}));
    }
}
