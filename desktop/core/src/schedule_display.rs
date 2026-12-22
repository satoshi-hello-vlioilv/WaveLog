//! 作業スケジュールの表示の2表——スケジュール列表示マスタ・スケジュール内容表示マスタを書く側（§9.769）。
//!
//! **この2表を書くのはここの1か所**（読む口は `list_read.rs`・§9.780）。Python の `routes/masters/columns.py` の
//! `POST /api/schedule-column-master`・`POST /api/schedule-content-master` と `master_repo` の
//! `ensure_schedule_column_table`・`set_schedule_columns`・`ensure_schedule_content_table`・`set_schedule_content_items` の写し。
//!
//! 約束（Python と同じ）:
//!   * 設備ごとに**全置換**（設備名は NFKC＋大文字で比べ、同じ設備の行を全部消して入れ直す）。空の一覧＝未設定へ戻る
//!   * 渡した順がそのまま表示順（1から）。空の名前は飛ばす
//!   * 保存してよいかは端末の「表示列の編集」（`columnEdit`）。設備ごとの列はみんなで1つなので「自分の分だけ」でも断る（403）
//!   * 表は**ここだけが作る**。読む側は表が無ければ空として読む

use crate::master_http::{body_of, reply_with, tx, user_id, write, Out};
use crate::pyish::{py_str, py_str_or_empty, py_strip};
use crate::table_def::{Fail, TableDef};
use crate::textnorm::normalize_equipment_name;
use crate::{Ask, Reply};
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Map, Value};

/// 1表ぶんの違い（表・名前の列・画面へ返す字）。
struct Kind {
    table: &'static str,
    name_col: &'static str,
    index: &'static str,
    endpoint: &'static str,
    list_key: &'static str,
    list_bad: &'static str,
    message: &'static str,
    fail: &'static str,
}

const COLUMN: Kind = Kind {
    table: "スケジュール列表示マスタ",
    name_col: "列名",
    index: "IX_スケジュール列表示マスタ_設備",
    endpoint: "masters.schedule_column_master_save",
    list_key: "columns",
    list_bad: "列の指定が不正です。",
    message: "表示列を保存しました。",
    fail: "スケジュール列表示マスタ保存失敗",
};

const CONTENT: Kind = Kind {
    table: "スケジュール内容表示マスタ",
    name_col: "項目名",
    index: "IX_スケジュール内容表示マスタ_設備",
    endpoint: "masters.schedule_content_master_save",
    list_key: "items",
    list_bad: "項目の指定が不正です。",
    message: "内容欄の項目を保存しました。",
    fail: "スケジュール内容表示マスタ保存失敗",
};

fn def(k: &Kind) -> TableDef {
    TableDef::new(k.table, "ID", &[("設備名", "TEXT"), (k.name_col, "TEXT"), ("表示順", "INTEGER")], "[表示順],[ID]")
        .expect("スケジュール表示の列")
}

/// 表を用意する（無ければ作り、在れば足りない列を足す）。作ったときだけ true。
fn ensure(c: &Connection, k: &Kind) -> Result<bool, Fail> {
    let d = def(k);
    if d.exists(c)? {
        d.add_missing(c)?;
        return Ok(false);
    }
    d.create(c)?;
    c.execute_batch(&format!("CREATE INDEX [{}] ON [{}] ([設備名])", k.index, k.table))?;
    Ok(true)
}

/// 列の表を用意する（作ったときだけ true）。
pub fn ensure_columns(c: &Connection) -> Result<bool, Fail> {
    ensure(c, &COLUMN)
}

/// 内容の表を用意する（作ったときだけ true）。
pub fn ensure_items(c: &Connection) -> Result<bool, Fail> {
    ensure(c, &CONTENT)
}

/// 設備の名前の並び（表示順）。1件も無ければ空（未設定）。表が無ければ空として読む。
fn names_for(c: &Connection, k: &Kind, equipment: &str) -> Result<Vec<String>, Fail> {
    let target = normalize_equipment_name(&json!(equipment));
    if target.is_empty() || !def(k).exists(c)? {
        return Ok(Vec::new());
    }
    let mut st = c.prepare(&format!("SELECT [設備名],[{}] FROM [{}] ORDER BY [表示順],[ID]", k.name_col, k.table))?;
    let mut rows = st.query([])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        if normalize_equipment_name(&crate::sqlfn::json_of(r.get_ref(0)?)) == target {
            out.push(py_str(&crate::sqlfn::json_of(r.get_ref(1)?)));
        }
    }
    Ok(out)
}

/// 仕掛一覧に出す列（`スケジュール列表示マスタ`）。
pub fn columns_for(c: &Connection, equipment: &str) -> Result<Vec<String>, Fail> {
    names_for(c, &COLUMN, equipment)
}

/// タイムラインの「内容」欄の項目（`スケジュール内容表示マスタ`）。
pub fn items_for(c: &Connection, equipment: &str) -> Result<Vec<String>, Fail> {
    names_for(c, &CONTENT, equipment)
}

