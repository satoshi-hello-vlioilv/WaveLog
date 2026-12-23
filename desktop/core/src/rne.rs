//! RNE 抽出の周回・手動実行・状態（前の `backend/rne_scheduler.py`・`routes/rne.py`・§9.810）。1件の中身は `rne_extract.rs`。
//!
//! **抽出を回すかと、一覧がどこを読むか（`sikalot_source`）は別の話。** 共有から読みながら手元に写しを作っておく・
//! 設定を試す、という使い方があるため。定期に回すかはパス設定の `rne_extract_enabled`（`auto`＝`local` のときだけ／`on`／`off`）
//! が決め、周回のたびに読み直す。手動は、資材（RNE・`symnavim.conf`）が置いてあればいつでも動く。
//!
//! 何を抽出するかはデータソースマスタの1か所（§9.79）。

use crate::datasource::{self, Dbs, Source};
use crate::path_config_read::{assets_dir, conf_path, output_path};
use crate::rne_extract::{Order, WORKER_ARG};
use crate::{env, master, mirror_service::app_log, mirror_state::Level, pyish, Ask, Reply};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const INTERVAL_DEFAULT: i64 = 900;
const INTERVAL_MIN: i64 = 60;
/// 1件を待つ長さ。過ぎたら働き手ごと終わらせる。
const TIMEOUT_SEC: u64 = 600;

/// 周回の1回ぶんに要る答え（毎回マスタから読み直す）。
struct Plan {
    root: &'static Path,
    dbs: &'static Dbs,
    cfg: Map<String, Value>,
}

impl Plan {
    fn now() -> Option<Plan> {
        let (root, dbs) = (env::root()?, datasource::dbs()?);
        Some(Plan { root, dbs, cfg: master::path_config_at(&dbs.master_path) })
    }

    /// 抽出の対象。RNE が書いてあり、「共有を読む」と**明に**決めていない物（決めた物は作っても誰も読まない・§9.168）。
    fn jobs(&self) -> Vec<&'static Source> {
        self.dbs.sources.iter().filter(|s| !s.rne.is_empty() && datasource::read_mode_value(&s.mode) != datasource::MODE_SHARE).collect()
    }

    fn conf(&self) -> PathBuf {
        conf_path(self.root, &self.cfg)
    }

    /// 定義のファイル（名前だけなら資材の置き場の `rne/` の下）。
    fn rne(&self, name: &str) -> PathBuf {
        crate::paths::normal(&crate::paths::join(&assets_dir(self.root, &self.cfg).join("rne"), name).to_string_lossy())
    }

    fn missing(&self) -> Vec<&'static str> {
        self.jobs().iter().filter(|s| !self.rne(&s.rne).exists()).map(|s| s.rne.as_str()).collect()
    }

    /// 資材がそろっているか（手動で動かせるか）。
    fn possible(&self) -> bool {
        self.conf().exists() && !self.jobs().is_empty() && self.missing().is_empty()
    }

    fn mode(&self) -> String {
        master::path_config_value(&self.cfg, "rne_extract_enabled").unwrap_or_else(|| "auto".into())
    }

    /// 定期に回すか。
    fn scheduled(&self) -> bool {
        match pyish::py_strip(&self.mode()).to_lowercase().as_str() {
            "on" => true,
            "off" => false,
            _ => self.dbs.sikalot_local,
        }
    }

    fn interval(&self) -> i64 {
        let raw = self.cfg.get("rne_extract_interval_sec").map(pyish::py_str_or_empty).unwrap_or_default();
        pyish::py_int_str(&raw).map_or(INTERVAL_DEFAULT, |n| n.max(INTERVAL_MIN))
    }
}

// ---------------------------------------------------------------- 直近の結果（画面へ「動いているか」を言う）
struct Last {
    started: Option<f64>,
    finished: Option<f64>,
    running: bool,
    trigger: &'static str,
    jobs: Vec<Value>,
}

static LAST: Mutex<Last> = Mutex::new(Last { started: None, finished: None, running: false, trigger: "", jobs: vec![] });

fn last() -> std::sync::MutexGuard<'static, Last> {
    LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn clock() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// 1件の見せ方。`r` が無ければ「まだ動いている」。
