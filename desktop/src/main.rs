//! 測定伝送システム（WaveLog）デスクトップ版の窓（Tauri）。設計は docs/DESKTOP_MIGRATION_DESIGN.md、記録は §9.544・§9.812。
//!
//! 役割の分け方:
//!   - この包み（窓）: 起動と終了・1つだけ起動・版をそろえる・静的ファイル・外のリンク
//!   - 業務（`wavelog_core`）: 画面が呼ぶ口の全部・DB と共有の読み書き・裏の周回。同じ exe の中で動く
//!   - 画面（WebView2）: HTML/JS/CSS。問い合わせは自前の仕組み（wavelog）で窓が受ける
//!
//! ポートを開かないので、プロキシ・ポートの取り合い・古いサーバーの残り・ハートビートによる推し量りが無い。
//! 書込役の LAN の受け口（PORT+1）は書込役になった端末だけが開く（`schedule_owner`・§9.792。画面のポートとは別・端末どうしの約束）。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod close;
mod install;
mod launch;
mod locate;
mod proc;
mod router;
mod update;

use router::{Native, Router};
use serde_json::json;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::webview::{DownloadEvent, NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use wavelog_core::{error_reply, Reply};

/// 自前の仕組みの名前。backend/config.py の DESKTOP_SCHEME と同じ（食い違うと URL の組み立てがずれる）。
const SCHEME: &str = "wavelog";
const TITLE: &str = "測定伝送システム";
const SELFTEST_JS: &str = include_str!("selftest.js");
const SELFTEST_LIMIT: Duration = Duration::from_secs(180);

/// 画面の置き場。Windows（WebView2）は http://wavelog.localhost/、ほかは wavelog://localhost/ になる（Tauri の決まり）。
fn app_url(path: &str) -> Url {
    let base = if cfg!(windows) { "http://wavelog.localhost" } else { "wavelog://localhost" };
    Url::parse(&format!("{base}{path}")).expect("app url")
}

fn is_app_url(u: &Url) -> bool {
    u.scheme() == SCHEME || u.host_str() == Some("wavelog.localhost")
}

/// 起動画面（desktop/splash。Tauri が tauri://localhost で出す）
fn is_splash(u: &Url) -> bool {
    u.scheme() == "tauri" || u.host_str() == Some("tauri.localhost")
}

/// 窓の記録（この PC の作業場所の logs/desktop.log）。業務の記録（launcher.log・app.log）とは別に、
/// 窓が確かめた事実（入口の渡し・版の入れ替え・起動の秒・終わり方）だけを残す。
fn log(line: &str) {
    let dir = locate::local_root().join("logs");
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("desktop.log")) {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = writeln!(f, "{t} {line}");
    }
}

/// 起動画面へ伝えること。画面が読み終わる前の分はためておき、読み終わったら流す。
#[derive(Default)]
struct Splash {
    loaded: AtomicBool,
    queue: Mutex<Vec<String>>,
}

impl Splash {
    fn say(&self, app: &AppHandle, js: String) {
        if self.loaded.load(Ordering::SeqCst) {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.eval(&js);
            }
        } else {
            self.queue.lock().unwrap().push(js);
        }
    }
    fn flush(&self, w: &WebviewWindow) {
        self.loaded.store(true, Ordering::SeqCst);
        for js in self.queue.lock().unwrap().drain(..) {
            let _ = w.eval(&js);
        }
    }
    fn step(&self, app: &AppHandle, id: &str, state: &str, detail: &str) {
        self.say(app, format!("splash.step(...{})", json!([id, state, detail])));
    }
    /// 版の段の知らせ（§9.606）。字は起動画面が決める（ここは何が起きたかを形で渡すだけ）。
    fn version(&self, app: &AppHandle, v: serde_json::Value) {
        self.say(app, format!("splash.version({v})"));
    }
    fn fail(&self, app: &AppHandle, title: &str, detail: &str) {
        log(&format!("FAIL {title}: {}", detail.replace('\n', " / ")));
        self.say(app, format!("splash.fail(...{})", json!([title, detail])));
        selftest_finish(app, &json!({"ok": false, "error": format!("{title}: {detail}")}));
    }
}

