//! 完了突合を**実際のファイルの上で**引く道（`backend/actual_match.py` の `_load`・`_cached`・`work_row`・`_hit_result`・`lookup`・
//! P5(z)・§9.709）。P5(t)〜(u)の判定の流れ（[`crate::actual_lookup`]）と索引の作り方（[`crate::actual_source`]）を、
//! **開いた SQLite ファイル・版の控え・当たった行の返し方**でつなぐ。
//!
//! 読む先の決め方（データソースの鍵 → ファイル・設備ごとのファイルの選び方・共有の写し）は呼び手が渡す（[`Resolve`]）。
//! **まだ誰も呼ばない**。答えの正は Python で、試験表（`match_io`）で突き合わせる。
//!
//! Python との違い（意図したもの）: 開くのはいつも読み取り専用（Python は役割が「読み取り専用」でないとき、無いファイルを作る）。
//! DATETIME の列は字のまま読む（`actual_source` と同じ）。

use crate::actual_lookup::{self as al, Io, Why};
use crate::actual_source::{self as src, Cached, Err, Loaded};
use crate::finish_columns::{finish_time_of, start_time_of, take_columns};
use crate::pyish::{py_str, truthy};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 読む先（`_source` の答え）。`preferred` は既定の表。
#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub preferred: Value,
}

/// 読む先が決まらなかった理由。`NoFile` は設備のファイルが無い（種類「ファイルが無い」）、`Other` はそれ以外（種類「読めない」）。
#[derive(Clone, Debug)]
pub enum Unresolved {
    NoFile(String),
    Other(String),
}

/// データソースの鍵から読む先を決める道（呼び手が渡す）。
pub trait Resolve {
    /// 設備ごとのファイル（`<鍵>@<設備>` の型）か。
    fn is_pattern(&self, key: &str) -> bool;
    /// 読む先。設備ごとのファイルの相手は `equipment` の1ファイル。
    fn source(&self, key: &str, equipment: &str) -> Result<Entry, Unresolved>;
}

fn why_of(u: Unresolved) -> Why {
    match u {
        Unresolved::NoFile(t) => Why { text: t, code: al::CODE_NOFILE.into(), names: vec![] },
        Unresolved::Other(t) => {
            Why { text: format!("読み込み先が決まっていません: {t}"), code: al::CODE_READ.into(), names: vec![] }
        }
    }
}

/// そのファイルの版（`_stamp`）。読めなければ毎回読み直す印（0・0）。
fn stamp(path: &Path) -> Stamp {
    let p = path.display().to_string();
    match std::fs::metadata(path) {
        Ok(m) => {
            let ns = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
            (p, ns, m.len())
        }
        Err(_) => (p, 0, 0),
    }
}

type Slot = (String, String, Vec<String>, &'static str, String);
type Stamp = (String, u128, u64);

/// 開いたファイルから索引を作り、版が同じなら読み直さない（`_load` と `_cached`）。
pub struct Matcher<'a> {
    resolve: &'a dyn Resolve,
    work_key: &'a str,
    cache: Mutex<HashMap<Slot, (Stamp, std::sync::Arc<Loaded>)>>,
}

fn open_failed(path: &Path, e: &rusqlite::Error) -> String {
    match path.try_exists() {
        Ok(false) => format!("読み込みに失敗しました: データベースが見つかりません: {}", path.display()),
        found => format!(
            "読み込みに失敗しました: データベースを開けませんでした: {}\nSQLiteからの応答: {e}\n{}",
            path.display(),
            if found.is_err() {
                "共有フォルダの応答を確認できませんでした。ネットワーク共有への接続を確認してください。"
            } else {
                "ファイルはありますが開けませんでした。読み取り権限と、他プロセスによる排他を確認してください。"
            }
        ),
    }
}

impl<'a> Matcher<'a> {
    /// `work_key` は役割「仕掛」のデータソースの鍵（無ければ空）。
    pub fn new(resolve: &'a dyn Resolve, work_key: &'a str) -> Self {
        Matcher { resolve, work_key, cache: Mutex::new(HashMap::new()) }
    }

