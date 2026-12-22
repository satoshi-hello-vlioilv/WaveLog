//! 操業データ（項目・選択肢・入力フォーム）を**読んで画面へ答える**側（P4・§9.783）。
//!
//! 答える口は3つ: 項目の一覧（`GET /api/operation-item-master`）・選択肢の一覧（`GET /api/operation-choice-master`）・
//! 測定画面の入力フォーム（`GET /api/operation-form`）。測定画面の前提（選択肢の顔ぶれ）と帳票の候補も、ここの [`items_for`]・
//! [`choice_values`] を読む——**「この設備で使う項目」「選べる値」の答えはここの1か所**。
//!
//! 約束:
//!   * 語彙のうち「書く側が整えるのに使う物」は [`crate::operation_item`] の定数、画面が選ばせるためだけの物は
//!     `operation_vocab.json`（分類・一言・色の札の名前など）
//!   * 設備を渡すと、その設備向けの行＋全設備の行（同じ名前は名指しの行が勝つ）に、設備ごとの上書きを重ねる
//!   * 保存されている値が今の型で使えないときは、保存値（`…Saved`）と効いている値を分けて返す
//!   * 入力フォームは読めなくても 200 で返す（測定を止めない・理由は`error`）

use crate::choice_link::{links, Link};
use crate::operation_choice::{self, usage};
use crate::operation_item::{self as item, s, st, to_int};
use crate::operation_layout::override_map;
use crate::pyish::{casefold, py_str_or_empty, py_strip, truthy};
use crate::schedule_repo::stop_equipment_matches;
use crate::table_def::Fail;
use crate::{Ask, Reply};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

pub type Row = Map<String, Value>;

/// 画面が選ばせるための語彙（分類・一言・札の名前）。
pub static VOCAB: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("operation_vocab.json")).expect("operation_vocab.json"));

fn listed(key: &str, v: &str) -> bool {
    VOCAB[key].as_array().is_some_and(|a| a.iter().any(|x| x.as_str() == Some(v)))
}

/// 語彙の並び（`[{key, …}]`）から1件。
fn entry<'a>(list: &'a str, key: &str) -> Option<&'a Value> {
    VOCAB[list].as_array()?.iter().find(|x| x["key"].as_str() == Some(key))
}

fn number_type(kind: &str) -> bool {
    kind != "選択" && kind != "文字"
}

/// 選ばせ方の族（選ぶ／数／文字／出すだけ）。自動で入る値が最優先、次に組み込みの欄、最後に型。
pub fn widget_family(kind: &str, builtin: &str, auto: &str) -> &'static str {
    let named = |f: &str| match f {
        "number" => "number",
        "output" => "output",
        _ => "choice",
    };
    if !auto.is_empty() {
        "output"
    } else if !builtin.is_empty() {
        named(VOCAB["builtinFamilies"][builtin].as_str().unwrap_or("choice"))
    } else if number_type(kind) {
        "number"
    } else if kind == "選択" {
        "choice"
    } else {
        "text"
    }
}

/// いまの型で使える選ばせ方（使えない保存値は既定のプルダウン）。
fn widget_live(widget: &str, family: &str) -> String {
    let ok = VOCAB["widgetFamilies"][family].as_array().is_some_and(|a| a.iter().any(|x| x == widget));
    if ok { widget } else { item::WIDGET_SELECT }.to_string()
}

/// 役割（明示の設定 → 組み込みキーが兼ねる役割 → 無し）。
fn role_of(x: &Row) -> String {
    let r = item::normalize_role(x.get("role"));
    if r.is_empty() {
        item::normalize_role(x.get("builtin"))
    } else {
        r
    }
}

// ---- 項目の1行 -----------------------------------------------------------------------------------------------------

/// マスタの1行を、画面が使う形へ（`_row_to_item`）。
fn item_of(d: &Row) -> Row {
    let (builtin, auto) = (st(d.get("組み込みキー")), st(d.get("自動値")));
    let kind = item::normalize_item_type(d.get("型"));
    let family = widget_family(&kind, &builtin, &auto);
    let live = widget_live(&item::normalize_widget(d.get("入力方法")), family);
    let free = truthy(&d["手打ち可"]) && family == "choice" && !listed("freeTextNoRoom", &live);
    let mut x = Row::new();
    for part in
        [identity(d, &kind, &builtin), arrangement(d), input(d, family, &live, free), display(d), role_auto(d, &kind, &builtin, &auto)]
    {
        x.extend(part.as_object().cloned().unwrap_or_default());
    }
    x
}

/// NULL を `null_as` と読む入切。
fn on(d: &Row, key: &str, null_as: bool) -> bool {
    if d[key].is_null() {
        null_as
    } else {
        truthy(&d[key])
    }
}

