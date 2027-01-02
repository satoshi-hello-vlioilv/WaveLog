//! データソース同士のクエリ結合の読む側（消した `backend/query_join.py` の `definitions_for`・`apply_joins`・`summarize` と
//! `master_repo.query_joins` の写し・§9.658）。
//!
//! 持つのは: **どの結合が効くか**（`definitions_for`）・**行へ当てる**（`apply_joins`）・
//! **まとめの診断**（`summarize`）・**マスタの定義を読む**（`query_joins`）。画面の一覧と下見は [`crate::join_master`]。
//! 書き手（`クエリ結合マスタ` を書く所）は [`crate::join_write`]。
//!
//! 読む場所はすべて `Sources` が答える（本番は起動時の `DBS`＋`tables::cfg`、試験表は一時の DB）。判定はここ1箇所。
//!
//! Python と変わる所（意図して）:
//!   - DATETIME と宣言された列の値は保存された字のまま（Python は日時へ直して HTTP の日付の字で返す・§9.655 と同じ扱い）
//!   - 例外の字は SQLite の応答のまま（Python の `sqlite3` の言い回しと同じになるのは SQLite 由来の文だけ）

use crate::filter_sql::qi;
use crate::lot_identity::FEATURE_ALIASES;
use crate::pyish::{py_str, py_str_or_empty, py_str_or_none_empty, py_strip, truthy};
use crate::tables::{norm_name, open_ro, table_names, Cf, Fail};
use crate::{datasource, sqlfn};
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use unicode_normalization::UnicodeNormalization;

const IN_CHUNK: usize = 100;
const MAX_RIGHT_ROWS: usize = 20000;
const MAX_LEFT_KEYS: usize = 200000;

pub const KIND_DEFAULT: &str = "left";
pub const PURPOSE_LIST: &str = "";
pub const PURPOSE_FINISH: &str = "完了突合";
pub(crate) const TABLE: &str = "クエリ結合マスタ";
const BUILTIN_NAME: &str = "品質データ";
/// 既定の結合を解除する印（パス設定マスタ。`off`＝使わない・既定は使う）。
pub(crate) const BUILTIN_SWITCH: &str = "builtin_quality_join";
const QUALITY_ALIASES: [&str; 3] = ["lotNo", "castingNo", "mfgMaterial"];
const MAX_KEYS: usize = 6;
const MAX_COLUMNS: usize = 400;

pub type Row = Map<String, Value>;

/// 結合の仕方。判定は3つの真偽値（どの行を残すか）だけで、呼び名と説明は画面の札がそのまま並べる（画面へ写さない・§9.194）。
pub struct Kind {
    pub key: &'static str,
    pub label: &'static str,
    short: &'static str,
    summary: &'static str,
    when: &'static str,
    matched: bool,
    left_only: bool,
    right_only: bool,
}

const KINDS: [Kind; 6] = [
    Kind {
        key: "left",
        label: "左外部結合",
        short: "この一覧は全部残す",
        summary: "この一覧の行はすべて残し、相手に当たった行だけ列に値が入ります。当たらなかった行は空欄になります。",
        when: "相手のデータを「参考として添える」ときはこれ。行が減らないので、一覧の件数も並び順も今までどおりです。",
        matched: true,
        left_only: true,
        right_only: false,
    },
    Kind {
        key: "inner",
        label: "内部結合",
        short: "両方にある行だけ",
        summary: "相手に当たった行だけを残します。当たらなかった行は一覧から消えます。",
        when: "「相手にも登録があるものだけ見たい」ときに。行が減ります。",
        matched: true,
        left_only: false,
        right_only: false,
    },
    Kind {
        key: "right",
        label: "右外部結合",
        short: "相手を全部残す",
        summary: "相手の行をすべて残します。この一覧に当たらなかった相手の行は、突合キーだけが入った行として増えます。",
        when: "「相手を主役にして、こちらの値を添える」ときに。行が増えることがあります。",
        matched: true,
        left_only: false,
        right_only: true,
    },
    Kind {
        key: "full",
        label: "完全外部結合",
        short: "どちらかにあれば残す",
        summary: "この一覧の行も相手の行も、すべて残します。片方にしかない行はもう片方の列が空欄になります。",
        when: "「両方を突き合わせて、抜けを洗い出す」ときに。行が増えることがあります。",
        matched: true,
        left_only: true,
        right_only: true,
    },
    Kind {
        key: "leftOnly",
        label: "この一覧にしかない行",
        short: "相手に無いものだけ",
        summary: "相手に当たらなかった行だけを残します。**相手の列は足しません**（当たっていないので値がありません）。",
        when: "「相手に登録し忘れているものを探す」ときに。行が減ります。",
        matched: false,
        left_only: true,
        right_only: false,
    },
    Kind {
        key: "rightOnly",
        label: "相手にしかない行",
        short: "この一覧に無いものだけ",
        summary: "この一覧に当たらなかった相手の行だけを出します。この一覧の列は突合キー以外すべて空欄になります。",
        when: "「相手にあるのにこちらに無いものを探す」ときに。この一覧の行は1件も残りません。",
        matched: false,
        left_only: false,
        right_only: true,
    },
];

/// 画面が並べる結合の仕方（見本の図も同じ3つの真偽値から描く）。
pub fn kinds_json() -> Vec<Value> {
    KINDS
        .iter()
        .map(|k| {
            json!({"key": k.key, "label": k.label, "short": k.short, "summary": k.summary, "when": k.when,
                   "matched": k.matched, "leftOnly": k.left_only, "rightOnly": k.right_only})
        })
        .collect()
}

