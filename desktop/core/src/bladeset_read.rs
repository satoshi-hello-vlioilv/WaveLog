//! 刃組の11表を読んで画面へ答える側（P4・§9.779）。**Python の刃組の route と読む側はここで置き換えた。**
//!
//! 読むのは GET 13本と、色の被りを確かめるだけの POST 1本（`/api/bladeset/ring-colors/check`・今までどおり書込の守りを通す）。
//! 書く側は `bladeset_log.rs`・`bladeset_parts.rs`・`bladeset_rules.rs`。表の列定義と整え方はそちらの1か所を使う。
//!
//! 表が無ければ読む前に用意する（今までと同じ・`bladeset_log::ensure`）。用意できなくても、在るぶんだけ読む。

use crate::bladeset_log::{alive, int, num, same_eq, txt};
use crate::bladeset_parts::{self as parts, finger_label, finger_material, hex_norm, ring_tone, ring_view};
use crate::bladeset_rules::{self as rules, Kind, PICK_FIELDS, STANDARD_MAP};
use crate::master_http::{body_of, tx};
use crate::pyish::truthy;
use crate::rule_cells::{table_cols, RULE_OPS, RULE_OPS_2};
use crate::table_def::{Fail, TableDef};
use crate::textnorm::normalize_equipment_name;
use crate::{Ask, Reply};
use rusqlite::Connection;
use serde_json::{json, Map, Value};

type Row = Map<String, Value>;

const DESIGN: &str = "条設計マスタ";
const HISTORY: &str = "刃組履歴マスタ";
const CARRIAGE: &str = "台車マスタ";
pub const ALL_TABLES: [&str; 11] = [
    parts::BLADE,
    parts::SPACER,
    parts::RING,
    parts::FINGER,
    rules::STANDARD,
    HISTORY,
    DESIGN,
    rules::PICK,
    CARRIAGE,
    rules::HOLD,
    parts::BLADESET,
];

const BLADE_SET_NAMES: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const SPACER_USES: [&str; 4] = ["基準用", "基準微調整用", "巾設定用", "軽量形"];
const CARRIAGE_SEED: [&str; 2] = ["A台車", "B台車"];
/// 台車を使わないラインの呼び名。初期セットには入れず、画面が案内に出す。
const CARRIAGE_NONE: &str = "台車なし";
/// 刃厚の答えの「いちばん厚い刃」（空の答え）。
const PICK_THICKEST: &str = "";
const PICK_GROUPS: [(&str, &str); 4] =
    [("answer", "ほかのマスタの答え"), ("calc", "材料から計算した値"), ("material", "1本目のコイル（仕掛）"), ("source", "仕掛の列")];
const PICK_TABLES: [(&str, &str, i64); 3] = rules::PICK_TABLES;
/// 見分けにくいほど近い色（CIE76の色差）。
const RING_NEAR_DE: f64 = 20.0;

/// 基準値の既定。登録した値だけがこれに重なる（画面へ書き写さない・`/api/bladeset/context` が届ける）。
pub fn standard_defaults() -> Row {
    let v = json!({
        "arborLen": 1599.6, "centerFromDatum": null, "floatSeatStroke": 0.95, "shaftDia": 200.0,
        "spacerOD": 240.0, "ringBore": 241.0, "minDia": 305.0, "grindCycleDays": 60, "newDia": null, "gapMax": 5.0,
        "pushTarget": 0.5, "pushMin": 0.4, "pushMax": 0.9, "pushHardMin": 0.3, "pushHardMax": 1.0,
        "nipMin": 0.5, "nipMax": 1.0, "nipHardMin": 0.3, "nipHardMax": 1.3, "offsetTol": 0.05, "offsetHardTol": 0.10,
        "clearance": 0.15, "clearanceRate": 0.1, "overlap": 0.2, "bladeThickness": 10.0, "canNakanuki": true,
        "scrapWidth": 30.0, "sizeStep": 0.05, "ringGapMin": 2.0, "ringGapMax": 5.0, "fingerGapMin": 0.0,
        "fingerGapMax": 0.0, "integGapMin": 0.0, "integGapMax": 0.0, "integLube": false, "viewDatumPos": "右",
        "sideNameOS": "OS", "sideNameDS": "DS",
    });
    v.as_object().cloned().unwrap_or_default()
}

// ---- 1行の形 -------------------------------------------------------------------------------------------------------

fn raw<'a>(d: &'a Row, k: &str) -> &'a Value {
    d.get(k).unwrap_or(&Value::Null)
}

fn text(d: &Row, k: &str) -> String {
    txt(d.get(k))
}

fn number(d: &Row, k: &str) -> Value {
    num(d.get(k)).map_or(Value::Null, |n| json!(n))
}

fn whole(d: &Row, k: &str) -> Value {
    int(d.get(k)).map_or(Value::Null, |n| json!(n))
}

/// 真偽と呼び名の両方（汎用の窓は呼び名が無いといつも「有効」で開く）。
fn put_enabled(o: &mut Row, d: &Row) {
    let on = alive(d.get("有効"));
    o.insert("enabled".into(), json!(on));
    o.insert("enabledText".into(), json!(if on { "有効" } else { "無効" }));
}

fn obj(v: Value) -> Row {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

fn blade_label(group: &str, thickness: Option<f64>) -> String {
    let th = thickness.map_or(String::new(), |t| format!("{}mm", crate::pyish::py_g(t)));
    let g = if group.is_empty() { "（セットなし）" } else { group };
    format!("{g} {th}").trim().to_string()
}

fn blade_row(d: &Row) -> Row {
    let mut o = obj(json!({
        "id": raw(d, "刃ID"), "equipment": text(d, "設備名"), "name": blade_label(&text(d, "組"), num(d.get("刃厚"))),
        "group": text(d, "組"), "thickness": number(d, "刃厚"), "currentDia": number(d, "現状径"),
        "qty": whole(d, "保有枚数"), "lastGrind": text(d, "研磨日"), "grindCount": whole(d, "研磨回数"),
        "status": text(d, "状態"), "note": text(d, "備考"), "order": raw(d, "表示順"),
    }));
    put_enabled(&mut o, d);
    o
}

fn spacer_row(d: &Row) -> Row {
    let mut o = obj(json!({
        "id": raw(d, "スペーサーID"), "equipment": text(d, "設備名"), "size": number(d, "寸法"),
        "qty": whole(d, "保有枚数"), "use": text(d, "用途"), "note": text(d, "備考"), "order": raw(d, "表示順"),
    }));
    put_enabled(&mut o, d);
    o
}

fn ring_kind_word(lube: bool, integ: bool) -> &'static str {
    if lube {
        parts::RING_KINDS[1]
    } else if integ {
        parts::RING_KINDS[2]
    } else {
        parts::RING_KINDS[0]
    }
}

