//! 測定データ（この端末の records.sqlite3）の閲覧用の複製（§9.777・`records_export.py` の移し先）。
//!
//! パス設定の `records_backup_export_path` があるときだけ動く。書き手（`records_store` の口）が保存・削除のたびに
//! `mark_dirty()` を呼び、背景の糸が間隔ごとに、変化があれば SQLite のオンラインバックアップで丸ごと写す
//! （ファイルのコピーは、書いている最中だと壊れた写しになり得る）。複製が遅い・失敗するあいだも保存は待たせない。
//! 測定データを共有へ設備ごとに置く設定（`records_share_dir`）があるときは、役目を終えて写さない（§9.258）。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;
use std::time::Duration;

use rusqlite::backup::{Backup, StepResult};
use rusqlite::{Connection, OpenFlags};

use crate::mirror_service::{app_log, service};
use crate::mirror_state::Level;
use crate::{datasource, master, paths};

/// 見に行く間隔の既定と下限（秒）。既定は `backend/config.py` の `RECORDS_BACKUP_EXPORT_INTERVAL_SEC`。
const DEFAULT_INTERVAL_SEC: u64 = 600;
const MIN_INTERVAL_SEC: u64 = 30;
/// 相手が使用中のあいだ待つ回数と間隔（合わせて10秒。超えたら次の回でやり直す）。
const BUSY_TRIES: u32 = 40;
const BUSY_WAIT: Duration = Duration::from_millis(250);

static DIRTY: AtomicBool = AtomicBool::new(false);
static WORKER: Once = Once::new();
static RETIRED_SAID: Once = Once::new();

/// 設定の字から間隔を決める。数として読めなければ既定・下限は30秒。
fn interval_of(raw: Option<&str>) -> Duration {
    let n = raw.and_then(|s| s.trim().parse::<i64>().ok()).filter(|n| *n != 0);
    Duration::from_secs(n.map_or(DEFAULT_INTERVAL_SEC, |n| n.max(MIN_INTERVAL_SEC as i64) as u64))
}

/// 見に行くたびに読み直す（画面で変えたら次の回から効く）。
fn interval() -> Duration {
    let raw = crate::env::root().and_then(|root| {
        let c = master::path_config(root, &paths::std_env);
        master::path_config_value(&c, "records_backup_export_interval_sec")
    });
    interval_of(raw.as_deref())
}

/// 写す先。設定していなければ `None`。共有へ設備ごとに置く設定があるときも `None`（理由を1回だけ記録へ）。
fn destination() -> Option<PathBuf> {
    let cfg = &datasource::dbs()?.cfg;
    let path = |k: &str| cfg.get(k).and_then(|v| v.as_str()).filter(|v| !v.is_empty()).map(PathBuf::from);
    let to = path("records_backup_export_path")?;
    if let Some(share) = path("records_share_dir") {
        RETIRED_SAID.call_once(|| {
            app_log(Level::Info, &format!("閲覧用複製は行いません: 測定データは設備ごとに共有へ置く設定です（{}）。", share.display()))
        });
        return None;
    }
    Some(to)
}

/// 書き込みに成功した後に呼ぶ。次の回で複製される（写す先が無ければ何もしない）。
pub fn mark_dirty() {
    if destination().is_none() {
        return;
    }
    DIRTY.store(true, Ordering::SeqCst);
    WORKER.call_once(|| {
        let spawned = std::thread::Builder::new().name("records-export".into()).spawn(|| loop {
            std::thread::sleep(interval());
            run_once();
        });
        if let Err(e) = spawned {
            app_log(Level::Warning, &format!("閲覧用複製の背景処理を始められません: {e}"));
        }
    });
}

/// 変化があれば1回写す。失敗したら次の回でまた試みる。
fn run_once() {
    if !DIRTY.swap(false, Ordering::SeqCst) {
        return;
    }
    let (Some(to), Some(root)) = (destination(), crate::env::root()) else {
        return;
    };
    match copy(&crate::plan_live::meas_db(root), &to) {
        // この端末が書いた先は覚える（§9.268・自分で作った複製は実物から読む）
        Ok(()) => service().note_written(&to.to_string_lossy()),
        Err(e) => {
            app_log(Level::Warning, &format!("測定データバックアップの複製に失敗しました({}): {e}", to.display()));
            DIRTY.store(true, Ordering::SeqCst);
        }
    }
}

/// `from` の中身を丸ごと `to` へ写す（置き場が無ければ作る）。
fn copy(from: &Path, to: &Path) -> Result<(), String> {
    if !from.exists() {
        return Err(format!("元のファイルがありません: {}", from.display()));
    }
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = |e: rusqlite::Error| e.to_string();
    let src = Connection::open_with_flags(from, OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(text)?;
    let mut dst = Connection::open(to).map_err(text)?;
    src.busy_timeout(Duration::from_secs(5)).map_err(text)?;
    dst.busy_timeout(Duration::from_secs(5)).map_err(text)?;
    let backup = Backup::new(&src, &mut dst).map_err(text)?;
    for _ in 0..BUSY_TRIES {
        match backup.step(-1).map_err(text)? {
            StepResult::Done => return Ok(()),
            _ => std::thread::sleep(BUSY_WAIT),
        }
    }
    Err("相手が使用中のため写し終えられませんでした".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wl-export-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn rows(p: &Path) -> Vec<String> {
        let c = Connection::open(p).unwrap();
        let mut q = c.prepare("SELECT v FROM t ORDER BY v").unwrap();
        let out = q.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        out
    }

    #[test]
    fn interval_is_read_like_python() {
        let secs = |s: Option<&str>| interval_of(s).as_secs();
        assert_eq!(secs(None), 600);
        assert_eq!(secs(Some("")), 600);
        assert_eq!(secs(Some("abc")), 600);
        assert_eq!(secs(Some("0")), 600);
        assert_eq!(secs(Some(" 45 ")), 45);
        assert_eq!(secs(Some("5")), 30);
        assert_eq!(secs(Some("-5")), 30);
    }

    #[test]
    fn copy_replaces_the_destination_and_makes_the_folder() {
        let d = dir("copy");
        let (from, to) = (d.join("records.sqlite3"), d.join("deep/er/records.sqlite3"));
        let c = Connection::open(&from).unwrap();
        c.execute_batch("CREATE TABLE t(v TEXT); INSERT INTO t VALUES ('a'),('b')").unwrap();
        copy(&from, &to).unwrap();
        assert_eq!(rows(&to), ["a", "b"]);
        // 元で消した行は、写し直すと複製からも消える（中身ごと入れ替わる）
        c.execute("DELETE FROM t WHERE v='a'", []).unwrap();
        copy(&from, &to).unwrap();
        assert_eq!(rows(&to), ["b"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn copy_without_a_source_fails_and_writes_nothing() {
        let d = dir("nosrc");
        let to = d.join("out.sqlite3");
        assert!(copy(&d.join("none.sqlite3"), &to).is_err());
        assert!(!to.exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
