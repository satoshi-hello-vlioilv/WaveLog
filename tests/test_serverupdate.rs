//! 動いているサーバーを、ブラウザから更新する（§9.843）。アプリを2台立て、本物の HTTP のブラウザで確かめる。
//!
//!  1. 頼めるのは開発者・メンテナンス者だけ。ほかの区分には、表は見えても押させない
//!  2. 頼みは、自分のサーバーにも、別の PC のサーバーにも届く（別の PC へは合言葉つき。知らない相手からは受けない）
//!  3. 頼まれた PC は、失う物があれば待ち、無ければ数え、その場の人は「今回は更新しない」「いま更新」を選べる
//!  4. 版の ZIP はブラウザから置ける（LAN の本文の上限 32MB を超えても届く）。許可していない相手の大きい本文は読まない

use crate::app::App;
use crate::kit::Net;
use crate::share::Share;
use crate::test_appupdate::make_zip;
use crate::test_browsers::{free_port, Tab};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

const LIST: &str = "/api/servers/update";
const NEW: &str = "99.0.0";

/// 申し込んで許可をもらう。`role` があれば、その区分にする（区分は、サーバー役の PC でアクセス権限マスタに書く）。
fn tab(a: &mut App, port: u16, name: &str, role: &str) -> Tab {
    let mut b = Tab::new(port);
    b.ask(name, "事務所PC");
    let no = a.get("/api/browsers")["waiting"][0]["no"].clone();
    a.post("/api/browsers/allow", json!({"no": no, "level": "master"}));
    if !role.is_empty() {
        a.master().execute("UPDATE [アクセス権限マスタ] SET [権限区分]=?, [マスタ編集]='編集可' WHERE [ログインID]=?", [role, name]).expect("区分");
    }
    b.post("/api/access-mode", json!({"mode": "edit"}));
    b
}

fn one(v: &Value, pc: &str) -> Value {
    v["servers"].as_array().and_then(|l| l.iter().find(|s| s["pc"] == pc)).cloned().unwrap_or_default()
}

/// ZIP をそのまま送る（JSON でない本文）。→（状態コード, 答えの字）
fn send_zip(b: &Tab, zip: &[u8]) -> (i64, String) {
    let mut s = TcpStream::connect(("127.0.0.1", b.port)).expect("受け口");
    s.set_read_timeout(Some(Duration::from_secs(60))).expect("待ちの長さ");
    let host = format!("127.0.0.1:{}", b.port);
    let head = format!(
        "POST /api/app/update/publish?name=WaveLog-main.zip HTTP/1.1\r\nHost: {host}\r\nOrigin: http://{host}\r\nCookie: {}\r\nContent-Type: application/zip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        b.cookie,
        zip.len()
    );
    // 途中で断る相手は受け取りをやめる。送り切れなくても、答えは読む
    let _ = s.write_all(head.as_bytes()).and_then(|_| s.write_all(zip));
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw).into_owned();
    (text.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0), text)
}

pub fn run(t: &mut Net) {
    let share = Share::new("serverupdate");
    let dir = share.file("updates");
    let conf = [("schedule_owner_enabled", "off"), ("update_dir", dir.to_str().expect("道"))];
    let (pa, pb) = (free_port(), free_port());
    let mut a = share.pc("PC-A", &conf);
    let mut b = share.pc("PC-B", &conf);
    for (x, port, eq) in [(&mut a, pa, "設備A"), (&mut b, pb, "設備B")] {
        x.mode("edit");
        x.settled();
        for e in ["設備A", "設備B"] {
            x.post("/api/equipment-master", json!({"name": e}));
        }
        let code = x.post("/api/browsers/door", json!({"on": true, "port": port, "equipment": eq})).0;
        assert_eq!(code, 200, "受け口を開ける");
    }
    a.post("/api/browsers/door", json!({"on": true, "port": pa, "equipment": "設備A"})); // いまの目印を読み直させる
    placing(t, &mut a, pa);
    let mut w = tab(&mut a, pa, "佐藤", "メンテナンス者");
    asking(t, &mut a, &mut b, &mut w);
    window(t, &mut a, &mut w);
}

