//! 刃組の部材の5表（刃・刃セット・スペーサー・ゴムリング・フィンガー）を書く側（P4・§9.756）。
//!
//! **この5表を書くのはここの1か所**（読む側は Python・Rust のどちらでもよい）。Python の `repositories/bladeset_repo.py` の
//! `blade_upsert`／`spacer_upsert`／`finger_upsert`／`ring_upsert`（色そろえ・色の被り・同じ幅の2行目の断り）／`ring_color_save`／
//! `blade_set_create|rename|delete|update|reset`／`seed_standard_parts`／各 `*_delete` と、`routes/masters/bladeset_parts.py`・
//! `bladeset.py` の書く POST 15本の写し。基準値・判定表（刃選択・保持方式）は次の群（まだ Python）。
//!
//! 「掃除」（保存する値の整え方）もここが持つ: 設備は必須で「すべての設備」は断る・セット名は A〜Z の1字・刃厚と寸法は正の数・
//! 数の空欄は未設定のまま（0にしない）・渡していない項目は今の値のまま・色コードは `#rrggbb` だけ・同じ設備の同じ色は外径・内径・
//! 色コードをそろえる・ほかの色と被る名前／色／外径は断る・同じ（セット×刃厚）（色×幅）（幅×材質）の2行目は断る。
//!
//! 既知（Python と同じ答えのまま写した）: フィンガーを設備を渡さずに直すと、同じ幅・材質の重なりを**全設備**で調べる。

use crate::bladeset_log::{alive, check_equipment, int, num, same_eq, txt};
use crate::flags::{flag_of, text_or, OFF_WORDS};
use crate::master_http::{blank, body_of, int_of, reply, tx, user_id, write};
use crate::pyish::{py_g, py_str, truthy};
use crate::table_def::{Fail, TableDef};
use crate::{Ask, Reply};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use unicode_normalization::UnicodeNormalization;

pub const BLADE: &str = "刃マスタ";
pub const BLADESET: &str = "刃セットマスタ";
pub const SPACER: &str = "スペーサーマスタ";
pub const RING: &str = "ゴムリングマスタ";
pub const FINGER: &str = "フィンガーマスタ";
const PICK: &str = "刃選択マスタ";

const BLADE_GENERAL: &str = "一般";
const BLADE_MAINT: &str = "メンテナンス中";
const BLADE_SPECIAL: &str = "専用";
const BLADE_CAT_NORMAL: &str = "通常刃";
const BLADE_CAT_SPECIAL: &str = "専用刃";
const BLADE_USE_ON: &str = "使用中";
const BLADE_USE_GRIND: &str = "研磨中";
const PICK_CATEGORY: &str = "category";
const FINGER_MATERIALS: [&str; 2] = ["ベークライト", "アルミニウム"];
const FINGER_MATERIAL_DEFAULT: &str = "ベークライト";
const FINGER_SHAPE: (f64, f64, f64, f64) = (560.0, 20.0, 20.0, 6.0);
const FINGER_MAX_THICK_SEED: f64 = 0.6;
const RING_KINDS: [&str; 3] = ["ゴムリング", "潤滑リング", "スペーサー一体型"];
const RING_LUBE_HEX: &str = "#7150c4";
const RING_COLOR_TOP_OD: f64 = 322.0;
const RING_BORE: f64 = 241.0;
const RING_COLOR_CYCLE: [(&str, &str); 10] = [
    ("赤", "#d93a34"),
    ("青", "#1f6fc4"),
    ("黄", "#e8b400"),
    ("緑", "#2e9e4f"),
    ("茶", "#8a5a2b"),
    ("灰", "#9aa0a6"),
    ("橙", "#f08a1c"),
    ("黒", "#2b3038"),
    ("水", "#33bff0"),
    ("ピンク", "#f0a882"),
];
const SEED_SPACERS: [(f64, i64, &str); 26] = [
    (100.0, 30, "軽量形"),
    (50.0, 50, "軽量形"),
    (30.0, 50, "巾設定用"),
    (20.0, 60, "巾設定用"),
    (15.0, 60, "巾設定用"),
    (14.0, 60, "巾設定用"),
    (13.0, 60, "巾設定用"),
    (12.0, 60, "巾設定用"),
    (11.0, 60, "巾設定用"),
    (10.9, 40, "基準微調整用"),
    (10.8, 40, "基準微調整用"),
    (10.75, 40, "基準微調整用"),
    (10.7, 40, "基準微調整用"),
    (10.6, 40, "基準微調整用"),
    (10.5, 40, "基準微調整用"),
    (10.4, 40, "基準微調整用"),
    (10.3, 42, "基準微調整用"),
    (10.2, 42, "基準微調整用"),
    (10.1, 42, "基準微調整用"),
    (10.05, 22, "基準微調整用"),
    (10.025, 2, "基準用"),
    (10.0, 60, "巾設定用"),
    (9.0, 60, "巾設定用"),
    (8.0, 60, "巾設定用"),
    (7.0, 60, "巾設定用"),
    (6.0, 60, "巾設定用"),
];
const SEED_RING_WIDTHS: [(f64, i64); 5] = [(50.0, 50), (30.0, 40), (20.0, 40), (15.0, 30), (10.0, 30)];
const SEED_BLADE_GROUPS: [&str; 3] = ["A", "B", "C"];
const SEED_BLADE_THICKNESS: [f64; 2] = [10.0, 5.0];
const SEED_BLADE_QTY: i64 = 70;
const SEED_BLADE_DIA: f64 = 318.2;
const SEED_FINGERS: [(f64, i64); 14] = [
    (10.0, 60),
    (20.0, 60),
    (21.0, 60),
    (22.0, 60),
    (23.0, 60),
    (24.0, 60),
    (25.0, 60),
    (26.0, 60),
    (27.0, 60),
    (28.0, 60),
    (29.0, 60),
    (30.0, 50),
    (50.0, 50),
    (100.0, 30),
];

/// 5表の列定義（呼び出し側の表の用意の口もこれを使う）。
pub fn def(table: &str) -> Option<TableDef> {
    let d = match table {
        BLADE => TableDef::new(
            BLADE,
            "刃ID",
            &[
                ("設備名", "TEXT"),
                ("名称", "TEXT"),
                ("組", "TEXT"),
                ("刃厚", "REAL"),
                ("現状径", "REAL"),
                ("保有枚数", "INTEGER"),
                ("下限枚数", "INTEGER"),
                ("研磨日", "TEXT"),
                ("研磨回数", "INTEGER"),
                ("状態", "TEXT"),
                ("備考", "TEXT"),
                ("表示順", "INTEGER"),
                ("有効", "INTEGER"),
            ],
            "[設備名],[表示順],[刃ID]",
        ),
        BLADESET => TableDef::new(
            BLADESET,
            "刃セットID",
            &[
                ("設備名", "TEXT"),
                ("組", "TEXT"),
                ("カテゴリ", "TEXT"),
                ("使用状態", "TEXT"),
                ("備考", "TEXT"),
                ("表示順", "INTEGER"),
                ("有効", "INTEGER"),
            ],
            "[設備名],[組],[刃セットID]",
        ),
        SPACER => TableDef::new(
            SPACER,
            "スペーサーID",
            &[
                ("設備名", "TEXT"),
                ("寸法", "REAL"),
                ("保有枚数", "INTEGER"),
                ("下限枚数", "INTEGER"),
                ("用途", "TEXT"),
                ("備考", "TEXT"),
                ("表示順", "INTEGER"),
                ("有効", "INTEGER"),
            ],
            "[設備名],[寸法] DESC,[スペーサーID]",
        ),
        RING => TableDef::new(
            RING,
            "ゴムリングID",
            &[
                ("設備名", "TEXT"),
                ("色名", "TEXT"),
                ("色コード", "TEXT"),
                ("外径", "REAL"),
                ("内径", "REAL"),
                ("幅", "REAL"),
                ("保有本数", "INTEGER"),
                ("下限本数", "INTEGER"),
                ("潤滑リング", "INTEGER"),
                ("スペーサー一体型", "INTEGER"),
                ("備考", "TEXT"),
                ("表示順", "INTEGER"),
                ("有効", "INTEGER"),
            ],
            "[設備名],[外径] DESC,[幅] DESC,[ゴムリングID]",
        ),
        FINGER => TableDef::new(
            FINGER,
            "フィンガーID",
            &[
                ("設備名", "TEXT"),
                ("名称", "TEXT"),
                ("幅", "REAL"),
                ("保有本数", "INTEGER"),
                ("下限本数", "INTEGER"),
                ("適用板厚上限", "REAL"),
                ("全長", "REAL"),
                ("厚み", "REAL"),
                ("研削長", "REAL"),
                ("研削量", "REAL"),
                ("備考", "TEXT"),
                ("表示順", "INTEGER"),
                ("有効", "INTEGER"),
                ("フィンガー材質", "TEXT"),
            ],
            "[設備名],[表示順],[幅] DESC,[フィンガーID]",
        ),
        _ => return None,
    };
    Some(d.expect("刃組の部材の列定義"))
}

fn d(table: &str) -> TableDef {
    def(table).expect("既知の表")
}

// ---- 整え方（掃除） ------------------------------------------------------------------------------------------------

pub(crate) fn get<'a>(x: &'a Map<String, Value>, k: &str) -> Option<&'a Value> {
    x.get(k).filter(|v| !v.is_null())
}

