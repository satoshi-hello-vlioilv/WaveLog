//! 操業データ選択肢マスタ（`操業データ選択肢マスタ`）を書く側（P4・§9.759）と、測定画面を開くときの口（`measure`・§9.783）。
//!
//! **この表を書くのはここの1か所**（読んで画面へ答えるのは`operation_read.rs`）。
//!
//! 「掃除」（保存する値の整え方）もここが持つ: 名前・値は前後の空白を落として必須・対象設備と親の値は設備停止と同じ書式
//! （重複を落とし `*` が1つでもあれば `*`）・渡していない欄は今の値を残す（`有効` は新規のときだけ「出す」）・
//! 自然キーは（選択肢名，値）で同じ値の2行目は作らない・並び順の既定はまとまりの最大＋10。
//!
//! 改名は参照している項目の `選択肢名` も書き換える（表が無ければ書き換える相手が無い）。消すときの「使っている項目」は項目の生の行から
//! 数える（読めなければ断る）。元の6マスタ（オペレータ・機器・内径・スプール・バリ揃え・コイル止め）からの1度だけの移行もここ。

use crate::flags::{flag_of, text_or, OFF_WORDS};
use crate::master_http::{blank, body_of, int_of, reply, reply_with, tx, user_id, write, Out};
use crate::pyish::{py_str, py_strip, truthy};
use crate::stop_master::{equipment_list, equipment_text};
use crate::table_def::{Fail, TableDef};
use crate::{Ask, Reply};
use rusqlite::Connection;
use serde_json::{json, Map, Value};

pub const TABLE: &str = "操業データ選択肢マスタ";
const ITEM_TABLE: &str = "操業データ項目マスタ";

/// 初めて表を作るときだけ入れる既定の選択肢。
pub const SEEDS: [(&str, &[&str]); 15] = [
    ("運転方式", &["D", "SD"]),
    ("MDライナー主", &["28.4", "28.8", "29.2", "29.5"]),
    ("MDライナーミニ", &["27.2", "29.1"]),
    ("リコイラーモード", &["押", "-10"]),
    ("出側デフライナー", &["152", "180", "202"]),
    ("リール径", &["300", "400", "508"]),
    ("内巻", &["テープ", "チャック"]),
    ("後端", &["テープ", "青", "パック"]),
    ("台車", &["A", "B"]),
    ("刃厚", &["5", "10"]),
    ("刃セット", &["A", "B", "C"]),
    ("R/F", &["R", "F"]),
    ("リング色", &["茶", "ピンク", "赤", "水", "黒"]),
    ("バリ揃え", &["上バリ揃え", "下バリ揃え", "指定なし"]),
    ("コイル止め", &["内巻両面テープ", "指定なし"]),
];

pub fn def() -> TableDef {
    TableDef::new(
        TABLE,
        "選択肢ID",
        &[
            ("選択肢名", "TEXT"),
            ("値", "TEXT"),
            ("表示順", "INTEGER"),
            ("有効", "INTEGER"),
            ("説明", "TEXT"),
            ("よみ", "TEXT"),
            ("対象設備", "TEXT"),
            ("使用回数", "INTEGER"),
            ("親の値", "TEXT"),
        ],
        "[選択肢名],[表示順],[選択肢ID]",
    )
    .expect("選択肢マスタの列定義")
}

/// 表が無ければ作って種を入れる（戻り値＝作ったか）。在れば足りない列だけ足す。
pub fn ensure(c: &Connection) -> Result<bool, Fail> {
    let t = def();
    if t.exists(c)? {
        t.add_missing(c)?;
        return Ok(false);
    }
    t.create(c)?;
    for (name, values) in SEEDS {
        for (i, v) in values.iter().enumerate() {
            c.execute(
                &format!(
                    "INSERT INTO [{TABLE}] ([選択肢名],[値],[表示順],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,-1,?,?,Now(),Now())"
                ),
                rusqlite::params![name, v, (i as i64 + 1) * 10, "migrate:seed", "migrate:seed"],
            )?;
        }
    }
    Ok(true)
}

// ---- 値の整え方 ----------------------------------------------------------------------------------------------------

/// `str(v or '')`（空・0・偽は空）。
fn or_str(v: Option<&Value>) -> String {
    match v {
        Some(v) if truthy(v) => py_str(v),
        _ => String::new(),
    }
}