/// 置く・配る版を選ぶ。
fn placing(t: &mut Net, a: &mut App, pa: u16) {
    let mut plain = tab(a, pa, "鈴木", "");
    // LAN の本文の上限（32MB）を超える、縮まない字
    let mut seed = 1u64;
    let big: String = (0..44_000_000).map(|_| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        char::from(b' ' + (seed >> 40) as u8 % 90)
    }).collect();
    let zip = make_zip(NEW, &[("program/WaveLog.exe", &big)], &[]);
    let size = zip.len() / 1024 / 1024;
    let (code, text) = send_zip(&plain, &zip);
    t.rec("一般の人が置こうとすると、区分の訳で断る", code == 403 && text.contains("開発者"), format!("{code} {}", crate::kit::head(&text, 300)));
    let v = plain.get(LIST).v;
    t.rec("一般の人にも表は見えるが、頼めないと分かる", v["can"] == false && v["servers"].as_array().map_or(0, Vec::len) == 2, v.to_string());
    let no = plain.post(LIST, json!({"id": one(&v, "PC-B")["id"]}));
    t.rec("一般の人の頼みは断る", no.code == 403, no.v.to_string());

    let mut m = tab(a, pa, "高橋", "開発者");
    let stranger = Tab::new(pa);
    let (code, _) = send_zip(&stranger, &zip);
    t.rec("許可していない相手の大きい本文は、読まずに断る", code == 413 || code == 0 || code == 403, code.to_string());
    let (code, text) = send_zip(&m, &zip);
    t.rec(&format!("開発者は、ブラウザから版を置ける（{size}MB）"), code == 200 && text.contains(NEW), format!("{code} {}", crate::kit::head(&text, 300)));
    let id = m.get(LIST).v["servers"][0]["id"].clone();
    let g = m.post(LIST, json!({"id": id}));
    t.rec("配る版を決める前は、訳を言って断る", g.code == 409 && g.v["error"].as_str().is_some_and(|e| e.contains("配る版がまだ")), g.v.to_string());
    let g = m.post("/api/app/update/release", json!({"version": NEW}));
    let st = m.get("/api/app/update").v;
    t.rec("配る版もブラウザから決められ、誰が決めたかが残る", g.code == 200 && st["release"]["version"] == NEW && st["release"]["setBy"] == "高橋", st["release"].to_string());
}

