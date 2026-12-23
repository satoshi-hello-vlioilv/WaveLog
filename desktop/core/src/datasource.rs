//! データソース（`DBS`）を**読む**側（P3 手順 B の4a・§9.653）。`backend/db_access.py` の `data_source_rows`・`_source_path`・`_dbs_entry` の写し。
//!
//! 書き手（種を入れる・マスタ管理の保存）は Python のまま。ここは `データソースマスタ` の行を読み、各行が「今どこを読むか」を決めるだけ。
//! **起動時に1回だけ作る**（Python の `DBS` と同じ・再起動待ちの決まり）。旧 `config/local.json` からの移行（一度きりの書込）は Python の
//! `bootstrap()` が済ませるので、ここは読まない。

use crate::{master, paths, pyish};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

pub const TABLE: &str = "データソースマスタ";
pub const PURPOSE_WORK: &str = "仕掛";
pub const PURPOSE_QUALITY: &str = "品質";
pub const PURPOSE_ACTUAL: &str = "実績";
pub const PURPOSE_SCHEDULE: &str = "スケジュール";
const PURPOSES: [&str; 5] = [PURPOSE_WORK, PURPOSE_QUALITY, PURPOSE_ACTUAL, PURPOSE_SCHEDULE, ""];
pub const EQUIPMENT_TOKEN: &str = "{設備}";
const FILE_PATTERN_MAX: usize = 80;
/// 仕掛の共有フォルダ（相対パスの共有パスの基点）。
pub const SIKA_DIR: &str = r"\\Nlmsrvngy03\Read\【New】仕掛\台帳";

/// 相対の共有パスの基準。**デモ中はデモの置き場の中**（本物の共有へ向かう既定を塞ぐ・§9.737）。
pub fn sika_dir() -> PathBuf {
    if paths::demo_active() {
        paths::demo_root().join("source")
    } else {
        PathBuf::from(SIKA_DIR)
    }
}

/// 読み方。`""` は全体設定に従う。
pub const MODE_AUTO: &str = "";
pub const MODE_SHARE: &str = "share";
pub const MODE_RNE: &str = "rne";
pub const MODE_DIRECT: &str = "direct";

#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub id: Value,
    pub key: String,
    pub label: String,
    pub rne: String,
    pub table: String,
    pub output: String,
    pub share: String,
    pub preferred: String,
    pub order: i64,
    pub active: bool,
    pub purpose: String,
    pub mode: String,
    pub listed: bool,
    pub match_keys: String,
    pub file_pattern: String,
}

impl Source {
    pub fn to_json(&self) -> Value {
        json!({"id": self.id, "key": self.key, "label": self.label, "rne": self.rne, "table": self.table, "output": self.output,
               "share": self.share, "preferred": self.preferred, "order": self.order, "active": self.active, "purpose": self.purpose,
               "mode": self.mode, "listed": self.listed, "matchKeys": self.match_keys, "filePattern": self.file_pattern})
    }
}

/// `normalize_purpose`: 旧い呼び名を今の呼び名へ。知らない値は「その他」。
pub fn normalize_purpose(raw: &str) -> String {
    let v = pyish::py_strip(raw);
    let v = if v == "作業" { PURPOSE_WORK } else { v };
    if PURPOSES.contains(&v) {
        v.to_string()
    } else {
        String::new()
    }
}

/// `_read_mode_value`: 知らない値は全体設定に従う。
pub fn read_mode_value(raw: &str) -> &'static str {
    match pyish::py_strip(raw).to_lowercase().as_str() {
        "share" => MODE_SHARE,
        "rne" => MODE_RNE,
        _ => MODE_AUTO,
    }
}

/// `normalize_file_pattern`: `{設備}` がちょうど1つ・区切りなし・DB の拡張子のものだけ型と認める。
pub fn normalize_file_pattern(raw: &str) -> String {
    let v: String = pyish::py_strip(raw).replace('｛', "{").replace('｝', "}").chars().take(FILE_PATTERN_MAX).collect();
    if v.matches(EQUIPMENT_TOKEN).count() != 1 || v.contains('/') || v.contains('\\') {
        return String::new();
    }
    let low = v.to_lowercase();
    if !paths::DB_FILE_SUFFIXES.iter().any(|s| low.ends_with(s)) {
        return String::new();
    }
    v
}

