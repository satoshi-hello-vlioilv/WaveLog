//! ログのファイル（`logs_dir()` の `app.log`・`launcher.log`）を**短くする・世代を送るただ1か所**（§9.802）。
//!
//! 足す（[`write`]）のも**1件ごとに開いて足して閉じる**——
//! 開いたまま持つと、Windows ではその間だれも名前を変えられず、世代を送れない。
//! 世代を送る・短くするとき、前の版のアプリが書いている一瞬に当たったら、置き換えは少し待ってやり直す（`atomic_io::replace`）。
//!
//! 短くするときは、読んでから書くまでのあいだに相手が足したぶんを後ろへ継ぎ足す（消す操作で、いま起きた失敗を落とさない）。

use crate::{atomic_io, paths};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

/// 1本の大きさの上限。越えたら世代を送る。
pub const MAX_BYTES: u64 = 1_000_000;
/// 残す世代の数（`.1` が1つ前）。
pub const BACKUPS: u32 = 3;
const WAIT_SEC: f64 = 1.0;

/// この exe の中で、足す・送る・短くするを重ねない。
fn gate() -> MutexGuard<'static, ()> {
    static GATE: Mutex<()> = Mutex::new(());
    GATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn back(file: &Path, n: u32) -> PathBuf {
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{n}"));
    file.with_file_name(name)
}

fn size_of(file: &Path) -> u64 {
    std::fs::metadata(file).map_or(0, |m| m.len())
}

/// 世代を送る（`.3` を捨て、`.2`→`.3`、`.1`→`.2`、いまの1本→`.1`）。いまの1本は空で始める。
fn roll_inner(file: &Path) -> io::Result<()> {
    for n in (1..BACKUPS).rev() {
        let from = back(file, n);
        if from.exists() {
            atomic_io::replace(&from, &back(file, n + 1), WAIT_SEC)?;
        }
    }
    if file.exists() {
        atomic_io::replace(file, &back(file, 1), WAIT_SEC)?;
    }
    std::fs::OpenOptions::new().create(true).append(true).open(file).map(drop)
}

/// いますぐ世代を送る。
pub fn roll(file: &Path) -> io::Result<()> {
    let _g = gate();
    roll_inner(file)
}

/// 上限を越えていれば世代を送る。送れなくても次にまた試す（記録そのものは止めない）。
pub fn roll_if_big(file: &Path, max: u64) -> bool {
    let _g = gate();
    size_of(file) >= max && roll_inner(file).is_ok()
}

/// 1件を足す。書けなくても呼び手は止めない。
pub fn append(file: &Path, line: &str) {
    roll_if_big(file, MAX_BYTES);
    let _g = gate();
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = f.write_all(line.as_bytes()); // 1回で書く（相手の1件と混ざらない）
    }
}

/// ログへ1件（`logs_dir()` の `file` へ、読む側〈`logs.rs`〉と同じ書式で）。続きの行はそのまま前の1件に畳まれる。
pub fn write(file: &str, level: &str, logger: &str, text: &str) {
    let now = chrono::Local::now();
    let line = format!("{},{:03} {level:<7} [{logger}] {text}\n", now.format("%Y-%m-%d %H:%M:%S"), now.timestamp_subsec_millis());
    append(&paths::logs_dir().join(file), &line);
}

/// 中身を作り直す。`f` は読んだ中身から「残す中身」と呼び手への答えを返す。
pub fn rewrite<T>(file: &Path, f: impl FnOnce(&[u8]) -> (String, T)) -> io::Result<T> {
    let _g = gate();
    let before = std::fs::read(file)?;
    let (keep, answer) = f(&before);
    let mut keep = keep.into_bytes();
    let mut h = std::fs::OpenOptions::new().read(true).write(true).open(file)?;
    // 読んだあとに相手が足したぶん（世代が送られて短くなっていたら無い）
    h.seek(SeekFrom::Start(before.len() as u64))?;
    h.read_to_end(&mut keep)?;
    h.set_len(0)?;
    h.seek(SeekFrom::Start(0))?;
    h.write_all(&keep)?;
    Ok(answer)
}

/// 大きくなったログの世代を送る見回りを始める（書く側は足すだけで、送るのはここだけ）。
pub fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }
    let tick = || loop {
        let dir = paths::logs_dir();
        for (_, _, file) in crate::logs::STREAMS {
            roll_if_big(&dir.join(file), MAX_BYTES);
        }
        std::thread::sleep(Duration::from_secs(60));
    };
    let _ = std::thread::Builder::new().name("log-roll".into()).spawn(tick);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wl-logfile-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn text(p: &Path) -> String {
        std::fs::read_to_string(p).unwrap_or_else(|_| "(無い)".into())
    }

    #[test]
    fn rolls_generations_and_keeps_three() {
        let d = dir("roll");
        let f = d.join("app.log");
        for n in 1..=5 {
            append(&f, &format!("{n}\n"));
            roll(&f).unwrap();
        }
        assert_eq!(text(&f), "", "新しい1本は空から");
        assert_eq!([1, 2, 3].map(|n| text(&back(&f, n))), ["5\n", "4\n", "3\n"]);
        assert!(!back(&f, 4).exists(), "3世代より古い物は残さない");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn rolls_only_when_big() {
        let d = dir("big");
        let f = d.join("app.log");
        append(&f, "12345\n");
        assert!(!roll_if_big(&f, 7));
        assert!(roll_if_big(&f, 6));
        assert_eq!((text(&f), text(&back(&f, 1))), (String::new(), "12345\n".into()));
        assert!(!roll_if_big(&d.join("no.log"), 1), "無いファイルは作らない");
        assert!(!d.join("no.log").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// 消しているあいだに相手（同じ PC の2つ目の窓）が足した1件を落とさない。追記で開いた相手がその後に書いても、空白（NUL）で埋まらない。
    #[test]
    fn rewrite_keeps_what_arrived_meanwhile() {
        let d = dir("rewrite");
        let f = d.join("app.log");
        std::fs::write(&f, "a\nb\nc\n").unwrap();
        let mut other = std::fs::OpenOptions::new().append(true).open(&f).unwrap();
        let n = rewrite(&f, |b| {
            assert_eq!(b, b"a\nb\nc\n");
            other.write_all(b"now\n").unwrap();
            ("b\n".into(), 2)
        });
        other.write_all(b"later\n").unwrap();
        assert_eq!((n.unwrap(), text(&f)), (2, "b\nnow\nlater\n".into()));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