fn kind_by_key(k: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|x| x.key == k)
}

/// 知っている結合の仕方か。
pub(crate) fn is_kind(k: &str) -> bool {
    kind_by_key(k).is_some()
}

/// 定義から結合の仕方を引く。知らない値・未設定は既定（左外部）。
pub(crate) fn kind_of(d: &Value) -> &'static Kind {
    kind_by_key(&d_text(d, "kind")).unwrap_or_else(|| kind_by_key(KIND_DEFAULT).expect("既定の結合"))
}

/// `d.get(k) or ''` を字にしたもの。
fn d_text(d: &Value, k: &str) -> String {
    d.get(k).map(py_str_or_empty).unwrap_or_default()
}

/// データソース1件の見え方（鍵で引ける）。
#[derive(Debug, Clone)]
pub struct Entry {
    pub label: String,
    pub pattern: bool,
}

/// 結合が頼る外の答え。本番は `Live`、試験表は一時の DB を指す物。
pub trait Sources {
    /// `DBS[key]`。
    fn entry(&self, key: &str) -> Option<Entry>;
    /// `cfg(key)`（読む場所＝写し）。読めなければ失敗。
    fn cfg(&self, key: &str) -> Result<Cf, Fail>;
    /// `DBS[key]` の元のパスと既定の表（`cfg()` が失敗したときの代わり）。
    fn raw_cf(&self, key: &str) -> Option<Cf>;
    /// 役割「仕掛」「品質」のキー。
    fn work_key(&self) -> Option<String>;
    fn quality_key(&self) -> Option<String>;
    /// マスタ DB（`クエリ結合マスタ` を持つ）。
    fn master_path(&self) -> PathBuf;
    /// パス設定マスタの1項目。
    fn path_config(&self, key: &str) -> Option<String>;
    /// 一覧がどこを読んだか（`mirror`＝手元の写し・`share`＝共有・`local`＝この端末の物）。応答の `timing.source`。
    fn source_kind(&self, key: &str) -> &'static str;
}

/// 本番の `Sources`（起動時の `DBS` と `tables::cfg`）。
pub struct Live;

impl Sources for Live {
    fn entry(&self, key: &str) -> Option<Entry> {
        let e = datasource::dbs()?.entry(key)?;
        let t = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Some(Entry { label: t("label"), pattern: !t("pattern").is_empty() })
    }
    fn cfg(&self, key: &str) -> Result<Cf, Fail> {
        crate::tables::cfg(key)
    }
    fn raw_cf(&self, key: &str) -> Option<Cf> {
        let e = datasource::dbs()?.entry(key)?;
        let t = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Some(Cf { path: PathBuf::from(t("path")), preferred: t("preferred") })
    }
    fn work_key(&self) -> Option<String> {
        datasource::dbs()?.purpose_key(datasource::PURPOSE_WORK).map(str::to_string)
    }
    fn quality_key(&self) -> Option<String> {
        datasource::dbs()?.purpose_key(datasource::PURPOSE_QUALITY).map(str::to_string)
    }
    fn master_path(&self) -> PathBuf {
        datasource::dbs().map(|d| d.master_path.clone()).unwrap_or_default()
    }
    /// 結合のスイッチ（既定の結合の解除）は**押した直後から効く**（再起動を待たせない・§9.193）ので、
    /// 起動時の控え（`dbs().cfg`）ではなく**マスタの今の値**を都度読む（Python の `path_config_value()` と同じ）。
    fn path_config(&self, key: &str) -> Option<String> {
        let d = datasource::dbs()?;
        crate::master::path_config_value(&crate::master::path_config_at(&d.master_path), key)
    }
    fn source_kind(&self, key: &str) -> &'static str {
        let (Some(e), Ok(cf)) = (datasource::dbs().and_then(|d| d.entry(key)), self.cfg(key)) else { return "local" };
        let text = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or("");
        if text("role") != "readonly" {
            "local"
        } else if cf.path.as_path() != Path::new(text("path")) {
            "mirror"
        } else {
            "share"
        }
    }
}

// ---------------------------------------------------------------- 値と列の名前
/// 突合キーの値。全角/半角・前後空白のゆれを吸収する。
pub fn norm_value(v: Option<&Value>) -> String {
    let s = v.map(py_str_or_none_empty).unwrap_or_default();
    py_strip(&s.nfkc().collect::<String>()).to_string()
}

/// `find_column`（完全一致 → ゆれ吸収 → 部分一致の順）。
pub(crate) fn find_column(columns: &[String], aliases: &[&str]) -> Option<String> {
    for a in aliases {
        if columns.iter().any(|c| c == a) {
            return Some((*a).to_string());
        }
    }
    let mut norm: HashMap<String, &String> = HashMap::new();
    for c in columns {
        norm.insert(norm_name(c), c); // 同じ名前は後が前を置き換える（辞書の作り方と同じ）
    }
    for a in aliases {
        if let Some(h) = norm.get(&norm_name(a)).filter(|h| !h.is_empty()) {
            return Some((*h).clone());
        }
    }
    columns.iter().find(|c| aliases.iter().any(|a| norm_name(c).contains(&norm_name(a)))).cloned()
}

pub(crate) fn aliases_of(alias: &str) -> &'static [&'static str] {
    FEATURE_ALIASES.iter().find(|(k, _)| *k == alias).map(|(_, v)| *v).unwrap_or(&[])
}