/// `v` が送られていないか（鍵が無い・null）。
fn unsent(v: Option<&Value>) -> bool {
    v.is_none_or(Value::is_null)
}

/// 対象設備・親の値の保存形（文字列でも並びでも受ける）。
fn eq_text(v: Option<&Value>) -> String {
    match v {
        Some(Value::Array(a)) => equipment_text(&a.iter().map(|x| py_strip(&or_str(Some(x))).to_string()).collect::<Vec<_>>()),
        other => equipment_text(&equipment_list(&or_str(other))),
    }
}

fn flag(v: i64) -> Value {
    json!(v)
}

fn on(v: Option<&Value>) -> bool {
    // `bool(hit['有効'])`（NULL は偽・0 は偽）
    v.is_some_and(|v| match v {
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        other => truthy(other),
    })
}

/// 1件を書く（Python の `choice_upsert`）。戻り値は行の ID。
pub fn upsert(c: &Connection, uid: &str, x: &Map<String, Value>) -> Result<i64, Fail> {
    ensure(c)?;
    let t = def();
    let name = py_strip(&or_str_keep(x.get("name"))).to_string();
    let value = py_strip(&or_str_keep(x.get("value"))).to_string();
    if name.is_empty() {
        return Err(Fail::Value("選択肢名を入力してください。".into()));
    }
    if value.is_empty() {
        return Err(Fail::Value("値を入力してください。".into()));
    }
    let order = if blank(x.get("order")) { None } else { Some(int_of(&x["order"]).map_err(Fail::Value)?) };
    let enabled = flag_of(&text_or(x, "enabled"), OFF_WORDS);
    let choice_id = if blank(x.get("id")) { None } else { Some(int_of(&x["id"]).map_err(Fail::Value)?) };
    let (note, reading, equipment, parent) = (x.get("note"), x.get("reading"), x.get("equipment"), x.get("parentValue"));
    let mut vals = Map::new();
    vals.insert("選択肢名".into(), json!(name));
    vals.insert("値".into(), json!(value));
    if let Some(id) = choice_id {
        // 送っていない項目は今の値を残す。行が無ければ空として扱う（更新は0行で、ID はそのまま返す）。
        let hit = t.get(c, &json!(id))?;
        let h = |k: &str| hit.as_ref().and_then(|m| m.get(k)).cloned();
        let order_v = match order {
            Some(n) => json!(n),
            None => h("表示順").unwrap_or(Value::Null),
        };
        let note_s = if unsent(note) { or_str(h("説明").as_ref()) } else { or_str(note) };
        let reading_s = if unsent(reading) { or_str(h("よみ").as_ref()) } else { or_str(reading) };
        let equipment_s = eq_pick(equipment, or_str(h("対象設備").as_ref()));
        let parent_s = eq_pick(parent, or_str(h("親の値").as_ref()));
        let en = match enabled {
            Some(b) => b,
            None => hit.as_ref().is_none_or(|m| on(m.get("有効"))),
        };
        vals.insert("説明".into(), json!(note_s));
        vals.insert("表示順".into(), order_v);
        vals.insert("有効".into(), flag(if en { -1 } else { 0 }));
        vals.insert("よみ".into(), json!(reading_s));
        vals.insert("対象設備".into(), json!(equipment_s));
        vals.insert("親の値".into(), json!(parent_s));
        t.update(c, &json!(id), &vals, uid)?;
        return Ok(id);
    }
    // 自然キーは（選択肢名，値）。同じ値を2つ並べない。
    let hits = t.fetch(c, "[選択肢名]=? AND [値]=?", &[json!(name), json!(value)], Some(""))?;
    if let Some(hit) = hits.first() {
        let id = hit["選択肢ID"].as_i64().unwrap_or(0);
        let g = |k: &str| hit.get(k).cloned().unwrap_or(Value::Null);
        let en = enabled.unwrap_or_else(|| on(hit.get("有効")));
        let note_s = if unsent(note) { or_str(Some(&g("説明"))) } else { or_str(note) };
        let reading_s = if unsent(reading) { or_str(Some(&g("よみ"))) } else { or_str(reading) };
        let equipment_s = eq_pick(equipment, or_str(Some(&g("対象設備"))));
        let parent_s = eq_pick(parent, or_str(Some(&g("親の値"))));
        vals.insert("表示順".into(), order.map_or_else(|| g("表示順"), |n| json!(n)));
        vals.insert("説明".into(), json!(note_s));
        vals.insert("有効".into(), flag(if en { -1 } else { 0 }));
        vals.insert("よみ".into(), json!(reading_s));
        vals.insert("対象設備".into(), json!(equipment_s));
        vals.insert("親の値".into(), json!(parent_s));
        vals.remove("選択肢名");
        vals.remove("値");
        t.update(c, &json!(id), &vals, uid)?;
        return Ok(id);
    }
    let order = match order {
        Some(n) => n,
        None => {
            let top: Option<i64> =
                c.query_row(&format!("SELECT MAX([表示順]) FROM [{TABLE}] WHERE [選択肢名]=?"), [&name], |r| r.get(0))?;
            top.unwrap_or(0) + 10
        }
    };
    vals.insert("説明".into(), json!(or_str(note)));
    vals.insert("表示順".into(), json!(order));
    vals.insert("有効".into(), flag(if enabled.unwrap_or(true) { -1 } else { 0 }));
    vals.insert("よみ".into(), json!(or_str(reading)));
    vals.insert("対象設備".into(), json!(eq_text(equipment)));
    vals.insert("親の値".into(), json!(eq_text(parent)));
    t.insert(c, &vals, uid)
}

