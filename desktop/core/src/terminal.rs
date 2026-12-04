//! 端末の控え（`terminal.sqlite3`）を**読む**側（§9.646）。
//!
//! 書くのは Python の `backend/terminal_store.py`（書き手は1言語・`data.md`）。読み手は何言語でもよいので、
//! 見出し・設定・様子の3つの GET をここが答える。控えのファイルや表がまだ無い（Python が作る前）ときは
//! 「まだ何も控えていない」答え——Python は読むときに表を作っていたが、読むだけの Rust は作らない（同じ答えになる）。

use crate::{env, error_reply, Ask, Reply};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "terminal.sqlite3";

pub fn store_path(local_root: &Path) -> PathBuf {
    local_root.join("terminal").join(FILE_NAME)
}

/// 読み取り専用で開く。ファイルが無ければ `None`。
fn open(local_root: &Path) -> rusqlite::Result<Option<Connection>> {
    let path = store_path(local_root);
    if !path.exists() {
        return Ok(None);
    }
    let c = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI)?;
    c.busy_timeout(std::time::Duration::from_secs(10))?;
    Ok(Some(c))
}

/// 表がまだ無いのは「空」と読む。それ以外の失敗は呼び手へ。
fn or_empty<T>(r: rusqlite::Result<T>, empty: T) -> rusqlite::Result<T> {
    match r {
        Err(e) if e.to_string().contains("no such table") => Ok(empty),
        other => other,
    }
}

fn revision(c: &Connection) -> i64 {
    c.query_row("SELECT [値] FROM [端末の控えメタ] WHERE [名前]='settings_rev'", [], |r| r.get::<_, Option<String>>(0))
        .ok()
        .flatten()
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

/// 控えの見出し（中身なし）。→ `[{"id","updatedAt","deletedAt"}]`（記録IDの順）。
pub fn index(local_root: &Path) -> rusqlite::Result<Value> {
    let Some(c) = open(local_root)? else { return Ok(json!([])) };
    let read = || -> rusqlite::Result<Value> {
        let mut st = c.prepare("SELECT [記録ID],[更新時刻ISO],[削除時刻ISO] FROM [端末の測定記録] ORDER BY [記録ID]")?;
        let rows = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Value::Array(
            rows.into_iter()
                .map(|(id, at, dat)| json!({"id": id, "updatedAt": at.unwrap_or_default(), "deletedAt": dat.unwrap_or_default()}))
                .collect(),
        ))
    };
    or_empty(read(), json!([]))
}

/// 通し番号が `since` より後の設定。→ `{"rev","revs","values"}`（画面は最後に見た番号より後だけを当てる）。
pub fn settings(local_root: &Path, since: i64) -> rusqlite::Result<Value> {
    let empty = json!({"rev": 0, "revs": {}, "values": {}});
    let Some(c) = open(local_root)? else { return Ok(empty) };
    let read = || -> rusqlite::Result<Value> {
        let rev = revision(&c);
        let mut st = c.prepare("SELECT [名前],[値],[通し番号] FROM [端末の設定] WHERE [通し番号]>? ORDER BY [通し番号]")?;
        let (mut values, mut revs) = (Map::new(), Map::new());
        for row in st.query_map([since], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, i64>(2)?)))? {
            let (k, v, n) = row?;
            values.insert(k.clone(), v.map_or(Value::Null, Value::String));
            revs.insert(k, json!(n));
        }
        Ok(json!({"rev": rev, "revs": revs, "values": values}))
    };
    or_empty(read(), empty)
}

/// 控えの様子（画面・窓・網が読む）。
pub fn status(local_root: &Path) -> rusqlite::Result<Value> {
    let path = store_path(local_root).to_string_lossy().into_owned();
    let empty = json!({"path": path, "records": 0, "deleted": 0, "settingsRev": 0, "origins": []});
    let Some(c) = open(local_root)? else { return Ok(empty) };
    let read = || -> rusqlite::Result<Value> {
        let (live, gone): (Option<i64>, Option<i64>) =
            c.query_row("SELECT SUM([削除時刻ISO]=''), SUM([削除時刻ISO]<>'') FROM [端末の測定記録]", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        let mut origins = Vec::new();
        // 表が無いときの「表が無い」は上の問い合わせで先に出るので、ここは表がある前提
        let mut st = c.prepare("SELECT [画面],[初めて],[最後],[送った記録],[送った設定] FROM [控えを使った画面] ORDER BY [初めて]")?;
        for row in st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })? {
            let (o, f, la, rc, s) = row?;
            origins.push(json!({"origin": o, "first": f, "last": la, "records": rc, "settings": s}));
        }
        Ok(
            json!({"path": path, "records": live.unwrap_or(0), "deleted": gone.unwrap_or(0), "settingsRev": revision(&c), "origins": origins}),
        )
    };
    or_empty(read(), empty.clone())
}

/// `?since=` を読む（整数でなければ 0・Python の `int(...)` の `ValueError` と同じ）。
fn since_of(query: &str) -> i64 {
    query.split('&').find_map(|kv| kv.strip_prefix("since=")).and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0)
}

fn reply(fail: &str, root: Option<&Path>, read: impl Fn(&Path) -> rusqlite::Result<Value>) -> Reply {
    let Some(root) = root else { return error_reply(503, "root_unset", "アプリの置き場が決まっていません。") };
    match read(root) {
        Ok(v) => {
            let mut m = Map::new();
            m.insert("ok".into(), json!(true));
            match v {
                Value::Object(o) => m.extend(o),
                other => {
                    m.insert("items".into(), other);
                }
            }
            Reply::json(200, &Value::Object(m))
        }
        // Python の `api_guard` と同じ形: `{"error": "<文言>: <理由>"}`
        Err(e) => Reply::json(500, &json!({"error": format!("{fail}: {e}")})),
    }
}

