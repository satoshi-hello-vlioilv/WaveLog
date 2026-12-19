//! 列の見せ方のうち「名前を付けて残す」2表——列プリセットマスタ・表示ルールマスタを書く側（§9.768）。
//!
//! **この2表を書くのはここの1か所**（読む側は Python・Rust のどちらでもよい）。Python の `routes/masters/columns.py` の書く5つの POST
//! （`/api/column-preset-master`・`/update`・`/delete`・`/api/display-rule-master`・`/delete`）と `master_repo` の
//! `ensure_column_preset_table`・`save_column_preset`・`delete_column_preset`・`ensure_display_rule_table`・`set_display_rule`・
//! `delete_display_rule` の写し。書く口は Rust が直に答える（Flask には無い）。
//!
//! 約束（Python と同じ）:
//!   * 列プリセットは「対象×名前」で一意（同じ名前で保存し直すと上書き・有効に戻す）。名前を変えるのは `/update`（ID 指定）だけ
//!   * 列プリセットの中身は知っている鍵だけ（並び・幅・非表示・名前・書式・読み替え・計算式）へ整えて、入れた順のまま JSON にする
//!   * 表示ルールはルール名でまとめて全置換（行の順がそのまま評価順）。空の行（条件も表示値も色も無い）は捨てる
//!   * 表は**ここだけが作る**（Python の読み手は `/__core/column-prefs/ensure` の口を呼ぶだけ・表が無ければ空として読む）

use crate::master_http::{body_of, reply, reply_with, tx, user_id, write, Out};
use crate::pyish::{py_dumps_ordered, py_float, py_int_str, py_str, py_str_or_empty, py_strip, take_chars, truthy};
use crate::table_def::{Fail, TableDef};
use crate::{Ask, Reply};
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

const PRESET: &str = "列プリセットマスタ";
const RULE: &str = "表示ルールマスタ";
const FORMAT_KINDS: [&str; 4] = ["", "number", "datetime", "text"];
const COLUMN_WIDTH_MIN: i64 = 40;
const COLUMN_WIDTH_MAX: i64 = 900;
const RULE_COLORS: [&str; 5] = ["", "ok", "ng", "warn", "muted"];
const RULE_EXPR_MAX: usize = 2000;
const PRESET_READ: &str = "[プリセットID],[対象],[名称],[説明],[内容JSON],[更新日時],[更新者ID]";

fn preset_def() -> TableDef {
    TableDef::new(
        PRESET,
        "プリセットID",
        &[("対象", "TEXT"), ("名称", "TEXT"), ("説明", "TEXT"), ("内容JSON", "TEXT"), ("表示順", "INTEGER"), ("有効", "INTEGER")],
        "[対象],[表示順],[名称]",
    )
    .expect("列プリセットマスタの列")
}

fn rule_def() -> TableDef {
    TableDef::new(
        RULE,
        "ID",
        &[("ルール名", "TEXT"), ("表示順", "INTEGER"), ("条件JSON", "TEXT"), ("表示値", "TEXT"), ("色", "TEXT")],
        "[ルール名],[表示順],[ID]",
    )
    .expect("表示ルールマスタの列")
}

/// 列プリセットの表を用意する（無ければ作り、在れば足りない列を足す）。作ったときだけ true。
pub fn ensure_preset(c: &Connection) -> Result<bool, Fail> {
    let d = preset_def();
    if d.exists(c)? {
        d.add_missing(c)?;
        return Ok(false);
    }
    d.create(c)?;
    Ok(true)
}

/// 表示ルールの表を用意する。索引（ルール名・表示順）は新しい表にだけ付く・「列の値」（§9.474）は無ければ足す（Python と同じ）。
pub fn ensure_rule(c: &Connection) -> Result<bool, Fail> {
    let d = rule_def();
    let made = if d.exists(c)? {
        d.add_missing(c)?;
        false
    } else {
        d.create(c)?;
        c.execute("CREATE INDEX [IX_表示ルールマスタ] ON [表示ルールマスタ] ([ルール名],[表示順])", [])?;
        true
    };
    let mut st = c.prepare(&format!("PRAGMA table_info([{RULE}])"))?;
    let have = st.query_map([], |r| r.get::<_, String>(1))?.collect::<Result<Vec<_>, _>>()?;
    if !have.iter().any(|n| n == "列の値") {
        c.execute(&format!("ALTER TABLE [{RULE}] ADD COLUMN [列の値] TEXT"), [])?;
    }
    Ok(made)
}

