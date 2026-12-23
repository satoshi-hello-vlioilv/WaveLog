//! 起動の入口は exe だけで、前の版の窓からもつながる（§9.225・§9.548・§9.559・§9.812）。
//!
//! - **入口は1つ**: 毎日の入口は exe。押せる形の起動スクリプト（.vbs・.bat）も、リポジトリ直下の .py も置かない。
//! - **外した物の残りは片付ける**: 上書きコピーで消えずに残る前の入口を、窓が起動のたびに片付ける（`life.rs` の `RETIRED`）。
//! - **前の版の窓とつながる**: VER2.701.0 までの窓は `program/sidecar.py` の在るフォルダをアプリと見て、それを子として起こす。
//!   その目印（起こされたら「開き直してください」を前の約束の枠で返す）を、中身を変えずに残す。

use crate::kit::{dir, names, read, root, Net};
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

/// 目印の中身の指紋（crc32）。前の版の窓が Python で起こす物なので、`python3 -X utf8 program/sidecar.py` で
/// 「開き直してください」の枠1つを返して終わることを確かめてから凍結した（§9.827）。直すなら、起こして確かめ直してから書き換える。
const SIDECAR: u32 = 0x0718_5892;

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

    let sidecar = crc32fast::hash(read("program/sidecar.py").as_bytes());
    t.rec("前の版の窓のための目印は、起こして確かめたときの中身のまま", sidecar == SIDECAR, format!("{sidecar:#010x}"));
}