fn ring_row(d: &Row) -> Row {
    let v = ring_view(d);
    let mut o = obj(json!({
        "id": raw(d, "ゴムリングID"), "equipment": text(d, "設備名"), "color": v.color, "hex": v.hex,
        "lube": v.lube, "integ": v.integ, "kind": ring_kind_word(v.lube, v.integ),
        "lubeText": if v.lube { parts::RING_KINDS[1] } else { parts::RING_KINDS[0] },
        "od": v.od, "bore": v.bore, "width": v.width, "qty": whole(d, "保有本数"),
        "note": text(d, "備考"), "order": raw(d, "表示順"),
    }));
    put_enabled(&mut o, d);
    o
}

fn finger_row(d: &Row) -> Row {
    let mat = finger_material(d.get("フィンガー材質"));
    let (len, th, run, drop) = parts::FINGER_SHAPE;
    // 形は空（や 0）なら図面の既定
    let shape = |k: &str, default: f64| num(d.get(k)).filter(|n| *n != 0.0).unwrap_or(default);
    let mut o = obj(json!({
        "id": raw(d, "フィンガーID"), "equipment": text(d, "設備名"), "material": mat,
        "name": finger_label(&mat, num(d.get("幅"))), "width": number(d, "幅"), "qty": whole(d, "保有本数"),
        "maxThickness": number(d, "適用板厚上限"), "length": shape("全長", len), "thickness": shape("厚み", th),
        "grindRun": shape("研削長", run), "grindDrop": shape("研削量", drop), "note": text(d, "備考"),
        "order": raw(d, "表示順"),
    }));
    put_enabled(&mut o, d);
    o
}

fn standard_row(d: &Row) -> Row {
    let mut o = obj(json!({
        "id": raw(d, "刃組基準ID"), "equipment": text(d, "設備名"), "note": text(d, "備考"), "order": raw(d, "表示順"),
    }));
    put_enabled(&mut o, d);
    let defaults = standard_defaults();
    for (col, key, kind) in STANDARD_MAP {
        let v = d.get(*col).filter(|v| !v.is_null());
        let out = match kind {
            Kind::Int => whole(d, col),
            Kind::Pos => rules::view_pos(v).map_or(Value::Null, |p| json!(p)),
            Kind::Text => Some(txt(v)).filter(|s| !s.is_empty()).map_or(Value::Null, |s| json!(s)),
            Kind::Flag => {
                let on = v.map(truthy);
                // 呼び名も返す（登録が無いあいだは既定の側を言う）
                let (yes, no) = if *key == "integLube" { ("載せる", "載せない") } else { ("できる", "できない") };
                let shown = on.unwrap_or_else(|| defaults.get(*key).is_some_and(truthy));
                o.insert(format!("{key}Text"), json!(if shown { yes } else { no }));
                on.map_or(Value::Null, |b| json!(b))
            }
            Kind::Num => number(d, col),
        };
        o.insert((*key).into(), out);
    }
    o
}

fn parsed(d: &Row, k: &str, empty: &str) -> Option<Value> {
    let s = match d.get(k) {
        None | Some(Value::Null) => empty.to_string(),
        Some(Value::String(s)) if s.is_empty() => empty.to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(_) => return None,
    };
    serde_json::from_str(&s).ok()
}

fn history_row(d: &Row) -> Row {
    obj(json!({
        "id": raw(d, "刃組履歴ID"), "equipment": text(d, "設備名"), "carriage": text(d, "台車"), "at": text(d, "記録日時"),
        "note": text(d, "摘要"), "detail": parsed(d, "明細JSON", "{}").unwrap_or_else(|| json!({})),
        "enabled": alive(d.get("有効")),
    }))
}

/// 条の設計1件。明細が読めなければ空（壊れた1件で画面ごと止めない）。
fn design_row(d: &Row) -> Row {
    let groups = parsed(d, "明細JSON", "[]").filter(Value::is_array).unwrap_or_else(|| json!([]));
    obj(json!({
        "id": raw(d, "条設計ID"), "equipment": text(d, "設備名"), "lot": text(d, "親ロット番号"),
        "strips": int(d.get("条数")).unwrap_or(0), "coilWidth": number(d, "元コイル幅"), "thickness": number(d, "板厚"),
        "groups": groups, "note": text(d, "摘要"), "at": text(d, "記録日時"), "enabled": alive(d.get("有効")),
    }))
}

fn carriage_row(d: &Row) -> Row {
    obj(json!({
        "id": raw(d, "台車ID"), "equipment": text(d, "設備名"), "name": text(d, "台車名"), "note": text(d, "備考"),
        "order": whole(d, "表示順"), "enabled": alive(d.get("有効")),
    }))
}

fn json_list(d: &Row, k: &str) -> Value {
    parsed(d, k, "[]").filter(Value::is_array).unwrap_or_else(|| json!([]))
}

fn conditions(d: &Row, order: i64) -> Value {
    Value::Array(rules::conditions_of(parsed(d, "条件JSON", "[]").as_ref(), order))
}

/// 刃選択の1行。`[表]` が空の行は旧い「専用刃の決まり」（刃のカテゴリの表へ読み替える）。
fn pick_row(d: &Row) -> Row {
    let mut table = text(d, "表");
    let legacy = table.is_empty();
    let mut answer = text(d, "答え");
    if legacy {
        table = "category".into();
        answer = rules::CAT_SPECIAL.into();
    }
    let note = Some(text(d, "備考")).filter(|s| !s.is_empty()).unwrap_or_else(|| if legacy { text(d, "名称") } else { String::new() });
    obj(json!({
        "id": raw(d, "刃選択ID"), "equipment": text(d, "設備名"), "table": table, "legacy": legacy,
        "conditions": conditions(d, 9), "answer": answer, "group": text(d, "刃の組"), "note": note,
        "cols": json_list(d, "列JSON"), "order": whole(d, "表示順"), "enabled": alive(d.get("有効")),
    }))
}

