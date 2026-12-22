//! 刃組の基準値・判定表の3表（刃組基準値・刃選択・保持方式）を書く側（P4・§9.757）。
//!
//! **この3表を書くのはここの1か所**（読む側は `bladeset_read.rs`・§9.779）。消した Python の `repositories/bladeset_repo.py` の
//! `standard_upsert`／`standard_delete`／`pick_replace`／`pick_reset`／`hold_replace`／`hold_reset` と、
//! `routes/masters/bladeset.py` の書く POST 5本の写し。条件・列の整え方は `rule_cells.rs`（停止の挿入条件と同じ部品）。
//!
//! 「掃除」（保存する値の整え方）もここが持つ: 設備は必須（基準値と刃選択は「すべての設備」を断る・保持方式は断らない）・
//! 基準値は渡した鍵だけを書く（数の空欄は未設定のまま・真偽は呼び名も読む・位置は右／左だけ）・1設備1行・
//! 判定表は丸ごと置き換え（条件のある行を上から・条件のない行は最後の1つだけ既定として残し、無ければ種で足す）・
//! 備考は200字まで・保持方式は知らない字をゴムリングに・フィンガー材質はフィンガーの行だけ。

use crate::bladeset_log::{check_equipment, int, num, same_eq, txt};
use crate::bladeset_parts::{delete_row, get, put, row_id};
use crate::flags::{flag_of, text_or, OFF_WORDS};
use crate::master_http::{blank, body_of, int_of, reply, tx, user_id, write};
use crate::pyish::{py_g, take_chars};
use crate::rule_cells::{normalize_conditions, table_cols};
use crate::table_def::{Fail, TableDef};
use crate::{Ask, Reply};
use rusqlite::Connection;
use serde_json::{json, Map, Value};

pub const STANDARD: &str = "刃組基準値マスタ";
pub const PICK: &str = "刃選択マスタ";
pub const HOLD: &str = "保持方式マスタ";

pub(crate) const CAT_NORMAL: &str = "通常刃";
pub(crate) const CAT_SPECIAL: &str = "専用刃";
pub(crate) const PICK_CATEGORY: &str = "category";
pub(crate) const PICK_THICKNESS: &str = "thickness";
/// 判定表の顔ぶれ（決める順）。`order` は「前の表の答え」を条件に使えるかを決める。
pub(crate) const PICK_TABLES: [(&str, &str, i64); 3] =
    [("hold", "保持方式", 1), (PICK_CATEGORY, "刃のカテゴリ", 2), (PICK_THICKNESS, "刃厚", 3)];
/// 条件に使える項目。`step` 未満の表でだけ使える（0＝材料）。呼び名・型・群・説明は画面の「列を足す」がそのまま出す。
pub(crate) struct PickField {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: &'static str,
    pub group: &'static str,
    pub step: i64,
    pub desc: &'static str,
}

const fn field(
    key: &'static str,
    label: &'static str,
    kind: &'static str,
    group: &'static str,
    step: i64,
    desc: &'static str,
) -> PickField {
    PickField { key, label, kind, group, step, desc }
}

pub(crate) const PICK_FIELDS: [PickField; 11] = [
    field("hold", "板押さえ方式", "choice", "answer", 1, "「保持方式」の表の答え（フィンガー・ゴムリング・スペーサー一体型）"),
    field("fingerMaterial", "フィンガー材質", "choice", "answer", 1, "「保持方式」の表で決まったフィンガーの材質"),
    field("category", "刃のカテゴリ", "choice", "answer", 2, "「刃のカテゴリ」の表の答え（通常刃・専用刃）"),
    field("thickness", "板厚", "num", "calc", 0, "材料の板厚（mm）"),
    field("coilWidth", "元コイル幅", "num", "calc", 0, "1本目のコイルの元板巾（mm）"),
    field("strips", "条数", "num", "calc", 0, "割り付けた条の数"),
    field("minWidth", "条幅（いちばん狭い）", "num", "calc", 0, "いちばん狭い条の幅（mm）"),
    field("maxWidth", "条幅（いちばん広い）", "num", "calc", 0, "いちばん広い条の幅（mm）"),
    field("material", "材質", "text", "material", 0, "1本目のコイルの製造材質（無ければオーダー材質）"),
    field("temper", "調質", "text", "material", 0, "1本目のコイルの製造調質（無ければオーダー調質）"),
    field("lotNo", "ロット番号", "text", "material", 0, "1本目のコイルのロット番号"),
];
const SOURCE_FIELD_PREFIX: &str = "source.";
const HOLD_FINGER: &str = "フィンガー";
pub(crate) const HOLD_RING: &str = "ゴムリング";
pub(crate) const HOLD_METHODS: [&str; 3] = [HOLD_FINGER, HOLD_RING, "スペーサー一体型"];
pub(crate) const HOLD_ORDER: i64 = 1;
pub(crate) const FINGER_MATERIALS: [&str; 2] = ["ベークライト", "アルミニウム"];
const NOTE_MAX: usize = 200;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    Num,
    Int,
    Flag,
    Pos,
    Text,
}