fn text(v: &Value) -> String {
    pyish::py_strip(&pyish::py_str_or_empty(v)).to_string()
}

/// `int(値 or 0)`。読めなければ Err（Python は例外→マスタを読めなかった扱い）。
fn int_of(v: &Value) -> Result<i64, ()> {
    match v {
        Value::Null => Ok(0),
        Value::Number(n) => Ok(n.as_i64().unwrap_or_else(|| n.as_f64().map_or(0, |f| f.trunc() as i64))),
        Value::String(s) if s.is_empty() => Ok(0),
        Value::String(s) => pyish::py_int_str(s).ok_or(()),
        _ => Err(()),
    }
}

/// `data_source_rows`: 表が無ければ空。同じキーの2行目は捨てる。`include_disabled` でなければ無効の行も捨てる。
pub fn data_source_rows(c: &Connection, include_disabled: bool) -> rusqlite::Result<Vec<Source>> {
    if !master::has_table(c, TABLE)? {
        return Ok(vec![]);
    }
    let have = master::columns(c, TABLE)?;
    let col = |name: &str, none: &str| if have.iter().any(|h| h == name) { format!("[{name}]") } else { none.to_string() };
    let sql = format!(
        "SELECT [ソースID],[キー],[表示名],[RNEファイル],[抽出テーブル],[出力ファイル],[共有パス],[既定テーブル],[表示順],[有効],{},{},{},{},{} \
         FROM [データソースマスタ] ORDER BY [表示順],[キー]",
        col("役割", "''"),
        col("読み方", "''"),
        col("一覧表示", "NULL"),
        col("突合キー", "''"),
        col("ファイル名の型", "''")
    );
    let mut st = c.prepare(&sql)?;
    let mut rows = st.query([])?;
    let mut out: Vec<Source> = vec![];
    while let Some(r) = rows.next()? {
        let v: Vec<Value> = (0..15).map(|i| r.get_ref(i).map(master::cell_value)).collect::<rusqlite::Result<_>>()?;
        let active = v[9].is_null() || pyish::truthy(&v[9]);
        let key = text(&v[1]);
        if key.is_empty() || (!active && !include_disabled) || out.iter().any(|s| s.key == key) {
            continue;
        }
        let Ok(order) = int_of(&v[8]) else {
            return Err(rusqlite::Error::InvalidQuery);
        };
        let purpose = normalize_purpose(&pyish::py_str_or_empty(&v[10]));
        let label = text(&v[2]);
        out.push(Source {
            id: v[0].clone(),
            label: if label.is_empty() { key.clone() } else { label },
            key,
            rne: text(&v[3]),
            table: Some(text(&v[4])).filter(|t| !t.is_empty()).unwrap_or_else(|| "仕掛".into()),
            output: text(&v[5]),
            share: text(&v[6]),
            preferred: text(&v[7]),
            order,
            active,
            mode: read_mode_value(&pyish::py_str_or_empty(&v[11])).to_string(),
            listed: (v[12].is_null() || pyish::truthy(&v[12])) || purpose == PURPOSE_WORK,
            purpose,
            match_keys: text(&v[13]),
            file_pattern: normalize_file_pattern(&pyish::py_str_or_empty(&v[14])),
        });
    }
    Ok(out)
}

/// 起動時の設定（読み方の全体設定・置き場）。`_source_path` が使う。
pub struct Ctx<'a> {
    pub db_dir: &'a Path,
    pub sika_dir: &'a Path,
    /// `sikalot_source` が `local`（RNE の出力を読む）か
    pub sikalot_local: bool,
}

/// 読み先の個別の上書きの鍵（パス設定マスタの `<キー>_path`）。
pub fn override_key(key: &str) -> String {
    format!("{}_path", key.to_lowercase())
}

fn override_of(key: &str, cfg: &Map<String, Value>) -> String {
    cfg.get(&override_key(key)).map(|v| pyish::py_strip(&pyish::py_str_or_empty(v)).to_string()).unwrap_or_default()
}