fn identity(d: &Row, kind: &str, builtin: &str) -> Value {
    json!({
        "id": d["項目ID"], "equipment": st(d.get("設備名")), "group": st(d.get("群")), "name": st(d.get("項目名")), "order": d["表示順"],
        "type": kind, "decimals": d["小数桁"], "min": d["最小値"], "max": d["最大値"], "choice": st(d.get("選択肢名")),
        "unit": st(d.get("単位")), "required": on(d, "必須", false), "note": s(d.get("備考")), "enabled": on(d, "有効", true), "builtin": builtin,
    })
}

fn arrangement(d: &Row) -> Value {
    let layout = item::normalize_layout(d.get("並べ方"));
    let usable = listed("layoutWidgets", &item::normalize_widget(d.get("入力方法")));
    let when = s(d.get("表示条件")).replace('、', ",");
    json!({
        "overrides": override_map(d.get("設備別レイアウト")), "place": item::normalize_place(d.get("置き場")),
        "span": item::normalize_span(d.get("列幅")), "fold": on(d, "群折りたたみ", false),
        "showWhen": when.split(',').filter(|x| !py_strip(x).is_empty()).collect::<Vec<_>>(),
        "layout": if usable { layout.as_str() } else { item::LAYOUT_AUTO }, "layoutSaved": layout,
        "groupSpan": item::normalize_group_span(d.get("群幅")), "dummy": on(d, "ダミー", false),
        "recordShow": on(d, "記録表示", true), "recordGroup": st(d.get("記録群")), "recordOrder": to_int(&d["記録順"]),
    })
}

fn input(d: &Row, family: &str, live: &str, free: bool) -> Value {
    let add = on(d, "手打ちを登録", false);
    json!({
        "widget": item::normalize_widget(d.get("入力方法")), "widgetFamily": family, "widgetLive": live, "initial": s(d.get("初期値")),
        "freeText": free, "freeTextSaved": on(d, "手打ち可", false), "step": item::normalize_step(d.get("ステップ量")),
        "noBlank": on(d, "空欄なし", false) && family == "choice",
        "minFrom": item::normalize_limit_source(d.get("最小の出どころ")), "maxFrom": item::normalize_limit_source(d.get("最大の出どころ")),
        "choiceOrder": item::normalize_choice_order(d.get("選択肢の並び")), "roundMode": item::normalize_round_mode(d.get("丸め方")),
        "inlineAdd": add && family == "choice" && free, "inlineAddSaved": add,
    })
}

fn display(d: &Row) -> Value {
    let place = item::normalize_unit_place(d.get("単位位置"));
    // 「内部」は面の無い選ばせ方では使えない。保存値はそのまま返し、効いている値だけ既定へ倒す
    let blocked = place == "内部" && listed("unitInNoFace", &item::normalize_widget(d.get("入力方法")));
    let (color, shape, size) = item::normalize_look(&s(d.get("意匠")));
    json!({
        "unitPlace": if blocked { item::UNIT_PLACE_DEFAULT } else { place.as_str() }, "unitPlaceSaved": place,
        "align": item::normalize_align(d.get("文字寄せ")), "valueFormat": item::normalize_value_format(d.get("表示書式")),
        "digits": item::normalize_digits(d.get("表示桁数")), "look": {"color": color, "shape": shape, "size": size},
        "blankTint": item::normalize_blank_tint(d.get("未入力配色")), "sourceNote": item::normalize_source_note(d.get("出どころ表示")),
    })
}

fn role_auto(d: &Row, kind: &str, builtin: &str, auto: &str) -> Value {
    let role = item::normalize_role(d.get("役割"));
    let known = entry("autoValues", auto);
    let word = |k: &str| known.map_or("", |x| x[k].as_str().unwrap_or(""));
    let fill = if widget_family(kind, builtin, auto) == "output" {
        "computed"
    } else if listed("lotPresetKeys", builtin) {
        "preset"
    } else {
        ""
    };
    json!({
        "role": role, "roleLive": if role.is_empty() { item::normalize_role(Some(&json!(builtin))) } else { role.clone() },
        "autoFill": fill, "autoValue": auto, "autoValueKnown": auto.is_empty() || known.is_some(),
        "autoValueLabel": if known.is_some() { word("label") } else { auto }, "autoValueGroup": word("group"), "autoValueNote": word("note"),
        "autoFormula": st(d.get("自動計算式")),
    })
}

fn text<'a>(x: &'a Row, k: &str) -> &'a str {
    x.get(k).and_then(Value::as_str).unwrap_or("")
}