/// 別の PC のサーバーへ頼む。
fn asking(t: &mut Net, a: &mut App, b: &mut App, w: &mut Tab) {
    let v = w.get(LIST).v;
    let far = one(&v, "PC-B");
    let ok = v["can"] == true && one(&v, "PC-A")["here"] == true && far["here"] == false && far["state"] == "ok" && far["equipment"] == "設備B";
    t.rec("サーバーの表は、設備・PC・動いているかを言う", ok, v.to_string());
    let raw = Tab::new(b.get("/api/browsers/door")["port"].as_u64().unwrap_or(0) as u16).post("/api/servers/update/peer", json!({"who": "だれか"}));
    let ask = b.post("/api/heartbeat", json!({})).1["updateAsk"].clone();
    t.rec("合言葉を知らない相手からの頼みは受けない", raw.code == 403 && ask.is_null(), format!("{} {ask}", raw.code));
    let g = w.post(LIST, json!({"id": far["id"]}));
    let ask = b.post("/api/heartbeat", json!({})).1["updateAsk"].clone();
    let ok = g.code == 200 && ask["who"] == "佐藤" && ask["want"] == NEW && ask["state"] == "asked";
    t.rec("別の PC のサーバーへ頼むと、その PC の窓に「誰の頼みか」が届く", ok, format!("{} {ask}", g.v));
    let mine = a.post("/api/heartbeat", json!({})).1;
    t.rec("頼まれていない PC には出ない", mine["updateAsk"].is_null() && mine["version"].is_string(), mine["updateAsk"].to_string());

    let say = |b: &mut App, why: Value, word: &str| b.post("/api/app/update/say", json!({"page": "窓1", "why": why, "word": word})).1;
    say(b, json!(["測定画面を使っています"]), "");
    let seen = one(&w.get(LIST).v, "PC-B")["ask"].clone();
    let hasty = say(b, json!(["測定画面を使っています"]), "now");
    t.rec("測定しているあいだは「いま更新」と答えても開き直さない", hasty["go"] == false, hasty.to_string());
    t.rec("測定しているあいだは待ち、頼んだ人に訳が見える", seen["state"] == "busy" && seen["why"][0] == "測定画面を使っています", seen.to_string());
    let v = say(b, json!([]), "");
    let seen = one(&w.get(LIST).v, "PC-B")["ask"].clone();
    t.rec("手が空いたら、すぐ開き直さずに30秒数える", v["go"] == false && seen["state"] == "count" && seen["left"].as_f64().is_some_and(|n| n > 25.0), seen.to_string());
    say(b, json!([]), "hold");
    let seen = one(&w.get(LIST).v, "PC-B")["ask"].clone();
    let late = say(b, json!([]), "now")["go"].clone();
    t.rec("その PC の人が「今回は更新しない」を選ぶと、頼んだ人に伝わり、開き直さない", seen["state"] == "held" && late == false, seen.to_string());
    w.post(LIST, json!({"id": far["id"]}));
    let again = say(b, json!([]), "")["ask"]["state"].clone();
    w.post(LIST, json!({"id": far["id"], "cancel": true}));
    let after = (one(&w.get(LIST).v, "PC-B")["ask"].clone(), say(b, json!([]), "now")["go"].clone());
    t.rec("もう一度頼めて、頼んだ人がやめると消える", again == "count" && after == (Value::Null, json!(false)), format!("{again} {after:?}"));

    b.post("/__core/schedule/leave", json!({}));
    let v = w.get(LIST).v;
    let g = w.post(LIST, json!({"id": far["id"]}));
    let ok = one(&v, "PC-B")["state"] == "stopped" && g.code == 409 && g.v["error"].as_str().is_some_and(|e| e.contains("止まっています"));
    t.rec("止まっている PC には頼めず、次に開いたときにそろうと言う", ok, g.v.to_string());
}

/// 自分のサーバー（いま見ている画面を出している PC）へ頼む。
fn window(t: &mut Net, a: &mut App, w: &mut Tab) {
    let id = one(&w.get(LIST).v, "PC-A")["id"].clone();
    w.post(LIST, json!({"id": id}));
    let tried = w.post("/api/app/update/say", json!({"page": "x", "why": [], "word": "now"}));
    t.rec("「いま更新」を言えるのは窓だけ（ブラウザからは言えない）", tried.kind() == "server_only", tried.v.to_string());
    let hb = w.post("/api/heartbeat", json!({})).v;
    t.rec("頼みはブラウザの在席の合図には載らない（版は載る）", hb["updateAsk"].is_null() && hb["version"].is_string(), hb.to_string());
    let say = |a: &mut App, page: &str| a.post("/api/app/update/say", json!({"page": page, "why": [], "word": "now"})).1["go"].clone();
    let got = (say(a, "窓1"), say(a, "窓2"));
    let seen = one(&w.get(LIST).v, "PC-A")["ask"]["state"].clone();
    t.rec("「いま更新」で開き直すのは、窓の画面1枚だけ", got == (json!(true), json!(false)) && seen == "going", format!("{got:?} {seen}"));
    let log = a.log();
    t.rec("誰の頼みで開き直したかが、記録に残る", log.contains("佐藤 が更新を頼みました") && log.contains("佐藤 の頼みで開き直します"), "");
}
