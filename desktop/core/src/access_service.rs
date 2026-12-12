//! 現在のアクセスモードを持つ口（`/__core/access/*`・Python の呼び手が `core_call` で叩く・§9.717）。
//!
//! **モードを書くのはここの1か所**（[`crate::access_state::ModeHolder`]）。権限（`flags`）の読み出しは呼び手が毎回渡す
//! （マスタの読み出しと端末の名乗りは Python が持つ・次の小段で移す）。決めるまでは既定の `edit`・`started` が偽
//! ——呼び手は偽のときに権限を渡して `start` する（権限の読み出しに失敗したまま「編集可」を答えない）。

use crate::access_state::ModeHolder;
use crate::{Ask, Reply};
use serde_json::{json, Value};
use std::sync::OnceLock;

fn holder() -> &'static ModeHolder {
    static H: OnceLock<ModeHolder> = OnceLock::new();
    H.get_or_init(ModeHolder::new)
}

fn body(ask: &Ask) -> Value {
    serde_json::from_slice(ask.body).unwrap_or(Value::Null)
}

/// いまのモードと、決めてあるか（Rust の他の口が読む）。
pub fn current() -> (String, bool) {
    holder().get()
}

/// いまのモード。→ `{ok, mode, started}`
pub fn mode_get(_ask: &Ask) -> Reply {
    let (mode, started) = holder().get();
    Reply::json(200, &json!({"ok": true, "mode": mode, "started": started}))
}

/// 起動時に権限から決める。本文 `{flags}`。→ `{ok, mode}`（権限が読めなければ 400）
pub fn start_post(ask: &Ask) -> Reply {
    match holder().start(&body(ask)["flags"]) {
        Ok(mode) => Reply::json(200, &json!({"ok": true, "mode": mode})),
        Err(e) => Reply::json(400, &json!({"ok": false, "error": e})),
    }
}

/// 切り替える。本文 `{mode, flags}`。→ 通れば `{ok, mode}`・断れば `{ok:false, status, error}`（状態は200で返し、呼び手が写す）
pub fn set_post(ask: &Ask) -> Reply {
    let b = body(ask);
    match holder().set(&b["mode"], &b["flags"]) {
        Ok(mode) => Reply::json(200, &json!({"ok": true, "mode": mode})),
        Err((status, error)) => Reply::json(200, &json!({"ok": false, "status": status, "error": error})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(h: fn(&Ask) -> Reply, v: Value) -> Value {
        let body = serde_json::to_vec(&v).unwrap();
        let ask = Ask { method: "POST", path: "", query: "", headers: vec![], body: &body };
        serde_json::from_slice(&h(&ask).body).unwrap()
    }

    /// 口の一巡: 決める前は既定（`started`偽）→ 権限から決める → 切り替え（断られたら変えない）。
    #[test]
    fn the_doors_hold_one_mode() {
        let ask = Ask { method: "GET", path: "", query: "", headers: vec![], body: b"" };
        let flags = json!({"canEdit": false, "canSchedule": true, "canFieldReorder": false, "fieldReorderEquipment": ""});
        let v: Value = serde_json::from_slice(&mode_get(&ask).body).unwrap();
        assert_eq!(v["started"], json!(false));
        assert_eq!(call(start_post, json!({"flags": flags}))["mode"], json!("schedule"));
        let v: Value = serde_json::from_slice(&mode_get(&ask).body).unwrap();
        assert_eq!((v["mode"].clone(), v["started"].clone()), (json!("schedule"), json!(true)));
        let r = call(set_post, json!({"mode": "edit", "flags": flags}));
        assert_eq!((r["ok"].clone(), r["status"].clone()), (json!(false), json!(403)));
        assert_eq!(call(set_post, json!({"mode": "view", "flags": flags}))["mode"], json!("view"));
        assert_eq!(call(set_post, json!({"mode": "zzz", "flags": flags}))["status"], json!(400));
        let v: Value = serde_json::from_slice(&mode_get(&ask).body).unwrap();
        assert_eq!(v["mode"], json!("view"));
        let bad = call(start_post, json!({"flags": {}}));
        assert_eq!(bad["ok"], json!(false));
    }
}