fn job_doc(name: &str, r: Option<&Value>) -> Value {
    let get = |k: &str| r.and_then(|r| r.get(k)).cloned().unwrap_or(Value::Null);
    json!({"name": name, "running": r.is_none(), "ok": r.map(|_| get("ok") == json!(true)), "rows": get("rows"), "columns": get("columns"),
           "elapsed": get("elapsed"), "error": pyish::py_str_or_empty(&get("error"))})
}

/// 動かす権利を取る（手動と定期を重ねない）。取れたら、画面には全部「動いている」と並ぶ。
fn claim(p: &Plan, trigger: &'static str) -> bool {
    let mut l = last();
    if l.running {
        return false;
    }
    let jobs = p.jobs().iter().map(|s| job_doc(&s.key, None)).collect();
    *l = Last { started: Some(clock()), finished: None, running: true, trigger, jobs };
    true
}

/// 全部を並べて1回動かす（[`claim`] のあと）。終わった物から画面の答えを書き換える。
fn run_batch(p: &Plan) {
    std::thread::scope(|scope| {
        for (i, s) in p.jobs().into_iter().enumerate() {
            scope.spawn(move || {
                let r = run_job(p, s).unwrap_or_else(|e| json!({"ok": false, "error": e}));
                let n = |k: &str| r.get(k).and_then(Value::as_f64).unwrap_or(0.0);
                if r.get("ok") == Some(&json!(true)) {
                    let held = if r.get("published") == Some(&json!(false)) {
                        "（出力ファイルが使われているので、次の回で置き換えます）"
                    } else {
                        ""
                    };
                    app_log(
                        Level::Info,
                        &format!("RNE抽出成功: {} ({}行 {}列 {:.1}秒){held}", s.key, n("rows"), n("columns"), n("elapsed")),
                    );
                } else {
                    app_log(
                        Level::Warning,
                        &format!("RNE抽出失敗: {}: {}", s.key, r.get("error").map(pyish::py_str_or_empty).unwrap_or_default()),
                    );
                }
                if let Some(slot) = last().jobs.get_mut(i) {
                    *slot = job_doc(&s.key, Some(&r));
                }
            });
        }
    });
    let mut l = last();
    l.running = false;
    l.finished = Some(clock());
}

/// 1件を働き手（自分と同じ exe の別のプロセス）に頼んで、答えを待つ。
fn run_job(p: &Plan, s: &Source) -> Result<Value, String> {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let local = env::local_root();
    let dir = local.join("work").join("rne_extract");
    std::fs::create_dir_all(&dir).map_err(|e| format!("作業フォルダを作れません: {e}"))?;
    let token = format!("{}_{}_{n}", s.key, std::process::id());
    let file = |ext: &str| dir.join(format!("{token}.{ext}"));
    let (ask, result, err, work) = (file("order.json"), file("result.json"), file("err.txt"), dir.join(&token));
    let order = Order {
        name: s.key.clone(),
        rne: p.rne(&s.rne),
        rne_name: s.rne.clone(),
        table: if s.table.is_empty() { "仕掛".into() } else { s.table.clone() },
        output: output_path(p.root, s),
        conf: p.conf(),
        backup: local.join("backup").join("rne_extract"),
        base: p.root.to_path_buf(),
        work: work.clone(),
        timeout_sec: TIMEOUT_SEC,
    };
    let done = (|| {
        std::fs::write(&ask, serde_json::to_vec(&order).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let code = start_worker(p.root, &[&ask, &result], &err)?;
        match std::fs::read(&result) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("抽出の答えを読めません: {e}")),
            Err(_) => {
                let said = std::fs::read(&err).map(|b| String::from_utf8_lossy(&b).trim().to_string()).unwrap_or_default();
                Err(format!("抽出の働き手が答えを返しませんでした（{code}）: {said}"))
            }
        }
    })();
    for f in [&ask, &result, &err] {
        let _ = std::fs::remove_file(f); // 後始末。残っても掃除（cleanup）が消す
    }
    let _ = std::fs::remove_dir_all(&work); // 途中で終わらせた働き手は自分で片付けられない
    done
}

