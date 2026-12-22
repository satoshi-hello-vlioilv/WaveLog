//! 設備マスタの読み書きと、設備名の改名の連動（P4・§9.754・読む口は§9.782）。
//!
//! **この表を書くのはここの1か所**（画面へ答える一覧と語彙もここ・§9.782）。Python の `master_repo.ensure_equipment_master_table`・
//! `write_equipment_run_mode`・`rename_equipment_references` と、書く POST（登録・更新・削除）の写し。
//!
//! 「掃除」（保存する値の整え方）もここが持つ: 区分（コイル／板）・最大条数（1〜40・空は未設定）・標準時間（分）・最大ライン速度（m/min）・
//! 使わない機能・使わない入力内容（旧い綴りの読み替えと、全部は外せない断り）・運用モード。読む側が使う同じ整え方は Python に残る
//! （読む側の移行のとき移す）。
//!
//! 改名の連動は、設備名を字で持つ内部マスタ（オペレータ設備・ロール・操業データ選択肢・アクセス権限の現場段取り）の字を書き換える。
//! 削除は、その設備を使っているデータ（予定・設定・現場段取りの端末）が残っていれば、まず内訳を返して確かめてもらう（§9.787）。

use crate::master_http::{body_of, reply_with, tx, user_id, write, Out};
use crate::pyish::{py_float, py_int_str, py_str, py_str_or_empty, py_str_or_none_empty, py_strip, truthy};
use crate::table_def::{Fail, TableDef};
use crate::textnorm::normalize_equipment_name;
use crate::{Ask, Reply};
use rusqlite::Connection;
use serde_json::{json, Map, Value};

const TABLE: &str = "設備マスタ";
const OPERATOR_TABLE: &str = "オペレータ設備マスタ";
const ROLL_TABLE: &str = "ロールマスタ";
const CHOICE_TABLE: &str = "操業データ選択肢マスタ";
const ACCESS_TABLE: &str = "アクセス権限マスタ";
const STRIP_LIMIT: i64 = 40;
const STANDARD_MINUTES_MAX: f64 = 1440.0;
const MAX_LINE_SPEED_MAX: f64 = 100000.0;
const KINDS: [&str; 2] = ["コイル", "板"];
/// 運用モードの語彙（鍵, 呼び名, 一言）。保存は鍵で、通常は空欄。**予定の応答も同じ物を読む**。一言は短く（設備の窓の札に入る長さ）。
pub(crate) const RUN_MODES: [(&str, &str, &str); 2] =
    [("normal", "通常", "どのロットからでも開始できます"), ("strict", "厳密", "一番上のロットからだけ開始します")];

/// 使える機能の1つ（外したら何が起き、何が残るかも）。**画面はこれを読むだけ**（機能を足すときはここへ1行）。
struct Feature {
    key: &'static str,
    label: &'static str,
    note: &'static str,
    off: &'static str,
    keep: &'static str,
}

/// 並びは決める順（測る → 予定を組む → 刷る）。鍵は保存値なので変えない。記録から出てくる設備は絞らない。
const FEATURES: [Feature; 3] = [
    Feature {
        key: "measure",
        label: "測定",
        note: "測定画面の「使用設備」に選べます",
        off: "測定画面の「使用設備」に選べなくなります",
        keep: "これまでの測定データ・測定実績は読めます",
    },
    Feature {
        key: "schedule",
        label: "作業予定",
        note: "作業スケジュールの設備に出ます",
        off: "作業スケジュールの設備に出なくなります",
        keep: "これまでの作業予定は消えません",
    },
    Feature {
        key: "report",
        label: "帳票",
        note: "帳票の配置を編集する設備の候補に出ます",
        off: "帳票の配置を編集する設備の候補から外れます",
        keep: "記録のある設備は候補に残ります",
    },
];
/// 画面の `WL.measureItem.ALL` と同じ綴り・同じ並び（保存値なので変えない）。
const MEASURE_KEYS: [&str; 8] = ["全長", "寸法・外観", "板厚・板幅", "ラテラルボー", "バリ", "テレスコープ", "巻ずれ", "フラットネス"];
/// 入力内容の添え書き（[`MEASURE_KEYS`] と同じ並び。札の字は鍵そのもの）。
const MEASURE_NOTES: [&str; 8] = [
    "母材（コイル1本ごと）の手入力。手計算・MIN/MAX・前後オフ",
    "製品（丈ごと）の手入力。長さ・肉厚・外観・巻ズレ・エッジ形状・備考",
    "板厚は丈位置ごとに3点（OS・CL・DS）、板幅は条ごと。マイクロメータ→板厚・ノギス→板幅",
    "条ごと",
    "条ごと",
    "条ごと",
    "条ごと",
    "条ごと（〇/△/×）",
];
/// 入力内容が効くのは、この機能を使う設備だけ。
const MEASURE_FEATURE: &str = "measure";
/// 入力内容を外したら何が起き、何が残るか（どの項目も同じなので1組・§9.542）。
const MEASURE_OFF: &str = "測定画面の入力内容に出ず、残り件数にも数えません。帳票の紙からも落ちます";
const MEASURE_KEEP: &str = "値を入れてある項目は伏せません（測定画面にも紙にも出ます）";
/// 旧綴り → いまの保存値。
const MEASURE_ALIASES: [(&str, &str); 6] = [
    ("母材", "全長"),
    ("母材/丈毎", "全長"),
    ("母材・揃い/肉厚/長さ", "全長"),
    ("丈毎", "寸法・外観"),
    ("揃い/肉厚/長さ", "寸法・外観"),
    ("板厚/板幅", "板厚・板幅"),
];
const MERGED: (&str, [&str; 2]) = ("板厚・板幅", ["板厚", "板幅"]);

