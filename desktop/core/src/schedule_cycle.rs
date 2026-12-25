//! 共有の予定の書込サイクル（錠・取り直し・版の確かめ・押し出し・§9.727）。Python から入る口は無い（§9.793）。
//!
//! [`run`] が1サイクル: 錠を取る → 共有を取り直す → 錠を確かめる → 手元の写しを1つの取引で書き換える → 共有の版を確かめる →
//! 版を1つ進める → 共有へ押し出す → 錠を返す。**錠のファイル `schedule.lock.json` と共有の予定の書き手はここの1か所**。
//! 同時に来た書込は1サイクルに相乗りする（[`Trip`]・§9.834）。共有への往復は件数でなく**便の数**ぶんで済む。

use crate::master_cycle::{copy_db, verify};
use crate::master_lock;
use crate::schedule_fetch::{self, Outcome, Unavailable};
use crate::{atomic_io, plan_prep, schedule_repo, schedule_watch};
use chrono::{Local, NaiveDateTime};
use rusqlite::Connection;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const LOCK_FILENAME: &str = "schedule.lock.json";
const META_TABLE: &str = "スケジュールメタ";

/// 失敗の種類。
#[derive(Clone, Debug, PartialEq, Eq)]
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

    /// 生きている錠があれば、その持ち主。
    fn held(&self, now: NaiveDateTime) -> Option<Fail> {
        let l = self.read_lock().filter(|l| !master_lock::expired(Some(l), now))?;
        let remaining = master_lock::can_acquire(Some(&l), "\u{0}", "\u{0}", now).err().map_or(1, |e| e.2);
        let g = |k: &str| l.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Some(Fail::Held { login: g("holder_login"), pc: g("holder_pc"), remaining })
    }

    /// 写しに触る番が来なかったときの断り（前の書込が続いていれば、その錠の持ち主を言う）。
    fn busy(&self) -> Fail {
        self.held(Local::now().naive_local()).unwrap_or_else(|| Fail::Unavailable(schedule_fetch::BUSY.into()))
    }

    /// 錠を書く（他の端末の生きた錠があれば `Held`・自分の錠でも引き継がない）。確かめは `check_lock` で別に行う。
    fn write_lock(&self, login: &str, pc: &str, token: &str, now: NaiveDateTime) -> Result<(), Fail> {
        if let Some(held) = self.held(now) {
            return Err(held);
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
            let shared_rev = schedule_fetch::shared_revision(&p.shared).map_err(|_| Fail::Unavailable(UNCHECKED.into()))?;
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

/// 開く → `f` が手元の写しを**1つの取引で**書き換える → 閉じる。`f` が断ったら取引ごと戻し、その1件は共有へ何も出さない。
/// 同じ端末の中の書込は1本ずつ順番に通す（書込役は何台もの頼みを同時に受ける。錠の取り合いにすると「編集中」と断ることになる）。
/// 先に来た書込が開いている最中なら、その便（[`Trip`]）に相乗りする。順番が来なければ写しに触らず断る。
pub fn run<T, E: From<Fail> + From<rusqlite::Error>>(
    place: &Place,
    login: &str,
    pc: &str,
    uid: &str,
    f: impl FnOnce(&Connection) -> Result<T, E>,
) -> Result<(T, i64), E> {
    let (mut f, came) = (Some(f), Instant::now());
    while came.elapsed() < PATIENCE {
        let (trip, first) = Trip::board(place);
        if first {
            return trip.drive(place, (login, pc, uid), came + PATIENCE, &mut f);
        }
        if let Some(r) = trip.ride(place, uid, &mut f) {
            return r;
        }
    }
    Err(place.busy().into())
}

/// `f` を手元の写しへ1つの取引で当てる。
fn write<T, E: From<rusqlite::Error>>(cache: &Path, f: &mut Option<impl FnOnce(&Connection) -> Result<T, E>>) -> Result<T, E> {
    let f = f.take().expect("1件の書込を当てるのは1回だけ");
    let mut c = Connection::open(cache)?;
    c.busy_timeout(Duration::from_secs(10))?;
    // 写しは作り直せる物なので、1件ごとにディスクへ書き切るのを待たない（待つと、遅いディスクでは1件に0.2秒かかり、同時に来た人が乗り切れない）。
    // 正は共有へ押し出した側で、押し出す前に壊れていないことを確かめている
    c.pragma_update(None, "synchronous", "OFF")?;
    crate::sqlfn::register(&c)?;
    let tx = c.transaction()?;
    let v = f(&tx)?;
    tx.commit()?;
    Ok(v)
}

// ---- 相乗り ------------------------------------------------------------------------------------------

/// 乗れなかったら次の便へ並び直してよい長さ（頼んだ側は12秒で諦めるので、最後の1便が終わるぶんを残す）。
/// 回数で切ると、1件に時間のかかる PC では、まだ待てるのに断ることになる。
const PATIENCE: Duration = Duration::from_secs(6);
/// ほかの端末の錠が空いたかを見に行く間隔。
const LOCK_STEP: Duration = Duration::from_millis(150);
/// 1つの便が書込を受け続ける長さ。過ぎたら残りは次の便へ回す（錠を持つ長さに上限を置く）。
const RIDE: Duration = Duration::from_secs(2);

/// 1回の書込サイクル（便）。**先頭の1件が開き、開き終わるまでに来た書込が相乗りし、先頭が閉じる**（§9.834）。
/// どの1件も自分の取引で書くので、断られた1件は自分のぶんだけが戻る。共有へ押し出せなければ、全員に同じ理由を返す。
struct Trip {
    shared: PathBuf,
    cache: PathBuf,
    /// 写しへ書く席（1つ）。
    seat: Mutex<()>,
    board: Mutex<Board>,
    changed: Condvar,
}

#[derive(Default)]
struct Board {
    /// 相乗りして、まだ書き終わっていない件数。
    riders: usize,
    opened: Option<Instant>,
    /// 書けた最後の人（共有の「最終更新者」になる）。誰も書けなければ、共有へは何も出さない。
    writer: Option<String>,
    end: Option<End>,
}

#[derive(Clone)]
enum End {
    /// 共有へ押し出した結果（書いたあとの版）。
    Closed(Result<i64, Fail>),
    /// 写しに触る番が来なかった（何も始めていないので、並び直せる）。
    NoTurn,
}

/// いま乗れる便（写しごとに1つまで）。
static BOARDING: Mutex<Vec<Arc<Trip>>> = Mutex::new(Vec::new());

/// 途中で落ちた書込があっても続ける（守っている中身は、どの行でもそろっている）。
fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// 手を離すと `.0` を1回だけ行う（途中で落ちても、待っている人を残さない）。
struct Finally<F: FnMut()>(F);

impl<F: FnMut()> Drop for Finally<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

impl Trip {
    /// 乗れる便に乗る。無ければ自分が先頭の便を作る（`true`）。
    fn board(place: &Place) -> (Arc<Trip>, bool) {
        let mut now = held(&BOARDING);
        if let Some(t) = now.iter().find(|t| t.shared == place.shared && t.cache == place.cache) {
            t.set(|b| b.riders += 1);
            return (t.clone(), false);
        }
        let (shared, cache) = (place.shared.clone(), place.cache.clone());
        let t = Arc::new(Trip { shared, cache, seat: Mutex::default(), board: Mutex::default(), changed: Condvar::new() });
        now.push(t.clone());
        (t, true)
    }

    /// もう乗せない。
    fn shut(self: &Arc<Self>) {
        held(&BOARDING).retain(|t| !Arc::ptr_eq(t, self));
    }

    fn set(&self, f: impl FnOnce(&mut Board)) {
        f(&mut held(&self.board));
        self.changed.notify_all();
    }

    fn wait(&self, until: impl Fn(&Board) -> bool) -> MutexGuard<'_, Board> {
        self.changed.wait_while(held(&self.board), |b| !until(b)).unwrap_or_else(|e| e.into_inner())
    }

    /// 相乗りして書く。この便で書けなかった（番が来ない・時間切れ）なら `None`＝並び直す。
    fn ride<T, E: From<Fail> + From<rusqlite::Error>>(
        &self,
        place: &Place,
        uid: &str,
        f: &mut Option<impl FnOnce(&Connection) -> Result<T, E>>,
    ) -> Option<Result<(T, i64), E>> {
        let v = {
            let _off = Finally(|| self.set(|b| b.riders -= 1));
            let opened = match &*self.wait(|b| b.opened.is_some() || b.end.is_some()) {
                Board { end: Some(End::Closed(Err(e))), .. } => return Some(Err(e.clone().into())),
                b => b.opened?,
            };
            let _seat = held(&self.seat);
            if opened.elapsed() > RIDE {
                return None;
            }
            let v = match write(&place.cache, f) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            held(&self.board).writer = Some(uid.to_string());
            v
        };
        let end = self.wait(|b| b.end.is_some()).end.clone();
        Some(match end {
            Some(End::Closed(r)) => r.map(|rev| (v, rev)).map_err(E::from),
            _ => unreachable!("開いた便は必ず閉じる"),
        })
    }

    /// 先頭として開き、自分のぶんを書き、相乗りした全員が書き終わったら閉じる。
    fn drive<T, E: From<Fail> + From<rusqlite::Error>>(
        self: &Arc<Self>,
        place: &Place,
        (login, pc, uid): (&str, &str, &str),
        by: Instant,
        f: &mut Option<impl FnOnce(&Connection) -> Result<T, E>>,
    ) -> Result<(T, i64), E> {
        // どこで抜けても乗り場を片付け、待っている人へ終わりを知らせる
        let _end = Finally(|| {
            self.shut();
            self.set(|b| {
                b.end.get_or_insert_with(|| End::Closed(Err(Fail::Unavailable(BROKEN.into()))));
            });
        });
        let (_turn, cyc) = loop {
            let Some(turn) = schedule_fetch::turn() else {
                self.set(|b| b.end = Some(End::NoTurn));
                return Err(place.busy().into());
            };
            match open(place, login, pc) {
                Ok(c) => break (turn, c),
                // ほかの端末が書いている最中。1〜3秒で空くので、断らずに待つ（待つあいだは番を返す＝読む側を止めない）
                Err(Fail::Held { .. }) if Instant::now() < by => drop(turn),
                Err(e) => {
                    self.set(|b| b.end = Some(End::Closed(Err(e.clone()))));
                    return Err(e.into());
                }
            }
            std::thread::sleep(LOCK_STEP);
        };
        self.set(|b| b.opened = Some(Instant::now()));
        // 途中で落ちても（パニック）錠は返す。返さないと、ほかの端末が期限まで待たされる
        let mine = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _seat = held(&self.seat);
            write(&place.cache, f)
        }));
        if matches!(mine, Ok(Ok(_))) {
            held(&self.board).writer = Some(uid.to_string());
        }
        self.shut();
        let writer = self.wait(|b| b.riders == 0).writer.take();
        let closed = match writer {
            Some(who) => close(cyc, &who),
            None => {
                cyc.abort();
                Err(Fail::Unavailable(BROKEN.into())) // 誰も書いていないので、これを待つ人は居ない
            }
        };
        self.set(|b| b.end = Some(End::Closed(closed.clone())));
        match mine {
            Ok(Ok(v)) => Ok((v, closed?)),
            Ok(Err(e)) => Err(e),
            Err(p) => std::panic::resume_unwind(p),
        }
    }
}

