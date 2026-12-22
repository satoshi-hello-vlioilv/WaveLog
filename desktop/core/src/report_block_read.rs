//! 帳票ブロックを**読んで画面へ答える**側（P4・§9.783）。塊の一覧（`GET /api/report-block-master`）・見本のロット
//! （`GET /api/report-block-master/sample-record`）と、**帳票に出せる項目の候補**（[`field_catalog`]）。
//!
//! 候補は帳票ブロックの盤だけでなく、測定実績の一覧・ダッシュボードの列も読む（Python からは`/__core/report-block/op`の
//! `catalog`）——**「何を記録したか」の答えはここの1か所**。項目を足せば、どの画面にも同時に増える。
//!
//! 約束:
//!   * 候補の道は「記録の中の本当の置き場」（母材の欄は`mother.*`・`builtinPaths`）。記録に残らない欄は候補に出さず、出さない理由を書く
//!   * 仕掛の生の列は、一覧と同じ表（既定の表 → 無ければ先頭）の先頭1件から引く。読めなければその群だけ出さない
//!   * 塊の`[内容]`は、並び（JSON）と前からの書き方（`ラベル=道|幅x行`）の両方を読む

use crate::operation_read::{self, Row};
use crate::pyish::{py_int_str, py_str_or_empty, py_strip, take_chars, truthy};
use crate::report_block as rb;
use crate::report_sample::{sample_for, sample_record, RECORD_ID};
use crate::table_def::Fail;
use crate::{Ask, Reply};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashSet};
use std::sync::LazyLock;

/// 候補・見本・盤の語彙。
pub static VOCAB: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("report_block_vocab.json")).expect("report_block_vocab.json"));

const DECIMAL_MAX: i64 = 6;

// ---- 塊の中身 ------------------------------------------------------------------------------------------------------

fn int(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::Bool(b) => Some(i64::from(*b)),
        Value::String(t) => py_int_str(t),
        _ => None,
    }
}

fn word(x: &Row, k: &str) -> String {
    py_strip(&x.get(k).map(py_str_or_empty).unwrap_or_default()).to_string()
}

/// 書式。知らない種類・中身の無い「文字」は null（書式なし）。
fn format_of(v: Option<&Value>) -> Value {
    let Some(f) = v.and_then(Value::as_object) else { return Value::Null };
    let kind = word(f, "kind");
    let part = |k: &str, n: usize| take_chars(&f.get(k).map(py_str_or_empty).unwrap_or_default(), n);
    let mut out = match kind.as_str() {
        "number" => json!({"kind": kind, "decimals": int(f.get("decimals")).map(|n| n.clamp(0, DECIMAL_MAX)),
                           "thousands": f.get("thousands").is_some_and(truthy)}),
        "datetime" => json!({"kind": kind, "pattern": Some(part("pattern", 40)).filter(|p| !p.is_empty()).unwrap_or("yyyy/MM/dd".into())}),
        "text" => json!({"kind": kind}),
        _ => return Value::Null,
    };
    for k in ["prefix", "suffix"] {
        let t = part(k, 16);
        if !t.is_empty() {
            out[k] = json!(t);
        }
    }
    if kind == "text" && out.as_object().is_some_and(|o| o.len() == 1) {
        return Value::Null;
    }
    out
}

/// 1マス。道の無い値は空き・見出しは道を持たない・空きは字を持たない。
fn cell(x: &Row) -> Value {
    let (mut label, mut path) = (word(x, "label"), word(x, "path"));
    let mut kind = match word(x, "kind").as_str() {
        "value" => "value",
        "head" => "head",
        "blank" => "blank",
        _ if x.get("blank").is_some_and(truthy) => "blank",
        _ => "value",
    };
    if kind == "value" && path.is_empty() {
        kind = "blank";
    }
    if kind != "value" {
        path.clear();
    }
    if kind == "blank" {
        label.clear();
    }
    let size = |k: &str| int(x.get(k)).filter(|n| *n != 0).unwrap_or(1).clamp(1, rb::CONTENT_COLS_MAX);
    let value = kind == "value";
    let show = value && x.get("showLabel").is_none_or(truthy);
    let align = word(x, "align");
    json!({
        "label": label, "path": path, "blank": kind == "blank", "span": size("span"), "rows": size("rows"), "kind": kind, "showLabel": show,
        "stack": show && x.get("stack").is_some_and(truthy), "align": if rb::ALIGNS.contains(&align.as_str()) { align.as_str() } else { "" },
        "format": format_of(x.get("format")), "lot": x.get("lot").is_some_and(truthy),
    })
}

