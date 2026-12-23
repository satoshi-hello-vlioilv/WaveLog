//! アプリの中身（Python・program/sidecar.py・§9.544）を子プロセスで起こし、パイプの枠で問い合わせる。**ポートは使わない**。
//!
//! - 問い合わせごとに番号（id）を付けて送り、答えは読み手の糸が番号で持ち主へ返す（長い問い合わせが短いものを待たせない）
//! - 窓が終わればこの値が捨てられ、標準入力が閉じる → Python は入力の終わりを見て自分で終わる
//!   （親が強制終了されてもパイプは OS が閉じるので、子は残らない）
//! - 子が途中で止まったら、待っている問い合わせへ失敗を返し、Supervisor が次の問い合わせで起こし直す
//! - 逆向きの呼び出し（§9.661）: Python が `cid` つきの枠で送ってきた問い合わせへ、読み手の糸が別の糸で `wavelog_core::call`（Rust が答えるルートだけ）
//!   を呼んで答える。窓にはポートが無いので、Python が Rust を呼べるのはこの道だけ
//! - 枠の約束の版（`protocol`）が窓と違えば起こさない（exe は手元へ写し、Python は共有から読むので、更新で版がずれうる）

use crate::frame::{read_frame, write_frame};
use crate::locate::Python;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 答えと問い合わせの形は業務の入口（`wavelog_core`）と同じ物（窓・HTTP の入口・Rust の答えが1つの形を使う）。
pub use wavelog_core::{Ask, Reply};

/// 枠の約束の版。program/sidecar.py の PROTOCOL と同じ数（枠の形を変えたら両方を1つ上げる）。
pub const PROTOCOL: u64 = 2;
/// 片付け（書込役・編集セッション・在席）に Python が使う持ち時間は3秒（watchdog.TEARDOWN_BUDGET_SEC）。
/// 入力を閉じてからこれだけ待ち、終わらなければ止める（片付けの途中で止めない）。
const STOP_WAIT: Duration = Duration::from_millis(5000);
/// 止めたあと、本当に終わったと見えるまで待つ長さ（その間に入れ替えを始めない）。
const KILL_WAIT: Duration = Duration::from_millis(3000);

/// 起動の途中の知らせ（起動前の確認の進み具合）を受ける係。
pub type Progress = Arc<dyn Fn(&Value) + Send + Sync>;

pub struct Sidecar {
    /// 書き口。終わるときに先に閉じる（閉じれば Python は入力の終わりを見て自分で終わる）
    stdin: Arc<Mutex<Option<BufWriter<ChildStdin>>>>,
    pending: Arc<Mutex<HashMap<u64, Sender<Reply>>>>,
    next: AtomicU64,
    alive: Arc<AtomicBool>,
    child: Mutex<Child>,
    /// 止めた印（`shutdown()`は1回だけ。止めるのは`Supervisor::stop()`と`Drop`の両方から来る）
    stopped: AtomicBool,
    /// 準備できたときの知らせ（版・指紋・Python の場所・起動にかかった秒）
    pub ready: Value,
}