/// 自己診断の結果を書いて終わる（WAVELOG_SELFTEST が無ければ何もしない）。
fn selftest_finish(app: &AppHandle, result: &serde_json::Value) {
    if let Some(path) = std::env::var_os("WAVELOG_SELFTEST") {
        let _ = std::fs::write(&path, serde_json::to_vec_pretty(result).unwrap_or_default());
        let code = if result["ok"] == true { 0 } else { 1 };
        app.exit(code);
    }
}

/// 閉じる前の確かめ（`close.rs`・§9.556）。窓の×と画面の返事（`/__desktop/close`）が同じ1つを見る。
fn gate() -> &'static close::Gate {
    static G: OnceLock<close::Gate> = OnceLock::new();
    G.get_or_init(close::Gate::default)
}

/// 主の窓の×。失うものがあるかを画面に聞き、返事が無ければ待ち切って閉じる（`close.rs`）。
fn on_close_requested(w: &tauri::Window, api: &tauri::CloseRequestApi) {
    if w.label() != "main" {
        return;
    }
    match gate().request() {
        close::Decision::Ask(seq) => {
            api.prevent_close();
            if let Some(v) = w.app_handle().get_webview_window("main") {
                let _ = v.eval(close::ASK_JS);
            }
            let app = w.app_handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(close::ANSWER_WAIT);
                if gate().timeout(seq) == close::Decision::Close {
                    log("EXIT 窓を閉じた（画面が返事をしなかったので待ち切った）");
                    app.exit(0);
                }
            });
        }
        close::Decision::Hold => api.prevent_close(),
        _ => {}
    }
}

/// 窓そのものが答える問い合わせ（窓の情報・閉じる前の返事・自己診断の受け口）。
fn native(app: AppHandle, info: serde_json::Value) -> Native {
    Box::new(move |method, path, body| match (method, path) {
        ("POST", "/__desktop/close") => {
            let word = serde_json::from_slice::<serde_json::Value>(body).ok();
            let word = word.as_ref().and_then(|v| v["answer"].as_str()).unwrap_or("");
            if gate().answer(word) == close::Decision::Close {
                log("EXIT 窓を閉じた（閉じる前の確かめを通った）");
                let app = app.clone();
                std::thread::spawn(move || app.exit(0));
            }
            Some(json_reply(&json!({"received": true})))
        }
        // 推奨の更新の知らせの「開き直して更新」（§9.609）。失うものは画面が先に確かめてから呼ぶ（`WL.closeGuard`）。
        ("POST", "/__desktop/restart") => {
            let program = PathBuf::from(info["program"].as_str().unwrap_or_default());
            if !launch::restart(&program, &log) {
                return Some(json_reply(
                    &json!({"ok": false, "error": "開き直せませんでした。×で閉じて、起動アイコンから開き直してください。"}),
                ));
            }
            log("EXIT 窓を閉じた（開き直して更新）");
            let app = app.clone();
            std::thread::spawn(move || app.exit(0));
            Some(json_reply(&json!({"ok": true})))
        }
        ("GET", "/__desktop/info") => Some(json_reply(&info)),
        ("GET", "/__desktop/downloads") => Some(json_reply(&json!(downloads().lock().map(|v| v.clone()).unwrap_or_default()))),
        // 自己診断が本文の届き方を測る受け口（届いたバイト数と頭の4バイトを返すだけ・§9.615）
        ("POST", "/__desktop/echo") => {
            let head: String = body.iter().take(4).map(|b| format!("{b:02x}")).collect();
            Some(json_reply(&json!({"bytes": body.len(), "head": head})))
        }
        ("POST", "/__desktop/selftest") => {
            let result: serde_json::Value = serde_json::from_slice(body).unwrap_or_else(|e| json!({"ok": false, "error": e.to_string()}));
            selftest_finish(&app, &result);
            Some(json_reply(&json!({"received": true})))
        }
        _ => None,
    })
}

fn json_reply(v: &serde_json::Value) -> Reply {
    Reply::json(200, v)
}

