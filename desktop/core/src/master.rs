//! マスタ DB（`master.sqlite3`）を**読む**側（§9.652）。
//!
//! **読み取り専用で開き**、表が無い・ファイルが無い・読めないは空として扱う（既定で動く）。書くのは [`crate::master_write`]。
//!
//! 開くファイルは「この端末が開くマスタ」＝共有に置かれたマスタなら手元の写し（`master.local.sqlite3`）、そうでなければマスタそのもの
//! （`master_share._mirror_of()` と同じ決まり）。**写しを作る・取り込むことはしない**（見立てるだけ）。

use crate::{paths, pyish};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const PATH_CONFIG_TABLE: &str = "パス設定マスタ";
pub const LOCAL_COPY_NAME: &str = "master.local.sqlite3";

/// `master_share_mode`（`auto`／`on`／`off`）。`config/local.json` か共有から渡された値だけで決める（マスタ自身の置き場なので鶏と卵）。
pub fn share_mode(root: &Path) -> &'static str {
    let v = paths::setting(root, "master_share_mode").0.unwrap_or_default();
    match pyish::py_strip(&v).to_lowercase().as_str() {
        "on" => "on",
        "off" => "off",
        _ => "auto",
    }
}

/// 手元の写しを開くか（共有・クラウド同期の上に置かれたマスタか、`master_share_mode` が `on`）。**綴りとドライブ種別だけ**で決める。
pub fn mirror_wanted(root: &Path, src: &Path) -> bool {
    let s = src.to_string_lossy();
    match share_mode(root) {
        "on" => true,
        "auto" => paths::is_network_path(&s) || !paths::cloud_sync_hint(&s).is_empty(),
        _ => false,
    }
}

/// 共有に置いたマスタなら手元の写しのパス、手元なら None（見立てるだけ）。
pub fn mirror_of(root: &Path, env: paths::Env, src: &Path) -> Option<PathBuf> {
    mirror_wanted(root, src).then(|| paths::work_dir(root, env).join(LOCAL_COPY_NAME))
}

/// この端末が実際に開くマスタのファイル。
pub fn local_path_of(root: &Path, env: paths::Env, master: &Path) -> PathBuf {
    mirror_of(root, env, master).unwrap_or_else(|| master.to_path_buf())
}

/// 開けないことを画面へ言う字。**「未設定」「0件」と言い換えない**（§9.907）。
pub fn busy_word(what: &str) -> String {
    format!("{what}を開けません（ほかのプログラムが使っている等）。少し待ってから、もう一度読み直してください。")
}

/// いまのマスタを読み取り専用で開く。答えがマスタ次第の口は、開けないときに値を落とさずこの理由で断る。
pub fn live() -> Result<Connection, String> {
    let d = crate::datasource::dbs().ok_or("マスタの置き場がまだ決まっていません。")?;
    open(&d.master_path).map_err(|_| busy_word("マスタ"))
}

pub(crate) fn open(path: &Path) -> rusqlite::Result<Connection> {
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI)?;
    c.busy_timeout(std::time::Duration::from_secs(10))?;
    Ok(c)
}

fn cell(v: rusqlite::types::ValueRef<'_>) -> Value {
    use rusqlite::types::ValueRef as V;
    match v {
        V::Null => Value::Null,
        V::Integer(i) => json!(i),
        V::Real(f) => json!(f),
        V::Text(t) => Value::String(String::from_utf8_lossy(t).into_owned()),
        V::Blob(_) => Value::Null, // Python は bytes の文字列表現になる。設定に BLOB を置く道は無いので空として捨てる
    }
}

/// パス設定マスタの全部 `{設定キー: 設定値}`。ファイル・表が無い／読めないときは空。値が空（None・''）の行は無いものとして扱う。
pub fn path_config_at(path: &Path) -> Map<String, Value> {
    read_path_config(path).unwrap_or_default()
}

fn read_path_config(path: &Path) -> rusqlite::Result<Map<String, Value>> {
    if !path.exists() {
        return Ok(Map::new());
    }
    path_config_rows(&open(path)?)
}

/// 開いたマスタからパス設定マスタの全部（表が無ければ空）。`path_config.rows()` と同じ。
pub fn path_config_rows(c: &Connection) -> rusqlite::Result<Map<String, Value>> {
    let mut out = Map::new();
    if !has_table(c, PATH_CONFIG_TABLE)? {
        return Ok(out);
    }
    let mut st = c.prepare("SELECT [設定キー],[設定値] FROM [パス設定マスタ]")?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let (k, v) = (cell(r.get_ref(0)?), cell(r.get_ref(1)?));
        if !pyish::truthy(&k) || v.is_null() || v == json!("") {
            continue;
        }
        out.insert(pyish::py_str(&k), Value::String(pyish::py_str(&v)));
    }
    Ok(out)
}