impl Sidecar {
    /// 起こして「準備できた」を待つ。起動できない理由（Python の誤り）はそのまま返す。
    pub fn spawn(py: &Python, program: &Path, log_dir: &Path, wait: Duration, progress: &Progress) -> Result<Sidecar, String> {
        std::fs::create_dir_all(log_dir).ok();
        let err_log = log_dir.join("sidecar_stderr.log");
        let stderr = std::fs::File::create(&err_log).map(Stdio::from).unwrap_or_else(|_| Stdio::null());
        let mut cmd = Command::new(&py.exe);
        cmd.args(&py.args)
            .arg("-X")
            .arg("utf8")
            .arg(program.join("sidecar.py"))
            .current_dir(program)
            .env("PYTHONIOENCODING", "utf-8")
            .env("WAVELOG_SHELL", "desktop")
            // 窓が何から作られたか・どこで動いているか（§9.552。答えは backend/desktop_shell.py の1箇所）
            .env("WAVELOG_SHELL_COMMIT", env!("WAVELOG_BUILD_COMMIT"))
            .env("WAVELOG_SHELL_EXE", std::env::current_exe().unwrap_or_default())
            // 入口（ショートカットの行き先・§9.554）。ショートカットを作る・付け替えるのは Python（desktop_shortcut.py）
            .env("WAVELOG_SHELL_ENTRY", crate::launch::entry_path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().map_err(|e| format!("Python を起動できません（{}）: {e}", py.exe.display()))?;
        let stdin = child.stdin.take().ok_or("標準入力を開けません")?;
        let mut out = BufReader::with_capacity(1 << 16, child.stdout.take().ok_or("標準出力を開けません")?);

        // 「準備できた」か「起動できない」まで読む。その前の「起動前の確認」の進み具合は起動画面へ流す。
        // 待つのは**知らせが途切れてから** wait まで（部品の導入は長くかかるが、進んでいる間は待つ）
        let (tx, rx) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            loop {
                let f = read_frame(&mut out);
                let done = !matches!(&f, Ok(Some(fr)) if fr.head["event"] == "progress");
                let _ = tx.send(f.map(|f| f.map(|f| f.head)));
                if done {
                    break;
                }
            }
            out
        });
        let first = loop {
            match rx.recv_timeout(wait) {
                Ok(Ok(Some(head))) if head["event"] == "progress" => progress(&head),
                other => break other,
            }
        };
        let ready = match first {
            Ok(Ok(Some(head))) if head["event"] == "ready" && head["protocol"].as_u64() != Some(PROTOCOL) => {
                let _ = child.kill();
                return Err(format!(
                    "窓とアプリの中身の版が食い違っています（窓 {PROTOCOL} / 中身 {}）。アプリを閉じて、デスクトップの起動アイコンから開き直してください。",
                    head["protocol"]
                ));
            }
            Ok(Ok(Some(head))) if head["event"] == "ready" => head,
            Ok(Ok(Some(head))) => {
                let _ = child.kill();
                // `error` が無い知らせ（準備できたの前に別の枠が来た等）も、中身を出して「理由不明」で終わらせない（§9.758）
                let why = head["error"].as_str().map(str::to_string).unwrap_or_else(|| format!("予期しない最初の知らせ {head}"));
                return Err(format!("アプリの中身（Python）が起動できませんでした: {why}"));
            }
            Ok(Ok(None)) | Ok(Err(_)) => {
                let _ = child.wait();
                return Err(format!("アプリの中身（Python）がすぐに終わりました。\n{}", tail(&err_log, 12)));
            }
            Err(_) => {
                let _ = child.kill();
                return Err(format!("アプリの中身（Python）が {} 秒たっても準備できません。\n{}", wait.as_secs(), tail(&err_log, 12)));
            }
        };
        let out = reader.join().map_err(|_| "読み手の糸が止まりました")?;

        let pending: Arc<Mutex<HashMap<u64, Sender<Reply>>>> = Arc::default();
        let alive = Arc::new(AtomicBool::new(true));
        let (p2, a2) = (pending.clone(), alive.clone());
        let stdin: Arc<Mutex<Option<BufWriter<ChildStdin>>>> = Arc::new(Mutex::new(Some(BufWriter::new(stdin))));
        let w2 = stdin.clone();
        std::thread::Builder::new().name("sidecar-reader".into()).spawn(move || read_loop(out, p2, a2, w2)).map_err(|e| e.to_string())?;
        Ok(Sidecar { stdin, pending, next: AtomicU64::new(1), alive, child: Mutex::new(child), stopped: AtomicBool::new(false), ready })
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// 1つ問い合わせて答えを待つ。送れない・止まった・時間切れは誤り（画面には 503/504 で返す）。
    pub fn request(&self, ask: &Ask, wait: Duration) -> Result<Reply, RequestError> {
        if !self.is_alive() {
            return Err(RequestError::Dead);
        }
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel();
        self.pending.lock().unwrap().insert(id, tx);
        let mut headers = serde_json::Map::new();
        for (k, v) in &ask.headers {
            // 同じ名前が並ぶときは HTTP と同じく「, 」でつなぐ
            let joined = match headers.get(k).and_then(Value::as_str) {
                Some(prev) => format!("{prev}, {v}"),
                None => v.clone(),
            };
            headers.insert(k.clone(), Value::from(joined));
        }
        let head = json!({"id": id, "method": ask.method, "path": ask.path, "query": ask.query, "headers": headers});
        let sent = match self.stdin.lock().unwrap().as_mut() {
            Some(w) => write_frame(w, &head, ask.body),
            None => Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe)),
        };
        if sent.is_err() {
            self.pending.lock().unwrap().remove(&id);
            self.alive.store(false, Ordering::SeqCst);
            return Err(RequestError::Dead);
        }
        match rx.recv_timeout(wait) {
            Ok(r) => Ok(r),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.pending.lock().unwrap().remove(&id);
                Err(RequestError::Timeout)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(RequestError::Died),
        }
    }
}

