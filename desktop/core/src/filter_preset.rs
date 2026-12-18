//! 保存したフィルタ（フィルタプリセットマスタ）と、その人の印（フィルタ個人設定マスタ）を書く側（§9.767）。
//!
//! **この2表を書くのはここの1か所**（読む側は Python・Rust のどちらでもよい）。Python の `routes/masters/filters.py` の書く7つの POST
//! （登録・`/update`・`/use`・`/delete`・`/marks`・`/owner`・`/combo`）と `master_repo` の `ensure_filter_preset_table`・`_migrate_groups_to_combos`・
//! `ensure_filter_personal_table`・`filter_personal_set` の写し。書く口は Rust が直に答える（`list_prefs.rs` と同じ形・Flask には無い）。
//!
//! 約束（Python と同じ）:
//!   * 持ち主（所有者ID）は空＝みんなの。**他人の個人フィルタは直せない・消せない・動かせない**（403）。同名の照合も持ち主を含める
//!   * 登録は「名前（表記ゆれを吸収）×対象DB×対象テーブル×対象モード×持ち主」が同じ行があれば更新に倒れる（`onExists=error` は409）
//!   * 組み合わせ（メンバーJSON）は条件のIDの並び。消えた・他人の・組み合わせ自身は入れずに数えて返す
//!   * 削除は無効化・使用回数は適用のたびに足す・印は両方外れたら行ごと消す
//!   * 表は**ここだけが作る**（Python の読み手は `/__core/filter-preset/ensure` の口を呼ぶだけ）。メンバーの列を初めて足したとき旧グループを組み合わせへ移す

use crate::master_http::{body_of, reply_with, tx, user_id, write, Out};
use crate::pyish::{py_dumps, py_dumps_ordered, py_int_str, py_str, py_str_or_empty, py_strip, take_chars, truthy};
use crate::table_def::{Fail, TableDef};
use crate::textnorm::normalize_equipment_name;
use crate::{Ask, Reply};
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Map, Value};

const PRESET: &str = "フィルタプリセットマスタ";
const PERSONAL: &str = "フィルタ個人設定マスタ";

fn preset_def() -> TableDef {
    TableDef::new(
        PRESET,
        "プリセットID",
        &[
            ("名称", "TEXT"),
            ("対象DB", "TEXT"),
            ("対象テーブル", "TEXT"),
            ("条件JSON", "TEXT"),
            ("使用回数", "INTEGER"),
            ("最終使用日時", "DATETIME"),
            ("表示順", "INTEGER"),
            ("有効", "INTEGER"),
            ("対象モード", "TEXT"),
            ("所有者ID", "TEXT"),
            ("グループ", "TEXT"),
            ("メンバーJSON", "TEXT"),
        ],
        "[使用回数] DESC,[表示順],[名称]",
    )
    .expect("フィルタプリセットマスタの列")
}

fn personal_def() -> TableDef {
    TableDef::new(
        PERSONAL,
        "設定ID",
        &[("利用者ID", "TEXT"), ("プリセットID", "INTEGER"), ("既定", "INTEGER"), ("鍵", "INTEGER"), ("有効", "INTEGER")],
        "[利用者ID],[プリセットID]",
    )
    .expect("フィルタ個人設定マスタの列")
}

/// 保存したフィルタの表を用意する。メンバーの列を**初めて足したとき**（古い表）だけ、旧グループを組み合わせの行へ移す。作ったときだけ true。
pub fn ensure_preset(c: &Connection) -> Result<bool, Fail> {
    let d = preset_def();
    if d.exists(c)? {
        let added = d.add_missing(c)?;
        if added.iter().any(|n| n == "メンバーJSON") {
            migrate_groups_to_combos(c)?;
        }
        return Ok(false);
    }
    d.create(c)?;
    Ok(true)
}

/// 印の表を用意する（鍵は利用者×プリセットで一意）。作ったときだけ true。
pub fn ensure_personal(c: &Connection) -> Result<bool, Fail> {
    let d = personal_def();
    if d.exists(c)? {
        d.add_missing(c)?;
        return Ok(false);
    }
    d.create(c)?;
    c.execute("CREATE UNIQUE INDEX [UX_フィルタ個人設定マスタ] ON [フィルタ個人設定マスタ] ([利用者ID],[プリセットID])", [])?;
    Ok(true)
}