/// `source_read_mode`。
pub fn source_read_mode(s: &Source, cfg: &Map<String, Value>, ctx: &Ctx) -> &'static str {
    if !override_of(&s.key, cfg).is_empty() {
        return MODE_DIRECT;
    }
    match read_mode_value(&s.mode) {
        MODE_AUTO => {
            if ctx.sikalot_local {
                MODE_RNE
            } else {
                MODE_SHARE
            }
        }
        m => m,
    }
}

fn under(base: &Path, raw: &str) -> PathBuf {
    let p = paths::normal(raw);
    if p.is_absolute() {
        p
    } else {
        paths::normal(&paths::join(base, &p.to_string_lossy()).to_string_lossy())
    }
}

/// `_source_path`: 今どこを読むか。優先順位は ①個別上書き ②行の読み方 ③全体設定 ④空欄ならもう片方。
pub fn source_path(s: &Source, cfg: &Map<String, Value>, ctx: &Ctx) -> PathBuf {
    let ov = override_of(&s.key, cfg);
    if !ov.is_empty() {
        return paths::normal(&ov);
    }
    let mode = source_read_mode(s, cfg, ctx);
    if mode == MODE_RNE && !s.output.is_empty() {
        return under(ctx.db_dir, &s.output);
    }
    if mode == MODE_SHARE && !s.share.is_empty() {
        return under(ctx.sika_dir, &s.share);
    }
    if !s.share.is_empty() {
        return under(ctx.sika_dir, &s.share);
    }
    if !s.output.is_empty() {
        return under(ctx.db_dir, &s.output);
    }
    paths::normal(&paths::join(ctx.db_dir, &format!("{}.sqlite3", s.key.to_lowercase())).to_string_lossy())
}

/// `DBS` の1件。
pub fn dbs_entry(s: &Source, cfg: &Map<String, Value>, ctx: &Ctx) -> Value {
    json!({"path": source_path(s, cfg, ctx).to_string_lossy(), "label": s.label, "role": "readonly",
           "preferred": Some(s.preferred.as_str()).filter(|p| !p.is_empty()).unwrap_or(if s.table.is_empty() { "仕掛" } else { s.table.as_str() }),
           "purpose": s.purpose, "listed": s.listed, "pattern": s.file_pattern})
}

/// 既定の2件（マスタを読めない・空のときの保険）。
pub fn default_sources() -> Vec<Source> {
    let mk = |key: &str, label: &str, rne: &str, output: &str, share: &str, order: i64, purpose: &str| Source {
        id: Value::Null,
        key: key.into(),
        label: label.into(),
        rne: rne.into(),
        table: "仕掛".into(),
        output: output.into(),
        share: share.into(),
        preferred: "仕掛".into(),
        order,
        active: true,
        purpose: purpose.into(),
        mode: String::new(),
        listed: true,
        match_keys: String::new(),
        file_pattern: String::new(),
    };
    vec![
        mk("SIKALOTNOW", "仕掛（現在）", "SIKALOTNOW.RNE", "sikalotnow.sqlite3", "SIKALOTNOW.sqlite3", 10, PURPOSE_WORK),
        mk("SIKALOTDEF", "品質データ", "SIKALOTDEF.RNE", "sikalotdef.sqlite3", "SIKALOTDEF.sqlite3", 20, PURPOSE_QUALITY),
    ]
}

/// 起動時にできる表。
pub struct Dbs {
    pub sources: Vec<Source>,
    /// 並びはマスタの並び→最後に `MASTER`
    pub entries: Vec<(String, Value)>,
    pub cfg: Map<String, Value>,
    pub sikalot_local: bool,
    pub master_path: PathBuf,
}

impl Dbs {
    pub fn entry(&self, key: &str) -> Option<&Value> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    /// その役割を担うデータソースのキー（無ければ None・複数なら先頭）。
    pub fn purpose_key(&self, purpose: &str) -> Option<&str> {
        self.sources.iter().find(|s| s.purpose == purpose).map(|s| s.key.as_str())
    }
}