impl Sidecar {
    /// 起こしたプロセスの PID と、本当に動いている Python の PID（起動の合図の`pid`）。違えば入口（別名）を通っている（§9.571）。
    pub fn pids(&self) -> (u32, Option<u32>) {
        let spawned = self.child.lock().unwrap().id();
        let real = self.ready["pid"].as_u64().map(|p| p as u32).filter(|p| *p != spawned);
        (spawned, real)
    }
}

impl Sidecar {
    /// 止める（1回だけ）: 入力を閉じて自分で終わる（片付けてから）のを待ち、終わらなければ止める。
    /// **本物の Python が終わるまで**見る（§9.571）——入口（`WindowsApps\python.exe`）だけを見て止めると、本物が残って
    /// `program`を掴み、版の入れ替えが断られる。
    /// **写し（`Arc`）の数を問わずに止める**（§9.600）——窓を閉じた瞬間に途中の問い合わせが写しを持っていると、
    /// `Drop`が後回しになり、窓が先に終わって入口と本物が残った（CI の windows・入口役が残る）。
    pub fn shutdown(&self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        // 在席を閉じ、書込役をやめ、編集セッションを手放す（Python の片付けは入力を閉じた後で口に届かない・§9.677・§9.792）
        wavelog_core::presence_service::leave_remembered();
        wavelog_core::schedule_owner::leave();
        if let Ok(mut w) = self.stdin.lock() {
            drop(w.take()); // 出し切ってから閉じる
        }
        let (_, real) = self.pids();
        let mut child = self.child.lock().unwrap();
        let end = Instant::now() + STOP_WAIT;
        let mut child_done = false;
        while Instant::now() < end {
            child_done = child_done || matches!(child.try_wait(), Ok(Some(_)));
            if child_done && real.is_none_or(|p| !crate::proc::alive(p)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        if !child_done {
            let _ = child.kill();
            // 止める命令が効いても、OS の後始末が済まずに残ることがある（§9.793）。上限なしで待つと窓が閉じ終わらない
            let end = Instant::now() + KILL_WAIT;
            while Instant::now() < end && !matches!(child.try_wait(), Ok(Some(_))) {
                std::thread::sleep(Duration::from_millis(30));
            }
        }
        if let Some(p) = real.filter(|p| crate::proc::alive(*p)) {
            crate::proc::kill(p);
            let _ = crate::proc::wait_gone(p, KILL_WAIT);
        }
    }
}

impl Drop for Sidecar {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[derive(Debug, PartialEq)]
pub enum RequestError {
    /// 送る前から止まっている（次の問い合わせで起こし直す）
    Dead,
    /// 答えを待つ間に止まった
    Died,
    Timeout,
}

/// Python からの呼び出し（`cid` つきの枠）に答えて書き返す。読み手の糸を塞がないよう、答えるのは別の糸。
fn answer_call(f: crate::frame::Frame, writer: Arc<Mutex<Option<BufWriter<ChildStdin>>>>) {
    let spawned = std::thread::Builder::new().name("sidecar-call".into()).spawn(move || {
        let h = &f.head;
        let headers: Vec<(String, String)> = h["headers"]
            .as_object()
            .map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
            .unwrap_or_default();
        let ask = Ask {
            method: h["method"].as_str().unwrap_or("GET"),
            path: h["path"].as_str().unwrap_or("/"),
            query: h["query"].as_str().unwrap_or(""),
            headers,
            body: &f.body,
        };
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| wavelog_core::call(&ask)))
            .unwrap_or_else(|_| wavelog_core::error_reply(500, "rust_panic", "Rust の側が呼び出しの途中で止まりました"));
        let head =
            json!({"cid": h["cid"], "status": r.status, "headers": r.headers.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>()});
        if let Some(w) = writer.lock().unwrap().as_mut() {
            let _ = write_frame(w, &head, &r.body); // 書けない＝窓が終わる途中。Python は入力の終わりを見て自分で終わる
        }
    });
    let _ = spawned; // 糸を作れない（資源不足）ときは答えない: Python 側の時間切れが理由を言う
}

fn read_loop(
    mut out: BufReader<std::process::ChildStdout>,
    pending: Arc<Mutex<HashMap<u64, Sender<Reply>>>>,
    alive: Arc<AtomicBool>,
    writer: Arc<Mutex<Option<BufWriter<ChildStdin>>>>,
) {
    while let Ok(Some(f)) = read_frame(&mut out) {
        if f.head.get("cid").is_some() {
            answer_call(f, writer.clone());
            continue;
        }
        let id = f.head["id"].as_u64().unwrap_or(0);
        if id == 0 {
            continue; // 知らせ（今は ready だけ。答えではない）
        }
        let headers = f.head["headers"]
            .as_array()
            .map(|a| a.iter().filter_map(|kv| Some((kv.get(0)?.as_str()?.to_string(), kv.get(1)?.as_str()?.to_string()))).collect())
            .unwrap_or_default();
        let reply = Reply { status: f.head["status"].as_u64().unwrap_or(500) as u16, headers, body: f.body };
        if let Some(tx) = pending.lock().unwrap().remove(&id) {
            let _ = tx.send(reply);
        }
    }
    // 止まった: 待っている問い合わせへ知らせる（送り手を捨てると受け手は Disconnected）
    alive.store(false, Ordering::SeqCst);
    pending.lock().unwrap().clear();
}

/// 記録の終わりの数行（起動できない理由を画面に出すため）。
pub fn tail(path: &PathBuf, lines: usize) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let v: Vec<&str> = text.lines().collect();
    v[v.len().saturating_sub(lines)..].join("\n")
}

