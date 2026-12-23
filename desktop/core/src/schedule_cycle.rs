//! 共有の予定の書込サイクル（`backend/schedule_sync.with_write` の錠・取り直し・版の確かめ・押し出しのファイルの上の仕事・§9.727）。
//!
//! `begin`（錠を取る→共有を取り直す→錠を確かめる）→ 呼び手が手元の写しを書き換える（Python の `apply_fn`）→ `end`（共有の版を確かめる→
//! 版を1つ進める→共有へ押し出す→錠を返す）。**錠のファイル `schedule.lock.json` と共有の予定の書き手はここの1か所**。
//! どこが共有・手元の写しか・錠の長さ・確かめの待ちは呼び手が渡す（設定の読み出しまで移すのは次の小段）。
//! 同じ端末の中で書込を1本にする順番（呼び手の錠）は呼び手が持つ。ここは取ってある書込サイクルを番号で預かる。

use crate::master_cycle::{copy_db, verify};
use crate::master_lock;
use crate::schedule_fetch::{self, Outcome, Unavailable};
use crate::{atomic_io, error_reply, plan_prep, schedule_repo, schedule_watch, Ask, Reply};
use chrono::{Local, NaiveDateTime};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const LOCK_FILENAME: &str = "schedule.lock.json";
const META_TABLE: &str = "スケジュールメタ";

/// 失敗の種類。
#[derive(Debug, PartialEq, Eq)]
pub enum Fail {
    /// 他の端末が錠を持っている（持ち主・端末・あと何秒）。
    Held { login: String, pc: String, remaining: i64 },
    /// 共有を読めない・書けない（画面へ出す文）。
    Unavailable(String),
    /// 反映の直前に版のずれを見つけた（いまの共有の版）。
    Conflict(i64),
}

fn other<E: std::fmt::Display>(e: E) -> Fail {
    Fail::Unavailable(e.to_string())
}

/// 呼び手が渡す場所と時間。
#[derive(Clone, Debug)]
pub struct Place {
    pub shared: PathBuf,
    pub cache: PathBuf,
    pub ttl_sec: i64,
    pub verify_delay: Duration,
}

impl Place {
    pub fn lock_path(&self) -> PathBuf {
        self.shared.parent().map_or_else(|| PathBuf::from(LOCK_FILENAME), |p| p.join(LOCK_FILENAME))
    }

    fn read_lock(&self) -> Option<Map<String, Value>> {
        master_lock::read_lock(std::fs::read_to_string(self.lock_path()).ok().as_deref())
    }

    /// 錠を書く（他の端末の生きた錠があれば `Held`・自分の錠でも引き継がない）。確かめは `check_lock` で別に行う。
    fn write_lock(&self, login: &str, pc: &str, token: &str, now: NaiveDateTime) -> Result<(), Fail> {
        let cur = self.read_lock();
        if let Some(l) = cur.as_ref().filter(|l| !master_lock::expired(Some(l), now)) {
            let remaining = master_lock::can_acquire(Some(l), "\u{0}", "\u{0}", now).err().map_or(1, |e| e.2);
            let g = |k: &str| l.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            return Err(Fail::Held { login: g("holder_login"), pc: g("holder_pc"), remaining });
        }
        let path = self.lock_path();
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new("."))).map_err(other)?;
        std::fs::write(&path, master_lock::new_lock(token, login, pc, now, self.ttl_sec).to_string()).map_err(other)
    }

    /// 書いた錠を読み直して、自分の合言葉のままか確かめる（結果整合の共有で2台が同時に取った誤認を減らす）。
    fn check_lock(&self, token: &str) -> Result<(), Fail> {
        match self.read_lock() {
            Some(c) if c.get("token").and_then(Value::as_str) == Some(token) => Ok(()),
            got => {
                let g = |k: &str| got.as_ref().and_then(|m| m.get(k)).and_then(Value::as_str).unwrap_or("").to_string();
                Err(Fail::Held { login: g("holder_login"), pc: g("holder_pc"), remaining: 5 })
            }
        }
    }

    /// 自分の合言葉の錠だけ消す（消せなくても投げない・期限で切れる）。
    fn release_lock(&self, token: &str) {
        if token.is_empty() {
            return;
        }
        if self.read_lock().is_some_and(|c| c.get("token").and_then(Value::as_str) == Some(token)) {
            atomic_io::unlink(&self.lock_path(), atomic_io::DEFAULT_BUDGET_SEC, true);
        }
    }
}