/// 窓を作る（主の窓・別の窓で同じ決まり: 外のリンクはいつものブラウザで開く）。
fn window(app: &AppHandle, label: &str, url: WebviewUrl, splash: Arc<Splash>) -> tauri::Result<WebviewWindow> {
    let handle = app.clone();
    let nav = app.clone();
    let builder = WebviewWindowBuilder::new(app, label, url)
        .title(TITLE)
        .inner_size(1600.0, 1000.0)
        .min_inner_size(1100.0, 700.0)
        .maximized(label == "main")
        .background_color(tauri::window::Color(0x0d, 0x20, 0x29, 0xff))
        // マスタの取り込みはエクスプローラーからのファイルのドロップを画面が読む（master-maint.js）。
        // Tauri は既定で窓へのドロップを横取りするので切る（§9.544・設計書 §4-4）
        .disable_drag_drop_handler()
        .on_navigation(move |u| {
            let inside = is_app_url(u) || is_splash(u) || matches!(u.scheme(), "about" | "blob" | "data");
            if !inside {
                open_outside(&nav, u);
            }
            inside
        })
        .on_new_window(move |u, _features| {
            if is_app_url(&u) {
                let app = handle.clone();
                let s = Arc::new(Splash::default());
                let label =
                    format!("w{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0));
                // 窓は作り終えてから（呼ばれている最中に作ると止まることがある）
                std::thread::spawn(move || {
                    let _ = window(&app, &label, WebviewUrl::External(u), s);
                });
            } else {
                open_outside(&handle, &u);
            }
            NewWindowResponse::Deny
        })
        .on_page_load(move |w, p| {
            if p.event() != PageLoadEvent::Finished {
                return;
            }
            if is_splash(p.url()) {
                splash.flush(&w);
            } else if is_app_url(p.url()) && p.url().path() == "/" && std::env::var_os("WAVELOG_SELFTEST").is_some() {
                let _ = w.eval(SELFTEST_JS);
            }
        });
    // 自己診断のときだけ保存を記録する（利用者の起動では WebView2 の既定の案内のまま・上の downloads()）
    let builder = if std::env::var_os("WAVELOG_SELFTEST").is_some() { builder.on_download(|_, ev| record_download(ev)) } else { builder };
    builder.build()
}

/// LotDsp など外のページは、いつものブラウザ（Edge）で開く（ログイン・LotData-Link はそちらにある・§9.521）。
/// `file:` は渡さない（§9.629）: OS の既定のアプリで開くので、画面に字を差し込まれると共有の exe を動かす道になる。
/// 画面は `file:` のリンクを作っていない（ドロップされた道を読むだけ）。
/// 窓の外（いつものブラウザ・メール）へ渡してよい行き先か。答えるのはここだけ。
fn outside_ok(u: &Url) -> bool {
    matches!(u.scheme(), "http" | "https" | "mailto")
}

fn open_outside(app: &AppHandle, u: &Url) {
    if outside_ok(u) {
        use tauri_plugin_opener::OpenerExt;
        let _ = app.opener().open_url(u.as_str(), None::<&str>);
    }
}

/// 保存（ダウンロード）の記録。**自己診断のときだけ**付ける受け手（`record_download`）が書き、
/// `/__desktop/downloads` が画面の自己診断へ渡す（§9.551）。利用者の起動では受け手を付けない——付けると
/// WebView2 の既定の保存の案内（右上の小窓）が出なくなる（wry が DownloadStarting の Handled を立てる）。
fn downloads() -> &'static Mutex<Vec<serde_json::Value>> {
    static D: OnceLock<Mutex<Vec<serde_json::Value>>> = OnceLock::new();
    D.get_or_init(Mutex::default)
}

/// 保存の始まりと終わりを残す（終わりは置いた先・大きさ・先頭4バイト）。保存先は変えない（既定の「ダウンロード」）。
fn record_download(ev: DownloadEvent<'_>) -> bool {
    let row = match ev {
        DownloadEvent::Requested { url, destination } => {
            json!({"state": "requested", "url": url.as_str(), "path": destination.display().to_string()})
        }
        DownloadEvent::Finished { url, path, success } => {
            let body = path.as_ref().and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
            let head: String = body.iter().take(4).map(|b| format!("{b:02x}")).collect();
            json!({"state": "finished", "url": url.as_str(), "path": path.map(|p| p.display().to_string()),
                   "success": success, "bytes": body.len(), "head": head})
        }
        _ => return true,
    };
    log(&format!("DOWNLOAD {row}"));
    if let Ok(mut v) = downloads().lock() {
        v.push(row);
    }
    true
}

