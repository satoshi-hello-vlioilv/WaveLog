//! 端末の控え（`terminal.sqlite3`・§9.545）。読む3つの GET（§9.646）と、**書く4つの POST（§9.665）**。
//!
//! 書き手は Rust のこの1か所だけ（書き手は1言語・`data.md`）。Python の `backend/terminal_store.py` は消した。
//! 読む側は、控えのファイルや表がまだ無い（書く前）ときは「まだ何も控えていない」答えを返し、作らない。
//! 書く側が表を作る（`open_rw()`）。
//!
//! 控えは**端末の手元にしか無い**（共有ではない）ので、モード（編集・閲覧・スケジュール）でも切断でも塞がない。
//! 塞ぐと、共有へ送れないときにこそ要る控えが取れなくなる。

use crate::pyish::{py_dumps, py_str, py_str_or_empty, py_strip, take_chars, truthy};
use crate::{error_reply, Ask, Reply};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use serde::de::{IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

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

/// 読み書きし、失敗したのが控えの破損のせいなら、脇へ逃がして1回だけやり直す（§9.903）。中身はこの PC の画面が持っているので、
/// 空から始めれば画面が送り直す（記録は `reconcileTerminal()`・設定は通し番号が戻ったのを見て）。
pub fn healing<T, E>(local_root: &Path, work: impl Fn() -> Result<T, E>) -> Result<T, E> {
    work().or_else(|e| {
        let aside = {
            let _g = lock();
            crate::broken_db::set_aside(&store_path(local_root), "端末の控え")
        };
        if aside {
            work()
        } else {
            Err(e)
        }
    })
}

fn reply(fail: &str, root: Option<&Path>, read: impl Fn(&Path) -> rusqlite::Result<Value>) -> Reply {
    let Some(root) = root else { return error_reply(503, "root_unset", "アプリの置き場が決まっていません。") };
    match healing(root, || read(root)) {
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
    reply("端末の控えを読めませんでした", Some(&crate::paths::terminal_root()), index)
}

pub fn settings_get(ask: &Ask) -> Reply {
    let since = since_of(ask.query);
    reply("端末の設定の控えを読めませんでした", Some(&crate::paths::terminal_root()), move |r| settings(r, since))
}

pub fn status_get(_ask: &Ask) -> Reply {
    reply("端末の控えの様子を読めませんでした", Some(&crate::paths::terminal_root()), status)
}

// ------------------------------------------------------------------
// 書く側（§9.665）
// ------------------------------------------------------------------
pub const RECORDS: &str = "端末の測定記録";
pub const SETTINGS: &str = "端末の設定";
pub const META: &str = "端末の控えメタ";
pub const ORIGINS: &str = "控えを使った画面";
/// 1つの設定の値の上限。大きな物（記録の写し・一覧の取り置き）は画面の側で送らない決まりだが、
/// 間違えて送られても控えを膨らませない。
pub const MAX_SETTING_BYTES: usize = 512 * 1024;

/// 書き込みは1度に1つ（プロセスの中）。別のプロセスとは SQLite の錠（`BEGIN IMMEDIATE`・待ち10秒）が受ける。
static WRITE: Mutex<()> = Mutex::new(());

fn lock() -> std::sync::MutexGuard<'static, ()> {
    WRITE.lock().unwrap_or_else(|p| p.into_inner())
}

fn db<T>(r: rusqlite::Result<T>) -> Result<T, String> {
    r.map_err(|e| e.to_string())
}

/// 読み書きで開き、表が無ければ作る（Python の `_open()` と同じ形）。
fn open_rw(local_root: &Path) -> Result<Connection, String> {
    let path = store_path(local_root);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let c = db(Connection::open(&path))?;
    db(c.busy_timeout(std::time::Duration::from_secs(10)))?;
    db(c.execute_batch(&format!(
        "CREATE TABLE IF NOT EXISTS [{RECORDS}] ([記録ID] TEXT PRIMARY KEY, [更新時刻ISO] TEXT NOT NULL DEFAULT '', \
         [削除時刻ISO] TEXT NOT NULL DEFAULT '', [記録JSON] TEXT, [控えた日時] TEXT);\
         CREATE TABLE IF NOT EXISTS [{SETTINGS}] ([名前] TEXT PRIMARY KEY, [値] TEXT, [通し番号] INTEGER NOT NULL);\
         CREATE TABLE IF NOT EXISTS [{META}] ([名前] TEXT PRIMARY KEY, [値] TEXT);\
         CREATE TABLE IF NOT EXISTS [{ORIGINS}] ([画面] TEXT PRIMARY KEY, [初めて] TEXT, [最後] TEXT, \
         [送った記録] INTEGER NOT NULL DEFAULT 0, [送った設定] INTEGER NOT NULL DEFAULT 0);"
    )))?;
    Ok(c)
}

/// いまの時刻（UTC・ミリ秒・`Z`）。Python の `_now_iso()` と同じ字。
pub fn now_iso() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

fn put_cell(tx: &rusqlite::Transaction, id: &str, at: &str, deleted: &str, json: Option<&str>, now: &str) -> Result<(), String> {
    db(tx.execute(
        &format!("INSERT OR REPLACE INTO [{RECORDS}] ([記録ID],[更新時刻ISO],[削除時刻ISO],[記録JSON],[控えた日時]) VALUES (?,?,?,?,?)"),
        params![id, at, deleted, json, now],
    ))?;
    Ok(())
}

fn stamps(tx: &rusqlite::Transaction, id: &str) -> Result<Option<(String, String)>, String> {
    db(tx
        .query_row(&format!("SELECT [更新時刻ISO],[削除時刻ISO] FROM [{RECORDS}] WHERE [記録ID]=?"), [id], |r| {
            Ok((r.get::<_, Option<String>>(0)?.unwrap_or_default(), r.get::<_, Option<String>>(1)?.unwrap_or_default()))
        })
        .optional())
}

/// 記録を控える。**控えのほうが新しい（または同じ）ものは書かない**。→ `(書いた数, 控えのほうが新しかった数, 消した後の古い記録の数)`
pub fn put_records(local_root: &Path, records: &[Value], now: &str) -> Result<(i64, i64, i64), String> {
    let _g = lock();
    let mut c = open_rw(local_root)?;
    let tx = db(c.transaction_with_behavior(TransactionBehavior::Immediate))?;
    let (mut stored, mut kept, mut refused) = (0, 0, 0);
    for rec in records {
        let Some(o) = rec.as_object() else { continue };
        let rid = py_strip(&py_str_or_empty(o.get("id").unwrap_or(&Value::Null))).to_string();
        if rid.is_empty() {
            continue;
        }
        let at = take_chars(&py_str_or_empty(o.get("updatedAt").unwrap_or(&Value::Null)), 40);
        let row = stamps(&tx, &rid)?;
        if let Some((_, dat)) = &row {
            if !dat.is_empty() && at <= *dat {
                refused += 1; // 消したあとに届いた古い記録（消したものを戻さない）
                continue;
            }
        }
        if let Some((cur, dat)) = &row {
            if dat.is_empty() && at <= *cur {
                kept += 1;
                continue;
            }
        }
        put_cell(&tx, &rid, &at, "", Some(&py_dumps(rec)), now)?;
        stored += 1;
    }
    db(tx.commit())?;
    Ok((stored, kept, refused))
}

/// 消した印を残す（記録の中身は捨てる）。消した時刻は呼んだ側の時刻（無ければいま）。→ 印を付けた数
pub fn delete_records(local_root: &Path, ids: &[Value], deleted_at: &str, now: &str) -> Result<i64, String> {
    let _g = lock();
    let given = take_chars(deleted_at, 40);
    let at = if given.is_empty() { now.to_string() } else { given };
    let mut c = open_rw(local_root)?;
    let tx = db(c.transaction_with_behavior(TransactionBehavior::Immediate))?;
    let mut n = 0;
    for id in ids {
        let rid = py_strip(&py_str_or_empty(id)).to_string();
        if rid.is_empty() {
            continue;
        }
        let row = stamps(&tx, &rid)?;
        if let Some((_, dat)) = &row {
            if !dat.is_empty() && *dat >= at {
                continue;
            }
        }
        let updated = row.map(|(u, _)| u).unwrap_or_default();
        put_cell(&tx, &rid, &updated, &at, None, now)?;
        n += 1;
    }
    db(tx.commit())?;
    Ok(n)
}

/// 指定した記録の中身。→ `[{id, updatedAt, deletedAt, record}]`（消した物・読めない物は record が null）
pub fn records(local_root: &Path, ids: &[Value]) -> Result<Value, String> {
    let _g = lock();
    let want: Vec<String> = ids.iter().filter(|i| truthy(i) && !py_strip(&py_str_or_empty(i)).is_empty()).map(py_str).collect();
    let c = open_rw(local_root)?;
    // (記録ID, 更新時刻, 削除時刻, 記録JSON)
    type Row = (String, Option<String>, Option<String>, Option<String>);
    let mut rows: Vec<Row> = Vec::new();
    for part in want.chunks(500) {
        let sql = format!(
            "SELECT [記録ID],[更新時刻ISO],[削除時刻ISO],[記録JSON] FROM [{RECORDS}] WHERE [記録ID] IN ({})",
            vec!["?"; part.len()].join(",")
        );
        let mut st = db(c.prepare(&sql))?;
        let got = db(st.query_map(rusqlite::params_from_iter(part.iter()), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))))?;
        for row in got {
            rows.push(db(row)?);
        }
    }
    Ok(Value::Array(
        rows.into_iter()
            .map(|(id, at, dat, raw)| {
                // 読めない行は「中身なし」として返す（突き合わせで端末側が勝つ）
                let rec = raw.filter(|s| !s.is_empty()).and_then(|s| serde_json::from_str::<Value>(&s).ok()).unwrap_or(Value::Null);
                json!({"id": id, "updatedAt": at.unwrap_or_default(), "deletedAt": dat.unwrap_or_default(), "record": rec})
            })
            .collect(),
    ))
}