fn hold_row(d: &Row) -> Row {
    let h = text(d, "保持方式");
    let hold = if rules::HOLD_METHODS.contains(&h.as_str()) { h } else { rules::HOLD_RING.to_string() };
    obj(json!({
        "id": raw(d, "保持方式ID"), "equipment": text(d, "設備名"), "conditions": conditions(d, rules::HOLD_ORDER),
        "material": rules::hold_material(&hold, d.get("フィンガー材質")), "hold": hold, "note": text(d, "備考"),
        "order": whole(d, "表示順"), "cols": json_list(d, "列JSON"), "enabled": alive(d.get("有効")),
    }))
}

// ---- 表を読む ------------------------------------------------------------------------------------------------------

fn def(table: &str) -> Result<TableDef, Fail> {
    match table {
        DESIGN | HISTORY | CARRIAGE => Ok(crate::bladeset_log::def(table)),
        other => parts::def(other).or_else(|| rules::def(other)).ok_or_else(|| Fail::Value(format!("知らない表です: {other}"))),
    }
}

fn field<'a>(x: &'a Row, k: &str) -> &'a str {
    x.get(k).and_then(Value::as_str).unwrap_or("")
}

/// 表の行を読む形で。`equipment` が `None` なら全設備・空の字は誰とも合わない。
fn rows(c: &Connection, table: &str, with_disabled: bool, equipment: Option<&str>) -> Result<Vec<Row>, Fail> {
    Ok(def(table)?
        .fetch(c, "", &[], None)?
        .iter()
        .map(shape(table))
        .filter(|x| (with_disabled || x.get("enabled").is_some_and(truthy)) && equipment.is_none_or(|e| same_eq(field(x, "equipment"), e)))
        .collect())
}

fn values(rows: Vec<Row>) -> Value {
    Value::Array(rows.into_iter().map(Value::Object).collect())
}

/// 表ごとの1行の形（どの表を何の形で返すかはここ1か所）。
fn shape(table: &str) -> fn(&Row) -> Row {
    match table {
        parts::BLADE => blade_row,
        parts::SPACER => spacer_row,
        parts::RING => ring_row,
        parts::FINGER => finger_row,
        rules::STANDARD => standard_row,
        rules::PICK => pick_row,
        rules::HOLD => hold_row,
        HISTORY => history_row,
        DESIGN => design_row,
        _ => carriage_row,
    }
}

/// 表の行を画面の形で。刃の行にはセットのカテゴリ・使用状態を載せる。
pub fn list(c: &Connection, table: &str, with_disabled: bool, equipment: Option<&str>) -> Result<Vec<Row>, Fail> {
    if table == parts::BLADE {
        blade_rows(c, with_disabled, equipment)
    } else {
        rows(c, table, with_disabled, equipment)
    }
}

// ---- 刃と刃セット --------------------------------------------------------------------------------------------------

/// 刃セット（設備＋組）のカテゴリと使用状態。登録が無ければ、刃の行の旧い`状態`から起こした初期値。
fn blade_set_of(c: &Connection, equipment: &str, group: &str, blades: &[Row]) -> Result<Row, Fail> {
    for d in def(parts::BLADESET)?.fetch(c, "", &[], None)? {
        if !same_eq(&text(&d, "設備名"), equipment) || text(&d, "組") != group {
            continue;
        }
        let cat = text(&d, "カテゴリ");
        let cat = if cat == parts::BLADE_CAT_SPECIAL { parts::BLADE_CAT_SPECIAL } else { parts::BLADE_CAT_NORMAL };
        let used = text(&d, "使用状態");
        let used = if used == parts::BLADE_USE_GRIND { parts::BLADE_USE_GRIND } else { parts::BLADE_USE_ON };
        return Ok(obj(json!({"category": cat, "use": used, "stored": true})));
    }
    let status: Vec<&str> = blades
        .iter()
        .filter(|b| same_eq(field(b, "equipment"), equipment) && field(b, "group") == group)
        .map(|b| field(b, "status"))
        .collect();
    // 専用が1枚でもあれば専用刃、全部がメンテナンス中なら研磨中
    let cat = if status.contains(&parts::BLADE_SPECIAL) { parts::BLADE_CAT_SPECIAL } else { parts::BLADE_CAT_NORMAL };
    let grind = !status.is_empty() && status.iter().all(|s| *s == parts::BLADE_MAINT);
    Ok(obj(json!({"category": cat, "use": if grind { parts::BLADE_USE_GRIND } else { parts::BLADE_USE_ON }, "stored": false})))
}

/// 刃の行。セットのカテゴリ・使用状態を載せる（答えは刃セットの1か所）。
fn blade_rows(c: &Connection, with_disabled: bool, equipment: Option<&str>) -> Result<Vec<Row>, Fail> {
    let mut list = rows(c, parts::BLADE, with_disabled, equipment)?;
    let mut sets: Vec<((String, String), Row)> = Vec::new();
    let all = list.clone();
    for x in &mut list {
        let eq = field(x, "equipment").to_string();
        let group = field(x, "group").to_string();
        let eq_key = if eq.is_empty() { String::new() } else { normalize_equipment_name(&json!(eq)) };
        let key = (eq_key, group.clone());
        let set = match sets.iter().find(|(k, _)| *k == key) {
            Some((_, s)) => s.clone(),
            None => {
                let s = blade_set_of(c, &eq, &group, &all)?;
                sets.push((key, s.clone()));
                s
            }
        };
        x.insert("category".into(), set["category"].clone());
        x.insert("use".into(), set["use"].clone());
    }
    Ok(list)
}

/// その設備の刃セットの一覧（A→Z・セットなしは後ろ）。刃の行（刃厚の大きい順）と合計枚数を添える。
pub fn blade_sets(c: &Connection, equipment: &str) -> Result<Vec<Row>, Fail> {
    let all = rows(c, parts::BLADE, true, Some(equipment))?;
    let mut groups: Vec<String> = Vec::new();
    for b in &all {
        let g = field(b, "group").to_string();
        if !groups.contains(&g) {
            groups.push(g);
        }
    }
    groups.sort_by(|a, b| a.is_empty().cmp(&b.is_empty()).then_with(|| a.cmp(b)));
    let mut out = Vec::new();
    for g in groups {
        let mut set = blade_set_of(c, equipment, &g, &all)?;
        let mut mine: Vec<Row> = all.iter().filter(|b| field(b, "group") == g).cloned().collect();
        let th = |b: &Row| b.get("thickness").and_then(Value::as_f64);
        mine.sort_by(|a, b| th(b).unwrap_or(0.0).total_cmp(&th(a).unwrap_or(0.0)));
        let thicknesses: Vec<f64> = mine.iter().filter_map(th).collect();
        let total: i64 =
            mine.iter().filter(|b| b.get("enabled").is_some_and(truthy)).filter_map(|b| b.get("qty").and_then(Value::as_i64)).sum();
        set.insert("group".into(), json!(g));
        set.insert("thicknesses".into(), json!(thicknesses));
        set.insert("blades".into(), json!(mine.len()));
        set.insert("total".into(), json!(total));
        set.insert("rows".into(), values(mine));
        out.push(set);
    }
    Ok(out)
}