/// 手元へ写した古い版の exe を片付ける（入口が版ごとのフォルダへ写す・`launch.rs`・設計書 §7）。
/// 入口（`desktop\\WaveLog.exe`）と控え（`program.txt`）はファイルなので触らない（消すのはフォルダだけ）。
/// **動いている版は消せない**（Windows は動いている exe を掴む）ので、消せたものだけ消す。
fn cleanup_old_copies() {
    let Ok(exe) = std::env::current_exe() else { return };
    let Some(mine) = exe.parent() else { return };
    let Some(root) = mine.parent() else { return };
    if root.file_name().and_then(|n| n.to_str()) != Some("desktop") || !root.starts_with(locate::local_root()) {
        return; // 手元へ写した形でなければ触らない（作る途中・ほかの置き場）
    }
    for e in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() && p != mine && std::fs::remove_dir_all(&p).is_ok() {
            log(&format!("CLEAN 古い版の写しを消しました: {}", p.display()));
        }
    }
}

/// 確かめた答えを起動画面の知らせへ（§9.606）。違えば「上げる／戻す」の向きも付ける。
fn peek_word(p: &update::Peek) -> serde_json::Value {
    match p {
        update::Peek::Same(v) => json!({"phase": "same", "have": v}),
        update::Peek::Skip(why) => json!({"phase": "skip", "why": why}),
        update::Peek::Bad(why) => json!({"phase": "bad", "why": why}),
        update::Peek::Differs { have, want, .. } => {
            json!({"phase": "found", "have": have, "want": want, "dir": update::direction(have, want)})
        }
    }
}

/// 配る版と比べ、違えばそろえる（§9.555）。**業務（`wavelog_core::start()`）を始める前に**済ませる——入れ替えるファイルを
/// 誰も掴んでおらず、始まる業務はそろったあとの版を名乗る。前は中身（Python）の起動が長く、同時に進めていた。
/// いまの業務は 0.1 秒かからずに始まる（§9.812）。
/// exe も変わって新しい窓で開き直すなら false（この窓は終わる）。そろえられなくても起動は止めない（理由は起動画面と記録へ）。
fn settle_update(app: &AppHandle, root: &Path, splash: &Arc<Splash>) -> bool {
    let peek = update::peek(root);
    splash.version(app, peek_word(&peek));
    let (have, want, dir) = match peek {
        update::Peek::Same(_) => return true,
        update::Peek::Skip(why) => {
            log(&format!("UPDATE 確かめませんでした: {why}"));
            return true;
        }
        update::Peek::Bad(why) => {
            log(&format!("UPDATE そろえられませんでした: {why}"));
            return true;
        }
        update::Peek::Differs { have, want, dir } => (have, want, dir),
    };
    let way = update::direction(&have, &want);
    let (a, s, h, w) = (app.clone(), splash.clone(), have.clone(), want.clone());
    let progress = move |st: update::Step| {
        let v = match st {
            update::Step::Copy { done, total } => json!({"phase": "copy", "have": h, "want": w, "dir": way, "done": done, "total": total}),
            update::Step::Swap => json!({"phase": "swap", "have": h, "want": w, "dir": way}),
        };
        s.version(&a, v);
    };
    match update::apply(root, &dir, &have, &want, &log, &progress) {
        update::Outcome::Applied { from, to, exe_changed } => {
            if exe_changed && launch::relaunch(&root.join("program"), &from, &to, &log) {
                splash.version(app, json!({"phase": "relaunch", "have": from, "want": to, "dir": way}));
                app.exit(0);
                return false;
            }
            splash.version(app, json!({"phase": "done", "have": from, "want": to, "dir": way}));
        }
        other => {
            let why = match other {
                update::Outcome::Failed(w) | update::Outcome::Skipped(w) => w,
                _ => String::new(),
            };
            log(&format!("UPDATE そろえられませんでした: {why}"));
            splash.version(app, json!({"phase": "fail", "have": have, "want": want, "dir": way, "why": why}));
        }
    }
    true
}