pub fn table() -> TableDef {
    TableDef::new(
        TABLE,
        "設備ID",
        &[
            ("設備名", "TEXT"),
            ("区分", "TEXT"),
            ("最大条数", "INTEGER"),
            ("表示順", "INTEGER"),
            ("有効", "INTEGER"),
            ("標準時間分", "REAL"),
            ("最大ライン速度", "REAL"),
            ("無効機能", "TEXT"),
            ("無効入力内容", "TEXT"),
            ("運用モード", "TEXT"),
        ],
        "[表示順],[設備名]",
    )
    .expect("設備マスタの列定義")
}

// ---- 整え方（掃除） ------------------------------------------------------------------------------------------------

/// `str(v).strip()`（無ければ空）。Python の `Body.text`。
fn text_of(v: Option<&Value>) -> String {
    py_strip(&py_str_or_none_empty(v.unwrap_or(&Value::Null))).to_string()
}

/// `str(x or '').strip()`。
fn item_of(v: &Value) -> String {
    py_strip(&py_str_or_empty(v)).to_string()
}

pub fn normalize_kind(v: Option<&Value>) -> String {
    let s = item_of(v.unwrap_or(&Value::Null));
    if KINDS.contains(&s.as_str()) {
        s
    } else {
        String::new()
    }
}

/// 最大条数。読めない・1未満は既定（40）、40を超えるものは40。
pub fn clamp_max_strips(v: Option<&Value>) -> i64 {
    let s = py_strip(&py_str(v.unwrap_or(&Value::Null))).to_string();
    match py_int_str(&s) {
        Some(n) if n >= 1 => n.min(STRIP_LIMIT),
        _ => STRIP_LIMIT,
    }
}

/// Python の `round(x, 1)`（2進の値を正確に見て偶数へ丸める）。
fn round1(x: f64) -> f64 {
    format!("{x:.1}").parse().unwrap_or(x)
}

/// 空欄・数にならない・0以下は None（未設定）。上限を超えたら上限。
fn positive(v: Option<&Value>, max: f64) -> Option<f64> {
    let s = py_strip(&py_str_or_none_empty(v.unwrap_or(&Value::Null))).to_string();
    if s.is_empty() {
        return None;
    }
    let n = py_float(&s)?;
    if n.is_nan() || n <= 0.0 {
        return None;
    }
    Some(round1(n.min(max)))
}

pub fn normalize_standard_minutes(v: Option<&Value>) -> Option<f64> {
    positive(v, STANDARD_MINUTES_MAX)
}

pub fn normalize_max_line_speed(v: Option<&Value>) -> Option<f64> {
    positive(v, MAX_LINE_SPEED_MAX)
}

/// 鍵でも呼び名でも受け、通常と知らない値は空欄。
pub fn normalize_run_mode(v: Option<&Value>) -> String {
    let s = item_of(v.unwrap_or(&Value::Null));
    for (k, l, _) in RUN_MODES {
        if s == k || s == l {
            return if k == "normal" { String::new() } else { k.to_string() };
        }
    }
    String::new()
}

/// 並び（配列でも「、」「,」区切りの字でも）の項目。
fn items_of(v: Option<&Value>) -> Vec<String> {
    match v {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => a.iter().map(item_of).collect(),
        Some(other) => py_str(other).replace('、', ",").split(',').map(|s| py_strip(s).to_string()).collect(),
    }
}

/// 使わない機能（保存値はカンマ区切り・語彙の並び・知らない綴りは捨てる）。
pub fn normalize_features(v: Option<&Value>) -> String {
    let got = items_of(v);
    FEATURES.iter().map(|f| f.key).filter(|k| got.iter().any(|g| g == k)).collect::<Vec<_>>().join(",")
}

/// 使わない入力内容（旧綴りを読み替え・部分が全部外してあった「板厚・板幅」は1つへ・知らない綴りは捨てる）。
pub fn normalize_measure_items(v: Option<&Value>) -> String {
    let got = items_of(v);
    let mut out: Vec<String> = Vec::new();
    for x in &got {
        let k = MEASURE_ALIASES.iter().find(|(a, _)| a == x).map_or(x.as_str(), |(_, b)| b);
        if MEASURE_KEYS.contains(&k) && !out.iter().any(|o| o == k) {
            out.push(k.to_string());
        }
    }
    if !out.iter().any(|o| o == MERGED.0) && MERGED.1.iter().all(|p| got.iter().any(|g| g == p)) {
        out.push(MERGED.0.to_string());
    }
    MEASURE_KEYS.iter().filter(|k| out.iter().any(|o| o == *k)).copied().collect::<Vec<_>>().join(",")
}

/// 本文の「使わない入力内容」を保存値へ。**全部は外せない**（1つも選べない測定画面になる）。
pub fn measure_items_off(v: Option<&Value>) -> Result<String, Fail> {
    let off = normalize_measure_items(v);
    if !off.is_empty() && off.split(',').filter(|s| !s.is_empty()).count() >= MEASURE_KEYS.len() {
        return Err(Fail::Value(
            "入力内容をすべて外すことはできません（1つ以上は使う形にしてください）。この設備で測定そのものを止めるときは、「使える機能」の「測定」を外してください。"
                .into(),
        ));
    }
    Ok(off)
}

// ---- 表を用意する --------------------------------------------------------------------------------------------------

/// 用意済みか（読み出しのたびに聞かれるので、錠を取らずに答える）。
pub fn is_ready(c: &Connection) -> Result<bool, Fail> {
    let t = table();
    if !t.exists(c)? {
        return Ok(false);
    }
    let have = crate::master::columns(c, TABLE)?;
    Ok(t.all_names().iter().all(|n| have.contains(n)))
}

