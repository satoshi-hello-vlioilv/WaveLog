//! 予定まわりのマスタを**読む**側（P5(n)・§9.697）。消した `backend/repositories/schedule_repo.py` の読み出しを、同じ並び・同じ絞り方で答える。
//!
//! 接続は呼び手が渡す（読み取り専用で開いた物）。前の Python の `ensure_*`（表が無ければ作る・列が無ければ足す）は**書く**ので
//! ここでは行わない——表が無い・列が無いは「0件／無い」として答える。

use crate::pyish::py_str_or_empty;
use crate::textnorm::normalize_equipment_name;
use rusqlite::{types::ValueRef, Connection};
use serde_json::{json, Value};

/// 設備停止マスタの「すべての設備」の印。
pub const STOP_EQUIPMENT_ALL: &str = "*";

fn cell(v: ValueRef<'_>) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => json!(i),
        ValueRef::Real(f) => json!(f),
        ValueRef::Text(t) => Value::String(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(_) => Value::Null,
    }
}

/// `active = True if r is None else bool(r)`（`有効` 列の読み方）。
pub(crate) fn is_active(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// 行を値の並びで読む（読めなければその理由）。
pub(crate) fn rows_of(c: &Connection, sql: &str, params: &[&dyn rusqlite::ToSql], n: usize) -> rusqlite::Result<Vec<Vec<Value>>> {
    let mut st = c.prepare(sql)?;
    let rows = st.query_map(params, |r| (0..n).map(|i| Ok(cell(r.get_ref(i)?))).collect::<rusqlite::Result<Vec<Value>>>())?;
    rows.collect()
}

pub(crate) fn select(c: &Connection, sql: &str, n: usize) -> Vec<Vec<Value>> {
    let Ok(mut st) = c.prepare(sql) else { return Vec::new() };
    let Ok(rows) = st.query_map([], |r| (0..n).map(|i| Ok(cell(r.get_ref(i)?))).collect::<rusqlite::Result<Vec<Value>>>()) else {
        return Vec::new();
    };
    rows.filter_map(Result::ok).collect()
}

/// 稼働カレンダーの行（`calendar_rows`）。設備を渡さなければ全設備既定（設備名が空）・渡せばその設備専用の行だけ。
pub fn calendar_rows(c: &Connection, equipment: &Value) -> Vec<Vec<Value>> {
    let target = if crate::pyish::truthy(equipment) { normalize_equipment_name(equipment) } else { String::new() };
    select(
        c,
        "SELECT [カレンダーID],[設備名],[区分],[曜日],[日付],[稼働],[開始時刻],[終了時刻],[表示順],[有効] FROM [稼働カレンダーマスタ] ORDER BY [設備名],[区分],[曜日],[日付],[表示順]",
        10,
    )
    .into_iter()
    .filter(|r| is_active(&r[9]) && normalize_equipment_name(&r[1]) == target)
    .collect()
}

/// 保存文字列 → 設備名のリスト（`stop_equipment_list`）。`*` は `["*"]`。
pub fn stop_equipment_list(stored: &Value) -> Vec<String> {
    let s = py_str_or_empty(stored);
    let s = crate::pyish::py_strip(&s);
    if s.is_empty() {
        return Vec::new();
    }
    if s == STOP_EQUIPMENT_ALL {
        return vec![STOP_EQUIPMENT_ALL.to_string()];
    }
    s.replace('、', ",").split(',').map(|p| crate::pyish::py_strip(p).to_string()).filter(|p| !p.is_empty()).collect()
}

/// この対象設備に、指定の設備が含まれるか（`stop_equipment_matches`）。
pub fn stop_equipment_matches(stored: &Value, equipment: &Value) -> bool {
    let items = stop_equipment_list(stored);
    if items.is_empty() {
        return false;
    }
    if items[0] == STOP_EQUIPMENT_ALL {
        return true;
    }
    let target = normalize_equipment_name(equipment);
    if target.is_empty() {
        return false;
    }
    items.iter().any(|x| normalize_equipment_name(&Value::String(x.clone())) == target)
}

/// 設備停止の標準所要分（`stop_reason_standard_minutes`・有効な行のうち名称が完全一致し対象設備に含む最初の行。無ければ `null`）。
pub fn stop_reason_standard_minutes(c: &Connection, equipment: &Value, name: &Value) -> Value {
    let target = py_str_or_empty(name);
    let target = crate::pyish::py_strip(&target).to_string();
    for r in select(c, "SELECT [設備名],[名称],[標準所要分],[有効] FROM [設備停止マスタ]", 4) {
        let nm = py_str_or_empty(&r[1]);
        if is_active(&r[3]) && crate::pyish::py_strip(&nm) == target && stop_equipment_matches(&r[0], equipment) {
            return r[2].clone();
        }
    }
    Value::Null
}

/// 勤務区分の日付補正の幅（`SHIFT_DAYOFF_LIMIT`）。
pub const SHIFT_DAYOFF_LIMIT: i64 = 7;

/// 「時:分」→ 分（読めなければ `None`）。`crosses_midnight` の `hm`。
fn hm_minutes(v: &Value) -> Option<i64> {
    let s = py_str_or_empty(v);
    let t: Vec<&str> = crate::pyish::py_strip(&s).split(':').collect();
    let h = crate::pyish::py_int_str(t.first()?)?;
    let m = crate::pyish::py_int_str(t.get(1)?)?;
    Some(h * 60 + m)
}

/// 日を跨ぐ勤務区分か（終了 <= 開始・`crosses_midnight`）。
pub fn crosses_midnight(start: &Value, end: &Value) -> bool {
    match (hm_minutes(start), hm_minutes(end)) {
        (Some(a), Some(b)) => b <= a,
        _ => false,
    }
}

/// 区分の「跨いだ後の時間帯」に当てる日付補正（`segment_day_offset`）。跨がない区分は 0・未設定は既定・範囲外は幅へ丸める。
pub fn segment_day_offset(start: &Value, end: &Value, raw: &Value) -> i64 {
    use crate::schedule_calendar::SHIFT_DAYOFF_DEFAULT;
    if !crosses_midnight(start, end) {
        return 0;
    }
    let empty = raw.is_null() || raw.as_str() == Some("");
    if empty {
        return SHIFT_DAYOFF_DEFAULT;
    }
    let n = match raw {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f.trunc() as i64)),
        Value::String(s) => crate::pyish::py_int_str(s),
        Value::Bool(b) => Some(i64::from(*b)),
        _ => None,
    };
    n.map_or(SHIFT_DAYOFF_DEFAULT, |n| n.clamp(-SHIFT_DAYOFF_LIMIT, SHIFT_DAYOFF_LIMIT))
}

