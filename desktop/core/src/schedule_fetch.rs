//! 共有の予定を手元の作業コピー（写し）へ取り直す（`backend/schedule_sync.fetch_snapshot` のファイルの上の仕事・§9.726）。
//!
//! 共有の SQLite をバックアップ API で一時ファイルへ写し、中身を検めてから手元の写しにする。置き換えられない（読んでいる
//! 最中・Windows）ときは中身を写し込む。取れなかったときは前に取れていた写しへ倒す（古いと断って返す）。
//! **共有の元は読むだけ**（共有へ書くのは書込サイクルの押し出し）。見張りの状態（いつ確かめたか・休み）は呼び手が持つ。
//! どこが共有でどこが手元の写しかは呼び手が渡す（設定の読み出しまで移すのは次の小段）。

use crate::master_cycle::{copy_db, verify};
use crate::{atomic_io, schedule_repo, Ask, Reply};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// 手元の写しを置き換える粘りの予算（尽きたら中身を写し込むので、長く粘る意味は無い）。
const REPLACE_BUDGET_SEC: f64 = 1.0;
const META_TABLE: &str = "スケジュールメタ";

/// 取り直しの結果。
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// 共有から取り直せた（手元の写しの改訂番号）。
    Fresh { revision: i64 },
    /// 共有がまだ無い（初回）。空の写しを用意した。
    Empty,
    /// 取れなかったので前の写しを使う（理由）。
    Stale { reason: String },
}

/// 取れず、使える写しも無い（画面へそのまま出す文）。
#[derive(Debug, PartialEq, Eq)]
pub struct Unavailable(pub String);

fn open_ro(p: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI)
}

/// 手元の写しの改訂番号（開けなければ `None`）。
pub fn local_revision(cache: &Path) -> Option<i64> {
    if !cache.exists() {
        return None;
    }
    open_ro(cache).ok().map(|c| schedule_repo::revision_of(&c))
}

/// 空の写しを作る（改訂番号 0 のメタ表だけ）。
pub fn create_empty(cache: &Path, now: &str) -> rusqlite::Result<()> {
    let c = Connection::open(cache)?;
    c.execute(
        &format!("CREATE TABLE IF NOT EXISTS [{META_TABLE}] ([改訂番号] INTEGER, [最終更新者ID] TEXT, [最終更新日時] DATETIME)"),
        [],
    )?;
    let n: i64 = c.query_row(&format!("SELECT count(*) FROM [{META_TABLE}]"), [], |r| r.get(0))?;
    if n == 0 {
        c.execute(&format!("INSERT INTO [{META_TABLE}] ([改訂番号],[最終更新者ID],[最終更新日時]) VALUES (0,'',?)"), [now])?;
    }
    Ok(())
}

/// 検め済みの一時ファイルを手元の写しにする（置き換え→だめなら中身を写し込む）。
fn settle(tmp: &Path, cache: &Path) -> Result<(), String> {
    settle_with(tmp, cache, &|a, b| atomic_io::replace(a, b, REPLACE_BUDGET_SEC).map(|_| ()))
}

/// 置き換えの道を渡せる形（Windows の「開いているので置き換えられない」を試験で作るため）。
fn settle_with(tmp: &Path, cache: &Path, replace: &dyn Fn(&Path, &Path) -> std::io::Result<()>) -> Result<(), String> {
    match replace(tmp, cache) {
        Ok(_) => Ok(()),
        Err(e) if atomic_io::is_transient(&e) => copy_db(tmp, cache).map_err(|f| f.to_string()),
        Err(e) => Err(e.to_string()),
    }
}