/// その設備の基準値（既定に登録値を重ねる）。戻りは（値・登録の行）。
fn standard_for(c: &Connection, equipment: &str) -> Result<(Row, Option<Row>), Fail> {
    let mut vals = standard_defaults();
    let row = rows(c, rules::STANDARD, false, Some(equipment))?.into_iter().next();
    if let Some(r) = &row {
        for (_, key, _) in STANDARD_MAP {
            if let Some(v) = r.get(*key).filter(|v| !v.is_null()) {
                vals.insert((*key).into(), v.clone());
            }
        }
    }
    Ok((vals, row))
}

/// 径ゲージの物差し。満タンは新品径（登録が無ければその設備でいちばん大きい現状径）。
pub fn blade_wear_scale(c: &Connection, equipment: &str) -> Result<Value, Fail> {
    let (v, _) = standard_for(c, equipment)?;
    let (md, nd) = (num(v.get("minDia")), num(v.get("newDia")));
    let dias: Vec<f64> =
        rows(c, parts::BLADE, false, Some(equipment))?.iter().filter_map(|b| b.get("currentDia").and_then(Value::as_f64)).collect();
    let biggest = dias.iter().copied().fold(None::<f64>, |m, d| Some(m.map_or(d, |m| m.max(d))));
    let above = |x: f64| md.is_none_or(|m| x > m);
    let (top, from) = match (nd.filter(|n| above(*n)), biggest.filter(|d| above(*d))) {
        (Some(n), _) => (Some(n), Some("newDia")),
        (None, Some(d)) => (Some(d), Some("max")),
        (None, None) => (None, None),
    };
    Ok(json!({"minDia": md, "grindCycleDays": int(v.get("grindCycleDays")), "newDia": nd, "top": top, "topFrom": from}))
}

// ---- ゴムリングの色 ------------------------------------------------------------------------------------------------

pub struct Color {
    color: String,
    hex: Value,
    tone: String,
    od: Option<f64>,
    bore: Value,
    lube: bool,
    integ: bool,
    kind: Value,
    widths: Vec<Value>,
}

impl Color {
    pub fn json(&self) -> Value {
        let total: i64 = self.widths.iter().filter_map(|w| w["qty"].as_i64()).sum();
        json!({
            "color": self.color, "hex": self.hex, "tone": self.tone, "od": self.od, "bore": self.bore,
            "lube": self.lube, "integ": self.integ, "kind": self.kind, "widths": self.widths, "total": total,
        })
    }
}

/// その設備のゴムリングを色ごとに（外径の大きい順・潤滑リングは後ろ）。幅は大きい順。
pub fn ring_colors(c: &Connection, equipment: Option<&str>) -> Result<Vec<Color>, Fail> {
    let mut out: Vec<Color> = Vec::new();
    for r in rows(c, parts::RING, true, equipment)? {
        let at = match out.iter().position(|g| g.color == field(&r, "color")) {
            Some(i) => i,
            None => {
                let lube = r["lube"] == json!(true);
                out.push(Color {
                    color: field(&r, "color").into(),
                    hex: r["hex"].clone(),
                    tone: ring_tone(field(&r, "hex"), lube),
                    od: r["od"].as_f64(),
                    bore: r["bore"].clone(),
                    lube,
                    integ: r["integ"] == json!(true),
                    kind: r["kind"].clone(),
                    widths: Vec::new(),
                });
                out.len() - 1
            }
        };
        out[at].widths.push(json!({"id": r["id"], "width": r["width"], "qty": r["qty"], "enabled": r["enabled"], "note": r["note"]}));
    }
    out.sort_by(|a, b| a.lube.cmp(&b.lube).then(b.od.unwrap_or(0.0).total_cmp(&a.od.unwrap_or(0.0))).then_with(|| a.color.cmp(&b.color)));
    for g in &mut out {
        g.widths.sort_by(|a, b| b["width"].as_f64().unwrap_or(0.0).total_cmp(&a["width"].as_f64().unwrap_or(0.0)));
    }
    Ok(out)
}

fn lab(hex: &str) -> [f64; 3] {
    let part = |i: usize| f64::from(u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0)) / 255.0;
    let lin = [part(1), part(3), part(5)].map(|x| if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) });
    let xyz = [
        (0.4124 * lin[0] + 0.3576 * lin[1] + 0.1805 * lin[2]) / 0.95047,
        0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2],
        (0.0193 * lin[0] + 0.1192 * lin[1] + 0.9505 * lin[2]) / 1.08883,
    ];
    let f = xyz.map(|v: f64| if v > 0.008856 { v.powf(1.0 / 3.0) } else { 7.787 * v + 16.0 / 116.0 });
    [116.0 * f[1] - 16.0, 500.0 * (f[0] - f[1]), 200.0 * (f[1] - f[2])]
}

/// 2つの色の色差（CIE76）。どちらかが色コードとして読めなければ `None`。
fn color_delta(a: &str, b: &str) -> Option<f64> {
    let (a, b) = (hex_norm(a), hex_norm(b));
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let (x, y) = (lab(&a), lab(&b));
    Some(x.iter().zip(y).map(|(p, q)| (p - q).powi(2)).sum::<f64>().sqrt())
}