/// 勤務体系ID → 割り当てた設備名（割当の無い体系はキー自体が無い＝全設備既定）。`shift_pattern_equipment_map`。
fn shift_pattern_equipment_map(c: &Connection) -> std::collections::BTreeMap<i64, Vec<String>> {
    let mut out: std::collections::BTreeMap<i64, Vec<String>> = std::collections::BTreeMap::new();
    for r in select(c, "SELECT [勤務体系ID],[設備名] FROM [勤務体系設備マスタ] ORDER BY [設備名]", 2) {
        let nm = py_str_or_empty(&r[1]);
        let nm = crate::pyish::py_strip(&nm);
        if let (Some(pid), false) = (r[0].as_i64(), nm.is_empty()) {
            out.entry(pid).or_default().push(nm.to_string());
        }
    }
    out
}

/// 勤務体系の一覧（有効なものだけ・表示順）。設備を渡せばその設備が割当に含まれる体系、渡さなければ割当 0 件の体系（全設備既定）。
fn shift_pattern_rows(c: &Connection, equipment: &Value) -> Vec<Vec<Value>> {
    let rows: Vec<Vec<Value>> =
        select(c, "SELECT [勤務体系ID],[適用設備],[名称],[表示順],[有効] FROM [勤務体系マスタ] ORDER BY [表示順],[勤務体系ID]", 5)
            .into_iter()
            .filter(|r| is_active(&r[4]))
            .collect();
    let assigned = shift_pattern_equipment_map(c);
    if !crate::pyish::truthy(equipment) {
        return rows.into_iter().filter(|r| r[0].as_i64().is_none_or(|id| assigned.get(&id).is_none_or(Vec::is_empty))).collect();
    }
    let target = normalize_equipment_name(equipment);
    rows.into_iter()
        .filter(|r| {
            r[0].as_i64()
                .and_then(|id| assigned.get(&id))
                .is_some_and(|ns| ns.iter().any(|n| normalize_equipment_name(&Value::String(n.clone())) == target))
        })
        .collect()
}