/// 送っていれば送った値を、送っていなければ今の値を、保存形へ整える。
fn eq_pick(sent: Option<&Value>, stored: String) -> String {
    if unsent(sent) {
        eq_text(Some(&json!(stored)))
    } else {
        eq_text(sent)
    }
}

/// `str(v if v is not None else '')`（0 や偽も字にする）。
fn or_str_keep(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(v) => py_str(v),
    }
}

/// まとまりの名前を変える。参照している項目の `選択肢名` も書き換える（項目の表が在るときだけ）。戻り値は動かした行数。
pub fn rename_group(c: &Connection, uid: &str, src: &str, dst: &str) -> Result<i64, Fail> {
    ensure(c)?;
    let (src, dst) = (py_strip(src), py_strip(dst));
    if src.is_empty() || dst.is_empty() {
        return Err(Fail::Value("まとまり名を入力してください。".into()));
    }
    let mut st = c.prepare(&format!("SELECT [値] FROM [{TABLE}] WHERE [選択肢名]=?"))?;
    let taken: Vec<String> = st
        .query_map([dst], |r| r.get::<_, Option<String>>(0))?
        .map(|v| v.map(|s| py_strip(&s.unwrap_or_default()).to_lowercase()))
        .collect::<Result<_, _>>()?;
    drop(st);
    let mut st = c.prepare(&format!("SELECT [選択肢ID],[値] FROM [{TABLE}] WHERE [選択肢名]=?"))?;
    let rows: Vec<(i64, String)> =
        st.query_map([src], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default())))?.collect::<Result<_, _>>()?;
    drop(st);
    let mut moved = 0;
    for (id, val) in rows {
        if taken.contains(&py_strip(&val).to_lowercase()) {
            c.execute(&format!("DELETE FROM [{TABLE}] WHERE [選択肢ID]=?"), [id])?;
            continue;
        }
        c.execute(
            &format!("UPDATE [{TABLE}] SET [選択肢名]=?,[更新者ID]=?,[更新日時]=Now() WHERE [選択肢ID]=?"),
            rusqlite::params![dst, uid, id],
        )?;
        moved += 1;
    }
    if crate::master::columns(c, ITEM_TABLE).is_ok_and(|cols| cols.iter().any(|n| n == "選択肢名")) {
        c.execute(
            &format!("UPDATE [{ITEM_TABLE}] SET [選択肢名]=?,[更新者ID]=?,[更新日時]=Now() WHERE [選択肢名]=?"),
            rusqlite::params![dst, uid, src],
        )?;
    }
    Ok(moved)
}