/// `{名前: 値（文字列）| null（消した）}` を重ねる。**送った名前だけ**書く（丸ごと置き換えない——2つの窓が同時に開いているとき、
/// 片方の古い全体がもう片方の新しい変更を消さない）。通し番号は送った順に振る。→ いまの通し番号
pub fn put_settings(local_root: &Path, values: &[(String, Value)]) -> Result<i64, String> {
    let _g = lock();
    let mut c = open_rw(local_root)?;
    let tx = db(c.transaction_with_behavior(TransactionBehavior::Immediate))?;
    let mut rev = revision(&tx);
    for (k, v) in values {
        if k.is_empty() {
            continue;
        }
        let new: Option<&str> = match v {
            Value::Null => None,
            Value::String(s) if s.len() <= MAX_SETTING_BYTES => Some(s),
            _ => continue, // 文字列でない値・大きすぎる値は捨てる
        };
        let cur: Option<Option<String>> =
            db(tx.query_row(&format!("SELECT [値] FROM [{SETTINGS}] WHERE [名前]=?"), [k], |r| r.get(0)).optional())?;
        if cur.is_some_and(|c| c.as_deref() == new) {
            continue; // 同じ値なら番号を進めない（相手の窓に無駄な取り直しをさせない）
        }
        rev += 1;
        db(tx.execute(&format!("INSERT OR REPLACE INTO [{SETTINGS}] ([名前],[値],[通し番号]) VALUES (?,?,?)"), params![k, new, rev]))?;
    }
    db(tx.execute(&format!("INSERT OR REPLACE INTO [{META}] ([名前],[値]) VALUES ('settings_rev',?)"), [rev.to_string()]))?;
    db(tx.commit())?;
    Ok(rev)
}