const BROKEN: &str = "一緒に書いていた別の書き込みが途中で止まったため、書けませんでした。もう一度どうぞ。";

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

    /// 写しに触る番はアプリに1つ＝試験どうしでも1つ。`run` を通す試験は1本ずつ行う
    /// （読み直しを絶えず回す試験が番を取り続け、並んだ別の試験が5秒待って断られた・Windows の CI で踏んだ）。
    fn alone() -> MutexGuard<'static, ()> {
        static ONE: Mutex<()> = Mutex::new(());
        held(&ONE)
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

    #[derive(Debug)]
    struct Said(#[allow(dead_code)] String); // 失敗の字（落ちたときに出す）

    impl From<Fail> for Said {
        fn from(e: Fail) -> Self {
            Said(format!("{e:?}"))
        }
    }

    impl From<rusqlite::Error> for Said {
        fn from(e: rusqlite::Error) -> Self {
            Said(e.to_string())
        }
    }

    /// 読み直しと書込が重なる場面（§9.826）: 読み直しは、書込が終わるまで手元の写しを置き換えない。
    /// 置き換えると、書いた行が消えたまま「書けた」と答えるか、書込が理由の分からない失敗になる。
    #[test]
    fn 読み直しが重なっても書いた行は消えない() {
        let _alone = alone();
        let d = scratch("turn");
        let p = place(&d);
        std::fs::create_dir_all(p.shared.parent().unwrap()).unwrap();
        schedule_fetch::create_empty(&p.shared, "").unwrap();
        Connection::open(&p.shared).unwrap().execute_batch("CREATE TABLE t(a)").unwrap();
        let read_at = plan_prep::Place { shared: Some(p.shared.clone()), cache: p.cache.clone() };
        let stop = std::sync::atomic::AtomicBool::new(false);
        let mut said = Vec::new();
        std::thread::scope(|s| {
            s.spawn(|| {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    schedule_watch::with(|w| w.invalidate()); // 「確かめた」を外し、毎回取り直させる
                    plan_prep::prepare_at(&read_at, plan_prep::live_settings());
                }
            });
            for i in 0..25 {
                let r = run(&p, "a", "PC-A", "u", |c| -> Result<(), Said> { Ok(c.execute("INSERT INTO t VALUES (?)", [i]).map(|_| ())?) });
                said.extend(r.err().map(|e| format!("{i}: {e:?}")));
            }
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        assert_eq!((said, rows(&p.shared), rows(&p.cache)), (vec![], 25, 25));
        std::fs::remove_dir_all(&d).ok();
    }

    /// 同時に来た書込は1つの便に相乗りする（§9.834）: 全部書け、共有への往復は件数よりずっと少ない。
    /// 断られた1件・途中で落ちた1件は自分のぶんだけが戻り、ほかの人を巻き込まない。
    #[test]
    fn 同時に来た書込は相乗りし断られた1件だけが戻る() {
        let _alone = alone();
        let d = scratch("ride");
        let p = Place { verify_delay: Duration::from_millis(200), ..place(&d) };
        run(&p, "a", "PC-A", "u", |c| -> Result<(), Said> { Ok(c.execute_batch("CREATE TABLE t(a)")?) }).unwrap();
        let one = |i: i64| {
            run(&p, "a", "PC-A", "u", |c| -> Result<(), Said> {
                std::thread::sleep(Duration::from_millis(5)); // 書くのに時間がかかっても、全員が書き終わるまで閉じない
                c.execute("INSERT INTO t VALUES (?)", [i])?;
                match i {
                    7 => Err(Said("断る".into())),
                    8 => panic!("途中で落ちる（この字は試験の一部）"),
                    _ => Ok(()),
                }
            })
        };
        let gate = std::sync::Barrier::new(24);
        let got: Vec<_> = std::thread::scope(|s| {
            let (one, gate) = (&one, &gate);
            let all: Vec<_> = (0..24)
                .map(|i| {
                    s.spawn(move || {
                        gate.wait();
                        one(i)
                    })
                })
                .collect();
            all.into_iter().map(|h| h.join()).collect()
        });
        let bad: Vec<usize> = (0..24).filter(|i| !matches!(got[*i], Ok(Ok(_)))).collect();
        let why = bad.iter().filter_map(|i| got[*i].as_ref().ok()).collect::<Vec<_>>();
        assert_eq!((&*bad, rows(&p.shared), rows(&p.cache)), (&[7, 8][..], 22, 22), "{why:?}");
        let trips = schedule_fetch::shared_revision(&p.shared).unwrap() - 1;
        assert!(trips <= 3, "24件が{trips}便");
        assert!(!p.lock_path().exists(), "錠は返してある");
        std::fs::remove_dir_all(&d).ok();
    }

    /// 1件に時間のかかる PC でも、待てるあいだは断らない（1便が受け続けるのは2秒なので、残りは次の便、その次の便へ回る）。
    #[test]
    fn 書くのが遅いパソコンでも同時に来た全員が書ける() {
        let _alone = alone();
        let d = scratch("slow");
        let p = place(&d);
        run(&p, "a", "PC-A", "u", |c| -> Result<(), Said> { Ok(c.execute_batch("CREATE TABLE t(a)")?) }).unwrap();
        let gate = std::sync::Barrier::new(9);
        let odd: Vec<String> = std::thread::scope(|s| {
            let (p, gate) = (&p, &gate);
            let one = move |i: i64| {
                gate.wait();
                run(p, "a", "PC-A", "u", |c| -> Result<(), Said> {
                    std::thread::sleep(Duration::from_millis(550));
                    Ok(c.execute("INSERT INTO t VALUES (?)", [i]).map(|_| ())?)
                })
            };
            let all: Vec<_> = (0..9).map(|i| s.spawn(move || one(i))).collect();
            all.into_iter().filter_map(|h| h.join().unwrap().err()).map(|e| format!("{e:?}")).collect()
        });
        assert_eq!((odd, rows(&p.shared)), (vec![], 9));
        std::fs::remove_dir_all(&d).ok();
    }

    /// 便の最後に押し出せなければ、相乗りした全員が「書けなかった」と知る（1人だけ「書けた」と答えない）。
    #[test]
    fn 押し出せなければ相乗りした全員へ同じ理由を返す() {
        let _alone = alone();
        let d = scratch("rideall");
        let p = Place { verify_delay: Duration::from_millis(200), ..place(&d) };
        run(&p, "a", "PC-A", "u", |c| -> Result<(), Said> { Ok(c.execute_batch("CREATE TABLE t(a)")?) }).unwrap();
        let sql = format!("UPDATE [{META_TABLE}] SET [改訂番号]=[改訂番号]+5");
        let gate = std::sync::Barrier::new(6);
        let wrote = std::thread::scope(|s| {
            let (p, sql, gate) = (&p, &sql, &gate);
            let all: Vec<_> = (0..6)
                .map(|i| {
                    s.spawn(move || {
                        gate.wait();
                        run(p, "a", "PC-A", "u", |c| -> Result<(), Said> {
                            Connection::open(&p.shared)?.execute(sql, [])?; // 書いているあいだに、ほかの PC が共有の版を進めた
                            Ok(c.execute("INSERT INTO t VALUES (?)", [i]).map(|_| ())?)
                        })
                    })
                })
                .collect();
            all.into_iter().map(|h| h.join().unwrap()).filter(|r| r.is_ok()).count()
        });
        assert_eq!((wrote, rows(&p.shared)), (0, 0));
        assert!(!p.lock_path().exists(), "断っても錠は返す");
        std::fs::remove_dir_all(&d).ok();
    }

    /// 先頭が開けなければ（別の PC が錠を持つ）、相乗りした人も待たされ続けずに、同じ持ち主の名前で断られる。
    /// ほかの端末が書いている最中に来ても、断らずに空くのを待って書く（§9.843）。
    #[test]
    fn ほかの端末の錠が空くまで待ってから書く() {
        let _alone = alone();
        let d = scratch("queue");
        let p = place(&d);
        run(&p, "a", "PC-A", "u", |c| -> Result<(), Said> { Ok(c.execute_batch("CREATE TABLE t(a)")?) }).unwrap();
        p.write_lock("b", "PC-B", "よその錠", Local::now().naive_local()).unwrap();
        let from = Instant::now();
        let r = std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(500));
                p.release_lock("よその錠");
            });
            run(&p, "a", "PC-A", "u", |c| -> Result<(), Said> { Ok(c.execute("INSERT INTO t VALUES (1)", []).map(|_| ())?) })
        });
        assert!(r.is_ok() && from.elapsed() >= Duration::from_millis(400), "{r:?} {:?}", from.elapsed());
        assert_eq!(rows(&p.shared), 1);
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn 先頭が開けなければ相乗りした人も同じ理由で断られる() {
        let _alone = alone();
        let d = scratch("ridelock");
        let p = Place { verify_delay: Duration::from_millis(200), ..place(&d) };
        p.write_lock("b", "PC-B", "theirs", Local::now().naive_local()).unwrap();
        let (trip, first) = Trip::board(&p);
        assert!(first);
        let asked = std::thread::scope(|s| {
            let rider = s.spawn(|| run(&p, "a", "PC-A", "u", |_| -> Result<(), Said> { Ok(()) }));
            drop(trip.wait(|b| b.riders == 1));
            let mine = trip.drive(&p, ("a", "PC-A", "u"), Instant::now(), &mut Some(|_: &Connection| -> Result<(), Said> { Ok(()) }));
            [mine.unwrap_err().0, rider.join().unwrap().unwrap_err().0]
        });
        assert!(asked.iter().all(|t| t.contains("PC-B")), "{asked:?}");
        assert!(held(&trip.board).riders == 0 && p.lock_path().exists(), "他人の錠は消さない");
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

    /// 取り直しはできたのに、反映の直前に共有の版を読めない（同期の途中）: 確かめないまま押し出さない（§9.638）。
    #[test]
    fn a_shared_file_broken_before_the_push_is_not_overwritten() {
        let d = scratch("f");
        let p = place(&d);
        let now = at("2026-12-13T10:00:00");
        Cycle::begin(&p, "a", "PC-A", "tok1", now).unwrap().end("u", now).unwrap();
        for broken in [&b"not a database, just padding text ...................................."[..], b""] {
            let good = std::fs::read(&p.shared).unwrap();
            let c = Cycle::begin(&p, "a", "PC-A", "tok2", now).unwrap();
            std::fs::write(&p.shared, broken).unwrap();
            assert!(matches!(c.end("u", now), Err(Fail::Unavailable(_))));
            assert_eq!(std::fs::read(&p.shared).unwrap(), broken, "踏んでいない");
            assert!(!p.lock_path().exists(), "断っても錠は返す");
            std::fs::write(&p.shared, good).unwrap();
        }
        std::fs::remove_dir_all(&d).ok();
    }

    /// 確かめの待ち: ファイルサーバーは短く、クラウド同期は長く（結果整合）。決めた設定があればそれが勝つ（§9.267）。
    #[test]
    fn the_recheck_wait_follows_the_kind_of_the_share() {
        let wait = |shared: &str, cfg: &Map<String, Value>| place_of(Path::new(shared), Path::new("c"), cfg).verify_delay.as_millis();
        let none = Map::new();
        assert_eq!(wait(r"\\srv\share\WaveLog\schedule.sqlite3", &none), VERIFY_MS_NETWORK as u128);
        assert_eq!(wait(r"C:\Users\me\Box\WaveLog\schedule.sqlite3", &none), VERIFY_MS_CLOUD as u128);
        let mut set = Map::new();
        set.insert("schedule_lock_verify_delay_ms".into(), "0".into());
        assert_eq!(wait(r"C:\Users\me\Box\WaveLog\schedule.sqlite3", &set), 0);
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