/// 列名を引く。完全一致 → ゆれ吸収 → （既定の結合だけ）別名表。
fn resolve_key_column(columns: &[String], name: &str, alias: &str) -> Option<String> {
    if columns.iter().any(|c| c == name) {
        return Some(name.to_string());
    }
    let mut lowered: HashMap<String, &String> = HashMap::new();
    for c in columns {
        lowered.insert(norm_name(c), c);
    }
    if let Some(h) = lowered.get(&norm_name(name)).filter(|h| !h.is_empty()) {
        return Some((*h).clone());
    }
    if !alias.is_empty() {
        return find_column(columns, aliases_of(alias));
    }
    None
}

fn key_alias(k: &Value) -> String {
    d_text(k, "alias")
}

// ---------------------------------------------------------------- 定義を読む
fn json_list(raw: &Value) -> Value {
    if !truthy(raw) {
        return json!([]);
    }
    match raw {
        Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| json!([])),
        _ => json!([]),
    }
}

fn chars_to(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

pub(crate) fn normalize_keys(raw: &Value) -> Vec<Value> {
    let mut out: Vec<(String, String)> = Vec::new();
    for item in raw.as_array().map(Vec::as_slice).unwrap_or(&[]) {
        if !item.is_object() {
            continue;
        }
        let l = chars_to(py_strip(&d_text(item, "left")), 120);
        let r = chars_to(py_strip(&d_text(item, "right")), 120);
        if l.is_empty() || r.is_empty() || out.iter().any(|(a, b)| *a == l && *b == r) {
            continue;
        }
        out.push((l, r));
        if out.len() >= MAX_KEYS {
            break;
        }
    }
    out.into_iter().map(|(l, r)| json!({"left": l, "right": r})).collect()
}

pub(crate) fn normalize_columns(raw: &Value) -> Vec<Value> {
    let mut out: Vec<String> = Vec::new();
    for x in raw.as_array().map(Vec::as_slice).unwrap_or(&[]) {
        let n = chars_to(py_strip(&py_str_or_empty(x)), 120);
        if !n.is_empty() && !out.contains(&n) {
            out.push(n);
        }
        if out.len() >= MAX_COLUMNS {
            break;
        }
    }
    out.into_iter().map(Value::String).collect()
}

pub(crate) fn finish_when_of(raw: &Value) -> &'static str {
    match py_strip(&py_str_or_empty(raw)) {
        "hit" => "hit",
        _ => "gone",
    }
}

pub(crate) fn take_of(raw: &Value, columns: &Value) -> &'static str {
    match py_strip(&py_str_or_empty(raw)) {
        "times" => "times",
        "some" if !truthy(columns) => "times",
        "some" => "some",
        "all" => "all",
        _ if truthy(columns) => "some",
        _ => "all",
    }
}

/// `master_repo._join_row()`。受けるのは列名の辞書。
fn join_row(d: &Map<String, Value>) -> Result<Value, String> {
    let get = |k: &str| d.get(k).cloned().unwrap_or(Value::Null);
    let text = |k: &str| py_strip(&py_str_or_empty(&get(k))).to_string();
    let jid = get("結合ID");
    let name = text("結合名");
    let multi = text("複数一致");
    let kind = text("結合方法");
    let purpose = text("用途");
    let order = crate::datasource::order_of(&get("表示順"));
    let cols_raw = json_list(&get("取り込む列JSON"));
    let finish = purpose == PURPOSE_FINISH;
    Ok(json!({
        "id": jid,
        "name": if name.is_empty() { format!("結合{}", py_str(&jid)) } else { name },
        "kind": if kind_by_key(&kind).is_some() { kind } else { KIND_DEFAULT.to_string() },
        "purpose": if purpose == PURPOSE_LIST || finish { purpose } else { PURPOSE_LIST.to_string() },
        "left": text("対象データソース"),
        "leftTable": text("対象テーブル"),
        "right": text("相手データソース"),
        "rightTable": text("相手テーブル"),
        "keys": normalize_keys(&json_list(&get("突合キーJSON"))),
        "columns": normalize_columns(&cols_raw),
        "prefix": chars_to(&text("接頭辞"), 40),
        "finishColumn": chars_to(&text("完了日時列"), 120),
        "startColumn": chars_to(&text("開始日時列"), 120),
        "finishWhen": finish_when_of(&get("完了の条件")),
        "take": if finish { take_of(&get("持ち帰る値"), &cols_raw) } else { "all" },
        "useInSchedule": !truthy(&get("スケジュール除外")),
        "multi": if multi == "blank" { "blank" } else { "first" },
        "order": order,
        "active": match get("有効") { Value::Null => true, v => truthy(&v) },
    }))
}

const EXTRA: [&str; 7] = ["結合方法", "用途", "完了日時列", "スケジュール除外", "開始日時列", "完了の条件", "持ち帰る値"];
const BASE: [&str; 12] = [
    "結合ID",
    "結合名",
    "対象データソース",
    "対象テーブル",
    "相手データソース",
    "相手テーブル",
    "突合キーJSON",
    "取り込む列JSON",
    "接頭辞",
    "複数一致",
    "表示順",
    "有効",
];