/// ほかの色との被り。`hard`（断る）＝同じ色名・同じ色コード・ゴムリングどうしで同じ外径、`near`（注意）＝色差が近い。
pub fn ring_color_check(c: &Connection, x: &Row) -> Result<Value, Fail> {
    let given = |k: &str| x.get(k).filter(|v| !v.is_null());
    let equipment = given("equipment").map(|v| txt(Some(v)));
    let lube = given("lube").is_some_and(truthy);
    let current = given("current").filter(|v| truthy(v)).map(|v| txt(Some(v)));
    let name = txt(given("color"));
    let hex = ring_tone(&txt(given("hex")), lube);
    let od = num(given("od"));
    let (mut hard, mut near) = (Vec::new(), Vec::new());
    for g in ring_colors(c, equipment.as_deref())? {
        if current.as_deref().is_some_and(|cur| g.color == cur) {
            continue;
        }
        let tone = g.tone.clone();
        if !name.is_empty() && g.color == name {
            hard.push(parts::Hard { color: g.color.clone(), why: "name", od: None });
        }
        if !hex.is_empty() && tone == hex {
            hard.push(parts::Hard { color: g.color.clone(), why: "hex", od: None });
        }
        if !lube && !g.lube && matches!((od, g.od), (Some(d), Some(o)) if (o - d).abs() < 1e-6) {
            hard.push(parts::Hard { color: g.color.clone(), why: "od", od: g.od });
        }
        let de = if tone == hex { None } else { color_delta(&hex, &tone) };
        if let Some(de) = de.filter(|d| *d < RING_NEAR_DE) {
            let rounded: f64 = format!("{de:.1}").parse().unwrap_or(de);
            near.push((rounded, json!({"color": g.color, "hex": tone, "de": rounded})));
        }
    }
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let tones: Vec<(String, String)> = ring_colors(c, equipment.as_deref())?.into_iter().map(|g| (g.color, g.tone)).collect();
    let tone_of = |name: &str| tones.iter().find(|(c, _)| c == name).map_or("", |(_, t)| t.as_str()).to_string();
    let shown: Vec<Value> = hard
        .iter()
        .map(|h| {
            let mut o = obj(json!({"color": h.color, "hex": tone_of(&h.color), "why": h.why}));
            if h.why == "od" {
                o.insert("od".into(), json!(h.od));
            }
            Value::Object(o)
        })
        .collect();
    let message = if hard.is_empty() { String::new() } else { parts::conflict_text(&hard) };
    let near: Vec<Value> = near.into_iter().map(|(_, v)| v).collect();
    Ok(json!({"ok": true, "text": message, "hard": shown, "near": near}))
}

/// Python の `colorsys.hls_to_rgb` と同じ式。
fn hls_to_rgb(h: f64, l: f64, s: f64) -> [f64; 3] {
    if s == 0.0 {
        return [l, l, l];
    }
    let m2 = if l <= 0.5 { l * (1.0 + s) } else { l + s - (l * s) };
    let m1 = 2.0 * l - m2;
    let value = |hue: f64| {
        let hue = hue.rem_euclid(1.0);
        if hue < 1.0 / 6.0 {
            m1 + (m2 - m1) * hue * 6.0
        } else if hue < 0.5 {
            m2
        } else if hue < 2.0 / 3.0 {
            m1 + (m2 - m1) * (2.0 / 3.0 - hue) * 6.0
        } else {
            m1
        }
    };
    [value(h + 1.0 / 3.0), value(h), value(h - 1.0 / 3.0)]
}

/// 登録済みの色からいちばん離れた色（色相を15°ごとに回した候補から）。
fn far_hex(used: &[String]) -> String {
    let (mut best, mut far) = (String::new(), -1.0);
    for i in 0..24 {
        for lum in [0.42, 0.62] {
            let [r, g, b] = hls_to_rgb(f64::from(i) / 24.0, lum, 0.7).map(|v| (v * 255.0).round_ties_even() as u8);
            let h = format!("#{r:02x}{g:02x}{b:02x}");
            let d = used.iter().filter_map(|u| color_delta(&h, u)).fold(999.0_f64, f64::min);
            if d > far {
                (best, far) = (h, d);
            }
        }
    }
    best
}

/// 次に足す色の候補。標準の周期のうち、名前・色・外径のどれも使っていない最初の色。
pub fn ring_color_suggest(c: &Connection, equipment: &str) -> Result<Value, Fail> {
    let used = ring_colors(c, Some(equipment))?;
    for (i, (name, hex)) in parts::RING_COLOR_CYCLE.iter().enumerate() {
        let od = parts::RING_COLOR_TOP_OD - i as f64;
        let taken = used.iter().any(|g| g.color == *name || g.tone == *hex || (!g.lube && g.od == Some(od)));
        if !taken {
            return Ok(json!({"color": name, "hex": hex, "od": od, "bore": parts::RING_BORE}));
        }
    }
    let low = used
        .iter()
        .filter(|g| !g.lube)
        .filter_map(|g| g.od)
        .fold(None::<f64>, |m, d| Some(m.map_or(d, |m| m.min(d))))
        .unwrap_or(parts::RING_COLOR_TOP_OD + 1.0);
    let tones: Vec<String> = used.iter().map(|g| g.tone.clone()).filter(|t| !t.is_empty()).collect();
    Ok(json!({"color": "", "hex": far_hex(&tones), "od": low - 1.0, "bore": parts::RING_BORE}))
}

fn ring_cycle() -> Value {
    let list = parts::RING_COLOR_CYCLE.iter().enumerate();
    Value::Array(list.map(|(i, (color, hex))| json!({"color": color, "hex": hex, "od": parts::RING_COLOR_TOP_OD - i as f64})).collect())
}

// ---- 判定表 --------------------------------------------------------------------------------------------------------

/// `order` 番目の表で使える項目（前の表の答え＋材料）。
pub fn pick_fields_for(order: i64) -> Value {
    let options = |key: &str| -> Option<Value> {
        match key {
            "hold" => Some(json!(rules::HOLD_METHODS)),
            "fingerMaterial" => Some(json!(rules::FINGER_MATERIALS)),
            "category" => Some(json!([rules::CAT_NORMAL, rules::CAT_SPECIAL])),
            _ => None,
        }
    };
    Value::Array(
        PICK_FIELDS
            .iter()
            .filter(|f| f.step < order)
            .map(|f| {
                let mut o = obj(json!({"field": f.key, "label": f.label, "kind": f.kind, "group": f.group, "desc": f.desc}));
                if let Some(v) = options(f.key) {
                    o.insert("options".into(), v);
                }
                Value::Object(o)
            })
            .collect(),
    )
}

fn pick_defs() -> Value {
    Value::Array(PICK_TABLES.iter().map(|(k, l, o)| json!({"key": k, "label": l, "order": o, "fields": pick_fields_for(*o)})).collect())
}

fn pick_groups() -> Value {
    Value::Array(PICK_GROUPS.iter().map(|(k, l)| json!({"key": k, "label": l})).collect())
}

fn pick_ops() -> Value {
    Value::Array(RULE_OPS.iter().map(|(o, l)| json!({"op": o, "label": l, "two": RULE_OPS_2.contains(o)})).collect())
}

