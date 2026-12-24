//! 共有の写しを作る係の**常駐の部分**（`backend/db_mirror.py` の周回・錠・公開・口の置き換え・§9.664）。
//!
//! 書き手は Rust だけ（Python の `db_mirror.py` は消した）。窓の exe と HTTP の入口（`wavelog-serve`）が起動時に [`start`] を呼ぶ。
//!
//! - 結果の扱い・周回の組み立ては [`crate::mirror_state::Book`]（試験表で Python と比べ済み）。ここは**錠・時計・設定・控え・ログ**を足すだけ。
//! - 写し直しは1本ずつ（`inner` の錠）。画面の読み（`local_copy`）は台帳のファイルを読むだけなので写している最中も待たない。
//! - 最初の周回が済むまでは読む側が待つ（`FIRST_WAIT_SEC`）。前回の起動の写しを出さない。

use crate::mirror::{self, cache_dir, copied, enabled_of, interval_of, update_mode_of, DEFAULT_INTERVAL_SEC};
use crate::mirror_state::{Book, Cfg, Item, Level, Target};
use crate::mirror_targets::{records_targets, targets, ShareScan};
use crate::{datasource, error_reply, master, paths, Ask, Reply};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 起動して最初の周回が済むまで、読む側が待つ長さ（§9.463）。
pub const FIRST_WAIT_SEC: f64 = 30.0;
/// 状態の控えの版（読む側が見る）。
const STATE_VERSION: i64 = 1;

pub struct Service {
    /// 写し直しは1本ずつ（背景の周回と「再読込」が同じ`.tmp`へ書かない・§9.463）。**写しているあいだずっと持つので、読む側は取らない**
    inner: Mutex<Book>,
    /// 設備フォルダの一覧の覚え。写し直しの錠とは別（読む側もここを聞くので、写し終わりを待たせない・§9.829）
    scan: Mutex<ShareScan>,
    /// 背景の周回を始めたか（始めていないプロセスで最初の周回を待たない）
    running: AtomicBool,
    /// この端末が書いた測定データ（写さない・§9.268）。写し直しの錠とは別（書込の最中に待たせない）
    written: Mutex<HashSet<String>>,
    /// 設備フォルダの一覧を次に使うとき取り直す（この端末が新しい設備のフォルダを作った直後の記録を、覚えの切れる20秒後まで見落とさない）
    rescan: AtomicBool,
    /// 最初の周回が済んだか
    first: (Mutex<bool>, Condvar),
    /// 起こす合図（`wake`）
    wake: (Mutex<bool>, Condvar),
    /// 控えに載せる設定と読み込み先（周回の頭で取り直す・1件ごとにマスタを開き直さない）
    pub_cfg: Mutex<Option<Map<String, Value>>>,
}

static SERVICE: OnceLock<Service> = OnceLock::new();

/// 写しの置き場と、写して読む設定か（読む側の `mirror_read` の材料）。
pub fn read_view() -> Option<(PathBuf, bool)> {
    live().map(|l| (l.cache, l.cfg.enabled))
}

/// 設定のパス（測定データの共有の置き場・閲覧用複製）。
pub fn records_paths() -> (Option<PathBuf>, Option<PathBuf>) {
    (cfg_path("records_share_dir"), cfg_path("records_backup_export_path"))
}

pub fn service() -> &'static Service {
    SERVICE.get_or_init(|| Service {
        inner: Mutex::new(Book::default()),
        scan: Mutex::new(ShareScan::default()),
        running: AtomicBool::new(false),
        written: Mutex::new(HashSet::new()),
        rescan: AtomicBool::new(false),
        first: (Mutex::new(false), Condvar::new()),
        wake: (Mutex::new(false), Condvar::new()),
        pub_cfg: Mutex::new(None),
    })
}

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

// ---------------------------------------------------------------- 設定（パス設定マスタの今の値）
struct Live {
    cache: PathBuf,
    cfg: Cfg,
}