/// {選択肢名: [使っている項目名]}。項目の表を読めなければ None（「誰も使っていない」とは別）。
pub(crate) fn usage(c: &Connection) -> Option<std::collections::BTreeMap<String, Vec<String>>> {
    let cols = crate::master::columns(c, ITEM_TABLE).ok()?;
    if !["項目ID", "項目名", "選択肢名", "表示順"].iter().all(|n| cols.iter().any(|m| m == n)) {
        return None;
    }
    let mut st = c.prepare(&format!("SELECT [項目名],[選択肢名] FROM [{ITEM_TABLE}] ORDER BY [表示順],[項目ID]")).ok()?;
    let rows: Vec<(String, String)> = st
        .query_map([], |r| Ok((r.get::<_, Option<String>>(0)?.unwrap_or_default(), r.get::<_, Option<String>>(1)?.unwrap_or_default())))
        .ok()?
        .collect::<Result<_, _>>()
        .ok()?;
    let mut out: std::collections::BTreeMap<String, Vec<String>> = std::collections::BTreeMap::new();
    for (name, choice) in rows {
        let choice = py_strip(&choice).to_string();
        if !choice.is_empty() {
            out.entry(choice).or_default().push(py_strip(&name).to_string());
        }
    }
    Some(out)
}

/// まとまりごと消す。使っている項目があれば断る。戻り値は消した行数。
pub fn delete_group(c: &Connection, name: &str) -> Result<i64, Fail> {
    ensure(c)?;
    let name = py_strip(name);
    if name.is_empty() {
        return Err(Fail::Value("まとまり名がありません。".into()));
    }
    let Some(usage) = usage(c) else {
        return Err(Fail::Value(format!(
            "「{name}」を使っている項目を確かめられませんでした。消すと使っている項目の選択肢が黙って空になるため、中止します。マスタ管理を開き直してからもう一度お試しください。"
        )));
    };
    if let Some(used) = usage.get(name).filter(|u| !u.is_empty()) {
        let head: Vec<&str> = used.iter().take(4).map(String::as_str).collect();
        return Err(Fail::Value(format!(
            "「{name}」は {} 件の項目が使っています（{}）。先に項目側の選択肢を差し替えてください。",
            used.len(),
            head.join("、")
        )));
    }
    Ok(c.execute(&format!("DELETE FROM [{TABLE}] WHERE [選択肢名]=?"), [name])? as i64)
}

/// 1つのまとまりの並びをまとめて書く（渡された行だけ）。戻り値は書いた行数。
pub fn reorder(c: &Connection, uid: &str, ids: &[Value]) -> Result<i64, Fail> {
    ensure(c)?;
    let mut n = 0;
    for (i, v) in ids.iter().enumerate() {
        let Ok(key) = int_of(v) else { continue };
        n += c.execute(
            &format!("UPDATE [{TABLE}] SET [表示順]=?,[更新者ID]=?,[更新日時]=Now() WHERE [選択肢ID]=?"),
            rusqlite::params![(i as i64 + 1) * 10, uid, key],
        )? as i64;
    }
    Ok(n)
}

/// 選ばれた回数を1つ増やす。無ければ何もしない（手で打った値で行を作らない）。
pub fn used_bump(c: &Connection, name: Option<&Value>, value: Option<&Value>) -> Result<i64, Fail> {
    let nm = py_strip(&or_str(name)).to_string();
    let v = or_str(value);
    if nm.is_empty() || v.is_empty() {
        return Ok(0);
    }
    if ensure(c).is_err() {
        return Ok(0);
    }
    Ok(c.execute(
        &format!("UPDATE [{TABLE}] SET [使用回数]=COALESCE([使用回数],0)+1 WHERE [選択肢名]=? AND [値]=?"),
        rusqlite::params![nm, v],
    )? as i64)
}

// ---- 口（HTTP） ----------------------------------------------------------------------------------------------------

fn save(ask: &Ask, endpoint: &str, need_id: bool) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if need_id && blank(x.get("id")) {
        return Reply::json(400, &json!({"error": "更新対象IDがありません。"}));
    }
    let uid = user_id(&x);
    let r = write(endpoint, &uid, |c| {
        tx(c, || upsert(c, &uid, &x)).map(|id| json!({"ok": true, "id": id, "message": "操業データの選択肢を保存しました。"}))
    });
    reply(r, "操業データ選択肢マスタの保存に失敗しました")
}

pub fn register_post(ask: &Ask) -> Reply {
    save(ask, "masters.operation_choice_register", false)
}

pub fn update_post(ask: &Ask) -> Reply {
    save(ask, "masters.operation_choice_update", true)
}

