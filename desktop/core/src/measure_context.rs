//! 測定画面を開くときの材料 `GET /api/measurement/context?lot=…&equipment=…`（§9.809）。
//!
//! 1回で答えるもの: そのロットの品質情報・準備で選ぶ選択肢（[`operation_choice::measure`]）・その設備の事実
//! （最大条数・区分・使わない入力内容）・選択肢の使用回数。別々の口にすると「選択肢は出たが並びは前のまま」の瞬間ができる。
//!
//! 約束:
//!   * **品質情報も選択肢も、読めなくても測定は止めない**。黙って空にせず `diagnostics` に理由を書き、ログにも残す
//!   * 品質データは役割で引き（キーの綴りで探さない・§9.87）、[`tables::cfg`] の写しを読む（共有は直接読まない・§9.582）
//!   * 開く前に存在を確かめない（§9.108・§9.317。確認の1行だけが「アクセスが拒否されました」で断られることがある）
//!   * 区分が未設定なら空で返す（画面は「板」と決め付けない・§9.157）。使わない入力内容は読めなければ空＝すべて使える（§9.392）
//!
//! 消した Python（`routes/measurement.py`の`measurement_context`と`master_repo.py`の読む側）の答えは、
//! 試験表 `measure_context` に凍結してある。

use crate::equipment_master::{clamp_max_strips, normalize_kind, normalize_measure_items, MEASURE_KEYS, STRIP_LIMIT};
use crate::pyish::{py_int_str, py_str_or_empty, py_strip, truthy};
use crate::schedule_repo::equipment_value;
use crate::tables::{self, column_names, open_ro, table_names, Fail};
use crate::textnorm::normalize_equipment_name;
use crate::{datasource, master, mirror_service, operation_choice, query, Ask, Reply};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::path::Path;

/// 品質データの表とロット番号の列。先に書いた名前ほど優先（完全一致が無ければ、その字を含む物）。
const QUALITY_TABLES: [&str; 4] = ["仕掛", "品質情報", "品質", "保留"];
const LOT_COLUMNS: [&str; 4] = ["ロット番号", "ﾛｯﾄ番号", "ロット№", "LTNO"];
/// 画面へ出す品質情報の項目。
const QUALITY_KEYS: [&str; 7] = ["発生設備", "登録日時", "異常内容", "コメント", "最終処置", "保留設定日", "保留解除"];
const QUALITY_MAX: usize = 50;

/// 答えの欄 → 選択肢の鍵（検査員・梱包員は設備で絞らない）。
const CHOICE_KEYS: [(&str, &str); 9] = [
    ("operators", "operatorForEquipment"),
    ("inspectors", "operator"),
    ("packers", "operator"),
    ("thickness_gauges", "thicknessGauge"),
    ("width_gauges", "widthGauge"),
    ("inner_diameters", "innerDiameter"),
    ("spools", "spool"),
    ("burr_types", "burr"),
    ("coil_stops", "coilStop"),
];
/// 診断に出す件数（呼び名 → 選択肢の鍵）。
const CHOICE_COUNTS: [(&str, &str); 7] = [
    ("オペレータ", "operator"),
    ("板厚測定器", "thicknessGauge"),
    ("板幅測定器", "widthGauge"),
    ("内径", "innerDiameter"),
    ("スプール", "spool"),
    ("バリ揃え", "burr"),
    ("コイル止め", "coilStop"),
];

/// 別名で名前を選ぶ: 別名の順に完全一致、無ければどれかの別名を含む最初の物。
fn pick<'a>(names: &'a [String], aliases: &[&str]) -> Option<&'a String> {
    let holds = |n: &String| aliases.iter().any(|a| n.to_lowercase().contains(&a.to_lowercase()));
    aliases.iter().find_map(|a| names.iter().find(|n| n == a)).or_else(|| names.iter().find(|n| holds(n)))
}