fn text(x: &Map<String, Value>, k: &str) -> String {
    match x.get(k) {
        None | Some(Value::Null) => String::new(),
        Some(v) => py_strip(&py_str(v)).to_string(),
    }
}

fn arg(x: &Map<String, Value>, k: &str) -> Value {
    x.get(k).cloned().unwrap_or(Value::Null)
}

fn bind(vals: Vec<Value>) -> impl Iterator<Item = rusqlite::types::Value> {
    vals.into_iter().map(|v| crate::sqlfn::sql_of(&v))
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_f64() => "float",
        Value::Number(_) => "int",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        _ => "object",
    }
}

/// `for x in (値 or [])`（字は1字ずつ・辞書は鍵・数は「繰り返せない」で失敗）。
fn py_items(v: Option<&Value>) -> Result<Vec<Value>, Fail> {
    let Some(v) = v.filter(|v| truthy(v)) else { return Ok(Vec::new()) };
    match v {
        Value::Array(a) => Ok(a.clone()),
        Value::String(s) => Ok(s.chars().map(|c| Value::String(c.to_string())).collect()),
        Value::Object(o) => Ok(o.keys().map(|k| Value::String(k.clone())).collect()),
        other => Err(Fail::Db(format!("'{}' object is not iterable", type_name(other)))),
    }
}

/// `(値 or {}).items()`（辞書でない値は「`items` を持たない」で失敗）。
fn py_pairs(v: Option<&Value>) -> Result<Vec<(String, Value)>, Fail> {
    let Some(v) = v.filter(|v| truthy(v)) else { return Ok(Vec::new()) };
    match v {
        Value::Object(o) => Ok(o.iter().map(|(k, v)| (k.clone(), v.clone())).collect()),
        other => Err(Fail::Db(format!("'{}' object has no attribute 'items'", type_name(other)))),
    }
}

/// 保存できる幅へ丸める（Python の `normalize_column_width`）。数値でなければ None。
pub(crate) fn column_width(v: &Value) -> Result<Option<i64>, Fail> {
    let f = match v {
        Value::Null => return Ok(None),
        Value::String(s) if s.is_empty() => return Ok(None),
        Value::Bool(b) => f64::from(u8::from(*b)),
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::String(s) => match py_float(s) {
            Some(f) => f,
            None => return Ok(None),
        },
        _ => return Ok(None),
    };
    if f.is_nan() {
        return Ok(None);
    }
    if f.is_infinite() {
        return Err(Fail::Db("cannot convert float infinity to integer".into()));
    }
    Ok(Some((f.trunc() as i64).clamp(COLUMN_WIDTH_MIN, COLUMN_WIDTH_MAX)))
}

/// 保存できる書式指定へ整える（Python の `normalize_format`）。何も指定が無ければ None。
pub(crate) fn column_format(raw: &Value) -> Option<Value> {
    let o = raw.as_object()?;
    let get = |k: &str| o.get(k).cloned().unwrap_or(Value::Null);
    let kind = py_strip(&py_str_or_empty(&get("kind"))).to_string();
    let kind = if FORMAT_KINDS.contains(&kind.as_str()) { kind } else { String::new() };
    let pattern = take_chars(py_strip(&py_str_or_empty(&get("pattern"))), 60);
    let decimals = match o.get("decimals") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.is_empty() => None,
        Some(Value::Bool(b)) => Some(i64::from(*b)),
        Some(Value::Number(n)) => n.as_f64().map(|f| f.trunc() as i64),
        Some(Value::String(s)) => py_int_str(s),
        Some(_) => None,
    }
    .map(|d| d.clamp(0, 6));
    let thousands = truthy(&get("thousands"));
    let prefix = take_chars(&py_str_or_empty(&get("prefix")), 8);
    let suffix = take_chars(&py_str_or_empty(&get("suffix")), 8);
    if kind.is_empty() && pattern.is_empty() && decimals.is_none() && !thousands && prefix.is_empty() && suffix.is_empty() {
        return None;
    }
    Some(json!({"kind": kind, "pattern": pattern, "decimals": decimals, "thousands": thousands, "prefix": prefix, "suffix": suffix}))
}