pub fn rename_group_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let (src, dst) = (crate::bladeset_log::txt(x.get("from")), crate::bladeset_log::txt(x.get("to")));
    if src.is_empty() || dst.is_empty() {
        return Reply::json(400, &json!({"error": "まとまり名を入力してください。"}));
    }
    if src == dst {
        return Reply::json(200, &json!({"ok": true, "moved": 0, "message": "名前は変わっていません。"}));
    }
    let uid = user_id(&x);
    let r = write("masters.operation_choice_rename_group", &uid, |c| {
        tx(c, || rename_group(c, &uid, &src, &dst))
            .map(|n| json!({"ok": true, "moved": n, "message": format!("「{src}」を「{dst}」へ変更しました（{n}件）。")}))
    });
    reply(r, "まとまり名の変更に失敗しました")
}

pub fn delete_group_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let nm = crate::bladeset_log::txt(x.get("name"));
    if nm.is_empty() {
        return Reply::json(400, &json!({"error": "まとまり名がありません。"}));
    }
    let uid = user_id(&x);
    // 使っている項目があれば 409（Python の `bad_status=409`）
    let r = write("masters.operation_choice_delete_group", &uid, |c| {
        tx(c, || match delete_group(c, &nm) {
            Ok(n) => Ok(Out {
                status: 200,
                body: json!({"ok": true, "deleted": n, "message": format!("「{nm}」を{n}件まとめて削除しました。")}),
            }),
            Err(Fail::Value(m)) => Ok(Out { status: 409, body: json!({"error": m}) }),
            Err(e) => Err(e),
        })
    });
    reply_with(r, "まとまりの削除に失敗しました")
}

pub fn reorder_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let Some(ids) = x.get("ids").and_then(Value::as_array).cloned() else {
        return Reply::json(400, &json!({"error": "ids（並び）がありません。"}));
    };
    let uid = user_id(&x);
    let r = write("masters.operation_choice_reorder", &uid, |c| {
        tx(c, || reorder(c, &uid, &ids)).map(|n| json!({"ok": true, "saved": n, "message": "選択肢の並びを保存しました。"}))
    });
    reply(r, "選択肢の並びの保存に失敗しました")
}

pub fn used_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let r = write("masters.operation_choice_used", &uid, |c| {
        tx(c, || used_bump(c, x.get("name"), x.get("value"))).map(|n| json!({"ok": true, "updated": n}))
    });
    reply(r, "使用回数を数えられませんでした")
}

pub fn delete_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if blank(x.get("id")) {
        return Reply::json(400, &json!({"error": "削除対象IDがありません。"}));
    }
    let uid = user_id(&x);
    let r = write("masters.operation_choice_delete", &uid, |c| {
        tx(c, || {
            ensure(c)?;
            let id = int_of(&x["id"]).map_err(Fail::Value)?;
            Ok(c.execute(&format!("DELETE FROM [{TABLE}] WHERE [選択肢ID]=?"), [id])? as i64)
        })
        .map(|n| json!({"ok": true, "deleted": n, "message": "操業データの選択肢を削除しました。"}))
    });
    reply(r, "操業データ選択肢マスタの削除に失敗しました")
}

// ---- 元の6マスタからの移行 --------------------------------------------------------------------------------------------

/// 移し終えた印（パス設定マスタ）。**全部を読めたときだけ**立てる（読めなかったまとまりは、次に開いたとき続きから写す）。
const LEGACY_KEY: &str = "__op_choice_legacy_migrated__";
const LEGACY_BY: &str = "migrate:legacy";

/// 元のマスタが担っていたまとまり → 測定画面の組み込みの欄。
pub fn legacy_groups() -> Vec<(&'static str, &'static str)> {
    let list = crate::operation_read::VOCAB["legacyGroups"].as_array().map_or(&[][..], Vec::as_slice);
    list.iter().filter_map(|x| Some((x[0].as_str()?, x[1].as_str()?))).collect()
}

/// 元のマスタの1行（値・よみ・対象設備）。
type Old = (String, String, String);