/// 無ければ作り（設備名は一意）、足りない列を足す。作ったときだけ true。
pub fn ensure(c: &Connection) -> Result<bool, Fail> {
    let t = table();
    if !t.exists(c)? {
        t.create(c)?;
        c.execute("CREATE UNIQUE INDEX [UX_設備マスタ_設備名] ON [設備マスタ] ([設備名])", [])?;
        return Ok(true);
    }
    t.add_missing(c)?;
    Ok(false)
}

// ---- 改名の連動 ----------------------------------------------------------------------------------------------------

/// カンマ区切りの対象設備の中の1つだけを改名する（Python の `stop_equipment_rename`）。当たらなければ元の字のまま。
fn list_rename(stored: &str, old_name: &str, new_name: &str) -> String {
    let items = crate::schedule_repo::stop_equipment_list(&json!(stored));
    if items.is_empty() || items[0] == crate::schedule_repo::STOP_EQUIPMENT_ALL {
        return stored.to_string();
    }
    let old = normalize_equipment_name(&json!(old_name));
    let new = py_strip(new_name);
    if old.is_empty() || new.is_empty() {
        return stored.to_string();
    }
    let out: Vec<String> =
        items.iter().map(|x| if normalize_equipment_name(&json!(x)) == old { new.to_string() } else { x.clone() }).collect();
    if out == items {
        return stored.to_string();
    }
    // `stop_equipment_text`: 表記ゆれの重複を落とし、`*` が混ざっていれば全設備へ
    let mut seen: Vec<String> = Vec::new();
    let mut text: Vec<String> = Vec::new();
    for x in &out {
        let name = py_strip(x);
        if name.is_empty() {
            continue;
        }
        if name == crate::schedule_repo::STOP_EQUIPMENT_ALL {
            return name.to_string();
        }
        let key = normalize_equipment_name(&json!(name));
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        text.push(name.to_string());
    }
    text.join(",")
}

/// 設備名を字で持つ内部マスタ（表・列・書式）。**新しいマスタを足したらここへ1行**。`exact`＝1セルに設備名1つ、`list`＝カンマ区切り。
const REFERENCES: [(&str, &str, bool); 4] = [
    (OPERATOR_TABLE, "設備名", false),
    (ROLL_TABLE, "設備名", false),
    (CHOICE_TABLE, "対象設備", true),
    (ACCESS_TABLE, "現場段取り対象設備", true),
];

/// 設備マスタで改名された設備名を、参照する内部マスタ側にも反映する。正規化して一致する値だけを書き換え、書き換えると一意制約に
/// 当たる行は新しい名前側を残して消す。書き換えた行数（消した行は数えない）。
pub fn rename_references(c: &Connection, old_name: &str, new_name: &str) -> Result<i64, Fail> {
    let old_norm = normalize_equipment_name(&json!(old_name));
    if old_norm.is_empty() || old_norm == normalize_equipment_name(&json!(new_name)) {
        return Ok(0);
    }
    let mut total = 0i64;
    for (table, col, is_list) in REFERENCES {
        if !crate::master::has_table(c, table)? || !crate::master::columns(c, table)?.iter().any(|h| h == col) {
            continue;
        }
        let vals: Vec<Value> = {
            let mut st = c.prepare(&format!("SELECT DISTINCT [{col}] FROM [{table}]"))?;
            let rows = st.query_map([], |r| Ok(crate::sqlfn::json_of(r.get_ref(0)?)))?;
            rows.collect::<Result<_, _>>()?
        };
        for val in vals {
            if !truthy(&val) {
                continue;
            }
            let shown = py_str_or_empty(&val);
            let next = if is_list {
                let n = list_rename(&shown, old_name, new_name);
                if n == shown {
                    continue;
                }
                n
            } else {
                if normalize_equipment_name(&val) != old_norm || shown == new_name {
                    continue;
                }
                new_name.to_string()
            };
            let upd = format!("UPDATE [{table}] SET [{col}]=? WHERE [{col}]=?");
            match c.execute(&upd, rusqlite::params_from_iter([crate::sqlfn::sql_of(&json!(next)), crate::sqlfn::sql_of(&val)])) {
                Ok(n) => total += n as i64,
                Err(_) => {
                    c.execute(&format!("DELETE FROM [{table}] WHERE [{col}]=?"), rusqlite::params_from_iter([crate::sqlfn::sql_of(&val)]))?;
                }
            }
        }
    }
    Ok(total)
}

// ---- 書く ----------------------------------------------------------------------------------------------------------

fn row_name(r: &Map<String, Value>) -> String {
    item_of(r.get("設備名").unwrap_or(&Value::Null))
}

fn is_active(r: &Map<String, Value>) -> bool {
    match r.get("有効") {
        None | Some(Value::Null) => true,
        Some(v) => truthy(v),
    }
}

fn iso(v: Option<&Value>) -> Value {
    match v.map(py_str_or_none_empty) {
        Some(s) if !s.is_empty() => json!(s.replacen(' ', "T", 1)),
        _ => Value::Null,
    }
}

fn next_order(c: &Connection) -> Result<i64, Fail> {
    let max: Option<i64> = c.query_row("SELECT Max([表示順]) FROM [設備マスタ]", [], |r| r.get(0))?;
    Ok(max.unwrap_or(0) + 10)
}