fn has(x: &Map<String, Value>, k: &str) -> bool {
    get(x, k).is_some()
}

/// `int(v) if str(v or '').strip() else None`（行のID。読めなければ断る）。
pub(crate) fn row_id(x: &Map<String, Value>, k: &str) -> Result<Option<i64>, Fail> {
    match get(x, k) {
        None => Ok(None),
        Some(v) if blank(Some(v)) => Ok(None),
        Some(v) => int_of(v).map(Some).map_err(Fail::Value),
    }
}

fn enabled_of(x: &Map<String, Value>) -> Option<bool> {
    flag_of(&text_or(x, "enabled"), OFF_WORDS)
}

fn flag_val(v: Option<bool>) -> Option<Value> {
    v.map(|b| json!(if b { -1 } else { 0 }))
}

fn put_opt(vals: &mut Map<String, Value>, k: &str, v: Option<Value>) {
    if let Some(v) = v {
        vals.insert(k.to_string(), v);
    }
}

fn some_str(s: String) -> Option<Value> {
    if s.is_empty() {
        None
    } else {
        Some(json!(s))
    }
}

/// 保存する設備名。**新規は必須、更新は渡されたときだけ書く**。
fn equipment_for(id: Option<i64>, equipment: Option<&Value>) -> Result<Option<String>, Fail> {
    if id.is_none() || !blank(equipment) {
        Ok(Some(check_equipment(equipment)?))
    } else {
        Ok(None)
    }
}

/// セット名を A〜Z の1字へ（全角・小文字も読む）。
fn blade_set_name(v: Option<&Value>) -> Result<String, Fail> {
    let t: String = txt(v).nfkc().collect::<String>().to_uppercase();
    if t.chars().count() == 1 && t.chars().all(|c| c.is_ascii_uppercase()) {
        Ok(t)
    } else {
        Err(Fail::Value("セット名は A〜Z から1字選んでください。".into()))
    }
}

fn finger_material(v: Option<&Value>) -> String {
    let t = txt(v);
    if FINGER_MATERIALS.contains(&t.as_str()) {
        t
    } else {
        FINGER_MATERIAL_DEFAULT.to_string()
    }
}

fn finger_label(material: &str, width: Option<f64>) -> String {
    match width {
        Some(w) => format!("{material} {}", py_g(w)),
        None => material.to_string(),
    }
}

fn hex_norm(v: &str) -> String {
    let t = v.trim().to_lowercase();
    let ok = t.len() == 7 && t.starts_with('#') && t[1..].chars().all(|c| c.is_ascii_hexdigit());
    if ok {
        t
    } else {
        String::new()
    }
}

/// 外径から色名・色コードを引く（マスタに無い径でも必ず答える）。
fn ring_color_of(od: Option<f64>) -> (String, String) {
    match od {
        None => (String::new(), "#8d97a6".into()),
        Some(n) => {
            let i = ((RING_COLOR_TOP_OD - n).round_ties_even() as i64).rem_euclid(RING_COLOR_CYCLE.len() as i64) as usize;
            (RING_COLOR_CYCLE[i].0.to_string(), RING_COLOR_CYCLE[i].1.to_string())
        }
    }
}

fn ring_tone(hex: &str, lube: bool) -> String {
    let h = hex_norm(hex);
    if !h.is_empty() {
        h
    } else if lube {
        RING_LUBE_HEX.to_string()
    } else {
        String::new()
    }
}

// ---- 読む（書くために要る分だけ） -----------------------------------------------------------------------------------

type Row = Map<String, Value>;

/// 表の行（設備で絞るのは `equipment` が `Some` のときだけ・空の設備名は誰とも合わない）。
fn rows(c: &Connection, table: &str, equipment: Option<&str>, with_disabled: bool) -> Result<Vec<Row>, Fail> {
    Ok(d(table)
        .fetch(c, "", &[], None)?
        .into_iter()
        .filter(|r| (with_disabled || alive(r.get("有効"))) && equipment.is_none_or(|e| same_eq(&txt(r.get("設備名")), e)))
        .collect())
}

fn id_of(r: &Row, key: &str) -> i64 {
    r.get(key).and_then(Value::as_i64).unwrap_or(0)
}

fn ensure_all(c: &Connection) -> Result<(), Fail> {
    for t in [BLADE, BLADESET, SPACER, RING, FINGER] {
        d(t).ensure(c)?;
    }
    Ok(())
}

pub fn is_ready(c: &Connection, table: &str) -> Result<bool, Fail> {
    let Some(t) = def(table) else {
        return Err(Fail::Value(format!("知らない表です: {table}")));
    };
    if !t.exists(c)? {
        return Ok(false);
    }
    let have = crate::master::columns(c, table)?;
    Ok(t.all_names().iter().all(|n| have.contains(n)))
}

pub fn ensure(c: &Connection, table: &str) -> Result<bool, Fail> {
    let Some(t) = def(table) else {
        return Err(Fail::Value(format!("知らない表です: {table}")));
    };
    if t.exists(c)? {
        t.add_missing(c)?;
        Ok(false)
    } else {
        t.create(c)?;
        Ok(true)
    }
}

