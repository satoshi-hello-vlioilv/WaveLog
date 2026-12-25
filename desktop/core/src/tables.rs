//! 一覧の「表の名前」と「列の名前」を読む2つの GET（`backend/routes/tables.py` の `api_tables`・`api_table_columns`・§9.654）。
//!
//! 読むのは**写し**（共有は直接読まない・約束の R8）。置き場の答えは [`crate::datasource`]（`DBS`）・
//! [`crate::mirror`]（台帳）の1箇所を呼ぶだけで、ここへ書き写さない。開くのは読み取り専用の1接続で、
//! 書き手は持たない（写しを作るのは Python の写す係のまま）。
//!
//! Python と変わる所（**分からないことは分からないと書く**）:
//!   - 失敗の記録（`app_logger().exception`）は Rust には無い。理由は答えの本文にだけ出る
//!   - Windows のネットワークエラー番号（WinError 59 等）の手がかりの文は付けない（`FileNotFoundError` の文だけ付ける）
//!   - 列名の60秒キャッシュは持たない（毎回開いて読む＝古い列名を返さない側）
//!   - `DATETIME` と宣言された列の見本は、Python は `datetime` に直して `str()` するが、Rust は保存されている字のまま

use crate::{datasource, env, master, mirror, paths, pyish, query, textnorm, Ask, Reply};
use rusqlite::{types::ValueRef, Connection};
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use unicode_normalization::UnicodeNormalization;

/// 設備ごとのファイルの型の中の、設備名の入る所。
pub const EQUIPMENT_TOKEN: &str = "{設備}";
/// フォルダの一覧を使い回す秒数（予定の1行ごとに共有のフォルダを見に行かない）。
const PATTERN_LIST_TTL: Duration = Duration::from_secs(30);

// ---------------------------------------------------------------- 失敗
/// ルートが返す失敗。`status` は `/api/tables` の状態コード（写し待ちは 503）。`/api/table-columns` はいつも 500。
#[derive(Debug, Clone, PartialEq)]
pub struct Fail {
    pub status: u16,
    pub copying: bool,
    pub msg: String,
    pub hint: String,
}

pub const HINT_NOT_FOUND: &str = "マスタ管理 > パス設定 で指定したファイルが見つかりません。パスを確認し、サーバーを再起動してください。";

impl Fail {
    pub(crate) fn other(msg: impl Into<String>) -> Fail {
        Fail { status: 500, copying: false, msg: msg.into(), hint: String::new() }
    }
    fn not_found(msg: impl Into<String>) -> Fail {
        Fail { status: 500, copying: false, msg: msg.into(), hint: HINT_NOT_FOUND.into() }
    }
    fn copying(msg: impl Into<String>) -> Fail {
        Fail { status: 503, copying: true, msg: msg.into(), hint: String::new() }
    }
}

impl From<rusqlite::Error> for Fail {
    fn from(e: rusqlite::Error) -> Fail {
        Fail::other(e.to_string())
    }
}

// ---------------------------------------------------------------- 読む場所（`cfg()`・`cfg_for()`）
/// 1つのデータソースの読む場所。
#[derive(Debug, Clone, PartialEq)]
pub struct Cf {
    pub path: PathBuf,
    pub preferred: String,
}

fn invalid_key(d: &datasource::Dbs, k: &str) -> Fail {
    let names: Vec<&str> = d.entries.iter().map(|(n, _)| n.as_str()).collect();
    Fail::other(format!(
        "データベース指定が不正です（指定: {} / 選べるのは: {}）。マスタ管理 > データソースの「キー」と合っているか確認してください。",
        if k.is_empty() { "(空欄)" } else { k },
        names.join("、")
    ))
}

/// 実際に読む場所＝その元ファイルから作った写し。**写して読むのを切った端末は元**、まだ写しが無ければ「写し待ち」（共有は直接読まない）。
fn read_path(key: &str, remote: &Path) -> Result<PathBuf, Fail> {
    let Some(root) = env::root() else {
        return Err(Fail {
            status: 503, copying: false, msg: "アプリの置き場が決まっていません。".into(), hint: String::new()
        });
    };
    let live = master::path_config(root, &paths::std_env);
    if !mirror::enabled_of(master::path_config_value(&live, "db_mirror_enabled").as_deref()) {
        return Ok(remote.to_path_buf());
    }
    let cache = mirror::cache_dir(&paths::work_dir(root, &paths::std_env));
    mirror::copied(&cache, key, &remote.to_string_lossy())
        .ok_or_else(|| Fail::copying(mirror::not_ready_text(&mirror::reason_of(&cache, key))))
}