/// マスタの全部の行（表示順 → ID）。
pub fn items(c: &Connection, include_disabled: bool) -> Result<Vec<Row>, Fail> {
    let rows = item::def().fetch(c, "", &[], None)?;
    Ok(rows.iter().map(item_of).filter(|x| include_disabled || x["enabled"] == json!(true)).collect())
}

/// その設備で使う行だけを残す（設備が空なら全設備の行だけ）。同じ名前は2つ並べず、名指しの行が勝つ。
pub(crate) fn pick_for_equipment<T>(rows: Vec<T>, eq: &str, key: impl Fn(&T) -> (String, String)) -> Vec<T> {
    let common = |e: &str| e.is_empty() || e == "*";
    let hit = |e: &str| common(e) || (!eq.is_empty() && stop_equipment_matches(&json!(e), &json!(eq)));
    let rows: Vec<T> = rows.into_iter().filter(|x| hit(&key(x).0)).collect();
    if eq.is_empty() {
        return rows;
    }
    let named: HashSet<String> = rows.iter().map(&key).filter(|(e, _)| !common(e)).map(|(_, n)| n).collect();
    let mut seen = HashSet::new();
    rows.into_iter()
        .filter(|x| {
            let (e, name) = key(x);
            !(named.contains(&name) && common(&e)) && seen.insert(name)
        })
        .collect()
}

/// その設備の項目（設備ごとの上書きを重ね、上書き後の順に並べる）。設備が空なら全設備の行を共通の形のまま。
pub fn items_for(c: &Connection, eq: &str, include_disabled: bool) -> Result<Vec<Row>, Fail> {
    let eq = py_strip(eq);
    let rows = pick_for_equipment(items(c, include_disabled)?, eq, |x| (text(x, "equipment").into(), text(x, "name").into()));
    let mut out: Vec<Row> = rows.into_iter().map(|x| with_override(x, eq)).collect();
    if !eq.is_empty() {
        let num = |x: &Row, k: &str| x.get(k).and_then(Value::as_f64);
        let rank = |x: &Row| (num(x, "order").unwrap_or(1e9), num(x, "id").unwrap_or(0.0));
        out.sort_by(|a, b| rank(a).partial_cmp(&rank(b)).unwrap_or(std::cmp::Ordering::Equal));
    }
    Ok(out)
}

/// 設備ごとの上書きを重ねる。どこから来た並びかを `layoutFrom` で名乗る。
fn with_override(mut x: Row, eq: &str) -> Row {
    let ov = x["overrides"].get(eq).and_then(Value::as_object).filter(|_| !eq.is_empty()).cloned();
    x.insert("layoutFrom".into(), json!(if ov.is_some() { eq } else { "共通" }));
    for (k, v) in ov.unwrap_or_default() {
        let put = match k.as_str() {
            "place" => json!(item::normalize_place(Some(&v))),
            "group" => json!(st(Some(&v))),
            "order" => match to_int(&v) {
                Some(n) => json!(n),
                None => continue,
            },
            "span" => json!(item::normalize_span(Some(&v))),
            "groupSpan" => json!(item::normalize_group_span(Some(&v))),
            "fold" | "dummy" => json!(truthy(&v)),
            _ => {
                let words = match &v {
                    Value::Array(a) => a.iter().map(py_str_or_empty).collect::<Vec<_>>().join(","),
                    other => py_str_or_empty(other),
                };
                json!(words.split(',').map(py_strip).filter(|w| !w.is_empty()).collect::<Vec<_>>())
            }
        };
        x.insert(k, put);
    }
    x
}

// ---- 選択肢 --------------------------------------------------------------------------------------------------------

/// 選択肢の1行。
#[derive(Debug, Clone)]
pub struct Choice {
    pub id: Value,
    pub name: String,
    pub value: String,
    pub order: Value,
    pub enabled: bool,
    pub note: String,
    pub reading: String,
    pub equipment: String,
    pub used: i64,
    pub parent_value: String,
}

/// 選択肢の全部の行（まとまり → 表示順 → ID）。
pub fn choices(c: &Connection, include_disabled: bool) -> Result<Vec<Choice>, Fail> {
    let rows = operation_choice::def().fetch(c, "", &[], None)?;
    Ok(rows
        .iter()
        .map(|d| Choice {
            id: d["選択肢ID"].clone(),
            name: st(d.get("選択肢名")),
            value: s(d.get("値")),
            order: d["表示順"].clone(),
            enabled: on(d, "有効", true),
            note: s(d.get("説明")),
            reading: s(d.get("よみ")),
            equipment: s(d.get("対象設備")),
            used: to_int(&d["使用回数"]).unwrap_or(0),
            parent_value: s(d.get("親の値")),
        })
        .filter(|r| include_disabled || r.enabled)
        .collect())
}