/// 取ってある書込サイクル。
#[derive(Debug)]
pub struct Cycle {
    place: Place,
    token: String,
    base_revision: i64,
    /// 取り直しの結果（呼び手が見張りの状態を更新するのに使う）。
    pub fetched: Outcome,
}

fn open_ro(p: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI)
}

fn ensure_meta(cache: &Path, now: &str) -> Result<(), Fail> {
    schedule_fetch::create_empty(cache, now).map_err(other)
}

impl Cycle {
    /// 錠を取り、共有を取り直し、錠を確かめる。**古い写しへは書かせない**（取れなければ錠を返して断る）。
    pub fn begin(place: &Place, login: &str, pc: &str, token: &str, now: NaiveDateTime) -> Result<Cycle, Fail> {
        place.write_lock(login, pc, token, now)?;
        let written = Instant::now();
        let r = (|| {
            // 検めの待ちは何もしていない時間なので、取り直しと重ねる（書込は検めを通ってからしか行わない）
            let stamp = now.format("%Y-%m-%d %H:%M:%S%.6f").to_string();
            let fetched = match schedule_fetch::fetch(&place.shared, &place.cache, token, &stamp) {
                Ok(Outcome::Stale { .. }) => {
                    return Err(Fail::Unavailable(
                        "共有のスケジュールを読めないため、書き込みをやめました（古い写しで上書きして、ほかの端末の変更を消さないため）。少し待ってからもう一度どうぞ。"
                            .into(),
                    ))
                }
                Ok(o) => o,
                Err(Unavailable(t)) => return Err(Fail::Unavailable(t)),
            };
            if let Some(rest) = place.verify_delay.checked_sub(written.elapsed()) {
                std::thread::sleep(rest);
            }
            place.check_lock(token)?;
            ensure_meta(&place.cache, &stamp)?;
            let base_revision = schedule_fetch::local_revision(&place.cache).unwrap_or(0);
            Ok(Cycle { place: place.clone(), token: token.to_string(), base_revision, fetched })
        })();
        if r.is_err() {
            place.release_lock(token);
        }
        r
    }

    /// 取っただけで終える（途中で投げられた・落ちたときの後片付け）。
    pub fn abort(self) {
        self.place.release_lock(&self.token);
    }

    /// 共有の版を確かめ、版を1つ進め、共有へ押し出す。錠は成否にかかわらず返す。戻りは書いたあとの版。
    pub fn end(self, uid: &str, now: NaiveDateTime) -> Result<i64, Fail> {
        let r = self.finish(uid, now);
        self.place.release_lock(&self.token);
        r
    }

    fn finish(&self, uid: &str, now: NaiveDateTime) -> Result<i64, Fail> {
        let p = &self.place;
        // 反映直前に共有の版を確かめる（二次防御）。**確かめられなければ書かない**（ほかの PC の変更を踏まない）
        if p.shared.try_exists().unwrap_or(false) {
            let shared_rev = open_ro(&p.shared).map(|c| schedule_repo::revision_of(&c)).map_err(|_| Fail::Unavailable(UNCHECKED.into()))?;
            if shared_rev != self.base_revision {
                return Err(Fail::Conflict(shared_rev));
            }
        }
        let revision = bump(&p.cache, uid, now)?;
        push(&p.cache, &p.shared)?;
        Ok(revision)
    }
}

