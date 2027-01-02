//! 壊れた SQLite のファイルを見分け、脇へ逃がす（§9.903）。
//!
//! 使うのは**ほかの所から作り直せる物だけ**（端末の控え・共有のマスタの手元の写し）。壊れたまま持ち続けると、元は無事なのに
//! その PC だけがいつまでも使えない。作り直せない物（共有でないマスタ・測定の記録）は動かさず、読めないことを言う。

use crate::mirror_service::app_log;
use crate::mirror_state::Level;
use rusqlite::{Connection, ErrorCode, OpenFlags};
use std::path::{Path, PathBuf};

/// 中身が SQLite として壊れているか。無い・掴まれている・開く権限が無い・0バイト（まだ何も書いていない）は「壊れている」と言わない。
pub fn is_broken(p: &Path) -> bool {
    probe(p, OpenFlags::SQLITE_OPEN_READ_ONLY)
}

fn probe(p: &Path, how: OpenFlags) -> bool {
    if !p.is_file() {
        return false;
    }
    let read = || -> rusqlite::Result<String> {
        let c = Connection::open_with_flags(p, how | OpenFlags::SQLITE_OPEN_URI)?;
        c.busy_timeout(std::time::Duration::from_secs(10))?;
        c.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))
    };
    match read() {
        Ok(said) => !said.eq_ignore_ascii_case("ok"),
        Err(e) => matches!(e.sqlite_error_code(), Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt)),
    }
}

/// 書いている最中に止まった（停電・強制終了）ファイルを、書き始める前へ戻す（§9.908）。→ 戻したか。
///
/// 残った書きかけの控え（`-journal`）で戻すのは SQLite 自身だが、**書ける開き方で読んだときだけ**。読み取り専用では開けないままなので、
/// 読む側より先にここを通す。ほかの PC がいま書いている最中の控えは、SQLite が錠で見分けて触らない。
pub fn roll_back(p: &Path) -> bool {
    let journal = beside(p, "-journal");
    if !p.is_file() || !journal.is_file() {
        return false;
    }
    let read = || -> rusqlite::Result<i64> {
        let c = Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        c.busy_timeout(std::time::Duration::from_secs(2))?;
        c.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))
    };
    let got = read();
    let done = got.is_ok() && !journal.exists();
    if done {
        app_log(Level::Warning, &format!("書いている最中に止まったファイルを、書き始める前へ戻しました: {}", p.display()));
    } else if let Err(e) = got {
        app_log(Level::Warning, &format!("書きかけの控えが残っていますが、まだ戻せません（{e}）: {}", p.display()));
    }
    done
}

fn beside(p: &Path, tail: &str) -> PathBuf {
    let mut n = p.as_os_str().to_os_string();
    n.push(tail);
    PathBuf::from(n)
}

/// 壊れていれば `<名前>.broken` へ逃がす（消さない・1世代）。逃がせたら true。
/// 書きかけの控え（`-journal` など）も一緒に動かす——残すと、作り直した新しいファイルへ前の書きかけが当たる。
pub fn set_aside(p: &Path, what: &str) -> bool {
    // 手元の物なので書ける開き方で見る。読み取り専用だと、書きかけの控えが残っているとき中身まで見られない
    if !probe(p, OpenFlags::SQLITE_OPEN_READ_WRITE) {
        return false;
    }
    let to = beside(p, ".broken");
    if let Err(e) = crate::atomic_io::replace(p, &to, crate::atomic_io::DEFAULT_BUDGET_SEC) {
        app_log(Level::Warning, &format!("{what}が壊れていますが、脇へ移せません（{e}）: {}", p.display()));
        return false;
    }
    for tail in ["-journal", "-wal", "-shm"] {
        let (from, to) = (beside(p, tail), beside(&to, tail));
        crate::atomic_io::unlink(&to, 1.0, true);
        if from.exists() && std::fs::rename(&from, &to).is_err() {
            crate::atomic_io::unlink(&from, 1.0, true);
        }
    }
    app_log(Level::Warning, &format!("{what}が壊れていたので、脇へ移して作り直します（壊れた物: {}）", to.display()));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_damaged_file_is_moved_and_its_journal_goes_with_it() {
        let d = std::env::temp_dir().join(format!("wl-broken-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("a.sqlite3");
        assert!(!set_aside(&p, "試験"), "無い物");
        std::fs::write(&p, b"").unwrap();
        assert!(!set_aside(&p, "試験"), "0バイトは空の DB");
        let c = Connection::open(&p).unwrap();
        c.execute_batch("CREATE TABLE t(a); INSERT INTO t SELECT hex(randomblob(900)) FROM (SELECT 1 UNION SELECT 2 UNION SELECT 3 UNION SELECT 4 UNION SELECT 5)")
            .unwrap();
        c.execute_batch("BEGIN EXCLUSIVE").unwrap();
        c.execute_batch("ROLLBACK").unwrap();
        assert!(!set_aside(&p, "試験"), "無事な物");
        drop(c);
        let whole = std::fs::read(&p).unwrap();
        for bad in [vec![0u8; whole.len()], whole[..whole.len() / 2].to_vec()] {
            std::fs::write(&p, &bad).unwrap();
            std::fs::write(d.join("a.sqlite3-journal"), b"x").unwrap();
            assert!(set_aside(&p, "試験"), "壊れた物（{} バイト）", bad.len());
            assert!(!p.exists() && !d.join("a.sqlite3-journal").exists());
            assert_eq!(std::fs::read(d.join("a.sqlite3.broken")).unwrap(), bad, "中身は捨てない");
        }
        std::fs::remove_dir_all(&d).ok();
    }
}
