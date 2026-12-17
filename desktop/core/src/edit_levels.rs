//! マスタ編集の段（4段）と表示列の編集の段（3段）の**純粋な判定**（`backend/repositories/master_repo.py`・§9.680）。
//!
//! 答えの正は Python で、試験表（`edit_levels`・`tests/lib/parity_cases.py`）で突き合わせる。**まだ誰も呼ばない**。
//! 段の保存値を読む・端末に効く行を選ぶ側は Python のまま（ここは受け取った値だけで答える）。

use crate::pyish::{py_str_or_empty, py_strip};
use crate::roles::{normalize_role, DEVELOPER, MAINTAINER, USER};
use serde_json::{json, Value};

pub const MASTER_HIDDEN: &str = "非表示";
pub const MASTER_VIEW: &str = "閲覧のみ";
pub const MASTER_PARTIAL: &str = "部分的編集可";
pub const MASTER_FULL: &str = "編集可";
/// 低い段から。
pub const MASTER_LEVELS: [&str; 4] = [MASTER_HIDDEN, MASTER_VIEW, MASTER_PARTIAL, MASTER_FULL];
pub const MASTER_DEFAULT: &str = MASTER_FULL;
/// 管理のマスタ（`部分的編集可`では書けない）のタブのキー。
pub const ADMIN_MASTER_KEYS: [&str; 6] = ["accessPermission", "pathConfig", "dataSource", "queryJoin", "cleanup", "rawTable"];

fn level_of<'a>(levels: &[&'a str], value: &Value, default: &'a str) -> &'a str {
    let v = py_str_or_empty(value);
    let v = py_strip(&v);
    levels.iter().copied().find(|l| *l == v).unwrap_or(default)
}

fn rank(levels: &[&str], l: &str) -> usize {
    levels.iter().position(|x| *x == l).unwrap_or(0)
}

/// 保存値 → 4段のどれか。知らない綴り・空欄は既定（編集可）。
pub fn normalize_master_edit(value: &Value) -> &'static str {
    let found = level_of(&MASTER_LEVELS, value, MASTER_DEFAULT);
    MASTER_LEVELS.iter().copied().find(|l| *l == found).unwrap_or(MASTER_DEFAULT)
}

pub fn master_edit_rank(value: &Value) -> usize {
    rank(&MASTER_LEVELS, normalize_master_edit(value))
}

/// その区分に付与できる上限（設備作業者だけが非表示）。
pub fn master_edit_cap(role: &Value) -> &'static str {
    match normalize_role(role) {
        DEVELOPER | MAINTAINER | USER => MASTER_FULL,
        _ => MASTER_HIDDEN,
    }
}

/// その区分で選べる段（上限まで・低い段から）。
pub fn master_edit_options(role: &Value) -> Vec<&'static str> {
    let top = master_edit_rank(&json!(master_edit_cap(role)));
    MASTER_LEVELS.iter().copied().filter(|l| rank(&MASTER_LEVELS, l) <= top).collect()
}

/// 保存値に区分の上限を掛けた実際に効く段。
pub fn master_edit_effective(role: &Value, stored: &Value) -> &'static str {
    let want = normalize_master_edit(stored);
    let cap = master_edit_cap(role);
    if rank(&MASTER_LEVELS, want) <= rank(&MASTER_LEVELS, cap) {
        want
    } else {
        cap
    }
}

/// この段で何ができるか（`open`＝画面を開く・`write`＝その`scope`のマスタへ書く）。
pub fn master_edit_can(level: &Value, action: &str, scope: &Value) -> bool {
    let lv = normalize_master_edit(level);
    match action {
        "open" => lv != MASTER_HIDDEN,
        "write" => match lv {
            MASTER_FULL => true,
            // 空は`field`と読む（Python の`str(scope or 'field')`）。`admin`でなければ書ける
            MASTER_PARTIAL => py_str_or_empty(scope) != "admin",
            _ => false,
        },
        _ => false,
    }
}

/// 画面へ渡す「できること」。
pub fn master_edit_capabilities(role: &Value, stored: &Value) -> Value {
    let lv = json!(master_edit_effective(role, stored));
    let (field, admin) = (json!("field"), json!("admin"));
    json!({"masterEdit": lv,
           "masterEditStored": normalize_master_edit(stored),
           "masterEditCap": master_edit_cap(role),
           "canOpenMaster": master_edit_can(&lv, "open", &field),
           "canEditFieldMaster": master_edit_can(&lv, "write", &field),
           "canEditAdminMaster": master_edit_can(&lv, "write", &admin),
           "adminMasters": ADMIN_MASTER_KEYS})
}