/// 働き手を起こして終わるまで待つ（時間を過ぎたら終わらせる）。答えは終わり方の字。
fn start_worker(root: &Path, files: &[&PathBuf; 2], err: &Path) -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("自分の場所が分かりません: {e}"))?;
    let log = std::fs::File::create(err).map_err(|e| e.to_string())?;
    let mut c = Command::new(exe);
    c.arg(WORKER_ARG).args(files).current_dir(root).stdin(Stdio::null()).stdout(Stdio::null()).stderr(log);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: 黒い画面を出さない
    }
    let mut child = c.spawn().map_err(|e| format!("抽出の働き手を起こせません: {e}"))?;
    let end = Instant::now() + Duration::from_secs(TIMEOUT_SEC + 5); // 働き手が自分で切り上げるのを先に待つ
    loop {
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            return Ok(st.to_string());
        }
        if Instant::now() > end {
            let _ = child.kill();
            let _ = child.wait();
            return Err("抽出がタイムアウトしました".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// 周回を始める。回すかと間隔は毎回読み直すので、設定を変えても開き直さなくてよい。
pub fn start() {
    std::thread::spawn(|| loop {
        let wait = Plan::now().map_or(INTERVAL_DEFAULT, |p| {
            if p.scheduled() && p.possible() && claim(&p, "schedule") {
                run_batch(&p);
            }
            p.interval()
        });
        std::thread::sleep(Duration::from_secs(u64::try_from(wait).unwrap_or(60)));
    });
}

// ---------------------------------------------------------------- 口
fn not_ready() -> Reply {
    Reply::json(503, &json!({"error": "アプリの置き場がまだ決まっていません。"}))
}

pub fn status_get(_ask: &Ask) -> Reply {
    let Some(p) = Plan::now() else { return not_ready() };
    let jobs = p.jobs();
    let text = |x: PathBuf| x.to_string_lossy().into_owned();
    let outputs: Vec<Value> = jobs
        .iter()
        .map(|s| {
            let path = output_path(p.root, s);
            let st = std::fs::metadata(&path).ok();
            let at = st.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs_f64());
            json!({"name": s.key, "path": text(path), "exists": st.is_some(), "mtime": at, "size": st.map(|m| m.len())})
        })
        .collect();
    let sources: Vec<Value> = p
        .dbs
        .sources
        .iter()
        .map(|s| json!({"key": s.key, "label": s.label, "rne": s.rne, "output": text(output_path(p.root, s))}))
        .collect();
    let missing = p.missing();
    let there: Vec<&str> = jobs.iter().map(|s| s.rne.as_str()).filter(|r| !missing.contains(r)).collect();
    let l = last();
    Reply::json(
        200,
        &json!({"ok": true, "startedAt": l.started, "finishedAt": l.finished, "running": l.running, "trigger": l.trigger, "jobs": l.jobs,
                "source": if p.dbs.sikalot_local { "local" } else { "network" }, "scheduleMode": p.mode(), "enabled": p.scheduled(),
                "canRun": p.possible(), "intervalSec": p.interval(), "assetsDir": text(assets_dir(p.root, &p.cfg)), "confPath": text(p.conf()),
                "sources": sources, "assets": {"symnavimConf": p.conf().exists(), "rne": there, "rneMissing": missing}, "outputs": outputs}),
    )
}

/// 「今すぐ抽出」。数十秒かかるので裏で走らせ、画面は状態を聞き直して結果を見る。取得元に関わらず動かせる。
/// 読み直すだけなのでどのモードでも使えるが、切断された端末は断る。
pub fn run_post(_ask: &Ask) -> Reply {
    if let Some(r) = crate::master_http::denied("rne", "rne.rne_extract_run") {
        return r;
    }
    let Some(p) = Plan::now() else { return not_ready() };
    let no = |code: u16, error: String| Reply::json(code, &json!({"error": error}));
    let missing = p.missing();
    if !missing.is_empty() {
        let dir = assets_dir(p.root, &p.cfg).join("rne");
        return no(400, format!("抽出定義(RNE)が配置されていません: {}。{} へ配置してください。", missing.join(", "), dir.display()));
    }
    if !p.conf().exists() {
        return no(400, format!("接続情報 symnavim.conf が配置されていません({})。", p.conf().display()));
    }
    if !claim(&p, "manual") {
        return no(409, "抽出が既に実行中です。完了までお待ちください。".into());
    }
    std::thread::spawn(move || run_batch(&p));
    Reply::json(200, &json!({"ok": true, "started": true, "message": "抽出を開始しました。完了すると状態表示が更新されます。"}))
}
