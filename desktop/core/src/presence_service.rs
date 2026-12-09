//! 在席の書く側の口（`/__core/presence/*`・Python の呼び手が `core_call` で叩く・§9.676）。
//!
//! 状態（いまの接続・接続の記録の控え・書いた時刻・片付けた時刻）はここの1か所が持つ（[`crate::presence_write::Writer`]・§9.675）。
//! **置き場（在席フォルダ）は呼び手が決めて毎回渡す**（共有のマスタ・作業予定のどちらにあるかは Python の設定の読み出し・次の小段で移す）。
//! 同じ端末の中の同時書込を1本にする（ハートビートの`touch_async`）と権限の判定は呼び手が持つ。
//! 本文の`now`（秒・省略可）は**網が時刻を固定するため**の指定（無ければ本物の「いま」）。

use crate::presence_write::{self as pw, Clock, Me, Writer};
use crate::{Ask, Reply};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

fn writer() -> std::sync::MutexGuard<'static, Writer> {
    static W: OnceLock<Mutex<Writer>> = OnceLock::new();
    W.get_or_init(|| Mutex::new(Writer::default())).lock().unwrap_or_else(|e| e.into_inner())
}

/// 最後に書いた在席の持ち主（置き場つき）。窓が終わるとき、Python の片付けを待たずに Rust が閉じるために覚える（§9.677）。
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
/// Python の片付けは窓の入力が閉じた後で、もう口に届かない（§9.676）ので、窓の側がここで閉じる。
pub fn leave_remembered() {
    let Some(o) = last().take() else { return };
    let now = chrono::Local::now();
    let clk = Clock { epoch: now.timestamp_micros() as f64 / 1e6, local: now.naive_local() };
    let me = Me { login: &o.login, pc: &o.pc, mode: "", role: "", view: "", version: &o.version, shell: &o.shell };
    writer().leave(&o.dir, &me, &clk);
}

fn body(ask: &Ask) -> Value {
    serde_json::from_slice(ask.body).unwrap_or(Value::Null)
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

/// 本物の「いま」（`now`があればその秒）。
fn clock(b: &Value) -> Clock {
    match b.get("now").and_then(Value::as_f64) {
        Some(t) => Clock {
            epoch: t,
            local: chrono::DateTime::from_timestamp(t.floor() as i64, ((t - t.floor()) * 1e9) as u32)
                .map_or_else(|| chrono::Local::now().naive_local(), |d| d.naive_utc()),
        },
        None => {
            let now = chrono::Local::now();
            Clock { epoch: now.timestamp_micros() as f64 / 1e6, local: now.naive_local() }
        }
    }
}

fn dir(b: &Value) -> PathBuf {
    PathBuf::from(text(b, "dir"))
}

fn me(b: &Value) -> Me<'_> {
    Me {
        login: text(b, "login"),
        pc: text(b, "pc"),
        mode: text(b, "mode"),
        role: text(b, "role"),
        view: text(b, "view"),
        version: text(b, "version"),
        shell: text(b, "shell"),
    }
}

/// 自分の在席を書く（`force`が無ければ書く間隔を守る）。→ `{ok, wrote}`
pub fn touch_post(ask: &Ask) -> Reply {
    let b = body(ask);
    let force = b.get("force").map(crate::pyish::truthy).unwrap_or(false);
    let wrote = writer().touch(&dir(&b), &me(&b), force, &clock(&b));
    if wrote && b.get("now").is_none() {
        let m = me(&b);
        *last() = Some(Owner { dir: dir(&b), login: m.login.into(), pc: m.pc.into(), version: m.version.into(), shell: m.shell.into() });
    }
    Reply::json(200, &json!({"ok": true, "wrote": wrote}))
}

/// 自分の在席を消し、接続の記録を閉じる。
pub fn leave_post(ask: &Ask) -> Reply {
    let b = body(ask);
    writer().leave(&dir(&b), &me(&b), &clock(&b));
    *last() = None;
    Reply::json(200, &json!({"ok": true}))
}

/// 対象の端末への切断の指示を書く。→ `{ok, wrote}`
pub fn disconnect_post(ask: &Ask) -> Reply {
    let b = body(ask);
    let wrote = pw::disconnect(&dir(&b), text(&b, "key"), text(&b, "by"), text(&b, "byPc"), text(&b, "reason"), &clock(&b));
    Reply::json(200, &json!({"ok": true, "wrote": wrote}))
}

/// 切断の指示を解く。
pub fn clear_post(ask: &Ask) -> Reply {
    let b = body(ask);
    pw::clear_revocation(&dir(&b), text(&b, "key"));
    Reply::json(200, &json!({"ok": true}))
}

/// 接続の記録を消す。→ `{ok, removed}`
pub fn forget_post(ask: &Ask) -> Reply {
    let b = body(ask);
    let removed = pw::forget_history(&dir(&b), text(&b, "key"));
    Reply::json(200, &json!({"ok": true, "removed": removed}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(h: fn(&Ask) -> Reply, v: Value) -> Value {
        let body = serde_json::to_vec(&v).unwrap();
        let ask = Ask { method: "POST", path: "", query: "", headers: vec![], body: &body };
        serde_json::from_slice(&h(&ask).body).unwrap()
    }

    /// 口の一巡: 書く（間隔内は書かない・forceは書く）→ 切断の指示 → 解く → 閉じる → 記録を消す。
    #[test]
    fn the_doors_write_and_clear_the_files() {
        let d = std::env::temp_dir().join(format!("wl-presence-svc-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        let dir = d.to_string_lossy().into_owned();
        let me = |extra: Value| {
            let mut v = json!({"dir": dir, "login": "svc-u", "pc": "svc-pc", "mode": "edit", "version": "9.9.9", "now": 1796000000.0});
            v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            v
        };
        assert_eq!(post(touch_post, me(json!({"force": true})))["wrote"], json!(true));
        assert!(d.join("svc-pc@svc-u.json").exists());
        assert!(d.join("history").join("svc-pc@svc-u.json").exists());
        assert_eq!(post(touch_post, me(json!({"now": 1796000005.0})))["wrote"], json!(false), "20秒未満は書かない");
        assert_eq!(
            post(disconnect_post, json!({"dir": dir, "key": "x@y", "by": "a", "byPc": "p", "reason": "r", "now": 1796000010.0}))["wrote"],
            json!(true)
        );
        assert!(d.join("x@y.revoke.json").exists());
        post(clear_post, json!({"dir": dir, "key": "x@y"}));
        assert!(!d.join("x@y.revoke.json").exists());
        post(leave_post, me(json!({"now": 1796000020.0})));
        assert!(!d.join("svc-pc@svc-u.json").exists(), "閉じたら在席は消える");
        // 窓が終わるとき: 覚えた持ち主（本物の時計の touch だけ覚える）を閉じる
        let mut real = me(json!({"force": true}));
        real.as_object_mut().unwrap().remove("now");
        assert_eq!(post(touch_post, real)["wrote"], json!(true));
        assert!(d.join("svc-pc@svc-u.json").exists());
        leave_remembered();
        assert!(!d.join("svc-pc@svc-u.json").exists(), "窓が終わったら在席は消える");
        leave_remembered(); // 2回目は何もしない
        assert_eq!(post(forget_post, json!({"dir": dir, "key": "svc-pc@svc-u"}))["removed"], json!(true));
        assert!(!d.join("history").join("svc-pc@svc-u.json").exists());
        std::fs::remove_dir_all(&d).ok();
    }
}