/// どの画面が控えを使ったか（引き継ぎの印）。
pub fn note_origin(local_root: &Path, origin: &str, records_sent: i64, settings_sent: i64, now: &str) -> Result<(), String> {
    let origin = take_chars(origin, 200);
    if origin.is_empty() {
        return Ok(());
    }
    let _g = lock();
    let mut c = open_rw(local_root)?;
    let tx = db(c.transaction_with_behavior(TransactionBehavior::Immediate))?;
    db(tx.execute(&format!("INSERT OR IGNORE INTO [{ORIGINS}] ([画面],[初めて],[最後]) VALUES (?,?,?)"), params![origin, now, now]))?;
    db(tx.execute(
        &format!("UPDATE [{ORIGINS}] SET [最後]=?, [送った記録]=[送った記録]+?, [送った設定]=[送った設定]+? WHERE [画面]=?"),
        params![now, records_sent, settings_sent, origin],
    ))?;
    db(tx.commit())
}

// ---- 4つの POST ----------------------------------------------------------------------------------------------------

/// 本文の `values` の鍵を、送った順に取る（serde_json の辞書は名前順なので、順は別に読む）。
struct KeyOrder(Vec<String>);

impl<'de> Deserialize<'de> for KeyOrder {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = KeyOrder;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("名前と値の組")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<KeyOrder, A::Error> {
                let mut keys: Vec<String> = Vec::new();
                while let Some(k) = m.next_key::<String>()? {
                    m.next_value::<IgnoredAny>()?;
                    if !keys.contains(&k) {
                        keys.push(k); // 同じ名前が2度来たら最初の位置・あとの値（Python の辞書と同じ）
                    }
                }
                Ok(KeyOrder(keys))
            }
        }
        d.deserialize_map(V)
    }
}