/// 初回のインストール（§9.559）。この PC にアプリが在ればそれを使い、無ければ`%USERPROFILE%\WaveLog`へ配る版を写す。
/// 進み具合は起動画面の段「版をそろえる」に出す（写すのは更新と同じ道）。
fn first_install(app: &AppHandle, from: &Path, splash: &Arc<Splash>) -> Result<PathBuf, String> {
    log(&format!("INSTALL 共有の置き場から: {}", from.display()));
    splash.version(app, json!({"phase": "install"}));
    let (a, s) = (app.clone(), splash.clone());
    let progress = move |st: update::Step| {
        if let update::Step::Copy { done, total } = st {
            s.version(&a, json!({"phase": "install", "done": done, "total": total}));
        }
    };
    let program = install::program_for(from, &log, &progress)?;
    log(&format!("INSTALL この PC のアプリ: {}", program.parent().unwrap_or(&program).display()));
    Ok(program)
}

/// 版をそろえ、業務を始めて、主の窓を画面へ切り替える（裏の糸で。窓は先に出しておく）。
fn start(app: AppHandle, slot: Arc<OnceLock<Router>>, splash: Arc<Splash>, from: Option<PathBuf>) {
    let program = match from {
        // 共有の入口から（§9.559）: この PC にまだ無ければ、配る版を写してから起動する
        Some(dir) => match first_install(&app, &dir, &splash) {
            Ok(p) => p,
            Err(e) => return splash.fail(&app, "この PC へアプリを写せません", &e),
        },
        None => match locate::program_dir() {
            Ok(p) => p,
            Err(e) => return splash.fail(&app, "アプリの中身が見つかりません", &e),
        },
    };
    log(&format!("START program={}", program.display()));
    let root = program.parent().unwrap_or(&program).to_path_buf();
    // 更新を済ませて開き直した窓は「済んだ更新」から続ける（§9.606・0% の「確かめています」からやり直して見せない）
    match launch::updated_from_args() {
        Some((from, to)) => splash
            .version(&app, json!({"phase": "done", "have": from, "want": to, "dir": update::direction(&from, &to), "relaunched": true})),
        None => splash.version(&app, json!({"phase": "check"})),
    }
    let t0 = Instant::now();
    if !settle_update(&app, &root, &splash) {
        return;
    }
    let checked = t0.elapsed();
    // 入口（起動アイコンの行き先）をこの版にそろえる。業務がアイコンを付け替える前に置く（§9.554）
    launch::refresh_entry(&log);
    splash.step(&app, "backend", "now", "データの置き場につないでいます");
    let t1 = Instant::now();
    wavelog_core::env::init(&root);
    wavelog_core::app_shortcut::set_entry(launch::entry_path());
    wavelog_core::build_info::set_shell(env!("WAVELOG_BUILD_COMMIT"));
    if std::panic::catch_unwind(wavelog_core::start).is_err() {
        splash.step(&app, "backend", "bad", "起動できません");
        return splash.fail(
            &app,
            "アプリを起動できません",
            "起動の途中で止まりました。理由と場所は app.log にあります（この PC の作業場所の logs フォルダ）。",
        );
    }
    log(&format!("TIMING 版の確かめ {}ms・業務の始まり {}ms", checked.as_millis(), t1.elapsed().as_millis()));
    splash.step(&app, "backend", "ok", &format!("{:.1} 秒", t1.elapsed().as_secs_f64()));
    let info = json!({
        "shell": "tauri", "shell_version": env!("CARGO_PKG_VERSION"), "commit": env!("WAVELOG_BUILD_COMMIT"), "program": program,
        "exe": std::env::current_exe().unwrap_or_default(), "entry": launch::entry_path(), "url": app_url("/").as_str(),
    });
    let _ = slot.set(Router { static_dir: root.join("static"), native: native(app.clone(), info) });
    splash.step(&app, "open", "now", "画面を開いています…");
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.navigate(app_url("/"));
    }
    std::thread::spawn(cleanup_old_copies);
}

