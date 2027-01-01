//! 開いている間は置き換え・削除を拒む OS（Windows）への備え（`backend/atomic_io.py` の置き換え・削除・共有の読み開きの写し・§9.650）。
//!
//! 一時的な失敗（読み手が掴んでいる・同期ソフトが触っている）は、予算いっぱいまで間を伸ばしながらやり直す。
//! 本物の失敗（権限・存在しない）は隠さない。**削除は後始末なので例外にしない**（消せなければ偽を返し、次の周回で試す）。

use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub const DEFAULT_BUDGET_SEC: f64 = 5.0;
const FIRST_DELAY_SEC: f64 = 0.05;
const MAX_DELAY_SEC: f64 = 0.5;

/// 待てば直る見込みのある失敗か。Windows は 5（拒否）・32/33（使用中）・1224（開かれている）、POSIX は EBUSY・ETXTBSY
/// （EACCES は入れない——本物の権限エラーを隠すため）。
pub fn is_transient(e: &io::Error) -> bool {
    #[cfg(windows)]
    {
        matches!(e.raw_os_error(), Some(5 | 32 | 33 | 1224))
    }
    #[cfg(not(windows))]
    {
        matches!(e.kind(), io::ErrorKind::ResourceBusy | io::ErrorKind::ExecutableFileBusy)
    }
}

/// 0.05 → 0.1 → 0.2 → 0.4 → 0.5… と伸ばしながら予算を使い切るまでの待ち。少し散らす（複数の PC が揃って再試行して揃って失敗しない）。
fn delays(budget_sec: f64) -> Vec<f64> {
    let (mut out, mut waited, mut delay) = (Vec::new(), 0.0, FIRST_DELAY_SEC);
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    let mut n = 0u32;
    while waited < budget_sec {
        let d: f64 = delay.min(MAX_DELAY_SEC).min(budget_sec - waited);
        n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345 ^ seed);
        out.push(d + d * 0.25 * f64::from(n >> 8) / f64::from(1u32 << 24));
        waited += d;
        delay *= 2.0;
    }
    out
}

/// `os.replace(src, dst)`。一時的な失敗なら予算いっぱいまでやり直し、成功したら何回目で通ったか（0＝1回目）を返す。
/// 予算を使い切っても駄目なら最後の失敗をそのまま返す（握り潰すと呼び出し側が「置き換えたつもり」で先へ進む）。
pub fn replace(src: &Path, dst: &Path, budget_sec: f64) -> io::Result<u32> {
    let mut attempt = 0;
    for d in delays(budget_sec) {
        match std::fs::rename(src, dst) {
            Ok(()) => return Ok(attempt),
            Err(e) if !is_transient(&e) => return Err(e),
            Err(_) => attempt += 1,
        }
        std::thread::sleep(Duration::from_secs_f64(d));
    }
    std::fs::rename(src, dst).map(|()| attempt) // 予算切れ。待ち終わった直後に空いていることがある
}

/// 中身をディスクへ書き切る。**名前を変える前に呼ぶ**: 名前の付け替えは先にディスクへ残るので、書き切らずに変えると、
/// 直後の停電で「名前は新しく、中身は空（0の並び）」のファイルになる（§9.901）。読み取り専用の物は書き切れないので、そのままにする。
pub fn flush(path: &Path) -> io::Result<()> {
    let once = || match std::fs::OpenOptions::new().write(true).open(path) {
        Ok(f) => f.sync_all(), // Windows は書ける開き方でないと書き切れない
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Ok(()),
        Err(e) => Err(e),
    };
    // 書いた直後の物を、ウイルス対策の検査が一瞬掴むことがある
    for d in delays(DEFAULT_BUDGET_SEC) {
        match once() {
            Err(e) if is_transient(&e) => std::thread::sleep(Duration::from_secs_f64(d)),
            r => return r,
        }
    }
    once()
}

/// 作り直せないファイルを置く1か所: 途中のファイルへ書く → 書き切る → 名前を変える。失敗したら前の中身のまま、途中の物を残さない。
pub fn put_with(dst: &Path, write: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
    static TURN: AtomicU64 = AtomicU64::new(0); // 同じ物を2つの糸が同時に置いても、途中のファイルを取り合わない
    let name = dst.file_name().unwrap_or_default().to_string_lossy();
    let tmp = dst.with_file_name(format!("{name}.{}-{}.tmp", std::process::id(), TURN.fetch_add(1, Ordering::Relaxed)));
    let done = write(&tmp).and_then(|()| flush(&tmp)).and_then(|()| replace(&tmp, dst, DEFAULT_BUDGET_SEC).map(drop));
    if done.is_err() {
        unlink(&tmp, 0.0, true);
    }
    done
}

/// [`put_with`] の中身を渡す形。
pub fn put(dst: &Path, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    put_with(dst, |tmp| std::fs::write(tmp, bytes))
}