/// `master_repo.query_joins()`。表が無ければ空。
pub fn query_joins(c: &Connection, include_disabled: bool) -> Result<Vec<Value>, String> {
    let e = |x: rusqlite::Error| x.to_string();
    if !table_names(c).map_err(|f| f.msg)?.iter().any(|n| n == TABLE) {
        return Ok(vec![]);
    }
    let have: HashSet<String> = {
        let mut st = c.prepare(&format!("PRAGMA table_info([{TABLE}])")).map_err(e)?;
        let rows = st.query_map([], |r| r.get::<_, String>(1)).map_err(e)?;
        rows.collect::<Result<_, _>>().map_err(e)?
    };
    let names: Vec<&str> = BASE.iter().copied().chain(EXTRA.iter().copied().filter(|n| have.contains(*n))).collect();
    let sel = names.iter().map(|n| format!("[{n}]")).collect::<Vec<_>>().join(",");
    let mut st = c.prepare(&format!("SELECT {sel} FROM [{TABLE}] ORDER BY [表示順],[結合ID]")).map_err(e)?;
    let rows = st
        .query_map([], |r| {
            let mut m = Map::new();
            for (i, n) in names.iter().enumerate() {
                m.insert((*n).to_string(), sqlfn::json_of(r.get_ref(i)?));
            }
            Ok(m)
        })
        .map_err(e)?;
    let mut out = Vec::new();
    for r in rows {
        let d = join_row(&r.map_err(e)?)?;
        if d["active"] == json!(true) || include_disabled {
            out.push(d);
        }
    }
    Ok(out)
}

/// 既定の結合を使うか。パス設定マスタの1行（`off` で解除）。
pub fn builtin_enabled(src: &dyn Sources) -> bool {
    !py_strip(&src.path_config(BUILTIN_SWITCH).unwrap_or_default()).to_lowercase().eq("off")
}

fn quality_label(alias: &str) -> &'static str {
    match alias {
        "lotNo" => "ロット番号",
        "castingNo" => "鋳造番号",
        _ => "製造材質",
    }
}

/// 役割「仕掛」と「品質」が両方あるときだけ名乗る、保存されない既定の結合。
pub fn builtin_def(src: &dyn Sources) -> Option<Value> {
    let (w, q) = (src.work_key().filter(|s| !s.is_empty())?, src.quality_key().filter(|s| !s.is_empty())?);
    let keys: Vec<Value> =
        QUALITY_ALIASES.iter().map(|a| json!({"left": quality_label(a), "right": quality_label(a), "alias": a})).collect();
    Some(json!({
        "id": 0, "builtin": true, "name": BUILTIN_NAME, "left": w, "leftTable": "", "right": q, "rightTable": "",
        "keys": keys, "columns": [], "prefix": "", "multi": "first", "kind": KIND_DEFAULT, "order": -1, "active": true,
    }))
}

/// マスタに保存されている、有効な結合。一瞬開けないときは前に読めた顔ぶれ（[`crate::master::Kept`]）——空で答えると、足していた列が
/// 黙って消え、完了突合が1件も当たらない（§9.910）。1度も読めていなければ理由。マスタがまだ無いのは「結合が無い」。
pub fn known_definitions(src: &dyn Sources) -> Result<Vec<Value>, String> {
    static SEEN: crate::master::Kept<Vec<Value>> = crate::master::Kept::new();
    let at = src.master_path();
    if !at.exists() {
        return Ok(vec![]);
    }
    let got = open_ro(&at).map_err(|f| f.msg).and_then(|c| query_joins(&c, false));
    SEEN.settle(&at, got.ok()).ok_or_else(|| crate::master::busy_word("マスタ"))
}

/// [`known_definitions`] の、分からないときは空で続ける版。
pub fn all_definitions(src: &dyn Sources) -> Vec<Value> {
    known_definitions(src).unwrap_or_default()
}

/// 登録した結合を1度も読めていないときに、結合の内訳で理由を言うための1件（[`apply_one`] は行に触らず理由だけ返す）。
fn unread_def(why: &str) -> Value {
    json!({"name": "登録した結合", "unread": why, "keys": [], "right": ""})
}

fn right_label(src: &dyn Sources, d: &Value) -> String {
    let key = d_text(d, "right");
    src.entry(&key).map(|e| e.label).filter(|l| !l.is_empty()).unwrap_or(if key.is_empty() { "相手".to_string() } else { key })
}

/// この定義が**いつまでも効かない**理由（空＝効く）。
pub fn definition_issue(src: &dyn Sources, d: &Value) -> String {
    if d_text(d, "purpose") != PURPOSE_LIST {
        return String::new();
    }
    if src.entry(&d_text(d, "right")).is_some_and(|e| e.pattern) {
        return format!(
            "相手の「{}」は設備ごとのファイルなので、一覧に列を足せません。作業スケジュールのロットを完了にするなら、用途を「完了突合」にしてください。",
            right_label(src, d)
        );
    }
    String::new()
}

/// この一覧（データソース＋表）に効く結合を、当てる順に返す。
pub fn definitions_for(src: &dyn Sources, db_key: &str, table: &str, include_builtin: bool, for_schedule: bool) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for d in known_definitions(src).unwrap_or_else(|why| vec![unread_def(&why)]) {
        if d.get("unread").is_some() {
            out.push(d);
            continue;
        }
        if d_text(&d, "left") != db_key || d_text(&d, "purpose") != PURPOSE_LIST {
            continue;
        }
        if for_schedule && d["useInSchedule"] == json!(false) {
            continue;
        }
        if !definition_issue(src, &d).is_empty() {
            continue;
        }
        let lt = d_text(&d, "leftTable");
        if !lt.is_empty() && !table.is_empty() && lt != table {
            continue;
        }
        out.push(d);
    }
    if include_builtin && builtin_enabled(src) {
        if let Some(b) = builtin_def(src) {
            if d_text(&b, "left") == db_key && !out.iter().any(|d| d.get("right") == b.get("right")) {
                out.insert(0, b);
            }
        }
    }
    out
}

