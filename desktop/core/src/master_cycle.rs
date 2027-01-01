//! 共有マスタの書込サイクル（`backend/master_share.py` の錠・取り込み・押し出し・書き出せていない変更・改訂番号・`_Cycle`）を
//! **ファイルの上で**行う側（§9.672）。判定は `master_lock`（§9.670）・`master_sync`（§9.671）が持ち、ここはファイルと SQLite を動かす。
//!
//! 答えは凍結した試験表（`master_cycle`）で見張る。
//! 「いま」・合言葉・確かめの待ちは `Env` で受ける（試験で固定するため）。
//! 同じ端末の中の同時書込を1本にする（Python の `_write_lock`）は呼び手が持つ。

use crate::master_lock::{self, isoformat};
use crate::master_sync::{self, Pull, Settle};
use crate::{atomic_io, broken_db, presence_files::parse_naive};
use chrono::NaiveDateTime;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const LOCK_FILENAME: &str = "master.lock.json";
pub const META_TABLE: &str = "共有メタ";
pub const REVISION_KEY: &str = "master_revision";

/// 失敗の種類。
#[derive(Debug, PartialEq, Eq)]
pub enum Fail {
    Held { login: String, pc: String, remaining: i64 },
    Unavailable(String),
    Other(String),
}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fail::Held { login, pc, remaining } => write!(f, "他の端末がマスタを更新中です（{login}／{pc}、あと約{remaining}秒）。"),
            Fail::Unavailable(s) | Fail::Other(s) => f.write_str(s),
        }
    }
}

fn other<E: std::fmt::Display>(e: E) -> Fail {
    Fail::Other(e.to_string())
}

/// 「いま」・合言葉・錠を読み直すまでの待ち。
pub struct Env {
    pub now: NaiveDateTime,
    pub token: String,
    pub verify_delay: Duration,
}

/// 手元の写しの呼び名（ログが言う）。
pub const MIRROR: &str = "マスタの手元の写し";

/// 共有の元（`src`）と手元の写し（`mirror`）。
#[derive(Clone)]
pub struct Share {
    pub src: PathBuf,
    pub mirror: PathBuf,
}

fn exists(p: &Path) -> Option<bool> {
    p.try_exists().ok()
}

fn open_ro(p: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI)
}