/// 勤務体系の区分（有効なものだけ・表示順）。8番目に解決した日付補正を載せる（`shift_segment_rows`）。
fn shift_segment_rows(c: &Connection, pattern_id: &Value) -> Vec<Vec<Value>> {
    let Ok(mut st) = c.prepare(
        "SELECT [勤務区分ID],[勤務体系ID],[名称],[開始時刻],[終了時刻],[表示順],[有効],[日付補正] FROM [勤務区分マスタ] WHERE [勤務体系ID]=?1 ORDER BY [表示順],[勤務区分ID]",
    ) else {
        // 旧い写しで日付補正の列が無いときは、列の無い問い合わせで読む（Python は `ensure_*` が列を足す＝全部 NULL と同じ）。
        return shift_segment_rows_without_offset(c, pattern_id);
    };
    let param = match pattern_id {
        Value::Number(n) if n.is_i64() => rusqlite::types::Value::Integer(n.as_i64().unwrap_or(0)),
        Value::String(s) => rusqlite::types::Value::Text(s.clone()),
        _ => rusqlite::types::Value::Null,
    };
    let Ok(rows) = st.query_map([param], |r| (0..8).map(|i| Ok(cell(r.get_ref(i)?))).collect::<rusqlite::Result<Vec<Value>>>()) else {
        return Vec::new();
    };
    rows.filter_map(Result::ok)
        .filter(|r| is_active(&r[6]))
        .map(|r| {
            let off = segment_day_offset(&r[3], &r[4], &r[7]);
            let mut v: Vec<Value> = r[..7].to_vec();
            v.push(json!(off));
            v
        })
        .collect()
}

fn shift_segment_rows_without_offset(c: &Connection, pattern_id: &Value) -> Vec<Vec<Value>> {
    let Ok(mut st) = c.prepare(
        "SELECT [勤務区分ID],[勤務体系ID],[名称],[開始時刻],[終了時刻],[表示順],[有効] FROM [勤務区分マスタ] WHERE [勤務体系ID]=?1 ORDER BY [表示順],[勤務区分ID]",
    ) else {
        return Vec::new();
    };
    let param = match pattern_id {
        Value::Number(n) if n.is_i64() => rusqlite::types::Value::Integer(n.as_i64().unwrap_or(0)),
        _ => rusqlite::types::Value::Null,
    };
    let Ok(rows) = st.query_map([param], |r| (0..7).map(|i| Ok(cell(r.get_ref(i)?))).collect::<rusqlite::Result<Vec<Value>>>()) else {
        return Vec::new();
    };
    rows.filter_map(Result::ok)
        .filter(|r| is_active(&r[6]))
        .map(|r| {
            let off = segment_day_offset(&r[3], &r[4], &Value::Null);
            let mut v = r;
            v.push(json!(off));
            v
        })
        .collect()
}

