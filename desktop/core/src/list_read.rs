//! 一覧の見せ方とフィルタを読む GET 8本（§9.780）。
//!
//! 列レイアウト・列プリセット・表示ルール・スケジュールの列と内容・保存したフィルタ・ソートプリセット・一覧表示設定。
//! **読む側はここの1か所**（書く側は `column_layout`・`column_prefs`・`schedule_display`・`filter_preset`・`list_prefs`）。
//! 消した Python の `routes/masters/columns.py`・`filters.py` の写しで、答えは凍結した試験表（`list_read`）で見張る。
//!
//! 約束:
//!   * 答えを作るのは [`answer`] の1か所（口も試験も同じ道を通る）。何を読むかは道（パス）で決まる
//!   * 名前を付けて残す3つの表（列プリセット・フィルタと印・ソート）は、無い・列が足りなければ**読む前に用意する**
//!     （旧グループの組み合わせへの移し替えもここで済む）。ほかの表は無ければ空・既定として読む
//!   * 保存された字が壊れていても、その値だけを既定で読む（一覧ごと落とさない）

use crate::column_layout as layout;
use crate::filter_preset as filter;
use crate::list_prefs as prefs;
use crate::master_http::ready;
use crate::pyish::{py_dumps_ordered, py_str_or_empty, py_strip, take_chars, truthy};
use crate::table_def::Fail;
use crate::{Ask, Reply};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// 問いの引数（鍵→字。無ければ空）。
pub type Args<'a> = &'a dyn Fn(&str) -> String;

fn s(v: &Value) -> String {
    py_strip(&py_str_or_empty(v)).to_string()
}

fn arg(args: Args, key: &str) -> String {
    py_strip(&args(key)).to_string()
}

fn no_target() -> (u16, Value) {
    (400, json!({"error": "対象(target)を指定してください。"}))
}

/// 日時の列の字 → Python の `isoformat()` の字（読めない字はそのまま・空は `null`）。
pub(crate) fn iso(v: &Value) -> Value {
    let t = py_str_or_empty(v);
    if t.is_empty() {
        return Value::Null;
    }
    json!(crate::schedule_repo::iso_with_offset(&t).unwrap_or(t))
}

/// 保存された JSON の並び（壊れている・並びでないときは空）。
fn json_list(v: &Value) -> Vec<Value> {
    match serde_json::from_str(&py_str_or_empty(v)) {
        Ok(Value::Array(a)) => a,
        _ => Vec::new(),
    }
}

/// 表の行（表が無ければ空＝用意できなかったときも落とさない）。
fn rows(c: &Connection, table: &str, sql: &str, args: Vec<Value>, n: usize) -> Result<Vec<Vec<Value>>, Fail> {
    if !crate::master::has_table(c, table)? {
        return Ok(Vec::new());
    }
    filter::fetch(c, sql, args, n)
}

/// 有効な行で、名前があるか（有効が空の行は有効）。
fn alive(name: &Value, enabled: &Value) -> bool {
    (enabled.is_null() || truthy(enabled)) && !s(name).is_empty()
}

/// 対象DB・対象テーブル・場面で絞る。指定した対象と**ちょうど同じ**ものだけを残す（空欄の古い行を汎用とは扱わない）。
fn in_scope(item: &Value, db: &str, table: &str, mode: &str) -> bool {
    (db.is_empty() || item["db"] == json!(db)) && (table.is_empty() || item["table"] == json!(table)) && item["mode"] == json!(mode)
}

// ---- 列 ------------------------------------------------------------------------------------------------------------

fn column_layout(c: &Connection, args: Args, level: &Value) -> Result<(u16, Value), Fail> {
    if ["1", "true", "yes"].contains(&arg(args, "all").as_str()) {
        let mut items = Vec::new();
        for t in layout::targets(c)? {
            let mut row = layout::layout_for(c, &t, "")?;
            row.insert("target".into(), json!(t));
            items.push(Value::Object(row));
        }
        return Ok((200, json!({"ok": true, "items": items})));
    }
    let (target, uid) = (arg(args, "target"), arg(args, "user"));
    if target.is_empty() {
        return Ok(no_target());
    }
    let owner = layout::owner_of(c, &target, &uid)?;
    let mut out = layout::layout_for(c, &target, &owner)?;
    // この対象で何ができるか・どちらを見ているかを必ず返す（画面は押せる／押せないと保存の行き先を決めるだけ）
    if let Value::Object(can) = crate::edit_levels::column_edit_for_target(level, &json!(target)) {
        out.extend(can);
    }
    for (k, v) in [
        ("ok", json!(true)),
        ("target", json!(target)),
        ("scope", json!(if owner.is_empty() { "common" } else { "personal" })),
        ("canPersonalize", json!(!uid.is_empty())),
    ] {
        out.insert(k.into(), v);
    }
    Ok((200, Value::Object(out)))
}