/// 中身の Python を1つ持ち、止まっていたら次の問い合わせで起こし直す係。
pub struct Supervisor {
    py: Python,
    program: PathBuf,
    log_dir: PathBuf,
    current: Mutex<Option<Arc<Sidecar>>>,
    progress: Progress,
    pub start_wait: Duration,
}

impl Supervisor {
    pub fn new(py: Python, program: PathBuf, log_dir: PathBuf, progress: Progress) -> Self {
        Supervisor { py, program, log_dir, current: Mutex::new(None), progress, start_wait: Duration::from_secs(120) }
    }

    /// いま動いているか（起こし直さずに見る）。終了ボタンのあと、中身が片付けて終わったかを待つのに使う。
    pub fn is_running(&self) -> bool {
        self.current.lock().unwrap().as_ref().is_some_and(|s| s.is_alive())
    }

    /// 動いている中身（無ければ・止まっていれば起こす）。
    pub fn get(&self) -> Result<Arc<Sidecar>, String> {
        let mut cur = self.current.lock().unwrap();
        if let Some(s) = cur.as_ref() {
            if s.is_alive() {
                return Ok(s.clone());
            }
        }
        *cur = None; // 古いものを捨てる（Drop で後始末）
        let s = Arc::new(Sidecar::spawn(&self.py, &self.program, &self.log_dir, self.start_wait, &self.progress)?);
        *cur = Some(s.clone());
        Ok(s)
    }

