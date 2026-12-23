//! ダッシュボードの網の道具: 組み込みのパネルを読み、画面と同じ口へ聞く。

use crate::app::App;
use crate::kit::{read, root, Temp};
use crate::source_lab;
use serde_json::{json, Value};

/// 自設備の印（画面が使用設備に置き換えてから聞く）。
pub const MINE: &str = "@mine";

/// 仕掛・品質データと、検証用の予定（写し）を読む、設備が3つの端末。
pub fn desk(dir: &Temp) -> App {
    let share = dir.at("share/schedule.sqlite3");
    std::fs::create_dir_all(dir.at("share")).expect("共有の置き場");
    std::fs::copy(root().join("db/test_fixture/share/schedule.sqlite3"), &share).expect("検証用の予定");
    let mut a = source_lab::desk(dir);
    a.conf("schedule_share_path", Some(&share.to_string_lossy()));
    a.restart();
    a.mode("edit");
    for name in ["テスト設備A", "テスト設備B", "別の設備"] {
        let (code, j) = a.post("/api/equipment-master", json!({"name": name})); // 予定は、登録してある設備の分だけ数える
        assert!(code == 200, "設備 {name}: {j}");
    }
    a
}

fn document() -> Value {
    serde_json::from_str(&read("desktop/core/src/dash_builtins.json")).expect("組み込みのダッシュボード")
}

/// 1枚のダッシュボードのパネル。自設備の印は `mine` に置き換える（画面と同じ）。
fn panels(layout: &Value, mine: &str) -> Vec<Value> {
    let swap =
        |p: &Value| serde_json::from_str(&p.to_string().replace(&json!(MINE).to_string(), &json!(mine).to_string())).expect("パネル");
    layout["body"]["panels"].as_array().into_iter().flatten().filter(|p| p["visual"] != "slicer").map(swap).collect()
}

/// 組み込みの全部のパネル（ダッシュボードの名前・パネル）。
pub fn builtins(mine: &str) -> Vec<(String, Value)> {
    let doc = document();
    let of = |l: &Value| panels(l, mine).into_iter().map(|p| (l["name"].as_str().unwrap_or("").to_string(), p)).collect::<Vec<_>>();
    doc["layouts"].as_array().into_iter().flatten().flat_map(of).collect()
}

/// ★が無いときに開くダッシュボードのパネル。
pub fn home(mine: &str) -> Vec<Value> {
    let doc = document();
    let key = doc["default"].as_str().unwrap_or("").trim_start_matches("b:").to_string();
    doc["layouts"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|l| l["key"] == key.as_str())
        .map(|l| panels(l, mine))
        .expect("既定のダッシュボード")
}

/// パネル1枚ぶんを聞く。
pub fn query(a: &mut App, panel: &Value) -> (i64, Value) {
    a.post("/api/dashboard/query", json!({"panel": panel}))
}