fn bind(vals: Vec<Value>) -> impl Iterator<Item = rusqlite::types::Value> {
    vals.into_iter().map(|v| crate::sqlfn::sql_of(&v))
}

/// 検索の結果を値の並びの並びで受ける。
fn fetch(c: &Connection, sql: &str, args: Vec<Value>, n: usize) -> Result<Vec<Vec<Value>>, Fail> {
    let mut st = c.prepare(sql)?;
    let rows = st
        .query_map(params_from_iter(bind(args)), |r| {
            let mut row = Vec::with_capacity(n);
            for i in 0..n {
                row.push(crate::sqlfn::json_of(r.get_ref(i)?));
            }
            Ok(row)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn s(v: &Value) -> String {
    py_str_or_empty(v)
}

/// 群の鍵（群の名前・対象DB・対象テーブル・対象モード・持ち主）。
type GroupKey = (String, String, String, String, String);

/// 旧 `[グループ]` → 組み合わせの行。場面と持ち主が違えば別の組み合わせ。中身が1件でも作る。
fn migrate_groups_to_combos(c: &Connection) -> Result<usize, Fail> {
    let rows = fetch(
        c,
        "SELECT [プリセットID],[グループ],[対象DB],[対象テーブル],[対象モード],[所有者ID],[有効],[名称] FROM [フィルタプリセットマスタ]",
        vec![],
        8,
    )?;
    let mut buckets: Vec<(GroupKey, Vec<Value>)> = Vec::new();
    for r in rows {
        let g = py_strip(&s(&r[1])).to_string();
        if g.is_empty() || py_strip(&s(&r[7])).is_empty() {
            continue;
        }
        if !r[6].is_null() && !truthy(&r[6]) {
            continue;
        }
        let key = (g, s(&r[2]), s(&r[3]), s(&r[4]), s(&r[5]));
        match buckets.iter_mut().find(|b| b.0 == key) {
            Some(b) => b.1.push(r[0].clone()),
            None => buckets.push((key, vec![r[0].clone()])),
        }
    }
    if buckets.is_empty() {
        return Ok(0);
    }
    let maximum: Option<i64> = c.query_row("SELECT Max([表示順]) FROM [フィルタプリセットマスタ]", [], |r| r.get(0))?;
    let mut order = maximum.unwrap_or(0);
    for ((g, db, tbl, mode, owner), ids) in &buckets {
        order += 10;
        insert_row(c, g, db, tbl, mode, "[]", &py_dumps_ordered(&Value::Array(ids.clone())), order, owner, "", "migrate")?;
    }
    Ok(buckets.len())
}

#[allow(clippy::too_many_arguments)]
fn insert_row(
    c: &Connection,
    name: &str,
    db: &str,
    table: &str,
    mode: &str,
    cond: &str,
    members: &str,
    order: i64,
    owner: &str,
    group: &str,
    uid: &str,
) -> Result<i64, Fail> {
    c.execute(
        "INSERT INTO [フィルタプリセットマスタ] ([名称],[対象DB],[対象テーブル],[対象モード],[条件JSON],[メンバーJSON],[使用回数],[表示順],[有効],[所有者ID],[グループ],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,?,?,0,?,-1,?,?,?,?,Now(),Now())",
        params_from_iter(bind(vec![
            json!(name),
            json!(db),
            json!(table),
            json!(mode),
            json!(cond),
            json!(members),
            json!(order),
            json!(owner),
            json!(group),
            json!(uid),
            json!(uid),
        ])),
    )?;
    Ok(c.last_insert_rowid())
}

fn next_order(c: &Connection) -> Result<i64, Fail> {
    let maximum: Option<i64> = c.query_row("SELECT Max([表示順]) FROM [フィルタプリセットマスタ]", [], |r| r.get(0))?;
    Ok(maximum.unwrap_or(0) + 10)
}

// ---- 本文の読み方 ----

fn text(x: &Map<String, Value>, k: &str) -> String {
    match x.get(k) {
        None | Some(Value::Null) => String::new(),
        Some(v) => py_strip(&py_str(v)).to_string(),
    }
}

fn given<'a>(x: &'a Map<String, Value>, k: &str) -> Option<&'a Value> {
    x.get(k).filter(|v| !v.is_null())
}

/// `int(値)`（失敗は None・`TypeError`／`ValueError` を拾って読み飛ばす書き方に使う）。
fn int_like(v: &Value) -> Option<i64> {
    match v {
        Value::Bool(b) => Some(i64::from(*b)),
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(t) => py_int_str(t),
        _ => None,
    }
}

/// 「今この画面を使っている人」（本文の `user`・`user_id`・`userId`・先頭の空でないもの・50字まで）。
fn user_of(x: &Map<String, Value>) -> String {
    for k in ["user", "user_id", "userId"] {
        let v = py_strip(&x.get(k).map(py_str_or_empty).unwrap_or_default()).to_string();
        if !v.is_empty() {
            return take_chars(&v, 50);
        }
    }
    String::new()
}

fn mode_of(v: Option<&Value>) -> &'static str {
    let t = v.map(py_str_or_empty).unwrap_or_default();
    if py_strip(&t) == "schedule" {
        "schedule"
    } else {
        ""
    }
}