/// 取り直す。`tag` は一時ファイル名を呼び出しごとに変える字（同時の取り直しが取り合わない）、`now` は空の写しの更新日時の字。
pub fn fetch(shared: &Path, cache: &Path, tag: &str, now: &str) -> Result<Outcome, Unavailable> {
    if shared.is_dir() {
        // 共有フォルダそのものを指している（ファイル名の付け忘れ）。SQLite の汎用エラーでは原因が伝わらない
        return Err(Unavailable(format!(
            "schedule_share_pathがフォルダを指しています({})。schedule.sqlite3のようにファイル名まで指定してください(ファイル自体は未作成でも構いません。最初の書込み時に自動作成されます)。",
            shared.display()
        )));
    }
    if let Some(dir) = cache.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let last_error: Option<String>;
    if shared.try_exists().unwrap_or(true) {
        let tmp = tmp_name(cache, tag);
        let got = copy_db(shared, &tmp).map_err(|f| f.to_string()).and_then(|()| {
            if verify(&tmp) {
                settle(&tmp, cache).map(|()| true)
            } else {
                Ok(false)
            }
        });
        let _ = atomic_io::unlink(&tmp, 1.0, true);
        match got {
            Ok(true) => return Ok(Outcome::Fresh { revision: local_revision(cache).unwrap_or(0) }),
            Ok(false) => last_error = Some("取得結果が壊れていました(整合性チェック失敗)".into()),
            Err(e) => last_error = Some(e),
        }
    } else {
        // 共有がまだ無い（初回）。空の写しを新しく作る
        if !cache.exists() {
            create_empty(cache, now).map_err(|e| Unavailable(e.to_string()))?;
        }
        return Ok(Outcome::Empty);
    }
    if cache.exists() && verify(cache) {
        return Ok(Outcome::Stale { reason: last_error.unwrap_or_default() });
    }
    let detail = match &last_error {
        Some(e) => format!("({}: {e})", shared.display()),
        None => format!("({})", shared.display()),
    };
    Err(Unavailable(format!("共有データを取得できず、有効なローカルキャッシュもありません{detail}。")))
}

/// `schedule_cache.fetch.<tag>.tmp`（Python の `with_suffix('.fetch.<tag>.tmp')` と同じ名前）。
fn tmp_name(cache: &Path, tag: &str) -> PathBuf {
    let stem = cache.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    cache.with_file_name(format!("{stem}.fetch.{tag}.tmp"))
}

fn body(ask: &Ask) -> Value {
    serde_json::from_slice(ask.body).unwrap_or(Value::Null)
}