/// 対象設備・親の値が合うか（書いていない行・渡していない相手には、いつも合う）。
fn meets(stored: &str, want: &str) -> bool {
    want.is_empty() || py_strip(stored).is_empty() || stop_equipment_matches(&json!(stored), &json!(want))
}

/// 「よく使う順」なら使った回数の多い順（同じ回数は元の並びのまま）。
fn by_use<'a>(mut rows: Vec<&'a Choice>, order: &str) -> Vec<&'a Choice> {
    if !order.is_empty() {
        rows.sort_by_key(|r| std::cmp::Reverse(r.used));
    }
    rows
}

/// 1つのまとまりの**選べる値**（空の値・大文字小文字のゆれは1つに）。設備・親の値を渡すとそれで絞る。
pub fn choice_values(rows: &[Choice], name: &str, eq: &str, order: &str, parent: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let hit: Vec<&Choice> = rows
        .iter()
        .filter(|r| r.name == name && !r.value.is_empty() && meets(&r.equipment, eq) && meets(&r.parent_value, parent))
        .filter(|r| seen.insert(casefold(&r.value)))
        .collect();
    by_use(hit, order).into_iter().map(|r| r.value.clone()).collect()
}

/// {まとまり: {値: 説明（かよみ）}}。書いていない値は載せない。
fn side_words(rows: &[Choice], eq: &str, word: impl Fn(&Choice) -> &str) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut out: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for r in rows.iter().filter(|r| !r.name.is_empty() && !word(r).is_empty() && meets(&r.equipment, eq)) {
        out.entry(r.name.clone()).or_default().insert(r.value.clone(), word(r).to_string());
    }
    out
}

fn choice_names(rows: &[Choice]) -> BTreeSet<&str> {
    rows.iter().map(|r| r.name.as_str()).filter(|n| !n.is_empty()).collect()
}

/// まとまりごとの手掛かり（使っている項目・群・数）。
fn choice_hints(items: &[Row]) -> Map<String, Value> {
    let mut out: BTreeMap<&str, (Vec<&str>, Vec<&str>)> = BTreeMap::new();
    for x in items.iter().filter(|x| !text(x, "choice").is_empty()) {
        let slot = out.entry(text(x, "choice")).or_default();
        slot.0.push(text(x, "name"));
        let g = text(x, "group");
        if !g.is_empty() && !slot.1.contains(&g) {
            slot.1.push(g);
        }
    }
    out.into_iter().map(|(k, (i, g))| (k.to_string(), json!({"count": i.len(), "items": i, "groups": g}))).collect()
}

/// 組み込みの欄が使うまとまりの名前（項目が選んでいればそれ・無ければ元のマスタの名前）。
fn builtin_choice_name(items: &[Row], key: &str) -> String {
    let legacy = operation_choice::legacy_groups().into_iter().find(|(_, k)| *k == key).map_or("", |(g, _)| g);
    let own = items.iter().find(|x| text(x, "builtin") == key).map_or("", |x| text(x, "choice"));
    if own.is_empty() { legacy } else { own }.to_string()
}

/// 測定画面が開くときに読む選択肢（組み込みの欄ごと）。オペレータだけは設備で絞った顔ぶれも返す。
pub fn measure_choices(c: &Connection, eq: &str) -> Result<Value, Fail> {
    let (all, rows) = (items(c, true)?, choices(c, false)?);
    let of = |key: &str, eq: &str| choice_values(&rows, &builtin_choice_name(&all, key), eq, "", "");
    let mut out = Map::new();
    for (_, key) in operation_choice::legacy_groups() {
        out.insert(key.to_string(), json!(of(key, "")));
    }
    out.insert("operatorForEquipment".into(), json!(of("operator", eq)));
    Ok(Value::Object(out))
}

// ---- 上下限・役割 --------------------------------------------------------------------------------------------------

/// 上下限をマスタから引いた値。引けなければ null（0 にしない）。
fn resolve_limit(c: &Connection, key: &str, eq: &str) -> Value {
    let v = |col: &str| crate::schedule_repo::equipment_value(c, &json!(eq), col);
    match key {
        "equipment.maxLineSpeed" => {
            v("最大ライン速度").and_then(|x| crate::equipment_master::normalize_max_line_speed(Some(&x))).map_or(Value::Null, |n| json!(n))
        }
        "equipment.maxStrips" => json!(crate::equipment_master::clamp_max_strips(v("最大条数").as_ref()) as f64),
        _ => Value::Null,
    }
}

type Holders = BTreeMap<String, Vec<Value>>;