#[derive(Deserialize)]
struct Top {
    #[serde(default)]
    values: Option<KeyOrder>,
}

/// 本文を辞書として読む（Python の `body()`）。`silent` は壊れた JSON を空として続ける。
/// 空・`null`・`[]`・`0` は空の辞書（Python の `raw or {}`）。辞書でない本文は断る（Python は 500 や HTML の 400 だった）。
fn read_body(bytes: &[u8], silent: bool) -> Result<Map<String, Value>, ()> {
    match serde_json::from_slice::<Value>(bytes) {
        Ok(Value::Object(o)) => Ok(o),
        Ok(v) if !truthy(&v) => Ok(Map::new()),
        _ if silent => Ok(Map::new()),
        _ => Err(()),
    }
}

/// `x.text(k)`（送っていなければ空・送ったら `str()` して前後の空白を落とす）。
fn text_of(x: &Map<String, Value>, k: &str) -> String {
    x.get(k).filter(|v| !v.is_null()).map(|v| py_strip(&py_str(v)).to_string()).unwrap_or_default()
}

fn ok_with(v: Value) -> Reply {
    let mut m = Map::new();
    m.insert("ok".into(), json!(true));
    if let Value::Object(o) = v {
        m.extend(o);
    }
    Reply::json(200, &Value::Object(m))
}

fn bad_request(msg: &str) -> Reply {
    Reply::json(400, &json!({"error": msg}))
}

fn broken_body() -> Reply {
    error_reply(400, "bad_json", "本文が JSON の辞書ではありません。")
}