/// 本文から作る、設備マスタの1行の値。`name` と `order` だけ呼び手が決める。
fn insert_map(x: &Map<String, Value>, name: &str, order: i64) -> Result<Map<String, Value>, Fail> {
    let mut m = Map::new();
    m.insert("設備名".into(), json!(name));
    m.insert("区分".into(), json!(normalize_kind(x.get("kind"))));
    let strips = if text_of(x.get("maxStrips")).is_empty() { Value::Null } else { json!(clamp_max_strips(x.get("maxStrips"))) };
    m.insert("最大条数".into(), strips);
    m.insert("標準時間分".into(), normalize_standard_minutes(x.get("standardMinutes")).map_or(Value::Null, |n| json!(n)));
    m.insert("最大ライン速度".into(), normalize_max_line_speed(x.get("maxLineSpeed")).map_or(Value::Null, |n| json!(n)));
    m.insert("無効機能".into(), json!(normalize_features(x.get("disabledFeatures"))));
    m.insert("無効入力内容".into(), json!(measure_items_off(x.get("disabledMeasureItems"))?));
    m.insert("運用モード".into(), json!(normalize_run_mode(x.get("runMode"))));
    m.insert("表示順".into(), json!(order));
    m.insert("有効".into(), json!(-1));
    Ok(m)
}

/// 登録。結果は（状態コード, 答え）。
pub fn register(c: &Connection, uid: &str, x: &Map<String, Value>) -> Result<(u16, Value), Fail> {
    ensure(c)?;
    let t = table();
    let name = text_of(x.get("name"));
    let rows = t.fetch(c, "", &[], None)?;
    let target = normalize_equipment_name(&json!(name));
    let existing = rows.iter().find(|r| normalize_equipment_name(r.get("設備名").unwrap_or(&Value::Null)) == target);
    let reuse = x.get("reuseExisting").filter(|v| !v.is_null());
    if let Some(e) = existing {
        let id = e.get("設備ID").cloned().unwrap_or(Value::Null);
        if is_active(e) {
            return Ok((
                200,
                json!({"ok": true, "name": row_name(e), "registered": false, "reused": true, "updated_by": uid, "message": "設備マスタの登録済み設備を使用します。"}),
            ));
        }
        match reuse {
            None => {
                return Ok((
                    409,
                    json!({
                        "error": format!("「{name}」は過去に削除された設備と同じ名前です。同じ設備として復元するか、別の新しい設備として登録するか選んでください。"),
                        "code": "inactive_equipment_name_conflict",
                        "existingId": id,
                        "existingDeactivatedAt": iso(e.get("更新日時")),
                        "existingDeactivatedBy": text_of(e.get("更新者ID")),
                    }),
                ))
            }
            Some(v) if truthy(v) => {
                let mut m = Map::new();
                m.insert("有効".into(), json!(-1));
                tx(c, || t.update(c, &id, &m, uid))?;
                return Ok((
                    200,
                    json!({"ok": true, "name": row_name(e), "registered": false, "reused": true, "updated_by": uid,
                           "message": "設備マスタへ登録済みの設備を復元しました。過去のスケジュール等の履歴もそのまま引き継がれます。"}),
                ));
            }
            Some(_) => {
                // 別の新しい設備として登録: 既存の無効行を一意な退避名へ改名し、参照も退避名へ追従させてから、空いた名前で新しい行を作る
                let retired = format!("{name}(旧{})", chrono::Local::now().format("%Y%m%d%H%M%S%6f"));
                let renamed = tx(c, || {
                    let mut m = Map::new();
                    m.insert("設備名".into(), json!(retired));
                    t.update(c, &id, &m, uid)?;
                    let n = rename_references(c, &name, &retired)?;
                    let order = next_order(c)?;
                    t.insert(c, &insert_map(x, &name, order)?, uid)?;
                    Ok(n)
                })?;
                return Ok((
                    200,
                    json!({"ok": true, "name": name, "registered": true, "reused": false, "retiredAs": retired, "retiredReferences": renamed, "updated_by": uid,
                           "message": format!("「{name}」を新しい設備として登録しました。過去の設備は「{retired}」として履歴に残ります。")}),
                ));
            }
        }
    }
    tx(c, || {
        let order = next_order(c)?;
        t.insert(c, &insert_map(x, &name, order)?, uid)
    })?;
    Ok((
        200,
        json!({"ok": true, "name": name, "registered": true, "reused": false, "updated_by": uid, "message": "設備マスタへ新規登録しました。次回から設備リストに表示されます。"}),
    ))
}

/// 更新（設備名を変えたら、参照する内部マスタも追従させる）。
pub fn update(c: &Connection, uid: &str, x: &Map<String, Value>) -> Result<(u16, Value), Fail> {
    ensure(c)?;
    let t = table();
    let eid = x.get("id").cloned().unwrap_or(Value::Null);
    let name = text_of(x.get("name"));
    let rows = t.fetch(c, "", &[], None)?;
    let target = normalize_equipment_name(&json!(name));
    let same_id = |r: &Map<String, Value>| py_str_or_empty(r.get("設備ID").unwrap_or(&Value::Null)) == py_str(&eid);
    if let Some(dup) = rows.iter().find(|r| normalize_equipment_name(r.get("設備名").unwrap_or(&Value::Null)) == target && !same_id(r)) {
        return Ok((409, json!({"error": format!("同名の設備が既に存在するため変更できません: {}", row_name(dup))})));
    }
    let old_name = rows.iter().find(|r| same_id(r)).map(row_name).unwrap_or_default();
    let mut m = Map::new();
    m.insert("設備名".into(), json!(name));
    m.insert("区分".into(), json!(normalize_kind(x.get("kind"))));
    let strips = if text_of(x.get("maxStrips")).is_empty() { Value::Null } else { json!(clamp_max_strips(x.get("maxStrips"))) };
    m.insert("最大条数".into(), strips);
    m.insert("標準時間分".into(), normalize_standard_minutes(x.get("standardMinutes")).map_or(Value::Null, |n| json!(n)));
    m.insert("最大ライン速度".into(), normalize_max_line_speed(x.get("maxLineSpeed")).map_or(Value::Null, |n| json!(n)));
    // **送られてきた鍵だけ書く**（触っていない設定が黙って消えない）
    if x.contains_key("disabledFeatures") {
        m.insert("無効機能".into(), json!(normalize_features(x.get("disabledFeatures"))));
    }
    if x.contains_key("disabledMeasureItems") {
        m.insert("無効入力内容".into(), json!(measure_items_off(x.get("disabledMeasureItems"))?));
    }
    if x.contains_key("runMode") {
        m.insert("運用モード".into(), json!(normalize_run_mode(x.get("runMode"))));
    }
    m.insert("有効".into(), json!(-1));
    let renamed = tx(c, || {
        t.update(c, &eid, &m, uid)?;
        if old_name.is_empty() {
            Ok(0)
        } else {
            rename_references(c, &old_name, &name)
        }
    })?;
    let msg = format!(
        "設備名を更新しました。{}",
        if renamed > 0 { format!(" 関連する設備参照{renamed}件も追従しました。") } else { String::new() }
    );
    Ok((200, json!({"ok": true, "id": eid, "name": name, "updated_by": uid, "renamedReferences": renamed, "message": msg})))
}