fn entry_text(e: &Value, k: &str) -> String {
    e.get(k).map(pyish::py_str_or_empty).unwrap_or_default()
}

/// `cfg(k)`: そのデータソースの設定。読む場所は写し（あれば）。
pub fn cfg(k: &str) -> Result<Cf, Fail> {
    let Some(d) = datasource::dbs() else {
        return Err(Fail {
            status: 503, copying: false, msg: "アプリの置き場が決まっていません。".into(), hint: String::new()
        });
    };
    let Some(e) = d.entry(k) else {
        return Err(invalid_key(d, k));
    };
    let (path, preferred) = (entry_text(e, "path"), entry_text(e, "preferred"));
    if entry_text(e, "role") != "readonly" {
        return Ok(Cf { path: PathBuf::from(path), preferred });
    }
    let pattern = entry_text(e, "pattern");
    if !pattern.is_empty() {
        let label = Some(entry_text(e, "label")).filter(|l| !l.is_empty()).unwrap_or_else(|| k.to_string());
        return Err(Fail::other(format!(
            "データソース「{label}」は設備ごとのファイルです（フォルダ「{path}」・型「{pattern}」）。一覧としては開けません（完了突合の相手として使います）。"
        )));
    }
    Ok(Cf { path: read_path(k, Path::new(&path))?, preferred })
}

// ---------------------------------------------------------------- 設備ごとのファイル（§9.595）
/// 型を頭と尻に割る（正規化して大文字小文字を同じにする）。
fn pattern_parts(pattern: &str) -> (String, String) {
    let (head, tail) = pattern.split_once(EQUIPMENT_TOKEN).unwrap_or((pattern, ""));
    let fold = |s: &str| caseless::default_case_fold_str(&s.nfkc().collect::<String>());
    (fold(head), fold(tail))
}

/// ファイル名が型に合えば、その設備名の部分（元の綴り）。合わなければ空。
pub fn equipment_of_file(pattern: &str, name: &str) -> String {
    let (head, tail) = pattern_parts(pattern);
    let n: String = name.nfkc().collect();
    let low = caseless::default_case_fold_str(&n);
    let (hl, tl, ll) = (head.chars().count(), tail.chars().count(), low.chars().count());
    if !(low.starts_with(&head) && low.ends_with(&tail)) || ll <= hl + tl {
        return String::new();
    }
    let nl = n.chars().count();
    // Python は「畳んだ頭・尻の長さ」で、畳む前の字を切る（字数が変わる字では食い違うが、同じ答えにそろえる）
    let mid: String = n.chars().skip(hl).take(nl.saturating_sub(hl + tl)).collect();
    pyish::py_strip(&mid).to_string()
}

/// フォルダの中の、型に合うファイル（`(正規化した設備名, 設備名, パス)`・見つけた順）。**ファイル名だけを見る**。
pub fn scan_pattern_folder(folder: &Path, pattern: &str) -> Vec<PatternEntry> {
    let mut out: Vec<PatternEntry> = vec![];
    let Ok(rd) = std::fs::read_dir(folder) else {
        return out;
    };
    for f in rd.flatten() {
        let p = f.path();
        if !std::fs::metadata(&p).map(|m| m.is_file()).unwrap_or(false) {
            continue;
        }
        let equip = equipment_of_file(pattern, &f.file_name().to_string_lossy());
        if equip.is_empty() {
            continue;
        }
        let key = textnorm::normalize_equipment_name(&Value::String(equip.clone()));
        if !out.iter().any(|(k, _, _)| *k == key) {
            out.push((key, equip, p));
        }
    }
    out
}

/// 設備ごとのファイルの1件: (正規化した設備名, 設備名, パス)。
pub type PatternEntry = (String, String, PathBuf);
type PatternList = Vec<PatternEntry>;
type PatternCache = Mutex<HashMap<String, (String, Instant, PatternList)>>;
static PATTERN_CACHE: OnceLock<PatternCache> = OnceLock::new();

