//! 権限区分（`backend/repositories/master_repo.py` の区分まわり）の**純粋な判定**（§9.668）: 区分の正規化と上下・
//! 何ができるか（`role_can`・`role_capabilities`）・端末に効く登録の行の選び方（`permission_row`）・登録上の区分。
//!
//! 答えの正は Python で、試験表（`roles`・`tests/lib/parity_cases.py`）で突き合わせる。**まだ誰も呼ばない**。
//! マスタを開く・端末の名乗りを決める・モードを持つ側は Python のまま（ここは受け取った値だけで答える）。

use crate::edit_levels::{column_edit_default, master_edit_effective, normalize_column_edit, normalize_master_edit, MASTER_DEFAULT};
use crate::pyish::{py_str, py_str_or_empty, py_strip, truthy};
use crate::textnorm::normalize_equipment_name;
use serde_json::{json, Value};

pub const DEVELOPER: &str = "開発者";
pub const MAINTAINER: &str = "メンテナンス者";
pub const USER: &str = "一般ユーザー";
pub const OPERATOR: &str = "設備作業者";
/// 並びは上位から。
pub const ROLES: [&str; 4] = [DEVELOPER, MAINTAINER, USER, OPERATOR];
pub const DEFAULT: &str = USER;

/// 保存値 → 4つのどれか。知らない綴り・空欄は既定（一般ユーザー）。
pub fn normalize_role(value: &Value) -> &'static str {
    let v = py_str_or_empty(value);
    let v = py_strip(&v);
    ROLES.iter().copied().find(|r| *r == v).unwrap_or(DEFAULT)
}

/// 区分の上下。大きいほど上位。
pub fn role_rank(value: &Value) -> i64 {
    match normalize_role(value) {
        DEVELOPER => 3,
        MAINTAINER => 2,
        USER => 1,
        _ => 0,
    }
}

/// 何ができるか（Python の `role_can`）。**ここ1箇所が答える**。
pub fn role_can(role: &Value, action: &str, target_role: &Value) -> bool {
    let r = normalize_role(role);
    match action {
        "app:release" | "presence:forget" => r == DEVELOPER || r == MAINTAINER,
        "presence:view" => r != OPERATOR,
        "presence:disconnect" => match r {
            DEVELOPER => true,
            MAINTAINER => normalize_role(target_role) != DEVELOPER,
            _ => false,
        },
        "role:grant" => r == DEVELOPER || role_rank(&json!(r)) > role_rank(target_role),
        "choice:inline-add" => true,
        _ => false,
    }
}

/// 画面へ渡す「できること」（Python の `role_capabilities`）。
pub fn role_capabilities(role: &Value) -> Value {
    let r = json!(normalize_role(role));
    let none = json!("");
    json!({"role": r,
           "canView": role_can(&r, "presence:view", &none),
           "canDisconnect": role_can(&r, "presence:disconnect", &none),
           "canDisconnectDeveloper": role_can(&r, "presence:disconnect", &json!(DEVELOPER)),
           "canForget": role_can(&r, "presence:forget", &none)})
}

/// その人・その端末に効く1行（無ければ None）。一致度の高い順: 両方一致 > ログインIDだけの行 > PC名だけの行 > 両方空の行。
/// 同じ段に複数あれば後ろの行が勝つ（Python の `_permission_row`）。行は列の並び（0=ID・1=ログインID・2=PC名…）。
pub fn permission_row<'a>(rows: &'a [Vec<Value>], login_id: &Value, pc_name: &Value) -> Option<&'a Vec<Value>> {
    let (tl, tp) = (normalize_equipment_name(login_id), normalize_equipment_name(pc_name));
    let (mut exact, mut login_only, mut pc_only, mut global) = (None, None, None, None);
    for r in rows {
        let cell = |i: usize| normalize_equipment_name(r.get(i).unwrap_or(&Value::Null));
        let (rl, rp) = (cell(1), cell(2));
        if !rl.is_empty() && !rp.is_empty() {
            if rl == tl && rp == tp {
                exact = Some(r);
            }
        } else if !rl.is_empty() {
            if rl == tl {
                login_only = Some(r);
            }
        } else if !rp.is_empty() {
            if rp == tp {
                pc_only = Some(r);
            }
        } else {
            global = Some(r);
        }
    }
    [exact, login_only, pc_only, global].into_iter().flatten().find(|r| !r.is_empty())
}