// ---------------------------------------------------------------- 行へ当てる
fn info(d: &Value, applied: bool, reason: &str) -> Map<String, Value> {
    let k = kind_of(d);
    let m = json!({
        "id": d.get("id").cloned().unwrap_or(Value::Null), "name": d_text(d, "name"), "builtin": truthy(d.get("builtin").unwrap_or(&Value::Null)),
        "right": d_text(d, "right"), "table": "", "applied": applied, "reason": reason, "matched": 0, "ambiguous": 0,
        "addedColumns": 0, "addedColumnNames": [], "kind": k.key, "kindLabel": k.label, "rowsBefore": 0, "rowsAfter": 0,
        "droppedRows": 0, "addedRows": 0, "note": "",
    });
    m.as_object().cloned().unwrap_or_default()
}

fn info_t(d: &Value, table: &str, reason: &str) -> Map<String, Value> {
    let mut m = info(d, false, reason);
    m.insert("table".into(), json!(table));
    m
}

fn no_right_reason(src: &dyn Sources, key: &str) -> String {
    if src.entry(key).is_some_and(|e| e.pattern) {
        return format!(
            "相手のデータソース「{key}」は設備ごとのファイルなので、一覧に足す結合の相手にはできません（用途「完了突合」で使います）。"
        );
    }
    format!("相手のデータソース「{key}」が登録されていません（無効にした・キーを変えた・再起動していない、のいずれかです）。")
}

/// データソースの設定を**読む場所（写し）で**返す。無ければ None。
pub(crate) fn source_cfg(src: &dyn Sources, key: &str) -> Option<Cf> {
    if key.is_empty() {
        return None;
    }
    let e = src.entry(key)?;
    if e.pattern {
        return None;
    }
    src.cfg(key).ok().or_else(|| src.raw_cf(key))
}

fn open_fn(cf: &Cf) -> Result<Connection, Fail> {
    let c = open_ro(&cf.path)?;
    sqlfn::register(&c)?;
    Ok(c)
}

fn cols_in(c: &Connection, t: &str) -> Result<Vec<String>, rusqlite::Error> {
    let st = c.prepare(&format!("SELECT * FROM {} LIMIT 1", qi(t)))?;
    Ok(st.column_names().map(str::to_string).collect())
}

/// 相手の表を決める。戻り値は (表, 列, 理由)。
fn right_table(d: &Value, c: &Connection, cf: &Cf) -> (Option<String>, Vec<String>, String) {
    let names = match table_names(c) {
        Ok(n) => n,
        Err(f) => return (None, vec![], f.msg),
    };
    if names.is_empty() {
        return (None, vec![], "相手のデータソースに表がありません。".into());
    }
    let want = py_strip(&d_text(d, "rightTable")).to_string();
    if !want.is_empty() {
        if !names.contains(&want) {
            return (None, vec![], format!("相手の表「{want}」がありません（ある表: {}）。", names.join("・")));
        }
        return match cols_in(c, &want) {
            Ok(cs) => (Some(want), cs, String::new()),
            Err(e) => (None, vec![], format!("相手の表「{want}」の列を読めません: {e}")),
        };
    }
    let mut ordered: Vec<String> = Vec::new();
    if names.contains(&cf.preferred) {
        ordered.push(cf.preferred.clone());
    }
    ordered.extend(names.iter().filter(|n| **n != cf.preferred).cloned());
    let keys = d.get("keys").and_then(Value::as_array).cloned().unwrap_or_default();
    if truthy(d.get("builtin").unwrap_or(&Value::Null)) {
        for t in &ordered {
            let Ok(cs) = cols_in(c, t) else { continue };
            if keys.iter().all(|k| resolve_key_column(&cs, &d_text(k, "right"), &key_alias(k)).is_some()) {
                return (Some(t.clone()), cs, String::new());
            }
        }
        let missing = QUALITY_ALIASES.iter().map(|a| quality_label(a)).collect::<Vec<_>>().join("・");
        return (None, vec![], format!("突合キー（{missing}）が揃った表が相手にありません。"));
    }
    let t = ordered[0].clone();
    match cols_in(c, &t) {
        Ok(cs) => (Some(t), cs, String::new()),
        Err(e) => (None, vec![], format!("相手の表「{t}」の列を読めません: {e}")),
    }
}

/// 足す列の名前を決める。戻り値は (相手の列名, 一覧での名前) の並び。
pub(crate) fn added_names(d: &Value, right_cols: &[String], left_cols: &[String], key_right: &HashSet<String>) -> Vec<(String, String)> {
    let want: Vec<String> = d.get("columns").and_then(Value::as_array).map(|a| a.iter().map(py_str).collect()).unwrap_or_default();
    let pref = d_text(d, "prefix");
    let left: HashSet<&String> = left_cols.iter().collect();
    let mut out: Vec<(String, String)> = Vec::new();
    for c in right_cols {
        if !want.is_empty() && !want.contains(c) {
            continue;
        }
        if key_right.contains(c) && want.is_empty() {
            continue;
        }
        let name = format!("{pref}{c}");
        if left.contains(&name) || out.iter().any(|(_, n)| *n == name) {
            continue;
        }
        out.push((c.clone(), name));
    }
    out
}

type Key = Vec<String>;