/// 型を持つデータソースの、フォルダにある設備ごとのファイル。30秒だけ使い回す。
pub fn pattern_files(key: &str, folder: &str, pattern: &str) -> PatternList {
    let cache = PATTERN_CACHE.get_or_init(Default::default);
    if let Some((f, at, v)) = cache.lock().ok().and_then(|g| g.get(key).cloned()) {
        if f == folder && at.elapsed() < PATTERN_LIST_TTL {
            return v;
        }
    }
    let out = scan_pattern_folder(Path::new(folder), pattern);
    if let Ok(mut g) = cache.lock() {
        g.insert(key.to_string(), (folder.to_string(), Instant::now(), out.clone()));
    }
    out
}

/// 設備ごとのファイルの選び方で、その設備のファイルが無かったとき（`NoEquipmentFile`）と、それ以外の失敗の見分け。
#[derive(Debug)]
pub enum ForKey {
    NoFile(String),
    Fail(Fail),
}

/// `cfg_for(k, equipment)` の本体: 設備のファイルを選び、その写しを指す。写しの場所の引き方（`read`）は呼び手が渡す。
pub fn pattern_pick(
    k: &str,
    equipment: &str,
    folder: &str,
    pattern: &str,
    files: &PatternList,
    preferred: &str,
    read: &dyn Fn(&str, &Path) -> Result<PathBuf, Fail>,
) -> Result<Cf, ForKey> {
    let want = textnorm::normalize_equipment_name(&Value::String(equipment.to_string()));
    let Some((_, equip, remote)) = files.iter().find(|(n, _, _)| *n == want) else {
        let shown = if equipment.is_empty() { "（設備なし）" } else { equipment };
        let found: Vec<&str> = files.iter().map(|(_, e, _)| e.as_str()).collect();
        return Err(ForKey::NoFile(format!(
            "「{folder}」に{}がありません（見つかった設備: {}）。",
            pattern.replace(EQUIPMENT_TOKEN, shown),
            if found.is_empty() { "なし".to_string() } else { found.join("、") }
        )));
    };
    let mkey = format!("{k}@{}", textnorm::normalize_equipment_name(&Value::String(equip.clone())));
    Ok(Cf { path: read(&mkey, remote).map_err(ForKey::Fail)?, preferred: preferred.to_string() })
}

fn cfg_for(k: &str, equipment: &str, folder: &str, pattern: &str, files: &PatternList, preferred: &str) -> Result<Cf, Fail> {
    pattern_pick(k, equipment, folder, pattern, files, preferred, &read_path).map_err(|e| match e {
        ForKey::NoFile(msg) => Fail::other(msg),
        ForKey::Fail(f) => f,
    })
}

/// `cfg_for(k, equipment)`（Python の `cfg_for`）: 型が無ければ `cfg(k)`、あればこの設備のファイルの写し。
pub fn cfg_for_key(k: &str, equipment: &str) -> Result<Cf, ForKey> {
    let Some(e) = datasource::dbs().and_then(|d| d.entry(k)) else {
        return cfg(k).map_err(ForKey::Fail);
    };
    let pattern = entry_text(e, "pattern");
    if pattern.is_empty() {
        return cfg(k).map_err(ForKey::Fail);
    }
    let (folder, preferred) = (entry_text(e, "path"), entry_text(e, "preferred"));
    let files = pattern_files(k, &folder, &pattern);
    pattern_pick(k, equipment, &folder, &pattern, &files, &preferred, &read_path)
}

/// 型を持つデータソースか（Python の `source_pattern(key)` が真か）。
pub fn is_pattern(k: &str) -> bool {
    datasource::dbs().and_then(|d| d.entry(k)).is_some_and(|e| !entry_text(e, "pattern").is_empty())
}

// ---------------------------------------------------------------- 開く・読む
fn tail_unknown(found: Option<bool>) -> &'static str {
    match found {
        None => "共有フォルダの応答を確認できませんでした。ネットワーク共有への接続を確認してください。",
        _ => "ファイルはありますが開けませんでした。読み取り権限と、他プロセスによる排他を確認してください。",
    }
}

