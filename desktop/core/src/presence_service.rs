//! 在席（誰がいま繋いでいるか・§9.272）を書く係と、画面のハートビートの口（§9.676・§9.808）。
//!
//! 状態（いまの接続・接続の記録の控え・書いた時刻・片付けた時刻）はここの1か所が持つ（[`crate::presence_write::Writer`]・§9.675）。

use crate::presence_write::{Clock, Me, Writer, WRITE_INTERVAL_SEC};
use crate::{Ask, Reply};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

/// 在席を書く係を1回だけ借りる。**人ごとに1つ**——1つを使い回すと、2人が交互に知らせるたびに「新しい接続」と数える（§9.835）。
fn writer<R>(me: &Me, f: impl FnOnce(&mut Writer) -> R) -> R {
    static W: Mutex<BTreeMap<(String, String), Writer>> = Mutex::new(BTreeMap::new());
    f(W.lock().unwrap_or_else(|e| e.into_inner()).entry((me.login.into(), me.pc.into())).or_default())
}

/// 書いた在席の持ち主（置き場つき）。終わるときに閉じるために覚える（§9.677）。この PC の人と、ブラウザの相手（§9.835）。
struct Owner {
    dir: PathBuf,
    login: String,
    pc: String,
    version: String,
    shell: String,
}

fn wrote_for() -> std::sync::MutexGuard<'static, Vec<Owner>> {
    static L: Mutex<Vec<Owner>> = Mutex::new(Vec::new());
    L.lock().unwrap_or_else(|e| e.into_inner())
}

/// 窓が終わるとき: 書いた在席を閉じる（在席を消し、接続の記録に終わりまでの時間を書く）。覚えが無ければ何もしない。
pub fn leave_remembered() {
    let (all, clk) = (std::mem::take(&mut *wrote_for()), now());
    for o in all {
        let me = Me { login: &o.login, pc: &o.pc, mode: "", role: "", view: "", version: &o.version, shell: &o.shell };
        writer(&me, |w| w.leave(&o.dir, &me, &clk));
    }
}

/// 在席の置き場と、どこから決まったか（共有のマスタ → 共有の作業予定 → この端末の手元）。
pub fn place() -> Option<(PathBuf, &'static str)> {
    if let Some(sh) = crate::master_service::current_share() {
        return sh.src.parent().map(|p| (p.join("presence"), "master"));
    }
    if let Some(shared) = crate::plan_prep::place().and_then(|p| p.shared) {
        return shared.parent().map(|p| (p.join("presence"), "schedule"));
    }
    let root = crate::env::root()?;
    Some((crate::paths::work_dir(root, &crate::paths::std_env).join("presence"), "local"))
}

/// 本物の「いま」。
pub fn now() -> Clock {
    let now = chrono::Local::now();
    Clock { epoch: now.timestamp_micros() as f64 / 1e6, local: now.naive_local() }
}

/// 在席を裏で書く係の控え（人ごとに同時に1本・書く間隔を空ける）。
#[derive(Default)]
struct Beat {
    at: Option<Instant>,
    busy: bool,
}

static BEATS: Mutex<BTreeMap<(String, String), Beat>> = Mutex::new(BTreeMap::new());

/// `who`（ログイン ID・PC 名）の控えを1回だけ借りる。
fn beat<R>(who: &(String, String), f: impl FnOnce(&mut Beat) -> R) -> R {
    f(BEATS.lock().unwrap_or_else(|e| e.into_inner()).entry(who.clone()).or_default())
}

/// 自分の在席を書く（裏の糸で）。画面の口は待たない——共有が遅いときに、在席を書くことがハートビートを止めては本末転倒（§9.98）。
/// 走っている間と、書く間隔の内の依頼は捨てる（次のハートビートが来る）。
fn touch_soon(view: String) {
    let who = crate::plan_live::me();
    let rest = beat(&who, |b| {
        let rest = b.busy || b.at.is_some_and(|t| t.elapsed().as_secs_f64() < WRITE_INTERVAL_SEC);
        if !rest {
            (b.at, b.busy) = (Some(Instant::now()), true);
        }
        rest
    });
    if rest {
        return;
    }
    let me = who.clone();
    // ブラウザの相手の在席は、その相手の名乗りで書く（裏の糸へ名乗りを運ぶ・§9.835）
    let run = crate::peer::carry(move || {
        let done = std::panic::catch_unwind(|| touch_live(&view));
        beat(&me, |b| b.busy = false);
        drop(done);
    });
    if std::thread::Builder::new().name("presence".into()).spawn(run).is_err() {
        beat(&who, |b| b.busy = false);
    }
}