/// DB の列 ↔ 画面の鍵。**対応はここだけ**。`フィンガー切替板厚` は読まない・書かない（列は古い版のために残す）。
pub(crate) const STANDARD_MAP: &[(&str, &str, Kind)] = &[
    ("アーバー有効長", "arborLen", Kind::Num),
    ("板の中心", "centerFromDatum", Kind::Num),
    ("フローティングシート押さえ代", "floatSeatStroke", Kind::Num),
    ("軸外径", "shaftDia", Kind::Num),
    ("スペーサー外径", "spacerOD", Kind::Num),
    ("リング内径", "ringBore", Kind::Num),
    ("刃使用限界径", "minDia", Kind::Num),
    ("研磨周期日", "grindCycleDays", Kind::Int),
    ("刃新品径", "newDia", Kind::Num),
    ("刃間隙間上限", "gapMax", Kind::Num),
    ("押上目標", "pushTarget", Kind::Num),
    ("押上下限", "pushMin", Kind::Num),
    ("押上上限", "pushMax", Kind::Num),
    ("押上不適下限", "pushHardMin", Kind::Num),
    ("押上不適上限", "pushHardMax", Kind::Num),
    ("ニップ下限", "nipMin", Kind::Num),
    ("ニップ上限", "nipMax", Kind::Num),
    ("ニップ不適下限", "nipHardMin", Kind::Num),
    ("ニップ不適上限", "nipHardMax", Kind::Num),
    ("上下左右差許容", "offsetTol", Kind::Num),
    ("上下左右差不適", "offsetHardTol", Kind::Num),
    ("クリアランス既定", "clearance", Kind::Num),
    ("クリアランス率", "clearanceRate", Kind::Num),
    ("ラップ既定", "overlap", Kind::Num),
    ("刃厚既定", "bladeThickness", Kind::Num),
    ("中抜き可", "canNakanuki", Kind::Flag),
    ("屑条幅既定", "scrapWidth", Kind::Num),
    ("寸法刻み", "sizeStep", Kind::Num),
    ("ゴムリング空き下限", "ringGapMin", Kind::Num),
    ("ゴムリング空き上限", "ringGapMax", Kind::Num),
    ("フィンガー空き下限", "fingerGapMin", Kind::Num),
    ("フィンガー空き上限", "fingerGapMax", Kind::Num),
    ("一体型空き目標", "integGapMin", Kind::Num),
    ("一体型空き上限", "integGapMax", Kind::Num),
    ("一体型潤滑", "integLube", Kind::Flag),
    ("図の基準原点の位置", "viewDatumPos", Kind::Pos),
    ("OSの呼び方", "sideNameOS", Kind::Text),
    ("DSの呼び方", "sideNameDS", Kind::Text),
];

