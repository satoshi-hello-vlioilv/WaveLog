//! 予定まわりのマスタを**読む**側（P5(n)・§9.697）。`backend/repositories/schedule_repo.py` の読み出しを、同じ並び・同じ絞り方で答える。
//!
//! 接続は呼び手が渡す（読み取り専用で開いた物）。Python の `ensure_*`（表が無ければ作る・列が無ければ足す）は**書く**ので
//! ここでは行わない——表が無い・列が無いは「0件／無い」として答える（Python は作ったあとに同じく 0件／無いを返す）。
//! 書き手は Python のまま。**まだ誰も呼ばない**。

use crate::pyish::py_str_or_empty;
use crate::textnorm::normalize_equipment_name;
use rusqlite::{types::ValueRef, Connection};
use serde_json::{json, Value};

/// 設備停止マスタの「すべての設備」の印。
pub const STOP_EQUIPMENT_ALL: &str = "*";

fn cell(v: ValueRef<'_>) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => json!(i),
        ValueRef::Real(f) => json!(f),
        ValueRef::Text(t) => Value::String(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(_) => Value::Null,
    }
}

/// `active = True if r is None else bool(r)`（`有効` 列の読み方）。
fn is_active(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

fn select(c: &Connection, sql: &str, n: usize) -> Vec<Vec<Value>> {
    let Ok(mut st) = c.prepare(sql) else { return Vec::new() };
    let Ok(rows) = st.query_map([], |r| (0..n).map(|i| Ok(cell(r.get_ref(i)?))).collect::<rusqlite::Result<Vec<Value>>>()) else {
        return Vec::new();
    };
    rows.filter_map(Result::ok).collect()
}

/// 稼働カレンダーの行（`calendar_rows`）。設備を渡さなければ全設備既定（設備名が空）・渡せばその設備専用の行だけ。
pub fn calendar_rows(c: &Connection, equipment: &Value) -> Vec<Vec<Value>> {
    let target = if crate::pyish::truthy(equipment) { normalize_equipment_name(equipment) } else { String::new() };
    select(
        c,
        "SELECT [カレンダーID],[設備名],[区分],[曜日],[日付],[稼働],[開始時刻],[終了時刻],[表示順],[有効] FROM [稼働カレンダーマスタ] ORDER BY [設備名],[区分],[曜日],[日付],[表示順]",
        10,
    )
    .into_iter()
    .filter(|r| is_active(&r[9]) && normalize_equipment_name(&r[1]) == target)
    .collect()
}

/// 保存文字列 → 設備名のリスト（`stop_equipment_list`）。`*` は `["*"]`。
pub fn stop_equipment_list(stored: &Value) -> Vec<String> {
    let s = py_str_or_empty(stored);
    let s = crate::pyish::py_strip(&s);
    if s.is_empty() {
        return Vec::new();
    }
    if s == STOP_EQUIPMENT_ALL {
        return vec![STOP_EQUIPMENT_ALL.to_string()];
    }
    s.replace('、', ",").split(',').map(|p| crate::pyish::py_strip(p).to_string()).filter(|p| !p.is_empty()).collect()
}

/// この対象設備に、指定の設備が含まれるか（`stop_equipment_matches`）。
pub fn stop_equipment_matches(stored: &Value, equipment: &Value) -> bool {
    let items = stop_equipment_list(stored);
    if items.is_empty() {
        return false;
    }
    if items[0] == STOP_EQUIPMENT_ALL {
        return true;
    }
    let target = normalize_equipment_name(equipment);
    if target.is_empty() {
        return false;
    }
    items.iter().any(|x| normalize_equipment_name(&Value::String(x.clone())) == target)
}

/// 設備停止の標準所要分（`stop_reason_standard_minutes`・有効な行のうち名称が完全一致し対象設備に含む最初の行。無ければ `null`）。
pub fn stop_reason_standard_minutes(c: &Connection, equipment: &Value, name: &Value) -> Value {
    let target = py_str_or_empty(name);
    let target = crate::pyish::py_strip(&target).to_string();
    for r in select(c, "SELECT [設備名],[名称],[標準所要分],[有効] FROM [設備停止マスタ]", 4) {
        let nm = py_str_or_empty(&r[1]);
        if is_active(&r[3]) && crate::pyish::py_strip(&nm) == target && stop_equipment_matches(&r[0], equipment) {
            return r[2].clone();
        }
    }
    Value::Null
}