/// 4つの POST の本体。置き場と時刻を渡せる（試験表と網が一時の置き場・決めた時刻で呼ぶ）。
pub fn post_in(local_root: &Path, path: &str, body: &[u8], origin_header: Option<&str>, now: &str) -> Reply {
    let fail = match path {
        "/api/terminal/records/get" => "端末の控えを読めませんでした",
        "/api/terminal/records/put" => "端末の控えへ書けませんでした",
        "/api/terminal/records/delete" => "端末の控えから消せませんでした",
        _ => "端末の設定を控えられませんでした",
    };
    let silent = path == "/api/terminal/settings";
    let Ok(x) = read_body(body, silent) else { return broken_body() };
    let origin = || {
        let o = text_of(&x, "origin");
        if o.is_empty() {
            origin_header.unwrap_or("").to_string()
        } else {
            o
        }
    };
    let list = |k: &str| x.get(k).and_then(Value::as_array).cloned();
    let run = || -> Result<Reply, String> {
        Ok(match path {
            "/api/terminal/records/get" => {
                let Some(ids) = list("ids") else { return Ok(bad_request("idsは配列で送ってください。")) };
                ok_with(json!({"items": records(local_root, &ids)?}))
            }
            "/api/terminal/records/put" => {
                let Some(recs) = list("records") else { return Ok(bad_request("recordsは配列で送ってください。")) };
                let (stored, kept, refused) = put_records(local_root, &recs, now)?;
                note_origin(local_root, &origin(), stored, 0, now)?;
                ok_with(json!({"stored": stored, "kept": kept, "refused": refused}))
            }
            "/api/terminal/records/delete" => {
                let Some(ids) = list("ids") else { return Ok(bad_request("idsは配列で送ってください。")) };
                let n = delete_records(local_root, &ids, &text_of(&x, "deletedAt"), now)?;
                note_origin(local_root, &origin(), 0, 0, now)?;
                ok_with(json!({"deleted": n}))
            }
            _ => {
                let Some(map) = x.get("values").and_then(Value::as_object) else {
                    return Ok(bad_request("valuesは名前と値の組で送ってください。"));
                };
                let order = serde_json::from_slice::<Top>(body).ok().and_then(|t| t.values).map(|k| k.0).unwrap_or_default();
                let mut keys: Vec<&String> = order.iter().filter(|k| map.contains_key(*k)).collect();
                keys.extend(map.keys().filter(|k| !order.contains(k)));
                let pairs: Vec<(String, Value)> = keys.into_iter().map(|k| (k.clone(), map[k].clone())).collect();
                let rev = put_settings(local_root, &pairs)?;
                note_origin(local_root, &origin(), 0, map.len() as i64, now)?;
                ok_with(json!({"rev": rev}))
            }
        })
    };
    // Python の `api_guard` と同じ形: `{"error": "<文言>: <理由>"}`
    healing(local_root, run).unwrap_or_else(|e| Reply::json(500, &json!({"error": format!("{fail}: {e}")})))
}

fn post(ask: &Ask) -> Reply {
    let origin = ask.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("origin")).map(|(_, v)| v.as_str());
    post_in(&crate::paths::terminal_root(), ask.path, ask.body, origin, &now_iso())
}