fn int_cell(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n.as_f64().map(|f| f as i64),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// その設備の表示順の最大＋10。
fn next_order(c: &Connection, t: &TableDef, equipment: &str) -> Result<i64, Fail> {
    let mut top = 0;
    for r in t.fetch(c, "", &[], None)? {
        if !same_eq(&txt(r.get("設備名")), equipment) {
            continue;
        }
        if let Some(n) = int_cell(r.get("表示順")) {
            top = top.max(n);
        }
    }
    Ok(top + 10)
}

/// `vals` の鍵だけを書く（渡していない列は今の値のまま）。戻りは（行のID・新しく作ったか）。
pub(crate) fn put(
    c: &Connection,
    t: &TableDef,
    id: Option<i64>,
    mut vals: Map<String, Value>,
    uid: &str,
    equipment: &str,
) -> Result<(i64, bool), Fail> {
    t.ensure(c)?;
    if let Some(id) = id {
        if t.get(c, &json!(id))?.is_none() {
            return Err(Fail::Value("指定の行が見つかりません。".into()));
        }
        t.update(c, &json!(id), &vals, uid)?;
        return Ok((id, false));
    }
    if t.columns.iter().any(|(n, _)| n == "表示順") && !vals.contains_key("表示順") {
        vals.insert("表示順".into(), json!(next_order(c, t, equipment)?));
    }
    vals.entry("有効").or_insert(json!(-1));
    Ok((t.insert(c, &vals, uid)?, true))
}

pub(crate) fn delete_row(c: &Connection, t: &TableDef, id: i64) -> Result<usize, Fail> {
    t.ensure(c)?;
    Ok(c.execute(&format!("DELETE FROM [{}] WHERE [{}]=?", t.table, t.key), [id])?)
}

// ---- 刃 ------------------------------------------------------------------------------------------------------------

fn blade_key_guard(c: &Connection, equipment: &str, group: &str, thickness: f64, blade_id: Option<i64>) -> Result<(), Fail> {
    for r in rows(c, BLADE, Some(equipment), true)? {
        let th = num(r.get("刃厚"));
        if Some(id_of(&r, "刃ID")) != blade_id && txt(r.get("組")) == group && th.is_some_and(|t| (t - thickness).abs() < 1e-9) {
            return Err(Fail::Value(format!(
                "セット {group} の刃厚 {}mm はもう登録されています。径・枚数はその行で直してください。",
                py_g(thickness)
            )));
        }
    }
    Ok(())
}

/// 刃1種類を書く。**見分けるのは設備＋セット＋刃厚**（同じ3つの2行目は断る）。
pub fn blade_upsert(c: &Connection, uid: &str, x: &Map<String, Value>) -> Result<(i64, bool), Fail> {
    ensure_all(c)?;
    let bid = row_id(x, "id")?;
    let eq = equipment_for(bid, get(x, "equipment"))?;
    let t = d(BLADE);
    let cur = match bid {
        Some(b) => Some(t.get(c, &json!(b))?.ok_or_else(|| Fail::Value("指定の行が見つかりません。".into()))?),
        None => None,
    };
    let group = if has(x, "group") { Some(blade_set_name(get(x, "group"))?) } else { cur.as_ref().map(|r| txt(r.get("組"))) };
    let Some(g) = group else {
        return Err(Fail::Value("セット名（A〜Z）を選んでください。".into()));
    };
    let th = if has(x, "thickness") { num(get(x, "thickness")) } else { cur.as_ref().and_then(|r| num(r.get("刃厚"))) };
    let th = match th {
        Some(t) if t > 0.0 => t,
        _ => return Err(Fail::Value("刃厚（mm）を入力してください。".into())),
    };
    let guard_eq = eq.clone().unwrap_or_else(|| cur.as_ref().map(|r| txt(r.get("設備名"))).unwrap_or_default());
    blade_key_guard(c, &guard_eq, &g, th, bid)?;
    let mut vals = Map::new();
    put_opt(&mut vals, "設備名", eq.clone().map(|e| json!(e)));
    if has(x, "group") {
        vals.insert("組".into(), json!(g));
    }
    if has(x, "thickness") {
        vals.insert("刃厚".into(), json!(th));
    }
    put_opt(&mut vals, "現状径", num(get(x, "currentDia")).map(|n| json!(n)));
    put_opt(&mut vals, "保有枚数", int(get(x, "qty")).map(|n| json!(n)));
    if has(x, "lastGrind") {
        vals.insert("研磨日".into(), json!(txt(get(x, "lastGrind"))));
    }
    put_opt(&mut vals, "研磨回数", int(get(x, "grindCount")).map(|n| json!(n)));
    if has(x, "note") {
        vals.insert("備考".into(), json!(txt(get(x, "note"))));
    }
    put_opt(&mut vals, "表示順", int(get(x, "order")).map(|n| json!(n)));
    put_opt(&mut vals, "有効", flag_val(enabled_of(x)));
    let eq_for_order = eq.unwrap_or_else(|| txt(get(x, "equipment")));
    put(c, &t, bid, vals, uid, &eq_for_order)
}

// ---- スペーサー ----------------------------------------------------------------------------------------------------

pub fn spacer_upsert(c: &Connection, uid: &str, x: &Map<String, Value>) -> Result<(i64, bool), Fail> {
    ensure_all(c)?;
    let sid = row_id(x, "id")?;
    let eq = equipment_for(sid, get(x, "equipment"))?;
    let sz = num(get(x, "size"));
    if sid.is_none() && sz.is_none_or(|s| s <= 0.0) {
        return Err(Fail::Value("スペーサーの寸法（mm）を入力してください。".into()));
    }
    let mut vals = Map::new();
    put_opt(&mut vals, "設備名", eq.clone().map(|e| json!(e)));
    put_opt(&mut vals, "寸法", sz.map(|n| json!(n)));
    put_opt(&mut vals, "保有枚数", int(get(x, "qty")).map(|n| json!(n)));
    put_opt(&mut vals, "用途", some_str(txt(get(x, "use"))));
    put_opt(&mut vals, "備考", some_str(txt(get(x, "note"))));
    put_opt(&mut vals, "表示順", int(get(x, "order")).map(|n| json!(n)));
    put_opt(&mut vals, "有効", flag_val(enabled_of(x)));
    let eq_for_order = eq.unwrap_or_else(|| txt(get(x, "equipment")));
    put(c, &d(SPACER), sid, vals, uid, &eq_for_order)
}

// ---- フィンガー ----------------------------------------------------------------------------------------------------

/// 1本を見分けるのは**設備＋幅＋材質**（名称は持たない）。
pub fn finger_upsert(c: &Connection, uid: &str, x: &Map<String, Value>) -> Result<(i64, bool), Fail> {
    ensure_all(c)?;
    let fid = row_id(x, "id")?;
    let eq = equipment_for(fid, get(x, "equipment"))?;
    let material = get(x, "material");
    if material.is_some() && !txt(material).is_empty() && !FINGER_MATERIALS.contains(&txt(material).as_str()) {
        return Err(Fail::Value(format!("フィンガー材質は「{}」のどれかです。", FINGER_MATERIALS.join("」「"))));
    }
    let mat = if material.is_some() || fid.is_none() { Some(finger_material(material)) } else { None };
    if fid.is_none() && num(get(x, "width")).is_none() {
        return Err(Fail::Value("フィンガーの幅を入力してください。".into()));
    }
    let t = d(FINGER);
    let cur = match fid {
        Some(f) => t.get(c, &json!(f))?,
        None => None,
    };
    let w_now = if has(x, "width") { num(get(x, "width")) } else { cur.as_ref().and_then(|r| num(r.get("幅"))) };
    let m_now = mat.clone().unwrap_or_else(|| match &cur {
        Some(r) => finger_material(r.get("フィンガー材質")),
        None => FINGER_MATERIAL_DEFAULT.to_string(),
    });
    for r in rows(c, FINGER, eq.as_deref(), true)? {
        if Some(id_of(&r, "フィンガーID")) != fid && num(r.get("幅")) == w_now && finger_material(r.get("フィンガー材質")) == m_now
        {
            return Err(Fail::Value(format!(
                "同じ幅・材質のフィンガー（{}）がこの設備に登録済みです。本数はその行で直してください。",
                finger_label(&m_now, w_now)
            )));
        }
    }
    let mut vals = Map::new();
    put_opt(&mut vals, "設備名", eq.clone().map(|e| json!(e)));
    put_opt(&mut vals, "フィンガー材質", mat.map(|m| json!(m)));
    vals.insert("名称".into(), json!(finger_label(&m_now, w_now)));
    put_opt(&mut vals, "幅", num(get(x, "width")).map(|n| json!(n)));
    put_opt(&mut vals, "保有本数", int(get(x, "qty")).map(|n| json!(n)));
    put_opt(&mut vals, "適用板厚上限", num(get(x, "maxThickness")).map(|n| json!(n)));
    put_opt(&mut vals, "備考", some_str(txt(get(x, "note"))));
    put_opt(&mut vals, "表示順", int(get(x, "order")).map(|n| json!(n)));
    put_opt(&mut vals, "有効", flag_val(enabled_of(x)));
    let eq_for_order = eq.unwrap_or_else(|| txt(get(x, "equipment")));
    put(c, &t, fid, vals, uid, &eq_for_order)
}

// ---- ゴムリング ----------------------------------------------------------------------------------------------------

/// ゴムリング1行の見えている姿（色名・色コードは空なら外径から起こす）。
struct RingView {
    id: i64,
    color: String,
    hex: String,
    lube: bool,
    integ: bool,
    od: Option<f64>,
    bore: Option<f64>,
    width: Option<f64>,
}

fn ring_view(r: &Row) -> RingView {
    let od = num(r.get("外径"));
    let (auto_color, auto_hex) = ring_color_of(od);
    let lube = r.get("潤滑リング").is_some_and(truthy);
    let integ = r.get("スペーサー一体型").is_some_and(truthy) && !lube;
    let color = txt(r.get("色名"));
    let hex = txt(r.get("色コード"));
    RingView {
        id: id_of(r, "ゴムリングID"),
        color: if !color.is_empty() {
            color
        } else if lube {
            "潤滑".into()
        } else {
            auto_color
        },
        hex: if !hex.is_empty() {
            hex
        } else if lube {
            String::new()
        } else {
            auto_hex
        },
        lube,
        integ,
        od,
        bore: num(r.get("内径")),
        width: num(r.get("幅")),
    }
}

fn ring_rows(c: &Connection, equipment: &str) -> Result<Vec<RingView>, Fail> {
    Ok(rows(c, RING, Some(equipment), true)?.iter().map(ring_view).collect())
}

/// その設備の「その色」がいま何ミリか。登録が無ければ None。
fn ring_color_state(c: &Connection, equipment: &str, color: &str) -> Result<Option<RingView>, Fail> {
    if color.is_empty() {
        return Ok(None);
    }
    Ok(ring_rows(c, equipment)?.into_iter().find(|r| r.color == color && r.od.is_some()))
}

struct ColorGroup {
    color: String,
    tone: String,
    od: Option<f64>,
    lube: bool,
}

/// 設備のゴムリングを色ごとにまとめる（ゴムリングは外径の大きい順・潤滑リングは後ろ）。
fn ring_groups(c: &Connection, equipment: &str) -> Result<Vec<ColorGroup>, Fail> {
    let mut groups: Vec<ColorGroup> = Vec::new();
    for r in ring_rows(c, equipment)? {
        if !groups.iter().any(|g| g.color == r.color) {
            groups.push(ColorGroup { tone: ring_tone(&r.hex, r.lube), color: r.color.clone(), od: r.od, lube: r.lube });
        }
    }
    groups
        .sort_by(|a, b| a.lube.cmp(&b.lube).then(b.od.unwrap_or(0.0).total_cmp(&a.od.unwrap_or(0.0))).then_with(|| a.color.cmp(&b.color)));
    Ok(groups)
}

struct Hard {
    color: String,
    why: &'static str,
    od: Option<f64>,
}

/// ほかの色との被り（断るもの）。同じ色名・同じ色コード・ゴムリングどうしで同じ外径。
fn ring_hard_conflicts(
    c: &Connection,
    equipment: &str,
    color: &str,
    hex: &str,
    od: Option<f64>,
    lube: bool,
    current: Option<&str>,
) -> Result<Vec<Hard>, Fail> {
    let name = color.trim();
    let hx = ring_tone(hex, lube);
    let mut hard = Vec::new();
    for g in ring_groups(c, equipment)? {
        if current.is_some_and(|cur| !cur.is_empty() && g.color == cur) {
            continue;
        }
        if !name.is_empty() && g.color == name {
            hard.push(Hard { color: g.color.clone(), why: "name", od: None });
        }
        if !hx.is_empty() && g.tone == hx {
            hard.push(Hard { color: g.color.clone(), why: "hex", od: None });
        }
        if !lube && !g.lube && matches!((od, g.od), (Some(d), Some(go)) if (go - d).abs() < 1e-6) {
            hard.push(Hard { color: g.color.clone(), why: "od", od: g.od });
        }
    }
    Ok(hard)
}

fn conflict_text(hard: &[Hard]) -> String {
    let parts: Vec<String> = hard
        .iter()
        .map(|h| {
            let word = match h.why {
                "name" => "と同じ色名です",
                "hex" => "と同じ色です",
                _ => "と同じ外径です",
            };
            let od = if h.why == "od" { format!("（{}mm）", py_g(h.od.unwrap_or(0.0))) } else { String::new() };
            format!("「{}」{word}{od}", h.color)
        })
        .collect();
    format!("{}。ほかの色と被らない値にしてください。", parts.join("／"))
}

fn ring_width_guard(c: &Connection, equipment: &str, color: &str, width: Option<f64>, ring_id: Option<i64>) -> Result<(), Fail> {
    let (Some(w), false) = (width, color.trim().is_empty()) else {
        return Ok(());
    };
    for r in ring_rows(c, equipment)? {
        if Some(r.id) != ring_id && r.color == color.trim() && r.width == Some(w) {
            return Err(Fail::Value(format!(
                "「{}」の幅 {}mm はもう登録されています。本数はその行で直してください。",
                color.trim(),
                py_g(w)
            )));
        }
    }
    Ok(())
}

/// 同じ（設備, 色名）の行を、いま書いた行の外径・内径・色コードへそろえる。そろえた行数を返す。
fn align_ring_color(c: &Connection, ring_id: i64, uid: &str) -> Result<usize, Fail> {
    let t = d(RING);
    let Some(row) = t.get(c, &json!(ring_id))? else {
        return Ok(0);
    };
    let (eq, name) = (txt(row.get("設備名")), txt(row.get("色名")));
    if name.is_empty() {
        return Ok(0);
    }
    let (od, bore, tint) = (num(row.get("外径")), num(row.get("内径")), txt(row.get("色コード")));
    let mut n = 0;
    for raw in t.fetch(c, "", &[], None)? {
        let rid = id_of(&raw, "ゴムリングID");
        if rid == ring_id || !same_eq(&txt(raw.get("設備名")), &eq) || txt(raw.get("色名")) != name {
            continue;
        }
        if num(raw.get("外径")) == od && num(raw.get("内径")) == bore && txt(raw.get("色コード")) == tint {
            continue;
        }
        let mut v = Map::new();
        v.insert("外径".into(), od.map_or(Value::Null, |n| json!(n)));
        v.insert("内径".into(), bore.map_or(Value::Null, |n| json!(n)));
        v.insert("色コード".into(), json!(tint));
        t.update(c, &json!(rid), &v, uid)?;
        n += 1;
    }
    Ok(n)
}

/// ゴムリング用の引数（`lube`／`integ` は渡していなければ None＝触らない）。
pub struct RingKind {
    pub lube: Option<bool>,
    pub integ: Option<bool>,
}

/// 種類の呼び名（`kind`）があればそれ、無ければ前の `lube`／`lubeText`。
pub fn ring_kind_of(x: &Map<String, Value>) -> Result<RingKind, Fail> {
    if truthy(x.get("kind").unwrap_or(&Value::Null)) {
        let k = txt(x.get("kind"));
        if !RING_KINDS.contains(&k.as_str()) {
            return Err(Fail::Value(format!("種類は「{}」のどれかです。", RING_KINDS.join("」「"))));
        }
        return Ok(RingKind { lube: Some(k == RING_KINDS[1]), integ: Some(k == RING_KINDS[2]) });
    }
    let mut off: Vec<&str> = OFF_WORDS.to_vec();
    off.push(RING_KINDS[0]);
    Ok(RingKind { lube: flag_of(&text_or(x, "lube"), &off), integ: None })
}

/// ゴムリングを1本（＝色×幅）書く。戻りは（行のID・新しく作ったか・そろえた行数）。
pub fn ring_upsert(c: &Connection, uid: &str, x: &Map<String, Value>, kind: &RingKind) -> Result<(i64, bool, usize), Fail> {
    ensure_all(c)?;
    let rid = row_id(x, "id")?;
    let eq = equipment_for(rid, get(x, "equipment"))?;
    let w = num(get(x, "width"));
    let mut name = txt(get(x, "color"));
    let hex_in = txt(get(x, "hex"));
    let mut tint = hex_norm(&hex_in);
    if !hex_in.is_empty() && tint.is_empty() {
        return Err(Fail::Value("色コードは #rrggbb の形で入力してください（例: #c0392b）。".into()));
    }
    let mut lube = kind.lube;
    let mut integ = kind.integ;
    if lube == Some(true) && name.is_empty() && rid.is_none() {
        name = "潤滑".into();
    }
    if rid.is_none() {
        if w.is_none_or(|w| w <= 0.0) {
            return Err(Fail::Value("ゴムリングの幅（mm）を入力してください。".into()));
        }
        if name.is_empty() {
            return Err(Fail::Value("ゴムリングの色名を入力してください（現場はこの色で1本を見分けます）。".into()));
        }
    }
    let t = d(RING);
    let cur = match rid {
        Some(r) => t.get(c, &json!(r))?,
        None => None,
    };
    let lookup_eq = eq.clone().unwrap_or_else(|| cur.as_ref().map(|r| txt(r.get("設備名"))).unwrap_or_default());
    let lookup_name = if !name.is_empty() { name.clone() } else { cur.as_ref().map(|r| txt(r.get("色名"))).unwrap_or_default() };
    let known = if lookup_name.is_empty() { None } else { ring_color_state(c, &lookup_eq, &lookup_name)? };
    let mut diameter = num(get(x, "od"));
    let mut inner = num(get(x, "bore"));
    if let Some(k) = &known {
        if lube.is_none() && rid.is_none() {
            lube = Some(k.lube);
        }
        if integ.is_none() && rid.is_none() {
            integ = Some(k.integ);
        }
    }
    let is_lube = match lube {
        Some(b) => b,
        None => cur.as_ref().is_some_and(|r| r.get("潤滑リング").is_some_and(truthy)),
    };
    if let Some(k) = &known {
        if diameter.is_none() {
            diameter = k.od;
        }
        if inner.is_none() {
            inner = k.bore;
        }
        if tint.is_empty() && (k.lube || !is_lube) {
            tint = k.hex.clone();
        }
    } else if tint.is_empty() && diameter.is_some() && lube != Some(true) {
        tint = ring_color_of(diameter).1;
    }
    let name_for_check = if !name.is_empty() { name.clone() } else { lookup_name.clone() };
    let hard = ring_hard_conflicts(
        c,
        &lookup_eq,
        &name_for_check,
        &tint,
        diameter,
        is_lube,
        if known.is_some() { Some(lookup_name.as_str()) } else { None },
    )?;
    if !hard.is_empty() {
        return Err(Fail::Value(conflict_text(&hard)));
    }
    ring_width_guard(c, &lookup_eq, &name_for_check, w, rid)?;
    let mut vals = Map::new();
    put_opt(&mut vals, "設備名", eq.clone().map(|e| json!(e)));
    put_opt(&mut vals, "色名", some_str(name.clone()));
    put_opt(&mut vals, "色コード", some_str(tint.clone()));
    put_opt(&mut vals, "外径", diameter.map(|n| json!(n)));
    put_opt(&mut vals, "内径", inner.map(|n| json!(n)));
    put_opt(&mut vals, "幅", w.map(|n| json!(n)));
    put_opt(&mut vals, "保有本数", int(get(x, "qty")).map(|n| json!(n)));
    put_opt(&mut vals, "備考", some_str(txt(get(x, "note"))));
    put_opt(&mut vals, "表示順", int(get(x, "order")).map(|n| json!(n)));
    put_opt(&mut vals, "潤滑リング", flag_val(lube));
    put_opt(&mut vals, "スペーサー一体型", integ.map(|i| json!(if i && lube != Some(true) { -1 } else { 0 })));
    put_opt(&mut vals, "有効", flag_val(enabled_of(x)));
    let eq_for_order = eq.unwrap_or_else(|| txt(get(x, "equipment")));
    let (id, created) = put(c, &t, rid, vals, uid, &eq_for_order)?;
    let aligned = align_ring_color(c, id, uid)?;
    Ok((id, created, aligned))
}

/// 色1つを書く。`current` があれば**その色の行すべて**を直す（名前を変えるときも）。無ければ新しい色を `widths` で作る。
pub fn ring_color_save(c: &Connection, uid: &str, x: &Map<String, Value>) -> Result<Value, Fail> {
    ensure_all(c)?;
    let eq = check_equipment(get(x, "equipment"))?;
    let name = txt(get(x, "color"));
    let hex_in = txt(get(x, "hex"));
    let hx = hex_norm(&hex_in);
    let od = num(get(x, "od"));
    let bore = num(get(x, "bore"));
    let lube = truthy(x.get("lube").unwrap_or(&Value::Null));
    let integ = truthy(x.get("integ").unwrap_or(&Value::Null));
    let current = txt(get(x, "current"));
    if name.is_empty() {
        return Err(Fail::Value("色名を入力してください（現場はこの名前で呼びます）。".into()));
    }
    if !hex_in.is_empty() && hx.is_empty() {
        return Err(Fail::Value("色は #rrggbb の形で指定してください。".into()));
    }
    let Some(dia) = od.filter(|d| *d > 0.0) else {
        return Err(Fail::Value("外径（mm）を入力してください。".into()));
    };
    if bore.is_some_and(|b| b >= dia) {
        return Err(Fail::Value("内径は外径より小さくしてください。".into()));
    }
    let hard = ring_hard_conflicts(c, &eq, &name, &hx, Some(dia), lube, if current.is_empty() { None } else { Some(current.as_str()) })?;
    if !hard.is_empty() {
        return Err(Fail::Value(conflict_text(&hard)));
    }
    if truthy(x.get("current").unwrap_or(&Value::Null)) {
        let mine: Vec<RingView> = ring_rows(c, &eq)?.into_iter().filter(|r| r.color == current).collect();
        if mine.is_empty() {
            return Err(Fail::Value("直す色が見つかりません（ほかの端末で消されたかもしれません）。".into()));
        }
        let t = d(RING);
        for r in &mine {
            let mut v = Map::new();
            v.insert("色名".into(), json!(name));
            v.insert("色コード".into(), if hx.is_empty() { Value::Null } else { json!(hx) });
            v.insert("外径".into(), json!(dia));
            v.insert("内径".into(), bore.map_or(Value::Null, |n| json!(n)));
            t.update(c, &json!(r.id), &v, uid)?;
        }
        return Ok(json!({"color": name, "rows": mine.len(), "created": 0}));
    }
    let ws: Vec<&Map<String, Value>> = x
        .get("widths")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_object).filter(|w| num(w.get("width")).is_some_and(|n| n != 0.0)).collect())
        .unwrap_or_default();
    if ws.is_empty() {
        return Err(Fail::Value("幅を1つ以上入れてください（1本は色×幅で決まります）。".into()));
    }
    let mut seen: Vec<f64> = Vec::new();
    for w in &ws {
        let n = num(w.get("width")).unwrap_or(0.0);
        if seen.contains(&n) {
            return Err(Fail::Value("同じ幅が2つあります。幅ごとに1行にしてください。".into()));
        }
        seen.push(n);
    }
    for w in &ws {
        let mut one = Map::new();
        one.insert("equipment".into(), json!(eq));
        one.insert("color".into(), json!(name));
        one.insert("hex".into(), json!(hx));
        one.insert("od".into(), json!(dia));
        if let Some(b) = bore {
            one.insert("bore".into(), json!(b));
        }
        one.insert("width".into(), w.get("width").cloned().unwrap_or(Value::Null));
        one.insert("qty".into(), w.get("qty").cloned().unwrap_or(Value::Null));
        ring_upsert(c, uid, &one, &RingKind { lube: Some(lube), integ: Some(integ && !lube) })?;
    }
    Ok(json!({"color": name, "rows": 0, "created": ws.len()}))
}