    /// 控えを捨てる（`forget`）。
    pub fn forget(&self) {
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    fn load(&self, key: &str, table: &Value, key_names: &[String], mode: Option<&str>, equipment: &str) -> Loaded {
        if key.is_empty() {
            return Default::default();
        }
        let entry = match self.resolve.source(key, equipment) {
            Ok(e) => e,
            Err(u) => return (Default::default(), Vec::new(), Some(Err::Why(why_of(u)))),
        };
        let c = match Connection::open_with_flags(&entry.path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI) {
            Ok(c) => c,
            Err(e) => return (Default::default(), Vec::new(), Some(Err::Plain(open_failed(&entry.path, &e)))),
        };
        // 開けても中身が SQLite でないとき（Python は表の一覧を引く所で失敗する）。
        if let Err(e) = c.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)) {
            return (Default::default(), Vec::new(), Some(Err::Plain(format!("読み込みに失敗しました: {e}"))));
        }
        src::load_index(&c, &entry.preferred, table, key_names, mode)
    }

    /// 版が同じなら読み直さない（`_cached`）。`mode` は `Some(UNIQUE_ROWS)`／`Some("")`（中身も）／`None`（あるだけ）。
    fn cached_mode(&self, key: &str, table: &Value, key_names: &[String], mode: Option<&'static str>, equipment: &str) -> Loaded {
        (*self.cached_arc(key, table, key_names, mode, equipment)).clone()
    }

    /// `cached_mode` の、写さずに共有で返す版（1件ずつ引く道は全行の索引を毎回写さない）。
    fn cached_arc(
        &self,
        key: &str,
        table: &Value,
        key_names: &[String],
        mode: Option<&'static str>,
        equipment: &str,
    ) -> std::sync::Arc<Loaded> {
        use std::sync::Arc;
        if key.is_empty() {
            return Arc::default();
        }
        let equipment = if self.resolve.is_pattern(key) { equipment } else { "" };
        let entry = match self.resolve.source(key, equipment) {
            Ok(e) => e,
            Err(u) => return Arc::new((Default::default(), Vec::new(), Some(Err::Why(why_of(u))))),
        };
        let label = match mode {
            None => "false",
            Some(src::UNIQUE_ROWS) => "unique",
            Some(_) => "true",
        };
        let t = if truthy(table) { py_str(table) } else { String::new() };
        let slot: Slot = (key.to_string(), t, key_names.to_vec(), label, equipment.to_string());
        let token = stamp(&entry.path);
        if let Some((tok, loaded)) = self.cache.lock().unwrap_or_else(|e| e.into_inner()).get(&slot) {
            if *tok == token {
                return loaded.clone();
            }
        }
        let loaded = Arc::new(self.load(key, table, key_names, mode, equipment));
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).insert(slot, (token, loaded.clone()));
        loaded
    }

    /// 予定のロットの、いまの仕掛の行（全列）。1行に決まらなければ None（`work_row`）。
    pub fn work_row(&self, detail: &Value, plan_row: &Value) -> Option<Map<String, Value>> {
        if self.work_key.is_empty() {
            return None;
        }
        let names = vec!["ロット番号".to_string(), "鋳造番号".to_string()];
        let loaded = self.cached_arc(self.work_key, &Value::Null, &names, Some(src::UNIQUE_ROWS), "");
        let (index, used, err) = (&loaded.0, &loaded.1, &loaded.2);
        if err.as_ref().is_some_and(Err::truthy) || used.is_empty() || !used.iter().any(|n| n == "ロット番号") {
            return None;
        }
        let empty = Map::new();
        let detail = detail.as_object().unwrap_or(&empty);
        let prow = if truthy(plan_row) { plan_row.as_object().unwrap_or(&empty) } else { &empty };
        let mut vals = Vec::new();
        for name in used {
            let mut v = detail.get(name).cloned();
            if matches!(v, None | Some(Value::Null)) || v == Some(json!("")) {
                v = match name.as_str() {
                    "ロット番号" => prow.get("lotNo").cloned(),
                    "鋳造番号" => prow.get("castingNo").cloned(),
                    _ => None,
                };
            }
            let s = src::norm_value(&v.unwrap_or(Value::Null));
            if s.is_empty() {
                return None;
            }
            vals.push(s);
        }
        match index.get(&vals) {
            Some(src::Slot::Row(m)) => Some(m.clone()),
            _ => None,
        }
    }

    /// 1件ぶんの判定（`lookup`）。`defs` は効いている完了突合の定義（表示順）。
    pub fn lookup(&self, detail: &Value, plan_row: &Value, defs: &[Value]) -> Value {
        al::lookup(!self.work_key.is_empty(), defs, &EntryIo { m: self, detail, plan_row })
    }
}