fn live() -> Option<Live> {
    let root = crate::env::root()?;
    let c = master::path_config(root, &paths::std_env);
    let get = |k: &str| master::path_config_value(&c, k);
    let sec = get("db_mirror_interval_sec").map_or(json!(DEFAULT_INTERVAL_SEC), Value::String);
    Some(Live {
        cache: cache_dir(&paths::work_dir(root, &paths::std_env)),
        cfg: Cfg {
            auto: update_mode_of(get("db_mirror_update").as_deref()) == "auto",
            interval_sec: interval_of(&sec),
            enabled: enabled_of(get("db_mirror_enabled").as_deref()),
        },
    })
}

fn cfg_path(key: &str) -> Option<PathBuf> {
    let v = datasource::dbs()?.cfg.get(key)?.as_str()?.to_string();
    (!v.is_empty()).then(|| PathBuf::from(v))
}

fn sources() -> Vec<(String, Value)> {
    datasource::dbs().map(|d| d.entries.clone()).unwrap_or_default()
}

// ---------------------------------------------------------------- ログ（app.log）
pub(crate) fn app_log(level: Level, text: &str) {
    crate::log_file::write("app.log", if level == Level::Info { "INFO" } else { "WARNING" }, "app", text);
}

fn flush_logs(book: &mut Book) {
    for (l, t) in book.take_logs() {
        app_log(l, &t);
    }
}

// ---------------------------------------------------------------- 状態の控え（`_mirror_state.json`・§9.651）
/// 周回が読んでいる設定と、データソースの読み込み先（手元のファイルだけ）。
fn config_snapshot(cfg: Cfg) -> Map<String, Value> {
    let mut src = Map::new();
    for (k, e) in sources() {
        let role = e.get("role").and_then(Value::as_str).unwrap_or("");
        let p = e.get("path").and_then(Value::as_str);
        let pattern = e.get("pattern").and_then(Value::as_str).is_some_and(|s| !s.is_empty());
        let shown = if role != "readonly" || (!cfg.enabled && !pattern) { p } else { None };
        src.insert(k, shown.map_or(Value::Null, |s| json!(s)));
    }
    let mut m = Map::new();
    m.insert("enabled".into(), json!(cfg.enabled));
    m.insert("mode".into(), json!(if cfg.auto { "auto" } else { "manual" }));
    m.insert("intervalSec".into(), json!(cfg.interval_sec));
    m.insert("sources".into(), Value::Object(src));
    m
}

impl Service {
    /// いまの状態を控える。**失敗しても写しを止めない**。`refresh` なら設定と読み込み先を取り直す。
    fn publish(&self, cache: &Path, book: &Book, refresh_cfg: Option<Cfg>) {
        let mut guard = self.pub_cfg.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = refresh_cfg {
            *guard = Some(config_snapshot(c));
        }
        let Some(base) = guard.as_ref() else {
            return;
        };
        let mut doc = base.clone();
        let items: Map<String, Value> = book
            .status()
            .iter()
            .map(|(k, it)| {
                let mut it = it.clone();
                // 写せない理由の種類と人の言葉（§9.619）。画面と Python の呼び手が同じ答えを読む
                let why = mirror::explain(&Value::Object(it.clone()));
                if !why.is_null() {
                    it.insert("why".into(), why);
                }
                (k.clone(), Value::Object(it))
            })
            .collect();
        doc.insert("version".into(), json!(STATE_VERSION));
        doc.insert("writtenAt".into(), json!(now()));
        doc.insert("replaceStats".into(), json!({}));
        doc.insert("items".into(), Value::Object(items));
        let dst = mirror::state_path(cache);
        let _ = std::fs::create_dir_all(cache);
        let tmp = dst.with_extension("json.tmp");
        if std::fs::write(&tmp, serde_json::to_vec(&Value::Object(doc)).unwrap_or_default()).is_ok() {
            let _ = crate::atomic_io::replace(&tmp, &dst, 0.5);
        }
    }