/// 前からの書き方の1行（`ラベル=道|幅x行`・`|幅`は空き・`=`が無ければ字がそのまま道）。
fn cell_of_line(line: &str) -> Value {
    let (body, tail) = line.split_once('|').unwrap_or((line, ""));
    let body = py_strip(body);
    let size = py_strip(tail).to_lowercase();
    let (wide, tall) = size.split_once('x').unwrap_or((&size, ""));
    let (label, path) = body.split_once('=').unwrap_or((body, body));
    let (label, path) = (py_strip(label), py_strip(path));
    let n = |t: &str| py_int_str(t).unwrap_or(1).clamp(1, rb::CONTENT_COLS_MAX);
    let x = json!({"label": if label.is_empty() { path } else { label }, "path": path, "span": n(wide), "rows": n(tall)});
    cell(x.as_object().expect("辞書"))
}

/// 塊の`[内容]` → マスの並び。
pub fn parse_content(text: &str) -> Vec<Value> {
    if py_strip(text).starts_with('[') {
        if let Ok(Value::Array(a)) = serde_json::from_str::<Value>(py_strip(text)) {
            return a.iter().filter_map(Value::as_object).map(cell).collect();
        }
    }
    text.split(['、', ',', '\r', '\n']).map(py_strip).filter(|x| !x.is_empty()).map(cell_of_line).collect()
}

