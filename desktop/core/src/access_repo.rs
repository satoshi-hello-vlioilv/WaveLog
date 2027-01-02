//! アクセス権限マスタを読む側（P5(af)・§9.715）。
//!
//! `backend/repositories/master_repo.py` の `access_permission_master_rows`・`permission_flags` と同じ答えを、
//! **読むだけ**で出す（Python は読むときに列を足しにいくが、足せなければ無い列を空として読む——
//! ここは足さずに空として読む）。行から権限を決める判定は `roles`。端末の名乗りは呼び手が渡す。

use crate::roles::{default_permission_flags, permission_flags_from_rows};
use crate::schedule_repo::{is_active, rows_of};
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

/// 有効な登録の行（表の並び順）。表が無ければ `None`・無い列は空（NULL）。**読めないのは「登録が無い」と分けて返す**。
fn read_rows(c: &Connection) -> rusqlite::Result<Option<Vec<Vec<Value>>>> {
    let mut st = c.prepare(&format!("SELECT name FROM pragma_table_info('{PERMISSION_TABLE}')"))?;
    let have: Vec<String> = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    if have.is_empty() {
        return Ok(None);
    }
    let pick: Vec<String> =
        PERMISSION_COLUMNS.iter().map(|n| if have.iter().any(|h| h == n) { format!("[{n}]") } else { format!("NULL AS [{n}]") }).collect();
    let sql = format!("SELECT {} FROM [{PERMISSION_TABLE}] ORDER BY [表示順],[ログインID],[PC名]", pick.join(","));
    let rows = rows_of(c, &sql, &[], PERMISSION_COLUMNS.len())?;
    Ok(Some(rows.into_iter().filter(|r| is_active(&r[5])).collect()))
}

/// 有効な登録の行（読めないときも空）。
pub fn permission_rows(c: &Connection) -> Vec<Vec<Value>> {
    read_rows(c).ok().flatten().unwrap_or_default()
}

/// この端末の権限。表が無ければ既定（編集可・スケジュール不可・現場段取り不可）。読めなければ既定に理由を添える。
pub fn permission_flags(c: &Connection, login_id: &Value, pc_name: &Value) -> Value {
    match read_rows(c) {
        Ok(Some(rows)) => permission_flags_from_rows(&rows, login_id, pc_name),
        Ok(None) => default_permission_flags(),
        Err(e) => unread_flags(&e.to_string()),
    }
}

/// 権限を読めないときの答え: 既定の権限（測定は止めない）＋理由（`error`）。受けた側は、決まった権限として覚えない（§9.905）。
pub fn unread_flags(why: &str) -> Value {
    let mut v = default_permission_flags();
    v["error"] = Value::from(why);
    v
}
