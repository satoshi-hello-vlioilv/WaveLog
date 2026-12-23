//! ダッシュボードは、材料（測定データ・作業予定）を元ごとに1回だけ数え直す（利用者の指示「計算処理が非常に遅いです」・§9.631・§9.794）。
//!
//! 時間は機械で違うので、**材料を作り直した回数**で見る: 1回の表示で元ごとに1回まで（前はパネルの数だけ作っていた）／材料が同じなら
//! 2回目は0回で答えも同じ／記録が1件増えたら1回だけ作り直して、答えが変わる。

use crate::app::App;
use crate::dash_lab::{desk, home, query};
use crate::kit::{Net, Temp};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const EQ: &str = "テスト設備A";

/// 起動してから材料を作った回数（測定データ, 作業予定）。
fn made(a: &mut App) -> (i64, i64) {
    let mut one = |k: &str| a.post("/__core/dashboard/material", json!({"kind": k})).1["made"].as_i64().expect("作った回数");
    (one("rec"), one("plan"))
}

/// 既定のダッシュボードを1回描く（パネルごとに1回聞く）。→ (`before` から作り直した回数, パネル → 答え)。回数を聞くだけでも、材料が
/// 変わっていれば作り直すので、`before` は材料を変える前に聞いておく。
fn show(a: &mut App, before: (i64, i64)) -> ((i64, i64), BTreeMap<String, Value>) {
    let mut out = BTreeMap::new();
    for p in home(EQ) {
        let (code, mut j) = query(a, &p);
        let j2 = j.as_object_mut().expect("答え");
        j2.remove("now");
        j2.remove("timing");
        j2.insert("code".into(), json!(code));
        out.insert(p["id"].as_str().unwrap_or("").to_string(), j);
    }
    let after = made(a);
    ((after.0 - before.0, after.1 - before.1), out)
}

/// いま終わった測定の記録を1件置く。開始は `sec` 秒ずらす（同じ設備・同じ開始時刻の記録は、1つの作業ロットと数える）。
fn record(a: &mut App, id: &str, sec: i64) {
    let now = (chrono::Local::now() + chrono::Duration::seconds(sec)).format("%Y-%m-%dT%H:%M:%S%:z").to_string();
    let payload = json!({"id": id, "status": "完了", "updatedAt": now, "basic": {"lotNo": id}, "settings": {"registeredEquipment": EQ},
                         "workTime": {"startAt": now, "endAt": now}, "measurements": {}});
    let body = json!({"id": id, "lotNo": id, "inspectionNo": "", "equipment": EQ, "status": "完了", "codec": "json-full-v32",
                      "payload": payload.to_string(), "updated_at_iso": now});
    let (code, j) = a.post("/api/measurement/backup", body);
    assert!(code == 200, "記録 {id}: {j}");
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("dashperf");
    let mut a = desk(&dir);
    a.get("/api/report-block-master"); // 表の用意（最初の読み取りで1回だけ書く）を先に済ませる
    record(&mut a, "1本目", 0);
    let count = |k: &str| home(EQ).iter().filter(|p| p["source"] == k).count();
    t.rec("前提: 既定のダッシュボードは、同じ元のパネルを何枚も持つ", count("rec") >= 3 && count("plan") >= 2, format!("{} {}", count("rec"), count("plan")));
    let (n, one) = show(&mut a, (0, 0));
    t.rec("1回の表示で材料を作るのは、元ごとに1回まで", n.0 <= 1 && n.1 <= 1, format!("{n:?}"));
    let bad: Vec<String> = one.iter().filter(|(_, j)| j["code"] != 200).map(|(k, j)| format!("{k} {} {}", j["code"], j["error"])).collect();
    t.none("どのパネルも答える", &bad, 5);
    let before = made(&mut a);
    let (n, two) = show(&mut a, before);
    // 作業予定の数（経過）は「いま」で動く。分をまたいだ回だけ作り直し、その回は予定のパネルを比べない
    let plan: Vec<String> = home(EQ).iter().filter(|p| p["source"] == "plan" && n.1 > 0).map(|p| p["id"].as_str().unwrap_or("").into()).collect();
    let differ: Vec<String> = one.iter().filter(|(k, j)| !plan.contains(k) && two[*k] != **j).map(|(k, _)| k.clone()).collect();
    t.rec("材料が同じなら作り直さない", n.0 == 0 && n.1 <= 1, format!("{n:?}"));
    t.none("作り直さなくても、答えは同じ", &differ, 5);

    let before = made(&mut a);
    record(&mut a, "2本目", 1);
    let (n, three) = show(&mut a, before);
    let lots = [&two, &three].map(|x| x["todayLots"]["cells"][0]["v"][0].clone());
    t.rec("記録が1件増えたら1回だけ作り直して、本日の作業ロットが1つ増える", n.0 == 1 && lots == [1, 2], format!("{n:?} {lots:?}"));
}