impl Cached for Matcher<'_> {
    fn cached(&self, key: &str, table: &Value, key_names: &[String], want_rows: bool, equipment: &str) -> Loaded {
        self.cached_mode(key, table, key_names, if want_rows { Some("") } else { None }, equipment)
    }
}

struct EntryIo<'a> {
    m: &'a Matcher<'a>,
    detail: &'a Value,
    plan_row: &'a Value,
}

impl Io for EntryIo<'_> {
    fn find_right(&self, d: &Value) -> (Value, Vec<String>, Option<Why>) {
        let (hit, used, why) = src::find_right(d, self.detail, self.plan_row, self.m, &mut || self.m.work_row(self.detail, self.plan_row));
        (hit, used, Some(why))
    }
    fn in_work(&self, d: &Value) -> (Option<bool>, Option<Why>) {
        let (present, why) =
            src::in_work(self.m.work_key, d, self.detail, self.plan_row, self.m, &mut || self.m.work_row(self.detail, self.plan_row));
        (present, Some(why))
    }
    fn hit_result(&self, d: &Value, hit: &Value, used: &[String], missing: Option<bool>, reason: &str) -> Value {
        let row = hit.as_object().cloned().unwrap_or_default();
        let name = py_str(d.get("name").unwrap_or(&Value::Null));
        let reason = if reason.is_empty() {
            format!("「{name}」に見つかりました（{}で一致）。", used.join("／"))
        } else {
            reason.to_string()
        };
        json!({
            "missing": missing, "complete": true, "actual": take_columns(d, &row),
            "startedAt": start_time_of(d, &row), "finishedAt": finish_time_of(d, &row),
            "joinName": d.get("name").filter(|v| truthy(v)).map_or(String::new(), py_str),
            "finishWhen": d.get("finishWhen").filter(|v| truthy(v)).map_or("gone".to_string(), py_str),
            "code": al::CODE_HIT, "reason": reason,
        })
    }
}

/// 実際のデータソース（`DBS`）から読む先を決める道（`_source`）。設備ごとのファイルの相手はその設備の1ファイル、
/// それ以外は `cfg()`。読む場所は共有の写し（まだ無ければ「写し待ち」の字つきで読めない）。
pub struct DbsResolve;

impl Resolve for DbsResolve {
    fn is_pattern(&self, key: &str) -> bool {
        crate::tables::is_pattern(key)
    }
    fn source(&self, key: &str, equipment: &str) -> Result<Entry, Unresolved> {
        use crate::tables::{cfg, cfg_for_key, ForKey};
        let cf = if crate::tables::is_pattern(key) {
            cfg_for_key(key, equipment).map_err(|e| match e {
                ForKey::NoFile(t) => Unresolved::NoFile(t),
                ForKey::Fail(f) => Unresolved::Other(f.msg),
            })?
        } else {
            cfg(key).map_err(|f| Unresolved::Other(f.msg))?
        };
        Ok(Entry { path: cf.path, preferred: Value::String(cf.preferred) })
    }
}

/// 役割「仕掛」のデータソースの鍵（`WORK_DB_KEY`・無ければ空）。
pub fn work_key() -> String {
    crate::datasource::dbs().and_then(|d| d.purpose_key(crate::datasource::PURPOSE_WORK)).map(str::to_string).unwrap_or_default()
}

impl Matcher<'_> {
    /// ロット番号だけで引いた、いまの仕掛の行（全列）。1行に決まらなければ None（`lot_row`）。
    pub fn lot_row(&self, lot_no: &Value) -> Option<Map<String, Value>> {
        if self.work_key.is_empty() {
            return None;
        }
        let lot = src::norm_value(lot_no);
        if lot.is_empty() {
            return None;
        }
        let names = vec!["ロット番号".to_string()];
        let loaded = self.cached_arc(self.work_key, &Value::Null, &names, Some(src::UNIQUE_ROWS), "");
        let (index, used, err) = (&loaded.0, &loaded.1, &loaded.2);
        if err.as_ref().is_some_and(Err::truthy) || *used != names {
            return None;
        }
        match index.get(&vec![lot]) {
            Some(src::Slot::Row(m)) => Some(m.clone()),
            _ => None,
        }
    }
}

impl crate::lot_equipment::Rows for Matcher<'_> {
    fn work_row(&self, detail: &Value, plan_row: &Value) -> Option<Map<String, Value>> {
        Matcher::work_row(self, detail, plan_row)
    }
    fn lot_row(&self, lot_no: &Value) -> Option<Map<String, Value>> {
        Matcher::lot_row(self, lot_no)
    }
}