/// 空でない字だけの `{鍵: 字}`（名前・読み替え・計算式）。
fn text_map(v: Option<&Value>) -> Result<Value, Fail> {
    let mut m = Map::new();
    for (k, val) in py_pairs(v)? {
        let t = py_strip(&py_str_or_empty(&val)).to_string();
        if !t.is_empty() {
            m.insert(k, Value::String(t));
        }
    }
    Ok(Value::Object(m))
}

/// 保存できる形へ整える（Python の `normalize_column_preset`）。**知らない鍵は捨てる**。
pub fn normalize_preset(body: &Value) -> Result<Value, Fail> {
    let empty = Map::new();
    let b = body.as_object().unwrap_or(&empty);
    let mut order: Vec<Value> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for x in py_items(b.get("order"))? {
        let name = py_strip(&py_str_or_empty(&x)).to_string();
        if !name.is_empty() && seen.insert(name.clone()) {
            order.push(Value::String(name));
        }
    }
    let mut widths = Map::new();
    for (k, v) in py_pairs(b.get("widths"))? {
        if let Some(w) = column_width(&v)? {
            widths.insert(k, json!(w));
        }
    }
    let hidden: BTreeSet<String> =
        py_items(b.get("hidden"))?.iter().map(|x| py_strip(&py_str_or_empty(x)).to_string()).filter(|s| !s.is_empty()).collect();
    let mut formats = Map::new();
    for (k, v) in py_pairs(b.get("formats"))? {
        if let Some(f) = column_format(&v) {
            formats.insert(k, f);
        }
    }
    Ok(json!({
        "order": order,
        "widths": widths,
        "hidden": hidden.into_iter().collect::<Vec<_>>(),
        "names": text_map(b.get("names"))?,
        "formats": formats,
        "rules": text_map(b.get("rules"))?,
        "formulas": text_map(b.get("formulas"))?,
    }))
}

/// 対象の列プリセットの並び（Python の `column_presets`・読めない行は既定で続ける）。対象が空なら全部。
fn presets(c: &Connection, target: &str) -> Result<Vec<Value>, Fail> {
    ensure_preset(c)?;
    let sql = if target.is_empty() {
        format!("SELECT {PRESET_READ} FROM [{PRESET}] WHERE ([有効] IS NULL OR [有効]<>0) ORDER BY [対象],[表示順],[名称]")
    } else {
        format!("SELECT {PRESET_READ} FROM [{PRESET}] WHERE [対象]=? AND ([有効] IS NULL OR [有効]<>0) ORDER BY [表示順],[名称]")
    };
    let mut st = c.prepare(&sql)?;
    let mut rows = if target.is_empty() { st.query([])? } else { st.query([target])? };
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let g = |i: usize| crate::sqlfn::json_of(r.get_ref(i).unwrap_or(rusqlite::types::ValueRef::Null));
        let name = py_strip(&py_str_or_empty(&g(2))).to_string();
        if name.is_empty() {
            continue;
        }
        let body = match g(4) {
            Value::String(s) if !s.is_empty() => serde_json::from_str(&s).unwrap_or_else(|_| json!({})),
            _ => json!({}),
        };
        out.push(json!({
            "id": g(0), "target": g(1), "name": name, "note": py_str_or_empty(&g(3)),
            "body": normalize_preset(&body)?, "updatedAt": g(5), "updatedBy": g(6),
        }));
    }
    Ok(out)
}

/// 保存（同じ対象・同じ名前があれば上書き・無ければ追加）。戻りは行 ID。
fn save_preset(c: &Connection, target: &str, name: &str, body: &Value, uid: &str, note: &str) -> Result<Value, Fail> {
    ensure_preset(c)?;
    if target.is_empty() {
        return Err(Fail::Value("対象を指定してください。".into()));
    }
    if name.is_empty() {
        return Err(Fail::Value("プリセットの名前を入力してください。".into()));
    }
    let payload = py_dumps_ordered(&normalize_preset(body)?);
    let id: Option<i64> = c
        .query_row("SELECT [プリセットID] FROM [列プリセットマスタ] WHERE [対象]=? AND [名称]=?", [target, name], |r| {
            r.get(0)
        })
        .ok();
    if let Some(id) = id {
        c.execute(
            "UPDATE [列プリセットマスタ] SET [内容JSON]=?,[説明]=?,[有効]=-1,[更新者ID]=?,[更新日時]=Now() WHERE [プリセットID]=?",
            rusqlite::params![payload, note, uid, id],
        )?;
        return Ok(json!(id));
    }
    c.execute(
        "INSERT INTO [列プリセットマスタ] ([対象],[名称],[説明],[内容JSON],[表示順],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,0,-1,?,?,Now(),Now())",
        rusqlite::params![target, name, note, payload, uid, uid],
    )?;
    Ok(json!(c.last_insert_rowid()))
}