/// 保存形 → 呼び名（語彙に無い・空は既定の呼び名）。
fn label_of(labels: &[(&'static str, &str)], v: &str) -> &'static str {
    labels.iter().find(|(_, x)| *x == v).unwrap_or(&labels[0]).0
}

fn block_of(d: &Row, editable: &BTreeSet<String>) -> Row {
    let builtin = word(d, "組み込みキー");
    let kind = rb::normalize_kind(d.get("種別"));
    let area = kind == rb::AREA_KIND;
    let enabled = d["有効"].is_null() || truthy(&d["有効"]);
    let (repeat, dir) = (rb::normalize_repeat(d.get("繰返")), rb::normalize_repeat_dir(d.get("繰返方向")));
    let (full, place) = (rb::normalize_full(d.get("最大表示")), rb::normalize_fact_label(d.get("欄のラベル位置")));
    let align = rb::normalize_fact_align(d.get("欄の揃え"));
    let content = py_str_or_empty(&d["内容"]);
    let own = |v: &str| if area { String::new() } else { v.to_string() };
    let out = json!({
        "id": d["ブロックID"], "equipment": word(d, "設備名"), "name": word(d, "ブロック名"), "order": d["表示順"],
        "span": rb::normalize_span(&d["幅"]), "rows": rb::normalize_rows(&d["行数"]), "content": content,
        "fields": if area { Vec::new() } else { parse_content(&content) }, "note": py_str_or_empty(&d["備考"]), "enabled": enabled,
        "enabledText": if enabled { "有効" } else { "無効" }, "cols": int(d.get("内訳列数")).unwrap_or(0),
        "contentEditable": builtin.is_empty() || editable.contains(&builtin), "builtin": builtin,
        "kindText": label_of(&rb::KIND_LABELS, &kind), "kind": kind, "text": py_str_or_empty(&d["文字"]),
        "repeat": own(&repeat), "repeatText": label_of(&rb::REPEAT_LABELS, &repeat),
        "repeatDirText": label_of(&rb::REPEAT_DIR_LABELS, &dir), "repeatDir": dir,
        "full": own(&full), "fullText": label_of(&rb::FULL_LABELS, &full),
        "labelPlaceText": label_of(&rb::FACT_LABELS, &place), "labelPlace": place,
        "factAlignText": label_of(&rb::ALIGN_LABELS, &align), "factAlign": align,
    });
    out.as_object().cloned().unwrap_or_default()
}

fn blocks(c: &Connection, include_disabled: bool) -> Result<Vec<Row>, Fail> {
    let editable = content_editable();
    let rows = rb::table().fetch(c, "", &[], None)?;
    Ok(rows.iter().map(|d| block_of(d, &editable)).filter(|b| include_disabled || b["enabled"] == json!(true)).collect())
}

/// その設備で使う塊（全設備の行＋その設備向けの行。設備が空なら全設備の行だけ）。
fn blocks_for(rows: &[Row], eq: &str) -> Vec<Row> {
    let hit = |e: &str| e.is_empty() || e == "*" || (!eq.is_empty() && crate::schedule_repo::stop_equipment_matches(&json!(e), &json!(eq)));
    rows.iter().filter(|b| b["enabled"] == json!(true) && hit(b["equipment"].as_str().unwrap_or(""))).cloned().collect()
}

/// 中身を直せる既定の塊（種が中身を持つ物と、既定のマスを持つ物）。
fn content_editable() -> BTreeSet<String> {
    let all = rb::seeds();
    all.builtins.iter().filter(|x| !x.content.is_empty()).map(|x| x.key.clone()).chain(all.cells.keys().cloned()).collect()
}

/// 塊の一覧（設備を渡すとその設備の姿）と、盤の語彙・候補。
pub fn list(c: &Connection, eq: &str, columns: &[(String, String)]) -> Result<Value, Fail> {
    let all = blocks(c, true)?;
    let mine = blocks_for(&all, eq);
    let builtins = |rows: &[Row]| -> BTreeSet<String> { rows.iter().map(|b| word(b, "builtin")).filter(|b| !b.is_empty()).collect() };
    let live = builtins(&mine);
    let off: Vec<String> = builtins(&all).into_iter().filter(|b| !live.contains(b)).collect();
    let words = |a: &[(&str, &str)]| -> Value { a.iter().map(|(label, v)| json!({"v": v, "label": label})).collect() };
    let seeds = rb::seeds();
    let v = &*VOCAB;
    let mut out = json!({
        "ok": true, "equipment": eq, "items": if eq.is_empty() { all } else { mine }, "builtinOff": off,
        "spans": rb::SPANS, "rows": rb::ROWS, "contentColsMax": rb::CONTENT_COLS_MAX, "decimalMax": DECIMAL_MAX,
        "builtinKeys": seeds.builtins.iter().map(|x| x.key.as_str()).collect::<Vec<_>>(), "contentEditable": content_editable(),
        "defaultCells": seeds.cells, "autoSeededCells": seeds.auto,
        "kinds": words(&rb::KIND_LABELS), "repeats": words(&rb::REPEAT_LABELS), "repeatDirs": words(&rb::REPEAT_DIR_LABELS),
        "fulls": words(&rb::FULL_LABELS), "factLabelPlaces": words(&rb::FACT_LABELS), "factAligns": words(&rb::ALIGN_LABELS),
        "aligns": words(&rb::ALIGN_LABELS), "catalog": field_catalog(c, eq, columns),
    });
    for k in ["pivotAxes", "axisLot", "cellKinds", "formatKinds", "datePatterns", "fields"] {
        out[k] = v[k].clone();
    }
    Ok(out)
}

// ---- 帳票に出せる項目の候補 ----------------------------------------------------------------------------------------

fn listed<'a>(key: &str) -> &'a [Value] {
    VOCAB[key].as_array().map_or(&[], Vec::as_slice)
}

fn text<'a>(x: &'a Value, k: &str) -> &'a str {
    x[k].as_str().unwrap_or("")
}

/// 呼び名と道の並びを、見本の値つきの候補へ。
fn with_sample<'a>(rows: impl Iterator<Item = &'a Value>) -> Vec<Value> {
    rows.map(|x| json!({"label": x["label"], "path": x["path"], "sample": sample_for(text(x, "path"), None)})).collect()
}

/// 組み込みの欄 → 記録の中の本当の置き場。知らない鍵は`settings.<鍵>`。
fn builtin_path(key: &str) -> String {
    VOCAB["builtinPaths"][key].as_str().map_or_else(|| format!("settings.{key}"), str::to_string)
}

/// 操業データ項目マスタから作る候補。
#[derive(Default)]
struct OwnFields {
    /// 準備の欄（測定画面がもともと持つ）
    prep: Vec<Value>,
    /// 現場で足した項目
    own: Vec<Value>,
    /// 紙に出せない欄の名前（記録に残らない）
    skipped: Vec<String>,
}