/// 見えるのは「みんなのもの（持ち主が空）」と「自分のもの」だけ。
fn visible(owner: &Value, user: &str) -> bool {
    let own = py_strip(&s(owner)).to_string();
    own.is_empty() || own == py_strip(user)
}

/// `[メンバーJSON]` → プリセットIDの並び（壊れていれば空・重複は1つ）。
fn members_of(raw: &Value) -> Vec<i64> {
    let t = if truthy(raw) { py_str(raw) } else { "[]".into() };
    let Ok(Value::Array(a)) = serde_json::from_str::<Value>(&t) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for v in &a {
        if let Some(n) = int_like(v) {
            if !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out
}

fn ids_json(ids: &[i64]) -> String {
    py_dumps(&Value::Array(ids.iter().map(|n| json!(n)).collect()))
}

fn out(status: u16, body: Value) -> Result<Out, Fail> {
    Ok(Out { status, body })
}

fn fail(status: u16, msg: &str) -> Result<Out, Fail> {
    out(status, json!({ "error": msg }))
}

const FAIL_REGISTER: &str = "フィルタプリセット登録失敗";

// ---- 登録 ----

/// `POST /api/filter-presets`。
pub fn register_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let name = text(&x, "name");
    if name.is_empty() {
        return Reply::json(400, &json!({"error": "フィルタ名を入力してください。"}));
    }
    let filters_in = given(&x, "filters").filter(|v| truthy(v)).cloned().unwrap_or_else(|| json!([]));
    // `members`: 並びなら（数字だけの字・数）をIDへ。読めない字（`--5`）は Python でも失敗（500）
    let members: Option<Vec<i64>> = match given(&x, "members") {
        Some(Value::Array(a)) => {
            let mut v = Vec::new();
            for m in a {
                let t = py_str(m);
                if !t.trim_start_matches('-').is_empty() && t.trim_start_matches('-').chars().all(crate::pyish::is_digit) {
                    match py_int_str(&t) {
                        Some(n) => v.push(n),
                        None => {
                            let e = Fail::Db(format!("invalid literal for int() with base 10: '{t}'"));
                            return reply_with(Ok(crate::master_http::Wrote { value: Err(e), notice: String::new() }), FAIL_REGISTER);
                        }
                    }
                }
            }
            Some(v)
        }
        _ => None,
    };
    let Value::Array(filters) = &filters_in else {
        return Reply::json(400, &json!({"error": "保存する条件がありません。"}));
    };
    if filters.is_empty() && members.as_ref().is_none_or(Vec::is_empty) {
        return Reply::json(400, &json!({"error": "保存する条件がありません。"}));
    }
    let (db, table, mode) = (text(&x, "db"), text(&x, "table"), mode_of(x.get("mode")));
    let payload = py_dumps_ordered(&filters_in);
    let requester = {
        let u = user_of(&x);
        if u.is_empty() {
            uid.clone()
        } else {
            u
        }
    };
    let owner = if x.get("shared").is_some_and(truthy) {
        String::new()
    } else {
        let o = match given(&x, "owner") {
            Some(v) => py_str(v),
            None => requester.clone(),
        };
        take_chars(py_strip(&o), 50)
    };
    let has_group = x.contains_key("group");
    let group = take_chars(&text(&x, "group"), 50);
    let on_exists = text(&x, "onExists");
    let r = write("masters.filter_preset_register", &uid, |c| {
        tx(c, || {
            ensure_preset(c)?;
            let target = normalize_equipment_name(&json!(name));
            let rows = fetch(
                c,
                "SELECT [プリセットID],[名称],[対象DB],[対象テーブル],[対象モード],[所有者ID] FROM [フィルタプリセットマスタ]",
                vec![],
                6,
            )?;
            let existing = rows.into_iter().find(|r| {
                normalize_equipment_name(&r[1]) == target && s(&r[2]) == db && s(&r[3]) == table && s(&r[4]) == mode && s(&r[5]) == owner
            });
            let mem_json = members.as_ref().map(|m| ids_json(m));
            if let (Some(e), true) = (&existing, on_exists == "error") {
                return out(
                    409,
                    json!({"error": format!("「{name}」という名前の保存したフィルタがすでにあります。"), "code": "nameTaken", "id": e[0]}),
                );
            }
            let (registered, preset_id) = match existing {
                Some(e) => {
                    let mut sets = "[条件JSON]=?,[有効]=-1,[更新者ID]=?,[更新日時]=Now()".to_string();
                    let mut args = vec![json!(payload), json!(uid)];
                    if has_group {
                        sets = "[条件JSON]=?,[グループ]=?,[有効]=-1,[更新者ID]=?,[更新日時]=Now()".into();
                        args = vec![json!(payload), json!(group), json!(uid)];
                    }
                    if let Some(m) = &mem_json {
                        sets.push_str(",[メンバーJSON]=?");
                        args.push(json!(m));
                    }
                    args.push(e[0].clone());
                    c.execute(
                        &format!("UPDATE [フィルタプリセットマスタ] SET {sets} WHERE [プリセットID]=?"),
                        params_from_iter(bind(args)),
                    )?;
                    (false, e[0].clone())
                }
                None => {
                    let order = next_order(c)?;
                    let id = insert_row(
                        c,
                        &name,
                        &db,
                        &table,
                        mode,
                        &payload,
                        mem_json.as_deref().unwrap_or("[]"),
                        order,
                        &owner,
                        &group,
                        &uid,
                    )?;
                    (true, json!(id))
                }
            };
            let message = if registered {
                "フィルタマスタへ新規登録しました。"
            } else {
                "登録済みフィルタを更新しました。"
            };
            out(
                200,
                json!({"ok": true, "name": name, "id": preset_id, "registered": registered, "owner": owner, "mine": !owner.is_empty(),
                       "group": group, "members": members.clone().unwrap_or_default(), "updated_by": uid, "message": message}),
            )
        })
    });
    reply_with(r, FAIL_REGISTER)
}

// ---- 更新（名前・条件をIDで直す） ----

/// `POST /api/filter-presets/update`。
pub fn update_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let Some(pid) = given(&x, "id").cloned() else {
        return Reply::json(400, &json!({"error": "直す保存したフィルタのIDがありません。"}));
    };
    let requester = Some(user_of(&x)).filter(|u| !u.is_empty()).unwrap_or_else(|| uid.clone());
    let has_name = x.contains_key("name");
    let name = take_chars(&text(&x, "name"), 100);
    let filters = if x.contains_key("filters") { given(&x, "filters").cloned() } else { None };
    if has_name && name.is_empty() {
        return Reply::json(400, &json!({"error": "名前を入れてください。"}));
    }
    if let Some(f) = &filters {
        if !matches!(f, Value::Array(a) if !a.is_empty()) {
            return Reply::json(400, &json!({"error": "条件が1つもありません（すべて外すなら、このフィルタを削除してください）。"}));
        }
    }
    let r = write("masters.filter_preset_update", &uid, |c| {
        tx(c, || {
            ensure_preset(c)?;
            let rows = fetch(
                c,
                "SELECT [所有者ID],[対象DB],[対象テーブル],[対象モード],[有効] FROM [フィルタプリセットマスタ] WHERE [プリセットID]=?",
                vec![pid.clone()],
                5,
            )?;
            let Some(row) = rows.into_iter().next() else {
                return fail(404, "その保存したフィルタは見つかりません（ほかの端末で消された可能性があります）。");
            };
            if !row[4].is_null() && !truthy(&row[4]) {
                return fail(404, "その保存したフィルタは見つかりません（ほかの端末で消された可能性があります）。");
            }
            if !visible(&row[0], &requester) {
                return fail(403, "この保存したフィルタは別の人のものです。持ち主だけが直せます。");
            }
            if has_name {
                let others = fetch(
                    c,
                    "SELECT [プリセットID],[名称] FROM [フィルタプリセットマスタ] WHERE [対象DB]=? AND [対象テーブル]=? AND Nz([対象モード],'')=? AND Nz([所有者ID],'')=? AND ([有効] IS NULL OR [有効]<>0) AND [プリセットID]<>?",
                    vec![json!(s(&row[1])), json!(s(&row[2])), json!(s(&row[3])), json!(s(&row[0])), pid.clone()],
                    2,
                )?;
                let target = normalize_equipment_name(&json!(name));
                if others.iter().any(|r| normalize_equipment_name(&r[1]) == target) {
                    return out(
                        409,
                        json!({"error": format!("「{name}」という名前の保存したフィルタがすでにあります。"), "code": "nameTaken"}),
                    );
                }
            }
            let mut sets: Vec<&str> = Vec::new();
            let mut vals: Vec<Value> = Vec::new();
            if has_name {
                sets.push("[名称]=?");
                vals.push(json!(name));
            }
            if let Some(f) = &filters {
                sets.extend(["[条件JSON]=?", "[メンバーJSON]=?"]);
                vals.extend([json!(py_dumps_ordered(f)), json!("[]")]);
            }
            if sets.is_empty() {
                return out(200, json!({"ok": true, "id": pid, "changed": false}));
            }
            vals.extend([json!(uid), pid.clone()]);
            c.execute(
                &format!("UPDATE [フィルタプリセットマスタ] SET {},[更新者ID]=?,[更新日時]=Now() WHERE [プリセットID]=?", sets.join(",")),
                params_from_iter(bind(vals)),
            )?;
            out(200, json!({"ok": true, "id": pid, "changed": true, "updated_by": uid}))
        })
    });
    reply_with(r, "保存したフィルタを直せませんでした")
}

