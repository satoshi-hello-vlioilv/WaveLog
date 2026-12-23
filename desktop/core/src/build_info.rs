//! いま動いている物の名乗り: 版・作った元・窓（exe）と、開き直しが要るか（`GET /api/build`・§9.200・§9.552）と、
//! この端末のログイン ID（`GET /api/whoami`・§9.276）。
//!
//! 画面の JS/CSS は開くたびに読み直されるが、動いている中身（Python）と窓（exe）は起動した時のまま。更新のあと開き直さないと
//! **新しい画面が古い中身へ話しかける**ので、こちらから気づいて言う。理由は2つ:
//!
//! * `python`: `.py` が Python の起動より後に更新された
//! * `window`: 窓が、配ってある exe（`program/WaveLog.build.json`・main へ置くとき CI が書く）と違うコミットから作られている
//!
//! 確かめられないときは `null`＝「分からない」（「不要」と言わない・画面は何も出さない）。

use crate::{boot_report, presence_admin, pyish, Ask, Reply};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::OnceLock;
use std::time::SystemTime;

/// 人が見るコミットの長さ（git の短い形と同じ）。
const SHORT: usize = 7;
/// 起動と書き出しが同じ秒に重なるだけで「開き直しが要る」と言わないための余裕（起動の時刻は秒まで）。
const SLACK_SEC: f64 = 2.0;

// ---------------------------------------------------------------- 窓
/// 窓が作られた元のコミット（CI が exe へ埋める・手元で作った exe は空）。窓の外（開発と網）では決まらない。
static SHELL: OnceLock<String> = OnceLock::new();

/// 窓が起動のはじめに名乗る。
pub fn set_shell(commit: &str) {
    let _ = SHELL.set(commit.to_string());
}

fn short(commit: &str) -> String {
    commit.chars().take(SHORT).collect()
}

/// 在席と記録へ書く「窓の版」。窓の外は空・コミットを名乗らない exe は `?`（窓の中なのは確か・版は分からない）。
pub fn mark_of(shell: Option<&str>) -> String {
    match shell {
        None => String::new(),
        Some("") => "?".into(),
        Some(c) => short(c),
    }
}

pub fn shell_mark() -> String {
    mark_of(SHELL.get().map(String::as_str))
}

/// 配ってある窓のコミット。**読むたびに読み直す**（更新で変わる）。名乗りが無い・読めないは空＝比べない。
fn placed() -> String {
    let path = crate::env::root().map(|r| r.join("program").join("WaveLog.build.json"));
    let info = path.and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str::<Value>(&t).ok());
    info.map(|v| pyish::py_str_or_empty(&v["commit"])).unwrap_or_default()
}

/// 配ってある窓の短いコミット（接続状況の一覧が比べる）。
pub(crate) fn placed_short() -> String {
    short(&placed())
}

/// 動いている窓が、配ってある窓と違うか。比べられないときは None。
pub fn stale(shell: Option<&str>, placed: &str) -> Option<bool> {
    let run = shell.filter(|c| !c.is_empty())?;
    (!placed.is_empty()).then(|| run != placed)
}

// ---------------------------------------------------------------- 中身
/// `.py` のいちばん新しい更新時刻（秒）。1つも見えなければ None。
fn newest_py(root: &Path) -> Option<f64> {
    fn walk(dir: &Path, newest: &mut Option<f64>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let (p, name) = (e.path(), e.file_name());
            let Ok(m) = std::fs::metadata(&p) else { continue };
            if m.is_dir() && name != "__pycache__" {
                walk(&p, newest);
            } else if m.is_file() && p.extension().is_some_and(|x| x == "py") {
                let at = m.modified().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| d.as_secs_f64());
                *newest = at.into_iter().chain(*newest).reduce(f64::max);
            }
        }
    }
    let mut newest = None;
    for d in ["backend", "program"] {
        walk(&root.join(d), &mut newest);
    }
    newest
}

/// `.py` が Python の起動より後に更新されたか。起動の時刻か `.py` が分からなければ None。
pub fn python_changed(root: &Path, started: Option<f64>) -> Option<bool> {
    Some(newest_py(root)? > started? + SLACK_SEC)
}

/// 開き直しが要るか（要る・要らない・分からない）と、その理由。**中身が先**（窓だけ古いと言い切れるのは中身が新しいとき）。
pub fn restart_needed(python: Option<bool>, window: Option<bool>) -> (Option<bool>, &'static str) {
    match (python, window) {
        (Some(true), _) => (Some(true), "python"),
        (_, Some(true)) => (Some(true), "window"),
        (py, _) => (py, ""),
    }
}