/// その色の行をすべて消す。消した行数を返す。
pub fn ring_color_delete(c: &Connection, equipment: Option<&Value>, color: &str) -> Result<usize, Fail> {
    ensure_all(c)?;
    let eq = check_equipment(equipment)?;
    let t = d(RING);
    let mine: Vec<i64> = ring_rows(c, &eq)?.into_iter().filter(|r| r.color == color.trim()).map(|r| r.id).collect();
    for id in &mine {
        delete_row(c, &t, *id)?;
    }
    Ok(mine.len())
}

// ---- 刃セット ------------------------------------------------------------------------------------------------------

fn set_stored(c: &Connection, equipment: &str, group: &str) -> Result<Option<Row>, Fail> {
    Ok(d(BLADESET).fetch(c, "", &[], None)?.into_iter().find(|r| same_eq(&txt(r.get("設備名")), equipment) && txt(r.get("組")) == group))
}

/// 刃セット（設備＋組）のカテゴリと使用状態。登録が無ければ刃の `状態` から起こした初期値。
fn blade_set_of(c: &Connection, equipment: &str, group: &str) -> Result<Value, Fail> {
    if let Some(raw) = set_stored(c, equipment, group)? {
        let cat = txt(raw.get("カテゴリ"));
        let use_ = txt(raw.get("使用状態"));
        return Ok(json!({
            "category": if [BLADE_CAT_NORMAL, BLADE_CAT_SPECIAL].contains(&cat.as_str()) { cat } else { BLADE_CAT_NORMAL.to_string() },
            "use": if [BLADE_USE_ON, BLADE_USE_GRIND].contains(&use_.as_str()) { use_ } else { BLADE_USE_ON.to_string() },
            "stored": true,
        }));
    }
    let st: Vec<String> =
        rows(c, BLADE, Some(equipment), true)?.iter().filter(|b| txt(b.get("組")) == group).map(|b| txt(b.get("状態"))).collect();
    let cat = if st.iter().any(|s| s == BLADE_SPECIAL) { BLADE_CAT_SPECIAL } else { BLADE_CAT_NORMAL };
    let use_ = if !st.is_empty() && st.iter().all(|s| s == BLADE_MAINT) { BLADE_USE_GRIND } else { BLADE_USE_ON };
    Ok(json!({"category": cat, "use": use_, "stored": false}))
}