/// 勤務区分の一覧（`shift_rows`・形は旧フラット構造のまま＋8番目に日付補正）。該当設備の体系が複数なら表示順で最初の1件。
/// 旧い勤務形態マスタから体系への移行（[`crate::config_master`]）は起動のときに済む。ここは書かないので、**移行が済んでいない**
/// （体系が空で旧表に有効な行がある）ときは `Err` で知らせる。
pub fn shift_rows(c: &Connection, equipment: &Value) -> Result<Vec<Vec<Value>>, String> {
    let patterns = shift_pattern_rows(c, equipment);
    if select(c, "SELECT [勤務体系ID] FROM [勤務体系マスタ] LIMIT 1", 1).is_empty()
        && select(c, "SELECT [有効] FROM [勤務形態マスタ]", 1).iter().any(|r| is_active(&r[0]))
    {
        return Err("勤務形態マスタが体系へ移行されていません".into());
    }
    let Some(first) = patterns.first() else { return Ok(Vec::new()) };
    let eq = if crate::pyish::truthy(equipment) { py_str_or_empty(equipment) } else { String::new() };
    Ok(shift_segment_rows(c, &first[0])
        .into_iter()
        .map(|r| {
            let mut v = vec![r[0].clone(), json!(eq), r[2].clone(), r[3].clone(), r[4].clone(), r[5].clone(), r[6].clone(), r[7].clone()];
            v.shrink_to_fit();
            v
        })
        .collect())
}

/// 作業予定の表の列（`_PLAN_COLUMNS`・読む並び）。位置で読む側があるので並びを変えない。
pub const PLAN_COLUMNS: [&str; 26] = [
    "予定ID",
    "設備名",
    "表示順",
    "種別",
    "ロット番号",
    "検査番号",
    "鋳造番号",
    "予定名称",
    "明細JSON",
    "固定開始日時",
    "見積分",
    "状態",
    "実績測定ID",
    "備考",
    "有効",
    "登録日時",
    "更新日時",
    "更新者ID",
    "親予定ID",
    "登録者ID",
    "登録端末名",
    "更新端末名",
    "実績JSON",
    "手入力実績JSON",
    "開始判定JSON",
    "停止見送りJSON",
];

/// 作業予定の読み出しの SELECT（無い列は `NULL AS [列]`・古い写しの読み方）。表が無ければ `None`。
fn plan_select(c: &Connection) -> Option<String> {
    let mut st = c.prepare("SELECT name FROM pragma_table_info('作業予定')").ok()?;
    let have: Vec<String> = st.query_map([], |r| r.get::<_, String>(0)).ok()?.filter_map(Result::ok).collect();
    if have.is_empty() {
        return None;
    }
    let cols: Vec<String> =
        PLAN_COLUMNS.iter().map(|n| if have.iter().any(|h| h == n) { format!("[{n}]") } else { format!("NULL AS [{n}]") }).collect();
    Some(format!("SELECT {} FROM [作業予定]", cols.join(",")))
}

/// `DATETIME` 列の値を Python の接続と同じ字へ（読める字は `isoformat()`・空や読めない値はそのまま）。
pub fn datetime_text(v: &Value) -> Value {
    match v {
        Value::String(s) if !s.is_empty() => {
            crate::presence_files::parse_naive(s).map(|t| json!(crate::master_lock::isoformat(t))).unwrap_or_else(|| v.clone())
        }
        _ => v.clone(),
    }
}

/// 予定の行（`plan_rows`）。設備を渡せばその設備の行だけ・無効な行は `include_inactive` のときだけ。表が無ければ空。
pub fn plan_rows(c: &Connection, equipment: &Value, include_inactive: bool) -> Vec<Vec<Value>> {
    let Some(sql) = plan_select(c) else { return Vec::new() };
    let target = if crate::pyish::truthy(equipment) { normalize_equipment_name(equipment) } else { String::new() };
    select(c, &format!("{sql} ORDER BY [設備名],[表示順],[予定ID]"), PLAN_COLUMNS.len())
        .into_iter()
        .filter(|r| (include_inactive || is_active(&r[14])) && (target.is_empty() || normalize_equipment_name(&r[1]) == target))
        .collect()
}

/// 予定の1行（無ければ `None`・無効な行も返す）。
pub fn plan_row(c: &Connection, id: i64) -> Option<Vec<Value>> {
    rows_of(c, &format!("{} WHERE [予定ID]=?", plan_select(c)?), &[&id], PLAN_COLUMNS.len()).ok()?.into_iter().next()
}