    /// 設備フォルダの一覧の覚え（取り直す印があれば捨ててから使う）。
    fn scan(&self) -> MutexGuard<'_, ShareScan> {
        let mut g = self.scan.lock().unwrap_or_else(|e| e.into_inner());
        if self.rescan.swap(false, Ordering::SeqCst) {
            g.forget();
        }
        g
    }

    fn all_targets(&self) -> Vec<Target> {
        let written = self.written.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let (share, export) = (cfg_path("records_share_dir"), cfg_path("records_backup_export_path"));
        targets(&sources(), &mut self.scan(), share.as_deref(), export.as_deref(), &written)
    }

    fn record_targets(&self) -> Vec<Target> {
        let written = self.written.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let (share, export) = (cfg_path("records_share_dir"), cfg_path("records_backup_export_path"));
        records_targets(&mut self.scan(), share.as_deref(), export.as_deref(), &written)
    }

    /// 1周ぶん（自動なら写し直し・手動なら確かめるだけ）。周回の頭と終わりに控える。
    fn cycle(&self) -> Vec<Item> {
        let Some(lv) = live() else {
            return vec![];
        };
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let book = &mut *g;
        self.publish(&lv.cache, book, Some(lv.cfg));
        let ts = self.all_targets();
        let out = book.cycle(&lv.cache, &ts, lv.cfg, &now, &std_sleep);
        flush_logs(book);
        self.publish(&lv.cache, book, None);
        out
    }

    /// 全部の対象を確かめて写し直す（「再読込」）。変わっていない元は写し直さない。
    pub fn refresh_all(&self) -> Vec<Item> {
        let Some(lv) = live() else {
            return vec![];
        };
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let book = &mut *g;
        let ts = self.all_targets();
        let out = book.refresh_all(&lv.cache, &ts, lv.cfg, &now, &std_sleep);
        flush_logs(book);
        self.publish(&lv.cache, book, Some(lv.cfg));
        out
    }

    /// 他の端末が書く測定データの写しを**いま**確かめる。写し直したファイルの数。
    pub fn refresh_records(&self, manual: bool) -> usize {
        let Some(lv) = live() else {
            return 0;
        };
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let book = &mut *g;
        let ts = self.record_targets();
        let n = book.refresh_records(&lv.cache, manual, &ts, lv.cfg, &now, &std_sleep);
        flush_logs(book);
        self.publish(&lv.cache, book, Some(lv.cfg));
        n
    }

    /// 測定データを読む計画の材料（設備ごとのファイル全部・写す対象・この端末が書いたファイル）。
    pub fn records_inputs(&self) -> (Vec<PathBuf>, Vec<Target>, HashSet<String>) {
        let files = self.scan().files(cfg_path("records_share_dir").as_deref());
        let targets = self.record_targets();
        let written = self.written.lock().unwrap_or_else(|e| e.into_inner()).clone();
        (files, targets, written)
    }

    pub fn note_written(&self, path: &str) {
        let fresh = self.written.lock().unwrap_or_else(|e| e.into_inner()).insert(path.to_string());
        if fresh {
            self.rescan.store(true, Ordering::SeqCst);
            self.wake(); // 写す対象から外れるので、次の周回で台帳を作り直させる
        }
    }

    pub fn wake(&self) {
        *self.wake.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.wake.1.notify_all();
    }

    fn set_first(&self) {
        *self.first.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.first.1.notify_all();
    }

    /// 起こしてから最初の周回がまだ済んでいないか（手元にあるのは前回の起動の写し）。
    fn first_pending(&self) -> bool {
        self.running.load(Ordering::SeqCst) && !*self.first.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 最初の周回が済むまで待つ（済んでいれば待たない）。
    fn wait_first(&self, sec: f64) {
        let g = self.first.0.lock().unwrap_or_else(|e| e.into_inner());
        let _ = self.first.1.wait_timeout_while(g, Duration::from_secs_f64(sec), |done| !*done);
    }

    /// 次の周回まで待つ。起こされたらすぐ戻る。届かなかった元があれば早める（`next_wait_sec`・`retry_at`）。1秒刻みで見るのは手元の値だけ。
    fn sleep_until_next(&self) {
        let (deadline, mut retry);
        {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let wait = live().map_or(60, |l| g.next_wait_sec(l.cfg));
            deadline = now() + wait as f64;
            retry = g.retry_at();
        }
        loop {
            let due = retry.map_or(deadline, |r| deadline.min(r));
            let left = due - now();
            if left <= 0.0 {
                return;
            }
            let g = self.wake.0.lock().unwrap_or_else(|e| e.into_inner());
            let (g, _) =
                self.wake.1.wait_timeout_while(g, Duration::from_secs_f64(left.min(1.0)), |w| !*w).unwrap_or_else(|e| e.into_inner());
            if *g {
                return;
            }
            drop(g);
            retry = self.inner.lock().unwrap_or_else(|e| e.into_inner()).retry_at();
        }
    }

    fn run(&self) {
        // 最初の周回は待たずに回す（§9.463）。済むまでは読む側が待つ
        self.guarded_cycle();
        self.set_first();
        sweep_former_cache();
        loop {
            *self.wake.0.lock().unwrap_or_else(|e| e.into_inner()) = false;
            self.sleep_until_next();
            self.guarded_cycle();
        }
    }

    fn guarded_cycle(&self) {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.cycle())).is_err() {
            app_log(Level::Warning, "写しの更新に失敗しました: 内部のエラー");
        }
    }
}

