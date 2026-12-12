//! 「この端末は予定を現場で動かせるか」の純粋な判定（P5(ad)・§9.713）。
//!
//! `backend/repositories/master_repo.py` の `field_reorder_equipment_list`・`field_reorder_equipment_allows`・
//! `line_ops_decide` を同じ手順で答える。モードと権限の値は呼び手が渡す（ここは何も読まない）。**まだ誰も呼ばない**。

use crate::pyish::{py_str_or_empty, py_strip, truthy};
use crate::textnorm::normalize_equipment_name;
use serde_json::Value;

/// 現場段取りの「すべての設備」。
pub const FIELD_REORDER_ALL: &str = "*";

/// 保存文字列 → 設備名の並び（`*` は `["*"]`）。区切りは `,` と `、`。
pub fn field_reorder_equipment_list(stored: &Value) -> Vec<String> {
    let s = py_strip(&py_str_or_empty(stored)).to_string();
    if s.is_empty() {
        return Vec::new();
    }
    if s == FIELD_REORDER_ALL {
        return vec![FIELD_REORDER_ALL.into()];
    }
    s.replace('、', ",").split(',').map(|p| py_strip(p).to_string()).filter(|p| !p.is_empty()).collect()
}

/// 保存内容で、指定の設備の並べ替えを許してよいか。
pub fn field_reorder_equipment_allows(stored: &Value, equipment: &Value) -> bool {
    let items = field_reorder_equipment_list(stored);
    let Some(first) = items.first() else { return false };
    if first == FIELD_REORDER_ALL {
        return true;
    }
    let target = normalize_equipment_name(equipment);
    if target.is_empty() {
        return false;
    }
    items.iter().any(|x| normalize_equipment_name(&Value::String(x.clone())) == target)
}

/// 予定を現場で動かせる端末か。スケジュールモードは可・編集モード以外は不可・
/// 編集モードはスケジュール可否か、現場段取りでその設備を持つこと。
pub fn line_ops_decide(mode: &str, flags: &Value, equipment: &Value) -> bool {
    if mode == "schedule" {
        return true;
    }
    if mode != "edit" {
        return false;
    }
    let f = |k: &str| flags.get(k).cloned().unwrap_or(Value::Null);
    truthy(&f("canSchedule")) || (truthy(&f("canFieldReorder")) && field_reorder_equipment_allows(&f("fieldReorderEquipment"), equipment))
}