fn cols_of(stored: Option<&Value>, rows: &[Value], order: i64) -> Value {
    json!(table_cols(stored.unwrap_or(&Value::Null), &Value::Array(rows.to_vec()), &rules::field_ok(order)))
}

/// 刃選択の2つの表。登録が無ければ今までの選び方の「種」。条件の無い旧い決まりは読まない。
pub fn pick_tables(c: &Connection, equipment: &str) -> Result<Value, Fail> {
    let has_conditions = |r: &Row| r["conditions"].as_array().is_some_and(|a| !a.is_empty());
    let all: Vec<Row> =
        rows(c, rules::PICK, false, Some(equipment))?.into_iter().filter(|r| r["legacy"] != json!(true) || has_conditions(r)).collect();
    let mut out = Map::new();
    for table in ["category", "thickness"] {
        let mine: Vec<Value> = all.iter().filter(|r| field(r, "table") == table).map(|r| Value::Object(r.clone())).collect();
        let tidy = if mine.is_empty() { vec![rules::pick_seed(table)] } else { rules::pick_tidy(table, &mine) };
        let cols = cols_of(mine.first().and_then(|r| r.get("cols")), &tidy, rules::pick_order(table));
        out.insert(table.into(), json!({"rows": tidy, "stored": !mine.is_empty(), "cols": cols}));
    }
    Ok(Value::Object(out))
}

/// 保持方式の表（上から評価する順・最後が既定の行）と、登録かどうか。登録が無ければ既定の行だけ。
pub fn hold_rows(c: &Connection, equipment: &str) -> Result<(Vec<Value>, bool, Value), Fail> {
    let mine: Vec<Value> = rows(c, rules::HOLD, false, Some(equipment))?.into_iter().map(Value::Object).collect();
    if mine.is_empty() {
        let seed = vec![json!({"conditions": [], "hold": rules::HOLD_RING, "note": "", "material": ""})];
        let cols = cols_of(None, &seed, rules::HOLD_ORDER);
        return Ok((seed, false, cols));
    }
    let tidy = rules::hold_tidy(&mine);
    let cols = cols_of(mine[0].get("cols"), &tidy, rules::HOLD_ORDER);
    Ok((tidy, true, cols))
}

// ---- 台車と1画面 ---------------------------------------------------------------------------------------------------

/// 台車がいまどの刃組で組まれているか。何台あるかは台車マスタが決める（無ければ2台）。
pub fn carriage_state(c: &Connection, equipment: Option<&str>) -> Result<Vec<Value>, Fail> {
    let history = rows(c, HISTORY, false, equipment)?;
    let known = rows(c, CARRIAGE, false, equipment)?.iter().filter(|r| !field(r, "name").is_empty()).count();
    let limit = if known == 0 { 2 } else { known };
    let mut out: Vec<Value> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for r in history {
        let car = field(&r, "carriage").to_string();
        if car.is_empty() || seen.contains(&car) {
            continue;
        }
        let detail = r.get("detail").cloned().unwrap_or_else(|| json!({}));
        let cond = detail.get("cond").filter(|v| v.is_object()).cloned().unwrap_or(Value::Null);
        let role = if out.is_empty() { "稼働中" } else { "組み替え対象" };
        out.push(json!({
            "carriage": car, "role": role, "at": r["at"], "note": r["note"], "set": txt(detail.get("set")), "cond": cond,
        }));
        seen.push(car);
        if out.len() >= limit {
            break;
        }
    }
    Ok(out)
}

pub fn equipments(c: &Connection) -> Result<Vec<String>, Fail> {
    let lists = [
        rows(c, parts::BLADE, true, None)?,
        rows(c, parts::SPACER, true, None)?,
        rows(c, parts::RING, true, None)?,
        rows(c, parts::FINGER, true, None)?,
        rows(c, rules::STANDARD, true, None)?,
    ];
    let mut seen: Vec<String> = Vec::new();
    for r in lists.iter().flatten() {
        let eq = field(r, "equipment");
        if !eq.is_empty() && !seen.iter().any(|s| s == eq) {
            seen.push(eq.to_string());
        }
    }
    Ok(seen)
}

fn vocabulary() -> Row {
    let (len, th, run, drop) = parts::FINGER_SHAPE;
    obj(json!({
        "bladeStatus": [parts::BLADE_GENERAL, parts::BLADE_MAINT, parts::BLADE_SPECIAL],
        "bladeCategories": [parts::BLADE_CAT_NORMAL, parts::BLADE_CAT_SPECIAL],
        "bladeUses": [parts::BLADE_USE_ON, parts::BLADE_USE_GRIND],
        "bladeCatNormal": parts::BLADE_CAT_NORMAL, "bladeCatSpecial": parts::BLADE_CAT_SPECIAL,
        "bladeUseOn": parts::BLADE_USE_ON, "bladeUseGrind": parts::BLADE_USE_GRIND,
        "fingerMaterials": parts::FINGER_MATERIALS, "bladeGeneral": parts::BLADE_GENERAL,
        "bladeSpecial": parts::BLADE_SPECIAL, "bladeMaint": parts::BLADE_MAINT,
        "fingerShape": {"length": len, "thickness": th, "grindRun": run, "grindDrop": drop},
        "pickTableDefs": pick_defs(), "pickGroups": pick_groups(), "pickThickest": PICK_THICKEST,
        "spacerUses": SPACER_USES, "ringColors": ring_cycle(),
    }))
}

/// 刃組ガイダンス1画面ぶんの材料（1往復で返す）。
pub fn context(c: &Connection, equipment: &str) -> Result<Row, Fail> {
    let (standard, row) = standard_for(c, equipment)?;
    let (holds, holds_stored, _) = hold_rows(c, equipment)?;
    let eq = Some(equipment);
    let mut out = obj(json!({
        "equipment": equipment, "standard": standard, "standardStored": row.is_some(),
        "standardId": row.map_or(Value::Null, |r| r["id"].clone()), "standardDefaults": standard_defaults(),
        "blades": values(blade_rows(c, false, eq)?),
        "spacers": values(rows(c, parts::SPACER, false, eq)?),
        "rings": values(rows(c, parts::RING, false, eq)?),
        "fingers": values(rows(c, parts::FINGER, false, eq)?),
        "history": values(rows(c, HISTORY, false, eq)?),
        "pickTables": pick_tables(c, equipment)?, "holds": holds, "holdsStored": holds_stored,
        "holdMethods": rules::HOLD_METHODS,
        "carriages": values(rows(c, CARRIAGE, false, eq)?),
        "carriageSeed": CARRIAGE_SEED, "carriageNone": CARRIAGE_NONE,
        "designs": values(rows(c, DESIGN, false, eq)?),
        "bladeSets": values(blade_sets(c, equipment)?),
    }));
    out.extend(vocabulary());
    Ok(out)
}

