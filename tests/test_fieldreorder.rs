//! 現場段取りの対象設備は設備の改名に追従する（§9.606）。
//!
//! 利用者の報告: 「設備作業者で段取り可の状態で厳密モードの時、並び替えができない」。並べ替えを許すかは「現場段取り可 かつ 対象設備に
//! この設備がある」で決まる。対象設備は**設備名の字**で持つので、設備マスタで改名すると、追従の一覧に載っていなければ旧名のまま残り、
//! **段取り可の端末が黙って並べ替えできなくなる**。画面と同じ口で改名し、マスタに残った字を製品の判定に掛ける。

use crate::app::App;
use crate::kit::{read, Net, Temp};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use wavelog_core::line_ops::field_reorder_equipment_allows;

pub fn run(t: &mut Net) {
    renamed(t);
    same_as_screen(t);
}

/// 「この設備を並べ替えてよいか」の見本。画面の答えが同じかは `test_strictreorder.js` が同じファイルで見る。
fn same_as_screen(t: &mut Net) {
    let cases: Value = serde_json::from_str(&read("tests/fixtures/field_reorder_cases.json")).expect("見本");
    let cases = cases.as_array().expect("見本の並び");
    let bad: Vec<String> = cases.iter().filter(|c| field_reorder_equipment_allows(&c[0], &c[1]) != c[2]).map(|c| c.to_string()).collect();
    t.rec("対象設備の書き方と設備名の綴りの見本どおりに答える（画面と同じ見本）", cases.len() == 12 && bad.is_empty(), format!("{bad:?}"));
}

fn renamed(t: &mut Net) {
    let dir = Temp::new("fieldreorder");
    let mut app = App::new(dir.at("a"), &[]);
    app.mode("edit");
    for name in ["LS3", "LS4", "LS5"] {
        let (code, a) = app.post("/api/equipment-master", json!({"name": name}));
        assert!(code == 200, "設備を足せない: {a}");
    }
    let who = [("op1", "LS4"), ("op2", "LS3,LS4"), ("op3", "*"), ("op4", "LS5")];
    let c = app.master();
    wavelog_core::access_master::ensure(&c).expect("権限の表");
    for (login, eq) in who {
        let add = "INSERT INTO [アクセス権限マスタ] ([ログインID],[PC名],[現場段取り可否],[現場段取り対象設備],[表示順],[有効]) VALUES (?,'pc',1,?,1,-1)";
        c.execute(add, [login, eq]).expect("権限の行");
    }
    let id = app.get("/api/equipment-master")["items"].as_array().expect("設備").iter().find(|e| e["name"] == "LS4").expect("LS4")["id"].clone();
    let (code, a) = app.post("/api/equipment-master/update", json!({"id": id, "name": "LS-4"}));
    t.rec("前提: 画面と同じ口で改名できる", code == 200, a["message"].to_string());

    let mut st = c.prepare("SELECT [ログインID],[現場段取り対象設備] FROM [アクセス権限マスタ] WHERE [PC名]='pc'").expect("権限");
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).expect("権限");
    let got: BTreeMap<String, String> = rows.collect::<Result<_, _>>().expect("権限の行");
    let list = |k: &str| got[k].split(',').map(|s| s.trim().to_string()).collect::<Vec<_>>();
    t.rec("対象設備（1つ・カンマ区切りの中の1つ）が新しい名前へ書き換わる", list("op1") == ["LS-4"] && list("op2") == ["LS3", "LS-4"], format!("{got:?}"));
    t.rec("すべての設備（*）と別の設備は触らない", got["op3"] == "*" && got["op4"] == "LS5", "");
    let allows = |k: &str| field_reorder_equipment_allows(&Value::from(got[k].clone()), &json!("LS-4"));
    t.rec("改名した設備を、段取り可の端末がまだ並べ替えられる", allows("op1") && allows("op2") && allows("op3"), "");
    t.rec("別の設備だけの端末には許さない", !allows("op4"), "");
}