const UNCHECKED: &str = "共有のスケジュールの版を確かめられないため、書き込みをやめました（ほかの端末の変更を上書きしないため）。少し待ってからもう一度どうぞ。";

/// 手元の写しの版を1つ進め、更新者と更新日時を書く。
fn bump(cache: &Path, uid: &str, now: NaiveDateTime) -> Result<i64, Fail> {
    let stamp = now.format("%Y-%m-%d %H:%M:%S%.6f").to_string();
    ensure_meta(cache, &stamp)?;
    let c = Connection::open(cache).map_err(other)?;
    c.execute(&format!("UPDATE [{META_TABLE}] SET [改訂番号]=[改訂番号]+1,[最終更新者ID]=?,[最終更新日時]=?"), [uid, stamp.as_str()])
        .map_err(other)?;
    Ok(schedule_repo::revision_of(&c))
}

/// 手元の写しを共有へ（一時名へ書いてから置き換える・読まれている最中は粘る）。
fn push(cache: &Path, shared: &Path) -> Result<(), Fail> {
    std::fs::create_dir_all(shared.parent().unwrap_or(Path::new("."))).map_err(other)?;
    let tmp = shared.with_extension("push.tmp");
    let r = copy_db(cache, &tmp).map_err(|f| Fail::Unavailable(f.to_string())).and_then(|()| {
        if verify(&tmp) {
            atomic_io::replace(&tmp, shared, atomic_io::DEFAULT_BUDGET_SEC).map(|_| ()).map_err(other)
        } else {
            Err(Fail::Unavailable("書き出す予定が壊れていました（整合性チェック失敗）。".into()))
        }
    });
    atomic_io::unlink(&tmp, 1.0, true);
    r
}

// ---- 見張りへ覚えさせながら回す --------------------------------------------------------------------------

const TTL_DEFAULT: i64 = 30;
/// 錠を読み直すまでの待ちの既定。クラウド同期は結果整合なので長く待たないと確かめにならない。
const VERIFY_MS_CLOUD: i64 = 1500;
const VERIFY_MS_NETWORK: i64 = 300;

/// いまの設定での場所と時間（決めた設定があればそれが勝つ）。
pub fn place_of(shared: &Path, cache: &Path, cfg: &Map<String, Value>) -> Place {
    let cloud = !crate::paths::cloud_sync_hint(&shared.to_string_lossy()).is_empty();
    let delay = plan_prep::int_of(cfg, "schedule_lock_verify_delay_ms", if cloud { VERIFY_MS_CLOUD } else { VERIFY_MS_NETWORK });
    Place {
        shared: shared.into(),
        cache: cache.into(),
        ttl_sec: plan_prep::int_of(cfg, "schedule_lock_ttl_sec", TTL_DEFAULT),
        verify_delay: Duration::from_millis(delay.max(0) as u64),
    }
}

/// サイクルを開く。取り直したので、見張りにも「写しは最新」と覚えさせる。
pub fn open(place: &Place, login: &str, pc: &str) -> Result<Cycle, Fail> {
    let token = crate::master_service::new_token();
    let sig = plan_prep::sig_of(&place.shared); // **取り直す前に**取る（取り直しているあいだの他の端末の変更を見落とさない）
    let cyc = Cycle::begin(place, login, pc, &token, Local::now().naive_local())?;
    let (revision, sig) = match &cyc.fetched {
        Outcome::Fresh { revision } => (*revision, sig),
        _ => (0, None),
    };
    let pause = plan_prep::live_settings().pause_sec;
    schedule_watch::with(|w| w.mark_verified(schedule_watch::clock(), Some(revision), true, sig, pause));
    Ok(cyc)
}