// ---- 口（HTTP） ----------------------------------------------------------------------------------------------------

/// マスタを開き、無い表があれば用意する（用意できなくても、在るぶんだけ読む）。
fn open_master() -> Result<Connection, Fail> {
    let path = crate::datasource::dbs()
        .map(|d| d.master_path.clone())
        .ok_or_else(|| Fail::Value("マスタの置き場がまだ決まっていません。".into()))?;
    let c = Connection::open(path)?;
    c.busy_timeout(std::time::Duration::from_secs(10))?;
    crate::sqlfn::register(&c)?;
    for table in ALL_TABLES {
        if !crate::bladeset_log::is_ready(&c, table)? {
            if let Err(e) = tx(&c, || crate::bladeset_log::ensure(&c, table)) {
                let text = format!("刃組の表を用意できません（在るぶんだけ読みます）: {table}: {e}");
                crate::mirror_service::app_log(crate::mirror_state::Level::Warning, &text);
            }
        }
    }
    Ok(c)
}

fn answer(fail: &str, f: impl FnOnce(&Connection) -> Result<Value, Fail>) -> Reply {
    match open_master().and_then(|c| f(&c)) {
        Ok(v) => Reply::json(200, &v),
        Err(e) => Reply::json(500, &json!({"error": format!("{fail}: {e}")})),
    }
}

fn param(ask: &Ask, key: &str) -> String {
    crate::query::get(ask.query, key).unwrap_or_default().trim().to_string()
}

/// `{ok, equipment, items, …}` の形（設備を指定しなければ全設備）。
fn listing(ask: &Ask, fail: &str, table: &str, with_disabled: bool, extra: impl FnOnce(&Connection) -> Result<Row, Fail>) -> Reply {
    let eq = param(ask, "equipment");
    answer(fail, |c| {
        let filter = Some(eq.as_str()).filter(|e| !e.is_empty());
        let items = list(c, table, with_disabled, filter)?;
        let mut out = obj(json!({"ok": true, "equipment": eq, "items": values(items)}));
        out.extend(extra(c)?);
        Ok(Value::Object(out))
    })
}

fn with_equipments(c: &Connection, mut extra: Row) -> Result<Row, Fail> {
    extra.insert("equipments".into(), json!(equipments(c)?));
    Ok(extra)
}

pub fn context_get(ask: &Ask) -> Reply {
    let eq = param(ask, "equipment");
    answer("刃組マスタの読込に失敗しました", |c| {
        let mut out = obj(json!({"ok": true}));
        out.extend(context(c, &eq)?);
        Ok(Value::Object(out))
    })
}

pub fn standard_list_get(ask: &Ask) -> Reply {
    listing(ask, "刃組基準値マスタの読込に失敗しました", rules::STANDARD, true, |c| {
        with_equipments(c, obj(json!({"standardDefaults": standard_defaults()})))
    })
}

pub fn design_get(ask: &Ask) -> Reply {
    let (eq, lot) = (param(ask, "equipment"), param(ask, "lot"));
    let fail = "条の設計の読込に失敗しました";
    if lot.is_empty() {
        return listing(ask, fail, DESIGN, false, |_| Ok(Map::new()));
    }
    answer(fail, |c| {
        let hit = rows(c, DESIGN, false, Some(&eq))?.into_iter().find(|r| field(r, "lot") == lot);
        Ok(json!({"ok": true, "equipment": eq, "lot": lot, "item": hit.map_or(Value::Null, Value::Object)}))
    })
}

pub fn blade_pick_get(ask: &Ask) -> Reply {
    let eq = param(ask, "equipment");
    answer("刃選択マスタの読込に失敗しました", |c| {
        let tables = if eq.is_empty() { json!({}) } else { pick_tables(c, &eq)? };
        Ok(json!({"ok": true, "equipment": eq, "tables": tables, "defs": pick_defs(), "groups": pick_groups(), "ops": pick_ops()}))
    })
}

pub fn blade_sets_get(ask: &Ask) -> Reply {
    let eq = param(ask, "equipment");
    answer("刃セットの読込に失敗しました", |c| {
        let (items, wear) = if eq.is_empty() { (json!([]), Value::Null) } else { (values(blade_sets(c, &eq)?), blade_wear_scale(c, &eq)?) };
        let names: Vec<String> = BLADE_SET_NAMES.chars().map(String::from).collect();
        Ok(json!({
            "ok": true, "equipment": eq, "items": items, "wear": wear,
            "categories": [parts::BLADE_CAT_NORMAL, parts::BLADE_CAT_SPECIAL],
            "uses": [parts::BLADE_USE_ON, parts::BLADE_USE_GRIND], "setNames": names,
        }))
    })
}

pub fn hold_pick_get(ask: &Ask) -> Reply {
    let eq = param(ask, "equipment");
    answer("保持方式マスタの読込に失敗しました", |c| {
        let (list, stored, cols) = if eq.is_empty() { (Vec::new(), false, json!([])) } else { hold_rows(c, &eq)? };
        Ok(json!({
            "ok": true, "equipment": eq, "rows": list, "stored": stored, "cols": cols, "methods": rules::HOLD_METHODS,
            "fingerMaterials": parts::FINGER_MATERIALS, "fields": pick_fields_for(rules::HOLD_ORDER),
            "groups": pick_groups(), "ops": pick_ops(),
        }))
    })
}

pub fn history_get(ask: &Ask) -> Reply {
    listing(ask, "刃組履歴の読込に失敗しました", HISTORY, false, |_| Ok(Map::new()))
}

/// 台車がどの刃組で組まれているか（作業スケジュールが見に来る口）。
pub fn carriage_state_get(ask: &Ask) -> Reply {
    let eq = param(ask, "equipment");
    answer("台車の刃組状態の読込に失敗しました", |c| {
        let items = carriage_state(c, Some(eq.as_str()).filter(|e| !e.is_empty()))?;
        Ok(json!({"ok": true, "equipment": eq, "items": items}))
    })
}

pub fn blade_list_get(ask: &Ask) -> Reply {
    listing(ask, "刃マスタの読込に失敗しました", parts::BLADE, true, |c| {
        let names: Vec<String> = BLADE_SET_NAMES.chars().map(String::from).collect();
        with_equipments(c, obj(json!({"setNames": names})))
    })
}