// ---- 使用回数・削除 ----

/// `POST /api/filter-presets/use`。
pub fn use_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let Some(pid) = given(&x, "id").cloned() else {
        return Reply::json(200, &json!({"ok": true, "skipped": true}));
    };
    if !crate::datasource::dbs().is_some_and(|d| d.master_path.exists()) {
        return Reply::json(200, &json!({"ok": true, "skipped": true}));
    }
    let r = write("masters.filter_preset_use", &uid, |c| {
        tx(c, || {
            ensure_preset(c)?;
            c.execute(
                "UPDATE [フィルタプリセットマスタ] SET [使用回数]=Nz([使用回数],0)+1,[最終使用日時]=Now(),[更新者ID]=? WHERE [プリセットID]=?",
                params_from_iter(bind(vec![json!(uid), pid.clone()])),
            )?;
            out(200, json!({"ok": true, "id": pid, "updated_by": uid}))
        })
    });
    reply_with(r, "使用回数更新失敗")
}

/// `POST /api/filter-presets/delete`（無効にする。他人の個人フィルタは消せない）。
pub fn delete_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let Some(pid) = given(&x, "id").cloned() else {
        return Reply::json(400, &json!({"error": "削除対象IDがありません。"}));
    };
    let requester = Some(user_of(&x)).filter(|u| !u.is_empty()).unwrap_or_else(|| uid.clone());
    let r = write("masters.filter_preset_delete", &uid, |c| {
        tx(c, || {
            ensure_preset(c)?;
            let rows = fetch(c, "SELECT [所有者ID] FROM [フィルタプリセットマスタ] WHERE [プリセットID]=?", vec![pid.clone()], 1)?;
            if let Some(row) = rows.first() {
                if !visible(&row[0], &requester) {
                    return fail(403, "この登録フィルタは別の人のものです。持ち主だけが削除できます。");
                }
            }
            c.execute(
                "UPDATE [フィルタプリセットマスタ] SET [有効]=0,[更新者ID]=?,[更新日時]=Now() WHERE [プリセットID]=?",
                params_from_iter(bind(vec![json!(uid), pid.clone()])),
            )?;
            out(200, json!({"ok": true, "id": pid, "updated_by": uid}))
        })
    });
    reply_with(r, "フィルタプリセット削除失敗")
}