/// 刃セットのカテゴリ・使用状態を書く（送った項目だけ）。行が無ければ作る。
pub fn blade_set_update(
    c: &Connection,
    uid: &str,
    equipment: Option<&Value>,
    group: Option<&Value>,
    category: Option<&Value>,
    use_: Option<&Value>,
) -> Result<Value, Fail> {
    ensure_all(c)?;
    let eq = check_equipment(equipment)?;
    let g = txt(group);
    if category.is_some() && ![BLADE_CAT_NORMAL, BLADE_CAT_SPECIAL].contains(&txt(category).as_str()) {
        return Err(Fail::Value(format!("カテゴリは「{BLADE_CAT_NORMAL}」「{BLADE_CAT_SPECIAL}」のどれかです。")));
    }
    if use_.is_some() && ![BLADE_USE_ON, BLADE_USE_GRIND].contains(&txt(use_).as_str()) {
        return Err(Fail::Value(format!("使用状態は「{BLADE_USE_ON}」「{BLADE_USE_GRIND}」のどれかです。")));
    }
    let now = blade_set_of(c, &eq, &g)?;
    let mut vals = Map::new();
    vals.insert("カテゴリ".into(), if category.is_some() { json!(txt(category)) } else { now["category"].clone() });
    vals.insert("使用状態".into(), if use_.is_some() { json!(txt(use_)) } else { now["use"].clone() });
    let t = d(BLADESET);
    match set_stored(c, &eq, &g)? {
        Some(raw) => {
            t.update(c, &json!(id_of(&raw, "刃セットID")), &vals, uid)?;
        }
        None => {
            vals.insert("設備名".into(), json!(eq));
            vals.insert("組".into(), json!(g));
            vals.insert("表示順".into(), json!(0));
            vals.insert("有効".into(), json!(-1));
            t.insert(c, &vals, uid)?;
        }
    }
    blade_set_of(c, &eq, &g)
}

/// 新しいセットを刃厚の行ごと作る。セット名は空いている A〜Z だけ。
pub fn blade_set_create(c: &Connection, uid: &str, x: &Map<String, Value>) -> Result<Value, Fail> {
    ensure_all(c)?;
    let eq = check_equipment(get(x, "equipment"))?;
    let g = blade_set_name(get(x, "group"))?;
    if rows(c, BLADE, Some(&eq), true)?.iter().any(|r| txt(r.get("組")) == g) {
        return Err(Fail::Value(format!("セット {g} はもうあります。別の字を選んでください。")));
    }
    let ws: Vec<&Map<String, Value>> = x
        .get("blades")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_object).filter(|b| num(b.get("thickness")).is_some_and(|n| n != 0.0)).collect())
        .unwrap_or_default();
    if ws.is_empty() {
        return Err(Fail::Value("刃厚を1つ以上入れてください（1種類は セット×刃厚 で決まります）。".into()));
    }
    let mut seen: Vec<f64> = Vec::new();
    for b in &ws {
        let n = num(b.get("thickness")).unwrap_or(0.0);
        if seen.contains(&n) {
            return Err(Fail::Value("同じ刃厚が2つあります。刃厚ごとに1行にしてください。".into()));
        }
        seen.push(n);
    }
    for b in &ws {
        let mut one = Map::new();
        one.insert("equipment".into(), json!(eq));
        one.insert("group".into(), json!(g));
        for k in ["thickness", "currentDia", "qty"] {
            one.insert(k.into(), b.get(k).cloned().unwrap_or(Value::Null));
        }
        blade_upsert(c, uid, &one)?;
    }
    if has(x, "category") || has(x, "use") {
        blade_set_update(c, uid, Some(&json!(eq)), Some(&json!(g)), get(x, "category"), get(x, "use"))?;
    }
    blade_set_of(c, &eq, &g)
}

/// 刃選択マスタ（まだ Python が書く）の行のうち、設備の中でその組を名指ししているもの（ID・表の種類）。表や列が無ければ空。
fn pick_refs(c: &Connection, equipment: &str, group: &str) -> Result<Vec<(i64, String)>, Fail> {
    let have = crate::master::columns(c, PICK)?;
    if !["刃選択ID", "設備名", "刃の組"].iter().all(|n| have.iter().any(|h| h == n)) {
        return Ok(Vec::new());
    }
    let table_col = if have.iter().any(|h| h == "表") { "[表]" } else { "NULL" };
    let mut st = c.prepare(&format!("SELECT [刃選択ID],[設備名],[刃の組],{table_col} FROM [{PICK}]"))?;
    let mut out = Vec::new();
    let mut rs = st.query([])?;
    while let Some(r) = rs.next()? {
        let id: i64 = r.get(0)?;
        let eq: Option<String> = r.get(1)?;
        let g: Option<String> = r.get(2)?;
        let table: Option<String> = r.get(3)?;
        if same_eq(eq.as_deref().unwrap_or(""), equipment) && g.as_deref().unwrap_or("").trim() == group {
            out.push((id, table.unwrap_or_default().trim().to_string()));
        }
    }
    Ok(out)
}