/// 3表の列定義（呼び出し側の表の用意の口もこれを使う）。
pub fn def(table: &str) -> Option<TableDef> {
    let made = match table {
        STANDARD => TableDef::new(
            STANDARD,
            "刃組基準ID",
            &[
                ("設備名", "TEXT"),
                ("アーバー有効長", "REAL"),
                ("板の中心", "REAL"),
                ("フローティングシート押さえ代", "REAL"),
                ("軸外径", "REAL"),
                ("スペーサー外径", "REAL"),
                ("リング内径", "REAL"),
                ("刃使用限界径", "REAL"),
                ("研磨周期日", "INTEGER"),
                ("刃新品径", "REAL"),
                ("フィンガー切替板厚", "REAL"),
                ("刃間隙間上限", "REAL"),
                ("押上目標", "REAL"),
                ("押上下限", "REAL"),
                ("押上上限", "REAL"),
                ("押上不適下限", "REAL"),
                ("押上不適上限", "REAL"),
                ("ニップ下限", "REAL"),
                ("ニップ上限", "REAL"),
                ("ニップ不適下限", "REAL"),
                ("ニップ不適上限", "REAL"),
                ("上下左右差許容", "REAL"),
                ("上下左右差不適", "REAL"),
                ("クリアランス既定", "REAL"),
                ("クリアランス率", "REAL"),
                ("ラップ既定", "REAL"),
                ("刃厚既定", "REAL"),
                ("中抜き可", "INTEGER"),
                ("屑条幅既定", "REAL"),
                ("寸法刻み", "REAL"),
                ("ゴムリング空き下限", "REAL"),
                ("ゴムリング空き上限", "REAL"),
                ("フィンガー空き下限", "REAL"),
                ("フィンガー空き上限", "REAL"),
                ("一体型空き目標", "REAL"),
                ("一体型空き上限", "REAL"),
                ("一体型潤滑", "INTEGER"),
                ("図の基準原点の位置", "TEXT"),
                ("OSの呼び方", "TEXT"),
                ("DSの呼び方", "TEXT"),
                ("備考", "TEXT"),
                ("表示順", "INTEGER"),
                ("有効", "INTEGER"),
            ],
            "[設備名],[刃組基準ID]",
        ),
        PICK => TableDef::new(
            PICK,
            "刃選択ID",
            &[
                ("設備名", "TEXT"),
                ("名称", "TEXT"),
                ("条件JSON", "TEXT"),
                ("刃の組", "TEXT"),
                ("備考", "TEXT"),
                ("表示順", "INTEGER"),
                ("有効", "INTEGER"),
                ("表", "TEXT"),
                ("答え", "TEXT"),
                ("列JSON", "TEXT"),
            ],
            "[設備名],[表示順],[刃選択ID]",
        ),
        HOLD => TableDef::new(
            HOLD,
            "保持方式ID",
            &[
                ("設備名", "TEXT"),
                ("条件JSON", "TEXT"),
                ("保持方式", "TEXT"),
                ("備考", "TEXT"),
                ("表示順", "INTEGER"),
                ("有効", "INTEGER"),
                ("フィンガー材質", "TEXT"),
                ("列JSON", "TEXT"),
            ],
            "[設備名],[表示順],[保持方式ID]",
        ),
        _ => return None,
    };
    Some(made.expect("刃組の基準値・判定表の列定義"))
}

fn d(table: &str) -> TableDef {
    def(table).expect("既知の表")
}

// ---- 刃組基準値 ----------------------------------------------------------------------------------------------------

/// 図の基準原点の位置を '右'／'左' へ。読めなければ None。
pub(crate) fn view_pos(v: Option<&Value>) -> Option<&'static str> {
    let t = txt(v);
    let t = match t.to_uppercase().as_str() {
        "RIGHT" => "右".to_string(),
        "LEFT" => "左".to_string(),
        _ => t,
    };
    match t.as_str() {
        "右" => Some("右"),
        "左" => Some("左"),
        _ => None,
    }
}

fn nul(v: Option<f64>) -> Value {
    v.map_or(Value::Null, |n| json!(n))
}

/// 設備ごと1行の基準値を書く。**1設備1行**（同じ設備の2行目は作らせない）。値は渡した鍵だけ書く。
pub fn standard_upsert(c: &Connection, uid: &str, x: &Map<String, Value>) -> Result<(i64, bool), Fail> {
    let sid = row_id(x, "id")?;
    let eq = check_equipment(get(x, "equipment"))?;
    let t = d(STANDARD);
    t.ensure(c)?;
    let sid = match sid {
        Some(s) => Some(s),
        None => t
            .fetch(c, "", &[], None)?
            .into_iter()
            .find(|r| same_eq(&txt(r.get("設備名")), &eq))
            .and_then(|r| r.get("刃組基準ID").and_then(Value::as_i64)),
    };
    let mut vals = Map::new();
    vals.insert("設備名".into(), json!(eq));
    for (col, key, kind) in STANDARD_MAP.iter() {
        if !x.contains_key(*key) && !x.contains_key(&format!("{key}Text")) {
            continue;
        }
        let v = text_or(x, key);
        let vv = Some(&v);
        let out = match kind {
            Kind::Flag => {
                if v.is_null() || v == json!("") {
                    Value::Null
                } else {
                    json!(if flag_of(&v, OFF_WORDS).unwrap_or(true) { -1 } else { 0 })
                }
            }
            Kind::Pos => view_pos(vv).map_or(Value::Null, |p| json!(p)),
            Kind::Text => {
                if v.is_null() {
                    Value::Null
                } else {
                    let s = txt(vv);
                    if s.is_empty() {
                        Value::Null
                    } else {
                        json!(s)
                    }
                }
            }
            Kind::Int => int(vv).map_or(Value::Null, |n| json!(n)),
            Kind::Num => nul(num(vv)),
        };
        vals.insert((*col).into(), out);
    }
    if let Some(n) = get(x, "note") {
        let s = txt(Some(n));
        vals.insert("備考".into(), if s.is_empty() { Value::Null } else { json!(s) });
    }
    put(c, &t, sid, vals, uid, &eq)
}