/// 役割 → 担っている欄。明示の設定が1つでもあれば、組み込みで兼ねていただけの欄は身を引く（2つ目の戻り値）。
fn role_holders(items: &[Row]) -> (Holders, Vec<Value>) {
    let mut holders = Holders::new();
    for x in items.iter().filter(|x| x["enabled"] == json!(true)) {
        let role = role_of(x);
        if !role.is_empty() {
            let explicit = !text(x, "role").is_empty();
            let one = json!({"id": x["id"], "name": x["name"], "builtin": x["builtin"], "explicit": explicit});
            holders.entry(role).or_default().push(one);
        }
    }
    let mut stepped = Vec::new();
    for key in item::ROLE_KEYS {
        let Some(hs) = holders.get_mut(key).filter(|h| h.len() > 1 && h.iter().any(|x| x["explicit"] == json!(true))) else { continue };
        let (keep, down): (Vec<Value>, Vec<Value>) = std::mem::take(hs).into_iter().partition(|x| x["explicit"] == json!(true));
        *hs = keep;
        stepped.extend(down.into_iter().map(|mut x| {
            x["role"] = json!(key);
            x
        }));
    }
    (holders, stepped)
}

fn role_report(items: &[Row]) -> Value {
    let (holders, stepped) = role_holders(items);
    let none = Vec::new();
    let roles: Vec<Value> = VOCAB["roles"]
        .as_array()
        .unwrap_or(&none)
        .iter()
        .map(|r| {
            let hs = holders.get(r["key"].as_str().unwrap_or("")).unwrap_or(&none);
            let mut out = r.clone();
            out["steppedDown"] = stepped.iter().filter(|x| x["role"] == r["key"]).cloned().collect();
            out["state"] = json!(["none", "ok", "dup"][hs.len().min(2)]);
            out["holders"] = json!(hs);
            out
        })
        .collect();
    let keys = |f: &dyn Fn(&Value) -> bool| roles.iter().filter(|r| f(r)).map(|r| r["key"].clone()).collect::<Vec<_>>();
    let missing = keys(&|r| r["required"] == json!(true) && r["state"] == "none");
    let dup = keys(&|r| r["state"] == "dup");
    json!({"ok": missing.is_empty() && dup.is_empty(), "missing": missing, "duplicated": dup, "roles": roles, "steppedDown": stepped})
}

// ---- 画面へ答える本文 ----------------------------------------------------------------------------------------------

/// 設定窓の語彙。
pub fn vocabulary() -> Map<String, Value> {
    let v = &*VOCAB;
    let blocked: Vec<&str> = item::WIDGETS.into_iter().filter(|w| listed("unitInNoFace", w)).collect();
    let families: Map<String, Value> = item::ITEM_TYPES.iter().map(|t| ((*t).into(), json!(widget_family(t, "", "")))).collect();
    let mut out = json!({
        "types": item::ITEM_TYPES, "places": item::PLACES, "spans": item::SPANS, "gridCols": item::GRID_COLS, "spanUnit": item::SPAN_UNIT,
        "roundModes": item::ROUND_MODES, "unitPlaces": item::UNIT_PLACES, "aligns": item::ALIGNS, "valueFormats": item::VALUE_FORMATS,
        "layouts": item::LAYOUTS, "lookColors": item::LOOK_COLORS, "lookShapes": item::LOOK_SHAPES, "lookSizes": item::LOOK_SIZES,
        "widgets": item::WIDGETS, "unitInBlocked": blocked, "unitInFreeTextBlocked": [], "freeTextBlocked": v["freeTextNoRoom"],
        "choiceOrders": item::CHOICE_ORDERS, "typeFamilies": families, "choiceTypes": ["選択"],
        "numberTypes": item::ITEM_TYPES.into_iter().filter(|t| number_type(t)).collect::<Vec<_>>(),
        "builtinKeys": item::BUILTIN_SEEDS.iter().map(|x| x.0).collect::<Vec<_>>(),
        "blankTints": item::BLANK_TINTS, "blankTintNone": "なし", "sourceNotePlaces": item::SOURCE_NOTE_PLACES,
    });
    for k in [
        "layoutWidgets",
        "lookSlugs",
        "choiceOrderWidgets",
        "widgetGroups",
        "widgetFamilies",
        "builtinFamilies",
        "sourceNoteKeys",
        "autoFills",
        "autoValues",
        "autoFormulaKey",
        "roles",
    ] {
        out[k] = v[k].clone();
    }
    out.as_object().cloned().unwrap_or_default()
}