/// `POST /api/column-preset-master`（保存）。
pub fn preset_save_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let (target, name, note) = (text(&x, "target"), text(&x, "name"), text(&x, "note"));
    let Some(body) = x.get("body").filter(|v| v.is_object()).cloned() else {
        return Reply::json(400, &json!({"error": "内容(body)の指定が不正です。"}));
    };
    let r = write("masters.column_preset_master_save", &uid, |c| {
        ensure_preset(c)?;
        let id = tx(c, || save_preset(c, &target, &name, &body, &uid, &note))?;
        let items = presets(c, &target)?;
        Ok(
            json!({"ok": true, "id": id, "target": target, "items": items, "updated_by": uid, "message": format!("「{name}」として保存しました。")}),
        )
    });
    reply(r, "列プリセット保存失敗")
}

/// `POST /api/column-preset-master/update`（名前の付け替え・内容の差し替え・ID 指定）。
pub fn preset_update_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let pid = arg(&x, "id");
    if pid.is_null() || pid == json!("") {
        return Reply::json(400, &json!({"error": "プリセットIDを指定してください。"}));
    }
    let name = text(&x, "name");
    if name.is_empty() {
        return Reply::json(400, &json!({"error": "プリセットの名前を入力してください。"}));
    }
    let note = text(&x, "note");
    let given = x.get("body").filter(|v| v.is_object()).cloned();
    let r = write("masters.column_preset_master_update", &uid, |c| {
        ensure_preset(c)?;
        let found: Option<(Value, Value)> = c
            .query_row(
                "SELECT [対象],[内容JSON] FROM [列プリセットマスタ] WHERE [プリセットID]=?",
                params_from_iter(bind(vec![pid.clone()])),
                |r| {
                    let g = |i: usize| crate::sqlfn::json_of(r.get_ref(i).unwrap_or(rusqlite::types::ValueRef::Null));
                    Ok((g(0), g(1)))
                },
            )
            .ok();
        let Some((target_v, stored)) = found else {
            return Ok(Out { status: 404, body: json!({"error": "そのプリセットが見つかりません。"}) });
        };
        let body = match given.clone() {
            Some(b) => b,
            None => match &stored {
                Value::String(s) if !s.is_empty() => serde_json::from_str(s).unwrap_or_else(|_| json!({})),
                _ => json!({}),
            },
        };
        let payload = py_dumps_ordered(&normalize_preset(&body)?);
        tx(c, || {
            c.execute(
                "UPDATE [列プリセットマスタ] SET [名称]=?,[説明]=?,[内容JSON]=?,[更新者ID]=?,[更新日時]=Now() WHERE [プリセットID]=?",
                params_from_iter(bind(vec![json!(name), json!(note), json!(payload), json!(uid), pid.clone()])),
            )?;
            Ok(())
        })?;
        let target = py_strip(&py_str_or_empty(&target_v)).to_string();
        let items = presets(c, &target)?;
        Ok(Out {
            status: 200,
            body: json!({"ok": true, "id": pid, "target": target_v, "items": items, "updated_by": uid, "message": "更新しました。"}),
        })
    });
    reply_with(r, "列プリセット更新失敗")
}

/// `POST /api/column-preset-master/delete`（物理削除）。
pub fn preset_delete_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let pid = arg(&x, "id");
    if pid.is_null() || pid == json!("") {
        return Reply::json(400, &json!({"error": "プリセットIDを指定してください。"}));
    }
    let target = text(&x, "target");
    let r = write("masters.column_preset_master_delete", &uid, |c| {
        ensure_preset(c)?;
        let n =
            tx(c, || Ok(c.execute("DELETE FROM [列プリセットマスタ] WHERE [プリセットID]=?", params_from_iter(bind(vec![pid.clone()])))?))?;
        let items = presets(c, &target)?;
        Ok(json!({"ok": true, "deleted": n, "target": target, "items": items, "message": "削除しました。"}))
    });
    reply(r, "列プリセット削除失敗")
}