/// 開発の作業ツリーのコミット・日時・未コミットの変更（版のバッジの説明に出す）。配った物には`.git`が無いので空。
/// 動いているあいだは変わらないとみなし、最初の1回だけ聞く。
fn git() -> &'static Value {
    static G: OnceLock<Value> = OnceLock::new();
    G.get_or_init(|| {
        let ask = |args: &[&str]| -> Option<String> {
            let root = crate::env::root().filter(|r| r.join(".git").exists())?;
            let mut c = std::process::Command::new("git");
            c.args(args).current_dir(root);
            #[cfg(windows)]
            std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // 黒い窓を出さない（CREATE_NO_WINDOW）
            let o = c.output().ok().filter(|o| o.status.success())?;
            Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
        };
        let all =
            || Some((ask(&["rev-parse", "--short", "HEAD"])?, ask(&["log", "-1", "--format=%cI"])?, ask(&["status", "--porcelain"])?));
        let (commit, at, changes) = all().unwrap_or_default();
        json!({"commit": commit, "commit_at": at, "dirty": !changes.is_empty()})
    })
}

// ---------------------------------------------------------------- 口
/// `GET /api/build`
pub fn build_get(_ask: &Ask) -> Reply {
    let (shell, put) = (SHELL.get().map(String::as_str), placed());
    let python = crate::env::root().and_then(|r| python_changed(r, boot_report::python_started()));
    let win = stale(shell, &put);
    let (need, why) = restart_needed(python, win);
    let g = git();
    Reply::json(
        200,
        &json!({"version": presence_admin::running_version(), "restartNeeded": need, "restartWhy": why,
                "shell": if shell.is_some() { "desktop" } else { "" }, "shellCommit": short(shell.unwrap_or("")),
                "shellPlaced": short(&put), "shellStale": win,
                "commit": g["commit"], "commit_at": g["commit_at"], "dirty": g["dirty"]}),
    )
}

/// `GET /api/whoami`: マスタの更新記録（登録者ID）へ、手で打たせずに使うログイン ID。権限の照合に使う値と同じ1箇所の答え。
pub fn whoami_get(_ask: &Ask) -> Reply {
    Reply::json(200, &json!({"username": crate::plan_live::me().0}))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PUT: &str = "3e1b43ed1bd5aee32ff1f2a965502248901a3827";

    #[test]
    fn the_window_is_compared_only_when_both_sides_name_themselves() {
        assert_eq!(stale(Some("0123456789"), PUT), Some(true));
        assert_eq!(stale(Some(PUT), PUT), Some(false));
        for (run, put) in [(None, PUT), (Some(""), PUT), (Some("0123456789"), "")] {
            assert_eq!(stale(run, put), None, "窓の外・名乗らない窓・配布の名乗りなしは比べない");
        }
        assert_eq!([mark_of(None), mark_of(Some("")), mark_of(Some(PUT))], ["", "?", "3e1b43e"]);
    }

    #[test]
    fn unknown_is_never_reported_as_not_needed() {
        assert_eq!(restart_needed(Some(false), Some(true)), (Some(true), "window"));
        assert_eq!(restart_needed(Some(true), Some(true)), (Some(true), "python"));
        assert_eq!(restart_needed(None, Some(true)), (Some(true), "window"));
        assert_eq!(restart_needed(Some(false), None), (Some(false), ""));
        assert_eq!(restart_needed(None, Some(false)), (None, ""));
    }

    #[test]
    fn a_python_file_newer_than_the_start_asks_for_a_restart() {
        let d = std::env::temp_dir().join(format!("wl-build-{}", std::process::id()));
        std::fs::create_dir_all(d.join("backend").join("__pycache__")).unwrap();
        assert_eq!(python_changed(&d, Some(0.0)), None, ".py が1つも見えないなら分からない");
        std::fs::write(d.join("backend").join("a.py"), "").unwrap();
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs_f64();
        assert_eq!(python_changed(&d, None), None, "起動の時刻を聞けていないなら分からない");
        assert_eq!(python_changed(&d, Some(now - 60.0)), Some(true));
        assert_eq!(python_changed(&d, Some(now)), Some(false), "同じ秒の書き出しでは言わない");
        std::fs::remove_dir_all(&d).ok();
    }
}