// ---- 印（既定・鍵） ----

/// 印を1件だけ書き換える。両方外れたら行ごと消す（「無い」を2通りで表さない）。
fn personal_set(c: &Connection, user: &str, preset: i64, is_default: bool, is_locked: bool, by: &str) -> Result<(), Fail> {
    ensure_personal(c)?;
    let user = py_strip(user).to_string();
    if !is_default && !is_locked {
        c.execute("DELETE FROM [フィルタ個人設定マスタ] WHERE [利用者ID]=? AND [プリセットID]=?", rusqlite::params![user, preset])?;
        return Ok(());
    }
    let by: String = take_chars(if by.is_empty() { &user } else { by }, 50);
    let (d, l) = (if is_default { -1 } else { 0 }, if is_locked { -1 } else { 0 });
    let id: Option<i64> = c
        .query_row(
            "SELECT [設定ID] FROM [フィルタ個人設定マスタ] WHERE [利用者ID]=? AND [プリセットID]=?",
            rusqlite::params![user, preset],
            |r| r.get(0),
        )
        .ok();
    match id {
        Some(id) => c.execute(
            "UPDATE [フィルタ個人設定マスタ] SET [既定]=?,[鍵]=?,[有効]=-1,[更新者ID]=?,[更新日時]=Now() WHERE [設定ID]=?",
            rusqlite::params![d, l, by, id],
        )?,
        None => c.execute(
            "INSERT INTO [フィルタ個人設定マスタ] ([利用者ID],[プリセットID],[既定],[鍵],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,-1,?,?,Now(),Now())",
            rusqlite::params![user, preset, d, l, by, by],
        )?,
    };
    Ok(())
}