/// この一覧が持つ突合キーを全部集める。戻り値は (集合 か None, 但し書き)。
fn left_key_set(src: &dyn Sources, base_key: &str, base_table: &str, key_names: &[String]) -> (Option<HashSet<Key>>, String) {
    let Some(cf) = source_cfg(src, base_key) else { return (None, String::new()) };
    if base_table.is_empty() {
        return (None, String::new());
    }
    let run = || -> Result<(HashSet<Key>, usize), String> {
        let c = open_ro(&cf.path).map_err(|f| f.msg)?;
        let sel = key_names.iter().map(|n| qi(n)).collect::<Vec<_>>().join(",");
        let mut st = c.prepare(&format!("SELECT {sel} FROM {} LIMIT {}", qi(base_table), MAX_LEFT_KEYS + 1)).map_err(|e| e.to_string())?;
        let mut rows = st.query([]).map_err(|e| e.to_string())?;
        let (mut out, mut n) = (HashSet::new(), 0usize);
        while let Some(r) = rows.next().map_err(|e| e.to_string())? {
            n += 1;
            if n > MAX_LEFT_KEYS {
                break;
            }
            let mut k = Vec::new();
            for i in 0..key_names.len() {
                k.push(norm_value(Some(&sqlfn::json_of(r.get_ref(i).map_err(|e| e.to_string())?))));
            }
            out.insert(k);
        }
        Ok((out, n))
    };
    match run() {
        Err(e) => (None, format!("この一覧のキーを読めませんでした（{e}）。")),
        Ok((out, n)) if n > MAX_LEFT_KEYS => (Some(out), format!("この一覧が大きいため、先頭{MAX_LEFT_KEYS}行と突き合わせました。")),
        Ok((out, _)) => (Some(out), String::new()),
    }
}

/// 相手の行の索引（挿入順を持つ・同じキーの2件目は数えるだけ）。
struct Index {
    order: Vec<(Key, Row)>,
    pos: HashMap<Key, usize>,
    dup: HashSet<Key>,
    ambiguous: usize,
}

impl Index {
    fn take(&mut self, take_cols: &[String], rights: &[String], row: Vec<Value>) {
        let dd: Row = take_cols.iter().cloned().zip(row).collect();
        let rk: Key = rights.iter().map(|x| norm_value(dd.get(x))).collect();
        if self.pos.contains_key(&rk) {
            self.ambiguous += 1;
            self.dup.insert(rk);
            return; // 表示順の最初の1件を残す
        }
        self.pos.insert(rk.clone(), self.order.len());
        self.order.push((rk, dd));
    }
    fn get(&self, k: &Key) -> Option<&Row> {
        self.pos.get(k).map(|i| &self.order[*i].1)
    }
}

/// 相手の行を突合キーで索引する。「相手にしかない行」を出す結合のときだけ丸ごと読む。
#[allow(clippy::too_many_arguments)]
fn read_right(
    c: &Connection,
    t: &str,
    right_cols: &[String],
    rights: &[String],
    rows: &[Row],
    lefts: &[String],
    need_all: bool,
    want: &[String],
) -> Result<Index, rusqlite::Error> {
    let mut idx = Index { order: vec![], pos: HashMap::new(), dup: HashSet::new(), ambiguous: 0 };
    let have: HashSet<&String> = right_cols.iter().collect();
    let mut take_cols: Vec<String> = want.iter().filter(|x| have.contains(x)).cloned().collect();
    if take_cols.is_empty() {
        take_cols = right_cols.to_vec();
    }
    let sel = take_cols.iter().map(|x| qi(x)).collect::<Vec<_>>().join(",");
    let n = take_cols.len();
    let grab = |r: &rusqlite::Row<'_>| -> rusqlite::Result<Vec<Value>> { (0..n).map(|i| Ok(sqlfn::json_of(r.get_ref(i)?))).collect() };
    if need_all {
        let mut st = c.prepare(&format!("SELECT {sel} FROM {} LIMIT {MAX_RIGHT_ROWS}", qi(t)))?;
        let all = st.query_map([], grab)?.collect::<Result<Vec<_>, _>>()?;
        for row in all {
            idx.take(&take_cols, rights, row);
        }
        return Ok(idx);
    }
    let mut first: Vec<String> = rows.iter().map(|r| norm_value(r.get(&lefts[0]))).filter(|s| !s.is_empty()).collect();
    first.sort();
    first.dedup();
    let mut read = 0usize;
    'outer: for chunk in first.chunks(IN_CHUNK) {
        let ph = vec!["?"; chunk.len()].join(",");
        let mut st = c.prepare(&format!("SELECT {sel} FROM {} WHERE CStr({}) IN ({ph})", qi(t), qi(&rights[0])))?;
        let got = st.query_map(params_from_iter(chunk.iter()), grab)?.collect::<Result<Vec<_>, _>>()?;
        for row in got {
            read += 1;
            if read > MAX_RIGHT_ROWS {
                break 'outer;
            }
            idx.take(&take_cols, rights, row);
        }
    }
    Ok(idx)
}

