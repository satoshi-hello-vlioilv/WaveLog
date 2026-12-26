//! ほかの PC のブラウザの受け口（§9.836）。本物の HTTP で、サーバー役の PC へつないで確かめる。
//!
//! 開いた口は、社内の誰からでも叩ける。だから見張るのは「できること」より**「できないこと」**: 許可していない相手には、製品の口の表
//! （`routes::ROUTES`）を**全部**叩いて1つも書けないこと、許可した相手でもサーバー役の PC の物に触れないことを見る。

use crate::app::{dump, App};
use crate::kit::{Net, Temp};
use crate::share::{rows, Share, PLAN};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;
use wavelog_core::routes::{Lan, ROUTES};

const EQ: &str = "ブラウザ設備";

pub(crate) fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").and_then(|s| s.local_addr()).expect("空いた番号").port()
}

/// 1つのブラウザ（クッキーを持つ）。
pub(crate) struct Tab {
    pub port: u16,
    pub cookie: String,
    host: String,
    origin: String,
}

pub(crate) struct Got {
    pub code: i64,
    pub head: String,
    pub v: Value,
}

impl Got {
    pub fn kind(&self) -> &str {
        self.v["kind"].as_str().unwrap_or("")
    }
}

impl Tab {
    pub fn new(port: u16) -> Tab {
        let host = format!("127.0.0.1:{port}");
        Tab { port, cookie: String::new(), origin: format!("http://{host}"), host }
    }

    pub fn call(&mut self, method: &str, path: &str, body: Value) -> Got {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).expect("受け口");
        s.set_read_timeout(Some(Duration::from_secs(30))).expect("待ちの長さ");
        let body = if body.is_null() { String::new() } else { body.to_string() };
        let origin = if method == "GET" { String::new() } else { format!("Origin: {}\r\n", self.origin) };
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\n{origin}Cookie: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            self.host,
            self.cookie,
            body.len()
        );
        s.write_all((head + &body).as_bytes()).expect("送る");
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).expect("受け取る");
        let cut = raw.windows(4).position(|w| w == b"\r\n\r\n").expect("見出しの終わり");
        let head = String::from_utf8_lossy(&raw[..cut]).into_owned();
        if let Some(c) = head.lines().find_map(|l| l.strip_prefix("Set-Cookie: ")) {
            self.cookie = c.split(';').next().unwrap_or("").to_string();
        }
        let code = head.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        Got { code, head, v: serde_json::from_slice(&raw[cut + 4..]).unwrap_or(Value::Null) }
    }

    pub fn get(&mut self, path: &str) -> Got {
        self.call("GET", path, Value::Null)
    }

    pub fn post(&mut self, path: &str, body: Value) -> Got {
        self.call("POST", path, body)
    }

    pub fn ask(&mut self, name: &str, pc: &str) -> Got {
        self.post("/api/browsers/ask", json!({"name": name, "pc": pc}))
    }

    pub fn add(&mut self, title: &str) -> Got {
        self.post(&format!("{PLAN}/add"), json!({"equipment": EQ, "kind": "コメント", "title": title, "user_id": "なりすまし", "pc_name": "ほかのPC"}))
    }
}

/// 表の口を全部叩く（道の `{名前}` は当たり障りの無い字にする）。
fn sweep(tab: &mut Tab, pick: impl Fn(&str, Lan) -> bool, ok: impl Fn(&Got) -> bool) -> (usize, Vec<String>) {
    let mut n = 0;
    let odd = ROUTES.iter().filter(|r| pick(r.method, r.lan)).filter_map(|r| {
        n += 1;
        let got = tab.call(r.method, &r.path.replace("{table}", "x").replace("{id}", "x"), if r.method == "GET" { Value::Null } else { json!({}) });
        (!ok(&got)).then(|| format!("{} {} → {} {}", r.method, r.path, got.code, got.kind()))
    });
    let odd = odd.collect();
    (n, odd)
}

/// 待っている申し込みの番号。
fn no_of(a: &mut App, name: &str) -> Value {
    a.get("/api/browsers")["waiting"].as_array().and_then(|l| l.iter().find(|w| w["name"] == name)).map_or(Value::Null, |w| w["no"].clone())
}