fn text(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

/// 口 `POST /__core/schedule/fetch`（`{shared, cache}`）。答え: `{ok:true, kind:"fresh"|"empty"|"stale", revision?, reason?}`
/// か `{ok:false, kind:"unavailable", text}`。
pub fn fetch_post(ask: &Ask) -> Reply {
    let b = body(ask);
    let (shared, cache) = (text(&b, "shared"), text(&b, "cache"));
    if shared.is_empty() || cache.is_empty() {
        return crate::error_reply(400, "bad_request", "shared と cache が要ります。");
    }
    let tag = crate::master_service::new_token();
    let now = chrono::Local::now().naive_local().format("%Y-%m-%d %H:%M:%S%.6f").to_string();
    let v = match fetch(Path::new(&shared), Path::new(&cache), &tag, &now) {
        Ok(Outcome::Fresh { revision }) => json!({"ok": true, "kind": "fresh", "revision": revision}),
        Ok(Outcome::Empty) => json!({"ok": true, "kind": "empty", "revision": 0}),
        Ok(Outcome::Stale { reason }) => json!({"ok": true, "kind": "stale", "reason": reason}),
        Err(Unavailable(t)) => json!({"ok": false, "kind": "unavailable", "text": t}),
    };
    Reply::json(200, &v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wl-fetch-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn make_shared(p: &Path, rev: i64) {
        let c = Connection::open(p).unwrap();
        c.execute(&format!("CREATE TABLE [{META_TABLE}] ([改訂番号] INTEGER, [最終更新者ID] TEXT, [最終更新日時] DATETIME)"), []).unwrap();
        c.execute(&format!("INSERT INTO [{META_TABLE}] VALUES (?, 'u', 'x')"), [rev]).unwrap();
        c.execute("CREATE TABLE t (a TEXT)", []).unwrap();
    }

    #[test]
    fn a_shared_file_becomes_the_cache_and_a_missing_one_makes_an_empty_cache() {
        let d = scratch("a");
        let (shared, cache) = (d.join("share").join("schedule.sqlite3"), d.join("work").join("schedule_cache.sqlite3"));
        // 共有が無い（初回）: 空の写し・改訂番号 0
        std::fs::create_dir_all(shared.parent().unwrap()).unwrap();
        assert_eq!(fetch(&shared, &cache, "t1", "2026-01-01 00:00:00").unwrap(), Outcome::Empty);
        assert_eq!(local_revision(&cache), Some(0));
        // 共有が出来たら取り直せる・一時ファイルは残らない
        make_shared(&shared, 7);
        assert_eq!(fetch(&shared, &cache, "t2", "x").unwrap(), Outcome::Fresh { revision: 7 });
        assert_eq!(local_revision(&cache), Some(7));
        let left: Vec<_> = std::fs::read_dir(cache.parent().unwrap()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left.len(), 1, "{left:?}");
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_broken_shared_file_falls_back_to_the_previous_cache_or_says_so() {
        let d = scratch("b");
        let (shared, cache) = (d.join("share.sqlite3"), d.join("cache.sqlite3"));
        make_shared(&shared, 3);
        assert!(matches!(fetch(&shared, &cache, "t1", "x"), Ok(Outcome::Fresh { revision: 3 })));
        std::fs::write(&shared, b"this is not a database at all, just text padding.....................").unwrap();
        // 前の写しが有る→古いと断って使う
        assert!(matches!(fetch(&shared, &cache, "t2", "x"), Ok(Outcome::Stale { .. })));
        assert_eq!(local_revision(&cache), Some(3));
        // 写しも無い→画面へ出す文（共有の場所と理由つき）
        std::fs::remove_file(&cache).unwrap();
        let Err(Unavailable(t)) = fetch(&shared, &cache, "t3", "x") else { panic!("使える写しが無いのに通った") };
        assert!(t.starts_with("共有データを取得できず、有効なローカルキャッシュもありません("), "{t}");
        assert!(t.contains(&shared.display().to_string()), "{t}");
        std::fs::remove_dir_all(&d).ok();
    }

    /// 読んでいる最中で置き換えられない（Windows の WinError 5 相当）ときは、中身を写し込んで通る。本物の失敗は隠さない。
    #[test]
    fn a_cache_that_cannot_be_replaced_gets_the_contents_written_in() {
        let d = scratch("d");
        let (shared, cache, tmp) = (d.join("s.sqlite3"), d.join("cache.sqlite3"), d.join("tmp.sqlite3"));
        make_shared(&shared, 9);
        make_shared(&cache, 1);
        copy_db(&shared, &tmp).unwrap();
        // 待てば直る失敗（Windows は使用中の番号・POSIX は ResourceBusy）。OS ごとの見分け方は atomic_io::is_transient
        let transient = || {
            if cfg!(windows) {
                std::io::Error::from_raw_os_error(32)
            } else {
                std::io::Error::from(std::io::ErrorKind::ResourceBusy)
            }
        };
        let busy = |_: &Path, _: &Path| Err(transient());
        assert_eq!(settle_with(&tmp, &cache, &busy), Ok(()));
        assert_eq!(local_revision(&cache), Some(9));
        let denied = |_: &Path, _: &Path| Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        assert!(settle_with(&tmp, &cache, &denied).is_err());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_folder_is_refused_with_the_fix() {
        let d = scratch("c");
        let Err(Unavailable(t)) = fetch(&d, &d.join("cache.sqlite3"), "t", "x") else { panic!("フォルダが通った") };
        assert!(t.contains("フォルダを指しています") && t.contains("ファイル名まで指定してください"), "{t}");
        std::fs::remove_dir_all(&d).ok();
    }
}