/// 削除（物理削除でなく無効化・オペレータの割当からも外す）。確かめ（共有の予定に残っていないか）は [`delete_post`] が先に済ませる。
pub fn deactivate(c: &Connection, uid: &str, id: &Value) -> Result<Value, Fail> {
    ensure(c)?;
    let t = table();
    let name = t.get(c, id)?.map(|r| row_name(&r)).unwrap_or_default();
    let mut m = Map::new();
    m.insert("有効".into(), json!(0));
    t.update(c, id, &m, uid)?;
    // 移行済みの表は無ければ作らない・在るときだけ片付ける
    if !name.is_empty() && crate::master::has_table(c, OPERATOR_TABLE)? {
        c.execute("DELETE FROM [オペレータ設備マスタ] WHERE [設備名]=?", [&name])?;
    }
    Ok(json!({"ok": true}))
}

/// デモの仮のマスタへ設備を入れる（同じ設備名が無いものだけ・表示順は 10・20…）。
pub fn seed(c: &Connection, uid: &str, names: &[String]) -> Result<usize, Fail> {
    ensure(c)?;
    let t = table();
    let mut added = 0;
    for (i, nm) in names.iter().enumerate() {
        let have: i64 = c.query_row("SELECT COUNT(*) FROM [設備マスタ] WHERE [設備名]=?", [nm], |r| r.get(0))?;
        if have > 0 {
            continue;
        }
        let mut m = Map::new();
        m.insert("設備名".into(), json!(nm));
        m.insert("表示順".into(), json!(10 + i as i64));
        m.insert("有効".into(), json!(-1));
        t.insert(c, &m, uid)?;
        added += 1;
    }
    Ok(added)
}

/// 運用モードを書く（作業スケジュールから切り替える口）。有効な行の正規化した設備名が一致する行だけ。戻りは書いた行数。
pub fn set_run_mode(c: &Connection, uid: &str, equipment: &str, mode: &str) -> Result<usize, Fail> {
    if !RUN_MODES.iter().any(|(k, _, _)| *k == mode) {
        let labels: Vec<&str> = RUN_MODES.iter().map(|(_, l, _)| *l).collect();
        return Err(Fail::Value(format!("運用モードは {} のどれかを選んでください。", labels.join("・"))));
    }
    ensure(c)?;
    let t = table();
    let name = normalize_equipment_name(&json!(equipment));
    let ids: Vec<Value> = t
        .fetch(c, "", &[], None)?
        .iter()
        .filter(|r| is_active(r) && normalize_equipment_name(r.get("設備名").unwrap_or(&Value::Null)) == name)
        .filter_map(|r| r.get("設備ID").cloned())
        .collect();
    if name.is_empty() || ids.is_empty() {
        return Err(Fail::Value(format!("設備マスタに「{equipment}」がありません（マスタ管理 > 設備 で登録してください）。")));
    }
    let mut m = Map::new();
    m.insert("運用モード".into(), json!(normalize_run_mode(Some(&json!(mode)))));
    tx(c, || {
        for id in &ids {
            t.update(c, id, &m, uid)?;
        }
        Ok(())
    })?;
    Ok(ids.len())
}

// ---- 画面へ答える（§9.782） ----------------------------------------------------------------------------------------

/// カンマ区切りの保存値 → 並び。
fn keys_of(stored: &str) -> Vec<&str> {
    stored.split(',').filter(|s| !s.is_empty()).collect()
}

/// 未設定は空の字で渡す（0 と見せると「0分」「上限0」という設定に見える）。
fn or_blank(v: Option<f64>) -> Value {
    v.map_or(json!(""), |n| json!(n))
}