pub fn run(t: &mut Net) {
    let share = Share::new("browsers");
    let port = free_port();
    let conf = share.at("SERVER-PC").join("config");
    std::fs::create_dir_all(&conf).expect("設定の置き場");
    std::fs::write(conf.join("local.json"), json!({"browser_port": port}).to_string()).expect("設定");
    // 画面の骨組みは、見たい所（埋め込む端末の控え）だけの小さな物で代える
    for (rel, text) in [
        ("templates/index.html", "{{ terminal|tojson }}"),
        ("templates/bundle.list", ""),
        ("templates/boot.json", r#"{"phases":[],"browser_steps":[]}"#),
        ("backend/changelog.json", r#"[{"version":"9.9.9","notes":["x"]}]"#),
    ] {
        let to = share.at("SERVER-PC").join(rel);
        std::fs::create_dir_all(to.parent().expect("置き場")).expect("置き場");
        std::fs::write(to, text).expect("画面の骨組み");
    }
    let mut a = share.pc("SERVER-PC", &[("schedule_owner_enabled", "off")]);
    a.mode("edit"); // サーバー機の人は、測定をしている
    a.settled();
    a.get("/api/browsers");

    let closed = free_port();
    let dir = Temp::new("browsers-off");
    let mut off = App::new(dir.at("a"), &[("browser_port", closed.to_string().as_str())]);
    off.get("/api/whoami");
    t.rec("設定していない PC の受け口は閉じている（共有のマスタに書いてあっても開かない）", TcpStream::connect(("127.0.0.1", closed)).is_err(), "");

    // 起動のとき、番号を別の物が掴んでいた（同じ PC に前にサインインしていた人の WaveLog など）
    let held = std::net::TcpListener::bind(("0.0.0.0", 0)).expect("ふさぐ番号");
    let late = held.local_addr().expect("番号").port();
    let home = dir.at("late");
    std::fs::create_dir_all(home.join("config")).expect("設定の置き場");
    std::fs::write(home.join("config/local.json"), json!({"browser_port": late}).to_string()).expect("設定");
    let mut second = App::new(home, &[]);
    let v = second.get("/api/browsers/door");
    let said = v["open"] == false && v["error"].as_str().is_some_and(|e| e.contains("開いていません"));
    drop(held);
    let opened = crate::kit::until(|| TcpStream::connect(("127.0.0.1", late)).is_ok());
    t.rec("開けなかった受け口は、番号が空けば自分で開き直す（空くまでは、開いていないと言う）", said && opened, v.to_string());
    second.post("/__core/schedule/leave", json!({}));
    std::thread::sleep(std::time::Duration::from_secs(6)); // 開け直しに行く間隔（5秒）より長く見る
    t.rec("終わり始めたら、もう開き直さない", TcpStream::connect(("127.0.0.1", late)).is_err(), "");

    // ---- 許可していない相手 ----
    let mut b = Tab::new(port);
    let (page, js, plan, me) =
        (b.get("/").code, b.get("/static/js/core/base.js").code, b.get(&format!("{PLAN}?equipment={EQ}")).code, b.get("/api/browsers/me").v);
    t.rec("画面と予定は、許可の前でも見える", (page, js, plan) == (200, 404, 200), format!("{page} {js} {plan}"));
    a.post("/api/terminal/settings", json!({"values": {"使用設備": "窓の人の設備"}}));
    let (mine, theirs) = (a.get("/"), b.get("/").v);
    let ok = mine["values"]["使用設備"] == "窓の人の設備" && theirs.is_null();
    t.rec("サーバー役の PC の人の表示の設定は、ブラウザへ渡さない", ok, format!("{mine} {theirs}"));
    t.rec("許可の前だと分かる", me["state"] == "none" && me["server"] == "SERVER-PC", me.to_string());
    let mode = b.get("/api/access-mode").v;
    t.rec("モードは閲覧だけ", mode["mode"] == "view" && mode["canEdit"] == false && mode["canSchedule"] == false, mode.to_string());

    let before = dump(&a.master());
    let (n, odd) = sweep(&mut b, |_, lan| lan == Lan::Allowed, |g| (g.code, g.kind()) == (403, "not_allowed"));
    t.none(&format!("許可していない相手は、許可の要る口を1つも通れない（{n}本）"), &odd, 20);
    let (n, odd) = sweep(&mut b, |_, lan| lan == Lan::No, |g| (g.code, g.kind()) == (403, "server_only"));
    t.none(&format!("この PC の物には触れない（{n}本）"), &odd, 20);
    let (n, odd) = sweep(&mut b, |m, lan| lan == Lan::Anyone && m != "GET", |g| g.code != 500 && g.kind() != "server_only");
    t.none(&format!("残りの書く形の口も落ちない（{n}本）"), &odd, 20);
    t.rec("ここまで全部叩いても、マスタは1字も変わらず、予定も増えない", dump(&a.master()) == before && rows(&mut a, EQ).is_empty(), "");

    // ---- よその画面から ----
    let odd: Vec<String> = [("evil.example", "http://evil.example".to_string()), (&*b.host.clone(), "http://evil.example".to_string()), (&*b.host.clone(), "null".to_string())]
        .into_iter()
        .filter_map(|(host, origin)| {
            let mut e = Tab { port, cookie: b.cookie.clone(), host: host.to_string(), origin: origin.clone() };
            let got = e.ask("よその人", "よそのPC");
            (got.kind() != "wrong_place").then(|| format!("{host} {origin} → {}", got.code))
        })
        .collect();
    t.none("よそのページに書かせた依頼は受け取らない", &odd, 5);
    let mut e = Tab { port, cookie: String::new(), host: "evil.example".into(), origin: String::new() };
    t.rec("よその名前で来た依頼には、読む口も答えない", e.get("/api/whoami").kind() == "wrong_place", "");

    // ---- 申し込みと許可 ----
    let bad = (b.ask("", "事務所").code, b.ask("佐藤", "server-pc").code);
    t.rec("名前の無い申し込み・サーバー役の PC を名乗る申し込みは断る", bad == (400, 400), format!("{bad:?}"));
    let got = b.ask("佐藤", "事務所PC");
    let safe = ["HttpOnly", "SameSite=Strict"].iter().all(|w| got.head.contains(w));
    t.rec("申し込むと札を受け取る（画面の JS からは読めない）", got.code == 200 && safe && b.cookie.len() > 64, &got.head);
    let first = b.cookie.clone();
    b.ask("佐藤", "事務所PC");
    let list = a.get("/api/browsers");
    t.rec("もう一度押しても、札も申し込みも1つのまま", b.cookie == first && list["waiting"].as_array().map_or(0, Vec::len) == 1, list.to_string());
    let got = (b.add("申し込んだだけ").kind().to_string(), b.post("/api/browsers/allow", json!({"no": no_of(&mut a, "佐藤"), "level": "master"})).kind().to_string());
    t.rec("申し込んだだけでは書けず、自分で自分を許可することもできない", got == ("not_allowed".into(), "not_allowed".into()), format!("{got:?}"));

    let (mine, theirs) = (a.post("/api/heartbeat", json!({})).1["browser"].clone(), b.post("/api/heartbeat", json!({})).v["browser"].clone());
    let ok = mine["asks"][0]["name"] == "佐藤" && theirs["state"] == "waiting" && theirs["asks"] == json!([]);
    t.rec("在席の合図が、サーバー役の PC には申し込みを、ブラウザには自分の状態だけを知らせる", ok, format!("{mine} {theirs}"));

    let no = no_of(&mut a, "佐藤");
    let (code, v) = a.post("/api/browsers/allow", json!({"no": no}));
    t.rec("初めての名乗りは、できることを選ばせる", code == 400 && v["error"].as_str().is_some_and(|e| e.contains("選んで")), v.to_string());
    let (code, v) = a.post("/api/browsers/allow", json!({"no": no, "level": "plan"}));
    let me = b.get("/api/browsers/me").v;
    t.rec("サーバー役の PC の人が許可すると、そのブラウザが使えるようになる", code == 200 && me["state"] == "allowed", format!("{v} {me}"));
    let got = b.post("/api/access-mode", json!({"mode": "schedule"}));
    let add = b.add("ブラウザから");
    let by = rows(&mut a, EQ).iter().map(|e| format!("{}/{}/{}", e["title"].as_str().unwrap_or(""), e["createdBy"].as_str().unwrap_or(""), e["createdPc"].as_str().unwrap_or(""))).collect::<Vec<_>>();
    t.rec("予定を書けて、許可した名乗りで残る", (got.code, add.code) == (200, 200) && by == ["ブラウザから/佐藤/事務所PC"], format!("{} {by:?}", add.v));
    let (eq, list) = (b.post("/api/equipment-master", json!({"name": "x"})).code, b.post("/api/browsers/allow", json!({"no": 1})).kind().to_string());
    t.rec("予定だけを許可した人は、マスタを直せず、ほかの人を許可することもできない", (eq, &*list) == (403, "not_judge"), format!("{eq} {list}"));
    t.rec("サーバー役の PC の人のモードは変わらない", a.get("/api/access-mode")["mode"] == "edit", "");
    let (n, odd) = sweep(&mut b, |_, lan| lan == Lan::No, |g| g.kind() == "server_only");
    t.none(&format!("許可した相手も、サーバー役の PC の物には触れない（{n}本）"), &odd, 20);

    let token = first.split('=').nth(1).unwrap_or("?").to_string();
    t.rec("札そのものは、マスタのどこにも残らない", !token.is_empty() && !dump(&a.master()).contains(&token), "");
    let mut fake = Tab::new(port);
    fake.cookie = format!("wl_browser={}", "0".repeat(64));
    t.rec("でたらめな札は、許可していない相手と同じ", fake.add("x").kind() == "not_allowed", "");

    // ---- 区分の上の人の名乗り・取り消し ----
    let sql = "INSERT INTO [アクセス権限マスタ] ([ログインID],[PC名],[編集可否],[スケジュール可否],[権限区分],[マスタ編集],[表示順],[有効]) VALUES ('管理','',1,1,'メンテナンス者','編集可',1,-1)";
    a.master().execute(sql, []).expect("管理の人の行");
    let mut c = Tab::new(port);
    c.ask("管理", "知らないPC");
    let no = no_of(&mut a, "管理");
    let (code, v) = a.post("/api/browsers/allow", json!({"no": no, "level": "plan"}));
    t.rec("自分より上の区分の名乗りは許可できない（名乗るだけで管理者になれない）", code == 403 && c.get("/api/browsers/me").v["state"] == "waiting", v.to_string());
    a.post("/api/browsers/refuse", json!({"no": no}));
    t.rec("断ると、申し込んだ人に「断られた」と伝わる", c.get("/api/browsers/me").v["state"] == "refused", "");
    c.ask("管理", "知らないPC");
    let no = no_of(&mut a, "管理");
    let again = c.get("/api/browsers/me").v["state"].clone();
    a.post("/api/browsers/refuse", json!({"no": no}));
    t.rec("断られたあとも、もう一度申し込める", again == "waiting", again.to_string());

    // 札を失くして申し込み直す（権限の行はもう在るので、できることは選ばなくてよい）
    let mut again = Tab::new(port);
    again.ask("佐藤", "事務所ＰＣ");
    let no = no_of(&mut a, "佐藤");
    let code = a.post("/api/browsers/allow", json!({"no": no})).0;
    let list = a.get("/api/browsers");
    let one = list["allowed"].as_array().map_or(0, Vec::len) == 1;
    let old = b.get("/api/browsers/me").v["state"].clone();
    t.rec("申し込み直した人は前の札と入れ替わる（同じ名乗りが2つ並ばない）", code == 200 && one && old == "none", format!("{code} {old} {list}"));
    again.post("/api/access-mode", json!({"mode": "schedule"}));
    let ok = again.add("入れ替え後").code;
    let (code, _) = a.post("/api/browsers/remove", json!({"id": list["allowed"][0]["id"]}));
    let after = again.add("取り消し後");
    t.rec("取り消すと、その次の1回から書けない", (ok, code) == (200, 200) && after.kind() == "not_allowed", format!("{ok} {code} {}", after.v));

    // ---- 申し込みの数 ----
    let codes: Vec<i64> = (0..8).map(|i| Tab::new(port).ask(&format!("大勢{i}"), "どこか").code).collect();
    t.rec("1つの相手からの申し込みは5件まで", codes == [200, 200, 200, 200, 200, 429, 429, 429], format!("{codes:?}"));

    // ---- 画面からの入切 ----
    let up = || TcpStream::connect(("127.0.0.1", port)).is_ok();
    let (code, v) = a.post("/api/browsers/door", json!({"on": false}));
    let conf_now = || std::fs::read_to_string(share.at("SERVER-PC").join("config/local.json")).expect("設定");
    let shut = crate::kit::until(|| !up());
    t.rec("画面から受け口を閉じられる（設定からも消える）", code == 200 && shut && v["open"] == false && !conf_now().contains("browser_port"), v.to_string());
    let taken = std::net::TcpListener::bind(("0.0.0.0", 0)).expect("ふさぐ番号");
    let busy = taken.local_addr().expect("番号").port();
    let (code, v) = a.post("/api/browsers/door", json!({"on": true, "port": busy}));
    t.rec("ふさがった番号は断り、設定に残さない", code == 409 && !conf_now().contains("browser_port"), v.to_string());
    let (code, v) = a.post("/api/browsers/door", json!({"on": true, "port": port}));
    let url = v["urls"][0]["url"].as_str().unwrap_or("").to_string();
    t.rec("画面から受け口を開け直せて、開くアドレスを言う", code == 200 && up() && url == format!("http://SERVER-PC:{port}/"), v.to_string());
    t.rec("ほかの PC から届いたことが無ければ、そう言う", a.get("/api/browsers/door")["seen"].is_null(), "");

    a.post("/__core/schedule/leave", json!({}));
    t.rec("終わるときに受け口を閉じる", crate::kit::until(|| TcpStream::connect(("127.0.0.1", port)).is_err()), "");
}