fn display_rules(c: &Connection) -> Result<Value, Fail> {
    use crate::display_rules as rules;
    Ok(json!({
        "ok": true, "rules": rules::read(c)?, "options": rules::options(c)?,
        // どの列で使われているか（編集画面が「直すとどこへ効くか」を出す）
        "usage": crate::column_prefs::rule_usage_all(c)?,
        "ops": rules::RULE_OPS, "colors": rules::RULE_COLORS, "table": rules::TABLE,
    }))
}

// ---- 名前を付けて残した物 ------------------------------------------------------------------------------------------

/// 組み合わせのメンバーを条件の並びへ展開する（同じ条件は1つ・消えた部品は飛ばす）。
fn expand_members(members: &[i64], parts: &HashMap<i64, Vec<Value>>) -> Vec<Value> {
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for f in members.iter().filter_map(|id| parts.get(id)).flatten() {
        let Some(o) = f.as_object() else { continue };
        let get = |k: &str| o.get(k).cloned().unwrap_or(Value::Null);
        let key = py_dumps_ordered(&json!([get("column"), get("op"), get("value")]));
        if !seen.contains(&key) {
            seen.push(key);
            out.push(f.clone());
        }
    }
    out
}

/// 印（`{プリセットID: (既定, 鍵)}`）。
type Marks = HashMap<i64, (bool, bool)>;

/// その人の印と、印が1行でもあるか（空の利用者は「誰か分からない端末」の1つの入れ物）。
fn marks(c: &Connection, uid: &str) -> Result<(Marks, bool), Fail> {
    let sql = "SELECT [プリセットID],[既定],[鍵] FROM [フィルタ個人設定マスタ] WHERE [利用者ID]=?";
    let rows = rows(c, filter::PERSONAL, sql, vec![json!(uid)], 3)?;
    let any = !rows.is_empty();
    Ok((rows.iter().filter_map(|r| Some((r[0].as_i64()?, (truthy(&r[1]), truthy(&r[2]))))).collect(), any))
}

fn filter_presets(c: &Connection, args: Args, created: bool) -> Result<Value, Fail> {
    let uid = ["user", "user_id", "userId"].iter().map(|k| arg(args, k)).find(|v| !v.is_empty()).unwrap_or_default();
    let uid = take_chars(&uid, 50);
    let (db, table, mode) = (arg(args, "db"), arg(args, "table"), filter::mode_of(Some(&json!(args("mode")))));
    let sql = "SELECT [プリセットID],[名称],[対象DB],[対象テーブル],[条件JSON],[使用回数],[最終使用日時],[有効],[更新日時],[更新者ID],[対象モード],[所有者ID],[グループ],[メンバーJSON] \
               FROM [フィルタプリセットマスタ] ORDER BY [使用回数] DESC,[表示順],[名称]";
    let mut rows = rows(c, filter::PRESET, sql, vec![], 14)?;
    rows.retain(|r| alive(&r[1], &r[7]));
    let id = |r: &[Value]| r[0].as_i64().unwrap_or(0);
    let parts: HashMap<i64, Vec<Value>> = rows.iter().map(|r| (id(r), json_list(&r[4]))).collect();
    let (marked, any) = marks(c, py_strip(&uid))?;
    let mut items = Vec::new();
    for r in rows.iter().filter(|r| filter::visible(&r[11], &uid)) {
        let members = filter::members_of(&r[13]);
        let mut filters = parts[&id(r)].clone();
        if filters.is_empty() {
            filters = expand_members(&members, &parts);
        }
        let owner = s(&r[11]);
        let (is_default, is_locked) = marked.get(&id(r)).copied().unwrap_or_default();
        items.push(json!({
            "id": r[0], "name": s(&r[1]), "db": s(&r[2]), "table": s(&r[3]), "filters": filters,
            "uses": filter::int_like(&r[5]).unwrap_or(0), "last_used": iso(&r[6]), "updated_at": iso(&r[8]), "updated_by": s(&r[9]),
            "mode": s(&r[10]), "owner": owner, "mine": !owner.is_empty() && owner == uid, "shared": owner.is_empty(),
            "group": s(&r[12]), "members": members, "isDefault": is_default, "isLocked": is_locked,
        }));
    }
    items.retain(|x| in_scope(x, &db, &table, mode));
    // 「この人の印が1件でもあるか」は一覧の絞り込みと別に数える（今開いた一覧に無いだけの人へ、古い印の移行を繰り返さない）
    Ok(json!({"ok": true, "items": items, "mode": mode, "user": uid, "hasPersonalMarks": any, "table": filter::PRESET, "created": created}))
}