/// 読み取り専用で開く。**開く前に存在を確かめない**（失敗したときだけ理由を切り分ける）。
pub fn open_ro(path: &Path) -> Result<Connection, Fail> {
    match master::open(path) {
        Ok(c) => Ok(c),
        Err(e) => {
            let found = path.try_exists().ok();
            if found == Some(false) {
                return Err(Fail::not_found(format!("データベースが見つかりません: {}", path.display())));
            }
            Err(Fail::other(format!("データベースを開けませんでした: {}\nSQLiteからの応答: {e}\n{}", path.display(), tail_unknown(found))))
        }
    }
}

/// 表の名前（大文字小文字を同じに見て並べる）。
pub fn table_names(c: &Connection) -> Result<Vec<String>, Fail> {
    let mut st = c.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")?;
    let set: BTreeSet<String> = st
        .query_map([], |r| r.get::<_, Option<String>>(0))?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect();
    let mut v: Vec<String> = set.into_iter().collect();
    v.sort_by_key(|s| caseless::default_case_fold_str(s));
    Ok(v)
}

/// 既定の表（無ければ先頭の表）の列名と、先頭1件の値（字・空は空文字）。表が1つも無ければ空。
pub fn sample_columns(cf: &Cf, limit: usize) -> Result<Vec<(String, String)>, Fail> {
    let c = open_ro(&cf.path)?;
    let names = table_names(&c)?;
    let Some(table) = names.iter().find(|n| **n == cf.preferred).or(names.first()) else { return Ok(Vec::new()) };
    let (heads, rows) = head_rows(&c, table, 1)?;
    let value = |i: usize| rows.first().map_or_else(String::new, |r| pyish::py_str_or_none_empty(&r[i]));
    Ok(heads.into_iter().take(limit).enumerate().map(|(i, n)| (n, value(i))).collect())
}

pub(crate) fn qi(s: &str) -> String {
    format!("[{}]", s.replace(']', "]]"))
}

/// 表の列名（`SELECT *` の並び）。
pub fn column_names(c: &Connection, t: &str) -> Result<Vec<String>, Fail> {
    Ok(head_rows(c, t, 0)?.0)
}