/// 1つの結合を行へ当てる。戻り値は (列, 行, 診断)。
fn apply_one(
    src: &dyn Sources,
    d: &Value,
    base_key: &str,
    base_table: &str,
    columns: Vec<String>,
    rows: Vec<Row>,
) -> (Vec<String>, Vec<Row>, Map<String, Value>) {
    if let Some(why) = d.get("unread").and_then(Value::as_str) {
        return (columns, rows, info(d, false, why));
    }
    let kind = kind_of(d);
    let keys = d.get("keys").and_then(Value::as_array).cloned().unwrap_or_default();
    if keys.is_empty() {
        return (columns, rows, info(d, false, "突合キーが登録されていません。"));
    }
    let left_cols: Vec<(&Value, Option<String>)> =
        keys.iter().map(|k| (k, resolve_key_column(&columns, &d_text(k, "left"), &key_alias(k)))).collect();
    let missing: Vec<String> = left_cols.iter().filter(|(_, h)| h.is_none()).map(|(k, _)| d_text(k, "left")).collect();
    if !missing.is_empty() {
        return (columns, rows, info(d, false, &format!("この一覧に突合キーの列がありません: {}", missing.join("・"))));
    }
    let right_key = d_text(d, "right");
    let Some(right_cfg) = source_cfg(src, &right_key) else {
        return (columns, rows, info(d, false, &no_right_reason(src, &d.get("right").map(py_str).unwrap_or_else(|| "None".into()))));
    };
    let lefts: Vec<String> = left_cols.iter().filter_map(|(_, h)| h.clone()).collect();
    if rows.is_empty() && !kind.right_only {
        return (columns, rows, info(d, false, "表示中の行がありません。"));
    }
    if !rows.is_empty() && !kind.right_only && !rows.iter().any(|r| !norm_value(r.get(&lefts[0])).is_empty()) {
        return (columns, rows, info(d, false, &format!("表示中の行に「{}」の値がありません。", lefts[0])));
    }
    // ---- 相手を読む
    enum Got {
        Done(Map<String, Value>),
        Read { t: String, rights: Vec<String>, pairs: Vec<(String, String)>, idx: Index, add_cols: bool, right_empty: bool },
    }
    let read = || -> Result<Got, String> {
        let c = open_fn(&right_cfg).map_err(|f| f.msg)?;
        let (t, right_cols, err) = right_table(d, &c, &right_cfg);
        let Some(t) = t else { return Ok(Got::Done(info(d, false, &err))) };
        let rights: Vec<Option<String>> =
            keys.iter().map(|k| resolve_key_column(&right_cols, &d_text(k, "right"), &key_alias(k))).collect();
        let lost: Vec<String> = keys.iter().zip(&rights).filter(|(_, h)| h.is_none()).map(|(k, _)| d_text(k, "right")).collect();
        if !lost.is_empty() {
            return Ok(Got::Done(info_t(d, &t, &format!("相手の表「{t}」に突合キーの列がありません: {}", lost.join("・")))));
        }
        let rights: Vec<String> = rights.into_iter().flatten().collect();
        let add_cols = kind.matched || kind.right_only;
        let key_right: HashSet<String> = rights.iter().cloned().collect();
        let pairs = if add_cols { added_names(d, &right_cols, &columns, &key_right) } else { vec![] };
        let mut want: Vec<String> = Vec::new();
        for x in rights.iter().cloned().chain(pairs.iter().map(|(s, _)| s.clone())) {
            if !want.contains(&x) {
                want.push(x);
            }
        }
        let idx = read_right(&c, &t, &right_cols, &rights, &rows, &lefts, kind.right_only, &want).map_err(|e| e.to_string())?;
        let right_empty = idx.order.is_empty()
            && c.prepare(&format!("SELECT 1 FROM {} LIMIT 1", qi(&t)))
                .and_then(|mut s| s.exists([]))
                .map(|x| !x)
                .map_err(|e| e.to_string())?;
        Ok(Got::Read { t, rights, pairs, idx, add_cols, right_empty })
    };
    let got = match read() {
        Ok(g) => g,
        Err(e) => return (columns, rows, info(d, false, &format!("相手のデータへ接続できません: {e}"))),
    };
    let (t, rights, pairs, idx, add_cols, right_empty) = match got {
        Got::Done(i) => return (columns, rows, i),
        Got::Read { t, rights, pairs, idx, add_cols, right_empty } => (t, rights, pairs, idx, add_cols, right_empty),
    };
    if right_empty {
        let reason = format!(
            "相手の表「{t}」にデータが1行もありません（{}のデータが届いていないか、置き場が違います）。この一覧の行はそのまま出しています。",
            right_label(src, d)
        );
        return (columns, rows, info_t(d, &t, &reason));
    }
    if add_cols && pairs.is_empty() {
        let reason = "足せる列がありません（取り込む列の指定が今の相手の列と合っていないか、すべて同じ名前の列が一覧側にあります。接頭辞を入れると足せます）。";
        return (columns, rows, info_t(d, &t, reason));
    }
    let mut note = String::new();
    let mut left_all: Option<HashSet<Key>> = None;
    if kind.right_only {
        let (set, n) = left_key_set(src, base_key, base_table, &lefts);
        note = n;
        left_all = Some(match set {
            Some(s) => s,
            None => {
                note.push_str("表示中のページと突き合わせました（この一覧の全体を読めませんでした）。");
                rows.iter().map(|r| lefts.iter().map(|x| norm_value(r.get(x))).collect()).collect()
            }
        });
    }
    let blank = d_text(d, "multi") == "blank";
    let mut merged: Vec<Row> = Vec::new();
    let (mut matched, mut dropped) = (0usize, 0usize);
    for r in &rows {
        let rk: Key = lefts.iter().map(|x| norm_value(r.get(x))).collect();
        if let Some(hit) = idx.get(&rk) {
            matched += 1;
            if !kind.matched {
                dropped += 1;
                continue;
            }
            let mut add = Row::new();
            if !(blank && idx.dup.contains(&rk)) {
                for (s, name) in &pairs {
                    add.insert(name.clone(), hit.get(s).cloned().unwrap_or(Value::Null));
                }
            }
            for (k, v) in r {
                add.insert(k.clone(), v.clone()); // 左（元の一覧）を必ず優先する
            }
            merged.push(add);
        } else {
            if !kind.left_only {
                dropped += 1;
                continue;
            }
            merged.push(r.clone());
        }
    }
    // 1行も当たらないのに行を落とすと一覧が空になる。当たった行に絞る結合の失敗は、行をそのまま出して理由を返す。
    if !rows.is_empty() && matched == 0 && kind.matched && !kind.left_only {
        let reason = format!(
            "キーが一致する行が相手にありませんでした（照合先: {t}）。当たった行に絞る結合ですが、1行も当たらないので、この一覧の行をそのまま出しています。"
        );
        return (columns, rows, info_t(d, &t, &reason));
    }
    let mut added_rows = 0usize;
    if let Some(left_all) = &left_all {
        for (rk, hit) in &idx.order {
            if left_all.contains(rk) {
                continue;
            }
            let mut row = Row::new();
            for (lc, rc) in lefts.iter().zip(&rights) {
                row.insert(lc.clone(), hit.get(rc).cloned().unwrap_or(Value::Null));
            }
            for (s, name) in &pairs {
                row.insert(name.clone(), hit.get(s).cloned().unwrap_or(Value::Null));
            }
            merged.push(row);
            added_rows += 1;
        }
    }
    let names: Vec<String> = pairs.iter().map(|(_, n)| n.clone()).collect();
    let mut i = info(d, true, "");
    i.insert("table".into(), json!(t));
    i.insert("matched".into(), json!(matched));
    i.insert("ambiguous".into(), json!(idx.ambiguous));
    i.insert("addedColumns".into(), json!(names.len()));
    i.insert("addedColumnNames".into(), json!(names));
    i.insert("rowsBefore".into(), json!(rows.len()));
    i.insert("rowsAfter".into(), json!(merged.len()));
    i.insert("droppedRows".into(), json!(dropped));
    i.insert("addedRows".into(), json!(added_rows));
    i.insert("note".into(), json!(note));
    if matched == 0 && kind.matched {
        i.insert("reason".into(), json!(format!("キーが一致する行が相手にありませんでした（照合先: {t}）。")));
    }
    let mut cols = columns;
    cols.extend(names);
    (cols, merged, i)
}

