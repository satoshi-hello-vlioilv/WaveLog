//! 共有の予定を手元の作業コピー（写し）へ取り直す（`backend/schedule_sync.fetch_snapshot` のファイルの上の仕事・§9.726）。
//!
//! 共有の SQLite をバックアップ API で一時ファイルへ写し、中身を検めてから手元の写しにする。置き換えられない（読んでいる
//! 最中・Windows）ときは中身を写し込む。取れなかったときは前に取れていた写しへ倒す（古いと断って返す）。
//! **共有の元は読むだけ**（共有へ書くのは書込サイクルの押し出し）。見張りの状態（いつ確かめたか・休み）は呼び手が持つ。
//! どこが共有でどこが手元の写しかは呼び手が渡す（設定の読み出しまで移すのは次の小段）。

use crate::master_cycle::{copy_db, verify};
use crate::{atomic_io, schedule_repo};
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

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

pub(crate) fn open_ro(p: &Path) -> rusqlite::Result<Connection> {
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

/// 番が来なかったときの断り。
pub const BUSY: &str = "共有の予定を読み直している最中のため、いまは進められません。少し待ってからもう一度どうぞ。";

/// 順番を待つ上限。頼んだ側は12秒で諦めるので、それより長く並ばせない。
const TURN: Duration = Duration::from_secs(5);

/// 手元の写しを置き換える・書き換える番（§9.826）。同じ端末の中で1人ずつ——書込サイクルは始めから共有へ押し出すまで、
/// 読み直し（見張り・画面の読み）は共有から写し終えるまで持つ。持たずに置き換えると、書いた行が古い写しと一緒に消える。
/// [`TURN`] 待っても来なければ `None`。**見張りの状態（`schedule_watch::with`）を借りる前に取る**（逆に取ると互いに待つ）。
pub fn turn() -> Option<MutexGuard<'static, ()>> {
    static ONE: Mutex<()> = Mutex::new(());
    let end = Instant::now() + TURN;
    loop {
        match ONE.try_lock() {
            Ok(g) => return Some(g),
            Err(TryLockError::Poisoned(e)) => return Some(e.into_inner()),
            Err(_) if Instant::now() >= end => return None,
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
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
            Ok(false) => last_error = Some("取得結果が壊れていました(整合性チェック失敗・同期の途中かもしれません)".into()),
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

/// 共有の改訂番号（読めなければ理由）。表が1つも無いファイル（0バイト＝同期の途中）は SQLite には空の正しい DB に見えるので、
/// 「版0」と読まずに理由を返す（[`fetch`] が写さないのと同じ決まり）。
pub fn shared_revision(shared: &Path) -> Result<i64, String> {
    let c = open_ro(shared).map_err(|e| e.to_string())?;
    let tables: i64 = c.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    if tables == 0 {
        return Err("共有の予定に表がありません（同期の途中かもしれません）".into());
    }
    Ok(schedule_repo::revision_of(&c))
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
    /// 0バイトの共有（同期・書き換えの途中）は SQLite には「空の正しい DB」に見える。写すと予定が全部消えて見え、
    /// 次の書込が空の予定で共有を上書きする。
    #[test]
    fn a_shared_file_without_a_table_never_replaces_the_cache() {
        let d = scratch("zero");
        let (shared, cache) = (d.join("schedule.sqlite3"), d.join("cache.sqlite3"));
        std::fs::write(&shared, b"").unwrap();
        assert!(matches!(fetch(&shared, &cache, "t0", "now"), Err(Unavailable(_))), "前の写しも無ければ読めないと言う");
        make_shared(&cache, 9);
        assert!(matches!(fetch(&shared, &cache, "t1", "now"), Ok(Outcome::Stale { .. })));
        assert_eq!(local_revision(&cache), Some(9), "前の写しを空で置き換えない");
        std::fs::remove_dir_all(&d).ok();
    }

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