pub fn records_get(ask: &Ask) -> Reply {
    post(ask)
}
pub fn records_put(ask: &Ask) -> Reply {
    post(ask)
}
pub fn records_delete(ask: &Ask) -> Reply {
    post(ask)
}
pub fn settings_put(ask: &Ask) -> Reply {
    post(ask)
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
        // ファイルがあっても表が無ければ空（控えを作る前）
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
    fn a_damaged_store_is_moved_aside_and_starts_again() {
        let d = dir();
        let read = || reply("x", Some(&d), index);
        for bad in [&b"not a database"[..], &[0u8; 8192][..]] {
            std::fs::write(store_path(&d), bad).unwrap();
            let r = read();
            assert_eq!((r.status, serde_json::from_slice::<Value>(&r.body).unwrap()), (200, json!({"ok": true, "items": []})));
            std::fs::write(store_path(&d), bad).unwrap();
            let body = json!({"records": [rec("R", &T(1), 1)], "origin": "o"}).to_string();
            let r = post_in(&d, "/api/terminal/records/put", body.as_bytes(), None, &T(2));
            assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
            assert!(String::from_utf8_lossy(&read().body).contains("\"R\""));
            assert_eq!(std::fs::read(d.join("terminal").join("terminal.sqlite3.broken")).unwrap(), bad, "壊れた物は捨てない");
        }
    }

    #[test]
    fn a_failure_is_a_500_with_the_python_message_shape() {
        let d = dir();
        let r = reply("端末の控えを読めませんでした", Some(&d), |_| Err(rusqlite::Error::InvalidQuery));
        assert_eq!(r.status, 500);
        let v: Value = serde_json::from_slice(&r.body).unwrap();
        assert!(v["error"].as_str().unwrap().starts_with("端末の控えを読めませんでした: "), "{v}");
        let r = reply("x", Some(&d), |_| Ok(json!([1])));
        assert_eq!(serde_json::from_slice::<Value>(&r.body).unwrap(), json!({"ok": true, "items": [1]}));
    }

    // ---- 書く側（§9.665）。Python との同じ答えは試験表（terminal_write）が見る。ここは決まりそのもの ----
    const T: fn(u32) -> String = |m| format!("2026-10-02T01:{m:02}:00.000Z");

    fn rec(id: &str, at: &str, extra: i64) -> Value {
        json!({"id": id, "updatedAt": at, "v": extra})
    }

    #[test]
    fn records_keep_only_the_newer_and_deletes_leave_a_mark() {
        let d = dir();
        let now = "NOW";
        assert_eq!(put_records(&d, &[rec("a", &T(10), 1), rec("b", &T(10), 1)], now).unwrap(), (2, 0, 0), "新しい記録は書く");
        assert_eq!(put_records(&d, &[rec("a", &T(9), 0), rec("a", &T(10), 0)], now).unwrap(), (0, 2, 0), "古い版・同じ版では上書きしない");
        assert_eq!(records(&d, &[json!("a")]).unwrap()[0]["record"]["v"], json!(1));
        assert_eq!(put_records(&d, &[rec("a", &T(11), 2)], now).unwrap(), (1, 0, 0));
        assert_eq!(
            put_records(&d, &[json!({"updatedAt": T(1)}), json!("x"), json!({"id": " "})], now).unwrap(),
            (0, 0, 0),
            "ID の無い行は飛ばす"
        );
        assert_eq!(delete_records(&d, &[json!("b")], &T(20), now).unwrap(), 1);
        assert_eq!(put_records(&d, &[rec("b", &T(15), 0)], now).unwrap(), (0, 0, 1), "消した後に届いた古い記録は受け付けない");
        assert_eq!(records(&d, &[json!("b")]).unwrap()[0]["record"], Value::Null, "消した記録は中身を持たない");
        assert_eq!(delete_records(&d, &[json!("b")], &T(5), now).unwrap(), 0, "前の削除より古い時刻で消し直しても印は動かない");
        assert_eq!(put_records(&d, &[rec("b", &T(25), 3)], now).unwrap(), (1, 0, 0), "消した後に作り直した新しい記録は受け付ける");
        assert_eq!(index(&d).unwrap().as_array().unwrap().iter().find(|x| x["id"] == "b").unwrap()["deletedAt"], json!(""));
        // 見出しは中身を運ばない・SQL の変数の上限（500）を超える数でも全部返す
        let many: Vec<Value> = (0..1200).map(|i| rec(&format!("m{i:04}"), &T(30), 0)).collect();
        put_records(&d, &many, now).unwrap();
        let ids: Vec<Value> = many.iter().map(|r| r["id"].clone()).chain([json!("nope")]).collect();
        assert_eq!(records(&d, &ids).unwrap().as_array().unwrap().len(), 1200);
    }

    #[test]
    fn settings_are_layered_by_name_and_numbered_in_the_order_sent() {
        let d = dir();
        let pairs = |v: &[(&str, Value)]| v.iter().map(|(k, x)| (k.to_string(), x.clone())).collect::<Vec<_>>();
        assert_eq!(put_settings(&d, &pairs(&[("zz", json!("1")), ("aa", json!("2"))])).unwrap(), 2);
        let s = settings(&d, 0).unwrap();
        assert_eq!((s["revs"]["zz"].clone(), s["revs"]["aa"].clone()), (json!(1), json!(2)), "送った順に番号を振る（名前順ではない）");
        assert_eq!(put_settings(&d, &pairs(&[("zz", json!("1"))])).unwrap(), 2, "同じ値では通し番号を進めない");
        let big = json!("x".repeat(MAX_SETTING_BYTES + 1));
        assert_eq!(put_settings(&d, &pairs(&[("aa", Value::Null), ("big", big), ("n", json!(5)), ("", json!("x"))])).unwrap(), 3);
        let s = settings(&d, 2).unwrap();
        assert_eq!(
            s["values"],
            json!({"aa": null}),
            "送った名前だけ重ね、消した名前は null で残る。大きすぎる値・文字列でない値・名前の無い値は捨てる"
        );
    }

    #[test]
    fn origins_count_what_each_screen_sent() {
        let d = dir();
        note_origin(&d, "http://x", 2, 0, "T1").unwrap();
        note_origin(&d, "http://x", 1, 3, "T2").unwrap();
        note_origin(&d, "", 9, 9, "T3").unwrap();
        let s = status(&d).unwrap();
        assert_eq!(s["origins"], json!([{"origin": "http://x", "first": "T1", "last": "T2", "records": 3, "settings": 3}]));
    }

    #[test]
    fn concurrent_writers_never_share_a_revision() {
        let d = dir();
        let hs: Vec<_> = (0..8)
            .map(|t| {
                let d = d.clone();
                std::thread::spawn(move || {
                    for i in 0..5 {
                        put_settings(&d, &[(format!("k{t}-{i}"), json!("v"))]).unwrap();
                    }
                })
            })
            .collect();
        hs.into_iter().for_each(|h| h.join().unwrap());
        let s = settings(&d, 0).unwrap();
        assert_eq!(s["rev"], json!(40));
        let mut revs: Vec<i64> = s["revs"].as_object().unwrap().values().map(|v| v.as_i64().unwrap()).collect();
        revs.sort();
        assert_eq!(revs, (1..=40).collect::<Vec<_>>());
    }

    #[test]
    fn what_rust_writes_is_the_shape_the_readers_and_python_made() {
        let d = dir();
        put_records(&d, &[rec("a", &T(1), 1)], "N").unwrap();
        let c = Connection::open(store_path(&d)).unwrap();
        let cols: Vec<String> = c
            .prepare("SELECT name FROM pragma_table_info('端末の測定記録')")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|x| x.unwrap())
            .collect();
        assert_eq!(cols, ["記録ID", "更新時刻ISO", "削除時刻ISO", "記録JSON", "控えた日時"]);
        assert_eq!(status(&d).unwrap()["records"], json!(1));
    }

    #[test]
    fn post_reads_the_body_like_python() {
        let d = dir();
        let go = |path: &str, body: &str| {
            let r = post_in(&d, path, body.as_bytes(), Some("http://hdr"), "NOW");
            (r.status, serde_json::from_slice::<Value>(&r.body).unwrap())
        };
        assert_eq!(go("/api/terminal/records/put", r#"{"records":[{"id":"a","updatedAt":"x"}]}"#).1["stored"], json!(1));
        assert_eq!(go("/api/terminal/records/get", r#"{"ids":["a"]}"#).1["items"][0]["id"], json!("a"));
        assert_eq!(go("/api/terminal/settings", "not json").0, 400, "設定は壊れた本文も空として読み、値の欄で断る");
        assert_eq!(go("/api/terminal/records/get", "not json").0, 400);
        assert_eq!(go("/api/terminal/records/get", "[1]").1["kind"], json!("bad_json"));
        // 名乗り（origin）は本文が先・無ければ見出しの Origin
        assert_eq!(go("/api/terminal/settings", r#"{"values":{"k":"v"}}"#).0, 200);
        assert_eq!(status(&d).unwrap()["origins"][0]["origin"], json!("http://hdr"));
    }
}