/// そのロットの品質情報。表・ロット番号の列が見つからなければ空。
pub fn quality_rows(path: &Path, lot: &str) -> Result<Vec<Value>, Fail> {
    let c = open_ro(path)?;
    crate::sqlfn::register(&c)?;
    let names = table_names(&c)?;
    let Some(table) = pick(&names, &QUALITY_TABLES) else { return Ok(Vec::new()) };
    let cols = column_names(&c, table)?;
    let Some(lot_col) = pick(&cols, &LOT_COLUMNS) else { return Ok(Vec::new()) };
    let wanted: Vec<Option<usize>> =
        QUALITY_KEYS.iter().map(|k| pick(&cols, &[k]).and_then(|n| cols.iter().position(|x| x == n))).collect();
    let mut st = c.prepare(&format!("SELECT * FROM {} WHERE CStr({})=? LIMIT {QUALITY_MAX}", tables::qi(table), tables::qi(lot_col)))?;
    let rows = st.query_map([lot], |r| {
        let mut one = Map::new();
        for (key, at) in QUALITY_KEYS.iter().zip(&wanted) {
            let v = at.map_or(Ok(Value::Null), |i| r.get_ref(i).map(master::cell_value))?;
            one.insert(key.to_string(), json!(py_strip(&py_str_or_empty(&v))));
        }
        Ok(Value::Object(one))
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// 設備の選択肢の使用回数 `{項目: {値: 回数}}`（表が無い・登録が無いは空＝マスタの並びのまま）。
fn choice_usage(c: &Connection, equipment: &str) -> Result<Value, Fail> {
    let target = normalize_equipment_name(&json!(equipment));
    let mut out = Map::new();
    if target.is_empty() || !master::has_table(c, crate::choice_usage::TABLE)? {
        return Ok(Value::Object(out));
    }
    let text = |v: &Value| py_strip(&py_str_or_empty(v)).to_string();
    let count = |v: &Value| match v {
        Value::Number(n) => n.as_i64().unwrap_or_else(|| n.as_f64().unwrap_or(0.0) as i64),
        v if truthy(v) => py_int_str(&py_str_or_empty(v)).unwrap_or(0),
        _ => 0,
    };
    let mut st = c.prepare(&format!("SELECT [設備名],[項目],[値],[使用回数] FROM {}", tables::qi(crate::choice_usage::TABLE)))?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let at = |i: usize| r.get_ref(i).map(master::cell_value);
        let (field, value) = (text(&at(1)?), text(&at(2)?));
        if normalize_equipment_name(&at(0)?) != target || field.is_empty() || value.is_empty() {
            continue;
        }
        if let Some(m) = out.entry(field).or_insert_with(|| json!({})).as_object_mut() {
            m.insert(value, json!(count(&at(3)?)));
        }
    }
    Ok(Value::Object(out))
}

/// 設備マスタが答える事実と使用回数を `out` へ足す。
pub fn equipment_facts(c: &Connection, equipment: &str, out: &mut Map<String, Value>) -> Result<(), Fail> {
    let of = |column: &str| equipment_value(c, &json!(equipment), column);
    let strips = clamp_max_strips(of("最大条数").as_ref());
    let kind = normalize_kind(of("区分").as_ref());
    let off = normalize_measure_items(of("無効入力内容").as_ref());
    let off: Vec<&str> = off.split(',').filter(|s| !s.is_empty()).collect();
    let mut say = |name: &str, v: Value| {
        out["diagnostics"]["matches"][name] = v;
    };
    say("設備マスタ_最大条数", json!({"equipment": equipment, "value": strips, "limit": STRIP_LIMIT}));
    say("設備マスタ_区分", json!({"equipment": equipment, "value": kind}));
    say("設備マスタ_無効入力内容", json!({"equipment": equipment, "value": off}));
    out.insert("max_strips".into(), json!(strips));
    out.insert("equipment_kind".into(), json!(kind));
    out.insert("measure_items_off".into(), json!(off));
    out.insert("choice_usage".into(), choice_usage(c, equipment)?);
    Ok(())
}

fn warn(text: &str) {
    mirror_service::app_log(crate::mirror_state::Level::Warning, text);
}

/// 品質情報を `out` へ。写しがまだ無い・登録が無いときは空のまま（写し待ちは写す係が言う）。
fn put_quality(lot: &str, out: &mut Map<String, Value>) {
    let key = datasource::dbs().and_then(|d| d.purpose_key(datasource::PURPOSE_QUALITY));
    let Some(key) = key.filter(|_| !lot.is_empty()) else { return };
    let (path, r) = match tables::cfg(key) {
        Ok(cf) => (cf.path.display().to_string(), quality_rows(&cf.path, lot)),
        Err(f) if f.copying => return,
        Err(f) => (String::new(), Err(f)),
    };
    match r {
        Ok(rows) => out["quality"] = json!(rows),
        Err(f) => {
            warn(&format!("品質情報を読めませんでした（測定は続けます）: {path} ({})", f.msg));
            out["diagnostics"]["quality_error"] = json!(f.msg);
            out["diagnostics"]["quality_path"] = json!(path);
        }
    }
}

fn put_choices(master: &Path, equipment: &str, out: &mut Map<String, Value>) {
    let m = match operation_choice::measure(master, equipment) {
        Ok(m) => m,
        Err(e) => {
            out["diagnostics"]["operation_choices_error"] = json!(e.to_string());
            return warn(&format!("測定画面の選択肢を読めませんでした（選択肢は空で開きます）: {e}"));
        }
    };
    for (field, key) in CHOICE_KEYS {
        out.insert(field.into(), m.choices[key].clone());
    }
    let len = |key: &str| m.choices[key].as_array().map_or(0, Vec::len);
    let mut counts: Map<String, Value> = CHOICE_COUNTS.iter().map(|(name, key)| (name.to_string(), json!(len(key)))).collect();
    counts.insert("filtered_by_equipment".into(), json!(equipment));
    counts.insert("filtered_count".into(), json!(len("operatorForEquipment")));
    out["diagnostics"]["operation_choices"] = json!({"created": m.created, "migrated": m.migrated});
    out["diagnostics"]["matches"]["操業データ選択肢マスタ"] = Value::Object(counts);
}

/// 答えを組む。マスタそのものが読めないときだけ失敗。
fn context(master: &Path, lot: &str, equipment: &str) -> Result<Value, Fail> {
    let exists = master.try_exists().ok();
    let mut out = Map::new();
    for key in ["quality", "measure_items_off"].into_iter().chain(CHOICE_KEYS.iter().map(|(k, _)| *k)) {
        out.insert(key.into(), json!([]));
    }
    out.insert("max_strips".into(), json!(STRIP_LIMIT));
    out.insert("strip_limit".into(), json!(STRIP_LIMIT));
    out.insert("equipment_kind".into(), json!(""));
    out.insert("measure_items".into(), json!(MEASURE_KEYS));
    out.insert(
        "diagnostics".into(),
        json!({"master_path": master.to_string_lossy(), "master_exists": exists, "tables": [], "matches": {}}),
    );
    put_quality(lot, &mut out);
    if exists != Some(false) {
        put_choices(master, equipment, &mut out);
        let c = open_ro(master)?;
        out["diagnostics"]["tables"] = json!(table_names(&c)?);
        equipment_facts(&c, equipment, &mut out)?;
    }
    Ok(Value::Object(out))
}

/// `GET /api/measurement/context`。
pub fn context_get(ask: &Ask) -> Reply {
    let Some(d) = datasource::dbs() else {
        return crate::error_reply(503, "unavailable", "マスタの置き場がまだ決まっていません。");
    };
    let arg = |k: &str| py_strip(&query::get(ask.query, k).unwrap_or_default()).to_string();
    match context(&d.master_path, &arg("lot"), &arg("equipment")) {
        Ok(v) => Reply::json(200, &v),
        Err(f) => Reply::json(500, &json!({"error": f.msg})),
    }
}