pub fn spacer_list_get(ask: &Ask) -> Reply {
    listing(ask, "スペーサーマスタの読込に失敗しました", parts::SPACER, true, |c| {
        with_equipments(c, obj(json!({"spacerUses": SPACER_USES})))
    })
}

pub fn ring_list_get(ask: &Ask) -> Reply {
    listing(ask, "ゴムリングマスタの読込に失敗しました", parts::RING, true, |c| {
        with_equipments(c, obj(json!({"ringColors": ring_cycle()})))
    })
}

pub fn finger_list_get(ask: &Ask) -> Reply {
    listing(ask, "フィンガーマスタの読込に失敗しました", parts::FINGER, true, |c| {
        with_equipments(c, obj(json!({"fingerMaterials": parts::FINGER_MATERIALS})))
    })
}

/// ゴムリングの色ごとの盤。
pub fn ring_colors_get(ask: &Ask) -> Reply {
    let eq = param(ask, "equipment");
    answer("ゴムリングの色の読込に失敗しました", |c| {
        let (colors, suggest) = if eq.is_empty() {
            (Vec::new(), Value::Null)
        } else {
            (ring_colors(c, Some(&eq))?.iter().map(Color::json).collect(), ring_color_suggest(c, &eq)?)
        };
        Ok(json!({
            "ok": true, "equipment": eq, "colors": colors, "suggest": suggest, "kinds": parts::RING_KINDS,
            "cycle": ring_cycle(), "nearDe": RING_NEAR_DE,
        }))
    })
}

/// `POST /api/bladeset/ring-colors/check`。読むだけだが、今までどおり書込の守り（切断・モード・マスタ編集の段）を通す。
pub fn ring_color_check_post(ask: &Ask) -> Reply {
    if let Some(d) = crate::master_guard::live("POST", "masters", "masters.bladeset_ring_color_check") {
        let mut v = json!({"error": d.error});
        if !d.revoked.is_null() {
            v["revoked"] = d.revoked;
        }
        return Reply::json(d.status, &v);
    }
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    answer("ゴムリングの色の確認に失敗しました", |c| ring_color_check(c, &x))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::sqlfn::register(&c).unwrap();
        for t in ALL_TABLES {
            crate::bladeset_log::ensure(&c, t).unwrap();
        }
        c
    }

    fn body(v: Value) -> Row {
        obj(v)
    }

    #[test]
    fn unregistered_equipment_gets_defaults_and_seeds() {
        let c = db();
        let x = context(&c, "LS4").unwrap();
        assert_eq!(x["standard"]["arborLen"], json!(1599.6));
        assert_eq!((x["standardStored"].clone(), x["standardId"].clone()), (json!(false), Value::Null));
        assert_eq!(x["holds"], json!([{"conditions": [], "hold": "ゴムリング", "note": "", "material": ""}]));
        assert_eq!(x["pickTables"]["category"]["rows"][0]["answer"], json!("通常刃"));
        assert_eq!(x["pickTables"]["thickness"]["stored"], json!(false));
    }

    #[test]
    fn standard_overlays_only_registered_values() {
        let c = db();
        rules::standard_upsert(&c, "u", &body(json!({"equipment": "LS4", "arborLen": 1600, "canNakanuki": "できない"}))).unwrap();
        let (v, row) = standard_for(&c, "ls4").unwrap();
        assert_eq!((v["arborLen"].clone(), v["canNakanuki"].clone()), (json!(1600.0), json!(false)));
        assert_eq!(v["spacerOD"], json!(240.0));
        assert_eq!(row.unwrap()["canNakanukiText"], json!("できない"));
    }

    #[test]
    fn colors_group_conflict_and_suggest() {
        let c = db();
        let kind = parts::ring_kind_of(&body(json!({}))).unwrap();
        for w in [10, 50] {
            let x = body(json!({"equipment": "LS4", "color": "赤", "hex": "#d93a34", "od": 322, "width": w, "qty": 5}));
            parts::ring_upsert(&c, "u", &x, &kind).unwrap();
        }
        let groups = ring_colors(&c, Some("LS4")).unwrap();
        assert_eq!(groups.len(), 1);
        let g = groups[0].json();
        assert_eq!((g["total"].clone(), g["widths"][0]["width"].clone()), (json!(10), json!(50.0)));
        let checked = ring_color_check(&c, &body(json!({"equipment": "LS4", "color": "紅", "hex": "#d93a35", "od": 322}))).unwrap();
        assert_eq!(checked["hard"][0]["why"], json!("od"));
        assert_eq!(checked["near"][0]["color"], json!("赤"));
        assert_eq!(ring_color_suggest(&c, "LS4").unwrap()["color"], json!("青"));
    }

    #[test]
    fn blade_set_without_a_row_comes_from_old_status() {
        let c = db();
        parts::blade_upsert(&c, "u", &body(json!({"equipment": "LS4", "group": "B", "thickness": 5, "currentDia": 310, "qty": 4})))
            .unwrap();
        parts::blade_upsert(&c, "u", &body(json!({"equipment": "LS4", "group": "A", "thickness": 10, "currentDia": 318}))).unwrap();
        let sets = blade_sets(&c, "LS4").unwrap();
        assert_eq!((sets[0]["group"].clone(), sets[1]["group"].clone()), (json!("A"), json!("B")));
        assert_eq!(
            (sets[1]["category"].clone(), sets[1]["use"].clone(), sets[1]["stored"].clone()),
            (json!("通常刃"), json!("使用中"), json!(false))
        );
        let wear = blade_wear_scale(&c, "LS4").unwrap();
        assert_eq!((wear["top"].clone(), wear["topFrom"].clone()), (json!(318.0), json!("max")));
    }

    #[test]
    fn carriage_roles_follow_history_order() {
        let c = db();
        for (car, at) in [("A台車", "2026-01-01"), ("B台車", "2026-01-02"), ("B台車", "2026-01-03")] {
            crate::bladeset_log::history_add(
                &c,
                "u",
                &body(json!({"equipment": "LS4", "carriage": car, "at": at, "detail": {"set": "A"}})),
            )
            .unwrap();
        }
        let s = carriage_state(&c, Some("LS4")).unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!((s[0]["carriage"].clone(), s[0]["role"].clone()), (json!("B台車"), json!("稼働中")));
        assert_eq!((s[1]["carriage"].clone(), s[1]["role"].clone()), (json!("A台車"), json!("組み替え対象")));
    }
}