// ---- 条件表の共通 --------------------------------------------------------------------------------------------------

/// `order` より前の表の答えと材料・仕掛の列（`source.<列名>`）を受ける。
pub(crate) fn field_ok(order: i64) -> impl Fn(&str) -> bool {
    move |f: &str| {
        PICK_FIELDS.iter().any(|x| x.key == f && x.step < order) || crate::rule_cells::prefixed_field(&json!(f), SOURCE_FIELD_PREFIX)
    }
}

pub(crate) fn conditions_of(raw: Option<&Value>, order: i64) -> Vec<Value> {
    normalize_conditions(raw.unwrap_or(&Value::Null), &field_ok(order))
}

fn cols_json(stored: Option<&Value>, rows: &[Value], order: i64) -> String {
    let cols = table_cols(stored.unwrap_or(&Value::Null), &Value::Array(rows.to_vec()), &field_ok(order));
    serde_json::to_string(&cols).unwrap_or_else(|_| "[]".into())
}

/// 1行を整える（元の行・整えた条件 → 保存する形）。
type MakeRow<'a> = dyn Fn(&Map<String, Value>, Vec<Value>) -> Value + 'a;

/// 整えた行へ、元の行が持っていた鍵を移す（読む側の行は ID や入切を持つ）。
fn keep(from: &Map<String, Value>, keys: &[&str], mut row: Value) -> Value {
    if let Some(o) = row.as_object_mut() {
        for k in keys {
            if let Some(v) = from.get(*k) {
                o.insert((*k).to_string(), v.clone());
            }
        }
    }
    row
}

/// 行の並び（条件あり→最後に既定行1つ）。条件のない行は最後の1つだけを既定として残す。
fn tidy_rows(rows: &[Value], order: i64, make: &MakeRow, seed: Value) -> Vec<Value> {
    let (mut body, mut default) = (Vec::new(), None);
    for r in rows {
        let Some(r) = r.as_object() else { continue };
        let conds = conditions_of(r.get("conditions"), order);
        let row = make(r, conds.clone());
        if conds.is_empty() {
            default = Some(row);
        } else {
            body.push(row);
        }
    }
    body.push(default.unwrap_or(seed));
    body
}

// ---- 刃選択（刃のカテゴリ・刃厚の2つの判定表） ---------------------------------------------------------------------

pub(crate) fn pick_order(table: &str) -> i64 {
    PICK_TABLES.iter().find(|(k, _, _)| *k == table).map_or(9, |(_, _, o)| *o)
}

/// 答えを整える。カテゴリ＝通常刃／専用刃（セットは専用刃だけ）、刃厚＝正の数の `%g` か空（いちばん厚い刃）。
fn pick_answer(table: &str, r: &Map<String, Value>) -> (String, String) {
    if table == PICK_CATEGORY {
        let a = txt(r.get("answer"));
        let a = if a == CAT_NORMAL || a == CAT_SPECIAL { a } else { CAT_NORMAL.to_string() };
        let g = if a == CAT_SPECIAL { txt(r.get("group")) } else { String::new() };
        return (a, g);
    }
    match num(r.get("answer")) {
        Some(t) if t > 0.0 => (py_g(t), String::new()),
        _ => (String::new(), String::new()),
    }
}

pub(crate) fn pick_seed(table: &str) -> Value {
    json!({"conditions": [], "answer": if table == PICK_CATEGORY { CAT_NORMAL } else { "" }, "group": "", "note": ""})
}