/// 項目の一覧（設備を渡すとその設備の姿）。見本の値と、使える選択肢・上下限の出どころ・役割の過不足も添える。
pub fn item_list(c: &Connection, eq: &str) -> Result<Value, Fail> {
    let all = items(c, true)?;
    let mut rows = if eq.is_empty() { all.clone() } else { items_for(c, eq, true)? };
    let every = choices(c, true)?;
    let live: Vec<Choice> = every.iter().filter(|r| r.enabled).cloned().collect();
    for x in &mut rows {
        let (builtin, name) = (text(x, "builtin"), text(x, "name"));
        let path = if builtin.is_empty() { format!("settings.opData.{name}") } else { format!("settings.{builtin}") };
        let first = choice_values(&live, text(x, "choice"), eq, "", "").into_iter().next().filter(|_| !text(x, "choice").is_empty());
        let sample = crate::report_sample::sample_for(&path, Some((&*x, first.as_deref())));
        x.insert("sample".into(), json!(sample));
    }
    let none = Vec::new();
    let limits: Vec<Value> = VOCAB["limitSources"]
        .as_array()
        .unwrap_or(&none)
        .iter()
        .map(|l| {
            let mut l = l.clone();
            l["value"] = if eq.is_empty() || eq == "*" { Value::Null } else { resolve_limit(c, l["key"].as_str().unwrap_or(""), eq) };
            l
        })
        .collect();
    let mut out = json!({
        "ok": true, "equipment": eq, "roleReport": role_report(&rows), "items": rows, "choiceNames": choice_names(&every), "limitSources": limits,
        "choiceNotes": side_words(&live, "", |r| &r.note), "choiceUsage": usage(c).unwrap_or_default(), "choiceHints": choice_hints(&all),
    });
    out.as_object_mut().expect("本文は辞書").extend(vocabulary());
    Ok(out)
}

/// 選択肢の一覧（値の行・まとまり・親子・子の候補を絞る親の値）。
pub fn choice_list(c: &Connection) -> Result<Value, Fail> {
    let (rows, links) = (choices(c, true)?, links(c, false)?);
    let usage = usage(c).unwrap_or_default();
    let used = |n: &str| usage.get(n).cloned().unwrap_or_default();
    let parent_of: HashMap<&str, &str> = links.iter().map(|l| (l.child.as_str(), l.parent.as_str())).collect();
    let parent = |n: &str| parent_of.get(n).copied().unwrap_or("");
    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({"id": r.id, "name": r.name, "value": r.value, "order": r.order, "enabled": r.enabled, "note": r.note, "reading": r.reading,
                   "equipment": r.equipment, "used": r.used, "parentValue": r.parent_value, "usedBy": used(&r.name).join("、"), "parent": parent(&r.name)})
        })
        .collect();
    let legacy: Vec<&str> = operation_choice::legacy_groups().into_iter().map(|(g, _)| g).collect();
    let names = choice_names(&rows);
    let groups: Vec<Value> = names
        .iter()
        .map(|n| {
            let mine: Vec<&Choice> = rows.iter().filter(|r| r.name == *n).collect();
            json!({"name": n, "count": mine.len(), "live": mine.iter().filter(|r| r.enabled).count(), "usedBy": used(n),
                   "hasEquipment": mine.iter().any(|r| !r.equipment.is_empty()), "hasReading": mine.iter().any(|r| !r.reading.is_empty()),
                   "legacy": legacy.contains(n), "parent": parent(n),
                   "children": links.iter().filter(|l| l.parent == *n).map(|l| l.child.as_str()).collect::<Vec<_>>()})
        })
        .collect();
    let live: Vec<Choice> = rows.iter().filter(|r| r.enabled).cloned().collect();
    let parents: Map<String, Value> =
        parent_of.iter().map(|(ch, pa)| ((*ch).into(), json!(choice_values(&live, pa, "", "", "")))).collect();
    Ok(json!({"ok": true, "items": items, "names": names, "usage": usage, "groups": groups, "legacyGroups": legacy,
              "links": links.iter().map(link_json).collect::<Vec<_>>(), "parentValues": parents}))
}

fn link_json(l: &Link) -> Value {
    json!({"id": l.id, "parent": l.parent, "child": l.child, "note": l.note, "enabled": l.enabled})
}

/// 入力フォームの材料（選択肢・説明・よみ・親子）。
struct Form {
    rows: Vec<Choice>,
    notes: BTreeMap<String, BTreeMap<String, String>>,
    readings: BTreeMap<String, BTreeMap<String, String>>,
    parent_of: HashMap<String, String>,
    /// まとまり → それを使っている最初の項目（親の欄を名指すため）
    holder: HashMap<String, Value>,
}

