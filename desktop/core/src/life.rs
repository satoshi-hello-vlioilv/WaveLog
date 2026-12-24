//! アプリの始まりと終わり（§9.812）。窓（`desktop/src`）と開発・網の入口（`bin/serve.rs`）が同じ物を呼ぶ。
//!
//!   * [`begin`] … 何が・どこで動いているかを `launcher.log` へ書き、途中で止まった処理を `app.log` へ残す仕掛けを付け、前の版が残した物を片付ける
//!   * [`end`] … 終わるときの片付け（書込役をやめる・編集セッションを手放す・在席を閉じる）。**終わる道はどれもここを1回だけ通る**
//!
//! 片付けないと、共有に置いた目印が期限（既定90秒）まで残り、ほかの PC が「まだ居る」と読んで待つ。だから必ず試すが、
//! 共有が不調でも閉じられなくならないように [`END_BUDGET`] で見切る。

use crate::{log_file, os_names, paths, presence_admin, presence_service, schedule_owner, Ask, Reply};
use chrono::{DateTime, Local};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

/// 終わるときの片付けに使ってよい時間。見切ったあとの目印は期限で消える。
pub const END_BUDGET: Duration = Duration::from_secs(3);

/// 前の置き場（リポジトリ直下・`data`）の DB の移し先。移し先に在れば触らない。
const LEGACY_DB: [(&str, &str); 4] = [
    ("マスタ.sqlite3", "db/master.sqlite3"),
    ("測定データ.sqlite3", "db/records.sqlite3"),
    ("data/マスタ.sqlite3", "db/master.sqlite3"),
    ("data/測定データ.sqlite3", "db/records.sqlite3"),
];

/// 外した入口と、置き場が変わった古い写し（アプリの根からの道）。誰も起こさないのに押せる形で残るので片付ける。
/// 版の入れ替えは `program`・`backend` をフォルダごと替えるので、残るのは直下の物と、ZIP を手で上書きしたときの物。
pub const RETIRED: [&str; 23] = [
    "Start.vbs",
    "app.py",
    "backend/launch_mode.py",
    "backend/launcher/guard.py",
    "boot_status.js",
    "loading.html",
    "process_manager.py",
    "program/loading.html",
    "program/process_manager.py",
    "program/setup_app.py",
    "program/start_app.bat",
    "program/start_app.py",
    "program/stop.bat",
    "program/update.bat",
    "requirements-dev.txt",
    "requirements.txt",
    "setup.bat",
    "setup_app.py",
    "start_app.bat",
    "start_app.py",
    "stop.bat",
    "update.bat",
    "_pycache_bootstrap.py",
];
/// この端末の手元の `runtime` に残った、もう使わない物（待機画面・起動中の印・ショートカットの補助・起動前の確認の刻印）。
const RETIRED_LOCAL: [&str; 6] =
    ["boot_status.js", "instance.json", "loading.html", "loading.next.html", "make_shortcut.vbs", "ready.json"];

static STARTED: OnceLock<DateTime<Local>> = OnceLock::new();

/// 起動した時刻（まだなら今）。
pub fn started() -> DateTime<Local> {
    *STARTED.get_or_init(Local::now)
}

/// 起動と終了の記録（`launcher.log`）へ1件。
pub fn note(level: &str, text: &str) {
    log_file::write("launcher.log", level, "launcher", text);
}

/// 始まり。裏の周回・マスタを開くより**前に**1回だけ呼ぶ（前の置き場の DB を移すため）。
pub fn begin() {
    started();
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    note("INFO", "--- 起動 ---");
    let root = crate::env::root().map(Path::to_path_buf);
    for (k, v) in [
        ("バージョン  ", presence_admin::running_version().to_string()),
        ("実行ファイル", exe),
        ("OS          ", os_names::platform()),
        ("アプリ配置  ", root.as_ref().map(|r| r.display().to_string()).unwrap_or_default()),
        ("プロセスID  ", std::process::id().to_string()),
        ("ログ出力先  ", paths::logs_dir().display().to_string()),
    ] {
        note("INFO", &format!("{k}: {v}"));
    }
    log_panics();
    let Some(root) = root else { return };
    let _ = std::fs::create_dir_all(paths::runtime_dir());
    adopt_legacy(&root);
    let work = paths::work_dir(&root, &paths::std_env);
    if !work.starts_with(&root) {
        note(
            "INFO",
            &format!(
                "作業用ファイル（写し・作業コピー）は手元へ置きます: {}（{}）",
                work.display(),
                paths::work_dir_reason(&root, &paths::std_env)
            ),
        );
    }
    // 開発の作業ツリーと網の入口では、アプリの側の物に触らない（更新の `update.rs` と同じ線引き）
    let app = crate::app_shortcut::in_window() && !root.join(".git").exists();
    std::thread::spawn(move || sweep(app.then_some(&root), &local_dirs(&root)));
}

/// 途中で止まった処理（panic）の理由と場所を `app.log` へ残す。答えは `routes::run` が 500 にする——それだけだと場所が残らない。
fn log_panics() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log_file::write("app.log", "ERROR", "app", &format!("処理が途中で止まりました: {info}"));
        before(info);
    }));
}