/// `src` の中身で `dst` を丸ごと上書きする（名前を差し替えない・SQLite のバックアップ API）。
pub fn copy_db(src: &Path, dst: &Path) -> Result<(), Fail> {
    let s = open_ro(src).map_err(other)?;
    let mut d = Connection::open(dst).map_err(other)?;
    let b = rusqlite::backup::Backup::new(&s, &mut d).map_err(other)?;
    // 1回で全部写す（Python の`backup()`と同じ。何ページかずつ区切って待つと大きなマスタが遅くなる）。他が掴んでいる間だけ待つ
    for _ in 0..200 {
        match b.step(-1).map_err(other)? {
            rusqlite::backup::StepResult::Done => return Ok(()),
            rusqlite::backup::StepResult::More => {}
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    Err(Fail::Unavailable("マスタを写せませんでした（他が使っています）。".into()))
}

/// 使える中身か（読めない・壊れている・**表が1つも無い**は false）。
///
/// 0バイトのファイルは SQLite には「空の正しい DB」に見える（§9.791）。同期や書き換えの途中のそれを写すと、手元の写しが
/// 空になり、次の書込が空のまま共有へ押し出す。こちらが作るファイルには必ず表があるので、無ければ途中と読む。
pub fn verify(p: &Path) -> bool {
    let read = || -> rusqlite::Result<bool> {
        let c = open_ro(p)?;
        let said: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        let tables: i64 = c.query_row("SELECT count(*) FROM sqlite_master WHERE type='table'", [], |r| r.get(0))?;
        Ok(said.eq_ignore_ascii_case("ok") && tables > 0)
    };
    read().unwrap_or(false)
}

/// 改訂番号。読めなければ 0（厳密なら届かない）。
pub fn read_revision(p: &Path, strict: bool) -> Result<i64, Fail> {
    let read = || -> Result<i64, String> {
        let c = open_ro(p).map_err(|e| e.to_string())?;
        let has: bool = c
            .query_row("SELECT count(*) FROM sqlite_master WHERE type='table' AND name=?", [META_TABLE], |r| r.get::<_, i64>(0))
            .map_err(|e| e.to_string())?
            > 0;
        if !has {
            return Ok(0);
        }
        let text: Option<Option<String>> =
            match c
                .query_row(&format!("SELECT [値] FROM [{META_TABLE}] WHERE [キー]=?"), [REVISION_KEY], |r| r.get::<_, Option<String>>(0))
            {
                Ok(v) => Some(v),
                Err(rusqlite::Error::QueryReturnedNoRows) => None,
                Err(e) => return Err(e.to_string()),
            };
        master_sync::parse_revision(text.flatten().as_deref()).ok_or_else(|| "改訂番号が数ではありません".to_string())
    };
    match read() {
        Ok(n) => Ok(n),
        Err(e) if strict => Err(Fail::Unavailable(format!("共有のマスタの改訂番号を読めませんでした: {e}"))),
        Err(_) => Ok(0),
    }
}

/// 改訂番号を1つ進め、更新者と更新時刻を書く。
pub fn bump_revision(p: &Path, uid: &str, now: NaiveDateTime) -> Result<i64, Fail> {
    let c = Connection::open(p).map_err(other)?;
    c.execute(&format!("CREATE TABLE IF NOT EXISTS [{META_TABLE}] ([キー] TEXT PRIMARY KEY, [値] TEXT)"), []).map_err(other)?;
    let text: Option<Option<String>> =
        match c.query_row(&format!("SELECT [値] FROM [{META_TABLE}] WHERE [キー]=?"), [REVISION_KEY], |r| r.get::<_, Option<String>>(0))
        {
            Ok(v) => Some(v),
            Err(rusqlite::Error::QueryReturnedNoRows) => None,
            Err(e) => return Err(other(e)),
        };
    let prev = master_sync::parse_revision(text.flatten().as_deref()).ok_or_else(|| other("改訂番号が数ではありません"))?;
    let (next, by, at) = master_sync::bump(prev, uid, now);
    let put = format!("INSERT OR REPLACE INTO [{META_TABLE}] ([キー],[値]) VALUES (?,?)");
    for (k, v) in [(REVISION_KEY, next.to_string()), ("master_updated_by", by), ("master_updated_at", at)] {
        c.execute(&put, [k, v.as_str()]).map_err(other)?;
    }
    Ok(next)
}

impl Share {
    pub fn lock_path(&self) -> PathBuf {
        self.src.parent().map_or_else(|| PathBuf::from(master_lock::LOCK_FILE), |p| p.join(LOCK_FILENAME))
    }

    pub fn read_lock(&self) -> Option<Map<String, Value>> {
        master_lock::read_lock(std::fs::read_to_string(self.lock_path()).ok().as_deref())
    }

    /// 錠を取る（他の端末の生きた錠なら `Held`・自分の錠は引き継ぐ）。書いたあと読み直して確かめる。
    pub fn acquire_lock(&self, login: &str, pc: &str, ttl: Option<i64>, env: &Env) -> Result<String, Fail> {
        let cur = self.read_lock();
        if let Err((l, p, r)) = master_lock::can_acquire(cur.as_ref(), login, pc, env.now) {
            return Err(Fail::Held { login: l, pc: p, remaining: r });
        }
        let payload = master_lock::new_lock(&env.token, login, pc, env.now, ttl.unwrap_or(master_lock::LOCK_TTL_SEC_DEFAULT));
        let path = self.lock_path();
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new("."))).map_err(other)?;
        std::fs::write(&path, payload.to_string()).map_err(other)?;
        if !env.verify_delay.is_zero() {
            std::thread::sleep(env.verify_delay);
        }
        match self.read_lock() {
            Some(c) if c.get("token").and_then(Value::as_str) == Some(env.token.as_str()) => Ok(env.token.clone()),
            other => {
                let g = |k: &str| other.as_ref().and_then(|m| m.get(k)).and_then(Value::as_str).unwrap_or("").to_string();
                Err(Fail::Held { login: g("holder_login"), pc: g("holder_pc"), remaining: 5 })
            }
        }
    }

    /// 自分の合言葉の錠だけ消す（消せなくても投げない）。
    pub fn release_lock(&self, token: &str) {
        if token.is_empty() {
            return;
        }
        if self.read_lock().is_some_and(|c| c.get("token").and_then(Value::as_str) == Some(token)) {
            atomic_io::unlink(&self.lock_path(), atomic_io::DEFAULT_BUDGET_SEC, true);
        }
    }

    /// 共有のファイルそのものが壊れているときの理由と次の一手。名前を変えて退けておけば、次の保存が手元の写しから作り直す。
    fn src_broken(&self) -> Fail {
        let name = self.src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Fail::Other(format!(
            "共有のマスタのファイルが壊れていて読めません: {}\nこの PC の手元の写しは残っています。メンテナンス者が共有のファイルの名前を変えて（例: {name}.old）から、いちばん最近までマスタを使っていた PC でもう一度保存すると、その PC の写しから作り直します。",
            self.src.display()
        ))
    }

    /// 共有 → 手元の写し。取り込んだら true。
    pub fn pull(&self, force: bool, token: &str) -> Result<bool, Fail> {
        let (srev, mrev) = if force { (0, 0) } else { (read_revision(&self.src, false)?, read_revision(&self.mirror, false)?) };
        let found = exists(&self.src);
        match master_sync::pull_plan(force, srev, mrev, found) {
            Pull::Skip => Ok(false),
            Pull::Unavailable => Err(Fail::Unavailable(format!(
                "共有のマスタがあるか確かめられませんでした（ネットワーク共有の応答不良）: {}",
                self.src.display()
            ))),
            Pull::Copy => {
                std::fs::create_dir_all(self.mirror.parent().unwrap_or(Path::new("."))).map_err(other)?;
                let tmp = self.mirror.with_extension(format!("pull.{token}.tmp"));
                let r = (|| {
                    copy_db(&self.src, &tmp).map_err(|e| if broken_db::is_broken(&self.src) { self.src_broken() } else { e })?;
                    if !verify(&tmp) {
                        return Err(Fail::Unavailable("取り込んだマスタが壊れていました（整合性チェック失敗）。".into()));
                    }
                    copy_db(&tmp, &self.mirror).or_else(|e| {
                        if broken_db::set_aside(&self.mirror, MIRROR) {
                            copy_db(&tmp, &self.mirror)
                        } else {
                            Err(e)
                        }
                    })?;
                    Ok(true)
                })();
                atomic_io::unlink(&tmp, 1.0, true);
                r
            }
        }
    }

    /// 手元の写し → 共有（丸ごと置換）。
    pub fn push(&self, token: &str) -> Result<(), Fail> {
        std::fs::create_dir_all(self.src.parent().unwrap_or(Path::new("."))).map_err(other)?;
        let tmp = self.src.with_extension(format!("push.{token}.tmp"));
        let r = (|| {
            copy_db(&self.mirror, &tmp)?;
            if !verify(&tmp) {
                return Err(Fail::Unavailable("書き出すマスタが壊れていました（整合性チェック失敗）。".into()));
            }
            atomic_io::replace(&tmp, &self.src, atomic_io::DEFAULT_BUDGET_SEC).map(|_| ()).map_err(other)
        })();
        atomic_io::unlink(&tmp, 1.0, true);
        r
    }

    /// 共有へ届いていないマスタの変更を持つファイルの名前か（書き出せていない印・食い違って逃がした控え）。
    pub fn is_unpushed(name: &str) -> bool {
        name.contains(".unpushed.")
    }

    fn pending_path(&self) -> PathBuf {
        let mut n = self.mirror.file_name().map(|s| s.to_os_string()).unwrap_or_default();
        n.push(".unpushed.json");
        self.mirror.with_file_name(n)
    }

    /// 書き出せていない印（無い・読めない・空は None）。
    pub fn pending(&self) -> Option<Map<String, Value>> {
        match serde_json::from_str::<Value>(&std::fs::read_to_string(self.pending_path()).ok()?).ok()? {
            Value::Object(m) if !m.is_empty() => Some(m),
            _ => None,
        }
    }

    pub fn mark_pending(&self, base: i64, now: NaiveDateTime, error: &str) -> Result<(), Fail> {
        let v = master_sync::pending_mark(self.pending().as_ref(), base, now, error);
        atomic_io::put(&self.pending_path(), v.to_string()).map_err(other)
    }

    pub fn clear_pending(&self) {
        atomic_io::unlink(&self.pending_path(), atomic_io::DEFAULT_BUDGET_SEC, true);
    }

    fn keep_aside(&self, now: NaiveDateTime) -> Result<PathBuf, Fail> {
        let aside = self.mirror.with_file_name(master_sync::aside_name(now));
        copy_db(&self.mirror, &aside)?;
        Ok(aside)
    }

    /// 書き出せていない変更を先に片付ける（錠を持っている側が呼ぶ）。戻りは（写しを送り直して共有と同じになったか・知らせる字）。
    pub fn settle_pending(&self, env: &Env) -> Result<(bool, String), Fail> {
        let pend = self.pending();
        let found = exists(&self.src);
        let shared_rev = if found == Some(true) && pend.is_some() { read_revision(&self.src, true).ok() } else { None };
        let unreachable = || {
            Fail::Unavailable(format!("共有のマスタへ届きません（書き出せていない変更はこの端末に残っています）: {}", self.src.display()))
        };
        match master_sync::settle_plan(pend.as_ref(), found, shared_rev) {
            Err(_) if found == Some(true) => {
                // 番号を読めない（厳密）
                read_revision(&self.src, true)?;
                Err(unreachable())
            }
            Err(_) => Err(unreachable()),
            Ok(Settle::Nothing) => Ok((false, String::new())),
            Ok(Settle::Push) => {
                self.push(&env.token)?;
                self.clear_pending();
                Ok((true, master_sync::RESENT_NOTE.to_string()))
            }
            Ok(Settle::Aside) => {
                let aside = self.keep_aside(env.now)?;
                self.clear_pending();
                Ok((false, master_sync::aside_note(&aside.to_string_lossy())))
            }
        }
    }

    /// 写しの署名（更新時刻ナノ秒・大きさ）。
    pub fn signature(&self) -> Option<(u128, u64)> {
        let m = std::fs::metadata(&self.mirror).ok()?;
        let ns = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
        Some((ns, m.len()))
    }
}