/// `Path.unlink()`。消せたら真。消せなくても**例外は投げない**（後始末）。無いものは `missing_ok` を返す。
pub fn unlink(path: &Path, budget_sec: f64, missing_ok: bool) -> bool {
    let once = || match std::fs::remove_file(path) {
        Ok(()) => Some(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Some(missing_ok),
        Err(e) if !is_transient(&e) => Some(false),
        Err(_) => None,
    };
    for d in delays(budget_sec) {
        if let Some(r) = once() {
            return r;
        }
        std::thread::sleep(Duration::from_secs_f64(d));
    }
    once().unwrap_or(false)
}

/// 読むために開く。**Windows では、開いている間も書き手が置き換えられる開き方**（`FILE_SHARE_DELETE` まで許す）にする。
pub fn open_shared_read(path: &Path) -> io::Result<File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const SHARE_ALL: u32 = 0x1 | 0x2 | 0x4; // FILE_SHARE_READ | WRITE | DELETE
        const SEQUENTIAL: u32 = 0x0800_0000; // FILE_FLAG_SEQUENTIAL_SCAN
        std::fs::OpenOptions::new().read(true).share_mode(SHARE_ALL).custom_flags(SEQUENTIAL).open(path)
    }
    #[cfg(not(windows))]
    {
        File::open(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_is_spent_and_not_exceeded_much() {
        let d = delays(0.5);
        let total: f64 = d.iter().sum();
        assert!(d.len() >= 3 && (0.5..0.7).contains(&total), "{d:?}");
    }

    /// Windows は、開いているファイルを置き換えさせない（§9.108）。掴まれている間は待ち、離したら通る。
    #[cfg(windows)]
    #[test]
    fn waits_while_someone_holds_the_target() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("wl-atomic-held-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a"), dir.join("b"));
        std::fs::write(&a, b"new").unwrap();
        std::fs::write(&b, b"old").unwrap();
        let hold = || File::options().read(true).share_mode(1).open(&b).unwrap(); // 読むのは許し、置き換えと削除は許さない
        let held = hold();
        let e = replace(&a, &b, 0.3).unwrap_err();
        assert!(is_transient(&e), "掴まれているのは待てば直る失敗: {e:?}");
        assert_eq!(std::fs::read(&b).unwrap(), b"old");
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            drop(held);
        });
        assert!(replace(&a, &b, 5.0).unwrap() > 0, "離されたら通る");
        t.join().unwrap();
        assert_eq!(std::fs::read(&b).unwrap(), b"new");
        // 書き切るのも、掴まれている間は待つ（書く開き方を許さない掴み方）
        let held = hold();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            drop(held);
        });
        flush(&b).unwrap();
        t.join().unwrap();
        let held = hold();
        assert!(!unlink(&b, 0.2, true), "消せなくても止まらずに偽を返す");
        drop(held);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 置けたら中身は丸ごと新しく、置けなければ前のまま。どちらでも途中のファイルを残さない。
    #[test]
    fn put_leaves_either_the_old_or_the_whole_new_file() {
        let dir = std::env::temp_dir().join(format!("wl-atomic-put-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let at = dir.join("local.json");
        put(&at, "old").unwrap();
        put(&at, "new").unwrap();
        assert_eq!(std::fs::read(&at).unwrap(), b"new");
        let cut = put_with(&at, |tmp| std::fs::write(tmp, "ha").and(Err(io::Error::other("途中で切れた"))));
        assert!(cut.is_err() && std::fs::read(&at).unwrap() == b"new");
        // 読み取り専用の物を写しても、置くのを断らない（書き切れないだけ）
        put_with(&at, |tmp| {
            std::fs::write(tmp, "ro")?;
            let mut p = std::fs::metadata(tmp)?.permissions();
            p.set_readonly(true);
            std::fs::set_permissions(tmp, p)
        })
        .unwrap();
        assert_eq!(std::fs::read(&at).unwrap(), b"ro");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "途中のファイルが残っている");
        assert!(flush(&dir.join("none")).is_err(), "無いものを書き切れたと言わない");
        #[cfg(windows)]
        {
            let mut p = std::fs::metadata(&at).unwrap().permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            p.set_readonly(false); // Windows は読み取り専用のままだと消せない
            std::fs::set_permissions(&at, p).unwrap();
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn replace_and_unlink_work_and_do_not_hide_real_errors() {
        let dir = std::env::temp_dir().join(format!("wl-atomic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a"), dir.join("b"));
        std::fs::write(&a, b"x").unwrap();
        assert_eq!(replace(&a, &b, 1.0).unwrap(), 0);
        assert!(replace(&a, &b, 0.2).is_err()); // 元が無い＝本物の失敗
        assert!(unlink(&b, 0.2, true) && unlink(&b, 0.2, true) && !unlink(&b, 0.2, false));
        std::fs::remove_dir_all(&dir).ok();
    }
}
