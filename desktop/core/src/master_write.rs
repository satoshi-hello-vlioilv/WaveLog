//! 共有マスタへ書くときの書込サイクルを、Rust の書き手が使う入口（§9.743）。
//!
//! **書く本体を渡すと**「錠 → 送り直し → 取り直し →（本体が書く）→ 改訂番号 → 丸ごと置換 → 錠を返す」で挟む。
//! マスタを書く道はここの1本だけ（Python の書き手は無い・§9.807）。1回の書込サイクルは次の約束を守る。
//!
//!   * 同じ端末の中の同時書込は1本。サイクルを持つあいだ別の書き手は待つ
//!   * 共有でなければ（`configure`されていない）サイクルは回さず、本体だけ走らせる（`notice` は空）
//!   * 本体が失敗しても**終わりは必ず通す**（本体が途中まで書いた変更は押し出される）。錠は必ず返す
//!   * 押し出せなかったときは写しに残して`notice`を返す（本体の答えは変えない・次の書込で送り直す）
//!
//! ファイルと SQLite を動かすのは[`crate::master_cycle`]（§9.672）。ここは順番の約束だけ。

use crate::master_cycle::{Cycle, Env, Fail, Share};
use std::sync::Mutex;

/// 同じ端末の中の書込を1本にする。
static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// 書込の結果。`value` は本体の答え、`notice` は画面へ知らせる字（無ければ空）。
#[derive(Debug)]
pub struct Done<T> {
    pub value: T,
    pub notice: String,
}

/// 共有マスタを書く。`share` が`None`なら共有でないので本体だけ走らせる。
/// 錠が取れない（他の端末が更新中・共有を読めない）ときは本体を**走らせず**`Err`を返す。
pub fn run_with<T>(
    share: Option<&Share>,
    login: &str,
    pc: &str,
    uid: &str,
    env: impl Fn(&Share) -> Env,
    body: impl FnOnce() -> T,
) -> Result<Done<T>, Fail> {
    let _one = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(sh) = share else { return Ok(Done { value: body(), notice: String::new() }) };
    let cycle = Cycle::begin(sh, login, pc, &env(sh))?;
    let mut notice = cycle.notice.clone();
    // 本体が投げても（パニック）錠を返してから投げ直す。返さないと次の書込が錠が切れるまで待たされる。
    let value = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
        Ok(v) => v,
        Err(p) => {
            let _ = cycle.end(uid, &env(sh));
            std::panic::resume_unwind(p);
        }
    };
    if let Err(e) = cycle.end(uid, &env(sh)) {
        notice = crate::master_cycle::push_failed_note(&e);
    }
    Ok(Done { value, notice })
}

/// いま決めてある共有（[`crate::master_service::configure`]）で書く。
pub fn run<T>(login: &str, pc: &str, uid: &str, body: impl FnOnce() -> T) -> Result<Done<T>, Fail> {
    let share = crate::master_service::current_share();
    run_with(share.as_ref(), login, pc, uid, crate::master_service::live_env, body)
}

/// ほかの端末が共有のマスタを直していれば取り込む（取り込んだら true）。自分でマスタを書かない PC にも届ける
/// （呼ぶのは見張り[`crate::master_watcher`]と、渡されたブラウザの許可を確かめる所・§9.838・§9.930）。まだ書き出せていない変更を持つあいだは取り込まない（次に書くときに送り直す）。
pub fn catch_up() -> Result<bool, Fail> {
    use crate::master_cycle::read_revision;
    let Some(s) = crate::master_service::current_share() else { return Ok(false) };
    // 見比べるだけのあいだは書く番を取らない（共有が遅いと、この PC の保存まで待たせる）
    // 共有の番号を読めないのを「0＝変わっていない」と読まない（次に確かめ直す）
    if read_revision(&s.src, true)? <= read_revision(&s.mirror, false)? {
        return Ok(false);
    }
    let _one = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if s.pending().is_some() {
        return Ok(false);
    }
    s.pull(false, &crate::master_service::new_token())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::master_cycle::at;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    fn db(p: &Path, rows: &[&str]) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let c = rusqlite::Connection::open(p).unwrap();
        c.execute("CREATE TABLE t (k TEXT PRIMARY KEY)", []).unwrap();
        for k in rows {
            c.execute("INSERT INTO t VALUES (?)", [k]).unwrap();
        }
    }

    fn keys(p: &Path) -> Vec<String> {
        let c = rusqlite::Connection::open(p).unwrap();
        let mut st = c.prepare("SELECT k FROM t ORDER BY k").unwrap();
        st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    }

    fn add(p: &Path, k: &str) {
        rusqlite::Connection::open(p).unwrap().execute("INSERT INTO t VALUES (?)", [k]).unwrap();
    }

    fn envf(n: &str) -> impl Fn(&Share) -> Env + '_ {
        move |_| Env { now: at("2026-12-17 09:00:00"), token: format!("{n}-token"), verify_delay: Duration::from_millis(0) }
    }

    fn setup(name: &str) -> (PathBuf, Share) {
        let d = std::env::temp_dir().join(format!("wl-master-write-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        let sh = Share { src: d.join("share").join("master.sqlite3"), mirror: d.join("work").join("master.local.sqlite3") };
        db(&sh.src, &["a"]);
        std::fs::create_dir_all(sh.mirror.parent().unwrap()).unwrap();
        std::fs::copy(&sh.src, &sh.mirror).unwrap();
        (d, sh)
    }

    #[test]
    fn 共有でなければ本体だけ走る() {
        let done = run_with(None, "a", "P", "a", envf("x"), || 7).unwrap();
        assert_eq!((done.value, done.notice.as_str()), (7, ""));
    }

    #[test]
    fn 書いた変更は共有へ押し出され_錠は返る() {
        let (d, sh) = setup("push");
        let done = run_with(Some(&sh), "a", "P", "a", envf("p"), || add(&sh.mirror, "b")).unwrap();
        assert_eq!(done.notice, "");
        assert_eq!(keys(&sh.src), vec!["a", "b"]);
        assert!(sh.read_lock().is_none(), "錠を返していない");
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn 何も書かなければ押し出さない() {
        let (d, sh) = setup("idle");
        let before = std::fs::metadata(&sh.src).unwrap().modified().unwrap();
        run_with(Some(&sh), "a", "P", "a", envf("i"), || ()).unwrap();
        assert_eq!(std::fs::metadata(&sh.src).unwrap().modified().unwrap(), before);
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn 他の端末が錠を持つあいだは本体を走らせない() {
        let (d, sh) = setup("held");
        let other = Env { now: at("2026-12-17 09:00:00"), token: "other".into(), verify_delay: Duration::from_millis(0) };
        let token = sh.acquire_lock("b", "Q", None, &other).unwrap();
        let mut ran = false;
        let r = run_with(Some(&sh), "a", "P", "a", envf("h"), || ran = true);
        assert!(matches!(r, Err(Fail::Held { .. })));
        assert!(!ran);
        sh.release_lock(&token);
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn 本体が投げても錠を返し_途中までの変更は押し出す() {
        let (d, sh) = setup("panic");
        let r = std::panic::catch_unwind(|| {
            let _ = run_with(Some(&sh), "a", "P", "a", envf("x"), || {
                add(&sh.mirror, "c");
                panic!("本体の失敗");
            });
        });
        assert!(r.is_err());
        assert!(sh.read_lock().is_none(), "錠を返していない");
        assert_eq!(keys(&sh.src), vec!["a", "c"]);
        std::fs::remove_dir_all(&d).ok();
    }
}
