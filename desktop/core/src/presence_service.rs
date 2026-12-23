//! 在席（誰がいま繋いでいるか・§9.272）を書く係と、画面のハートビートの口（§9.676・§9.808）。
//!
//! 状態（いまの接続・接続の記録の控え・書いた時刻・片付けた時刻）はここの1か所が持つ（[`crate::presence_write::Writer`]・§9.675）。

use crate::presence_write::{Clock, Me, Writer, WRITE_INTERVAL_SEC};
use crate::{Ask, Reply};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

fn writer() -> std::sync::MutexGuard<'static, Writer> {
    static W: OnceLock<Mutex<Writer>> = OnceLock::new();
    W.get_or_init(|| Mutex::new(Writer::default())).lock().unwrap_or_else(|e| e.into_inner())
}

/// 最後に書いた在席の持ち主（置き場つき）。終わるときに閉じるために覚える（§9.677）。
struct Owner {
    dir: PathBuf,
    login: String,
    pc: String,
    version: String,
    shell: String,
}

fn last() -> std::sync::MutexGuard<'static, Option<Owner>> {
    static L: OnceLock<Mutex<Option<Owner>>> = OnceLock::new();
    L.get_or_init(|| Mutex::new(None)).lock().unwrap_or_else(|e| e.into_inner())
}

/// 窓が終わるとき: 最後に書いた在席を閉じる（在席を消し、接続の記録に終わりまでの時間を書く）。覚えが無ければ何もしない。
pub fn leave_remembered() {
    let Some(o) = last().take() else { return };
    let clk = now();
    let me = Me { login: &o.login, pc: &o.pc, mode: "", role: "", view: "", version: &o.version, shell: &o.shell };
    writer().leave(&o.dir, &me, &clk);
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

/// 在席を裏で書く係の控え（同時に1本・書く間隔を空ける）。
struct Beat {
    at: Option<Instant>,
    busy: bool,
}

static BEAT: Mutex<Beat> = Mutex::new(Beat { at: None, busy: false });

fn beat() -> std::sync::MutexGuard<'static, Beat> {
    BEAT.lock().unwrap_or_else(|e| e.into_inner())
}

/// 自分の在席を書く（裏の糸で）。画面の口は待たない——共有が遅いときに、在席を書くことがハートビートを止めては本末転倒（§9.98）。
/// 走っている間と、書く間隔の内の依頼は捨てる（次のハートビートが来る）。
fn touch_soon(view: String) {
    {
        let mut b = beat();
        if b.busy || b.at.is_some_and(|t| t.elapsed().as_secs_f64() < WRITE_INTERVAL_SEC) {
            return;
        }
        (b.at, b.busy) = (Some(Instant::now()), true);
    }
    let run = move || {
        let done = std::panic::catch_unwind(|| touch_live(&view));
        beat().busy = false;
        drop(done);
    };
    if std::thread::Builder::new().name("presence".into()).spawn(run).is_err() {
        beat().busy = false;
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
    let wrote = writer().touch(&dir, me, force, clk);
    if wrote {
        *last() = Some(Owner { dir, login: me.login.into(), pc: me.pc.into(), version: me.version.into(), shell: me.shell.into() });
    }
    wrote
}

/// `POST /api/heartbeat?view=…`: 画面が15秒ごとに送る「生きている」の知らせ（§9.98）。在席（§9.272）を裏で書き、
/// 推奨の更新の知らせ（§9.609）を返す。**切断されている端末でも断らない**——書込ではないので（§9.808）。
/// 断ると画面は「サーバーとの接続が切れました」と別の理由を言い、在席も消えて、管理する側が取り消す相手を見失う。
pub fn heartbeat_post(ask: &Ask) -> Reply {
    let view: String = crate::query::get(ask.query, "view").unwrap_or_default().chars().take(40).collect();
    touch_soon(view);
    Reply::json(200, &json!({"ok": true, "update": crate::app_update_http::beat()}))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 在席の一巡: 書く（間隔内は書かない・`force`は書く）→ 終わるときに閉じる。書く中身と切断の指示は試験表`presence_write`・`presence_files`が見る。
    #[test]
    fn touching_remembers_who_to_close() {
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
}
