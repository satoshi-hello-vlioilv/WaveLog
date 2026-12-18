//! 一覧の見せ方の2表——ソートプリセットマスタ・一覧表示設定マスタ（行間）を書く側（§9.766）。
//!
//! **この2表を書くのはここの1か所**（読む側は Python・Rust のどちらでもよい）。Python の `routes/masters/filters.py` の書く4つの POST
//! （`/api/sort-presets`・`/use`・`/delete`・`/api/list-view-master`）と `master_repo` の `ensure_sort_preset_table`・
//! `ensure_list_view_table`・`set_list_view_settings` の写し。書く口は Rust が直に答える（`row_style.rs` と同じ形・Flask には無い）。
//!
//! 約束（Python と同じ）:
//!   * 並びは複数キーの配列で持つ（`[{"column":…,"dir":"asc|desc"}]`・同じ列は先勝ちで1回・列名が空は捨てる・`json.dumps` の字）
//!   * 登録は「名前（表記ゆれを吸収）×対象DB×対象テーブル×対象モード」が同じ行があれば更新に倒れる（有効を戻す）
//!   * 削除は物理削除でなく無効化・使用回数は適用のたびに足す
//!   * 行間は 1〜5 へ丸める（読めない値は既定の3）・対象は1行（一意の索引）
//!   * 表は**ここだけが作る**（Python の読み手は `/__core/list-prefs/ensure` の口を呼ぶだけ）

use crate::master_http::{body_of, reply, tx, user_id, write};
use crate::pyish::{py_dumps, py_float, py_str, py_str_or_empty, py_strip, truthy};
use crate::table_def::{Fail, TableDef};
use crate::textnorm::normalize_equipment_name;
use crate::{Ask, Reply};
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Map, Value};

const SORT: &str = "ソートプリセットマスタ";
const VIEW: &str = "一覧表示設定マスタ";
const ROW_GAP_MIN: i64 = 1;
const ROW_GAP_MAX: i64 = 5;
const ROW_GAP_DEFAULT: i64 = 3;

fn sort_def() -> TableDef {
    TableDef::new(
        SORT,
        "プリセットID",
        &[
            ("名称", "TEXT"),
            ("対象DB", "TEXT"),
            ("対象テーブル", "TEXT"),
            ("対象モード", "TEXT"),
            ("並びJSON", "TEXT"),
            ("使用回数", "INTEGER"),
            ("最終使用日時", "DATETIME"),
            ("表示順", "INTEGER"),
            ("有効", "INTEGER"),
        ],
        "[使用回数] DESC,[表示順],[名称]",
    )
    .expect("ソートプリセットマスタの列")
}

fn view_def() -> TableDef {
    TableDef::new(VIEW, "ID", &[("対象", "TEXT"), ("行間", "INTEGER")], "[対象]").expect("一覧表示設定マスタの列")
}

/// ソートプリセットの表を用意する（無ければ作り、在れば足りない列を足す）。作ったときだけ true。
pub fn ensure_sort(c: &Connection) -> Result<bool, Fail> {
    let d = sort_def();
    if d.exists(c)? {
        d.add_missing(c)?;
        return Ok(false);
    }
    d.create(c)?;
    Ok(true)
}

/// 一覧表示設定の表を用意する。一意の索引（対象）は新しい表にだけ付く（Python と同じ）。
pub fn ensure_view(c: &Connection) -> Result<bool, Fail> {
    let d = view_def();
    if d.exists(c)? {
        d.add_missing(c)?;
        return Ok(false);
    }
    d.create(c)?;
    c.execute("CREATE UNIQUE INDEX [UX_一覧表示設定マスタ] ON [一覧表示設定マスタ] ([対象])", [])?;
    Ok(true)
}

fn text(x: &Map<String, Value>, k: &str) -> String {
    match x.get(k) {
        None | Some(Value::Null) => String::new(),
        Some(v) => py_strip(&py_str(v)).to_string(),
    }
}

/// 対象モード（スケジュールだけを別に持つ・それ以外は共通の空）。
fn mode_of(v: Option<&Value>) -> &'static str {
    let s = v.map(py_str_or_empty).unwrap_or_default();
    if py_strip(&s) == "schedule" {
        "schedule"
    } else {
        ""
    }
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_f64() => "float",
        Value::Number(_) => "int",
        _ => "object",
    }
}