fn std_sleep(sec: f64) {
    std::thread::sleep(Duration::from_secs_f64(sec));
}

/// 置き場が手元へ移っていたら、前の置き場に残った自分の生成物だけを片付ける（1度だけ・§9.109）。
fn sweep_former_cache() {
    let Some(root) = crate::env::root() else {
        return;
    };
    if paths::work_dir_reason(root, &paths::std_env).is_empty() {
        return;
    }
    let old = cache_dir(&paths::db_dir(root, &paths::std_env));
    let now_dir = cache_dir(&paths::work_dir(root, &paths::std_env));
    if old == now_dir || !old.is_dir() {
        return;
    }
    let Ok(rd) = std::fs::read_dir(&old) else {
        return;
    };
    let mut gone = 0;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if e.path().is_file()
            && (name == "_mirror.json" || name.ends_with(".sqlite3") || name.ends_with(".sqlite3.tmp"))
            && crate::atomic_io::unlink(&e.path(), 0.2, true)
        {
            gone += 1;
        }
    }
    if gone > 0 {
        app_log(Level::Info, &format!("前の置き場に残っていた写しを{gone}件片付けました({})", old.to_string_lossy()));
    }
}

/// 背景の周回を始める（多重起動しない）。窓と HTTP の入口が、アプリの根を決めたあとに1回呼ぶ。
pub fn start() -> bool {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() {
        return false;
    }
    service().running.store(true, Ordering::SeqCst); // 裏の糸が動き出す前に聞かれても「まだ」と答える
    std::thread::Builder::new().name("db-mirror".into()).spawn(|| service().run()).is_ok()
}

// ---------------------------------------------------------------- 口（一覧の「再読込」）
fn body_json(ask: &Ask) -> Value {
    serde_json::from_slice(ask.body).unwrap_or(Value::Null)
}

/// その元の、いま手元にある写し（無ければ None・写して読まない設定なら元そのもの）。最初の周回は待つ。
pub(crate) fn local_copy(key: &str, remote: &Path) -> Option<PathBuf> {
    let lv = live()?;
    if !lv.cfg.enabled {
        return remote.exists().then(|| remote.to_path_buf());
    }
    settled();
    copied(&lv.cache, key, &remote.to_string_lossy())
}

fn item_json(it: &Item) -> Value {
    Value::Object(it.clone())
}

/// 手元の写しが前回の起動のまま（最初の周回がまだ）か（§9.829）。
pub fn settling() -> bool {
    SERVICE.get().is_some_and(Service::first_pending)
}

/// 最初の周回が済むのを待つ（上限[`FIRST_WAIT_SEC`]秒・済んでいれば待たない）。
pub fn settled() {
    if settling() {
        service().wait_first(FIRST_WAIT_SEC);
    }
}

