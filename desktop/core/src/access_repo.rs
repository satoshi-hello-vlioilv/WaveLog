//! アクセス権限マスタを読む側（P5(af)・§9.715）。
//!
//! `backend/repositories/master_repo.py` の `access_permission_master_rows`・`permission_flags` と同じ答えを、
//! **読むだけ**で出す（Python は読むときに列を足しにいくが、足せなければ無い列を空として読む——
//! ここは足さずに空として読む）。行から権限を決める判定は `roles`。端末の名乗りは呼び手が渡す。**まだ誰も呼ばない**。

use crate::roles::{default_permission_flags, permission_flags_from_rows};
use crate::schedule_repo::{is_active, select};
use rusqlite::Connection;
use serde_json::Value;

pub const PERMISSION_TABLE: &str = "アクセス権限マスタ";

/// 読む列。**並びが呼び手の添字そのもの**（`r[8]`＝スケジュール可否…）。
pub const PERMISSION_COLUMNS: [&str; 14] = [
    "権限ID",
    "ログインID",
    "PC名",
    "編集可否",
    "表示順",
    "有効",
    "更新日時",
    "更新者ID",
    "スケジュール可否",
    "現場段取り可否",
    "現場段取り対象設備",
    "権限区分",
    "マスタ編集",
    "表示列編集",
];

fn column_names(c: &Connection) -> Option<Vec<String>> {
    let mut st = c.prepare(&format!("SELECT name FROM pragma_table_info('{PERMISSION_TABLE}')")).ok()?;
    let names: Vec<String> = st.query_map([], |r| r.get::<_, String>(0)).ok()?.filter_map(Result::ok).collect();
    Some(names)
}

/// 有効な登録の行（表の並び順）。表が無ければ空・無い列は空（NULL）。
pub fn permission_rows(c: &Connection) -> Vec<Vec<Value>> {
    let Some(have) = column_names(c).filter(|h| !h.is_empty()) else { return Vec::new() };
    let pick: Vec<String> =
        PERMISSION_COLUMNS.iter().map(|n| if have.iter().any(|h| h == n) { format!("[{n}]") } else { format!("NULL AS [{n}]") }).collect();
    let sql = format!("SELECT {} FROM [{PERMISSION_TABLE}] ORDER BY [表示順],[ログインID],[PC名]", pick.join(","));
    select(c, &sql, PERMISSION_COLUMNS.len()).into_iter().filter(|r| is_active(&r[5])).collect()
}

/// この端末の権限。表が無ければ既定（編集可・スケジュール不可・現場段取り不可）。
pub fn permission_flags(c: &Connection, login_id: &Value, pc_name: &Value) -> Value {
    match column_names(c) {
        Some(h) if !h.is_empty() => permission_flags_from_rows(&permission_rows(c), login_id, pc_name),
        _ => default_permission_flags(),
    }
}