/// 1行を画面の形へ。機能は**効いている真偽値**で渡す（空欄＝すべて使える、という約束を画面へ書き写さない）。
fn item(r: &Map<String, Value>) -> Value {
    let v = |k: &str| r.get(k).filter(|v| !v.is_null());
    let (off, items_off) = (normalize_features(v("無効機能")), normalize_measure_items(v("無効入力内容")));
    let off = keys_of(&off);
    let features: Map<String, Value> = FEATURES.iter().map(|f| (f.key.to_string(), json!(!off.contains(&f.key)))).collect();
    let strips = v("最大条数").and_then(|v| crate::master_http::int_of(v).ok());
    let mode = normalize_run_mode(v("運用モード"));
    json!({
        "id": r["設備ID"],
        "name": item_of(&r["設備名"]),
        "order": v("表示順").cloned().unwrap_or(json!(0)),
        "active": true,
        "updated_at": crate::list_read::iso(&r["更新日時"]),
        "updated_by": item_of(&r["更新者ID"]),
        "maxStrips": strips.map_or(json!(""), |n| json!(n)),
        "maxStripsEffective": clamp_max_strips(v("最大条数")),
        "kind": normalize_kind(v("区分")),
        "standardMinutes": or_blank(normalize_standard_minutes(v("標準時間分"))),
        "maxLineSpeed": or_blank(normalize_max_line_speed(v("最大ライン速度"))),
        "features": features,
        "disabledFeatures": off,
        "disabledMeasureItems": keys_of(&items_off),
        "runMode": if mode.is_empty() { RUN_MODES[0].0 } else { &mode },
    })
}

/// 語彙（鍵・呼び名・一言）の1つを画面の形へ。
pub(crate) fn mode_choices() -> Vec<Value> {
    RUN_MODES.iter().map(|(k, l, n)| json!({"key": k, "label": l, "note": n})).collect()
}

/// この機能で使う設備の名前（有効な行だけ・表示順）。表が無ければ空。知らない機能では絞らない。
pub fn names_using(c: &Connection, feature: &str) -> Result<Vec<String>, Fail> {
    if !crate::master::has_table(c, TABLE)? {
        return Ok(Vec::new());
    }
    let rows = table().fetch(c, "", &[], None)?;
    let uses = |r: &Map<String, Value>| !keys_of(&normalize_features(r.get("無効機能").filter(|v| !v.is_null()))).contains(&feature);
    Ok(rows.iter().filter(|r| is_active(r) && uses(r)).map(|r| item_of(&r["設備名"])).filter(|n| !n.is_empty()).collect())
}

/// `GET /api/equipment-master` の本文。`created` は、読む前に表を作ったか。
pub fn list(c: &Connection, created: bool) -> Result<Value, Fail> {
    let rows = table().fetch(c, "", &[], None)?;
    let items: Vec<Value> = rows.iter().filter(|r| is_active(r) && !item_of(&r["設備名"]).is_empty()).map(item).collect();
    let features: Vec<Value> =
        FEATURES.iter().map(|f| json!({"key": f.key, "label": f.label, "note": f.note, "off": f.off, "keep": f.keep})).collect();
    let measure: Vec<Value> = MEASURE_KEYS.iter().zip(MEASURE_NOTES).map(|(k, n)| json!({"key": k, "label": k, "note": n})).collect();
    Ok(json!({
        "ok": true, "table": TABLE, "created": created, "empty": items.is_empty(), "items": items,
        "stripLimit": STRIP_LIMIT, "defaultMaxStrips": STRIP_LIMIT,
        "standardMinutesMax": STANDARD_MINUTES_MAX, "maxLineSpeedMax": MAX_LINE_SPEED_MAX,
        "equipmentKinds": KINDS, "equipmentFeatures": features, "measureItems": measure,
        "measureItemEffect": {"feature": MEASURE_FEATURE, "off": MEASURE_OFF, "keep": MEASURE_KEEP},
        "runModes": mode_choices(),
    }))
}

/// `GET /api/equipment-master`。
pub fn list_get(_ask: &Ask) -> Reply {
    let at = crate::datasource::dbs().map(|d| d.master_path.to_string_lossy().into_owned());
    let run = || -> Result<Value, Fail> {
        let c = crate::master_http::open_master()?;
        let created = crate::master_http::ready(&c, &table(), ensure)?;
        list(&c, created)
    };
    let (status, mut body) = match run() {
        Ok(b) => (200, b),
        Err(e) => (500, json!({"error": format!("設備マスタ読込失敗: {e}")})),
    };
    body["master_path"] = json!(at);
    Reply::json(status, &body)
}

// ---- 口（HTTP） ----------------------------------------------------------------------------------------------------

fn bad(msg: &str) -> Reply {
    Reply::json(400, &json!({"error": msg}))
}

/// `POST /api/equipment-master`（登録）。
pub fn register_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    // 断りはDBを触る前に（書いてから戻すと、失敗した設定が一瞬効く）
    if let Err(Fail::Value(m)) = measure_items_off(x.get("disabledMeasureItems")) {
        return bad(&m);
    }
    if text_of(x.get("name")).is_empty() {
        return bad("設備名を入力してください。");
    }
    let uid = user_id(&x);
    let r = write("masters.equipment_master_register", &uid, |c| register(c, &uid, &x).map(|(s, v)| Out { status: s, body: v }));
    reply_with(r, "設備マスタ登録失敗")
}

/// `POST /api/equipment-master/update`（更新）。
pub fn update_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if matches!(x.get("id"), None | Some(Value::Null)) {
        return bad("更新対象IDがありません。");
    }
    if let Err(Fail::Value(m)) = measure_items_off(x.get("disabledMeasureItems")) {
        return bad(&m);
    }
    if text_of(x.get("name")).is_empty() {
        return bad("設備名を入力してください。");
    }
    let uid = user_id(&x);
    let r = write("masters.equipment_master_update", &uid, |c| update(c, &uid, &x).map(|(s, v)| Out { status: s, body: v }));
    reply_with(r, "設備マスタ更新失敗")
}