pub(crate) fn pick_tidy(table: &str, rows: &[Value]) -> Vec<Value> {
    let make = |r: &Map<String, Value>, conds: Vec<Value>| {
        let (answer, group) = pick_answer(table, r);
        keep(
            r,
            &["id", "enabled", "legacy"],
            json!({"conditions": conds, "answer": answer, "group": group, "note": take_chars(&txt(r.get("note")), NOTE_MAX)}),
        )
    };
    tidy_rows(rows, pick_order(table), &make, pick_seed(table))
}

/// その設備のその表の行を消す（カテゴリの表は旧い決まり＝`表` が空の行も）。消した行数。
pub fn pick_reset(c: &Connection, equipment: Option<&Value>, table: &str) -> Result<usize, Fail> {
    let eq = check_equipment(equipment)?;
    let t = d(PICK);
    t.ensure(c)?;
    let mut n = 0;
    for r in t.fetch(c, "", &[], None)? {
        if !same_eq(&txt(r.get("設備名")), &eq) {
            continue;
        }
        let mine = match txt(r.get("表")) {
            s if s.is_empty() => PICK_CATEGORY.to_string(),
            s => s,
        };
        if mine == table {
            if let Some(id) = r.get("刃選択ID").and_then(Value::as_i64) {
                n += c.execute(&format!("DELETE FROM [{PICK}] WHERE [刃選択ID]=?"), [id])?;
            }
        }
    }
    Ok(n)
}

/// その設備の1つの表を丸ごと置き換える。戻りは保存した行数（既定行を含む）。
pub fn pick_replace(c: &Connection, uid: &str, x: &Map<String, Value>, rows: &[Value]) -> Result<usize, Fail> {
    let eq = check_equipment(x.get("equipment"))?;
    let table = txt(x.get("table"));
    if table != PICK_CATEGORY && table != PICK_THICKNESS {
        return Err(Fail::Value("表は「刃のカテゴリ」か「刃厚」です。".into()));
    }
    let tidy = pick_tidy(&table, rows);
    let cj = cols_json(x.get("cols").filter(|v| !v.is_null()), &tidy, pick_order(&table));
    pick_reset(c, Some(&json!(eq)), &table)?;
    let t = d(PICK);
    for (i, r) in tidy.iter().enumerate() {
        let (group, note) = (txt(r.get("group")), txt(r.get("note")));
        let mut v = Map::new();
        v.insert("設備名".into(), json!(eq));
        v.insert("表".into(), json!(table));
        v.insert("答え".into(), json!(txt(r.get("answer"))));
        v.insert("刃の組".into(), if group.is_empty() { Value::Null } else { json!(group) });
        v.insert("条件JSON".into(), json!(serde_json::to_string(&r["conditions"]).unwrap_or_default()));
        v.insert("備考".into(), if note.is_empty() { Value::Null } else { json!(note) });
        v.insert("列JSON".into(), json!(cj));
        v.insert("表示順".into(), json!((i as i64 + 1) * 10));
        v.insert("有効".into(), json!(-1));
        t.insert(c, &v, uid)?;
    }
    Ok(tidy.len())
}

// ---- 保持方式 ------------------------------------------------------------------------------------------------------

pub(crate) fn hold_material(hold: &str, material: Option<&Value>) -> String {
    let m = txt(material);
    if hold == HOLD_FINGER && FINGER_MATERIALS.contains(&m.as_str()) {
        m
    } else {
        String::new()
    }
}

pub(crate) fn hold_tidy(rows: &[Value]) -> Vec<Value> {
    let make = |r: &Map<String, Value>, conds: Vec<Value>| {
        let h = txt(r.get("hold"));
        let hold = if HOLD_METHODS.contains(&h.as_str()) { h } else { HOLD_RING.to_string() };
        let material = hold_material(&hold, r.get("material"));
        let row = json!({"conditions": conds, "hold": hold, "note": take_chars(&txt(r.get("note")), NOTE_MAX), "material": material});
        keep(r, &["id", "order", "enabled", "equipment"], row)
    };
    tidy_rows(rows, HOLD_ORDER, &make, json!({"conditions": [], "hold": HOLD_RING, "note": "", "material": ""}))
}

fn hold_equipment(v: Option<&Value>) -> Result<String, Fail> {
    let eq = txt(v);
    if eq.is_empty() {
        return Err(Fail::Value("設備を選んでください。".into()));
    }
    Ok(eq)
}