/// 名前だけの元のマスタの、有効な名前（表示順・同じ字は1つ）。表が無ければ空（移行済みの表は作り直さない）。
fn old_names(c: &Connection, table: &str, column: &str, keep: impl Fn(&str) -> bool, kind_column: &str) -> Result<Vec<Old>, Fail> {
    if !crate::master::has_table(c, table)? {
        return Ok(Vec::new());
    }
    let kind = if kind_column.is_empty() { "''".to_string() } else { format!("[{kind_column}]") };
    let sql = format!("SELECT [{column}],{kind},[有効] FROM [{table}] ORDER BY [表示順],[{column}]");
    let mut seen = std::collections::HashSet::new();
    Ok(crate::filter_preset::fetch(c, &sql, vec![], 3)?
        .iter()
        .filter(|r| (r[2].is_null() || truthy(&r[2])) && keep(&or_str(Some(&r[1]))))
        .map(|r| py_strip(&or_str(Some(&r[0]))).to_string())
        .filter(|n| !n.is_empty() && seen.insert(crate::pyish::casefold(n)))
        .map(|n| (n, String::new(), String::new()))
        .collect())
}

/// 測定区分が合う機器の名前（区分が「板厚用」のように長く書いてある行も拾う）。
fn old_devices(c: &Connection, kind: &str) -> Result<Vec<Old>, Fail> {
    use unicode_normalization::UnicodeNormalization;
    let fold = |t: &str| py_strip(&t.nfkc().collect::<String>()).to_uppercase();
    let want = fold(kind);
    old_names(c, "機器マスタ", "機器名", |k| fold(k).contains(&want), "測定区分")
}

/// オペレータ（よみと、割り当てられた設備つき。割当の無い人は全設備）。
fn old_operators(c: &Connection) -> Result<Vec<Old>, Fail> {
    if !crate::master::has_table(c, "オペレータマスタ")? {
        return Ok(Vec::new());
    }
    let word = |v: &Value| py_strip(&or_str(Some(v))).to_string();
    let mut lines: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    if crate::master::has_table(c, "オペレータ設備マスタ")? {
        let sql = "SELECT [オペレータID],[設備名] FROM [オペレータ設備マスタ] ORDER BY [設備名]";
        for r in crate::filter_preset::fetch(c, sql, vec![], 2)? {
            if !word(&r[1]).is_empty() {
                lines.entry(r[0].to_string()).or_default().push(word(&r[1]));
            }
        }
    }
    let sql = "SELECT [オペレータID],[氏名],[ﾖﾐｶﾞﾅ],[有効] FROM [オペレータマスタ] ORDER BY [表示順],[氏名]";
    let rows = crate::filter_preset::fetch(c, sql, vec![], 4)?;
    let mut last: std::collections::HashMap<String, (String, String)> = std::collections::HashMap::new();
    let mut names = Vec::new();
    for r in rows.iter().filter(|r| (r[3].is_null() || truthy(&r[3])) && !word(&r[1]).is_empty()) {
        // 同じ名前が2人いたら、よみと設備は後の行の物（1つの値に2つは持てない）
        let of = equipment_text(lines.get(&r[0].to_string()).map_or(&[][..], Vec::as_slice));
        last.insert(word(&r[1]), (or_str(Some(&r[2])), of));
        names.push(word(&r[1]));
    }
    Ok(names.into_iter().map(|n| (n.clone(), last[&n].0.clone(), last[&n].1.clone())).collect())
}

/// 元の6マスタを**1度だけ**選択肢マスタへ写し、組み込みの欄へまとまり名を張る（触っていない欄だけ）。
/// 戻り値は、全部を写して印を立てたか。目印で判断する（「行が無ければ写す」だと、全部消した瞬間に復活する）。
pub fn migrate_legacy(c: &Connection) -> Result<bool, Fail> {
    if crate::master::path_config_rows(c)?.contains_key(LEGACY_KEY) {
        return Ok(false);
    }
    tx(c, || {
        ensure(c)?;
        let any = |_: &str| true;
        let mut failed = false;
        for (group, rows) in [
            ("オペレータ", old_operators(c)),
            ("板厚測定器", old_devices(c, "板厚")),
            ("板幅測定器", old_devices(c, "板幅")),
            ("内径", old_names(c, "内径種別マスタ", "内径種別", any, "")),
            ("スプール", old_names(c, "スプール種別マスタ", "種別名", any, "")),
            ("バリ揃え", old_names(c, "バリ揃えマスタ", "バリ揃え", any, "")),
            ("コイル止め", old_names(c, "コイル止めマスタ", "コイル止め", any, "")),
        ] {
            let Ok(rows) = rows else {
                failed = true;
                continue;
            };
            for (i, (value, reading, equipment)) in rows.into_iter().enumerate() {
                let x = json!({"name": group, "value": value, "reading": reading, "equipment": equipment, "order": (i + 1) * 10});
                upsert(c, LEGACY_BY, x.as_object().expect("辞書"))?;
            }
        }
        crate::operation_item::ensure(c)?;
        for (group, key) in legacy_groups() {
            c.execute(
                &format!("UPDATE [{ITEM_TABLE}] SET [選択肢名]=? WHERE [組み込みキー]=? AND ([選択肢名] IS NULL OR [選択肢名]='')"),
                [group, key],
            )?;
        }
        if !failed {
            crate::report_block::set_path_config(c, LEGACY_KEY, "done", LEGACY_BY)?;
        }
        Ok(!failed)
    })
}

