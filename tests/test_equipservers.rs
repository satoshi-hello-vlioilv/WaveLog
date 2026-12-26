//! 設備ごとのサーバー（§9.838）。アプリを2台立て、画面が使う口と、本物の HTTP のブラウザで確かめる。
//!
//!  1. 1つの設備を受け持てるのは1台だけ。2台目は名乗れず、誰が受け持っているかと行き先を聞く
//!  2. サーバーの決まった設備の予定を、ブラウザが直せるのはそのサーバーからだけ（番号だけで来る更新・まとめ書込の中も）。窓の書込は止めない
//!  3. サーバーが止まっても、ほかのサーバーから見える。直せない訳を言う
//!  4. 設備のサーバーへ渡されたブラウザは、申し込み直さずに使える。渡しの札は1回だけ・URL にブラウザの札を載せない

use crate::app::App;
use crate::kit::{until, Net, Temp};
use crate::share::{rows, Share, PLAN};
use crate::test_browsers::{free_port, Tab};
use serde_json::{json, Value};
use std::net::TcpStream;
use std::path::Path;

fn door(a: &mut App, port: u16, equipment: &str) -> (i64, Value) {
    a.post("/api/browsers/door", json!({"on": true, "port": port, "equipment": equipment}))
}

/// 目印の中身（設備の名前順）。書いている途中の一時ファイルは数えない（見張りの延ばしと重なると、1枚多く見える）。
fn marks(dir: &Path) -> Vec<Value> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|x| x == "json"));
    let mut all: Vec<Value> =
        files.filter_map(|p| serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()).collect();
    all.sort_by_key(|m| m["equipment"].as_str().unwrap_or("").to_string());
    all
}

/// 申し込んで、`a`（サーバー役の PC）が許可する。
fn allowed(a: &mut App, port: u16, name: &str) -> Tab {
    let mut b = Tab::new(port);
    b.ask(name, "事務所PC");
    let no = a.get("/api/browsers")["waiting"][0]["no"].clone();
    a.post("/api/browsers/allow", json!({"no": no, "level": "plan"}));
    b.post("/api/access-mode", json!({"mode": "schedule"}));
    b
}

fn note(equipment: &str, title: &str) -> Value {
    json!({"equipment": equipment, "kind": "コメント", "title": title})
}

pub fn run(t: &mut Net) {
    one_each(t);
    hand_over(t);
}

