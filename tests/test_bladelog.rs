//! 刃組の記録の2表（条設計・刃組履歴）の書き手（§9.755）。画面と同じ口で固定すること:
//!
//!  1. 条の設計: 記録できる・同じ（設備,ロット）は上書き（行は増えない）・渡していない数は今の値のまま・
//!     設備なし／すべての設備／ロットなし／空の設計は400・消せる（IDなしは400）
//!  2. 刃組履歴: 記録できる・明細が辞書でなければ空・台車が空は400・1設備20件まで（古いものから捨てる）・消せる
//!
//! 台車の初期セットは部材と同じ1回の操作なので `test_bladeparts` が見る（§9.779）。

use crate::app::App;
use crate::kit::{Net, Temp};
use serde_json::{json, Value};

const DESIGN: &str = "/api/bladeset/strip-design";
const LOG: &str = "/api/bladeset/history";

pub fn run(t: &mut Net) {
    let dir = Temp::new("bladelog");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    design(t, &mut a);
    history(t, &mut a);
}

/// 1
fn design(t: &mut Net, a: &mut App) {
    let one = |a: &mut App| a.get(&format!("{DESIGN}?equipment=SL1&lot=P1"))["item"].clone();
    let groups = json!([{"lot": "C1", "count": 2, "width": 65.0}, {"lot": "C2", "count": 3, "width": 50.0}]);
    let body = json!({"equipment": "SL1", "lot": "P1", "strips": "5", "coilWidth": 1200, "thickness": 1.6, "groups": groups, "note": "初回"});
    let r = a.post(DESIGN, body);
    let got = one(a);
    let ok = got["strips"] == 5 && got["coilWidth"] == 1200.0 && got["thickness"] == 1.6 && got["groups"] == groups && got["note"] == "初回";
    t.rec("条の設計を記録できる", r.0 == 200 && r.1["created"] == true && ok, got.to_string());
    let next = json!([{"lot": "C1", "count": 5, "width": 65.0}]);
    let id = r.1["id"].clone();
    let r = a.post(DESIGN, json!({"equipment": "SL1", "lot": "P1", "groups": next}));
    let n = a.get(&format!("{DESIGN}?equipment=SL1"))["items"].as_array().map(Vec::len);
    let got = one(a);
    t.rec("同じロットは上書き（行は増えない）", r.0 == 200 && r.1["created"] == false && r.1["id"] == id && n == Some(1) && got["groups"] == next, r.1.to_string());
    let ok = got["strips"] == 5 && got["coilWidth"] == 1200.0 && got["thickness"] == 1.6 && got["note"] == "初回";
    t.rec("渡していない数と摘要は今の値のまま", ok, got.to_string());
    for (what, eq, lot, groups) in
        [("設備なし", "", "P2", &groups), ("すべての設備", "*", "P2", &groups), ("ロットなし", "SL1", " ", &groups), ("空の設計", "SL1", "P2", &json!([]))]
    {
        let r = a.post(DESIGN, json!({"equipment": eq, "lot": lot, "groups": groups}));
        t.rec(&format!("条の設計: {what}は400"), r.0 == 400 && r.1["error"].is_string(), r.1.to_string());
    }
    let delete = format!("{DESIGN}/delete");
    let r = a.post(&delete, json!({}));
    t.rec("条の設計の削除: IDなしは400", r == (400, json!({"error": "削除対象IDがありません。"})), r.1.to_string());
    let r = a.post(&delete, json!({"id": id}));
    t.rec("条の設計を消せる", r.0 == 200 && one(a).is_null(), r.1.to_string());
}

/// 2
fn history(t: &mut Net, a: &mut App) {
    let list = |a: &mut App, eq: &str| a.get(&format!("{LOG}?equipment={eq}"))["items"].as_array().cloned().unwrap_or_default();
    let add = |a: &mut App, eq: &str, car: &str, at: &str, detail: Value| a.post(LOG, json!({"equipment": eq, "carriage": car, "at": at, "detail": detail}));
    let r = add(a, "SL1", "A台車", "2026-01-01 10:00", json!({"set": "A"}));
    let rows = list(a, "SL1");
    let ok = r.0 == 200 && rows.len() == 1 && rows[0]["detail"] == json!({"set": "A"}) && rows[0]["carriage"] == "A台車";
    t.rec("刃組履歴を記録できる（明細はそのまま戻る）", ok, json!(rows).to_string());
    add(a, "SL1", "B台車", "2026-01-02 10:00", json!([1, 2]));
    let rows = list(a, "SL1");
    t.rec("明細が辞書でなければ空・新しい順", rows[0]["carriage"] == "B台車" && rows[0]["detail"] == json!({}), rows[0].to_string());
    let r = add(a, "SL1", "", "2026-01-03 10:00", Value::Null);
    t.rec("台車が空は400", r == (400, json!({"error": "台車を選んでください。"})), r.1.to_string());
    for i in 1..=22 {
        add(a, "SL1", "A台車", &format!("2026-02-{i:02} 10:00"), Value::Null);
    }
    add(a, "SL2", "A台車", "2026-03-01", Value::Null);
    let rows = list(a, "SL1");
    let oldest = rows.last().and_then(|r| r["at"].as_str()).unwrap_or("").to_string();
    let ok = rows.len() == 20 && oldest.starts_with("2026-02-03") && list(a, "SL2").len() == 1;
    t.rec("1設備20件まで（古いものから捨てる）・別の設備は別", ok, format!("{}件・いちばん古い物 {oldest}", rows.len()));
    let r = a.post(&format!("{LOG}/delete"), json!({"id": rows[0]["id"]}));
    let left = list(a, "SL1");
    t.rec("刃組履歴を消せる", r.0 == 200 && left.len() == 19 && left[0]["id"] == rows[1]["id"], r.1.to_string());
}