/// `DBS` を作る。`cfg` はパス設定マスタ（`_PATH_CONFIG`）。
pub fn build(root: &Path, env: paths::Env) -> Dbs {
    let master_path = master::local_path_of(root, env, &paths::master_db_file(root, env));
    let cfg = master::path_config_at(&master_path);
    let sikalot_local = cfg.get("sikalot_source").and_then(Value::as_str) == Some("local");
    let sources = master::open(&master_path)
        .ok()
        .filter(|_| master_path.exists())
        .and_then(|c| data_source_rows(&c, false).ok())
        .filter(|rows| !rows.is_empty())
        .unwrap_or_else(default_sources);
    let (db_dir, sika) = (paths::db_dir(root, env), sika_dir());
    let ctx = Ctx { db_dir: &db_dir, sika_dir: &sika, sikalot_local };
    let mut entries: Vec<(String, Value)> = vec![];
    for s in &sources {
        let e = dbs_entry(s, &cfg, &ctx);
        match entries.iter_mut().find(|(k, _)| *k == s.key) {
            Some(slot) => slot.1 = e, // Python の辞書と同じ: 同じ鍵は後が前を置き換える（並びは最初の位置）
            None => entries.push((s.key.clone(), e)),
        }
    }
    let m = json!({"path": master_path.to_string_lossy(), "label": "マスタ一覧", "role": "master", "purpose": "", "listed": true, "preferred": "オペレータマスタ", "pattern": ""});
    match entries.iter_mut().find(|(k, _)| k == "MASTER") {
        Some(slot) => slot.1 = m,
        None => entries.push(("MASTER".into(), m)),
    }
    Dbs { sources, entries, cfg, sikalot_local, master_path }
}

// ---------------------------------------------------------------- 起動時に1回だけ作る表と、ルート
static DBS: std::sync::OnceLock<Dbs> = std::sync::OnceLock::new();

/// このプロセスの `DBS`（最初に聞かれたときに1回だけ作る）。アプリの根が決まっていなければ None。
pub fn dbs() -> Option<&'static Dbs> {
    let root = crate::env::root()?;
    Some(DBS.get_or_init(|| build(root, &paths::std_env)))
}

/// 一覧に出すデータソース（`listed` でないものは左メニューへ載せない）。
pub fn catalog_doc(d: &Dbs, restart_pending: Vec<Value>) -> Value {
    let databases: Vec<Value> = d
        .entries
        .iter()
        .filter(|(_, v)| v.get("listed").and_then(Value::as_bool).unwrap_or(true))
        .map(|(k, v)| {
            let path = v["path"].as_str().unwrap_or("");
            json!({"key": k, "label": v["label"], "file_name": Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                   "role": v["role"], "purpose": v["purpose"]})
        })
        .collect();
    let key = |p: &str| d.purpose_key(p).map_or(Value::Null, |k| json!(k));
    json!({"databases": databases, "workKey": key(PURPOSE_WORK), "qualityKey": key(PURPOSE_QUALITY), "scheduleKey": key(PURPOSE_SCHEDULE),
           "restartPending": restart_pending})
}

/// マスタに保存済みだが、このプロセスにはまだ効いていない変更（`_restart_pending`）。**読むだけ・失敗しても空**。
/// 種別: `label`＝名称だけ／`path`＝読み込み先／`new`＝まだ読んでいない／`gone`＝無効にした。
pub fn restart_pending(d: &Dbs) -> Vec<Value> {
    let read = || -> rusqlite::Result<Vec<Value>> {
        let c = master::open(&d.master_path)?;
        let rows = data_source_rows(&c, true)?;
        let saved = master::path_config_rows(&c)?;
        let root = crate::env::root().unwrap_or(Path::new("."));
        let (db_dir, sika) = (paths::db_dir(root, &paths::std_env), sika_dir());
        let ctx = Ctx { db_dir: &db_dir, sika_dir: &sika, sikalot_local: d.sikalot_local };
        let mut out = vec![];
        for r in &rows {
            let cur = d.entry(&r.key);
            if !r.active {
                if let Some(cur) = cur {
                    out.push(
                        json!({"key": r.key, "label": r.label, "kind": "gone", "now": cur["label"].as_str().unwrap_or(""), "next": ""}),
                    );
                }
                continue;
            }
            let Some(cur) = cur else {
                out.push(json!({"key": r.key, "label": r.label, "kind": "new", "now": "", "next": r.label}));
                continue;
            };
            let next = source_path(r, &saved, &ctx).to_string_lossy().into_owned();
            let (now_path, now_label) = (cur["path"].as_str().unwrap_or(""), cur["label"].as_str().unwrap_or(""));
            if next != now_path {
                out.push(json!({"key": r.key, "label": r.label, "kind": "path", "now": now_path, "next": next}));
            } else if r.label != now_label {
                out.push(json!({"key": r.key, "label": r.label, "kind": "label", "now": now_label, "next": r.label}));
            }
        }
        Ok(out)
    };
    read().unwrap_or_default()
}