fn rules_json(c: &Connection) -> Result<Value, Fail> {
    let map = crate::display_rules::read(c)?;
    Ok(Value::Object(map.into_iter().map(|(k, v)| (k, Value::Array(v))).collect()))
}

/// 1つのルールを全置換する（Python の `set_display_rule`）。戻りは書いた行数。
fn set_rule(c: &Connection, name: &str, rows: &[Value], uid: &str, self_mode: &str) -> Result<i64, Fail> {
    ensure_rule(c)?;
    let name = take_chars(py_strip(name), 60);
    if name.is_empty() {
        return Err(Fail::Value("ルール名を指定してください。".into()));
    }
    let mode = if py_strip(self_mode) == "shown" { "shown" } else { "raw" };
    c.execute("DELETE FROM [表示ルールマスタ] WHERE [ルール名]=?", [&name])?;
    let mut seq = 0i64;
    for row in rows {
        let Some(o) = row.as_object() else { continue };
        let conds = crate::display_rules::normalize_conditions(o.get("conditions").unwrap_or(&Value::Null), 0);
        let t = o.get("text").filter(|v| !v.is_null()).map(py_str).unwrap_or_default();
        let shown = if t.starts_with('=') { take_chars(&t, RULE_EXPR_MAX) } else { take_chars(&t, 120) };
        let color = py_strip(&o.get("color").map(py_str_or_empty).unwrap_or_default()).to_string();
        let color = if RULE_COLORS.contains(&color.as_str()) { color } else { String::new() };
        if conds.is_empty() && shown.is_empty() && color.is_empty() {
            continue;
        }
        seq += 1;
        let color_v = if color.is_empty() { Value::Null } else { json!(color) };
        c.execute(
            "INSERT INTO [表示ルールマスタ] ([ルール名],[表示順],[条件JSON],[表示値],[色],[列の値],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,?,?,?,?,Now(),Now())",
            params_from_iter(bind(vec![json!(name), json!(seq), json!(py_dumps_ordered(&Value::Array(conds))), json!(shown), color_v, json!(mode), json!(uid), json!(uid)])),
        )?;
    }
    Ok(seq)
}

/// `POST /api/display-rule-master`（ルールを全置換で保存）。
pub fn rule_save_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let name = text(&x, "name");
    if name.is_empty() {
        return Reply::json(400, &json!({"error": "ルール名を指定してください。"}));
    }
    let rows = match x.get("rows") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => a.clone(),
        Some(_) => return Reply::json(400, &json!({"error": "ルールの行(rows)の指定が不正です。"})),
    };
    let self_mode = text(&x, "self");
    let r = write("masters.display_rule_master_save", &uid, |c| {
        ensure_rule(c)?;
        let n = tx(c, || set_rule(c, &name, &rows, &uid, &self_mode))?;
        let options: Map<String, Value> = crate::display_rules::options(c)?.into_iter().collect();
        Ok(json!({
            "ok": true, "name": name, "rows": n, "rules": rules_json(c)?, "options": options, "updated_by": uid,
            "message": format!("表示ルール「{name}」を保存しました。"),
        }))
    });
    reply(r, "表示ルール保存失敗")
}

/// そのルールを参照している列（対象と列名）。列レイアウトの表や列が無ければ空。
fn rule_usage(c: &Connection, name: &str) -> Result<Vec<Value>, Fail> {
    let has: i64 = c.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='列レイアウトマスタ'", [], |r| r.get(0))?;
    if has == 0 {
        return Ok(Vec::new());
    }
    let mut cols = c.prepare("PRAGMA table_info([列レイアウトマスタ])")?;
    let have = cols.query_map([], |r| r.get::<_, String>(1))?.collect::<Result<Vec<_>, _>>()?;
    if !have.iter().any(|n| n == "読み替えルール") {
        return Ok(Vec::new());
    }
    let mut st = c.prepare("SELECT [対象],[列名] FROM [列レイアウトマスタ] WHERE [読み替えルール]=? ORDER BY [対象],[表示順]")?;
    let mut rows = st.query([name])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let g = |i: usize| py_str_or_empty(&crate::sqlfn::json_of(r.get_ref(i).unwrap_or(rusqlite::types::ValueRef::Null)));
        out.push(json!({"target": g(0), "column": g(1)}));
    }
    Ok(out)
}

