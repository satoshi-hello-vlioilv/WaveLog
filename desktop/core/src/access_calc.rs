//! 端末のモードと書込の門の**純粋な判定**（§9.678・§9.808）: 非GETの書込を通すか（`write_decision`）・
//! 権限からの初期モードと切り替えられるモード・使えない PC 名。
//!
//! ここは受け取った値だけで答える（モードを持つ・権限を読む・請求を扱うのは `access_service`・`master_guard`）。
//! 表（`WRITE_ALLOWED`・`EXTRA_MODES`・`READ_ONLY_POST`）のキーは Blueprint 名と `Blueprint名.関数名`（Flask の頃の綴りのまま）。
//! **表に無い Blueprint は素通し**なので、書く口を足したら必ずここへ載せる（`test_modeguard`が実物のソースと突き合わせる）。
//! 消す前の Python の答えは試験表 `access_guard` に凍結してある。

use crate::pyish::{py_str_or_empty, py_strip};
use serde_json::Value;

const WRITE_ALLOWED: &[(&str, &[&str])] = &[
    ("measurement", &["edit"]),
    ("masters", &["edit"]),
    ("path_config", &["edit"]),
    ("rne", &["edit"]),
    ("schedule", &["schedule"]),
    ("logs", &["edit"]),
    ("cleanup", &["edit"]),
    ("master_tables", &["edit"]),
    ("schedule_start", &["edit"]),
    ("presence", &["edit", "schedule", "view"]),
    ("core", &["edit"]),
    // ブラウザの許可。サーバー役の PC の人なら、測定中でも閲覧中でも決められる（誰が決めてよいかは browsers が見る）
    ("browsers", &["edit", "schedule", "view"]),
];

const EXTRA_MODES: &[(&str, &[&str])] = &[
    ("schedule.plan_reorder", &["edit"]),
    ("schedule_start.run_mode_set", &["schedule"]),
    ("schedule_start.plan_progress", &["schedule"]),
    ("schedule_start.lot_identity_set", &["schedule"]),
    ("schedule.plan_update", &["edit"]),
    ("schedule.session_acquire", &["edit"]),
    ("schedule.session_heartbeat", &["edit"]),
    ("schedule.session_release", &["edit", "view"]),
    ("schedule.session_take_over", &["edit"]),
    ("schedule.calendar_save", &["edit"]),
    ("schedule.stop_reason_register", &["edit"]),
    ("schedule.stop_reason_update", &["edit"]),
    ("schedule.stop_reason_delete", &["edit"]),
    ("schedule.stop_category_register", &["edit"]),
    ("schedule.stop_category_update", &["edit"]),
    ("schedule.stop_category_delete", &["edit"]),
    ("schedule.row_style_register", &["edit"]),
    ("schedule.row_style_update", &["edit"]),
    ("schedule.row_style_delete_route", &["edit"]),
    ("schedule.shift_pattern_save", &["edit"]),
    ("schedule.shift_pattern_delete_route", &["edit"]),
    ("schedule.load_factor_override_save", &["edit"]),
    ("masters.bladeset_design_save", &["schedule"]),
    ("masters.bladeset_design_delete", &["schedule"]),
    ("masters.bladeset_history_add", &["schedule"]),
    ("masters.bladeset_history_delete", &["schedule"]),
    ("masters.stop_reason_duplicate_route", &["schedule"]),
    ("masters.stop_rule_save", &["schedule"]),
    ("masters.stop_sub_register", &["schedule"]),
    ("masters.stop_sub_update", &["schedule"]),
    ("masters.stop_sub_delete_route", &["schedule"]),
    ("masters.stop_minutes_register", &["schedule"]),
    ("masters.stop_minutes_update", &["schedule"]),
    ("masters.stop_minutes_delete_route", &["schedule"]),
    ("masters.schedule_column_master_save", &["schedule"]),
    ("masters.schedule_content_master_save", &["schedule"]),
    ("measurement.backup_delete", &["schedule"]),
    ("core.app_shortcut_create", &["edit", "schedule", "view"]),
    ("core.app_shortcut_decline", &["edit", "schedule", "view"]),
    // 誰が頼めるかは区分が決める。いつ開き直すかは頼まれた PC の側が決めるので、頼む人のモードは問わない（§9.843）
    ("core.server_update_ask", &["edit", "schedule", "view"]),
    ("core.demo_set", &["edit", "schedule", "view"]),
    ("masters.filter_preset_register", &["schedule"]),
    ("masters.filter_preset_delete", &["schedule"]),
    ("masters.filter_preset_use", &["schedule"]),
    ("masters.filter_preset_marks", &["schedule"]),
    ("masters.filter_preset_owner", &["schedule"]),
    ("masters.filter_preset_combo", &["schedule"]),
    ("masters.filter_preset_update", &["schedule"]),
    ("masters.column_layout_master_save", &["schedule"]),
    ("masters.column_layout_master_scope", &["schedule"]),
    ("masters.list_view_master_save", &["schedule"]),
    ("masters.display_rule_master_save", &["schedule"]),
    ("masters.display_rule_master_delete", &["schedule"]),
    ("masters.sort_preset_register", &["schedule"]),
    ("masters.sort_preset_delete", &["schedule"]),
    ("masters.sort_preset_use", &["schedule"]),
    ("masters.dashboards_create", &["schedule"]),
    ("masters.dashboards_update", &["schedule"]),
    ("masters.dashboards_delete", &["schedule"]),
    ("masters.dashboards_hidden", &["schedule"]),
    ("masters.dashboard_sets_create", &["schedule"]),
    ("masters.dashboard_sets_update", &["schedule"]),
    ("masters.dashboard_sets_delete", &["schedule"]),
];