/// `POST /api/filter-presets/marks`。
pub fn marks_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let requester = Some(user_of(&x)).filter(|u| !u.is_empty()).unwrap_or_else(|| uid.clone());
    let items: Vec<Value> = match given(&x, "items") {
        Some(Value::Array(a)) => a.clone(),
        _ => {
            let Some(id) = given(&x, "id") else {
                return Reply::json(400, &json!({"error": "対象のプリセットIDがありません。"}));
            };
            vec![
                json!({"id": id, "isDefault": x.get("isDefault").cloned().unwrap_or(Value::Null), "isLocked": x.get("isLocked").cloned().unwrap_or(Value::Null)}),
            ]
        }
    };
    let r = write("masters.filter_preset_marks", &uid, |c| {
        tx(c, || {
            ensure_personal(c)?;
            let mut saved = 0;
            for it in &items {
                let Some(o) = it.as_object() else { continue };
                let Some(idv) = given(o, "id") else { continue };
                let Some(pid) = int_like(idv) else { continue };
                personal_set(c, &requester, pid, o.get("isDefault").is_some_and(truthy), o.get("isLocked").is_some_and(truthy), &uid)?;
                saved += 1;
            }
            out(200, json!({"ok": true, "user": requester, "saved": saved}))
        })
    });
    reply_with(r, "フィルタ個人設定の保存に失敗")
}

// ---- 持ち主（自分だけ／みんな） ----

/// `POST /api/filter-presets/owner`。
pub fn owner_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let Some(pid) = given(&x, "id").cloned() else {
        return Reply::json(400, &json!({"error": "対象のプリセットIDがありません。"}));
    };
    let requester = Some(user_of(&x)).filter(|u| !u.is_empty()).unwrap_or_else(|| uid.clone());
    let to_shared = x.get("shared").is_some_and(truthy);
    let r = write("masters.filter_preset_owner", &uid, |c| {
        tx(c, || {
            ensure_preset(c)?;
            let rows = fetch(c, "SELECT [所有者ID] FROM [フィルタプリセットマスタ] WHERE [プリセットID]=?", vec![pid.clone()], 1)?;
            let Some(row) = rows.first() else {
                return fail(404, "その登録フィルタは見つかりません。");
            };
            if !visible(&row[0], &requester) {
                return fail(403, "この登録フィルタは別の人のものです。持ち主だけが変えられます。");
            }
            let owner = if to_shared { String::new() } else { take_chars(&requester, 50) };
            c.execute(
                "UPDATE [フィルタプリセットマスタ] SET [所有者ID]=?,[更新者ID]=?,[更新日時]=Now() WHERE [プリセットID]=?",
                params_from_iter(bind(vec![json!(owner), json!(uid), pid.clone()])),
            )?;
            out(200, json!({"ok": true, "id": pid, "owner": owner, "mine": !owner.is_empty()}))
        })
    });
    reply_with(r, "フィルタの持ち主変更に失敗")
}