/// `GET /api/catalog`。
pub fn catalog_get(_ask: &crate::Ask) -> crate::Reply {
    match dbs() {
        Some(d) => crate::Reply::json(200, &catalog_doc(d, restart_pending(d))),
        None => crate::error_reply(503, "root_unset", "アプリの置き場が決まっていません。"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn purposes_modes_and_patterns_normalize() {
        assert_eq!(normalize_purpose("作業"), "仕掛");
        assert_eq!(normalize_purpose(" 品質 "), "品質");
        assert_eq!(normalize_purpose("x"), "");
        assert_eq!(read_mode_value(" RNE "), "rne");
        assert_eq!(read_mode_value("direct"), "", "保存値ではない呼び名は全体設定に従う");
        assert_eq!(normalize_file_pattern("実績_｛設備｝.SQLITE3"), "実績_{設備}.SQLITE3");
        assert_eq!(normalize_file_pattern("a_{設備}_{設備}.db"), "");
        assert_eq!(normalize_file_pattern("d/{設備}.db"), "");
        assert_eq!(normalize_file_pattern("{設備}.txt"), "");
    }

    #[test]
    fn path_priority() {
        let s = &default_sources()[0];
        let ctx = Ctx { db_dir: Path::new("/db"), sika_dir: Path::new("/sika"), sikalot_local: false };
        let none = Map::new();
        assert_eq!(source_path(s, &none, &ctx), PathBuf::from("/sika/SIKALOTNOW.sqlite3"));
        let local = Ctx { sikalot_local: true, ..ctx };
        assert_eq!(source_path(s, &none, &local), PathBuf::from("/db/sikalotnow.sqlite3"));
        let mut ov = Map::new();
        ov.insert("sikalotnow_path".into(), json!(" /x/y.sqlite3 "));
        assert_eq!(source_path(s, &ov, &local), PathBuf::from("/x/y.sqlite3"));
        assert_eq!(source_read_mode(s, &ov, &local), MODE_DIRECT);
    }

    #[test]
    fn catalog_lists_only_listed_sources_and_names_the_roles() {
        let mut sources = default_sources();
        sources[1].listed = false;
        let ctx = Ctx { db_dir: Path::new("/db"), sika_dir: Path::new("/sika"), sikalot_local: false };
        let cfg = Map::new();
        let mut entries: Vec<(String, Value)> = sources.iter().map(|s| (s.key.clone(), dbs_entry(s, &cfg, &ctx))).collect();
        entries.push((
            "MASTER".into(),
            json!({"path": "/db/master.sqlite3", "label": "マスタ一覧", "role": "master", "purpose": "", "listed": true}),
        ));
        let d = Dbs { sources, entries, cfg, sikalot_local: false, master_path: PathBuf::from("/db/master.sqlite3") };
        let doc = catalog_doc(&d, vec![]);
        let keys: Vec<&str> = doc["databases"].as_array().unwrap().iter().map(|x| x["key"].as_str().unwrap()).collect();
        assert_eq!(keys, ["SIKALOTNOW", "MASTER"], "一覧に出さないものは載せない");
        assert_eq!(doc["databases"][0]["file_name"], json!("SIKALOTNOW.sqlite3"));
        assert_eq!(
            (doc["workKey"].clone(), doc["qualityKey"].clone(), doc["scheduleKey"].clone()),
            (json!("SIKALOTNOW"), json!("SIKALOTDEF"), Value::Null)
        );
    }
}