/// 保存・適用できる並びの形へ整える（Python の `normalize_sort_keys`）。**同じ列は先勝ち**・空の列名は捨てる。
/// 配列でない値は Python の `for item in (raw or [])` と同じに読む（字は1字ずつ・辞書は鍵・数は「繰り返せない」で失敗）。
pub fn normalize_sort_keys(raw: Option<&Value>) -> Result<Vec<Value>, Fail> {
    let none = Value::Null;
    let raw = raw.unwrap_or(&none);
    let items: Vec<Value> = if !truthy(raw) {
        Vec::new()
    } else {
        match raw {
            Value::Array(a) => a.clone(),
            Value::String(s) => s.chars().map(|c| Value::String(c.to_string())).collect(),
            Value::Object(o) => o.keys().map(|k| Value::String(k.clone())).collect(),
            other => return Err(Fail::Db(format!("'{}' object is not iterable", type_name(other)))),
        }
    };
    let mut out = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for item in items {
        let obj = match item {
            Value::String(s) => {
                let mut m = Map::new();
                m.insert("column".into(), Value::String(s));
                m
            }
            Value::Object(m) => m,
            _ => continue,
        };
        let col = py_strip(&obj.get("column").map(py_str_or_empty).unwrap_or_default()).to_string();
        if col.is_empty() || seen.contains(&col) {
            continue;
        }
        seen.push(col.clone());
        let dir = py_strip(&obj.get("dir").map(py_str_or_empty).unwrap_or_default()).to_lowercase();
        out.push(json!({"column": col, "dir": if dir == "desc" { "desc" } else { "asc" }}));
    }
    Ok(out)
}

/// 行間の段階へ丸める（Python の `normalize_row_gap`・読めない値は既定）。`inf` は Python でも例外（`OverflowError`）。
fn row_gap(v: Option<&Value>) -> Result<i64, Fail> {
    let f = match v {
        None | Some(Value::Null) => return Ok(ROW_GAP_DEFAULT),
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => match py_float(s) {
            Some(f) => f,
            None => return Ok(ROW_GAP_DEFAULT),
        },
        Some(_) => return Ok(ROW_GAP_DEFAULT),
    };
    if f.is_nan() {
        return Ok(ROW_GAP_DEFAULT);
    }
    if f.is_infinite() {
        return Err(Fail::Db("cannot convert float infinity to integer".into()));
    }
    Ok((f.trunc() as i64).clamp(ROW_GAP_MIN, ROW_GAP_MAX))
}

fn arg(x: &Map<String, Value>, k: &str) -> Value {
    x.get(k).cloned().unwrap_or(Value::Null)
}

fn bind(vals: Vec<Value>) -> impl Iterator<Item = rusqlite::types::Value> {
    vals.into_iter().map(|v| crate::sqlfn::sql_of(&v))
}