/// 行に結合を当てる。戻り値は (列名, 行, 結合ごとの診断)。左（元の一覧）の値を必ず優先する。
pub fn apply_joins(
    src: &dyn Sources,
    base_key: &str,
    base_table: &str,
    columns: Vec<String>,
    rows: Vec<Row>,
    defs: &[Value],
) -> (Vec<String>, Vec<Row>, Vec<Value>) {
    let (mut columns, mut rows, mut infos) = (columns, rows, Vec::new());
    for d in defs {
        let (c, r, i) = apply_one(src, d, base_key, base_table, columns, rows);
        columns = c;
        rows = r;
        infos.push(Value::Object(i));
    }
    (columns, rows, infos)
}

/// 列名を一意にする（最初に出てきた位置を残す）。
pub fn unique_columns(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in names {
        if !out.contains(n) {
            out.push(n.clone());
        }
    }
    out
}

fn int_of(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        _ => 0,
    }
}

/// 全部の結合をまとめた1件の診断。
pub fn summarize(infos: &[Value]) -> Value {
    let strs = |i: &Value, k: &str| -> Vec<String> {
        i.get(k).and_then(Value::as_array).map(|a| a.iter().map(py_str).collect()).unwrap_or_default()
    };
    let names = unique_columns(&infos.iter().flat_map(|i| strs(i, "addedColumnNames")).collect::<Vec<_>>());
    let applied: Vec<&Value> = infos.iter().filter(|i| i["applied"] == json!(true)).collect();
    let failed: Vec<&Value> = infos.iter().filter(|i| i["applied"] != json!(true) || truthy(&i["reason"])).collect();
    let sum = |k: &str| applied.iter().map(|i| int_of(i.get(k))).sum::<i64>();
    let (dropped, added) = (sum("droppedRows"), sum("addedRows"));
    let kinds = unique_columns(
        &applied
            .iter()
            .filter(|i| truthy(&i["kind"]) && i["kind"] != json!(KIND_DEFAULT))
            .map(|i| py_str(&i["kindLabel"]))
            .collect::<Vec<_>>(),
    );
    let notes: Vec<String> = applied.iter().filter(|i| truthy(&i["note"])).map(|i| py_str(&i["note"])).collect();
    let reasons: Vec<String> = failed
        .iter()
        .filter(|i| truthy(&i["reason"]))
        .map(|i| format!("{}: {}", py_str_or_none_empty(&i["name"]), py_str(&i["reason"])))
        .collect();
    json!({
        "applied": !applied.is_empty(), "count": infos.len(), "matched": sum("matched"), "ambiguous": sum("ambiguous"),
        "addedColumns": names.len(), "addedColumnNames": names,
        "table": applied.first().map(|i| i["table"].clone()).unwrap_or(json!("")),
        "names": applied.iter().map(|i| i["name"].clone()).collect::<Vec<_>>(),
        "kinds": kinds, "droppedRows": dropped, "addedRows": added, "rowsChanged": dropped != 0 || added != 0,
        "rowsAfter": applied.last().map(|i| i["rowsAfter"].clone()).unwrap_or(json!(0)),
        "note": notes.join("／"), "reason": reasons.join("／"), "failed": failed.len(),
        "failedNames": failed.iter().map(|i| i["name"].clone()).collect::<Vec<_>>(),
        "failedReasons": failed.iter().map(|i| json!(py_str_or_empty(&i["reason"]))).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::unique_columns;

    /// 列名の重複は1つへ畳み、並びは最初の出現順（画面は列を名前で引くので、同じ名前を2つ返さない・§9.113）。
    #[test]
    fn unique_columns_drops_duplicates_keeping_order() {
        let v = |xs: &[&str]| xs.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(unique_columns(&v(&["a", "b", "a", "c", "b"])), v(&["a", "b", "c"]));
        assert_eq!(unique_columns(&v(&[])), v(&[]));
    }
}
