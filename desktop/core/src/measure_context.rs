//! 測定画面を開くときの材料 `GET /api/measurement/context?lot=…&casting=…&equipment=…`（§9.809）。
//!
//! 1回で答えるもの: そのロットの品質情報・準備で選ぶ選択肢（[`operation_choice::measure`]）・その設備の事実
//! （最大条数・区分・使わない入力内容）・選択肢の使用回数。別々の口にすると「選択肢は出たが並びは前のまま」の瞬間ができる。
//!
//! 約束:
//!   * **品質情報も選択肢も、読めなくても測定は止めない**。黙って空にせず `diagnostics` に理由を書き、ログにも残す
//!   * 品質情報を**確かめられたか**は `diagnostics.quality_other_casting` の有無で言う（在る＝読めた）。写し待ちは `quality_waiting`、
//!     読めない・表や列が無い・登録が無いは `quality_error`。「確かめていない」を0件と混ぜない（§9.845）
//!   * 品質情報は**ロット番号と鋳造番号の両方**で引く（ロット番号は使い回されるので、別のコイルの異常を出さない・§9.830）
//!   * 品質データは役割で引き（キーの綴りで探さない・§9.87）、[`tables::cfg`] の写しを読む（共有は直接読まない・§9.582）
//!   * 開く前に存在を確かめない（§9.108・§9.317。確認の1行だけが「アクセスが拒否されました」で断られることがある）
//!   * 区分が未設定なら空で返す（画面は「板」と決め付けない・§9.157）。使わない入力内容は読めなければ空＝すべて使える（§9.392）
//!
//! 消した Python（`routes/measurement.py`の`measurement_context`と`master_repo.py`の読む側）の答えは、
//! 試験表 `measure_context` に凍結してある。

use crate::equipment_master::{clamp_max_strips, normalize_kind, normalize_measure_items, MEASURE_KEYS, STRIP_LIMIT};
use crate::pyish::{py_int_str, py_str_or_empty, py_strip, truthy};
use crate::schedule_actuals::normalize_match_key;
use crate::schedule_repo::equipment_value;
use crate::tables::{self, column_names, open_ro, table_names, Fail};
use crate::textnorm::normalize_equipment_name;
use crate::{datasource, master, mirror, mirror_service, operation_choice, query, query_join, Ask, Reply};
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

/// 品質情報の答え。`other_casting` は、同じロット番号でも鋳造番号が違うので出さなかった行の数。
/// `missing` は、探せなかった理由（表・ロット番号の列が無い）。在るなら「0件」ではない。
#[derive(Default)]
pub struct Quality {
    pub rows: Vec<Value>,
    pub other_casting: usize,
    pub missing: Option<&'static str>,
}

fn missing(why: &'static str) -> Result<Quality, Fail> {
    Ok(Quality { missing: Some(why), ..Quality::default() })
}

/// 別名で名前を選ぶ: 別名の順に完全一致、無ければどれかの別名を含む最初の物。
fn pick<'a>(names: &'a [String], aliases: &[&str]) -> Option<&'a String> {
    let holds = |n: &String| aliases.iter().any(|a| n.to_lowercase().contains(&a.to_lowercase()));
    aliases.iter().find_map(|a| names.iter().find(|n| n == a)).or_else(|| names.iter().find(|n| holds(n)))
}