fn main() {
    // RNE 抽出の働き手として起こされていれば、窓を作らずにそれだけをして終わる（§9.810）
    if let Some(code) = wavelog_core::rne_extract::worker_main() {
        std::process::exit(code);
    }
    // 更新で開き直したとき: 前の窓が終わるのを待つ（「1つだけ起動」が前の窓へ回さないように・§9.555）
    launch::wait_for_previous(Duration::from_secs(15));
    // 配る入口（共有の置き場の直下）から起こされたら、この PC の写しへ渡して終わる（§9.559）。
    // 写しは`--install-from`を受け、アプリが無ければ写してから起動する
    let from = match install::handoff_from_share(&log) {
        install::FromShare::HandedOff => return,
        install::FromShare::Here(dir) => Some(dir),
        install::FromShare::No => install::from_arg(),
    };
    // 入口: アプリの program\WaveLog.exe・入口から起こされたら、この PC の版ごとの写しへ渡して終わる（§9.554）。
    // 中身が見つからないときは渡さずに進み、起動画面が理由を出す（start() が同じ答えをもう一度引く）
    if let Ok(program) = locate::program_dir() {
        if launch::handoff(&program, &log) {
            return;
        }
    }
    let slot: Arc<OnceLock<Router>> = Arc::default();
    let splash: Arc<Splash> = Arc::default();
    let proto_slot = slot.clone();

    let app = tauri::Builder::default()
        // 2つめを起こしたら、前の窓を前に出すだけ（ポートを見て止め直す仕組みが要らない）
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        // ×: 失うもの（保存していない測定・版を置いている最中）があれば閉じる前に聞く（§9.556）
        .on_window_event(|w, ev| {
            if let WindowEvent::CloseRequested { api, .. } = ev {
                on_close_requested(w, api);
            }
        })
        // 画面からの問い合わせ（wavelog）。1つずつ別の糸で答える（長い問い合わせが画面を止めない）
        .register_asynchronous_uri_scheme_protocol(SCHEME, move |_ctx, req, responder| {
            let slot = proto_slot.clone();
            std::thread::spawn(move || {
                let resp = match slot.get() {
                    Some(r) => r.handle(&req),
                    None => {
                        let r = error_reply(503, "starting", "起動中です。");
                        let mut b = tauri::http::Response::builder().status(r.status);
                        for (k, v) in r.headers {
                            b = b.header(k, v);
                        }
                        b.body(r.body).unwrap()
                    }
                };
                responder.respond(resp);
            });
        })
        .setup({
            let slot = slot.clone();
            let splash = splash.clone();
            let from = from.clone();
            move |app| {
                let handle = app.handle().clone();
                window(&handle, "main", WebviewUrl::App("index.html".into()), splash.clone())?;
                if std::env::var_os("WAVELOG_SELFTEST").is_some() {
                    let h = handle.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(SELFTEST_LIMIT);
                        selftest_finish(&h, &json!({"ok": false, "error": format!("{} 秒で終わりませんでした", SELFTEST_LIMIT.as_secs())}));
                    });
                }
                std::thread::spawn(move || start(handle, slot, splash, from));
                Ok(())
            }
        })
        .build(tauri::generate_context!())
        .expect("起動できません");

    app.run(move |_app, event| {
        if let RunEvent::Exit = event {
            // 共有の目印（書込役・編集セッション・在席）を片付けてから終わる（始まる前に終わるときは何もしない）
            wavelog_core::life::end("窓を閉じた");
            log("EXIT 窓を閉じた");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 窓の外へ渡すのは http・https・mailto だけ（§9.629）。`file:` は手元・共有のファイルを既定のアプリで開いてしまう
    #[test]
    fn outside_refuses_file_and_odd_schemes() {
        for ok in ["https://example.com/a", "http://lotdsp/x?y=1", "mailto:a@example.com"] {
            assert!(outside_ok(&Url::parse(ok).unwrap()), "{ok}");
        }
        for bad in ["file:///C:/Windows/System32/calc.exe", "file://server/share/x.exe", "javascript:alert(1)", "ms-settings:display"] {
            assert!(!outside_ok(&Url::parse(bad).unwrap()), "{bad}");
        }
    }
}
