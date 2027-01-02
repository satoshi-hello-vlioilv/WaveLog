//! アクセスモードの答え方（P5(ae)・§9.714）。
//!
//! 起動時のモード・切り替えてよいモード・`GET /api/access-mode` の応答・
//! `POST /api/access-mode` の可否を答える。権限（`flags`）と端末の名乗りは呼び手が渡す。
//! 持ち続けるモードは `ModeHolder` が1つだけ持つ（起動時に1回決め、切り替えは可否を通ったときだけ）。

use crate::edit_levels::{column_edit_capabilities, master_edit_capabilities};
use crate::pyish::{py_str, py_strip, truthy};
use serde_json::{json, Value};
use std::sync::Mutex;

pub const MODES: [&str; 3] = ["edit", "view", "schedule"];
pub const BAD_MODE: &str = "modeはedit・view・scheduleのいずれかを指定してください。";
pub const NOT_ALLOWED: &str = "この端末はそのモードへ切り替える権限がありません。";

fn flag(flags: &Value, k: &str) -> Value {
    flags.get(k).cloned().unwrap_or(Value::Null)
}

/// 権限から決まる起動時のモード。`flags` に鍵が無ければ Python は KeyError（Err）。
pub fn initial_mode(flags: &Value) -> Result<&'static str, String> {
    let get = |k: &str| flags.get(k).ok_or(format!("KeyError: '{k}'"));
    if truthy(get("canEdit")?) {
        return Ok("edit");
    }
    if truthy(get("canSchedule")?) {
        return Ok("schedule");
    }
    Ok("view")
}

/// 切り替えてよいモード（`view` は常に・並びは edit・schedule・view）。
pub fn allowed_modes(flags: &Value) -> Result<Vec<&'static str>, String> {
    let get = |k: &str| flags.get(k).ok_or(format!("KeyError: '{k}'"));
    let mut m = Vec::new();
    if truthy(get("canEdit")?) {
        m.push("edit");
    }
    if truthy(get("canSchedule")?) {
        m.push("schedule");
    }
    m.push("view");
    Ok(m)
}

/// モード切り替えの可否 → `(状態コード, 断りの文, 切り替え先)`。
pub fn set_decide(raw: &Value, flags: &Value) -> Result<(u16, String, Option<&'static str>), String> {
    let s = if truthy(raw) { py_str(raw) } else { String::new() };
    let want = py_strip(&s);
    let Some(mode) = MODES.iter().copied().find(|m| *m == want) else {
        return Ok((400, BAD_MODE.into(), None));
    };
    if !allowed_modes(flags)?.contains(&mode) {
        return Ok((403, NOT_ALLOWED.into(), None));
    }
    Ok((200, String::new(), Some(mode)))
}

/// `GET /api/access-mode` の応答。
pub fn payload(mode: &str, flags: &Value, login_id: &Value, pc_name: &Value, pc_source: &Value, revoked: &Value) -> Result<Value, String> {
    for k in ["canEdit", "canSchedule", "canFieldReorder", "fieldReorderEquipment"] {
        flags.get(k).ok_or(format!("KeyError: '{k}'"))?;
    }
    let or = |k: &str, d: &str| flags.get(k).cloned().unwrap_or_else(|| json!(d));
    let mut out = json!({
        "ok": true, "mode": mode, "canEdit": flag(flags, "canEdit"), "canSchedule": flag(flags, "canSchedule"),
        "canFieldReorder": flag(flags, "canFieldReorder"), "fieldReorderEquipment": flag(flags, "fieldReorderEquipment"),
        "loginId": login_id, "pcName": pc_name, "pcNameSource": pc_source,
        "role": or("role", ""), "revoked": revoked, "permissionError": or("error", ""),
    });
    let obj = out.as_object_mut().expect("object");
    for caps in [master_edit_capabilities(&or("role", ""), &or("masterEditStored", "")), column_edit_capabilities(&or("columnEdit", ""))] {
        if let Value::Object(c) = caps {
            obj.extend(c);
        }
    }
    Ok(out)
}

/// 持ち続けるモード。起動時に1回決める（決めるまでは既定の `edit`・`started` が偽）。切り替えは可否を通ったときだけ。
pub struct ModeHolder(Mutex<(String, bool)>);

impl Default for ModeHolder {
    fn default() -> Self {
        Self::new()
    }
}

impl ModeHolder {
    pub fn new() -> Self {
        Self(Mutex::new(("edit".to_string(), false)))
    }
    /// まだ決めていなければ、権限から決める（決めたあとは変えない）。権限の形がおかしければ `view`（書けない側へ倒す）。
    /// 権限を**読めなかった**ときの答えは、決めたことにしない（見るだけの PC が、読めるようになっても編集のまま残った・§9.905）。
    pub fn start_once(&self, flags: &Value) -> String {
        let mut g = self.0.lock().expect("mode lock");
        if !g.1 {
            *g = (initial_mode(flags).unwrap_or("view").to_string(), flags.get("error").is_none_or(|e| !truthy(e)));
        }
        g.0.clone()
    }
    /// いまのモードと、起動時に決めたか。
    pub fn get(&self) -> (String, bool) {
        self.0.lock().expect("mode lock").clone()
    }
    /// 切り替える。通ったら新しいモード、断られたら `(状態コード, 断りの文)`。
    pub fn set(&self, raw: &Value, flags: &Value) -> Result<String, (u16, String)> {
        match set_decide(raw, flags) {
            Ok((200, _, Some(m))) => {
                *self.0.lock().expect("mode lock") = (m.to_string(), true);
                Ok(m.to_string())
            }
            Ok((status, err, _)) => Err((status, err)),
            Err(e) => Err((500, e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holder_keeps_mode_and_switches_only_when_allowed() {
        let flags = json!({"canEdit": false, "canSchedule": true});
        let h = ModeHolder::new();
        assert_eq!(h.get(), ("edit".to_string(), false));
        assert_eq!(h.start_once(&json!({"canEdit": true, "canSchedule": false, "error": "読めない"})), "edit");
        assert_eq!(h.get(), ("edit".to_string(), false), "権限を読めないうちは、決めたことにしない");
        assert_eq!(h.start_once(&flags), "schedule");
        assert_eq!(h.start_once(&json!({"canEdit": true, "canSchedule": true})), "schedule", "決めたあとは変えない");
        assert_eq!(h.get(), ("schedule".to_string(), true));
        assert_eq!(h.set(&json!("edit"), &flags), Err((403, NOT_ALLOWED.into())));
        assert_eq!(h.get().0, "schedule");
        assert_eq!(h.set(&json!(" view "), &flags), Ok("view".into()));
        assert_eq!(h.get().0, "view");
        assert_eq!(h.set(&json!("x"), &flags), Err((400, BAD_MODE.into())));
        assert_eq!(h.get().0, "view");
    }
}