fn touch_live(view: &str) {
    let Some((dir, _)) = place() else { return };
    let flags = crate::plan_live::live_flags();
    let (login, pc) = crate::plan_live::me();
    let (mode, shell) = (crate::access_service::mode(), crate::build_info::shell_mark());
    let role = flags.get("role").and_then(Value::as_str).unwrap_or("");
    let me = Me { login: &login, pc: &pc, mode: &mode, role, view, version: crate::presence_admin::running_version(), shell: &shell };
    touch(dir, &me, true, &now());
}

/// 在席を書き、書けたら持ち主を覚える（終わるときに閉じるため）。
fn touch(dir: PathBuf, me: &Me, force: bool, clk: &Clock) -> bool {
    let wrote = writer(me, |w| w.touch(&dir, me, force, clk));
    if wrote {
        let mut all = wrote_for();
        all.retain(|o| (o.login.as_str(), o.pc.as_str()) != (me.login, me.pc));
        all.push(Owner { dir, login: me.login.into(), pc: me.pc.into(), version: me.version.into(), shell: me.shell.into() });
    }
    wrote
}

/// `POST /api/heartbeat?view=…`: 画面が15秒ごとに送る「生きている」の知らせ（§9.98）。在席（§9.272）を裏で書き、
/// 推奨の更新の知らせ（§9.609）を返す。**切断されている端末でも断らない**——書込ではないので（§9.808）。
/// 断ると画面は「サーバーとの接続が切れました」と別の理由を言い、在席も消えて、管理する側が取り消す相手を見失う。
pub fn heartbeat_post(ask: &Ask) -> Reply {
    let view: String = crate::query::get(ask.query, "view").unwrap_or_default().chars().take(40).collect();
    touch_soon(view);
    // この PC を更新する知らせと頼みは、この PC の窓にだけ。ブラウザは `version` が変わったら画面を読み直す（§9.843）
    let here = crate::peer::now().is_none();
    let of = |f: fn() -> Value| if here { f() } else { Value::Null };
    let (update, asked) = (of(crate::app_update_http::beat), of(crate::server_update::beat));
    let version = crate::presence_admin::running_version();
    let masters = crate::master_watcher::beat(); // 変わったら画面が覚えた設定を読み直す（§9.930）
    let v = json!({"ok": true, "version": version, "update": update, "updateAsk": asked, "browser": crate::browsers::beat(), "masters": masters});
    Reply::json(200, &v)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 在席の一巡: 書く（間隔内は書かない・`force`は書く）→ 終わるときに閉じる。書く中身と切断の指示は試験表`presence_write`・`presence_files`が見る。
    /// 「誰の在席を閉じるか」の覚えはプロセスに1つ。同時に走ると、片方の片付けがもう片方の人まで閉じる。
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn touching_remembers_who_to_close() {
        let _turn = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("wl-presence-svc-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        let me = Me { login: "svc-u", pc: "svc-pc", mode: "edit", role: "", view: "", version: "1.0.0", shell: "" };
        let entry = d.join("svc-pc@svc-u.json");
        assert!(touch(d.clone(), &me, true, &now()));
        assert!(entry.exists());
        assert!(!touch(d.clone(), &me, false, &now()), "20秒未満は書かない");
        leave_remembered();
        assert!(!entry.exists(), "終わったら在席は消える");
        assert!(d.join("history").join("svc-pc@svc-u.json").exists(), "接続の記録は残る");
        leave_remembered(); // 2回目は何もしない
        std::fs::remove_dir_all(&d).ok();
    }

    /// 2人が交互に知らせても、それぞれ1つの接続のまま。終わるときは2人とも閉じる（ブラウザの相手・§9.835）。
    #[test]
    fn 交互に知らせる2人はそれぞれ1つの接続() {
        let _turn = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("wl-presence-two-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        let me = |pc: &'static str| Me { login: "two-u", pc, mode: "edit", role: "", view: "", version: "1.0.0", shell: "" };
        for _ in 0..3 {
            assert!(touch(d.clone(), &me("two-a"), true, &now()) && touch(d.clone(), &me("two-b"), true, &now()));
        }
        leave_remembered();
        for pc in ["two-a", "two-b"] {
            assert!(!d.join(format!("{pc}@two-u.json")).exists(), "{pc} の在席は消える");
            let h = std::fs::read_to_string(d.join("history").join(format!("{pc}@two-u.json"))).unwrap();
            assert_eq!(serde_json::from_str::<Value>(&h).unwrap()["sessions"], 1, "{pc}: {h}");
        }
        std::fs::remove_dir_all(&d).ok();
    }
}