// ---- 組み合わせ ----

/// `POST /api/filter-presets/combo`（組み合わせを作る・直す）。
pub fn combo_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let requester = Some(user_of(&x)).filter(|u| !u.is_empty()).unwrap_or_else(|| uid.clone());
    let pid = given(&x, "id").cloned();
    let name = text(&x, "name");
    let mut members: Option<Vec<i64>> = match given(&x, "members") {
        Some(Value::Array(a)) => {
            let mut v: Vec<i64> = Vec::new();
            for m in a {
                if let Some(n) = int_like(m) {
                    if !v.contains(&n) {
                        v.push(n);
                    }
                }
            }
            Some(v)
        }
        _ => None,
    };
    let (db, table, mode) = (text(&x, "db"), text(&x, "table"), mode_of(x.get("mode")));
    let shared = x.get("shared").is_some_and(truthy);
    let r = write("masters.filter_preset_combo", &uid, |c| {
        tx(c, || {
            ensure_preset(c)?;
            let mut dropped = [0i64; 3]; // missing・other・combo
            if let Some(list) = members.take() {
                let mut keep = Vec::new();
                for n in list {
                    let rows = fetch(
                        c,
                        "SELECT [所有者ID],[メンバーJSON],[有効],[名称] FROM [フィルタプリセットマスタ] WHERE [プリセットID]=?",
                        vec![json!(n)],
                        4,
                    )?;
                    let Some(row) = rows.first() else {
                        dropped[0] += 1;
                        continue;
                    };
                    if (!row[2].is_null() && !truthy(&row[2])) || py_strip(&s(&row[3])).is_empty() {
                        dropped[0] += 1;
                        continue;
                    }
                    if !visible(&row[0], &requester) {
                        dropped[1] += 1;
                        continue;
                    }
                    if !members_of(&row[1]).is_empty() {
                        dropped[2] += 1;
                        continue;
                    }
                    keep.push(n);
                }
                members = Some(keep);
            }
            let created;
            let id_out: Value;
            if let Some(pid) = &pid {
                let rows = fetch(c, "SELECT [所有者ID] FROM [フィルタプリセットマスタ] WHERE [プリセットID]=?", vec![pid.clone()], 1)?;
                let Some(row) = rows.first() else {
                    return fail(404, "その組み合わせは見つかりません。");
                };
                if !visible(&row[0], &requester) {
                    return fail(403, "この組み合わせは別の人のものです。持ち主だけが変えられます。");
                }
                let mut sets: Vec<&str> = Vec::new();
                let mut args: Vec<Value> = Vec::new();
                if !name.is_empty() {
                    sets.push("[名称]=?");
                    args.push(json!(name));
                }
                if let Some(m) = &members {
                    sets.push("[メンバーJSON]=?");
                    args.push(json!(ids_json(m)));
                }
                if sets.is_empty() {
                    return fail(400, "変えるものがありません。");
                }
                sets.push("[更新者ID]=?");
                args.push(json!(uid));
                args.push(pid.clone());
                c.execute(
                    &format!("UPDATE [フィルタプリセットマスタ] SET {},[更新日時]=Now() WHERE [プリセットID]=?", sets.join(",")),
                    params_from_iter(bind(args)),
                )?;
                created = false;
                id_out = pid.clone();
            } else {
                if name.is_empty() {
                    return fail(400, "組み合わせの名前を入力してください。");
                }
                let list = members.clone().unwrap_or_default();
                if list.is_empty() {
                    return fail(400, "組み合わせに入れる条件を選んでください。");
                }
                let owner = if shared { String::new() } else { take_chars(&requester, 50) };
                let target = normalize_equipment_name(&json!(name));
                let rows = fetch(
                    c,
                    "SELECT [プリセットID],[名称],[対象DB],[対象テーブル],[対象モード],[所有者ID] FROM [フィルタプリセットマスタ]",
                    vec![],
                    6,
                )?;
                let hit = rows.into_iter().find(|r| {
                    normalize_equipment_name(&r[1]) == target
                        && s(&r[2]) == db
                        && s(&r[3]) == table
                        && s(&r[4]) == mode
                        && s(&r[5]) == owner
                });
                if let Some(h) = hit {
                    c.execute(
                        "UPDATE [フィルタプリセットマスタ] SET [メンバーJSON]=?,[条件JSON]=?,[有効]=-1,[更新者ID]=?,[更新日時]=Now() WHERE [プリセットID]=?",
                        params_from_iter(bind(vec![json!(ids_json(&list)), json!("[]"), json!(uid), h[0].clone()])),
                    )?;
                    created = false;
                    id_out = h[0].clone();
                } else {
                    let order = next_order(c)?;
                    let id = insert_row(c, &name, &db, &table, mode, "[]", &ids_json(&list), order, &owner, "", &uid)?;
                    created = true;
                    id_out = json!(id);
                }
            }
            out(
                200,
                json!({"ok": true, "id": id_out, "name": name, "members": members.clone().unwrap_or_default(), "created": created,
                       "dropped": {"missing": dropped[0], "other": dropped[1], "combo": dropped[2]}}),
            )
        })
    });
    reply_with(r, "組み合わせの保存に失敗")
}