/// その設備の登録を消して未登録へ戻す。消した行数。
pub fn hold_reset(c: &Connection, equipment: Option<&Value>) -> Result<usize, Fail> {
    let eq = hold_equipment(equipment)?;
    d(HOLD).ensure(c)?;
    Ok(c.execute(&format!("DELETE FROM [{HOLD}] WHERE [設備名]=?"), [eq])?)
}

/// その設備の条件表を丸ごと置き換える。戻りは保存した行数（既定行を含む）。
pub fn hold_replace(c: &Connection, uid: &str, x: &Map<String, Value>, rows: &[Value]) -> Result<usize, Fail> {
    let eq = hold_equipment(x.get("equipment"))?;
    let t = d(HOLD);
    t.ensure(c)?;
    let tidy = hold_tidy(rows);
    let cj = cols_json(x.get("cols").filter(|v| !v.is_null()), &tidy, HOLD_ORDER);
    c.execute(&format!("DELETE FROM [{HOLD}] WHERE [設備名]=?"), [&eq])?;
    for (i, r) in tidy.iter().enumerate() {
        let (note, material) = (txt(r.get("note")), txt(r.get("material")));
        let mut v = Map::new();
        v.insert("設備名".into(), json!(eq));
        v.insert("条件JSON".into(), json!(serde_json::to_string(&r["conditions"]).unwrap_or_default()));
        v.insert("保持方式".into(), json!(txt(r.get("hold"))));
        v.insert("備考".into(), if note.is_empty() { Value::Null } else { json!(note) });
        v.insert("フィンガー材質".into(), if material.is_empty() { Value::Null } else { json!(material) });
        v.insert("列JSON".into(), json!(cj));
        v.insert("表示順".into(), json!((i as i64 + 1) * 10));
        v.insert("有効".into(), json!(-1));
        t.insert(c, &v, uid)?;
    }
    Ok(tidy.len())
}

// ---- 口（HTTP） ----------------------------------------------------------------------------------------------------

fn standard_save(ask: &Ask, update: bool) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if update && blank(x.get("id")) {
        return Reply::json(400, &json!({"error": "更新対象IDがありません。"}));
    }
    let uid = user_id(&x);
    let endpoint = if update { "masters.bladeset_standard_update" } else { "masters.bladeset_standard_register" };
    let r = write(endpoint, &uid, |c| {
        tx(c, || standard_upsert(c, &uid, &x)).map(|(id, _)| json!({"ok": true, "id": id, "message": "刃組基準値を保存しました。"}))
    });
    reply(r, "刃組基準値の保存に失敗しました")
}

pub fn standard_register_post(ask: &Ask) -> Reply {
    standard_save(ask, false)
}

pub fn standard_update_post(ask: &Ask) -> Reply {
    standard_save(ask, true)
}

pub fn standard_delete_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if blank(x.get("id")) {
        return Reply::json(400, &json!({"error": "削除対象IDがありません。"}));
    }
    let uid = user_id(&x);
    let r = write("masters.bladeset_standard_delete", &uid, |c| {
        let id = int_of(&x["id"]).map_err(Fail::Db)?;
        tx(c, || delete_row(c, &d(STANDARD), id))
            .map(|_| json!({"ok": true, "message": "刃組基準値の登録を消しました（既定値に戻ります）。"}))
    });
    reply(r, "刃組基準値の削除に失敗しました")
}

fn rows_of(x: &Map<String, Value>) -> Option<Vec<Value>> {
    x.get("rows").and_then(Value::as_array).cloned()
}

fn no_rows() -> Reply {
    Reply::json(400, &json!({"error": "表の行（rows）がありません。"}))
}

pub fn pick_save_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let table = txt(x.get("table"));
    let label = PICK_TABLES.iter().find(|(k, _, _)| *k == table).map_or(table.as_str(), |(_, l, _)| *l).to_string();
    let reset = x.get("reset") == Some(&Value::Bool(true));
    let rows = rows_of(&x);
    if !reset && rows.is_none() {
        return no_rows();
    }
    let uid = user_id(&x);
    let r = write("masters.bladeset_pick_save", &uid, |c| {
        if reset {
            return tx(c, || pick_reset(c, x.get("equipment"), &table))
                .map(|n| json!({"ok": true, "removed": n, "message": format!("「{label}」の表を未登録へ戻しました（今までの選び方で決めます）。")}));
        }
        tx(c, || pick_replace(c, &uid, &x, &rows.unwrap_or_default()))
            .map(|n| json!({"ok": true, "rows": n, "message": format!("「{label}」の表を保存しました（{n}行）。")}))
    });
    reply(r, "刃選択の保存に失敗しました")
}