/// タブのキー → `admin`（管理のマスタ）／`field`（現場のマスタ）。
pub fn master_scope_of(key: &Value) -> &'static str {
    let k = py_str_or_empty(key);
    if ADMIN_MASTER_KEYS.contains(&py_strip(&k)) {
        "admin"
    } else {
        "field"
    }
}

/// その区分にその段を与えてよいか。`(ok, 理由)`。
pub fn master_edit_check(role: &Value, level: &Value) -> (bool, String) {
    let r = normalize_role(role);
    let lv = normalize_master_edit(level);
    let cap = master_edit_cap(&json!(r));
    if rank(&MASTER_LEVELS, lv) <= rank(&MASTER_LEVELS, cap) {
        return (true, String::new());
    }
    (
        false,
        format!(
            "権限区分「{r}」に「{lv}」は与えられません（上限は「{cap}」）。先に権限区分を上げるか、マスタ編集を上限までにしてください。"
        ),
    )
}

// ---- 書込ガードの「マスタ編集の段」（`master_write_check`・§9.744） -----------------------------------

/// この Blueprint の書込にはマスタ編集の段が掛かる（書き漏らしは安全側＝網を張る側）。
pub const MASTER_WRITE_BLUEPRINTS: [&str; 5] = ["masters", "path_config", "master_tables", "cleanup", "rne"];
/// Blueprint ごと管理のマスタ。
const ADMIN_WRITE_BLUEPRINTS: [&str; 4] = ["path_config", "master_tables", "cleanup", "rne"];
/// `masters` の中で名指しの管理のマスタ。
const ADMIN_WRITE_ENDPOINTS: [&str; 7] = [
    "masters.access_permission_master_register",
    "masters.access_permission_master_update",
    "masters.access_permission_master_delete",
    "masters.query_join_master_register",
    "masters.query_join_master_update",
    "masters.query_join_master_delete",
    "masters.query_join_master_builtin",
];
/// 「見せ方」の保存。段は掛からない。
const EXEMPT_ENDPOINTS: [&str; 27] = [
    "masters.column_layout_master_save",
    "masters.column_layout_master_scope",
    "masters.column_preset_master_save",
    "masters.column_preset_master_update",
    "masters.column_preset_master_delete",
    "masters.display_rule_master_save",
    "masters.display_rule_master_delete",
    "masters.list_view_master_save",
    "masters.sort_preset_register",
    "masters.sort_preset_use",
    "masters.sort_preset_delete",
    "masters.filter_preset_register",
    "masters.filter_preset_use",
    "masters.filter_preset_delete",
    "masters.filter_preset_marks",
    "masters.filter_preset_owner",
    "masters.filter_preset_combo",
    "masters.filter_preset_update",
    "masters.schedule_column_master_save",
    "masters.schedule_content_master_save",
    "masters.dashboards_create",
    "masters.dashboards_update",
    "masters.dashboards_delete",
    "masters.dashboards_hidden",
    "masters.dashboard_sets_create",
    "masters.dashboard_sets_update",
    "masters.dashboard_sets_delete",
];
/// 測定画面からの間接登録（通してよいかは `role_can(…, "choice:inline-add")`）。
const INLINE_ENDPOINTS: [&str; 1] = ["masters.operation_choice_register"];

/// その書込は管理のマスタか現場のマスタか。
pub fn master_write_scope(blueprint: &Value, endpoint: &Value) -> &'static str {
    let (bp, ep) = (py_str_or_empty(blueprint), py_str_or_empty(endpoint));
    if ADMIN_WRITE_ENDPOINTS.contains(&ep.as_str()) || ADMIN_WRITE_BLUEPRINTS.contains(&bp.as_str()) {
        "admin"
    } else {
        "field"
    }
}