/// `POST /api/equipment-master/delete`（無効化）。共有の予定・設定にその設備が残っていれば、まず 409 で内訳を返し、
/// 利用者が確かめて `force` で送り直したときだけ消す。共有を読めないときは確かめられなかったと言って進む（消すことは止めない）。
/// 確かめは**錠を取る前**に済ませる（共有の読み出しのあいだ、ほかの端末の書込を待たせない）。
pub fn delete_post(ask: &Ask) -> Reply {
    const ENDPOINT: &str = "masters.equipment_master_delete";
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let id = x.get("id").cloned().unwrap_or(Value::Null);
    if id.is_null() {
        return bad("削除対象IDがありません。");
    }
    // 書けない端末には、内訳より先に断りを返す
    if let Some(denied) = crate::master_http::denied("masters", ENDPOINT) {
        return denied;
    }
    let force = x.get("force").is_some_and(truthy);
    let mut unchecked = false;
    if !force {
        match in_use(&id) {
            Ok(InUse::Nothing) => {}
            Ok(InUse::Unknown) => unchecked = true,
            Ok(InUse::Some(refs)) => {
                let error = "この設備には関連するスケジュールデータがあります。";
                return Reply::json(409, &json!({"error": error, "code": "schedule_references_exist", "references": refs}));
            }
            Err(e) => return Reply::json(500, &json!({"error": format!("設備マスタ削除失敗: {e}")})),
        }
    }
    let uid = user_id(&x);
    let r = write(ENDPOINT, &uid, |c| {
        tx(c, || deactivate(c, &uid, &id))?;
        Ok(json!({"ok": true, "id": id, "updated_by": uid, "referencesCheckFailed": unchecked}))
    });
    crate::master_http::reply(r, "設備マスタ削除失敗")
}

/// 消そうとしている設備を使っているデータ。
enum InUse {
    /// 使っているデータが無い（その設備の行が無いときも）。
    Nothing,
    /// 共有を読めず、確かめられなかった。
    Unknown,
    /// 残っている（種類ごとの件数）。
    Some(Value),
}

fn in_use(id: &Value) -> Result<InUse, String> {
    let c = crate::master_http::open_master().map_err(|e| e.to_string())?;
    let t = table();
    if !t.exists(&c).map_err(|e| e.to_string())? {
        return Ok(InUse::Nothing);
    }
    let name = t.get(&c, id).map_err(|e| e.to_string())?.map(|r| row_name(&r)).unwrap_or_default();
    if name.is_empty() {
        return Ok(InUse::Nothing);
    }
    let resolve = crate::match_io::DbsResolve;
    let wk = crate::match_io::work_key();
    let env = crate::plan_live::Live::new(&resolve, &wk);
    let Some(mut refs) = crate::schedule_read::references(&env, &name)? else { return Ok(InUse::Unknown) };
    let eq = json!(name);
    let covers = |r: &&Vec<Value>| truthy(&r[9]) && names_it(&crate::line_ops::field_reorder_equipment_list(&r[10]), &eq);
    refs["fieldReorderTerminals"] = json!(crate::access_repo::permission_rows(&c).iter().filter(covers).count());
    let any = refs.as_object().is_some_and(|m| m.values().any(truthy));
    Ok(if any { InUse::Some(refs) } else { InUse::Nothing })
}

/// 設備名の並びに、この設備が**名指しで**書かれているか。`*`（全部）は名前と一致しないので数えない——1台消えても意味を失わない。
pub fn names_it(items: &[String], equipment: &Value) -> bool {
    use crate::textnorm::normalize_equipment_name as norm;
    let target = norm(equipment);
    !target.is_empty() && items.iter().any(|x| norm(&json!(x)) == target)
}