/// [`migrate_legacy`] を試す。できなければログに残して、在るぶんで続ける（印は立たないので次に開いたとき続きから）。
pub fn migrate_quietly(c: &Connection) -> bool {
    migrate_legacy(c).unwrap_or_else(|e| {
        let text = format!("元のマスタから選択肢を写せません（在るぶんで続けます）: {e}");
        crate::mirror_service::app_log(crate::mirror_state::Level::Warning, &text);
        false
    })
}

/// 口 `POST /__core/operation/choice`（`{op: ensure|measure, …}`）。`measure`は測定画面を開くときの一式:
/// 表と移行をそろえてから、組み込みの欄ごとの選べる値を答える（[`crate::operation_read::measure_choices`]）。
pub fn op_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let op = crate::bladeset_log::txt(x.get("op"));
    let path = match x.get("path").filter(|v| truthy(v)) {
        Some(p) => std::path::PathBuf::from(py_str(p)),
        None => match crate::datasource::dbs().map(|d| d.master_path.clone()) {
            Some(p) => p,
            None => return crate::error_reply(503, "unavailable", "マスタの置き場がまだ決まっていません。"),
        },
    };
    let run = || -> Result<Value, Fail> {
        let c = Connection::open(&path)?;
        c.busy_timeout(std::time::Duration::from_secs(10))?;
        crate::sqlfn::register(&c)?;
        match op.as_str() {
            "ensure" => tx(&c, || ensure(&c)).map(|made| json!({"ok": true, "created": made})),
            "measure" => {
                let created = crate::master_http::ready(&c, &def(), ensure)?;
                crate::operation_item::ready_once(&c)?;
                let migrated = migrate_quietly(&c);
                let choices = crate::operation_read::measure_choices(&c, py_strip(&or_str(x.get("equipment"))))?;
                Ok(json!({"ok": true, "created": created, "migrated": migrated, "choices": choices}))
            }
            other => Err(Fail::Value(format!("知らない操作です: {other}"))),
        }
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

    fn body(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    fn count(c: &Connection, name: &str) -> i64 {
        c.query_row(&format!("SELECT COUNT(*) FROM [{TABLE}] WHERE [選択肢名]=?"), [name], |r| r.get(0)).unwrap()
    }

    #[test]
    fn first_ensure_seeds_and_second_does_not() {
        let c = db();
        assert!(ensure(&c).unwrap());
        assert_eq!(count(&c, "運転方式"), 2);
        assert!(!ensure(&c).unwrap());
        assert_eq!(count(&c, "運転方式"), 2);
    }

    #[test]
    fn upsert_keeps_unsent_fields_and_never_doubles_a_value() {
        let c = db();
        let id = upsert(
            &c,
            "u",
            &body(json!({"name": " 人 ", "value": "山田", "reading": "やまだ", "equipment": "A,A,B", "parentValue": ["X", "X"]})),
        )
        .unwrap();
        // 同じ値は2行目を作らない・送っていない欄は今の値のまま
        let id2 = upsert(&c, "u", &body(json!({"name": "人", "value": "山田", "note": "メモ"}))).unwrap();
        assert_eq!(id, id2);
        let r = def().get(&c, &json!(id)).unwrap().unwrap();
        assert_eq!(
            (r["よみ"].as_str(), r["対象設備"].as_str(), r["親の値"].as_str(), r["説明"].as_str()),
            (Some("やまだ"), Some("A,B"), Some("X"), Some("メモ"))
        );
        // 出さないにして、説明だけ直しても出さないまま（IDで更新）
        upsert(&c, "u", &body(json!({"id": id, "name": "人", "value": "山田", "enabled": "無効"}))).unwrap();
        upsert(&c, "u", &body(json!({"id": id, "name": "人", "value": "山田", "note": "直した"}))).unwrap();
        assert_eq!(def().get(&c, &json!(id)).unwrap().unwrap()["有効"], json!(0));
        // 並びの既定はまとまりの最大＋10
        let id3 = upsert(&c, "u", &body(json!({"name": "人", "value": "鈴木"}))).unwrap();
        assert_eq!(def().get(&c, &json!(id3)).unwrap().unwrap()["表示順"], json!(20));
        assert!(upsert(&c, "u", &body(json!({"name": "人", "value": "  "}))).is_err());
    }

    #[test]
    fn rename_merges_duplicates_and_follows_items() {
        let c = db();
        ensure(&c).unwrap();
        c.execute_batch(&format!("CREATE TABLE [{ITEM_TABLE}] ([項目ID] INTEGER PRIMARY KEY,[項目名] TEXT,[選択肢名] TEXT,[表示順] INTEGER,[更新者ID] TEXT,[更新日時] TEXT);INSERT INTO [{ITEM_TABLE}] ([項目名],[選択肢名],[表示順]) VALUES ('運転','台車',1)")).unwrap();
        upsert(&c, "u", &body(json!({"name": "台車2", "value": "A"}))).unwrap();
        upsert(&c, "u", &body(json!({"name": "台車2", "value": "C"}))).unwrap();
        // 台車(A,B) → 台車2(A,C): Aは移動先に在るので古いほうを消し、Bだけ動く
        assert_eq!(rename_group(&c, "u", "台車", "台車2").unwrap(), 1);
        assert_eq!((count(&c, "台車"), count(&c, "台車2")), (0, 3));
        let used: String = c.query_row(&format!("SELECT [選択肢名] FROM [{ITEM_TABLE}]"), [], |r| r.get(0)).unwrap();
        assert_eq!(used, "台車2");
        assert!(rename_group(&c, "u", "", "x").is_err());
    }

    #[test]
    fn delete_group_refuses_when_used_or_unreadable() {
        let c = db();
        ensure(&c).unwrap();
        // 項目の表が無い＝確かめられない → 断る
        assert!(matches!(delete_group(&c, "台車"), Err(Fail::Value(m)) if m.contains("確かめられませんでした")));
        c.execute_batch(&format!("CREATE TABLE [{ITEM_TABLE}] ([項目ID] INTEGER PRIMARY KEY,[項目名] TEXT,[選択肢名] TEXT,[表示順] INTEGER);INSERT INTO [{ITEM_TABLE}] ([項目名],[選択肢名],[表示順]) VALUES ('運転','台車',1)")).unwrap();
        assert!(matches!(delete_group(&c, "台車"), Err(Fail::Value(m)) if m.contains("1 件の項目が使っています（運転）")));
        assert_eq!(delete_group(&c, "刃厚").unwrap(), 2);
        assert!(delete_group(&c, "  ").is_err());
    }

    #[test]
    fn reorder_and_used_bump() {
        let c = db();
        ensure(&c).unwrap();
        let ids: Vec<i64> = {
            let mut st = c.prepare(&format!("SELECT [選択肢ID] FROM [{TABLE}] WHERE [選択肢名]='台車' ORDER BY [表示順]")).unwrap();
            st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
        };
        // 逆順で並べ、読めないIDは飛ばす（飛ばしても位置は進む）
        assert_eq!(reorder(&c, "u", &[json!(ids[1]), json!("x"), json!(ids[0])]).unwrap(), 2);
        let order = |id: i64| -> i64 {
            c.query_row(&format!("SELECT [表示順] FROM [{TABLE}] WHERE [選択肢ID]=?"), [id], |r| r.get(0)).unwrap()
        };
        assert_eq!((order(ids[1]), order(ids[0])), (10, 30));
        assert_eq!(used_bump(&c, Some(&json!("台車")), Some(&json!("A"))).unwrap(), 1);
        assert_eq!(used_bump(&c, Some(&json!("台車")), Some(&json!("手打ち"))).unwrap(), 0);
        assert_eq!(used_bump(&c, Some(&json!("")), Some(&json!("A"))).unwrap(), 0);
    }
}