/// 同じ名前は先の1件だけ。
fn operation_fields(c: &Connection, eq: &str) -> Result<OwnFields, Fail> {
    let rows = if eq.is_empty() { operation_read::items(c, true)? } else { operation_read::items_for(c, eq, true)? };
    let (mut out, mut seen) = (OwnFields::default(), HashSet::new());
    for x in &rows {
        let (name, builtin, unit) = (word(x, "name"), word(x, "builtin"), word(x, "unit"));
        if name.is_empty() || !seen.insert(name.clone()) {
            continue;
        }
        if listed("unrecordedBuiltins").iter().any(|k| *k == json!(builtin)) {
            out.skipped.push(name);
            continue;
        }
        let path = if builtin.is_empty() { format!("settings.opData.{name}") } else { builtin_path(&builtin) };
        let note = if unit.is_empty() { word(x, "group") } else { format!("{}／{unit}", word(x, "group")) };
        let sample = sample_for(&path, Some((x, None)));
        let to = if builtin.is_empty() { &mut out.own } else { &mut out.prep };
        to.push(json!({"label": name, "unit": unit, "note": note, "path": path, "sample": sample}));
    }
    Ok(out)
}

fn stat_fields() -> Vec<Value> {
    let v = &*VOCAB;
    let mut out = Vec::new();
    for item in listed("statItems") {
        for agg in listed("statAggs") {
            let path = format!("stat.{}.{}", item[0].as_str().unwrap_or(""), agg[0].as_str().unwrap_or(""));
            let mut axes = Map::new();
            axes.insert(text(v, "axisItem").into(), item[1].clone());
            axes.insert(text(v, "axisAgg").into(), agg[1].clone());
            let label = format!("{} {}", item[1].as_str().unwrap_or(""), agg[1].as_str().unwrap_or(""));
            out.push(json!({"label": label, "sample": sample_for(&path, None), "path": path, "axes": axes}));
        }
    }
    out
}

/// 帳票に出せる項目の候補（群ごと）。中身の無い群は出さない。
pub fn field_catalog(c: &Connection, eq: &str, columns: &[(String, String)]) -> Vec<Value> {
    let fields = |f: fn(&str) -> bool| with_sample(listed("fields").iter().filter(|x| f(text(x, "path"))));
    let OwnFields { prep, own, skipped } = operation_fields(c, eq).unwrap_or_else(|e| {
        let line = format!("操業データ項目を読めません（帳票の候補から外します）: {e}");
        crate::mirror_service::app_log(crate::mirror_state::Level::Warning, &line);
        OwnFields::default()
    });
    let mut prep_note = "測定画面がもともと持っている入力欄です。".to_string();
    if !skipped.is_empty() {
        prep_note.push_str(&format!("（{} は画面で計算して出すだけで記録に残らないため、紙には出せません）", skipped.join("・")));
    }
    let grades = listed("qualityGrades").iter().map(|g| {
        let path = format!("qualityGrades.{}", g.as_str().unwrap_or(""));
        json!({"label": g, "sample": sample_for(&path, None), "path": path})
    });
    let source =
        columns.iter().map(|(n, v)| json!({"label": n, "path": format!("source.{n}"), "sample": if v.is_empty() { "（空）" } else { v }}));
    let source_group = format!("仕掛の生データ（{}列）", columns.len());
    let groups: Vec<(&str, &str, Vec<Value>)> = vec![
        ("仕掛（ロットの情報）", "測定を始めたときに仕掛データから写した値です。", fields(|p| p.starts_with("basic."))),
        ("準備で決めた値", &prep_note, prep),
        ("操業データ（現場で足した項目）", "操業データ項目マスタで足した入力欄です。項目を足すとここにも増えます。", own),
        ("品質等級（仕掛）", "仕掛データの品質グレードです。**値が入っていない等級は空欄になります。**", grades.collect()),
        (
            "品質情報（仕掛）",
            "仕掛データの異常情報です。改行を含む長い文になることがあるので、**幅と高さに余裕を持たせてください**。",
            with_sample(listed("lotInfo").iter()),
        ),
        (
            &source_group,
            "アプリが名前を付けていない列も含めて、**測定を始めたときの仕掛の行をそのまま**引きます。**元データにその列が無くなれば空欄になります**\
             （名前の付け替え・列の削除に追随しません）。見本は仕掛データの先頭1件の値です。",
            source.collect(),
        ),
        ("作業時間", "測定の開始・終了の記録です。", fields(|p| p.starts_with("workTime.") || p == "updatedAt")),
        ("計算した値", "実働時間・状態など、いくつかの値から作るものです。", with_sample(listed("calc").iter())),
        (
            "測定した値の統計",
            "このロットで測った値から作ります（MIN・MAX・平均・ばらつき・N数）。まだ測っていない項目は空欄になります。\
             **塊の「繰り返し」を「分割後の子ロットごと」にすると、その子ロットの条だけから数えた値になります**（§9.247 ②）。\
             板厚・板丈・肉厚は丈ごとに測るので子ロットには割り当てられず、「—」になります。",
            stat_fields(),
        ),
        (
            "子ロット（幅分割）",
            "塊の「繰り返し」を「分割後の子ロットごと」にしたとき、その回の子ロットを指します。繰り返していない塊では\
             **このロット自身**の値になります。",
            with_sample(listed("lot").iter()),
        ),
    ];
    groups
        .into_iter()
        .filter(|g| !g.2.is_empty())
        .map(|(group, note, items)| json!({"group": group, "note": note, "items": items}))
        .collect()
}