/// セット名を変える。刃の行・セットの行・刃選択の決まり（セットを名指しした行）を同じ字へ。変えた刃の行数を返す。
pub fn blade_set_rename(c: &Connection, uid: &str, x: &Map<String, Value>) -> Result<usize, Fail> {
    ensure_all(c)?;
    let eq = check_equipment(get(x, "equipment"))?;
    let old = txt(get(x, "group"));
    let new = blade_set_name(get(x, "rename"))?;
    if old == new {
        return Ok(0);
    }
    let have = rows(c, BLADE, Some(&eq), true)?;
    if have.iter().any(|r| txt(r.get("組")) == new) {
        return Err(Fail::Value(format!("セット {new} はもうあります。別の字を選んでください。")));
    }
    let mine: Vec<&Row> = have.iter().filter(|r| txt(r.get("組")) == old).collect();
    if mine.is_empty() {
        return Err(Fail::Value("変えるセットが見つかりません（ほかの端末で消されたかもしれません）。".into()));
    }
    let t = d(BLADE);
    for r in &mine {
        let mut v = Map::new();
        v.insert("組".into(), json!(new));
        t.update(c, &json!(id_of(r, "刃ID")), &v, uid)?;
    }
    if let Some(raw) = set_stored(c, &eq, &old)? {
        let mut v = Map::new();
        v.insert("組".into(), json!(new));
        d(BLADESET).update(c, &json!(id_of(&raw, "刃セットID")), &v, uid)?;
    }
    for (id, _t) in pick_refs(c, &eq, &old)? {
        c.execute(
            &format!("UPDATE [{PICK}] SET [刃の組]=?,[更新者ID]=?,[更新日時]=Now() WHERE [刃選択ID]=?"),
            rusqlite::params![new, uid, id],
        )?;
    }
    Ok(mine.len())
}

/// セットの登録を消して初期値へ戻す。消した行数を返す。
pub fn blade_set_reset(c: &Connection, equipment: Option<&Value>, group: Option<&Value>) -> Result<usize, Fail> {
    ensure_all(c)?;
    let eq = check_equipment(equipment)?;
    match set_stored(c, &eq, &txt(group))? {
        None => Ok(0),
        Some(raw) => Ok(delete_row(c, &d(BLADESET), id_of(&raw, "刃セットID"))?),
    }
}

/// セットを刃の行ごと消す。**刃選択の決まりが名指ししているセットは消さない**。
pub fn blade_set_delete(c: &Connection, equipment: Option<&Value>, group: Option<&Value>) -> Result<usize, Fail> {
    ensure_all(c)?;
    let eq = check_equipment(equipment)?;
    let g = txt(group);
    let refs = pick_refs(c, &eq, &g)?.into_iter().filter(|(_, t)| t == PICK_CATEGORY || t.is_empty()).count();
    if refs > 0 {
        return Err(Fail::Value(format!(
            "刃選択の「刃のカテゴリ」の表が専用刃（{g}）を{refs}行で名指ししています。先にその行の答えを変えてから消してください。"
        )));
    }
    let t = d(BLADE);
    let mine: Vec<i64> = rows(c, BLADE, Some(&eq), true)?.iter().filter(|r| txt(r.get("組")) == g).map(|r| id_of(r, "刃ID")).collect();
    for id in &mine {
        delete_row(c, &t, *id)?;
    }
    blade_set_reset(c, Some(&json!(eq)), Some(&json!(g)))?;
    Ok(mine.len())
}

// ---- 初期セット ----------------------------------------------------------------------------------------------------

/// その設備へ「図面どおりの1式」を登録する。既に1件でもあれば足さない（`replace` のときは消してから入れる）。
pub fn seed_standard_parts(c: &Connection, uid: &str, equipment: Option<&Value>, replace: bool) -> Result<Value, Fail> {
    let eq = check_equipment(equipment)?;
    ensure_all(c)?;
    crate::bladeset_log::ensure(c, "台車マスタ")?;
    let mut made = (0usize, 0usize, 0usize, 0usize);
    let mut have = [
        rows(c, BLADE, Some(&eq), true)?,
        rows(c, SPACER, Some(&eq), true)?,
        rows(c, RING, Some(&eq), true)?,
        rows(c, FINGER, Some(&eq), true)?,
    ];
    if replace {
        for (i, (table, key)) in
            [(BLADE, "刃ID"), (SPACER, "スペーサーID"), (RING, "ゴムリングID"), (FINGER, "フィンガーID")].iter().enumerate()
        {
            for r in &have[i] {
                delete_row(c, &d(table), id_of(r, key))?;
            }
            have[i].clear();
        }
    }
    let mut order = 0;
    if have[0].is_empty() {
        let t = d(BLADE);
        for g in SEED_BLADE_GROUPS {
            for tk in SEED_BLADE_THICKNESS {
                order += 10;
                let mut v = Map::new();
                v.insert("設備名".into(), json!(eq));
                v.insert("組".into(), json!(g));
                v.insert("刃厚".into(), json!(tk));
                v.insert("現状径".into(), json!(SEED_BLADE_DIA));
                v.insert("保有枚数".into(), json!(SEED_BLADE_QTY));
                v.insert("状態".into(), json!(BLADE_GENERAL));
                v.insert("表示順".into(), json!(order));
                v.insert("有効".into(), json!(-1));
                t.insert(c, &v, uid)?;
                made.0 += 1;
            }
        }
    }
    if have[1].is_empty() {
        let t = d(SPACER);
        order = 0;
        for (sz, qty, use_) in SEED_SPACERS {
            order += 10;
            let mut v = Map::new();
            v.insert("設備名".into(), json!(eq));
            v.insert("寸法".into(), json!(sz));
            v.insert("保有枚数".into(), json!(qty));
            v.insert("用途".into(), json!(use_));
            v.insert("表示順".into(), json!(order));
            v.insert("有効".into(), json!(-1));
            t.insert(c, &v, uid)?;
            made.1 += 1;
        }
    }
    if have[2].is_empty() {
        let t = d(RING);
        order = 0;
        for (i, (color, tint)) in RING_COLOR_CYCLE.iter().enumerate() {
            let od = RING_COLOR_TOP_OD - i as f64;
            for (width, qty) in SEED_RING_WIDTHS {
                order += 10;
                let mut v = Map::new();
                v.insert("設備名".into(), json!(eq));
                v.insert("色名".into(), json!(color));
                v.insert("色コード".into(), json!(tint));
                v.insert("外径".into(), json!(od));
                v.insert("内径".into(), json!(RING_BORE));
                v.insert("幅".into(), json!(width));
                v.insert("保有本数".into(), json!(qty));
                v.insert("潤滑リング".into(), json!(0));
                v.insert("表示順".into(), json!(order));
                v.insert("有効".into(), json!(-1));
                t.insert(c, &v, uid)?;
                made.2 += 1;
            }
        }
        order += 10;
        let mut v = Map::new();
        v.insert("設備名".into(), json!(eq));
        v.insert("色名".into(), json!("潤滑"));
        v.insert("色コード".into(), Value::Null);
        v.insert("外径".into(), json!(270.0));
        v.insert("内径".into(), json!(240.0));
        v.insert("幅".into(), json!(10.0));
        v.insert("保有本数".into(), json!(80));
        v.insert("潤滑リング".into(), json!(-1));
        v.insert("表示順".into(), json!(order));
        v.insert("有効".into(), json!(-1));
        t.insert(c, &v, uid)?;
        made.2 += 1;
    }
    if have[3].is_empty() {
        let t = d(FINGER);
        order = 0;
        for (width, qty) in SEED_FINGERS {
            order += 10;
            let mut v = Map::new();
            v.insert("設備名".into(), json!(eq));
            v.insert("名称".into(), json!(finger_label(FINGER_MATERIAL_DEFAULT, Some(width))));
            v.insert("フィンガー材質".into(), json!(FINGER_MATERIAL_DEFAULT));
            v.insert("幅".into(), json!(width));
            v.insert("保有本数".into(), json!(qty));
            v.insert("適用板厚上限".into(), json!(FINGER_MAX_THICK_SEED));
            v.insert("全長".into(), json!(FINGER_SHAPE.0));
            v.insert("厚み".into(), json!(FINGER_SHAPE.1));
            v.insert("研削長".into(), json!(FINGER_SHAPE.2));
            v.insert("研削量".into(), json!(FINGER_SHAPE.3));
            v.insert("表示順".into(), json!(order));
            v.insert("有効".into(), json!(-1));
            t.insert(c, &v, uid)?;
            made.3 += 1;
        }
    }
    // 台車（刃組ガイダンスを使う設備＝台車が要る）。`replace` でも消さない・2度押しても増えない。
    let carriage = crate::bladeset_log::carriage_seed(c, uid, &eq)?;
    Ok(json!({"blade": made.0, "spacer": made.1, "ring": made.2, "finger": made.3, "carriage": carriage}))
}

// ---- 口（HTTP） ----------------------------------------------------------------------------------------------------

fn missing_id(msg: &str) -> Reply {
    Reply::json(400, &json!({"error": msg}))
}

type Upsert = fn(&Connection, &str, &Map<String, Value>) -> Result<(i64, bool), Fail>;

fn save_post(ask: &Ask, endpoint: &str, fail: &str, done: &str, update: bool, f: Upsert) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if update && blank(x.get("id")) {
        return missing_id("更新対象IDがありません。");
    }
    let uid = user_id(&x);
    let r = write(endpoint, &uid, |c| tx(c, || f(c, &uid, &x)).map(|(id, _)| json!({"ok": true, "id": id, "message": done})));
    reply(r, fail)
}