const READ_ONLY_POST: &[&str] =
    &["masters.operation_choice_used", "path_config.data_source_master_probe", "rne.rne_extract_run", "schedule.owner_probe"];

const LOCAL_ONLY: &[&str] = &["presence"];
pub const FIELD_REORDER: &[&str] = &["schedule.plan_reorder"];
const SELF_LIFECYCLE: &[&str] = &["app_quit", "shutdown"];
const USELESS_PC_NAMES: &[&str] =
    &["", "localhost", "localhost.localdomain", "local", "unknown", "(none)", "none", "127.0.0.1", "::1", "ip6-localhost"];

fn lookup<'a>(table: &'a [(&'a str, &'a [&'a str])], key: &str) -> Option<&'a [&'a str]> {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

/// 非GETの書込を通すか。→ `(状態コード, 断りの文, 効いている切断の指示)`。通すなら `(0, "", None)`。
/// 入力の読み方・順番は Python の `write_decision` と同じ（`revoked`は {by, byPc, reason, remainingSec} か null）。
#[allow(clippy::too_many_arguments)]
pub fn write_decision(
    method: &str,
    endpoint: Option<&str>,
    blueprint: Option<&str>,
    mode: &str,
    revoked: &Value,
    relayed_ok: bool,
    master_reason: Option<&str>,
    field_ok: bool,
) -> (u16, String, Value) {
    let pass = (0, String::new(), Value::Null);
    let ep = endpoint.unwrap_or("");
    let has_ep = endpoint.is_some();
    if method == "GET" {
        return pass;
    }
    if has_ep && READ_ONLY_POST.contains(&ep) {
        return pass;
    }
    if has_ep && SELF_LIFECYCLE.contains(&ep) {
        return pass;
    }
    if !revoked.is_null() && !blueprint.is_some_and(|b| LOCAL_ONLY.contains(&b)) {
        let s = |k: &str| match revoked.get(k) {
            Some(v) if crate::pyish::truthy(v) => py_str_or_empty(v),
            _ => "不明".to_string(),
        };
        let reason = revoked.get("reason").filter(|v| crate::pyish::truthy(v)).map(py_str_or_empty);
        let remaining = revoked.get("remainingSec").and_then(Value::as_i64).unwrap_or(0);
        let msg = format!(
            "この端末は接続を解除されています（{}／{}、あと約{}分）。{}",
            s("by"),
            s("byPc"),
            (remaining.div_euclid(60) + 1).max(1),
            reason.map(|r| format!(" 理由: {r}")).unwrap_or_default()
        );
        return (403, msg, revoked.clone());
    }
    if relayed_ok {
        return pass;
    }
    let Some(bp) = blueprint else { return pass };
    let Some(allowed) = lookup(WRITE_ALLOWED, bp) else { return pass };
    let extra = if has_ep { lookup(EXTRA_MODES, ep) } else { None };
    if allowed.contains(&mode) {
        return master_gate(master_reason);
    }
    if extra.is_some_and(|e| e.contains(&mode)) {
        if mode == "edit" && has_ep && FIELD_REORDER.contains(&ep) && !field_ok {
            return (403, "この端末には現場段取り(並べ替え)の権限がありません。".into(), Value::Null);
        }
        return master_gate(master_reason);
    }
    (403, "現在のモードでは、この操作は実行できません。".into(), Value::Null)
}

fn master_gate(reason: Option<&str>) -> (u16, String, Value) {
    match reason {
        Some(r) if !r.is_empty() => (403, r.to_string(), Value::Null),
        _ => (0, String::new(), Value::Null),
    }
}

/// 権限から決まる起動時のモード（Python の`_initial_mode`）。
pub fn initial_mode(can_edit: bool, can_schedule: bool) -> &'static str {
    if can_edit {
        "edit"
    } else if can_schedule {
        "schedule"
    } else {
        "view"
    }
}

/// 切り替えられるモード（Python の`_allowed_modes`・並びは edit・schedule・view）。
pub fn allowed_modes(can_edit: bool, can_schedule: bool) -> Vec<&'static str> {
    let mut m = vec![];
    if can_edit {
        m.push("edit");
    }
    if can_schedule {
        m.push("schedule");
    }
    m.push("view");
    m
}

/// PC 名として使える字か（Python の`_usable_pc_name`）。使えなければ空。
pub fn usable_pc_name(v: &Value) -> String {
    let t = py_str_or_empty(v);
    let t = py_strip(&t).trim_matches('.');
    if t.is_empty() || USELESS_PC_NAMES.contains(&t.to_lowercase().as_str()) {
        return String::new();
    }
    t.chars().take(80).collect()
}

/// 設定で名乗った PC 名の札（Python の`_PC_NAME_OVERRIDE_LABEL`）。
pub const PC_NAME_OVERRIDE_LABEL: &str = "設定（共通設定のPC名）";

/// 出どころの並び（札と値）から使えた最初の PC 名を採る（Python の`pick_pc_name`）。戻りは `{name, source, tried}`。
pub fn pick_pc_name(candidates: &[(String, Value)]) -> Value {
    let (mut name, mut source) = (String::new(), String::new());
    let mut tried = vec![];
    for (label, raw) in candidates {
        let ok = usable_pc_name(raw);
        let shown: String = py_str_or_empty(raw).chars().take(80).collect();
        tried.push(serde_json::json!({"source": label, "value": shown, "usable": !ok.is_empty()}));
        if !ok.is_empty() && name.is_empty() {
            name = ok;
            source = label.clone();
        }
    }
    serde_json::json!({"name": name, "source": source, "tried": tried})
}

/// 設定の名乗りと覚えている答えが食い違うか（Python の`pc_name_stale`）。食い違えば決め直す。
pub fn pc_name_stale(name: &str, source: &str, override_name: &str) -> bool {
    if !override_name.is_empty() && name != override_name {
        return true;
    }
    override_name.is_empty() && source == PC_NAME_OVERRIDE_LABEL
}

/// 出どころの並びから使えた最初のログイン ID（Python の`first_login_id`）。
pub fn first_login_id(values: &[Value]) -> String {
    for v in values {
        let t = py_strip(&py_str_or_empty(v)).to_string();
        if !t.is_empty() {
            return t;
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn modes_and_names() {
        assert_eq!(initial_mode(true, true), "edit");
        assert_eq!(initial_mode(false, true), "schedule");
        assert_eq!(initial_mode(false, false), "view");
        assert_eq!(allowed_modes(true, true), ["edit", "schedule", "view"]);
        assert_eq!(usable_pc_name(&json!(" .Localhost. ")), "");
        assert_eq!(usable_pc_name(&json!("PC-01")), "PC-01");
    }

    #[test]
    fn guard_basics() {
        let none = Value::Null;
        assert_eq!(write_decision("GET", Some("schedule.plan_update"), Some("schedule"), "view", &none, false, None, true).0, 0);
        assert_eq!(write_decision("POST", Some("schedule.plan_update"), Some("schedule"), "view", &none, false, None, true).0, 403);
        assert_eq!(write_decision("POST", Some("schedule.plan_update"), Some("schedule"), "schedule", &none, false, None, true).0, 0);
        let rev = json!({"by": "boss", "byPc": "PC-B", "reason": "点検", "remainingSec": 120});
        let r = write_decision("POST", Some("masters.x"), Some("masters"), "edit", &rev, false, None, true);
        assert_eq!(r.0, 403);
        assert!(r.1.contains("boss／PC-B、あと約3分") && r.1.ends_with(" 理由: 点検"));
    }
}