pub fn records_index(_ask: &Ask) -> Reply {
    reply("端末の控えを読めませんでした", Some(&env::local_root()), index)
}

pub fn settings_get(ask: &Ask) -> Reply {
    let since = since_of(ask.query);
    reply("端末の設定の控えを読めませんでした", Some(&env::local_root()), move |r| settings(r, since))
}

pub fn status_get(_ask: &Ask) -> Reply {
    reply("端末の控えの様子を読めませんでした", Some(&env::local_root()), status)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("wl-term-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("terminal")).unwrap();
        d
    }

    /// Python の `_open()` が作る表と同じ形（terminal_store.py）
    fn python_shape(d: &Path) -> Connection {
        let c = Connection::open(store_path(d)).unwrap();
        c.execute_batch(
            "CREATE TABLE [端末の測定記録] ([記録ID] TEXT PRIMARY KEY, [更新時刻ISO] TEXT NOT NULL DEFAULT '', [削除時刻ISO] TEXT NOT NULL DEFAULT '', [記録JSON] TEXT, [控えた日時] TEXT);
             CREATE TABLE [端末の設定] ([名前] TEXT PRIMARY KEY, [値] TEXT, [通し番号] INTEGER NOT NULL);
             CREATE TABLE [端末の控えメタ] ([名前] TEXT PRIMARY KEY, [値] TEXT);
             CREATE TABLE [控えを使った画面] ([画面] TEXT PRIMARY KEY, [初めて] TEXT, [最後] TEXT, [送った記録] INTEGER NOT NULL DEFAULT 0, [送った設定] INTEGER NOT NULL DEFAULT 0);",
        )
        .unwrap();
        c
    }

    #[test]
    fn nothing_kept_yet_reads_as_empty() {
        let d = dir();
        assert_eq!(index(&d).unwrap(), json!([]));
        assert_eq!(settings(&d, 0).unwrap(), json!({"rev": 0, "revs": {}, "values": {}}));
        let s = status(&d).unwrap();
        assert_eq!((s["records"].clone(), s["deleted"].clone(), s["origins"].clone()), (json!(0), json!(0), json!([])));
        // ファイルがあっても表が無ければ空（Python が作る前）
        Connection::open(store_path(&d)).unwrap().execute_batch("CREATE TABLE x(a)").unwrap();
        assert_eq!(index(&d).unwrap(), json!([]));
        assert_eq!(status(&d).unwrap()["settingsRev"], json!(0));
    }

    #[test]
    fn reads_what_python_wrote() {
        let d = dir();
        let c = python_shape(&d);
        c.execute_batch(
            "INSERT INTO [端末の測定記録] VALUES ('b','2026-10-02T01:10:00.000Z','2026-10-02T01:20:00.000Z',NULL,'x'),('a','2026-10-02T01:05:00.000Z','','{}','x');
             INSERT INTO [端末の設定] VALUES ('k1','v1',1),('k2',NULL,3),('k3','v3',2);
             INSERT INTO [端末の控えメタ] VALUES ('settings_rev','3');
             INSERT INTO [控えを使った画面] VALUES ('http://x','2026-10-01','2026-10-02',4,5);",
        )
        .unwrap();
        drop(c);
        let idx = index(&d).unwrap();
        assert_eq!(idx[0], json!({"id": "a", "updatedAt": "2026-10-02T01:05:00.000Z", "deletedAt": ""}), "記録IDの順");
        assert_eq!(idx[1]["deletedAt"], json!("2026-10-02T01:20:00.000Z"));
        assert_eq!(
            settings(&d, 0).unwrap(),
            json!({"rev": 3, "revs": {"k1": 1, "k3": 2, "k2": 3}, "values": {"k1": "v1", "k3": "v3", "k2": null}})
        );
        assert_eq!(
            settings(&d, 1).unwrap(),
            json!({"rev": 3, "revs": {"k2": 3, "k3": 2}, "values": {"k2": null, "k3": "v3"}}),
            "since より後だけ・rev は全体の番号"
        );
        let s = status(&d).unwrap();
        assert_eq!((s["records"].clone(), s["deleted"].clone(), s["settingsRev"].clone()), (json!(1), json!(1), json!(3)));
        assert_eq!(s["origins"], json!([{"origin": "http://x", "first": "2026-10-01", "last": "2026-10-02", "records": 4, "settings": 5}]));
        assert_eq!(s["path"], json!(store_path(&d).to_string_lossy()));
    }

    #[test]
    fn since_is_read_like_python() {
        assert_eq!(since_of("since=5"), 5);
        assert_eq!(since_of("a=1&since=7"), 7);
        assert_eq!(since_of("since=abc"), 0, "整数でなければ 0");
        assert_eq!(since_of(""), 0);
        assert_eq!(since_of("since=+3"), 3);
    }

    #[test]
    fn unreadable_file_is_a_500_with_the_python_message_shape() {
        let d = dir();
        std::fs::write(store_path(&d), b"not a database").unwrap();
        let r = reply("端末の控えを読めませんでした", Some(&d), index);
        assert_eq!(r.status, 500);
        let v: Value = serde_json::from_slice(&r.body).unwrap();
        assert!(v["error"].as_str().unwrap().starts_with("端末の控えを読めませんでした: "), "{v}");
        let r = reply("x", Some(&d), |_| Ok(json!([1])));
        assert_eq!(serde_json::from_slice::<Value>(&r.body).unwrap(), json!({"ok": true, "items": [1]}));
    }
}