impl Form {
    fn read(c: &Connection, eq: &str, items: &[Row]) -> Result<Form, Fail> {
        let rows: Vec<Choice> = choices(c, false)?.into_iter().filter(|r| meets(&r.equipment, eq)).collect();
        let mut holder = HashMap::new();
        for x in items.iter().filter(|x| !text(x, "choice").is_empty()) {
            holder.entry(text(x, "choice").to_string()).or_insert_with(|| json!({"name": x["name"], "builtin": x["builtin"]}));
        }
        Ok(Form {
            notes: side_words(&rows, "", |r| &r.note),
            readings: side_words(&rows, "", |r| &r.reading),
            parent_of: links(c, false)?.into_iter().map(|l| (l.child, l.parent)).collect(),
            rows,
            holder,
        })
    }

    /// まとまりの値を並びのまま（同じ字の重なりも畳まない——行の数がそのまま札の数）。
    fn values(&self, name: &str, order: &str) -> Vec<&str> {
        by_use(self.rows.iter().filter(|r| r.name == name).collect(), order).into_iter().map(|r| r.value.as_str()).collect()
    }

    /// 1欄ぶんの選択肢まわりの鍵。
    fn choice_keys(&self, x: &Row, eq: &str) -> Value {
        let name = text(x, "choice");
        if name.is_empty() {
            return json!({"choices": [], "choiceNotes": {}, "choiceReadings": {}, "choiceMissing": false, "choiceParent": "", "parentField": null,
                          "choicesByParent": {}});
        }
        let order = if listed("choiceOrderWidgets", text(x, "widgetLive")) { text(x, "choiceOrder") } else { "" };
        let parent = self.parent_of.get(name).map_or("", String::as_str);
        let by_parent: Map<String, Value> = self
            .values(parent, "")
            .iter()
            .filter(|_| !parent.is_empty())
            .map(|pv| ((*pv).into(), json!(choice_values(&self.rows, name, eq, order, pv))))
            .collect();
        json!({
            "choices": self.values(name, order), "choiceNotes": self.notes.get(name).cloned().unwrap_or_default(),
            "choiceReadings": self.readings.get(name).cloned().unwrap_or_default(), "choiceMissing": !self.rows.iter().any(|r| r.name == name),
            "choiceParent": parent, "parentField": self.holder.get(parent).cloned(), "choicesByParent": by_parent,
        })
    }
}

/// 測定画面の入力フォーム（その設備の項目に、選択肢・上下限を解いて添える）。
pub fn form(c: &Connection, eq: &str) -> Result<Value, Fail> {
    let items_eq = items_for(c, eq, false)?;
    let f = Form::read(c, eq, &items_eq)?;
    let builtins =
        |rows: &[Row]| -> BTreeSet<String> { rows.iter().map(|x| text(x, "builtin").to_string()).filter(|b| !b.is_empty()).collect() };
    let live = builtins(&items_eq);
    let down: BTreeSet<String> =
        role_holders(&items_eq).1.iter().map(|x| py_str_or_empty(&x["builtin"])).filter(|b| !b.is_empty()).collect();
    let off: BTreeSet<String> = builtins(&items(c, true)?).into_iter().filter(|b| !live.contains(b)).chain(down.iter().cloned()).collect();
    let mut out = Vec::new();
    for mut x in items_eq {
        if down.contains(text(&x, "builtin")) {
            continue;
        }
        let keys = f.choice_keys(&x, eq);
        x.extend(keys.as_object().cloned().unwrap_or_default());
        for (side, col) in [("min", "minFrom"), ("max", "maxFrom")] {
            let key = text(&x, col).to_string();
            if key.is_empty() {
                continue;
            }
            let v = resolve_limit(c, &key, eq);
            x.insert(format!("{col}Label"), entry("limitSources", &key).map_or(json!(""), |l| l["label"].clone()));
            x.insert(format!("{col}Missing"), json!(v.is_null()));
            x.insert(side.into(), v);
        }
        out.push(x);
    }
    let v = &*VOCAB;
    Ok(json!({
        "ok": true, "equipment": eq, "items": out, "builtinOff": off, "autoValues": v["autoValues"], "autoFormulaKey": v["autoFormulaKey"],
        "limitSources": v["limitSources"], "gridCols": item::GRID_COLS, "spanUnit": item::SPAN_UNIT, "widgets": item::WIDGETS,
        "widgetFamilies": v["widgetFamilies"], "places": item::PLACES,
    }))
}

// ---- 口（GET） ------------------------------------------------------------------------------------------------------

/// マスタを開いて、表をそろえてから読む（選択肢は元の6マスタからの移行も1度だけ）。
pub fn open() -> Result<Connection, Fail> {
    let c = crate::master_http::open_master()?;
    item::ready_once(&c)?;
    crate::master_http::ready(&c, &operation_choice::def(), operation_choice::ensure)?;
    Ok(c)
}