/// 設備の行を全置換する。入れた件数（空の名前は数えない）。
fn set(c: &Connection, k: &Kind, equipment: &str, names: &[Value], uid: &str) -> Result<i64, Fail> {
    ensure(c, k)?;
    let target = normalize_equipment_name(&json!(equipment));
    let mut st = c.prepare(&format!("SELECT [ID],[設備名] FROM [{}]", k.table))?;
    let mut rows = st.query([])?;
    let mut ids = Vec::new();
    while let Some(r) = rows.next()? {
        let name = crate::sqlfn::json_of(r.get_ref(1)?);
        if normalize_equipment_name(&name) == target {
            ids.push(crate::sqlfn::json_of(r.get_ref(0)?));
        }
    }
    drop(rows);
    drop(st);
    for id in ids {
        c.execute(&format!("DELETE FROM [{}] WHERE [ID]=?", k.table), params_from_iter([crate::sqlfn::sql_of(&id)]))?;
    }
    let mut order = 0;
    for v in names {
        let name = py_strip(&py_str_or_empty(v)).to_string();
        if name.is_empty() {
            continue;
        }
        order += 1;
        c.execute(
            &format!(
                "INSERT INTO [{}] ([設備名],[{}],[表示順],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,?,Now(),Now())",
                k.table, k.name_col
            ),
            rusqlite::params![equipment, name, order, uid, uid],
        )?;
    }
    Ok(order)
}

fn text(x: &Map<String, Value>, key: &str) -> String {
    match x.get(key) {
        None | Some(Value::Null) => String::new(),
        Some(v) => py_strip(&py_str(v)).to_string(),
    }
}

/// 頼んだ端末の「表示列の編集」（`current_permission_flags().get('columnEdit')`）。
pub(crate) fn column_edit_level(c: &Connection) -> Value {
    let login = crate::identity::current_login_id(None, &crate::plan_live::login_values);
    let info = crate::plan_live::names().resolve(false, &crate::plan_live::pc_candidates);
    let pc = info.get("name").cloned().unwrap_or(Value::Null);
    crate::access_repo::permission_flags(c, &login, &pc).get("columnEdit").cloned().unwrap_or(Value::Null)
}

/// みんなの分の保存を断る（Python の`_column_edit_denied('')`）。通すなら`None`。
fn column_edit_denied(level: &Value) -> Option<Out> {
    let (ok, why) = crate::edit_levels::column_edit_check(level, &json!(""), &json!(""));
    (!ok).then(|| Out { status: 403, body: json!({"error": why, "code": "column-edit"}) })
}

fn save_post(ask: &Ask, k: &'static Kind) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let equipment = text(&x, "equipment");
    let r = write(k.endpoint, &uid, |c| {
        let bad = |m: &str| Ok(Out { status: 400, body: json!({"error": m}) });
        if equipment.is_empty() {
            return bad("設備名を指定してください。");
        }
        let Some(Value::Array(names)) = x.get(k.list_key) else {
            return bad(k.list_bad);
        };
        // 設備ごとの列はみんなで1つ（自分だけを持たない）＝みんなの分の保存（§9.512）
        if let Some(denied) = column_edit_denied(&column_edit_level(c)) {
            return Ok(denied);
        }
        let n = tx(c, || set(c, k, &equipment, names, &uid))?;
        Ok(Out { status: 200, body: json!({"ok": true, "equipment": equipment, "saved": n, "updated_by": uid, "message": k.message}) })
    });
    reply_with(r, k.fail)
}

/// `POST /api/schedule-column-master`（設備ごとの表示列を全置換）。
pub fn column_save_post(ask: &Ask) -> Reply {
    save_post(ask, &COLUMN)
}

/// `POST /api/schedule-content-master`（設備ごとの内容欄の項目を全置換）。
pub fn content_save_post(ask: &Ask) -> Reply {
    save_post(ask, &CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::sqlfn::register(&c).unwrap();
        c
    }

    #[test]
    fn replaces_per_equipment_and_skips_blank() {
        let c = conn();
        assert_eq!(set(&c, &COLUMN, "ＳＬ１", &[json!("a"), json!(" "), json!(" b ")], "u").unwrap(), 2);
        assert_eq!(set(&c, &COLUMN, "SL2", &[json!("z")], "u").unwrap(), 1);
        // 同じ設備（全角・小文字でも）は入れ直し
        assert_eq!(set(&c, &COLUMN, "sl1", &[json!("c")], "u").unwrap(), 1);
        let names: Vec<String> = c
            .prepare("SELECT [列名] FROM [スケジュール列表示マスタ] ORDER BY [ID]")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(names, vec!["z", "c"]);
        // 空の一覧＝未設定へ戻る
        assert_eq!(set(&c, &COLUMN, "SL2", &[], "u").unwrap(), 0);
        let n: i64 = c.query_row("SELECT COUNT(*) FROM [スケジュール列表示マスタ]", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn column_edit_levels_decide() {
        // 変更不可・自分の分だけ は断る（みんなで1つの列なので）。編集可・空欄（既定）は通す
        for lv in ["変更不可", "自分の分だけ"] {
            let d = column_edit_denied(&json!(lv)).expect(lv);
            assert_eq!((d.status, d.body["code"].as_str()), (403, Some("column-edit")));
        }
        assert!(column_edit_denied(&json!("編集可")).is_none());
        assert!(column_edit_denied(&json!("")).is_none());
    }

    #[test]
    fn content_table_uses_item_column() {
        let c = conn();
        assert!(ensure(&c, &CONTENT).unwrap());
        assert!(!ensure(&c, &CONTENT).unwrap());
        assert_eq!(set(&c, &CONTENT, "E", &[json!("ロット番号"), json!("材質")], "u").unwrap(), 2);
        let n: i64 = c.query_row("SELECT COUNT(*) FROM [スケジュール内容表示マスタ] WHERE [項目名]='材質'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }
}