/// 設備マスタの1列の値（`_read_equipment_value`・読み方はここ1箇所）。有効な行のうち正規化した設備名が最初に合う行の値。
/// 表・列が無い・設備名が空・合う行が無い・読めないは `None`（呼び手が既定を当てる）。
pub(crate) fn equipment_value(c: &Connection, equipment: &Value, column: &str) -> Option<Value> {
    let name = normalize_equipment_name(equipment);
    if name.is_empty() {
        return None;
    }
    let mut st = c.prepare("SELECT name FROM pragma_table_info('設備マスタ')").ok()?;
    let have: Vec<String> = st.query_map([], |r| r.get::<_, String>(0)).ok()?.filter_map(Result::ok).collect();
    if !have.iter().any(|h| h == column) {
        return None;
    }
    select(c, &format!("SELECT [設備名],[{column}],[有効] FROM [設備マスタ]"), 3)
        .into_iter()
        .find(|r| is_active(&r[2]) && normalize_equipment_name(&r[0]) == name)
        .map(|r| r[1].clone())
}

/// 設備の標準時間（分・`read_equipment_standard_minutes`）。未設定・不正・0以下は None・上限1440・小数1桁。
pub fn equipment_standard_minutes(c: &Connection, equipment: &Value) -> Option<f64> {
    let v = equipment_value(c, equipment, "標準時間分")?;
    let n = crate::pyish::py_float(&crate::pyish::py_str_or_none_empty(&v))?;
    if n.is_nan() || n <= 0.0 {
        return None;
    }
    Some(crate::load_factor::round_to(n.min(1440.0), 1))
}

/// 設備の運用モード（`read_equipment_run_mode`）。`"strict"`（鍵か「厳密」）のほかは `"normal"`。
pub fn equipment_run_mode(c: &Connection, equipment: &Value) -> &'static str {
    let Some(v) = equipment_value(c, equipment, "運用モード") else { return "normal" };
    let s = if crate::pyish::truthy(&v) { crate::pyish::py_str(&v) } else { String::new() };
    if matches!(crate::pyish::py_strip(&s), "strict" | "厳密") {
        "strict"
    } else {
        "normal"
    }
}

/// 換算係数の上書きの行（`load_factor_override_rows`・有効な行だけ・設備名／因子／水準の順）。表が無ければ空。
pub fn load_factor_override_rows(c: &Connection) -> Vec<Vec<Value>> {
    select(
        c,
        "SELECT [上書きID],[設備名],[因子],[水準],[係数],[理由],[有効],[更新日時],[更新者ID] FROM [負荷率上書きマスタ] ORDER BY [設備名],[因子],[水準]",
        9,
    )
    .into_iter()
    .filter(|r| is_active(&r[6]))
    .collect()
}

/// （因子, 水準）→ 係数（`resolve_overrides`）。設備専用の行が全設備共通の行（設備名が空）を上書きする。係数が空の行は読まない。
/// 係数が数でない行（文字）は Python では使うときに落ちる形なので `Err`。
pub fn resolve_overrides(c: &Connection, equipment: &Value) -> Result<std::collections::BTreeMap<(String, String), f64>, String> {
    use crate::pyish::{py_str_or_empty, py_strip};
    let want = normalize_equipment_name(equipment);
    let (mut specific, mut global) = (std::collections::BTreeMap::new(), std::collections::BTreeMap::new());
    for r in load_factor_override_rows(c) {
        let eq = py_strip(&py_str_or_empty(&r[1])).to_string();
        let key = (py_strip(&py_str_or_empty(&r[2])).to_string(), py_strip(&py_str_or_empty(&r[3])).to_string());
        if r[4].is_null() {
            continue;
        }
        let coeff = r[4].as_f64().ok_or("係数が数ではありません")?;
        if !eq.is_empty() {
            if normalize_equipment_name(&Value::String(eq)) == want {
                specific.insert(key, coeff);
            }
        } else {
            global.insert(key, coeff);
        }
    }
    global.extend(specific);
    Ok(global)
}