/// `POST /api/display-rule-master/delete`（ルールを丸ごと消す・どこで使っていたかは返す）。
pub fn rule_delete_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let name = text(&x, "name");
    if name.is_empty() {
        return Reply::json(400, &json!({"error": "ルール名を指定してください。"}));
    }
    let r = write("masters.display_rule_master_delete", &uid, |c| {
        let used = rule_usage(c, &name)?;
        let has: i64 = c.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1", [RULE], |r| r.get(0))?;
        let n: i64 = if has == 0 {
            0
        } else {
            tx(c, || {
                let n: i64 =
                    c.query_row("SELECT COUNT(*) FROM [表示ルールマスタ] WHERE [ルール名]=?", [&name], |r| r.get(0))?;
                c.execute("DELETE FROM [表示ルールマスタ] WHERE [ルール名]=?", [&name])?;
                Ok(n)
            })?
        };
        Ok(json!({
            "ok": true, "name": name, "deleted": n, "used_by": used, "rules": rules_json(c)?,
            "message": format!("表示ルール「{name}」を削除しました。"),
        }))
    });
    reply(r, "表示ルール削除失敗")
}

/// Python が呼ぶ口（`POST /__core/column-prefs/ensure`・`op`＝`preset`／`rule`）。表と列を用意するだけ（読み手が使う）。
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
            "preset" => ensure_preset(&c).map(|made| json!({"ok": true, "created": made})),
            "rule" => ensure_rule(&c).map(|made| json!({"ok": true, "created": made})),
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
    fn preset_body_keeps_known_keys_in_order_and_clamps() {
        let n = normalize_preset(&json!({
            "order": ["b", " a ", "b", ""], "widths": {"a": 5000, "b": "x", "c": "120.9"}, "hidden": ["z", "y", "z"],
            "names": {"a": " 名 ", "b": ""}, "formats": {"a": {"kind": "bogus"}, "b": {"decimals": 9, "prefix": "¥"}}, "extra": 1,
        }))
        .unwrap();
        assert_eq!(n["order"], json!(["b", "a"]));
        assert_eq!(n["widths"], json!({"a": 900, "c": 120}));
        assert_eq!(n["hidden"], json!(["y", "z"]));
        assert_eq!(n["names"], json!({"a": "名"}));
        assert_eq!(n["formats"]["b"]["decimals"], json!(6));
        assert!(n.get("extra").is_none() && n["formats"].get("a").is_none());
    }

    #[test]
    fn save_updates_the_same_name_and_adds_a_new_one() {
        let c = db();
        let b = json!({"order": ["a"]});
        let id1 = save_preset(&c, "t", "n", &b, "u", "").unwrap();
        let id2 = save_preset(&c, "t", "n", &b, "u", "メモ").unwrap();
        assert_eq!(id1, id2);
        let id3 = save_preset(&c, "t2", "n", &b, "u", "").unwrap();
        assert_ne!(id1, id3);
        assert!(save_preset(&c, "", "n", &b, "u", "").is_err());
    }

    #[test]
    fn rule_table_has_index_and_value_column() {
        let c = db();
        assert!(ensure_rule(&c).unwrap());
        assert!(!ensure_rule(&c).unwrap());
        let n: i64 = c.query_row("SELECT count(*) FROM sqlite_master WHERE name='IX_表示ルールマスタ'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        ensure_rule(&c).unwrap();
        c.prepare("SELECT [列の値] FROM [表示ルールマスタ]").unwrap();
    }

    #[test]
    fn set_rule_replaces_and_drops_empty_rows() {
        let c = db();
        let rows = vec![json!({"text": "A", "color": "ok"}), json!({}), json!({"text": "=x"}), json!("zz")];
        assert_eq!(set_rule(&c, "r", &rows, "u", "shown").unwrap(), 2);
        assert_eq!(set_rule(&c, "r", &rows[..1], "u", "").unwrap(), 1);
        let n: i64 = c.query_row("SELECT count(*) FROM [表示ルールマスタ]", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }
}