fn one_each(t: &mut Net) {
    let share = Share::new("equipservers");
    let dir = share.file("schedule.servers");
    let (pa, pb) = (free_port(), free_port());
    let mut a = share.pc("PC-A", &[("schedule_owner_enabled", "off")]);
    let mut b = share.pc("PC-B", &[("schedule_owner_enabled", "off")]);
    for x in [&mut a, &mut b] {
        x.mode("edit");
        x.settled();
        for eq in ["設備A", "設備B", "設備C"] {
            x.post("/api/equipment-master", json!({"name": eq}));
        }
    }
    // 書きかけの一時ファイル（目印は、書いてから置き換える）は、製品もこの網も目印と数えない
    std::fs::create_dir_all(&dir).expect("目印のフォルダ");
    std::fs::write(dir.join("half.0.tmp"), json!({"equipment": "設備A", "id": "書きかけ", "pc": "書きかけ"}).to_string()).expect("書きかけ");
    // ---- 1設備1台 ----
    let (code, v) = door(&mut a, pa, "設備A");
    let ok = code == 200 && v["mine"]["serving"] == true && marks(&dir).len() == 1 && marks(&dir)[0]["pc"] == "PC-A";
    t.rec("受け口を開けると、選んだ設備のサーバーになる", ok, v.to_string());
    let (code, v) = door(&mut b, pb, "設備 Ａ".replace(' ', "").as_str());
    let ok = code == 409 && v["kind"] == "taken" && v["server"]["pc"] == "PC-A" && v["server"]["url"].as_str().is_some_and(|u| u.contains(&pa.to_string()));
    t.rec("2台目は名乗れず、誰が受け持っているかと行き先を聞く", ok, v.to_string());
    t.rec("断られた PC の受け口は開かず、設定にも残らない", TcpStream::connect(("127.0.0.1", pb)).is_err() && !b.at("config/local.json").exists(), "");
    let (code, v) = door(&mut b, pb, "無い設備");
    t.rec("設備マスタに無い名前は断る", code == 400, v.to_string());
    let code = door(&mut b, pb, "設備B").0;
    t.rec("別の設備なら受け持てる", code == 200 && marks(&dir).len() == 2, format!("{:?}", marks(&dir)));
    door(&mut a, pa, "設備A"); // いまの目印を読み直させる（ふだんは30秒ごと）

    // ---- 直せるのは、その設備のサーバーから ----
    let mut w = allowed(&mut a, pa, "佐藤");
    let ok = w.post(&format!("{PLAN}/add"), note("設備A", "自分の設備")).code;
    t.rec("受け持っている設備の予定は、ブラウザから書ける", ok == 200 && rows(&mut a, "設備A").len() == 1, ok.to_string());
    a.mode("schedule");
    let mine = a.post(&format!("{PLAN}/add"), note("設備B", "窓から")).0;
    t.rec("窓（WaveLog を入れた PC）の書込は、どの設備でも止めない", mine == 200, mine.to_string());
    let there = rows(&mut a, "設備B");
    let id = there[0]["id"].clone();
    let own = rows(&mut a, "設備A")[0]["id"].clone();
    let tries = [
        ("追加", "add", note("設備B", "x")),
        ("更新", "update", json!({"id": id, "title": "x"})),
        ("削除", "delete", json!({"id": id})),
        ("並べ替え", "reorder", json!({"equipment": "設備B", "orderedIds": [id]})),
        ("まとめ書込", "batch", json!({"ops": [{"op": "update", "id": own, "title": "混ぜた"}, {"op": "delete", "id": id}]})),
        ("終了", "progress", json!({"equipment": "設備B", "id": id, "action": "finish"})),
    ];
    let odd: Vec<String> = tries
        .into_iter()
        .filter_map(|(what, path, body)| {
            let g = w.post(&format!("{PLAN}/{path}"), body);
            ((g.code, g.kind()) != (403, "other_server") || g.v["server"]["pc"] != "PC-B").then(|| format!("{what} → {} {}", g.code, g.v))
        })
        .collect();
    t.none("ほかのサーバーの設備の予定は、どの口からも直せない（行き先を言う）", &odd, 10);
    let kept = rows(&mut a, "設備A")[0]["title"] == "自分の設備" && rows(&mut a, "設備B").len() == 1;
    t.rec("断ったまとめ書込は、1件も書いていない", kept, "");
    let got = [
        w.post("/api/schedule/session/acquire", json!({"equipment": "設備B"})).kind().to_string(),
        w.post("/api/schedule/run-mode", json!({"equipment": "設備B", "mode": "strict"})).kind().to_string(),
    ];
    t.rec("編集権と運用モードも同じ", got.iter().all(|k| k == "other_server"), format!("{got:?}"));
    let see = w.get(&format!("{PLAN}?equipment=設備B").replace("設備", "%E8%A8%AD%E5%82%99"));
    t.rec("見るのは、どのサーバーからでもできる", see.code == 200 && see.v["entries"].as_array().map_or(0, Vec::len) == 1, see.code.to_string());
    let free = w.post(&format!("{PLAN}/add"), note("設備C", "まだ決めていない")).code;
    t.rec("サーバーを決めていない設備は、今までどおり書ける", free == 200, free.to_string());

    // ---- 移る ----
    let go = w.post("/api/servers/go", json!({"equipment": "設備B", "settings": {}})).v;
    let ok = go["here"] == false && go["url"].as_str().is_some_and(|u| u.contains(&format!(":{pb}/arrive?t=")));
    t.rec("動いている設備のサーバーへは、行き先が返る", ok, go.to_string());
    let here = w.post("/api/servers/go", json!({"equipment": "設備A"})).v;
    let none = w.post("/api/servers/go", json!({"equipment": "設備C"})).v;
    t.rec("自分の受け持ちと、決めていない設備は、ここのまま", here["here"] == true && none["state"] == "none", format!("{here} {none}"));
    let list = w.get("/api/servers").v;
    let secret = marks(&dir).iter().any(|m| m["token"].as_str().is_some_and(|k| !k.is_empty() && list.to_string().contains(k)));
    t.rec("一覧は、設備ごとのサーバーと動いているかを言い、合言葉は出さない", list["servers"].as_array().map_or(0, Vec::len) == 2 && !secret, list.to_string());
    let hand = w.post("/api/servers/hand", json!({"no": "0".repeat(64), "from": "127.0.0.1", "cookie": ""}));
    t.rec("合言葉を知らない相手からは、ブラウザを受け取らない", hand.code == 403, hand.code.to_string());

    // ---- 相手の PC の時計がずれている（§9.850） ----
    let slow = |back: f64| {
        let beat = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("時計").as_secs_f64() - back;
        let m = json!({"equipment": "設備D", "id": "d", "pc": "PC-D", "urls": ["http://127.0.0.1:1"], "token": "x", "beat": beat});
        std::fs::write(dir.join("slow.json"), m.to_string()).expect("目印");
    };
    a.mode("edit");
    let mut said = Vec::new();
    for back in [600.0, 570.0, 540.0] {
        slow(back); // 10分遅れた時計の PC が、30秒ごとに延ばしている
        door(&mut a, pa, "設備A");
        let v = w.get("/api/servers").v;
        said.push(v["servers"].as_array().and_then(|l| l.iter().find(|m| m["pc"] == "PC-D")).map_or(Value::Null, |m| m["running"].clone()));
    }
    std::fs::remove_file(dir.join("slow.json")).expect("片付け");
    door(&mut a, pa, "設備A");
    a.mode("schedule");
    t.rec("時計の遅れた PC でも、延ばし続けていれば「動いている」と言う", said[1..] == [json!(true), json!(true)], format!("{said:?}"));

    // ---- 止まる・やめる ----
    b.post("/__core/schedule/leave", json!({}));
    let m = marks(&dir);
    t.rec("終わると、決めたことを残して「止まっている」と書く", m.len() == 2 && m[1]["stopped"] == true, format!("{m:?}"));
    let go = w.post("/api/servers/go", json!({"equipment": "設備B"})).v;
    t.rec("止まっている設備は、ここで見るだけになる（訳が返る）", go["here"] == true && go["state"] == "stopped", go.to_string());
    let g = w.post(&format!("{PLAN}/add"), note("設備B", "x"));
    let ok = g.kind() == "other_server" && g.v["error"].as_str().is_some_and(|e| e.contains("止まっている"));
    t.rec("止まっているあいだも直せず、どの PC を開けばよいか言う", ok, g.v.to_string());
    a.mode("edit");
    let (code, _) = door(&mut a, pa, "設備B");
    let m = marks(&dir);
    let ok = code == 200 && m.len() == 1 && m[0]["equipment"] == "設備B" && m[0]["taken_from"] == "PC-B";
    t.rec("止まった PC の設備は引き継げて、前の設備の受け持ちは残らない", ok, format!("{code} {m:?}"));
    let (code, v) = a.post("/api/browsers/door", json!({"on": false}));
    t.rec("受け口を閉じると、受け持ちもやめる", code == 200 && marks(&dir).is_empty() && v["mine"]["serving"] == false, v.to_string());
    t.rec("次に開けるときのために、設備は覚えている", v["mine"]["equipment"] == "設備B", v.to_string());
}