/// 今すぐ確かめ、元が変わっていれば写し直す（一覧の「再読込」・`wait` なら終えるまで待って結果を返す・§9.463）。
pub fn refresh_post(ask: &Ask) -> Reply {
    let wait = body_json(ask).get("wait").map(crate::pyish::truthy).unwrap_or(false);
    let Some(lv) = live() else {
        return error_reply(503, "root_unset", "アプリの置き場が決まっていません。");
    };
    if wait {
        let results: Vec<Value> = service().refresh_all().iter().map(item_json).collect();
        return Reply::json(200, &json!({"ok": true, "mode": if lv.cfg.auto { "auto" } else { "manual" }, "results": results}));
    }
    service().wake();
    Reply::json(200, &json!({"ok": true, "queued": true}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh() -> Service {
        Service {
            inner: Mutex::new(Book::default()),
            scan: Mutex::new(ShareScan::default()),
            running: AtomicBool::new(false),
            written: Mutex::new(HashSet::new()),
            rescan: AtomicBool::new(false),
            first: (Mutex::new(false), Condvar::new()),
            wake: (Mutex::new(false), Condvar::new()),
            pub_cfg: Mutex::new(None),
        }
    }

    #[test]
    fn first_cycle_gate_releases_waiters() {
        let s = fresh();
        let t0 = std::time::Instant::now();
        s.wait_first(0.05); // 最初の周回が済む前は待つ（上限で諦める）
        assert!(t0.elapsed() >= Duration::from_millis(40));
        s.set_first();
        let t1 = std::time::Instant::now();
        s.wait_first(5.0); // 済んだ後は待たない
        assert!(t1.elapsed() < Duration::from_millis(500));
    }

    /// 写している最中でも読む側は待たない（写し直しの錠を持たせたまま、読む側の材料が答える・§9.829）。
    #[test]
    fn readers_do_not_wait_for_a_copy_in_progress() {
        let s = std::sync::Arc::new(fresh());
        assert!(!s.first_pending()); // 周回を始めていないプロセスでは待たせない
        s.running.store(true, Ordering::SeqCst);
        let copying = s.inner.lock().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let reader = s.clone();
        std::thread::spawn(move || tx.send((reader.records_inputs().1.len(), reader.first_pending())));
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).expect("写し終わりを待っている"), (0, true));
        drop(copying);
        s.set_first();
        assert!(!s.first_pending());
    }

    #[test]
    fn a_file_this_terminal_has_just_made_is_listed_at_once() {
        let d = std::env::temp_dir().join(format!("wl-mirror-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let s = fresh();
        let count = || s.scan().files(Some(&d)).len();
        assert_eq!(count(), 0);
        std::fs::create_dir(d.join("新設備")).unwrap();
        let p = d.join("新設備").join("records.sqlite3");
        std::fs::write(&p, b"x").unwrap();
        assert_eq!(count(), 0, "覚えているあいだは走査しない");
        s.note_written(&p.to_string_lossy());
        assert_eq!(count(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn wake_cuts_the_sleep_short() {
        let s = fresh();
        s.wake();
        let t = std::time::Instant::now();
        s.sleep_until_next();
        assert!(t.elapsed() < Duration::from_secs(3), "起こす合図が残っていれば眠らない");
    }

    #[test]
    fn written_files_are_kept_apart_from_the_refresh_lock() {
        let s = fresh();
        let _held = s.inner.lock().unwrap(); // 写し直しの最中でも書込の知らせは待たされない
        s.note_written("/x/records.sqlite3");
        assert!(s.written.lock().unwrap().contains("/x/records.sqlite3"));
    }

    #[test]
    fn config_snapshot_names_the_policy() {
        let m = config_snapshot(Cfg { auto: false, interval_sec: 30, enabled: true });
        assert_eq!(m["mode"], "manual");
        assert_eq!(m["enabled"], true);
        assert!(m["sources"].is_object());
    }
}
