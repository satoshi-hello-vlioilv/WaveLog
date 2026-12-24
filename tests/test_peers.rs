//! 1つのアプリが、何人ものブラウザの相手へ同時に答える（§9.835）。
//!
//! 相手ごとに 名乗り・権限・モードが違う。混ざると「ほかの人の権限で書ける」「ほかの人が書いたと残る」になるので、
//! 製品の口（`/api/…`）へ、違う人が**同時に**聞いて・書いて確かめる。窓の人（この PC）の答えが変わらないことも見る。

use crate::app::App;
use crate::kit::Net;
use crate::share::{rows, Share, PLAN};
use serde_json::{json, Value};

const EQ: &str = "相手テスト設備";

fn who(login: &str, mode: &str, allowed: bool) -> Value {
    json!({"login": login, "pc": format!("{login}のPC"), "allowed": allowed, "mode": mode})
}

fn add(who: &Value, title: &str) -> Value {
    let body = json!({"equipment": EQ, "kind": "コメント", "title": title, "user_id": "なりすまし", "pc_name": "ほかのPC"});
    json!({"who": who, "method": "POST", "path": format!("{PLAN}/add"), "body": body})
}

fn crowd(a: &mut App, list: Vec<Value>) -> Vec<(i64, Value)> {
    let (code, v) = a.post("/__core/crowd", json!(list));
    assert_eq!(code, 200, "{v}");
    v.as_array().into_iter().flatten().map(|r| (r[0].as_i64().unwrap_or(0), r[1].clone())).collect()
}

pub fn run(t: &mut Net) {
    let share = Share::new("peers");
    let mut a = share.pc("SERVER-PC", &[("schedule_owner_enabled", "off")]);
    a.mode("edit"); // サーバー機の人は、測定をしている（編集モード）
    a.settled();
    let c = a.master();
    wavelog_core::access_master::ensure(&c).expect("権限の表");
    for (login, edit, sched) in [("予定係", 0, 1), ("見る人", 0, 0), ("事務", 1, 1)] {
        let sql = "INSERT INTO [アクセス権限マスタ] ([ログインID],[PC名],[編集可否],[スケジュール可否],[表示順],[有効]) VALUES (?,?,?,?,1,-1)";
        c.execute(sql, rusqlite::params![login, format!("{login}のPC"), edit, sched]).expect("権限の行");
    }
    let (plan, look, desk, stranger) =
        (who("予定係", "schedule", true), who("見る人", "schedule", true), who("事務", "schedule", true), who("事務", "schedule", false));

    let me = a.me();
    let ask = |w: &Value| json!({"who": w, "path": "/api/access-mode"});
    let list: Vec<Value> = (0..5).flat_map(|_| [&plan, &look, &desk, &stranger].map(ask)).collect();
    let want = [("予定係", "schedule", false), ("見る人", "view", false), ("事務", "schedule", true), ("事務", "view", false)];
    let got = crowd(&mut a, list);
    let odd: Vec<String> = got
        .iter()
        .enumerate()
        .filter(|(i, (_, j))| (j["loginId"].as_str(), j["mode"].as_str(), j["canEdit"].as_bool()) != { let w = want[i % 4]; (Some(w.0), Some(w.1), Some(w.2)) })
        .map(|(i, x)| format!("{i}: {x:?}"))
        .collect();
    t.none("20件を同時に聞いても、名乗り・モード・権限が混ざらない", &odd, 20);
    t.rec("窓の人の名乗りとモードは変わらない", a.me() == me && a.get("/api/access-mode")["mode"] == "edit", format!("{me:?}"));

    let list = (0..4).flat_map(|i| [add(&plan, &format!("予{i}")), add(&look, &format!("見{i}")), add(&desk, &format!("事{i}")), add(&stranger, &format!("知{i}"))]);
    let got = crowd(&mut a, list.collect());
    let codes: Vec<i64> = got.iter().map(|x| x.0).collect();
    t.rec("予定を書けるのは、許可されて予定を書ける人だけ", codes == [200, 403, 200, 403].repeat(4), format!("{codes:?}"));
    let by: Vec<String> = rows(&mut a, EQ)
        .iter()
        .map(|e| format!("{}{}{}", e["title"].as_str().unwrap_or("").chars().next().unwrap_or(' '), e["createdBy"].as_str().unwrap_or(""), e["createdPc"].as_str().unwrap_or("")))
        .collect();
    let count = |s: &str| by.iter().filter(|x| *x == s).count();
    let ok = by.len() == 8 && count("予予定係予定係のPC") == 4 && count("事事務事務のPC") == 4;
    t.rec("書いた人は、サーバーが決めた名乗りで残る（本文の名乗りは使わない）", ok, by.join(" "));

    let master = |w: &Value, name: &str| json!({"who": w, "method": "POST", "path": "/api/equipment-master", "body": {"name": name}});
    let edit = |w: &Value| { let mut w = w.clone(); w["mode"] = json!("edit"); w };
    let got = crowd(&mut a, vec![master(&edit(&desk), "事務が足した"), master(&edit(&plan), "x"), master(&edit(&stranger), "y")]);
    let codes: Vec<i64> = got.iter().map(|x| x.0).collect();
    t.rec("マスタを書けるのは、許可されて編集できる人だけ", codes == [200, 403, 403], format!("{got:?}"));

    // 在席は、相手それぞれの名前で出る
    let beat = |w: &Value| json!({"who": w, "method": "POST", "path": "/api/heartbeat?view=x"});
    crowd(&mut a, vec![beat(&plan), beat(&desk)]);
    a.post("/api/heartbeat?view=x", json!({}));
    let seen = |a: &mut App| a.get("/api/presence").to_string();
    let all = crate::kit::until(|| ["予定係のPC", "事務のPC", "SERVER-PC"].iter().all(|p| seen(&mut a).contains(p)));
    t.rec("接続状況に、窓の人とブラウザの人が別々に出る", all, "");
}