fn sort_presets(c: &Connection, args: Args) -> Result<Value, Fail> {
    let (db, table, mode) = (arg(args, "db"), arg(args, "table"), filter::mode_of(Some(&json!(args("mode")))));
    let sql = "SELECT [プリセットID],[名称],[対象DB],[対象テーブル],[並びJSON],[使用回数],[最終使用日時],[有効],[更新日時],[更新者ID],[対象モード] \
               FROM [ソートプリセットマスタ] ORDER BY [使用回数] DESC,[表示順],[名称]";
    let mut items = Vec::new();
    for r in rows(c, prefs::SORT, sql, vec![], 11)?.iter().filter(|r| alive(&r[1], &r[7])) {
        let keys: Value = serde_json::from_str(&py_str_or_empty(&r[4])).unwrap_or(Value::Null);
        items.push(json!({
            "id": r[0], "name": s(&r[1]), "db": s(&r[2]), "table": s(&r[3]), "sorts": prefs::normalize_sort_keys(Some(&keys)).unwrap_or_default(),
            "uses": filter::int_like(&r[5]).unwrap_or(0), "last_used": iso(&r[6]), "updated_at": iso(&r[8]), "updated_by": s(&r[9]), "mode": s(&r[10]),
        }));
    }
    items.retain(|x| in_scope(x, &db, &table, mode));
    Ok(json!({"ok": true, "items": items, "mode": mode, "table": prefs::SORT}))
}

// ---- 答え ----------------------------------------------------------------------------------------------------------

/// 道（パス）の答え（状態コード・本文）。`level`＝頼んだ端末の「表示列の編集」。
pub fn answer(c: &Connection, path: &str, args: Args, level: &Value) -> Result<(u16, Value), Fail> {
    let (equipment, target) = (arg(args, "equipment"), arg(args, "target"));
    let body = match path {
        "/api/schedule-column-master" => {
            json!({"ok": true, "equipment": equipment, "columns": crate::schedule_display::columns_for(c, &equipment)?})
        }
        "/api/schedule-content-master" => {
            json!({"ok": true, "equipment": equipment, "items": crate::schedule_display::items_for(c, &equipment)?})
        }
        "/api/column-layout-master" => return column_layout(c, args, level),
        "/api/column-preset-master" => {
            ready(c, &crate::column_prefs::preset_def(), crate::column_prefs::ensure_preset)?;
            let has = crate::master::has_table(c, "列プリセットマスタ")?;
            let items = if has { crate::column_prefs::presets(c, &target)? } else { Vec::new() };
            json!({"ok": true, "target": target, "items": items})
        }
        "/api/display-rule-master" => display_rules(c)?,
        "/api/filter-presets" => {
            let created = ready(c, &filter::preset_def(), filter::ensure_preset)?;
            ready(c, &filter::personal_def(), filter::ensure_personal)?;
            filter_presets(c, args, created)?
        }
        "/api/sort-presets" => {
            ready(c, &prefs::sort_def(), prefs::ensure_sort)?;
            sort_presets(c, args)?
        }
        "/api/list-view-master" => {
            if target.is_empty() {
                return Ok(no_target());
            }
            json!({"ok": true, "target": target, "rowGap": prefs::row_gap_for(c, &target)?})
        }
        other => return Err(Fail::Value(format!("読む道が分かりません: {other}"))),
    };
    Ok((200, body))
}

/// 失敗のときの頭の字。
fn fail_word(path: &str) -> &'static str {
    match path {
        "/api/schedule-column-master" => "スケジュール列表示マスタ読込失敗",
        "/api/schedule-content-master" => "スケジュール内容表示マスタ読込失敗",
        "/api/column-layout-master" => "列レイアウト読込失敗",
        "/api/column-preset-master" => "列プリセット読込失敗",
        "/api/display-rule-master" => "表示ルール読込失敗",
        "/api/filter-presets" => "フィルタプリセット読込失敗",
        "/api/sort-presets" => "ソートプリセット読込失敗",
        _ => "一覧表示設定読込失敗",
    }
}

/// 8本の GET の口（どれを読むかは道が決める）。
pub fn get(ask: &Ask) -> Reply {
    let run = || -> Result<(u16, Value), Fail> {
        let c = crate::master_http::open_master()?;
        let level = if ask.path == "/api/column-layout-master" { crate::schedule_display::column_edit_level(&c) } else { Value::Null };
        let (status, mut body) = answer(&c, ask.path, &|k| crate::query::get(ask.query, k).unwrap_or_default(), &level)?;
        if ["/api/filter-presets", "/api/sort-presets"].contains(&ask.path) {
            let at = crate::datasource::dbs().map(|d| d.master_path.to_string_lossy().into_owned());
            body.as_object_mut().unwrap_or(&mut Map::new()).insert("master_path".into(), json!(at));
        }
        Ok((status, body))
    };
    match run() {
        Ok((status, body)) => Reply::json(status, &body),
        Err(e) => Reply::json(500, &json!({"error": format!("{}: {e}", fail_word(ask.path))})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 表を用意できない DB（読み取り専用）でも、名前を付けて残した3つの読み出しは空で答える（一覧を500で落とさない）。
    #[test]
    fn unwritable_master_reads_as_empty() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("PRAGMA query_only=ON").unwrap();
        for path in ["/api/filter-presets", "/api/sort-presets", "/api/column-preset-master"] {
            let (status, body) = answer(&c, path, &|_| String::new(), &Value::Null).unwrap();
            assert_eq!((status, &body["items"], &body["ok"]), (200, &json!([]), &json!(true)), "{path}");
        }
        assert_eq!(answer(&c, "/api/filter-presets", &|_| String::new(), &Value::Null).unwrap().1["created"], json!(false));
    }
}
