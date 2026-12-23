//! 起動の入口は exe だけで、前の版の窓からもつながる（§9.225・§9.548・§9.559・§9.812）。
//!
//! - **入口は1つ**: 毎日の入口は exe。押せる形の起動スクリプト（.vbs・.bat）も、リポジトリ直下の .py も置かない。
//! - **外した物の残りは片付ける**: 上書きコピーで消えずに残る前の入口を、窓が起動のたびに片付ける（`life.rs` の `RETIRED`）。
//! - **前の版の窓とつながる**: VER2.701.0 までの窓は `program/sidecar.py` の在るフォルダをアプリと見て、それを子として起こす。
//!   その目印は残し、起こされたら「開き直してください」を前の約束の枠で返す（理由の分からない失敗にしない）。

use crate::kit::{dir, names, read, root, rx, Net};
use crate::node::tool;
use serde_json::Value;
use std::process::{Command, Stdio};
use wavelog_core::life::RETIRED;

/// 外した入口。期待する名前は**網の側に書く**（製品の一覧をそのまま材料にすると、一覧から抜けた物を見逃す）
const GONE: [&str; 19] = [
    "Start.vbs",
    "update.bat",
    "setup.bat",
    "setup_app.py",
    "start_app.py",
    "start_app.bat",
    "stop.bat",
    "app.py",
    "process_manager.py",
    "loading.html",
    "program/update.bat",
    "program/setup_app.py",
    "program/start_app.py",
    "program/start_app.bat",
    "program/stop.bat",
    "program/process_manager.py",
    "program/loading.html",
    "backend/launch_mode.py",
    "backend/launcher/guard.py",
];

/// 前の版の窓と同じ起こし方（入力は開いたまま・字は UTF-8）。→（終わり方・出力・失敗の字）
fn old_window_starts() -> (Option<i32>, Vec<u8>, String) {
    let python = tool("WAVELOG_PYTHON", "python3").expect("python3 が見つかりません");
    let mut c = Command::new(python);
    c.args(["-X", "utf8", "program/sidecar.py"]).current_dir(root());
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("目印を起こす");
    let held = child.stdin.take();
    let out = child.wait_with_output().expect("自分で終わる");
    drop(held);
    (out.status.code(), out.stdout, String::from_utf8_lossy(&out.stderr).into_owned())
}

pub fn run(t: &mut Net) {
    let there = |list: &[&str]| -> Vec<String> { list.iter().filter(|n| root().join(n).exists()).map(|n| n.to_string()).collect() };
    t.none("外した入口は置いていない", &there(&GONE), 10);
    let missed: Vec<String> = GONE.iter().filter(|n| !RETIRED.contains(n)).map(|n| n.to_string()).collect();
    t.none("外した入口はどれも片付けの一覧（RETIRED）に載っている（上書きコピーで残っても消える）", &missed, 10);
    t.none("片付けの一覧に、いま在る物が載っていない（自分を消さない）", &there(&RETIRED), 10);

    let scripts: Vec<String> = ["", "program"].iter().flat_map(|d| ["vbs", "bat", "cmd", "ps1"].map(|x| dir(d, x))).flatten().map(|f| f.rel).collect();
    t.none("起動スクリプトを1本も置かない（入口は exe だけ）", &scripts, 10);
    t.none("リポジトリ直下に .py を置かない（§9.406）", &dir("", "py").into_iter().map(|f| f.rel).collect::<Vec<_>>(), 10);
    let have = names("program");
    let want = ["WaveLog.build.json", "WaveLog.exe", "sidecar.py"];
    t.rec("program/ に在るのは exe とその作った元、前の版の窓のための目印だけ", have == want, have.join(" / "));
    // 動かせない2つ。**移すと落ちるのではなく「黙って効かなくなる」**ので、在ることを機械で押さえる（§9.406の実測: eslint は 306件→0件）
    t.rec(".gitignore と eslint.config.mjs は直下", there(&[".gitignore", "eslint.config.mjs"]).len() == 2, "");

    let (code, out, err) = old_window_starts();
    let lines = out.iter().filter(|b| **b == b'\n').count();
    let head: Value = serde_json::from_slice(out.split(|b| *b == b'\n').next().unwrap_or(b"")).unwrap_or(Value::Null);
    let says = head["error"].as_str().unwrap_or("").contains("開き直してください");
    t.rec(
        "前の版の窓が目印を起こすと、枠1つで「開き直してください」と言って終わる",
        code == Some(0) && lines == 1 && err.is_empty() && head["event"] == "fatal" && head["id"] == 0 && head["len"] == 0 && says,
        format!("{code:?} {head} {err}"),
    );
    let sidecar = read("program/sidecar.py");
    let mut uses: Vec<&str> = rx(r"(?m)^\s*(?:import|from)\s+(\w+)").all(&sidecar).iter().map(|m| m.g(1)).collect();
    uses.sort();
    uses.dedup();
    t.rec("目印は標準の部品だけで動く（前の版の PC に何が入っているかに頼らない）", uses == ["json", "sys"], uses.join(" / "));
}