/// 共有の予定の写しの改訂番号（`schedule_sync._read_revision_only`）。表が無い・行が無い・空・列が無いは 0。実数は切り捨て。
pub fn revision_of(c: &Connection) -> i64 {
    use rusqlite::types::Value as Sql;
    match c.query_row("SELECT [改訂番号] FROM [スケジュールメタ] LIMIT 1", [], |r| r.get::<_, Sql>(0)) {
        Ok(Sql::Integer(n)) => n,
        Ok(Sql::Real(f)) => f as i64,
        Ok(Sql::Text(t)) => crate::master_sync::parse_revision(Some(&t)).unwrap_or(0),
        _ => 0,
    }
}

/// 測定バックアップの1ファイルの行（`read_backup_rows`・記録の1件を辞書にして更新日時の新しい順）。表が無ければ空。
/// 監査の列が無い古い DB でも読む（無い列は NULL）。日時の2列（更新日時・登録日時）は Python の接続が `datetime` へ直す列なので（空の字は直さず `null`）、
/// 空でない値が日時として読めなければ**ファイルごと読めない**（`Err`・呼び手がそのファイルを飛ばす）。読めたら `isoformat()` の字。
/// 時差つき・`YYYYMMDD` など WaveLog が書かない形は読めない物として `Err`（Python は読む・試験表には入れない）。
/// 日時の字を Python の`datetime.fromisoformat(s).isoformat()`と同じに直す（時差つき＝`Z`・`+09:00`も読める）。
/// 時差は`±HH:MM`で言い直す（`Z`は`+00:00`）。時差が無ければ今までどおり（`parse_naive`）。
pub(crate) fn iso_with_offset(s: &str) -> Option<String> {
    let (body, off) = split_offset(s);
    let t = crate::presence_files::parse_naive(body)?;
    Some(format!("{}{}", crate::master_lock::isoformat(t), off))
}

fn split_offset(s: &str) -> (&str, String) {
    if let Some(b) = s.strip_suffix('Z') {
        return (b, "+00:00".to_string());
    }
    // 時刻の部分（10字目より後ろ）の末尾が `±HH:MM`
    if s.len() > 16 && s.is_char_boundary(s.len() - 6) {
        let (head, tail) = s.split_at(s.len() - 6);
        let tb = tail.as_bytes();
        let ok = (tb[0] == b'+' || tb[0] == b'-')
            && tb[1].is_ascii_digit()
            && tb[2].is_ascii_digit()
            && tb[3] == b':'
            && tb[4].is_ascii_digit()
            && tb[5].is_ascii_digit()
            && head.len() > 10;
        if ok {
            return (head, tail.to_string());
        }
    }
    (s, String::new())
}

pub fn backup_file_rows(c: &Connection) -> Result<Vec<Value>, String> {
    use crate::pyish::py_str_or_empty;
    let bad = |e: rusqlite::Error| e.to_string(); // 読めないのを「1件も無い」にしない（§9.864）
    let mut st = c.prepare("SELECT name FROM pragma_table_info('Web測定バックアップ')").map_err(bad)?;
    let have: Vec<String> = st.query_map([], |r| r.get::<_, String>(0)).and_then(Iterator::collect).map_err(bad)?;
    if have.is_empty() {
        return Ok(Vec::new());
    }
    let col = |n: &str| if have.iter().any(|h| h == n) { format!("[{n}]") } else { "NULL".to_string() };
    let sql = format!(
        "SELECT [記録ID],[設備],[ロット番号],[検査番号],[鋳造番号],[状態],[更新日時],[圧縮形式],[ペイロード],{},{},{},{},{},{} FROM [Web測定バックアップ] ORDER BY [更新日時] DESC",
        col("登録者ID"),
        col("登録端末名"),
        col("更新者ID"),
        col("更新端末名"),
        col("登録日時"),
        col("更新時刻ISO")
    );
    let at = |v: &Value| -> Result<Value, String> {
        match v {
            Value::Null => Ok(Value::Null),
            Value::String(s) if s.is_empty() => Ok(Value::Null),
            Value::String(s) => iso_with_offset(s).map(|t| json!(t)).ok_or_else(|| format!("日時として読めません: {s}")),
            other => Err(format!("日時として読めません: {other}")),
        }
    };
    let mut st = c.prepare(&sql).map_err(bad)?;
    let rows: Vec<Vec<Value>> = st
        .query_map([], |r| (0..15).map(|i| Ok(cell(r.get_ref(i)?))).collect::<rusqlite::Result<_>>())
        .and_then(Iterator::collect)
        .map_err(bad)?;
    rows.into_iter()
        .map(|r| {
            let t = |i: usize| json!(py_str_or_empty(&r[i]));
            Ok(json!({"id": t(0), "equipment": t(1), "lotNo": t(2), "inspectionNo": t(3), "castingNo": t(4), "status": t(5),
                   "updated_at": at(&r[6])?, "codec": t(7), "payload": t(8),
                   "created_by": t(9), "created_pc": t(10), "updated_by": t(11), "updated_pc": t(12),
                   "created_at": at(&r[13])?, "record_updated_at": t(14)}))
        })
        .collect()
}