/// 仕掛データの列と、先頭1件の値（字）。一覧が開く表と同じ選び方（既定の表 → 無ければ先頭）。読めなければ空。
pub fn source_columns() -> Vec<(String, String)> {
    let read = || -> Result<Vec<(String, String)>, crate::tables::Fail> {
        let Some(key) = crate::datasource::dbs().and_then(|d| d.purpose_key(crate::datasource::PURPOSE_WORK)) else {
            return Ok(Vec::new());
        };
        crate::tables::sample_columns(&crate::tables::cfg(key)?, 400)
    };
    read().unwrap_or_else(|e| {
        crate::mirror_service::app_log(
            crate::mirror_state::Level::Info,
            &format!("仕掛の列を読めません（その群は候補に出しません）: {}", e.msg),
        );
        Vec::new()
    })
}

/// Python が読む候補（測定実績の一覧・ダッシュボードの列）と、仕掛の列の呼び名。
pub fn catalog_doc(eq: &str) -> Result<Value, Fail> {
    let c = open()?;
    let none = Vec::new();
    let lot: Vec<Value> = operation_read::VOCAB["autoValues"]
        .as_array()
        .unwrap_or(&none)
        .iter()
        .filter_map(|x| x["key"].as_str()?.strip_prefix("lot.").map(|k| json!({"key": k, "label": x["label"], "unit": x["unit"]})))
        .collect();
    Ok(json!({"ok": true, "groups": field_catalog(&c, eq, &source_columns()), "lotFields": lot}))
}

// ---- 口（GET） ------------------------------------------------------------------------------------------------------

fn open() -> Result<Connection, Fail> {
    let c = operation_read::open()?;
    crate::master_http::prepare(&c, rb::TABLE, rb::is_ready(&c)?, rb::ensure)?;
    Ok(c)
}

fn answer(ask: &Ask, fail: &str, f: impl FnOnce(&Connection, &str) -> Result<Value, Fail>) -> Reply {
    let eq = crate::query::get(ask.query, "equipment").unwrap_or_default();
    match open().and_then(|c| f(&c, py_strip(&eq))) {
        Ok(b) => Reply::json(200, &b),
        Err(e) => Reply::json(500, &json!({"error": format!("{fail}: {e}")})),
    }
}

/// `GET /api/report-block-master`。
pub fn list_get(ask: &Ask) -> Reply {
    answer(ask, "帳票ブロックマスタの読込に失敗しました", |c, eq| list(c, eq, &source_columns()))
}

/// `GET /api/report-block-master/sample-record`。
pub fn sample_record_get(ask: &Ask) -> Reply {
    answer(ask, "見本のロットを作れませんでした", |c, eq| {
        Ok(json!({"ok": true, "equipment": eq, "id": RECORD_ID, "record": sample_record(c, eq, &source_columns())}))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 候補の道はどれも見本の値を持つ() {
        // 見本に値の無い候補は、選んでも紙で確かめられない（道を1本足したら見本も足す）
        for list in ["fields", "calc", "lotInfo", "lot"] {
            for x in listed(list) {
                let p = text(x, "path");
                assert!(p == "settings.designFixText" || p == "qualityInfo" || sample_for(p, None) != "（値）", "{p}");
            }
        }
        assert!(stat_fields().iter().all(|x| !text(x, "sample").is_empty()));
    }

    #[test]
    fn 前からの書き方も並びも読める() {
        let cells = parse_content("ロット番号=basic.lotNo\n|2\nbasic.course|3x2");
        let pick = |i: usize, k: &str| cells[i][k].clone();
        assert_eq!((pick(0, "label"), pick(1, "blank"), pick(1, "span")), (json!("ロット番号"), json!(true), json!(2)));
        assert_eq!((pick(2, "label"), pick(2, "span"), pick(2, "rows")), (json!("basic.course"), json!(3), json!(2)));
        assert_eq!(parse_content(r#"[{"label":"x","path":"","kind":"value"}, 5]"#)[0]["kind"], json!("blank"));
    }
}