/// 端末ごとの**登録上の**区分（Python の `registered_roles`・表が無いとき `table_exists=false` は全員が既定）。
pub fn registered_role(rows: &[Vec<Value>], table_exists: bool, login_id: &Value, pc_name: &Value) -> &'static str {
    if !table_exists {
        return DEFAULT;
    }
    permission_row(rows, login_id, pc_name).and_then(|r| r.get(11)).map(normalize_role).unwrap_or(DEFAULT)
}

/// 登録が無い（または表が無い）端末の権限（Python の`_DEFAULT_PERMISSION_FLAGS`）。
pub fn default_permission_flags() -> Value {
    json!({"canEdit": true, "canSchedule": false, "canFieldReorder": false, "fieldReorderEquipment": "",
           "role": DEFAULT, "masterEdit": MASTER_DEFAULT, "masterEditStored": MASTER_DEFAULT,
           "columnEdit": column_edit_default(), "matchedId": Value::Null})
}

/// 登録の1行 → 画面へ渡す権限（Python の`_flags_of_row`）。**保存値ではなく効いている段を配る**。
pub fn flags_of_row(r: &[Value]) -> Value {
    let cell = |i: usize| r.get(i).cloned().unwrap_or(Value::Null);
    let role = normalize_role(&cell(11));
    let stored = normalize_master_edit(&cell(12));
    json!({"canEdit": truthy(&cell(3)), "canSchedule": truthy(&cell(8)), "canFieldReorder": truthy(&cell(9)),
           "fieldReorderEquipment": py_strip(&py_str_or_empty(&cell(10))),
           "role": role,
           "masterEdit": master_edit_effective(&json!(role), &json!(stored)), "masterEditStored": stored,
           "columnEdit": normalize_column_edit(&cell(13)),
           "matchedId": cell(0)})
}

/// 行から端末の権限を決める（Python の`permission_flags_from_rows`）。効く行が無ければ既定。
pub fn permission_flags_from_rows(rows: &[Vec<Value>], login_id: &Value, pc_name: &Value) -> Value {
    permission_row(rows, login_id, pc_name).map_or_else(default_permission_flags, |r| flags_of_row(r))
}

/// 行の中に、一般ユーザーより上位の区分があるか（Python の`has_admin_in_rows`）。
pub fn has_admin_in_rows(rows: &[Vec<Value>]) -> bool {
    let top = role_rank(&json!(USER));
    rows.iter().any(|r| role_rank(r.get(11).unwrap_or(&Value::Null)) > top)
}

/// その行は、その人・その端末に当たるか（空欄＝問わない・Python の`identity_covers`）。
pub fn identity_covers(row_login: &Value, row_pc: &Value, login_id: &Value, pc_name: &Value) -> bool {
    let n = normalize_equipment_name;
    let (rl, rp, tl, tp) = (n(row_login), n(row_pc), n(login_id), n(pc_name));
    (rl.is_empty() || rl == tl) && (rp.is_empty() || rp == tp)
}