/// 登録（同じ名前・対象・モードがあれば更新）。戻りは（行ID・新しく作ったか）。
fn register_in(c: &Connection, name: &str, db: &str, table: &str, mode: &str, keys: &[Value], uid: &str) -> Result<(Value, bool), Fail> {
    ensure_sort(c)?;
    let payload = py_dumps(&Value::Array(keys.to_vec()));
    let target = normalize_equipment_name(&json!(name));
    let mut st = c.prepare("SELECT [プリセットID],[名称],[対象DB],[対象テーブル],[対象モード] FROM [ソートプリセットマスタ]")?;
    let rows = st
        .query_map([], |r| {
            Ok((
                crate::sqlfn::json_of(r.get_ref(0)?),
                crate::sqlfn::json_of(r.get_ref(1)?),
                py_str_or_empty(&crate::sqlfn::json_of(r.get_ref(2)?)),
                py_str_or_empty(&crate::sqlfn::json_of(r.get_ref(3)?)),
                py_str_or_empty(&crate::sqlfn::json_of(r.get_ref(4)?)),
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let existing = rows.into_iter().find(|r| normalize_equipment_name(&r.1) == target && r.2 == db && r.3 == table && r.4 == mode);
    if let Some(r) = existing {
        c.execute(
            "UPDATE [ソートプリセットマスタ] SET [並びJSON]=?,[有効]=-1,[更新者ID]=?,[更新日時]=Now() WHERE [プリセットID]=?",
            params_from_iter(bind(vec![json!(payload), json!(uid), r.0.clone()])),
        )?;
        return Ok((r.0, false));
    }
    let maximum: Option<i64> = c.query_row("SELECT Max([表示順]) FROM [ソートプリセットマスタ]", [], |r| r.get(0))?;
    let order = maximum.unwrap_or(0) + 10;
    c.execute(
        "INSERT INTO [ソートプリセットマスタ] ([名称],[対象DB],[対象テーブル],[対象モード],[並びJSON],[使用回数],[表示順],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,?,0,?,-1,?,?,Now(),Now())",
        params_from_iter(bind(vec![json!(name), json!(db), json!(table), json!(mode), json!(payload), json!(order), json!(uid), json!(uid)])),
    )?;
    Ok((json!(c.last_insert_rowid()), true))
}

/// `POST /api/sort-presets`（登録）。
pub fn sort_register_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let name = text(&x, "name");
    if name.is_empty() {
        return Reply::json(400, &json!({"error": "並び順の名前を入力してください。"}));
    }
    let keys = match normalize_sort_keys(x.get("sorts").filter(|v| !v.is_null())) {
        Ok(k) => k,
        Err(e) => return reply(Ok(crate::master_http::Wrote { value: Err(e), notice: String::new() }), "ソートプリセット登録失敗"),
    };
    if keys.is_empty() {
        return Reply::json(400, &json!({"error": "保存する並び順がありません。"}));
    }
    let (db, table, mode) = (text(&x, "db"), text(&x, "table"), mode_of(x.get("mode")));
    let r = write("masters.sort_preset_register", &uid, |c| {
        let (id, registered) = tx(c, || register_in(c, &name, &db, &table, mode, &keys, &uid))?;
        let message = if registered { "並び順を登録しました。" } else { "登録済みの並び順を更新しました。" };
        Ok(json!({"ok": true, "name": name, "id": id, "registered": registered, "updated_by": uid, "message": message}))
    });
    reply(r, "ソートプリセット登録失敗")
}

/// `POST /api/sort-presets/use`（適用のたびに使用回数を足す）。
pub fn sort_use_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let pid = arg(&x, "id");
    if pid.is_null() || !crate::datasource::dbs().is_some_and(|d| d.master_path.exists()) {
        return Reply::json(200, &json!({"ok": true, "skipped": true}));
    }
    let r = write("masters.sort_preset_use", &uid, |c| {
        tx(c, || {
            ensure_sort(c)?;
            c.execute(
                "UPDATE [ソートプリセットマスタ] SET [使用回数]=Nz([使用回数],0)+1,[最終使用日時]=Now(),[更新者ID]=? WHERE [プリセットID]=?",
                params_from_iter(bind(vec![json!(uid), pid.clone()])),
            )?;
            Ok(())
        })?;
        Ok(json!({"ok": true, "id": pid, "updated_by": uid}))
    });
    reply(r, "使用回数更新失敗")
}

/// `POST /api/sort-presets/delete`（無効にする）。
pub fn sort_delete_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let pid = arg(&x, "id");
    if pid.is_null() {
        return Reply::json(400, &json!({"error": "削除対象IDがありません。"}));
    }
    let r = write("masters.sort_preset_delete", &uid, |c| {
        tx(c, || {
            ensure_sort(c)?;
            c.execute(
                "UPDATE [ソートプリセットマスタ] SET [有効]=0,[更新者ID]=?,[更新日時]=Now() WHERE [プリセットID]=?",
                params_from_iter(bind(vec![json!(uid), pid.clone()])),
            )?;
            Ok(())
        })?;
        Ok(json!({"ok": true, "id": pid, "updated_by": uid}))
    });
    reply(r, "ソートプリセット削除失敗")
}

/// `POST /api/list-view-master`（行間を保存する）。
pub fn view_save_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let target = text(&x, "target");
    if target.is_empty() {
        return Reply::json(400, &json!({"error": "対象(target)を指定してください。"}));
    }
    let gap_in = x.get("rowGap").filter(|v| !v.is_null()).cloned();
    let r = write("masters.list_view_master_save", &uid, |c| {
        ensure_view(c)?;
        let gap = row_gap(gap_in.as_ref())?;
        tx(c, || {
            let id: Option<i64> = c.query_row("SELECT [ID] FROM [一覧表示設定マスタ] WHERE [対象]=?", [&target], |r| r.get(0)).ok();
            match id {
                Some(id) => c.execute("UPDATE [一覧表示設定マスタ] SET [行間]=?,[更新者ID]=?,[更新日時]=Now() WHERE [ID]=?", rusqlite::params![gap, uid, id])?,
                None => c.execute(
                    "INSERT INTO [一覧表示設定マスタ] ([対象],[行間],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,Now(),Now())",
                    rusqlite::params![target, gap, uid, uid],
                )?,
            };
            Ok(())
        })?;
        Ok(json!({"ok": true, "target": target, "rowGap": gap, "updated_by": uid, "message": "行間を保存しました。"}))
    });
    reply(r, "一覧表示設定保存失敗")
}