/// 表があるか（`sqlite_io.tables()` と同じ: `sqlite_` で始まる内部の表は数えない）。
pub fn has_table(c: &Connection, name: &str) -> rusqlite::Result<bool> {
    let r = c.query_row("SELECT 1 FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND name=?1", [name], |_| Ok(true));
    match r {
        Ok(b) => Ok(b),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(false),
        Err(e) => Err(e),
    }
}

/// 列名（`SELECT *` と同じ並び）。
pub fn columns(c: &Connection, table: &str) -> rusqlite::Result<Vec<String>> {
    let mut st = c.prepare(&format!("PRAGMA table_info([{}])", table.replace(']', "]]")))?;
    let names = st.query_map([], |r| r.get::<_, String>(1))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(names)
}

pub(crate) fn cell_value(v: rusqlite::types::ValueRef<'_>) -> Value {
    cell(v)
}

/// この端末が開くマスタの、パス設定マスタ。
pub fn path_config(root: &Path, env: paths::Env) -> Map<String, Value> {
    path_config_known(root, env).unwrap_or_default()
}

/// [`path_config`] の、**分からないことを区別する**版。一瞬開けない（掴まれている）ときは、前に読めた値で答える——既定へ倒すと、
/// 切ってある掃除が動き、更新の置き場が替わる（§9.907）。マスタがまだ無い・1度も読めていないなら `None`（「設定が空」ではない）。
pub fn path_config_known(root: &Path, env: paths::Env) -> Option<Map<String, Value>> {
    static SEEN: Kept<Map<String, Value>> = Kept::new();
    let at = local_path_of(root, env, &paths::master_db_file(root, env));
    if !at.exists() {
        return None;
    }
    SEEN.settle(&at, read_path_config(&at).ok())
}

/// マスタから読んだ設定の、**最後に読めた値**の覚え（§9.907）。一瞬開けないときに、既定へ倒さず前の値で答えるための1か所。
pub struct Kept<T>(Mutex<Option<(PathBuf, T)>>);

impl<T: Clone> Kept<T> {
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self(Mutex::new(None))
    }

    /// `got`＝いま読んだ結果（読めなければ`None`）。読めたら覚えて返す。読めなければ、同じファイルから前に読めた値。
    pub fn settle(&self, at: &Path, got: Option<T>) -> Option<T> {
        let mut seen = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(v) = got {
            *seen = Some((at.to_path_buf(), v.clone()));
            return Some(v);
        }
        seen.as_ref().filter(|(p, _)| p == at).map(|(_, v)| v.clone())
    }
}

/// 1項目。空なら None。
pub fn path_config_value(cfg: &Map<String, Value>, key: &str) -> Option<String> {
    cfg.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wl-master-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn reads_path_config_and_treats_absence_as_empty() {
        let d = temp("pc");
        assert!(path_config_at(&d.join("none.sqlite3")).is_empty(), "ファイルが無い");
        let p = d.join("m.sqlite3");
        let c = Connection::open(&p).unwrap();
        assert!(path_config_at(&p).is_empty(), "表が無い");
        c.execute_batch(
            "CREATE TABLE [パス設定マスタ] ([設定キー] TEXT, [設定値] TEXT);
             INSERT INTO [パス設定マスタ] VALUES ('db_mirror_enabled','off'),('empty',''),('nul',NULL),('',' x'),('n',5);",
        )
        .unwrap();
        drop(c);
        let m = path_config_at(&p);
        assert_eq!(m.get("db_mirror_enabled"), Some(&json!("off")));
        assert_eq!(m.get("n"), Some(&json!("5")), "数も文字にする");
        assert!(!m.contains_key("empty") && !m.contains_key("nul") && !m.contains_key(""));
        assert_eq!(path_config_value(&m, "db_mirror_enabled").as_deref(), Some("off"));
        assert_eq!(path_config_value(&m, "empty"), None);
    }

    #[test]
    fn broken_file_is_empty() {
        let d = temp("bad");
        let p = d.join("m.sqlite3");
        std::fs::write(&p, b"not a database at all").unwrap();
        assert!(path_config_at(&p).is_empty());
    }
}