/// マスタも共有に置いた2台のあいだを、ブラウザが移る。
fn hand_over(t: &mut Net) {
    let dir = Temp::new("equiphand");
    std::fs::create_dir_all(dir.at("share")).expect("共有");
    let pc = |name: &str| {
        let home = dir.at(name);
        std::fs::create_dir_all(home.join("config")).expect("設定の置き場");
        let conf = json!({"master_db_path": dir.at("share/master.sqlite3"), "master_share_mode": "on", "schedule_share_path": dir.at("share/schedule.sqlite3")});
        std::fs::write(home.join("config/local.json"), conf.to_string()).expect("local.json");
        let mut a = App::new(home, &[]);
        a.mode("edit");
        a
    };
    let (pa, pb) = (free_port(), free_port());
    let mut a = pc("A");
    for eq in ["設備A", "設備B"] {
        a.post("/api/equipment-master", json!({"name": eq}));
    }
    let mut b = pc("B");
    until(|| b.get("/api/equipment-master").to_string().contains("設備B"));
    let got = (door(&mut a, pa, "設備A"), door(&mut b, pb, "設備B"));
    t.rec("マスタを共有した2台も、設備を分けて受け持てる（PC 名が同じに見えても別の PC）", (got.0 .0, got.1 .0) == (200, 200), format!("{got:?}"));

    let mut w = allowed(&mut a, pa, "佐藤");
    let raw = w.cookie.split('=').nth(1).unwrap_or("?").to_string();
    let settings = json!({"AccessMeasurementConfiguredEquipment": "設備B", "x": "</script><b>", "n": 3});
    let go = w.post("/api/servers/go", json!({"equipment": "設備B", "settings": settings})).v;
    let url = go["url"].as_str().unwrap_or("").to_string();
    t.rec("ついさっき許可したブラウザも、許可を持ったまま渡せる", go["here"] == false && go["allowed"] == true, go.to_string());
    t.rec("行き先に、ブラウザの札そのものは載らない", !url.is_empty() && !url.contains(&raw), &url);
    let path = url.find("/arrive").map_or("/", |i| &url[i..]).to_string();

    let mut n = Tab::new(pb);
    let page = n.get(&path);
    t.rec("着いた先で同じ札を受け取る（画面の JS からは読めない）", n.cookie == w.cookie && page.head.contains("HttpOnly"), &page.head);
    let me = n.get("/api/browsers/me").v;
    n.post("/api/access-mode", json!({"mode": "schedule"}));
    let add = n.post(&format!("{PLAN}/add"), note("設備B", "移ってから")).code;
    t.rec("申し込み直さずに、そのまま書ける", me["state"] == "allowed" && add == 200, format!("{me} {add}"));
    let mut again = Tab::new(pb);
    let second = again.get(&path);
    t.rec("渡しの札は1回だけ", again.cookie.is_empty() && second.code == 200, &second.head);

    let id = a.get("/api/browsers")["allowed"][0]["id"].clone();
    a.post("/api/browsers/remove", json!({"id": id}));
    door(&mut b, pb, "設備B"); // 見張りを1周させる（ふだんは30秒ごと）
    let gone = until(|| n.get("/api/browsers/me").v["state"] == "none");
    t.rec("取り消しは、ほかの設備のサーバーにも伝わる", gone, "");
}