/// Python が呼ぶ口（`POST /__core/list-prefs/ensure`・`op`＝`sort`／`view`）。表と列を用意するだけ（読み手が使う）。
pub fn ensure_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let path = match x.get("path").filter(|v| truthy(v)) {
        Some(p) => std::path::PathBuf::from(py_str(p)),
        None => match crate::datasource::dbs().map(|d| d.master_path.clone()) {
            Some(p) => p,
            None => return crate::error_reply(503, "unavailable", "マスタの置き場がまだ決まっていません。"),
        },
    };
    let op = py_str_or_empty(x.get("op").unwrap_or(&Value::Null));
    let run = || -> Result<Value, Fail> {
        let c = Connection::open(&path)?;
        c.busy_timeout(std::time::Duration::from_secs(10))?;
        crate::sqlfn::register(&c)?;
        tx(&c, || match op.as_str() {
            "sort" => ensure_sort(&c).map(|made| json!({"ok": true, "created": made})),
            "view" => ensure_view(&c).map(|made| json!({"ok": true, "created": made})),
            other => Err(Fail::Value(format!("操作が分かりません: {other}"))),
        })
    };
    match run() {
        Ok(v) => Reply::json(200, &v),
        Err(Fail::Value(m)) => Reply::json(400, &json!({"ok": false, "error": m})),
        Err(e) => Reply::json(500, &json!({"ok": false, "error": e.to_string()})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::sqlfn::register(&c).unwrap();
        c
    }

    #[test]
    fn keys_are_first_wins_and_str_items_are_columns() {
        let k =
            normalize_sort_keys(Some(&json!(["a", {"column": " a ", "dir": "DESC"}, {"column": "b", "dir": "DESC"}, {"column": ""}, 5])))
                .unwrap();
        assert_eq!(k, vec![json!({"column": "a", "dir": "asc"}), json!({"column": "b", "dir": "desc"})]);
    }

    #[test]
    fn keys_read_a_string_like_python_iterates_it() {
        let k = normalize_sort_keys(Some(&json!("ab"))).unwrap();
        assert_eq!(k.len(), 2);
        assert!(normalize_sort_keys(Some(&json!(3))).is_err());
        assert!(normalize_sort_keys(Some(&json!(0))).unwrap().is_empty());
    }

    #[test]
    fn row_gap_rounds_into_range_and_defaults_when_unreadable() {
        assert_eq!(row_gap(Some(&json!(9))).unwrap(), 5);
        assert_eq!(row_gap(Some(&json!(-3))).unwrap(), 1);
        assert_eq!(row_gap(Some(&json!("4.9"))).unwrap(), 4);
        assert_eq!(row_gap(Some(&json!("x"))).unwrap(), 3);
        assert_eq!(row_gap(None).unwrap(), 3);
        assert!(row_gap(Some(&json!("inf"))).is_err());
    }

    #[test]
    fn register_updates_the_same_name_and_adds_a_new_one() {
        let c = db();
        let keys = vec![json!({"column": "a", "dir": "asc"})];
        let (id1, new1) = register_in(&c, "並び", "d", "t", "", &keys, "u").unwrap();
        assert!(new1);
        let (id2, new2) = register_in(&c, " 並び ", "d", "t", "", &keys, "u").unwrap();
        assert!(!new2 && id1 == id2);
        let (_, new3) = register_in(&c, "並び", "d", "t", "schedule", &keys, "u").unwrap();
        assert!(new3);
    }

    #[test]
    fn view_table_has_the_unique_target_index() {
        let c = db();
        assert!(ensure_view(&c).unwrap());
        assert!(!ensure_view(&c).unwrap());
        let n: i64 = c.query_row("SELECT count(*) FROM sqlite_master WHERE name='UX_一覧表示設定マスタ'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }
}