fn equipment_of(ask: &Ask) -> String {
    py_strip(&crate::query::get(ask.query, "equipment").unwrap_or_default()).to_string()
}

fn answer(what: &str, r: Result<Value, Fail>) -> Reply {
    match r {
        Ok(b) => Reply::json(200, &b),
        Err(e) => Reply::json(500, &json!({"error": format!("{what}の読込に失敗しました: {e}")})),
    }
}

/// `GET /api/operation-item-master`。
pub fn item_list_get(ask: &Ask) -> Reply {
    answer("操業データ項目マスタ", open().and_then(|c| item_list(&c, &equipment_of(ask))))
}

/// `GET /api/operation-choice-master`。測定画面を1度も開いていない端末でも同じものが見えるよう、ここでも移行を試す。
pub fn choice_list_get(_ask: &Ask) -> Reply {
    let run = || {
        let c = open()?;
        operation_choice::migrate_quietly(&c);
        choice_list(&c)
    };
    answer("操業データ選択肢マスタ", run())
}

/// `GET /api/operation-form`。読めなくても画面を止めない（空で返し、理由は`error`）。
pub fn form_get(ask: &Ask) -> Reply {
    let eq = equipment_of(ask);
    let body = open().and_then(|c| form(&c, &eq)).unwrap_or_else(|e| {
        json!({"ok": true, "equipment": eq, "items": [], "builtinOff": [], "gridCols": item::GRID_COLS,
               "error": format!("操業データの項目を読めませんでした: {e}")})
    });
    Reply::json(200, &body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 語彙の鍵は書く側の定数と同じ() {
        let keys = |list: &str| -> Vec<String> {
            VOCAB[list].as_array().unwrap().iter().map(|x| x["key"].as_str().unwrap().to_string()).collect()
        };
        assert_eq!(keys("roles"), item::ROLE_KEYS);
        assert_eq!(keys("limitSources"), item::LIMIT_SOURCE_KEYS);
        let inside = |list: &str| {
            for w in VOCAB[list].as_array().unwrap() {
                assert!(item::WIDGETS.contains(&w.as_str().unwrap()), "{list}: {w}");
            }
        };
        ["layoutWidgets", "choiceOrderWidgets", "unitInNoFace", "freeTextNoRoom"].into_iter().for_each(inside);
        // 選ばせ方は、束にも族にも1つも漏れなく載る（束は1回ずつ）
        let mut grouped: Vec<&str> = VOCAB["widgetGroups"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| g["items"].as_array().unwrap())
            .map(|x| x.as_str().unwrap())
            .collect();
        let mut all = item::WIDGETS.to_vec();
        grouped.sort_unstable();
        all.sort_unstable();
        assert_eq!(grouped, all);
    }

    #[test]
    fn 同じ名前は名指しの行が勝つ() {
        let rows = vec![("*", "速度", 1), ("LS4", "速度", 2), ("", "張力", 3), ("LS3", "張力", 4)];
        let pick = |eq: &str| pick_for_equipment(rows.clone(), eq, |x| (x.0.into(), x.1.into())).iter().map(|x| x.2).collect::<Vec<_>>();
        assert_eq!((pick("LS4"), pick("LS3"), pick("")), (vec![2, 3], vec![1, 4], vec![1, 3]));
    }

    #[test]
    fn 設備ごとの上書きは1つ残らず効く() {
        // 保存できるのに測定画面が変わらない設定を作らない（出す/出さないは設備ごとに持たない＝[設備名]が担う）
        let base =
            json!({"place": "準備", "group": "g", "order": 1, "span": 2, "groupSpan": 0, "fold": false, "showWhen": [], "dummy": false});
        let other = json!({"place": "入力内容", "group": "別", "order": 99, "span": 12, "groupSpan": 6, "fold": true, "showWhen": ["板厚"], "dummy": true});
        let (mut own, other) = (base.as_object().unwrap().clone(), other.as_object().unwrap());
        own.insert("overrides".into(), json!({"LS4": other}));
        let there = with_override(own.clone(), "LS4");
        assert!(other.iter().all(|(k, v)| there[k] == *v), "{there:?}");
        assert_eq!((there["layoutFrom"].clone(), with_override(own, "LS3")["group"].clone()), (json!("LS4"), json!("g")));
        // 書く側が設備ごとに持てる鍵は、ここで試した鍵とちょうど同じ
        assert!(crate::operation_layout::KEYS.iter().all(|k| other.contains_key(*k)) && crate::operation_layout::KEYS.len() == other.len());
    }
}