pub fn hold_save_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let reset = x.get("reset") == Some(&Value::Bool(true));
    let rows = rows_of(&x);
    if !reset && rows.is_none() {
        return no_rows();
    }
    let uid = user_id(&x);
    let r = write("masters.bladeset_hold_save", &uid, |c| {
        if reset {
            return tx(c, || hold_reset(c, x.get("equipment"))).map(|n| {
                json!({"ok": true, "rows": 0, "removed": n, "message": "保持方式の表を未登録へ戻しました（表は空です。どの作業もゴムリングになります）。"})
            });
        }
        tx(c, || hold_replace(c, &uid, &x, &rows.unwrap_or_default()))
            .map(|n| json!({"ok": true, "rows": n, "message": format!("保持方式の条件表を保存しました（{n}行）。")}))
    });
    reply(r, "保持方式マスタの保存に失敗しました")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::sqlfn::register(&c).unwrap();
        c
    }

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    #[test]
    fn 基準値は1設備1行で渡した鍵だけ書く() {
        let c = db();
        let (id, made) = standard_upsert(
            &c,
            "u",
            &obj(json!({"equipment": "SL1", "arborLen": "1600", "canNakanuki": "できない", "viewDatumPos": "LEFT"})),
        )
        .unwrap();
        assert!(made);
        let (id2, made2) = standard_upsert(&c, "u", &obj(json!({"equipment": "ｓｌ1", "gapMax": 4}))).unwrap();
        assert_eq!((id, made2), (id2, false));
        let r = d(STANDARD).get(&c, &json!(id)).unwrap().unwrap();
        assert_eq!(r["アーバー有効長"], json!(1600.0));
        assert_eq!(r["中抜き可"], json!(0));
        assert_eq!(r["図の基準原点の位置"], json!("左"));
        assert_eq!(r["刃間隙間上限"], json!(4.0));
        assert!(standard_upsert(&c, "u", &obj(json!({"equipment": "*"}))).is_err());
    }

    #[test]
    fn 刃選択は丸ごと置き換え既定行を最後に1つ() {
        let c = db();
        let rows = vec![
            json!({"conditions": [], "answer": "通常刃"}),
            json!({"conditions": [{"field": "thickness", "op": "ge", "value": "2"}], "answer": "専用刃", "group": "B", "note": "x"}),
            // カテゴリの表は自分の答え（category）を条件に持てない → 条件が消え、最後の条件なしの行として既定になる
            json!({"conditions": [{"field": "category", "op": "eq", "value": "a"}], "answer": "専用刃"}),
        ];
        let x = obj(json!({"equipment": "SL1", "table": "category"}));
        assert_eq!(pick_replace(&c, "u", &x, &rows).unwrap(), 2);
        let got = d(PICK).fetch(&c, "", &[], None).unwrap();
        assert_eq!((got[0]["刃の組"].clone(), got[1]["答え"].clone()), (json!("B"), json!("専用刃")));
        assert_eq!(pick_reset(&c, Some(&json!("SL1")), "category").unwrap(), 2);
        assert!(pick_replace(&c, "u", &obj(json!({"equipment": "SL1", "table": "hold"})), &[]).is_err());
    }

    #[test]
    fn 保持方式は知らない字をゴムリングへ材質はフィンガーだけ() {
        let c = db();
        let rows = vec![
            json!({"conditions": [{"field": "thickness", "op": "lt", "value": "1"}], "hold": "フィンガー", "material": "アルミニウム"}),
            json!({"conditions": [], "hold": "なぞ", "material": "アルミニウム"}),
        ];
        assert_eq!(hold_replace(&c, "u", &obj(json!({"equipment": "SL1"})), &rows).unwrap(), 2);
        let got = d(HOLD).fetch(&c, "", &[], None).unwrap();
        assert_eq!(got[0]["フィンガー材質"], json!("アルミニウム"));
        assert_eq!(got[1]["保持方式"], json!("ゴムリング"));
        assert_eq!(got[1]["フィンガー材質"], Value::Null);
        assert_eq!(hold_reset(&c, Some(&json!("SL1"))).unwrap(), 2);
        assert!(hold_reset(&c, Some(&json!(""))).is_err());
    }
}