/// 測定バックアップを元ごとに集めて記録IDごとに1件へ（`_merged_backup_rows_uncached` の合わせ方）。
/// `sources` は（共有の置き場にあるか・その元の行）を読む順に。更新日時が新しい版を残し（置き場所は最初の出た位置のまま）、
/// 同じ日時なら共有にある側の印（`inShare`）を立てる。IDが空の行は捨てる。
pub fn merge_backup_rows<R: std::borrow::Borrow<Vec<Value>>>(sources: &[(bool, R)]) -> Vec<Value> {
    let mut merged: Vec<Value> = Vec::new();
    let mut at: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let upd = |v: &Value| v.get("updated_at").and_then(Value::as_str).unwrap_or("").to_string();
    for (in_share, rows) in sources {
        for row in rows.borrow() {
            let rid = row.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            if rid.is_empty() {
                continue;
            }
            let mut row = row.clone();
            row["inShare"] = json!(*in_share);
            match at.get(&rid) {
                None => {
                    at.insert(rid, merged.len());
                    merged.push(row);
                }
                Some(&i) if upd(&row) > upd(&merged[i]) => merged[i] = row,
                Some(&i) if *in_share && upd(&row) == upd(&merged[i]) => merged[i]["inShare"] = json!(true),
                Some(_) => {}
            }
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    #[test]
    fn iso_with_offset_matches_python_fromisoformat() {
        assert_eq!(iso_with_offset("2026-12-13T17:18:52.152000+00:00").as_deref(), Some("2026-12-13T17:18:52.152000+00:00"));
        assert_eq!(iso_with_offset("2026-12-13T17:18:52Z").as_deref(), Some("2026-12-13T17:18:52+00:00"));
        assert_eq!(iso_with_offset("2026-12-13 17:18:52+09:00").as_deref(), Some("2026-12-13T17:18:52+09:00"));
        assert_eq!(iso_with_offset("2026-12-13 17:18:52").as_deref(), Some("2026-12-13T17:18:52"));
        assert_eq!(iso_with_offset("2026-12-13").as_deref(), Some("2026-12-13T00:00:00"));
        assert!(iso_with_offset("bad").is_none());
    }

    use super::*;

    #[test]
    fn 旧い勤務形態マスタが未移行なら知らせる() {
        let c = Connection::open_in_memory().expect("メモリ");
        c.execute_batch(
            "CREATE TABLE [勤務体系マスタ] ([勤務体系ID] INTEGER, [適用設備] TEXT, [名称] TEXT, [表示順] INTEGER, [有効] INTEGER);
             CREATE TABLE [勤務形態マスタ] ([設備名] TEXT, [名称] TEXT, [開始時刻] TEXT, [終了時刻] TEXT, [表示順] INTEGER, [有効] INTEGER);
             INSERT INTO [勤務形態マスタ] VALUES ('', '日勤', '08:00', '17:00', 0, 1);",
        )
        .expect("DDL");
        assert!(shift_rows(&c, &Value::Null).is_err());
        c.execute_batch("UPDATE [勤務形態マスタ] SET [有効]=0").expect("更新");
        assert_eq!(shift_rows(&c, &Value::Null).expect("空"), Vec::<Vec<Value>>::new());
    }
}