/// `SELECT * FROM 表 LIMIT n` の列名と先頭の行。
fn head_rows(c: &Connection, t: &str, n: usize) -> Result<(Vec<String>, Vec<Vec<Value>>), Fail> {
    let mut st = c.prepare(&format!("SELECT * FROM {} LIMIT {n}", qi(t)))?;
    let names: Vec<String> = st.column_names().map(str::to_string).collect();
    let k = names.len();
    let rows = st
        .query_map([], |r| {
            (0..k)
                .map(|i| {
                    Ok(match r.get_ref(i)? {
                        ValueRef::Null => Value::Null,
                        ValueRef::Integer(x) => json!(x),
                        ValueRef::Real(x) => json!(x),
                        ValueRef::Text(t) => Value::String(String::from_utf8_lossy(t).into_owned()),
                        ValueRef::Blob(b) => Value::String(format!("b'{}'", String::from_utf8_lossy(b))),
                    })
                })
                .collect::<Result<Vec<_>, _>>()
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok((names, rows))
}

/// 名前のゆれを吸収する比べ方（`source_capability.norm_name`: NFKC → 前後の空白 → 小文字）。
pub fn norm_name(s: &str) -> String {
    let n: String = s.nfkc().collect();
    pyish::py_strip(&n).to_lowercase()
}

// ---------------------------------------------------------------- `/api/tables`
/// `/api/tables` の答え。
pub fn tables_doc(k: &str, cf: Result<Cf, Fail>) -> (u16, Value) {
    let run = || -> Result<Value, Fail> {
        let cf = cf.clone()?;
        let c = open_ro(&cf.path)?;
        let mut a = table_names(&c)?;
        if a.contains(&cf.preferred) {
            a.retain(|x| *x != cf.preferred);
            a.insert(0, cf.preferred.clone());
        }
        Ok(json!({"tables": a}))
    };
    match run() {
        Ok(v) => (200, v),
        Err(f) => {
            let mut m = Map::new();
            m.insert("error".into(), json!(f.msg));
            m.insert("db".into(), json!(k));
            m.insert("hint".into(), json!(f.hint));
            if f.copying {
                m.insert("kind".into(), json!("copying"));
            }
            (f.status, Value::Object(m))
        }
    }
}

pub fn tables_get(ask: &Ask) -> Reply {
    let k = query::get(ask.query, "db").unwrap_or_default();
    let (s, v) = tables_doc(&k, cfg(&k));
    Reply::json(s, &v)
}

// ---------------------------------------------------------------- `/api/table-columns`
/// 設備ごとのファイルの下見の材料（型のあるデータソースのときだけ）。
pub struct PatternView {
    /// 設備名（並べ替え済み）
    pub files: Vec<String>,
    /// 1つも無いときの文
    pub none_text: String,
}

/// `/api/table-columns` の答え。`resolve(設備名)` がその設備の読む場所を返す（型が無ければ設備名は空）。
pub fn columns_doc(
    t: &str,
    equipment: &str,
    samples: bool,
    pat: Option<&PatternView>,
    resolve: &dyn Fn(&str) -> Result<Cf, Fail>,
    db: &str,
) -> (u16, Value) {
    let fail = |f: Fail| (500, json!({"error": f.msg, "hint": f.hint}));
    let (mut files, mut equip) = (vec![], String::new());
    if let Some(p) = pat {
        if p.files.is_empty() {
            return (400, json!({"error": p.none_text, "tables": [], "files": []}));
        }
        files = p.files.clone();
        equip = if equipment.is_empty() { files[0].clone() } else { equipment.to_string() };
    }
    let run = || -> Result<(u16, Value), Fail> {
        let cf = resolve(&equip)?;
        let c = open_ro(&cf.path)?;
        let names = table_names(&c)?;
        let mut t = t.to_string();
        if t.is_empty() {
            t = if names.contains(&cf.preferred) { cf.preferred.clone() } else { names.first().cloned().unwrap_or_default() };
        }
        if t.is_empty() || !names.contains(&t) {
            return Ok((
                400,
                json!({"error": format!("表「{}」がありません。", if t.is_empty() { "(未指定)" } else { &t }), "tables": names}),
            ));
        }
        let (cols, rows) = head_rows(&c, &t, if samples { 20 } else { 1 })?;
        let mut normalized = Map::new();
        for n in &cols {
            normalized.insert(n.clone(), json!(norm_name(n)));
        }
        let mut sample = Map::new();
        if samples {
            for (i, n) in cols.iter().enumerate() {
                let mut vals: Vec<String> = vec![];
                for r in &rows {
                    let v = match r.get(i) {
                        None | Some(Value::Null) => String::new(),
                        Some(x) => pyish::py_strip(&pyish::py_str(x)).to_string(),
                    };
                    if !v.is_empty() && !vals.contains(&v) {
                        vals.push(v);
                    }
                    if vals.len() >= 3 {
                        break;
                    }
                }
                sample.insert(n.clone(), json!(vals));
            }
        }
        Ok((
            200,
            json!({"ok": true, "db": db, "table": t, "tables": names, "columns": cols, "normalized": normalized, "samples": sample, "files": files, "equipment": equip}),
        ))
    };
    run().unwrap_or_else(fail)
}

pub fn columns_get(ask: &Ask) -> Reply {
    let k = query::get(ask.query, "db").unwrap_or_default();
    let t = query::get(ask.query, "table").unwrap_or_default();
    let samples = query::get(ask.query, "samples").as_deref() == Some("1");
    let equipment = query::get(ask.query, "equipment").unwrap_or_default();
    let d = datasource::dbs();
    let entry = d.and_then(|d| d.entry(&k));
    let pattern = entry.map(|e| entry_text(e, "pattern")).unwrap_or_default();
    let (s, v) = if pattern.is_empty() {
        columns_doc(&t, "", samples, None, &|_| cfg(&k), &k)
    } else {
        let e = entry.expect("型があるのは在るデータソース");
        let (folder, preferred) = (entry_text(e, "path"), entry_text(e, "preferred"));
        let list = pattern_files(&k, &folder, &pattern);
        let mut files: Vec<String> = list.iter().map(|(_, e, _)| e.clone()).collect();
        files.sort();
        let view = PatternView {
            files, none_text: format!("フォルダ「{folder}」に、型「{pattern}」に合うファイルがありません。")
        };
        columns_doc(&t, &equipment, samples, Some(&view), &|eq| cfg_for(&k, eq, &folder, &pattern, &list, &preferred), &k)
    };
    Reply::json(s, &v)
}