fn adopt_legacy(root: &Path) {
    for (old, new) in LEGACY_DB {
        let (from, to) = (root.join(old), root.join(new));
        if !from.is_file() || to.exists() {
            continue;
        }
        let done = std::fs::create_dir_all(root.join("db")).and_then(|_| std::fs::rename(&from, &to));
        match done {
            Ok(()) => note("INFO", &format!("古い置き場の DB を取り込みました: {old} → {new}")),
            Err(e) => note("WARNING", &format!("古い置き場の DB を取り込めませんでした（{old}）: {e}")),
        }
    }
}

/// 手元の `runtime` が在り得る場所（いまの場所と、前に使っていた2つ）。
fn local_dirs(root: &Path) -> Vec<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from);
    [Some(paths::runtime_dir()), home.map(|h| h.join(".wavelog").join("runtime")), Some(root.join("runtime"))]
        .into_iter()
        .flatten()
        .collect()
}

/// 前の版が残した物を片付け、消した物を1件ずつ言う。消せなくても進む（読み取り専用の置き場もある）。
fn sweep(app: Option<&PathBuf>, locals: &[PathBuf]) {
    let mine = app.into_iter().flat_map(|r| RETIRED.iter().map(move |n| r.join(n)));
    let here = locals.iter().flat_map(|d| RETIRED_LOCAL.iter().map(move |n| d.join(n)));
    for p in mine.chain(here) {
        if p.is_file() && std::fs::remove_file(&p).is_ok() {
            note("INFO", &format!("もう使わないファイルを片付けました: {}", p.display()));
        }
    }
}

/// 終わり。書込役・編集セッション・在席を片付けて理由を残す。2回目からは何もしない（×と終了の合図が重なっても1回）。
pub fn end(why: &str) {
    static DONE: AtomicBool = AtomicBool::new(false);
    if DONE.swap(true, Ordering::SeqCst) {
        return;
    }
    note("INFO", &format!("終了理由    : {why}"));
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(leave());
    });
    note(
        "INFO",
        &match rx.recv_timeout(END_BUDGET) {
            Ok((was, held)) => format!(
                "片付け      : 書込役={} / 編集セッション={}",
                if was { "やめた" } else { "なし" },
                if held.is_empty() { "なし".into() } else { held.join("、") }
            ),
            Err(_) => format!("片付け      : 時間切れ（{}秒）。共有の目印は期限で消えます", END_BUDGET.as_secs()),
        },
    );
    note("INFO", "--- 終了 ---");
}

fn leave() -> (bool, Vec<String>) {
    crate::lan::stop(); // 先に受け口を閉じる（片付けの途中で新しい依頼を受けない）
    crate::equip_servers::leave();
    let got = schedule_owner::leave();
    presence_service::leave_remembered();
    got
}

/// 網だけの口 `POST /__core/schedule/leave` → `{owner, sessions}`（終わるときの片付けだけをする。網が2台の受け渡しを確かめる）。
pub fn leave_post(_ask: &Ask) -> Reply {
    let (was, sessions) = leave();
    Reply::json(200, &json!({"ok": true, "owner": was, "sessions": sessions}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wl-life-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn 前の置き場の_db_は_移し先が無いときだけ移す() {
        let d = dir("adopt");
        std::fs::create_dir_all(d.join("data")).unwrap();
        std::fs::write(d.join("マスタ.sqlite3"), "直下").unwrap();
        std::fs::write(d.join("data/マスタ.sqlite3"), "data").unwrap();
        std::fs::write(d.join("data/測定データ.sqlite3"), "記録").unwrap();
        adopt_legacy(&d);
        let read = |n: &str| std::fs::read_to_string(d.join(n)).ok();
        assert_eq!((read("db/master.sqlite3"), read("db/records.sqlite3")), (Some("直下".into()), Some("記録".into())));
        assert_eq!(read("data/マスタ.sqlite3").as_deref(), Some("data"), "移し先が在れば触らない");
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn 片付けるのは名指しした物だけ() {
        let d = dir("sweep");
        for n in ["program", "backend", "runtime"] {
            std::fs::create_dir_all(d.join(n)).unwrap();
        }
        for n in
            ["Start.vbs", "program/update.bat", "program/other.txt", "program/WaveLog.exe", "runtime/ready.json", "runtime/shortcut.json"]
        {
            std::fs::write(d.join(n), "x").unwrap();
        }
        sweep(None, &[d.join("runtime")]);
        assert!(d.join("Start.vbs").exists(), "開発の作業ツリーのアプリの側は触らない");
        assert!(!d.join("runtime/ready.json").exists(), "手元の古い刻印は片付ける");
        sweep(Some(&d), &[]);
        let left: Vec<bool> = ["Start.vbs", "program/update.bat", "program/other.txt", "program/WaveLog.exe", "runtime/shortcut.json"]
            .iter()
            .map(|n| d.join(n).exists())
            .collect();
        assert_eq!(left, [false, false, true, true, true]);
        std::fs::remove_dir_all(&d).ok();
    }
}