/// そのロットの品質情報。表・ロット番号の列が見つからなければ空で、`missing` に理由。
///
/// 鋳造番号の比べ方は突合の鍵と同じ（NFKC・大文字）。行の鋳造番号が空なら**どのコイルの物か分からないので出す**（異常を隠さない）。
/// ロットの鋳造番号が空・表に鋳造番号の列が無いときは、ロット番号だけで引く。
pub fn quality_rows(path: &Path, lot: &str, casting: &str) -> Result<Quality, Fail> {
    let c = open_ro(path)?;
    crate::sqlfn::register(&c)?;
    let names = table_names(&c)?;
    let Some(table) = pick(&names, &QUALITY_TABLES) else { return missing("品質情報の表が見つかりません。") };
    let cols = column_names(&c, table)?;
    let Some(lot_col) = pick(&cols, &LOT_COLUMNS) else {
        return missing("品質情報の表に、ロット番号の列が見つかりません。");
    };
    let mine = normalize_match_key(&json!(casting));
    let cast_col = pick(&cols, query_join::aliases_of("castingNo")).filter(|_| !mine.is_empty());
    let wanted: Vec<Option<usize>> =
        QUALITY_KEYS.iter().map(|k| pick(&cols, &[k]).and_then(|n| cols.iter().position(|x| x == n))).collect();
    let cast_sql = cast_col.map_or("NULL".to_string(), |n| format!("CStr({})", tables::qi(n)));
    let mut st = c.prepare(&format!("SELECT *, {cast_sql} FROM {} WHERE CStr({})=?", tables::qi(table), tables::qi(lot_col)))?;
    let rows = st.query_map([lot], |r| {
        let mut one = Map::new();
        for (key, at) in QUALITY_KEYS.iter().zip(&wanted) {
            let v = at.map_or(Ok(Value::Null), |i| r.get_ref(i).map(master::cell_value))?;
            one.insert(key.to_string(), json!(py_strip(&py_str_or_empty(&v))));
        }
        let cast = normalize_match_key(&master::cell_value(r.get_ref(cols.len())?));
        Ok((cast.is_empty() || cast == mine).then_some(Value::Object(one)))
    })?;
    let mut out = Quality::default();
    for row in rows {
        match row? {
            Some(row) if out.rows.len() < QUALITY_MAX => out.rows.push(row),
            Some(_) => {}
            None => out.other_casting += 1,
        }
    }
    Ok(out)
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

/// 品質情報を `out` へ。確かめられなかったときは、空のまま理由を書く（ロット番号が無ければ引きようが無いので何も書かない）。
fn put_quality(lot: &str, casting: &str, out: &mut Map<String, Value>) {
    if lot.is_empty() {
        return;
    }
    let Some(key) = datasource::dbs().and_then(|d| d.purpose_key(datasource::PURPOSE_QUALITY)) else {
        out["diagnostics"]["quality_error"] = json!("品質データの登録がありません（マスタ管理 > データソース）。");
        return;
    };
    let (path, r) = match tables::cfg(key) {
        Ok(cf) => (cf.path.display().to_string(), quality_rows(&cf.path, lot, casting)),
        Err(f) if f.copying => {
            out["diagnostics"]["quality_waiting"] = json!(f.msg.trim_end_matches(mirror::LIST_TAIL));
            return;
        }
        Err(f) => (String::new(), Err(f)),
    };
    match r.and_then(|q| q.missing.map_or(Ok(q), |why| Err(Fail::other(why)))) {
        Ok(q) => {
            out["quality"] = json!(q.rows);
            out["diagnostics"]["quality_other_casting"] = json!(q.other_casting);
        }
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
fn context(master: &Path, lot: &str, casting: &str, equipment: &str) -> Result<Value, Fail> {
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
    put_quality(lot, casting, &mut out);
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
    match context(&d.master_path, &arg("lot"), &arg("casting"), &arg("equipment")) {
        Ok(v) => Reply::json(200, &v),
        Err(f) => Reply::json(500, &json!({"error": f.msg})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hits(columns: &str, rows: &str, lot: &str, casting: &str) -> (Vec<String>, usize) {
        let dir = std::env::temp_dir().join(format!("wl-quality-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("q.sqlite3");
        let _ = std::fs::remove_file(&path);
        let c = Connection::open(&path).unwrap();
        c.execute_batch(&format!("CREATE TABLE [品質情報] ({columns}); INSERT INTO [品質情報] VALUES {rows};")).unwrap();
        drop(c);
        let q = quality_rows(&path, lot, casting).map_err(|f| f.msg).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        (q.rows.iter().map(|r| r["コメント"].as_str().unwrap().to_string()).collect(), q.other_casting)
    }

    #[test]
    fn quality_needs_the_same_lot_and_the_same_casting() {
        let cols = "[ロット番号], [鋳造番号], [コメント]";
        let rows = "('L1','C1','自分'), ('L1','C2','別のコイル'), ('L1','ｃ１ ','書き方違い'), ('L1',NULL,'鋳造番号なし'), ('L2','C1','別のロット')";
        let mine = ["自分", "書き方違い", "鋳造番号なし"].map(String::from).to_vec();
        assert_eq!(hits(cols, rows, "L1", "C1"), (mine, 1));
        // ロットの鋳造番号が分からなければ、今までどおりロット番号だけで引く
        assert_eq!(hits(cols, rows, "L1", " ").0.len(), 4);
        // 列の名前が違っても、結合と同じ別名で見つける
        assert_eq!(hits("[LTNO], [CYNO], [コメント]", "('L1',12,'数'), ('L1',13,'違う')", "L1", "12"), (vec!["数".into()], 1));
        // 表に鋳造番号の列が無ければ、ロット番号だけで引く
        assert_eq!(hits("[ロット番号], [コメント]", "('L1','a'), ('L1','b')", "L1", "C1"), (vec!["a".into(), "b".into()], 0));
    }

    /// 上限は絞ったあとの数に掛ける（ほかのコイルの行が先に並んでいても、自分の行を落とさない）。
    #[test]
    fn the_limit_counts_only_matching_rows() {
        let mut rows: Vec<String> = (0..60).map(|i| format!("('L1','C2','他{i}')")).collect();
        rows.push("('L1','C1','自分')".into());
        assert_eq!(hits("[ロット番号], [鋳造番号], [コメント]", &rows.join(","), "L1", "C1"), (vec!["自分".into()], 60));
    }
}