/// Python が呼ぶ口（`POST /__core/filter-preset/ensure`・`op`＝`preset`／`personal`）。表と列をそろえるだけ（読み手が使う）。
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
            "personal" => ensure_personal(&c).map(|made| json!({"ok": true, "created": made})),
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
    fn a_new_table_is_made_once_and_old_groups_become_combos() {
        let c = db();
        assert!(ensure_preset(&c).unwrap());
        assert!(!ensure_preset(&c).unwrap());
        // メンバーの列が無い古い表: 群の名札は組み合わせの行へ移る
        let o = db();
        o.execute_batch(
            "CREATE TABLE [フィルタプリセットマスタ] ([プリセットID] INTEGER PRIMARY KEY AUTOINCREMENT,[名称] TEXT,[対象DB] TEXT,[対象テーブル] TEXT,[条件JSON] TEXT,[使用回数] INTEGER,[最終使用日時] DATETIME,[表示順] INTEGER,[有効] INTEGER,[グループ] TEXT);
             INSERT INTO [フィルタプリセットマスタ] ([名称],[グループ],[有効],[表示順]) VALUES ('a','G',-1,10),('b','G',-1,20),('c','',-1,30),('d','H',0,40);",
        )
        .unwrap();
        assert!(!ensure_preset(&o).unwrap());
        let n: i64 = o
            .query_row("SELECT count(*) FROM [フィルタプリセットマスタ] WHERE [名称]='G' AND [メンバーJSON]='[1, 2]'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
        let total: i64 = o.query_row("SELECT count(*) FROM [フィルタプリセットマスタ]", [], |r| r.get(0)).unwrap();
        assert_eq!(total, 5);
    }

    #[test]
    fn members_are_read_leniently() {
        assert_eq!(members_of(&json!("[3, \"4\", 3, \"x\"]")), vec![3, 4]);
        assert!(members_of(&json!("{\"a\":1}")).is_empty());
        assert!(members_of(&json!("壊れ")).is_empty());
        assert_eq!(ids_json(&[1, 2]), "[1, 2]");
    }

    #[test]
    fn visibility_is_shared_or_mine() {
        assert!(visible(&Value::Null, "a"));
        assert!(visible(&json!("a"), " a "));
        assert!(!visible(&json!("b"), "a"));
    }

    #[test]
    fn marks_delete_the_row_when_both_are_off() {
        let c = db();
        ensure_personal(&c).unwrap();
        personal_set(&c, "u", 5, true, false, "u").unwrap();
        personal_set(&c, "u", 5, true, true, "u").unwrap();
        let n: i64 = c.query_row("SELECT count(*) FROM [フィルタ個人設定マスタ]", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        personal_set(&c, "u", 5, false, false, "u").unwrap();
        let n: i64 = c.query_row("SELECT count(*) FROM [フィルタ個人設定マスタ]", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }
}