    /// 終わるとき: 中身を止める（入力を閉じる → Python が自分で終わる。終わらなければ止める）。
    /// 途中の問い合わせが写しを持っていても、ここで止める（写しの側は`Died`を受け取る・§9.600）。
    pub fn stop(&self) {
        let cur = self.current.lock().unwrap().take();
        if let Some(s) = cur {
            s.shutdown();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 本物の program/sidecar.py の代わり: 「準備できた」を言い、入力が閉じるまで待って終わるだけの Python。
    const FAKE_SIDECAR: &str = "import json, os, sys\n\
        sys.stdout.buffer.write((json.dumps({'id': 0, 'event': 'ready', 'protocol': 2, 'pid': os.getpid(), 'len': 0}) + '\\n').encode())\n\
        sys.stdout.buffer.flush()\n\
        sys.stdin.buffer.read()\n";

    fn fake_program(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wl-sidecar-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("sidecar.py"), FAKE_SIDECAR).unwrap();
        d
    }

    /// Python が `cid` つきの枠で Rust を呼び、答えを自分の標準エラーへ書くだけの偽の中身。
    const CALLING_SIDECAR: &str = "import json, os, sys\n\
        w = sys.stdout.buffer\n\
        w.write((json.dumps({'id': 0, 'event': 'ready', 'protocol': 2, 'pid': os.getpid(), 'len': 0}) + '\\n').encode()); w.flush()\n\
        for n, path in ((7, '/__core/ping'), (8, '/api/none')):\n\
        \tw.write((json.dumps({'cid': n, 'method': 'GET', 'path': path, 'query': '', 'headers': {}, 'len': 0}) + '\\n').encode()); w.flush()\n\
        got = {}\n\
        r = sys.stdin.buffer\n\
        while len(got) < 2:\n\
        \th = json.loads(r.readline()); b = r.read(h['len']); got[h['cid']] = [h['status'], b.decode()]\n\
        open(os.environ['CALL_OUT'], 'w').write(json.dumps(got))\n\
        r.read()\n";

    #[test]
    fn python_can_call_rust_over_the_frame() {
        let dir = std::env::temp_dir().join(format!("wl-sidecar-call-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("sidecar.py"), CALLING_SIDECAR).unwrap();
        let out = dir.join("out.json");
        std::env::set_var("CALL_OUT", &out);
        let sup = Supervisor::new(py(), dir.clone(), dir.join("logs"), Arc::new(|_: &Value| {}));
        let held = sup.get().expect("偽の中身を起こせる");
        let t0 = Instant::now();
        while !out.exists() && t0.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let got: Value = serde_json::from_str(&std::fs::read_to_string(&out).expect("Python が答えを受け取った")).unwrap();
        assert_eq!(got["7"][0], 200, "{got}");
        assert!(got["7"][1].as_str().unwrap().contains("\"by\":\"rust\""), "{got}");
        assert_eq!(got["8"][0], 404, "Rust が答えない道は Python へ回さず断る: {got}");
        drop(held);
        sup.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn py() -> Python {
        Python { exe: PathBuf::from(if cfg!(windows) { "python" } else { "python3" }), args: Vec::new() }
    }

    #[test]
    fn stop_ends_python_even_while_a_request_holds_it() {
        // 窓を閉じた瞬間に問い合わせが途中だと、その問い合わせが写し（Arc）を持っている。
        // stop() が写しを1つ捨てるだけだと Drop が後回しになり、窓が先に終わって Python が残った（CI の windows・入口役が残る）
        let dir = fake_program("stop");
        let sup = Supervisor::new(py(), dir.clone(), dir.join("logs"), Arc::new(|_: &Value| {}));
        let held = sup.get().expect("偽の中身を起こせる"); // 途中の問い合わせが持つ写し
        let pid = held.pids().0;
        assert!(crate::proc::alive(pid), "起こした物が動いている");
        sup.stop();
        assert!(crate::proc::wait_gone(pid, Duration::from_secs(3)), "写しが残っていても、止めたら Python は終わる");
        assert!(!sup.is_running(), "止めた後は動いていないと答える");
        drop(held); // 2回目の後始末は何もしない（止めた物をもう一度止めない）
        let _ = std::fs::remove_dir_all(&dir);
    }
}