/// マスタへの書込を通してよいか。`(ok, 理由)`。
pub fn master_write_check(role: &Value, level: &Value, blueprint: &Value, endpoint: &Value) -> (bool, String) {
    let (bp, ep) = (py_str_or_empty(blueprint), py_str_or_empty(endpoint));
    if !MASTER_WRITE_BLUEPRINTS.contains(&bp.as_str()) {
        return (true, String::new());
    }
    if EXEMPT_ENDPOINTS.contains(&ep.as_str()) {
        return (true, String::new());
    }
    if INLINE_ENDPOINTS.contains(&ep.as_str()) && crate::roles::role_can(role, "choice:inline-add", &Value::Null) {
        return (true, String::new());
    }
    let lv = master_edit_effective(role, level);
    let scope = master_write_scope(blueprint, endpoint);
    if master_edit_can(&json!(lv), "write", &json!(scope)) {
        return (true, String::new());
    }
    if lv == MASTER_PARTIAL {
        return (false, "この端末のマスタ編集は「部分的編集可」です。権限・置き場・接続などの管理のマスタは変更できません。".to_string());
    }
    (
        false,
        format!(
            "この端末のマスタ編集は「{lv}」です（権限区分: {}）。マスタは変更できません。変更が要る場合は、アクセス権限マスタで「マスタ編集」を上げてもらってください。",
            normalize_role(role)
        ),
    )
}

pub const COLUMN_NONE: &str = "変更不可";
pub const COLUMN_SELF: &str = "自分の分だけ";
pub const COLUMN_FULL: &str = "編集可";
pub const COLUMN_LEVELS: [&str; 3] = [COLUMN_NONE, COLUMN_SELF, COLUMN_FULL];
/// この前置きの対象（帳票の紙の配置）には表示列の編集の段が掛からない。
pub const COLUMN_EXEMPT_PREFIXES: [&str; 1] = ["report:"];

/// 表示列の編集の既定の段（編集可）。
pub fn column_edit_default() -> &'static str {
    COLUMN_FULL
}

/// 保存値 → 3段のどれか。知らない綴り・空欄は既定（編集可）。
pub fn normalize_column_edit(value: &Value) -> &'static str {
    let found = level_of(&COLUMN_LEVELS, value, COLUMN_FULL);
    COLUMN_LEVELS.iter().copied().find(|l| *l == found).unwrap_or(COLUMN_FULL)
}

/// この段で何ができるか（`own`＝自分だけの見せ方・`common`＝みんなと同じ）。
pub fn column_edit_can(level: &Value, action: &str) -> bool {
    let lv = normalize_column_edit(level);
    match action {
        "own" => lv == COLUMN_SELF || lv == COLUMN_FULL,
        "common" => lv == COLUMN_FULL,
        _ => false,
    }
}

pub fn column_edit_capabilities(level: &Value) -> Value {
    json!({"columnEdit": normalize_column_edit(level),
           "canEditOwnColumns": column_edit_can(level, "own"),
           "canEditCommonColumns": column_edit_can(level, "common")})
}

/// その対象に「表示列の編集」の段が掛かるか。
pub fn column_edit_applies(target: &Value) -> bool {
    let t = py_str_or_empty(target);
    !COLUMN_EXEMPT_PREFIXES.iter().any(|p| t.starts_with(p))
}

pub fn column_edit_for_target(level: &Value, target: &Value) -> Value {
    if !column_edit_applies(target) {
        return json!({"columnEdit": COLUMN_FULL, "canEditOwnColumns": true, "canEditCommonColumns": true});
    }
    column_edit_capabilities(level)
}

/// 列の見せ方を保存してよいか。`owner`は保存先（空＝みんなと同じ）。`(ok, 理由)`。
pub fn column_edit_check(level: &Value, owner: &Value, target: &Value) -> (bool, String) {
    if crate::pyish::truthy(target) && !column_edit_applies(target) {
        return (true, String::new());
    }
    if !column_edit_can(level, "own") {
        return (false, "この端末の「表示列の編集」は「変更不可」です。列の並び・幅・表示は保存されません。変更が要る場合は、アクセス権限マスタで「表示列の編集」を上げてもらってください。".into());
    }
    if !crate::pyish::truthy(owner) && !column_edit_can(level, "common") {
        return (false, "この端末の「表示列の編集」は「自分の分だけ」です。みんなと同じ表示列は変えられません。列の設定で「自分だけ」に切り替えてから変えてください。".into());
    }
    (true, String::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        assert_eq!(normalize_master_edit(&json!("x")), MASTER_FULL);
        assert_eq!(master_edit_effective(&json!("設備作業者"), &json!("編集可")), MASTER_HIDDEN);
        assert!(master_edit_can(&json!("部分的編集可"), "write", &json!("field")));
        assert!(!master_edit_can(&json!("部分的編集可"), "write", &json!("admin")));
        assert!(!column_edit_applies(&json!("report:A")));
        assert!(!column_edit_check(&json!("自分の分だけ"), &json!(""), &json!("")).0);
    }
}