/// 区分を`old`から`new`へ変えてよいか（Python の`role_change_decide`）。`(ok, 理由)`。
/// `me`＝操作する端末の権限（`role`・`matchedId`）。`has_admin`は必要になるまで呼ばない。
#[allow(clippy::too_many_arguments)]
pub fn role_change_decide(
    me: &Value,
    has_admin: impl FnOnce() -> bool,
    actor: (&Value, &Value),
    old_role: &Value,
    new_role: &Value,
    row: (&Value, &Value, &Value),
) -> (bool, String) {
    let (old, new) = (normalize_role(old_role), normalize_role(new_role));
    if old == new {
        return (true, String::new());
    }
    let (row_id, row_login, row_pc) = row;
    let matched = me.get("matchedId").unwrap_or(&Value::Null);
    let by_id = !row_id.is_null() && !matched.is_null() && py_str(row_id) == py_str(matched);
    let by_identity = row_id.is_null() && identity_covers(row_login, row_pc, actor.0, actor.1);
    let my_role = py_str(me.get("role").unwrap_or(&Value::Null));
    if by_id || by_identity {
        return (
            false,
            format!("自分の権限区分は自分では変更できません（いまの区分: {my_role}）。上位の区分を持つ人に変更してもらってください。"),
        );
    }
    if !has_admin() {
        return (true, String::new());
    }
    if !role_can(&json!(my_role), "role:grant", &json!(old)) {
        return (
            false,
            format!("この端末の権限区分（{my_role}）では、{old}の登録の区分を変更できません。より上位の区分を持つ人に依頼してください。"),
        );
    }
    if !role_can(&json!(my_role), "role:grant", &json!(new)) {
        return (
            false,
            format!("この端末の権限区分（{my_role}）では、{new}を与えられません。自分より上位（同格を含む）の区分は付与できません。"),
        );
    }
    (true, String::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn can_matrix() {
        let none = json!("");
        for (r, view, disc, disc_dev, forget) in [
            (DEVELOPER, true, true, true, true),
            (MAINTAINER, true, true, false, true),
            (USER, true, false, false, false),
            (OPERATOR, false, false, false, false),
        ] {
            let c = role_capabilities(&json!(r));
            assert_eq!(
                c,
                json!({"role": r, "canView": view, "canDisconnect": disc, "canDisconnectDeveloper": disc_dev, "canForget": forget})
            );
            assert_eq!(role_can(&json!(r), "app:release", &none), forget);
        }
        assert!(role_can(&json!(MAINTAINER), "role:grant", &json!(USER)));
        assert!(!role_can(&json!(MAINTAINER), "role:grant", &json!(MAINTAINER)));
        assert!(role_can(&json!(DEVELOPER), "role:grant", &json!(DEVELOPER)));
        assert!(!role_can(&json!("x"), "nothing", &none));
        assert_eq!(normalize_role(&json!(" 開発者 ")), DEVELOPER);
        assert_eq!(normalize_role(&Value::Null), DEFAULT);
    }

    #[test]
    fn row_priority() {
        let row = |id: i64, l: &str, p: &str, role: &str| {
            let mut v = vec![Value::Null; 12];
            v[0] = json!(id);
            v[1] = json!(l);
            v[2] = json!(p);
            v[11] = json!(role);
            v
        };
        let rows = vec![row(1, "", "", MAINTAINER), row(2, "ｕ", "", USER), row(3, "", "a", OPERATOR), row(4, "u", "a", DEVELOPER)];
        assert_eq!(permission_row(&rows, &json!("U"), &json!("A")).unwrap()[0], json!(4));
        assert_eq!(permission_row(&rows, &json!("U"), &json!("zz")).unwrap()[0], json!(2));
        assert_eq!(permission_row(&rows, &json!("q"), &json!("a")).unwrap()[0], json!(3));
        assert_eq!(permission_row(&rows, &json!("q"), &json!("zz")).unwrap()[0], json!(1));
        assert_eq!(registered_role(&rows, true, &json!("u"), &json!("a")), DEVELOPER);
        assert_eq!(registered_role(&rows, false, &json!("u"), &json!("a")), DEFAULT);
        assert_eq!(registered_role(&[], true, &json!("u"), &json!("a")), DEFAULT);
    }
}