fn delete_post(ask: &Ask, endpoint: &str, table: &str, fail: &str, done: &str) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if blank(x.get("id")) {
        return missing_id("削除対象IDがありません。");
    }
    let uid = user_id(&x);
    let r = write(endpoint, &uid, |c| {
        let id = int_of(&x["id"]).map_err(Fail::Db)?;
        tx(c, || delete_row(c, &d(table), id)).map(|_| json!({"ok": true, "message": done}))
    });
    reply(r, fail)
}

pub fn blade_register_post(ask: &Ask) -> Reply {
    save_post(ask, "masters.bladeset_blade_register", "刃マスタの保存に失敗しました", "刃を保存しました。", false, blade_upsert)
}
pub fn blade_update_post(ask: &Ask) -> Reply {
    save_post(ask, "masters.bladeset_blade_update", "刃マスタの保存に失敗しました", "刃を保存しました。", true, blade_upsert)
}
pub fn blade_delete_post(ask: &Ask) -> Reply {
    delete_post(ask, "masters.bladeset_blade_delete", BLADE, "刃マスタの削除に失敗しました", "刃を削除しました。")
}
pub fn spacer_register_post(ask: &Ask) -> Reply {
    save_post(
        ask,
        "masters.bladeset_spacer_register",
        "スペーサーマスタの保存に失敗しました",
        "スペーサーを保存しました。",
        false,
        spacer_upsert,
    )
}
pub fn spacer_update_post(ask: &Ask) -> Reply {
    save_post(
        ask,
        "masters.bladeset_spacer_update",
        "スペーサーマスタの保存に失敗しました",
        "スペーサーを保存しました。",
        true,
        spacer_upsert,
    )
}
pub fn spacer_delete_post(ask: &Ask) -> Reply {
    delete_post(ask, "masters.bladeset_spacer_delete", SPACER, "スペーサーマスタの削除に失敗しました", "スペーサーを削除しました。")
}
pub fn finger_register_post(ask: &Ask) -> Reply {
    save_post(
        ask,
        "masters.bladeset_finger_register",
        "フィンガーマスタの保存に失敗しました",
        "フィンガーを保存しました。",
        false,
        finger_upsert,
    )
}
pub fn finger_update_post(ask: &Ask) -> Reply {
    save_post(
        ask,
        "masters.bladeset_finger_update",
        "フィンガーマスタの保存に失敗しました",
        "フィンガーを保存しました。",
        true,
        finger_upsert,
    )
}
pub fn finger_delete_post(ask: &Ask) -> Reply {
    delete_post(ask, "masters.bladeset_finger_delete", FINGER, "フィンガーマスタの削除に失敗しました", "フィンガーを削除しました。")
}
pub fn ring_delete_post(ask: &Ask) -> Reply {
    delete_post(ask, "masters.bladeset_ring_delete", RING, "ゴムリングマスタの削除に失敗しました", "ゴムリングを削除しました。")
}

fn ring_save(ask: &Ask, endpoint: &str, update: bool) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if update && blank(x.get("id")) {
        return missing_id("更新対象IDがありません。");
    }
    let uid = user_id(&x);
    let r = write(endpoint, &uid, |c| {
        let kind = ring_kind_of(&x)?;
        tx(c, || ring_upsert(c, &uid, &x, &kind)).map(|(id, _, aligned)| {
            let msg = if aligned > 0 {
                format!("ゴムリングを保存しました（同じ色の {aligned} 行も外径をそろえました）。")
            } else {
                "ゴムリングを保存しました。".to_string()
            };
            json!({"ok": true, "id": id, "aligned": aligned, "message": msg})
        })
    });
    reply(r, "ゴムリングマスタの保存に失敗しました")
}

pub fn ring_register_post(ask: &Ask) -> Reply {
    ring_save(ask, "masters.bladeset_ring_register", false)
}
pub fn ring_update_post(ask: &Ask) -> Reply {
    ring_save(ask, "masters.bladeset_ring_update", true)
}

/// `POST /api/bladeset/ring-colors`（色1つの保存・`delete` で色ごと削除）。
pub fn ring_color_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let r = write("masters.bladeset_ring_color_save", &uid, |c| {
        if truthy(x.get("delete").unwrap_or(&Value::Null)) {
            let cur = txt(x.get("current"));
            return tx(c, || ring_color_delete(c, x.get("equipment"), &cur))
                .map(|n| json!({"ok": true, "removed": n, "message": format!("「{cur}」のゴムリング {n}行を消しました。")}));
        }
        tx(c, || ring_color_save(c, &uid, &x)).map(|got| {
            let rows = got["rows"].as_u64().unwrap_or(0);
            let msg = if rows > 0 {
                format!("「{}」の {rows}行（幅ぜんぶ）を直しました。", got["color"].as_str().unwrap_or(""))
            } else {
                format!("「{}」を幅 {}つで足しました。", got["color"].as_str().unwrap_or(""), got["created"])
            };
            let mut out = json!({"ok": true, "message": msg});
            if let (Some(o), Some(g)) = (out.as_object_mut(), got.as_object()) {
                for (k, v) in g {
                    o.insert(k.clone(), v.clone());
                }
            }
            out
        })
    });
    reply(r, "ゴムリングの色の保存に失敗しました")
}

/// `POST /api/bladeset/blade-sets`（セット1つへの操作）。
pub fn blade_sets_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let r = write("masters.bladeset_sets_save", &uid, |c| {
        let (eq, g) = (x.get("equipment"), x.get("group"));
        let truthy_of = |k: &str| truthy(x.get(k).unwrap_or(&Value::Null));
        if truthy_of("reset") {
            return tx(c, || blade_set_reset(c, eq, g))
                .map(|n| json!({"ok": true, "removed": n, "message": "刃セットを初期値へ戻しました。"}));
        }
        if truthy_of("create") {
            return tx(c, || blade_set_create(c, &uid, &x)).and_then(|got| {
                let name = blade_set_name(g)?;
                Ok(json!({"ok": true, "set": got, "message": format!("セット {name} を登録しました。")}))
            });
        }
        if !blank(x.get("rename")) {
            return tx(c, || blade_set_rename(c, &uid, &x)).and_then(|n| {
                let new = blade_set_name(x.get("rename"))?;
                let gs = py_str(g.unwrap_or(&Value::Null));
                Ok(json!({"ok": true, "rows": n, "message": format!("セット {gs} を {new} に変えました（刃 {n}行）。")}))
            });
        }
        if truthy_of("delete") {
            return tx(c, || blade_set_delete(c, eq, g)).map(|n| {
                let gs = py_str(g.unwrap_or(&Value::Null));
                json!({"ok": true, "removed": n, "message": format!("セット {gs} を消しました（刃 {n}行）。")})
            });
        }
        tx(c, || blade_set_update(c, &uid, eq, g, get(&x, "category"), get(&x, "use"))).map(|got| {
            let name = txt(g);
            let name = if name.is_empty() { "（組なし）".to_string() } else { name };
            json!({"ok": true, "message": format!("セット {name}を{}・{}にしました。", got["category"].as_str().unwrap_or(""), got["use"].as_str().unwrap_or("")), "set": got})
        })
    });
    reply(r, "刃セットの保存に失敗しました")
}