/// サイクルを閉じて共有へ押し出す。押し出せたら**手元の写しが正**（次の読みで写し直さない・§9.188）。
/// 押し出せなかったら、手元の写しにだけ変更が残っているので「確かめた」ことにしない（次の読みで取り直す・§9.792）。
pub fn close(cyc: Cycle, uid: &str) -> Result<i64, Fail> {
    let shared = cyc.place.shared.clone();
    let r = cyc.end(uid, Local::now().naive_local());
    match &r {
        Ok(rev) => {
            let sig = plan_prep::sig_of(&shared);
            schedule_watch::with(|w| w.mark_verified(schedule_watch::clock(), Some(*rev), false, sig, 0.0));
        }
        Err(_) => schedule_watch::with(|w| w.invalidate()),
    }
    r
}

const TURN: Duration = Duration::from_secs(5);

fn my_turn() -> Option<std::sync::MutexGuard<'static, ()>> {
    static ONE: Mutex<()> = Mutex::new(());
    let end = std::time::Instant::now() + TURN;
    loop {
        match ONE.try_lock() {
            Ok(g) => return Some(g),
            Err(std::sync::TryLockError::Poisoned(e)) => return Some(e.into_inner()),
            Err(_) if std::time::Instant::now() >= end => return None,
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

/// 開く → `f` が手元の写しを**1つの取引で**書き換える → 閉じる。`f` が断ったら取引ごと戻し、共有へは何も出さない。
/// 同じ端末の中の書込は1本ずつ順番に通す（書込役は何台もの頼みを同時に受ける。錠の取り合いにすると「編集中」と断ることになる）。
/// 待つのは [`TURN`] まで——頼んだ側は12秒で諦めるので、それより長く並ばせず、錠の断り（423・もう一度）に任せる。
pub fn run<T, E: From<Fail> + From<rusqlite::Error>>(
    place: &Place,
    login: &str,
    pc: &str,
    uid: &str,
    f: impl FnOnce(&Connection) -> Result<T, E>,
) -> Result<(T, i64), E> {
    let _one = my_turn();
    let cyc = open(place, login, pc)?;
    let write = || -> Result<T, E> {
        let mut c = Connection::open(&place.cache)?;
        c.busy_timeout(Duration::from_secs(10))?;
        crate::sqlfn::register(&c)?;
        let tx = c.transaction()?;
        let v = f(&tx)?;
        tx.commit()?;
        Ok(v)
    };
    // 途中で落ちても（パニック）錠は返す。返さないと、ほかの端末が期限まで待たされる
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(write)) {
        Ok(Ok(v)) => Ok((v, close(cyc, uid)?)),
        Ok(Err(e)) => {
            cyc.abort();
            Err(e)
        }
        Err(p) => {
            cyc.abort();
            std::panic::resume_unwind(p)
        }
    }
}

// ---- 口 ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct State {
    next_id: u64,
    cycles: HashMap<u64, Cycle>,
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(State { next_id: 1, ..State::default() }))
}

fn lock() -> std::sync::MutexGuard<'static, State> {
    state().lock().unwrap_or_else(|e| e.into_inner())
}

fn body(ask: &Ask) -> Value {
    serde_json::from_slice(ask.body).unwrap_or(Value::Null)
}