/// 口 `POST /__core/equipment/op`（`{op: ensure|run_mode|seed, …}`）。呼ぶのは Python の読む側（表の用意）・作業スケジュールの運用モードの切り替えだけ。`ensure` は `path`（別のマスタの置き場）も受ける（デモの仮のマスタ・試験の一時の表）。
pub fn op_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let op = text_of(x.get("op"));
    let path = match x.get("path").filter(|v| truthy(v)) {
        Some(p) => std::path::PathBuf::from(py_str(p)),
        None => match crate::datasource::dbs().map(|d| d.master_path.clone()) {
            Some(p) => p,
            None => return crate::error_reply(503, "unavailable", "マスタの置き場がまだ決まっていません。"),
        },
    };
    let uid = text_of(x.get("uid"));
    let run = || -> Result<Value, Fail> {
        let c = Connection::open(&path)?;
        c.busy_timeout(std::time::Duration::from_secs(10))?;
        crate::sqlfn::register(&c)?;
        if op == "ensure" && is_ready(&c)? {
            return Ok(json!({"ok": true, "created": false}));
        }
        match op.as_str() {
            "ensure" => tx(&c, || ensure(&c)).map(|made| json!({"ok": true, "created": made})),
            "seed" => {
                let names: Vec<String> =
                    x.get("names").and_then(Value::as_array).map(|a| a.iter().map(item_of).collect()).unwrap_or_default();
                tx(&c, || seed(&c, &uid, &names)).map(|n| json!({"ok": true, "added": n}))
            }
            // 運用モードは自分で取引を持つ
            "run_mode" => {
                set_run_mode(&c, &uid, &text_of(x.get("equipment")), &text_of(x.get("mode"))).map(|n| json!({"ok": true, "count": n}))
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

    #[test]
    fn normalizers_match_python() {
        assert_eq!(normalize_kind(Some(&json!(" 板 "))), "板");
        assert_eq!(normalize_kind(Some(&json!("x"))), "");
        assert_eq!(
            (
                clamp_max_strips(Some(&json!(99))),
                clamp_max_strips(Some(&json!(0))),
                clamp_max_strips(Some(&json!("x"))),
                clamp_max_strips(Some(&json!(" 12 ")))
            ),
            (40, 40, 40, 12)
        );
        assert_eq!(normalize_standard_minutes(Some(&json!("0"))), None);
        assert_eq!(normalize_standard_minutes(Some(&json!(99999))), Some(1440.0));
        assert_eq!(normalize_standard_minutes(Some(&json!(2.25))), Some(2.2));
        assert_eq!(normalize_max_line_speed(Some(&json!(""))), None);
        assert_eq!(normalize_run_mode(Some(&json!("厳密"))), "strict");
        assert_eq!(normalize_run_mode(Some(&json!("通常"))), "");
        assert_eq!(normalize_features(Some(&json!("report、measure,zzz"))), "measure,report");
        assert_eq!(normalize_measure_items(Some(&json!("母材,丈毎"))), "全長,寸法・外観");
        assert_eq!(normalize_measure_items(Some(&json!(["板厚", "板幅"]))), "板厚・板幅");
        assert_eq!(normalize_measure_items(Some(&json!("板厚"))), "");
        let all = MEASURE_KEYS.join(",");
        assert!(measure_items_off(Some(&json!(all))).is_err());
        assert!(measure_items_off(Some(&json!("バリ"))).is_ok());
    }

    #[test]
    fn register_update_delete_flow() {
        let c = db();
        let (s, v) = register(&c, "u", &body(json!({"name": "設備A", "kind": "板", "maxStrips": 99}))).unwrap();
        assert_eq!((s, v["registered"].clone()), (200, json!(true)));
        // 同名（表記ゆれ）は冪等
        let (_, v) = register(&c, "u", &body(json!({"name": "設備ａ"}))).unwrap();
        assert_eq!(v["reused"], json!(true));
        let id: i64 = c.query_row("SELECT [設備ID] FROM [設備マスタ]", [], |r| r.get(0)).unwrap();
        let strips: i64 = c.query_row("SELECT [最大条数] FROM [設備マスタ]", [], |r| r.get(0)).unwrap();
        assert_eq!(strips, 40);
        // 削除 → 同名の登録は選択を求める
        deactivate(&c, "u", &json!(id)).unwrap();
        let (s, v) = register(&c, "u", &body(json!({"name": "設備A"}))).unwrap();
        assert_eq!((s, v["code"].clone()), (409, json!("inactive_equipment_name_conflict")));
        // 復元
        let (_, v) = register(&c, "u", &body(json!({"name": "設備A", "reuseExisting": true}))).unwrap();
        assert_eq!(v["reused"], json!(true));
        // 更新: 送らない鍵は今の値のまま
        update(&c, "u", &body(json!({"id": id, "name": "設備A", "disabledFeatures": "report"}))).unwrap();
        update(&c, "u", &body(json!({"id": id, "name": "設備A"}))).unwrap();
        let off: String = c.query_row("SELECT [無効機能] FROM [設備マスタ]", [], |r| r.get(0)).unwrap();
        assert_eq!(off, "report");
        // 別名の重複は断る
        register(&c, "u", &body(json!({"name": "設備B"}))).unwrap();
        let (s, _) = update(&c, "u", &body(json!({"id": id, "name": "設備ｂ"}))).unwrap();
        assert_eq!(s, 409);
    }

    #[test]
    fn rename_follows_references_and_retire_keeps_history() {
        let c = db();
        register(&c, "u", &body(json!({"name": "LS4"}))).unwrap();
        let id: i64 = c.query_row("SELECT [設備ID] FROM [設備マスタ]", [], |r| r.get(0)).unwrap();
        c.execute_batch(
            "CREATE TABLE [ロールマスタ]([設備名] TEXT); INSERT INTO [ロールマスタ] VALUES ('ＬＳ4');
             CREATE TABLE [操業データ選択肢マスタ]([対象設備] TEXT); INSERT INTO [操業データ選択肢マスタ] VALUES ('A,LS4'),('*'),('X');",
        )
        .unwrap();
        let (_, v) = update(&c, "u", &body(json!({"id": id, "name": "LS-4"}))).unwrap();
        assert_eq!(v["renamedReferences"], json!(2));
        let roll: String = c.query_row("SELECT [設備名] FROM [ロールマスタ]", [], |r| r.get(0)).unwrap();
        assert_eq!(roll, "LS-4");
        let list: Vec<String> = c
            .prepare("SELECT [対象設備] FROM [操業データ選択肢マスタ]")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(list, vec!["A,LS-4", "*", "X"]);
        // 削除してから「別の設備として」登録 → 古い行と参照は退避名へ
        deactivate(&c, "u", &json!(id)).unwrap();
        let (_, v) = register(&c, "u", &body(json!({"name": "LS-4", "reuseExisting": false}))).unwrap();
        let retired = v["retiredAs"].as_str().unwrap().to_string();
        assert!(retired.starts_with("LS-4(旧"));
        let roll: String = c.query_row("SELECT [設備名] FROM [ロールマスタ]", [], |r| r.get(0)).unwrap();
        assert_eq!(roll, retired);
    }

    #[test]
    fn run_mode_writes_only_active_rows() {
        let c = db();
        register(&c, "u", &body(json!({"name": "LS4"}))).unwrap();
        assert_eq!(set_run_mode(&c, "u", "ls4", "strict").unwrap(), 1);
        let m: String = c.query_row("SELECT [運用モード] FROM [設備マスタ]", [], |r| r.get(0)).unwrap();
        assert_eq!(m, "strict");
        assert!(set_run_mode(&c, "u", "無い設備", "strict").is_err());
        assert!(set_run_mode(&c, "u", "LS4", "zzz").is_err());
        assert_eq!(set_run_mode(&c, "u", "LS4", "normal").unwrap(), 1);
    }
}