/// `POST /api/bladeset/seed`（図面どおりの1式を登録する）。
pub fn seed_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let r = write("masters.bladeset_seed", &uid, |c| {
        let replace = flag_of(&text_or(&x, "replace"), OFF_WORDS).unwrap_or(false);
        tx(c, || seed_standard_parts(c, &uid, x.get("equipment"), replace)).map(|made| {
            let n: u64 = ["blade", "spacer", "ring", "finger", "carriage"].iter().map(|k| made[k].as_u64().unwrap_or(0)).sum();
            let msg = if n > 0 {
                format!(
                    "初期セットを登録しました（刃 {}・スペーサー {}・ゴムリング {}・フィンガー {}・台車 {}）。",
                    made["blade"], made["spacer"], made["ring"], made["finger"], made["carriage"]
                )
            } else {
                "既に登録があるため、何も足しませんでした。".to_string()
            };
            json!({"ok": true, "made": made, "message": msg})
        })
    });
    reply(r, "初期セットの登録に失敗しました")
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

    fn count(c: &Connection, table: &str) -> i64 {
        c.query_row(&format!("SELECT COUNT(*) FROM [{table}]"), [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn blade_key_is_equipment_set_thickness() {
        let c = db();
        let (id, made) =
            blade_upsert(&c, "u", &body(json!({"equipment": "LS4", "group": "ａ", "thickness": "10", "currentDia": 318.2, "qty": 70})))
                .unwrap();
        assert!(made);
        // 同じ（設備・セット・刃厚）の2行目は断る
        assert!(blade_upsert(&c, "u", &body(json!({"equipment": "LS4", "group": "A", "thickness": 10}))).is_err());
        // 更新は渡した項目だけ・セット名の全角小文字も読む
        blade_upsert(&c, "u", &body(json!({"id": id, "currentDia": 317.9}))).unwrap();
        let (dia, qty): (f64, i64) = c.query_row("SELECT [現状径],[保有枚数] FROM [刃マスタ]", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((dia, qty), (317.9, 70));
        for bad in [
            json!({"equipment": "*", "group": "A", "thickness": 5}),
            json!({"equipment": "", "group": "A", "thickness": 5}),
            json!({"equipment": "LS4", "group": "あ", "thickness": 5}),
            json!({"equipment": "LS4", "group": "AB", "thickness": 5}),
            json!({"equipment": "LS4", "thickness": 5}),
            json!({"equipment": "LS4", "group": "A"}),
        ] {
            assert!(blade_upsert(&c, "u", &body(bad)).is_err());
        }
    }

    #[test]
    fn spacer_and_finger_rules() {
        let c = db();
        assert!(spacer_upsert(&c, "u", &body(json!({"equipment": "LS4"}))).is_err());
        let (s, _) = spacer_upsert(&c, "u", &body(json!({"equipment": "LS4", "size": 10.025, "qty": 2, "use": "基準用"}))).unwrap();
        spacer_upsert(&c, "u", &body(json!({"id": s, "qty": 3}))).unwrap();
        let q: i64 = c.query_row("SELECT [保有枚数] FROM [スペーサーマスタ]", [], |r| r.get(0)).unwrap();
        assert_eq!(q, 3);
        let (f1, _) = finger_upsert(&c, "u", &body(json!({"equipment": "LS4", "width": 20, "qty": 10}))).unwrap();
        assert!(finger_upsert(&c, "u", &body(json!({"equipment": "LS4", "width": 20, "material": "ベークライト"}))).is_err());
        finger_upsert(&c, "u", &body(json!({"equipment": "LS4", "width": 20, "qty": 4, "material": "アルミニウム"}))).unwrap();
        assert!(finger_upsert(&c, "u", &body(json!({"equipment": "LS4", "width": 30, "material": "鉄"}))).is_err());
        assert!(finger_upsert(&c, "u", &body(json!({"equipment": "LS4", "qty": 1}))).is_err());
        let name: String = c.query_row("SELECT [名称] FROM [フィンガーマスタ] WHERE [フィンガーID]=?", [f1], |r| r.get(0)).unwrap();
        assert_eq!(name, "ベークライト 20");
    }

    #[test]
    fn ring_aligns_colors_and_refuses_clashes() {
        let c = db();
        let none = RingKind { lube: None, integ: None };
        let mk = |w: i64| body(json!({"equipment": "LS4", "color": "赤", "od": 322, "bore": 241, "width": w, "qty": 5}));
        let (a, _, _) = ring_upsert(&c, "u", &mk(50), &none).unwrap();
        ring_upsert(&c, "u", &mk(30), &none).unwrap();
        // 同じ色の同じ幅の2行目は断る
        assert!(ring_upsert(&c, "u", &mk(30), &none).is_err());
        // 外径を直すと同じ色の全行がそろう
        let (_, _, aligned) = ring_upsert(&c, "u", &body(json!({"id": a, "od": 318})), &none).unwrap();
        assert_eq!(aligned, 1);
        let ods: Vec<f64> = c
            .prepare("SELECT [外径] FROM [ゴムリングマスタ]")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(ods, vec![318.0, 318.0]);
        // 別の色が同じ外径・同じ色名は断る
        assert!(ring_upsert(&c, "u", &body(json!({"equipment": "LS4", "color": "青", "od": 318, "width": 10})), &none).is_err());
        assert!(ring_upsert(&c, "u", &body(json!({"equipment": "LS4", "color": "赤", "od": 300, "width": 99})), &none).is_ok());
        // 色コードは #rrggbb だけ
        assert!(ring_upsert(&c, "u", &body(json!({"equipment": "LS4", "color": "x", "width": 10, "hex": "red;"})), &none).is_err());
        // 外径から起こした色コード（外径が322−i）
        let (_, _, _) = ring_upsert(&c, "u", &body(json!({"equipment": "LS4", "color": "新", "od": 321, "width": 10})), &none).unwrap();
        let hex: String = c.query_row("SELECT [色コード] FROM [ゴムリングマスタ] WHERE [色名]='新'", [], |r| r.get(0)).unwrap();
        assert_eq!(hex, "#1f6fc4");
    }

    #[test]
    fn ring_color_save_and_delete() {
        let c = db();
        let got = ring_color_save(&c, "u", &body(json!({"equipment": "LS4", "color": "紫", "hex": "#7b3fb0", "od": 312, "bore": 241, "widths": [{"width": 50, "qty": 5}, {"width": 30, "qty": 4}]}))).unwrap();
        assert_eq!(got, json!({"color": "紫", "rows": 0, "created": 2}));
        assert!(ring_color_save(&c, "u", &body(json!({"equipment": "LS4", "color": "緋", "hex": "#aa0011", "od": 305}))).is_err());
        assert!(ring_color_save(
            &c,
            "u",
            &body(json!({"equipment": "LS4", "color": "緋", "hex": "#aa0011", "od": 240, "bore": 241, "widths": [{"width": 10}]}))
        )
        .is_err());
        let r = ring_color_save(
            &c,
            "u",
            &body(json!({"equipment": "LS4", "color": "朱", "hex": "#e0452b", "od": 330, "bore": 241, "current": "紫"})),
        )
        .unwrap();
        assert_eq!(r["rows"], 2);
        assert_eq!(ring_color_delete(&c, Some(&json!("LS4")), "朱").unwrap(), 2);
        assert_eq!(count(&c, "ゴムリングマスタ"), 0);
    }

    #[test]
    fn blade_sets_lifecycle() {
        let c = db();
        let got = blade_set_create(&c, "u", &body(json!({"equipment": "LS4", "group": "k", "category": "専用刃", "use": "使用中", "blades": [{"thickness": 10, "currentDia": 318, "qty": 5}, {"thickness": 5}]}))).unwrap();
        assert_eq!(got, json!({"category": "専用刃", "use": "使用中", "stored": true}));
        assert!(blade_set_create(&c, "u", &body(json!({"equipment": "LS4", "group": "K", "blades": [{"thickness": 3}]}))).is_err());
        assert!(blade_set_create(&c, "u", &body(json!({"equipment": "LS4", "group": "L", "blades": []}))).is_err());
        assert!(blade_set_create(
            &c,
            "u",
            &body(json!({"equipment": "LS4", "group": "L", "blades": [{"thickness": 3}, {"thickness": 3.0}]}))
        )
        .is_err());
        assert!(blade_set_update(&c, "u", Some(&json!("LS4")), Some(&json!("K")), Some(&json!("一般")), None).is_err());
        assert_eq!(blade_set_rename(&c, "u", &body(json!({"equipment": "LS4", "group": "K", "rename": "m"}))).unwrap(), 2);
        assert!(blade_set_rename(&c, "u", &body(json!({"equipment": "LS4", "group": "M", "rename": "M"}))).unwrap() == 0);
        // 刃選択（Python が書く表）が名指ししているセットは消さず、組の字も追従する
        c.execute_batch(
            "CREATE TABLE [刃選択マスタ] ([刃選択ID] INTEGER PRIMARY KEY, [設備名] TEXT, [表] TEXT, [刃の組] TEXT, [有効] INTEGER, [更新者ID] TEXT, [更新日時] TEXT);
             INSERT INTO [刃選択マスタ] VALUES (1,'LS4','category','M',-1,NULL,NULL);",
        )
        .unwrap();
        assert!(blade_set_delete(&c, Some(&json!("LS4")), Some(&json!("M"))).is_err());
        assert_eq!(blade_set_rename(&c, "u", &body(json!({"equipment": "LS4", "group": "M", "rename": "N"}))).unwrap(), 2);
        let g: String = c.query_row("SELECT [刃の組] FROM [刃選択マスタ]", [], |r| r.get(0)).unwrap();
        assert_eq!(g, "N");
        c.execute("DELETE FROM [刃選択マスタ]", []).unwrap();
        assert_eq!(blade_set_delete(&c, Some(&json!("LS4")), Some(&json!("N"))).unwrap(), 2);
        assert_eq!(blade_set_of(&c, "LS4", "N").unwrap()["stored"], false);
        assert_eq!(blade_set_reset(&c, Some(&json!("LS4")), Some(&json!("N"))).unwrap(), 0);
    }

    #[test]
    fn seed_is_idempotent_and_replace_swaps() {
        let c = db();
        let first = seed_standard_parts(&c, "u", Some(&json!("LS4")), false).unwrap();
        assert_eq!(first, json!({"blade": 6, "spacer": 26, "ring": 51, "finger": 14, "carriage": 2}));
        let again = seed_standard_parts(&c, "u", Some(&json!("ls4")), false).unwrap();
        assert_eq!(again, json!({"blade": 0, "spacer": 0, "ring": 0, "finger": 0, "carriage": 0}));
        let swap = seed_standard_parts(&c, "u", Some(&json!("LS4")), true).unwrap();
        assert_eq!(swap["blade"], 6);
        assert_eq!(swap["carriage"], 0);
        assert_eq!(count(&c, "ゴムリングマスタ"), 51);
        assert!(seed_standard_parts(&c, "u", Some(&json!("*")), false).is_err());
    }

    #[test]
    fn ring_kind_words() {
        let k = ring_kind_of(&body(json!({"kind": "潤滑リング"}))).unwrap();
        assert_eq!((k.lube, k.integ), (Some(true), Some(false)));
        assert!(ring_kind_of(&body(json!({"kind": "鉄"}))).is_err());
        let k = ring_kind_of(&body(json!({"lubeText": "ゴムリング"}))).unwrap();
        assert_eq!((k.lube, k.integ), (Some(false), None));
        let k = ring_kind_of(&body(json!({}))).unwrap();
        assert_eq!(k.lube, None);
        assert_eq!(crate::textnorm::normalize_equipment_name(&json!("ｌｓ4")), "LS4");
    }
}