fn text(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

fn fail_json(e: &Fail) -> Value {
    match e {
        Fail::Held { login, pc, remaining } => json!({"ok": false, "kind": "held", "login": login, "pc": pc, "remaining": remaining}),
        Fail::Unavailable(t) => json!({"ok": false, "kind": "unavailable", "text": t}),
        Fail::Conflict(rev) => json!({"ok": false, "kind": "conflict", "revision": rev}),
    }
}

/// `POST /__core/schedule/begin`（`{shared, cache, login, pc, ttlSec, verifyDelayMs}`）。取れたら `{ok, id}`。
pub fn begin_post(ask: &Ask) -> Reply {
    let b = body(ask);
    let (shared, cache) = (text(&b, "shared"), text(&b, "cache"));
    if shared.is_empty() || cache.is_empty() {
        return error_reply(400, "bad_request", "shared と cache が要ります。");
    }
    let n = |k: &str, d: i64| b.get(k).and_then(Value::as_i64).unwrap_or(d);
    let place = Place {
        shared: PathBuf::from(shared),
        cache: PathBuf::from(cache),
        ttl_sec: n("ttlSec", 30),
        verify_delay: Duration::from_millis(n("verifyDelayMs", 300).max(0) as u64),
    };
    match open(&place, &text(&b, "login"), &text(&b, "pc")) {
        Err(e) => Reply::json(200, &fail_json(&e)),
        Ok(cyc) => {
            let mut s = lock();
            let id = s.next_id;
            s.next_id += 1;
            s.cycles.insert(id, cyc);
            Reply::json(200, &json!({"ok": true, "id": id}))
        }
    }
}

fn take(b: &Value) -> Option<Cycle> {
    b.get("id").and_then(Value::as_u64).and_then(|id| lock().cycles.remove(&id))
}

/// `POST /__core/schedule/end`（`{id, uid}`）。成功は `{ok, revision}`。
pub fn end_post(ask: &Ask) -> Reply {
    let b = body(ask);
    let Some(cyc) = take(&b) else { return error_reply(404, "no_cycle", "その書込サイクルはありません。") };
    match close(cyc, &text(&b, "uid")) {
        Ok(rev) => Reply::json(200, &json!({"ok": true, "revision": rev})),
        Err(e) => Reply::json(200, &fail_json(&e)),
    }
}

/// `POST /__core/schedule/abort`（`{id}`）。錠を返し、手元の写しを「確かめた」ことにしない。
pub fn abort_post(ask: &Ask) -> Reply {
    if let Some(cyc) = take(&body(ask)) {
        cyc.abort();
        // 予定の行を書く口は自分の取引で確定するので、途中で失敗すると一部だけ手元の写しへ入っている。次の読みで取り直す
        schedule_watch::with(|w| w.invalidate());
    }
    Reply::json(200, &json!({"ok": true}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wl-cycle-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn place(d: &Path) -> Place {
        Place {
            shared: d.join("share").join("schedule.sqlite3"),
            cache: d.join("work").join("cache.sqlite3"),
            ttl_sec: 30,
            verify_delay: Duration::ZERO,
        }
    }

    fn at(s: &str) -> NaiveDateTime {
        crate::presence_files::parse_naive(s).unwrap()
    }

    fn rows(p: &Path) -> i64 {
        Connection::open(p).unwrap().query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn a_cycle_takes_the_lock_writes_through_and_gives_it_back() {
        let d = scratch("a");
        let p = place(&d);
        let now = at("2026-12-13T10:00:00");
        // 共有がまだ無い（初回）: 空の写しから始まり、押し出すと共有ができる
        let c = Cycle::begin(&p, "a", "PC-A", "tok1", now).unwrap();
        assert_eq!(c.fetched, Outcome::Empty);
        assert!(p.lock_path().exists());
        // 別の端末は錠が切れるまで入れない（持ち主を名指す）
        let held = Cycle::begin(&p, "b", "PC-B", "tok2", now);
        assert!(
            matches!(held, Err(Fail::Held { ref login, ref pc, remaining }) if login == "a" && pc == "PC-A" && remaining >= 1),
            "{held:?}"
        );
        // 呼び手が手元の写しを書き換える
        Connection::open(&p.cache).unwrap().execute_batch("CREATE TABLE t(a); INSERT INTO t VALUES (1);").unwrap();
        assert_eq!(c.end("u1", now).unwrap(), 1);
        assert_eq!(rows(&p.shared), 1);
        assert!(!p.lock_path().exists(), "錠は返してある");
        // 次の人は共有から取り直して始め、版は進み続ける
        let c2 = Cycle::begin(&p, "b", "PC-B", "tok3", now).unwrap();
        assert_eq!(c2.fetched, Outcome::Fresh { revision: 1 });
        assert_eq!(c2.end("u2", now).unwrap(), 2);
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_changed_shared_version_is_a_conflict_and_nothing_is_pushed() {
        let d = scratch("b");
        let p = place(&d);
        let now = at("2026-12-13T10:00:00");
        let c = Cycle::begin(&p, "a", "PC-A", "tok1", now).unwrap();
        Connection::open(&p.cache).unwrap().execute_batch("CREATE TABLE t(a); INSERT INTO t VALUES (1);").unwrap();
        c.end("u", now).unwrap();
        let c = Cycle::begin(&p, "a", "PC-A", "tok2", now).unwrap();
        // 取り直したあとに、ほかの PC が共有の版を進めた
        Connection::open(&p.shared).unwrap().execute(&format!("UPDATE [{META_TABLE}] SET [改訂番号]=5"), []).unwrap();
        Connection::open(&p.cache).unwrap().execute("INSERT INTO t VALUES (2)", []).unwrap();
        assert_eq!(c.end("u", now), Err(Fail::Conflict(5)));
        assert_eq!(rows(&p.shared), 1, "踏んでいない");
        assert!(!p.lock_path().exists(), "断っても錠は返す");
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn an_unreadable_shared_file_refuses_without_keeping_the_lock() {
        let d = scratch("c");
        let p = place(&d);
        let now = at("2026-12-13T10:00:00");
        std::fs::create_dir_all(p.shared.parent().unwrap()).unwrap();
        std::fs::write(&p.shared, b"not a database, just padding text ....................................").unwrap();
        // 写しも無い→使える写しが無いと断る
        let r = Cycle::begin(&p, "a", "PC-A", "tok1", now);
        assert!(matches!(r, Err(Fail::Unavailable(ref t)) if t.contains("有効なローカルキャッシュもありません")), "{:?}", r.err());
        assert!(!p.lock_path().exists());
        // 前の写しがあっても、古い写しへは書かせない
        let good = place(&scratch("c2"));
        Cycle::begin(&good, "a", "PC-A", "t", now).unwrap().abort();
        std::fs::copy(&good.cache, &p.cache).ok();
        let r = Cycle::begin(&p, "a", "PC-A", "tok2", now);
        assert!(matches!(r, Err(Fail::Unavailable(ref t)) if t.contains("古い写しで上書きして")), "{:?}", r.err());
        assert!(!p.lock_path().exists());
        std::fs::remove_dir_all(&d).ok();
        std::fs::remove_dir_all(good.shared.parent().unwrap().parent().unwrap()).ok();
    }

    /// 書いた錠を、ほぼ同時に取った別の端末が上書きしたら、読み直しで気づいて譲る。
    #[test]
    fn a_lock_overwritten_by_another_terminal_is_noticed_on_recheck() {
        let d = scratch("e");
        let p = place(&d);
        let now = at("2026-12-13T10:00:00");
        p.write_lock("a", "PC-A", "mine", now).unwrap();
        assert_eq!(p.check_lock("mine"), Ok(()));
        std::fs::write(p.lock_path(), master_lock::new_lock("theirs", "b", "PC-B", now, 30).to_string()).unwrap();
        assert_eq!(p.check_lock("mine"), Err(Fail::Held { login: "b".into(), pc: "PC-B".into(), remaining: 5 }));
        // 他人の錠は自分の合言葉では消せない
        p.release_lock("mine");
        assert!(p.lock_path().exists());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn an_expired_lock_is_taken_over_and_abort_gives_the_lock_back() {
        let d = scratch("d");
        let p = place(&d);
        std::fs::create_dir_all(p.shared.parent().unwrap()).unwrap();
        std::fs::write(p.lock_path(), master_lock::new_lock("old", "x", "PC-X", at("2026-12-13T09:00:00"), 30).to_string()).unwrap();
        let c = Cycle::begin(&p, "a", "PC-A", "tok", at("2026-12-13T10:00:00")).unwrap();
        c.abort();
        assert!(!p.lock_path().exists());
        std::fs::remove_dir_all(&d).ok();
    }
}