/// 1回ぶんの書込サイクル（Python の `_Cycle`）。`begin` で掴み、`end` で返す。
pub struct Cycle {
    share: Share,
    token: String,
    sig: Option<(u128, u64)>,
    pub notice: String,
}

impl Cycle {
    /// 取った錠を返すだけで閉じる（押し出さない。途中で投げられた・落ちたときの後片付け）。
    pub fn abort(self) {
        self.share.release_lock(&self.token);
    }

    pub fn begin(share: &Share, login: &str, pc: &str, env: &Env) -> Result<Cycle, Fail> {
        let token = share.acquire_lock(login, pc, None, env)?;
        let r = (|| {
            let (settled, notice) = share.settle_pending(env)?;
            if !settled {
                share.pull(true, &env.token)?;
            }
            Ok((notice, share.signature()))
        })();
        match r {
            Ok((notice, sig)) => Ok(Cycle { share: share.clone(), token, sig, notice }),
            Err(e) => {
                share.release_lock(&token);
                Err(e)
            }
        }
    }

    /// 終わる。何も変わっていなければ押し出さない（false）。押し出せなければ印を残して失敗を返す。錠は必ず返す。
    pub fn end(mut self, uid: &str, env: &Env) -> Result<bool, Fail> {
        let share = self.share.clone();
        let share = &share;
        let r = (|| {
            if self.sig.is_some() && share.signature() == self.sig {
                return Ok(false);
            }
            let base = read_revision(&share.mirror, false)?;
            bump_revision(&share.mirror, uid, env.now)?;
            if let Err(e) = share.push(&env.token) {
                share.mark_pending(base, env.now, &e.to_string())?;
                self.notice = push_failed_note(&e);
                return Err(e);
            }
            Ok(true)
        })();
        share.release_lock(&self.token);
        r
    }
}

/// 共有へ押し出せなかったときに画面へ知らせる字（Python の`_Cycle.end`と同じ）。
pub fn push_failed_note(e: &Fail) -> String {
    format!("マスタの変更はこの端末に保存しましたが、共有へ書き出せませんでした（{e}）。次に保存するとき自動で送り直します。")
}

/// `YYYY-MM-DDTHH:MM:SS` → 「いま」（試験・呼び手の組み立て用）。
pub fn at(s: &str) -> NaiveDateTime {
    parse_naive(s).unwrap_or_default()
}

pub fn iso(t: NaiveDateTime) -> String {
    isoformat(t)
}
