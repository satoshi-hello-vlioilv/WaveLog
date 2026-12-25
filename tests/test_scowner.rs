//! 共有スケジュールの書込役（§9.192・§9.269・§9.301・§9.792）。
//!
//! 共有の `schedule.sqlite3` へ**実際に書く役を1台に絞る**。ほかの端末は書き込みだけをその1台へ頼み、読みは手元の写しから。
//! アプリを2台（PC-A・PC-B）立てて同じ共有のフォルダを指させ、画面が使う口と、LAN の受け口だけで確かめる。
//!
//!  1. 既定は入。`off` にすれば誰も名乗らず、各端末が自分で書く
//!  2. 最初の1台が書込役になり、2台目は名乗り出ない
//!  3. 受け口は**合言葉**と**予定を書く7本**しか受けない（停止・設定系マスタ・編集セッションは断る）
//!  4. 頼まれた書込は**頼んだ端末の**利用者・端末名・モードで扱う（書込役のモードで二重に弾かない）・何台もが同時に頼んでも全部書く
//!  5. 頼んだ側の画面は、書いた直後の自分の行を読める・合言葉が古ければ読み直す・頼まれた物を頼み返さない
//!  6. 届かなければ自分で書く。そのあいだは次の書込を待たせない
//!  7. 応答しない書込役だけ、理由を言い分けて引き取れる。誰から引き取ったかが残る（延ばしても消えない）
//!  8. 終わるときは目印と自分の編集セッションを片付ける（人の分は残す）
//!  9. 落ちた書込役は、頼めなかった端末が引き継ぐ（何台が同時でも1台・1件も断らない・§9.840）
//! 10. 書込役でない PC は書込役につないで待ち、書かれたらすぐ取り込む。線が切れたら落ちたと分かる（§9.841）

use crate::app::App;
use crate::kit::{until, until_for, Net};
use crate::share::{rows, titles, Share, PLAN, SYNC};
use serde_json::{json, Map, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

const EQ: &str = "書込役テスト設備";
const FOREVER: &str = "2099-01-01T00:00:00";
const PROBE: &str = "/api/schedule/owner-probe";

fn free_port() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").expect("空いている口");
    l.local_addr().expect("口の番号").port()
}

fn clock() -> f64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).expect("いま").as_secs_f64()
}

fn note(title: &str) -> Value {
    json!({"equipment": EQ, "kind": "コメント", "title": title})
}

/// 1件の答え（状態コード, 本文）。
type Said = (i64, Value);

/// 答えに、書込役へ頼んだ・自分で書いたの印があるか。
fn marks(j: &Value) -> [bool; 2] {
    [j.get("relayedTo").is_some(), j["relayFallback"] == true]
}

fn owner(a: &mut App) -> Value {
    a.get("/api/schedule/owner-status")
}

fn probe(a: &mut App) -> Value {
    a.post(PROBE, json!({})).1["probe"].clone()
}

fn write(a: &mut App, door: &str, body: Value) -> Said {
    a.post(&format!("{PLAN}/{door}"), body)
}

fn one(a: &mut App, title: &str) -> Value {
    rows(a, EQ).into_iter().find(|e| e["title"] == title).unwrap_or(Value::Null)
}

/// 受け口（LAN）と、共有に置く目印。
struct Desk {
    port: u16,
    mark: PathBuf,
    sessions: PathBuf,
}

impl Desk {
    /// 受け口へ直に話す。届かなければ状態コードは 0。
    fn knock(&self, path: &str, body: Option<Value>, token: &str) -> Said {
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        let method = if body.is_empty() { "GET" } else { "POST" };
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Type: application/json\r\n\
             X-Wavelog-Owner-Token: {token}\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let talk = || -> std::io::Result<String> {
            let mut s = TcpStream::connect(("127.0.0.1", self.port))?;
            s.set_read_timeout(Some(Duration::from_secs(20)))?;
            s.write_all((head.clone() + &body).as_bytes())?;
            let mut out = Vec::new();
            s.read_to_end(&mut out)?;
            Ok(String::from_utf8_lossy(&out).into_owned())
        };
        let Ok(text) = talk() else { return (0, Value::Null) };
        let code = text.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        let said = text.split_once("\r\n\r\n").map_or("", |x| x.1);
        (code, serde_json::from_str(said).unwrap_or(Value::Null))
    }

    fn ping(&self) -> Said {
        self.knock("/owner/ping", None, "")
    }

    /// ほかの端末（RELAY-PC）になりすまして、受け口へ書込を頼む。
    fn ask(&self, path: &str, body: Value, mode: &str, token: Option<&str>) -> Said {
        let ours = self.marker()["token"].as_str().unwrap_or("").to_string();
        let body = json!({"path": path, "body": body, "login": "relay_login", "pc": "RELAY-PC", "mode": mode});
        self.knock("/owner/relay", Some(body), token.unwrap_or(&ours))
    }

    fn relay(&self, door: &str, body: Value) -> Said {
        self.ask(&format!("{PLAN}/{door}"), body, "schedule", None)
    }

    fn marker(&self) -> Value {
        std::fs::read_to_string(&self.mark).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null)
    }

    /// 目印を書き換える（別の PC が書いた形）。
    fn put(&self, base: &Value, change: Value) {
        let mut m = base.as_object().cloned().unwrap_or_default();
        m.extend(change.as_object().cloned().unwrap_or_default());
        std::fs::write(&self.mark, Value::Object(m).to_string()).expect("目印");
    }

    /// 居なくなった書込役の目印（受け口は `urls`・延ばしは `ahead` 秒先）を置き、`seen` が真になるまで待つ。引き継ぎや延ばしの
    /// 最中（読む→書く）に置くと消されるので、消えていたら置き直す（ディスクの遅い PC で落ちた・§9.843）。
    fn ghost(&self, urls: Value, ahead: f64, mut seen: impl FnMut() -> bool) -> bool {
        let set = || {
            let now = clock();
            let m = json!({"id": "ghost", "app_id": "wavelog", "token": "t", "pc": "GHOST-PC", "login": "ghost", "beat": now + ahead, "since": now, "port": 1, "urls": urls});
            self.put(&m, json!({}));
        };
        set();
        until(|| {
            let there = self.marker()["pc"] == "GHOST-PC";
            if !there {
                set();
            }
            there && seen()
        })
    }

    /// 人が編集中の設備を足す。
    fn hold(&self, equipment: &str) {
        let mut all: Map<String, Value> = self.held();
        all.insert(equipment.into(), json!({"login": "別の人", "pc": "OTHER-PC", "token": "t", "expires_at": FOREVER}));
        std::fs::write(&self.sessions, Value::Object(all).to_string()).expect("編集セッション");
    }

    fn held(&self) -> Map<String, Value> {
        std::fs::read_to_string(&self.sessions).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }
}

pub fn run(t: &mut Net) {
    let share = Share::new("scowner");
    let port = free_port();
    let d = Desk { port, mark: share.file("schedule.owner.json"), sessions: share.file("schedule.sessions.json") };
    let port = port.to_string();
    let conf = |more: &[(&'static str, &'static str)]| {
        let base = [("schedule_owner_port", port.clone()), ("schedule_owner_ttl_sec", "30".into()), ("schedule_watch_pause_sec", "0".into())];
        base.into_iter().chain(more.iter().map(|(k, v)| (*k, v.to_string()))).collect::<Vec<(&str, String)>>()
    };
    let pc = |name: &str, more: &[(&'static str, &'static str)]| {
        let all = conf(more);
        share.pc(name, &all.iter().map(|(k, v)| (*k, v.as_str())).collect::<Vec<_>>())
    };

    let mut a = pc("PC-A", &[]);
    a.mode("edit"); // 書込役はたいてい編集モードの端末
    until(|| owner(&mut a)["isOwner"] == true);
    let st = owner(&mut a);
    let ok = st["enabled"] == true && st["isOwner"] == true && st["ownerPc"] == "PC-A";
    t.rec("設定が無ければ入（最初の1台が書込役になる）", ok, st.to_string());
    let m = d.marker();
    let there = m["urls"].as_array().into_iter().flatten().any(|u| u.as_str().unwrap_or("").ends_with(&format!(":{port}")));
    let ok = there && m["app_id"] == "wavelog" && !m["token"].as_str().unwrap_or("").is_empty();
    t.rec("目印に合言葉と受け口が載る", ok, m["urls"].to_string());
    let mut b = pc("PC-B", &[]);
    b.mode("schedule");
    let knows = until(|| owner(&mut b)["ownerPc"] == "PC-A") && owner(&mut b)["isOwner"] == false;
    t.rec("2台目は名乗り出ず、誰が書込役かを知る", knows && d.marker()["id"] == m["id"], owner(&mut b).to_string());

    gate(t, &d);
    relayed(t, &d, &mut a);
    asking(t, &d, &mut a, &mut b);
    leaving(t, &d, a, &mut b);
    silent(t, &d, &mut b);
    slow(t, &d);
    heir(t, &d, &mut b);
    rush(t);
    news(t);

    // 1: 切る道
    let mut c = pc("PC-C", &[("schedule_owner_enabled", "off")]);
    c.mode("schedule");
    let (code, j) = write(&mut c, "add", note("切った端末"));
    let st = owner(&mut c);
    let off = st["enabled"] == false && st["isOwner"] == false && st["myUrls"] == json!([]);
    t.rec("切った端末は頼まずに自分で書き、名前も引きに行かない", code == 200 && marks(&j) == [false; 2] && off, format!("{j} {st}"));
    let p = probe(&mut c);
    t.rec("切っているときは、使わない設定だと言う", p["state"] == "none" && p["label"] == "書込役を使わない設定です", p.to_string());
}

/// 3: 受け口が受ける物。
fn gate(t: &mut Net, d: &Desk) {
    until(|| d.ping().0 != 0);
    let (code, j) = d.ping();
    let ok = code == 200 && j["app_id"] == "wavelog" && j["pc"] == "PC-A" && j.get("token").is_none();
    t.rec("生存確認に答える（名前だけ）", ok, j.to_string());
    let (code, j) = d.ask(&format!("{PLAN}/add"), note("x"), "schedule", Some("wrong"));
    t.rec("合言葉が違えば断る（通信エラーではなく403で答える）", code == 403 && j["error"] == "合言葉が違います", format!("{code} {j}"));
    let bad = ["shutdown", "schedule/calendar", "schedule/session/acquire", "access-mode", "schedule/run-mode", "schedule/owner-take"];
    let took: Vec<_> = bad.into_iter().filter(|x| d.ask(&format!("/api/{x}"), json!({}), "schedule", None).0 != 403).map(String::from).collect();
    t.none("決められた道以外は断る（停止・設定系マスタ・編集セッション）", &took, 6);
    let doors = ["add", "update", "delete", "reorder", "batch", "start", "progress"];
    let odd = |(_, (code, j)): &(&str, Said)| *code != 400 || j["error"].as_str().unwrap_or("").contains("受け付けません") || j["error"].is_null();
    let odd: Vec<_> = doors.map(|x| (x, d.relay(x, json!({})))).into_iter().filter(odd).map(|x| format!("{x:?}")).collect();
    t.none("予定を書く7本は受ける（中身が無ければ、その口の言葉で断る）", &odd, 7);
}

/// 4: 頼まれた書込は、頼んだ端末として扱う。
fn relayed(t: &mut Net, d: &Desk, a: &mut App) {
    let mut n = note("頼まれた");
    n["user_id"] = json!("owner_test_uid");
    let (code, j) = d.relay("add", n);
    let ok = code == 200 && j["id"].is_number() && j["revision"].is_number();
    t.rec("頼まれた書込は書込役のモード（編集）で弾かれない", ok, format!("{code} {j}"));
    let e = one(a, "頼まれた");
    t.rec("頼んだ端末の利用者と端末名が残る", e["createdBy"] == "owner_test_uid" && e["createdPc"] == "RELAY-PC", e.to_string());
    d.relay("add", note("名乗り"));
    let e = one(a, "名乗り");
    t.rec("本文に無ければ、頼んだ端末のログインIDを残す（書込役の人にしない）", e["createdBy"] == "relay_login", e["createdBy"].to_string());
    let fix = |title: &str| json!({"id": e["id"], "title": title});
    let (code, j) = d.relay("update", fix("直した"));
    let ok = code == 200 && one(a, "直した")["id"] == e["id"];
    t.rec("直すのも頼んだ端末のモードで決まる（スケジュールモードなら名称を直せる）", ok, format!("{code} {j}"));
    let (code, j) = d.ask(&format!("{PLAN}/update"), fix("だめ"), "edit", None);
    let ok = code == 403 && j["error"].as_str().unwrap_or("").contains("実際の時刻だけ");
    t.rec("編集モードの端末から頼まれたら、実際の時刻だけ", ok, format!("{code} {j}"));

    // 何台もが同時に頼んでも、断らずに全部書く（同じ便に相乗りする・§9.834）
    let gate = std::sync::Barrier::new(12);
    let ask = |i: usize| {
        gate.wait();
        d.relay("add", note(&format!("同時{i}")))
    };
    let said: Vec<Said> = std::thread::scope(|s| {
        let ask = &ask;
        let all: Vec<_> = (0..12).map(|i| s.spawn(move || ask(i))).collect();
        all.into_iter().map(|h| h.join().expect("同時の1台")).collect()
    });
    let (took, there) = (said.iter().filter(|r| r.0 == 200).count(), titles(a, EQ).iter().filter(|x| x.starts_with("同時")).count());
    t.rec("12台が同時に頼んでも、全部書ける", took == 12 && there == 12, format!("書けた {took}・在る {there}"));

    d.hold(EQ);
    let (code, j) = d.relay("add", note("編集中でも"));
    t.rec("既定では他の人が編集中でも書ける（§9.291 ③）", code == 200, format!("{code} {j}"));
    a.conf("schedule_session_block", Some("on"));
    let (code, j) = d.relay("add", note("止まる"));
    let ok = code == 423 && j["sessionLockedBy"]["pcName"] == "OTHER-PC" && j["retryAfterSec"] == 5;
    t.rec("止める設定なら、頼んだ端末として見て断る", ok, format!("{code} {j}"));
    let ops = ["1件目", "2件目"].map(|n| json!({"op": "add", "equipment": EQ, "kind": "コメント", "title": n}));
    let (code, j) = d.relay("batch", json!({"ops": ops}));
    let ok = code == 423 && one(a, "1件目").is_null();
    t.rec("まとめ書込でも、編集中なら全部止める", ok, format!("{code} {j}"));
    a.conf("schedule_session_block", None);
    std::fs::remove_file(&d.sessions).expect("編集セッション");
}

/// 5・7: 画面からの道（B が書く → A へ頼む）と、応答する相手の切り分け。
fn asking(t: &mut Net, d: &Desk, a: &mut App, b: &mut App) {
    let n = owner(b)["relays"].as_i64().unwrap_or(-1);
    let (code, j) = write(b, "add", note("Bから"));
    let ok = code == 200 && j["relayedTo"] == "PC-A" && !marks(&j)[1] && owner(b)["relays"] == n + 1;
    t.rec("2台目の書込は書込役へ頼まれる", ok, format!("{code} {j}"));
    let e = one(b, "Bから");
    t.rec("頼んだ直後に読んでも、自分の行が見える", e["createdPc"] == "PC-B", e.to_string());
    let ops = json!([{"op": "delete", "id": j["id"]}, {"op": "delete", "id": 999999}, {"op": "add", "equipment": EQ, "kind": "コメント", "title": "まとめ"}]);
    let (code, k) = write(b, "batch", json!({"ops": ops}));
    let each: Vec<bool> = k["results"].as_array().into_iter().flatten().map(|x| x["ok"] == true).collect();
    let names = titles(b, EQ);
    let has = |n: &str| names.iter().any(|x| x == n);
    let ok = code == 200 && each == [true, false, true] && has("まとめ") && !has("Bから");
    t.rec("まとめ書込も頼める（1件の失敗はその1件に留まる）", ok, format!("{code} {k}"));
    let (code, j) = write(b, "delete", json!({"id": 999999}));
    let ok = code == 400 && j["error"] == "指定の予定が見つかりません。" && j["relayedTo"] == "PC-A";
    t.rec("書込役の断りは、同じ言葉と状態で返る", ok, format!("{code} {j}"));

    // B に古い目印を読ませてから、本物へ戻す（書込役が入れ替わった直後の形）
    let keep = d.marker();
    d.put(&keep, json!({"token": "もう古い合言葉"}));
    probe(b);
    d.put(&keep, json!({}));
    let (code, j) = write(b, "add", note("古い合言葉"));
    t.rec("手元の合言葉が古いだけなら、読み直して頼み直す", code == 200 && j["relayedTo"] == "PC-A", format!("{code} {j}"));
    d.put(&keep, json!({"token": "違う合言葉", "beat": clock()}));
    probe(b);
    let (code, j) = write(b, "add", note("自分で書く"));
    let ok = code == 200 && marks(&j)[1] && j["relayNote"].as_str().unwrap_or("").contains("合言葉");
    t.rec("読み直しても合わなければ、断り文句でなく自分で書く", ok, format!("{code} {j}"));
    d.put(&keep, json!({}));
    probe(b);

    let p = probe(a);
    t.rec("自分が書込役なら「引き取る必要はありません」", p["state"] == "self" && p["canTake"] == false, p.to_string());
    let p = probe(b);
    let ok = p["state"] == "ok" && p["canTake"] == false && p["ownerPc"] == "PC-A";
    t.rec("応答する書込役は「引き取れません」", ok, p.to_string());
    let take = |b: &mut App| b.post("/api/schedule/owner-take", json!({}));
    let (code, j) = take(b);
    let ok = code == 409 && j["error"] == "書込役は動いています" && d.marker()["id"] == keep["id"];
    t.rec("応答する書込役からは引き取らない（口も断る）", ok, format!("{code} {j}"));
    b.mode("view");
    let got = (b.post(PROBE, json!({})).0, take(b).0);
    t.rec("閲覧モードでも確かめるのは通り、引き取るのは断る", got == (200, 403), format!("{got:?}"));
    b.mode("schedule");
}

/// 8: 書込役が終わるとき。
fn leaving(t: &mut Net, d: &Desk, mut a: App, b: &mut App) {
    a.post("/api/schedule/session/acquire", json!({"equipment": "片付け設備"}));
    d.hold("人の設備");
    let (code, j) = a.post("/__core/schedule/leave", json!({}));
    let ok = code == 200 && j["owner"] == true && !d.mark.exists();
    t.rec("終わるときは書込役をやめ、目印を消す", ok, format!("{code} {j}"));
    let left: Vec<String> = d.held().into_iter().map(|x| x.0).collect();
    let ok = j["sessions"] == json!(["片付け設備"]) && left == ["人の設備"];
    t.rec("編集セッションも手放し、人の分は残る", ok, format!("{j} {left:?}"));
    let code = d.ping().0;
    t.rec("受け口も閉じる", code == 0, code.to_string());
    drop(a); // 期限まで待たずに、次の PC が引き継げる
    let mut p = Value::Null;
    until(|| {
        // 見たいのは、誰も名乗っていないあいだの答え。B が引き継ぎの途中なら目印を消して取りやめさせ、済んでいたら一度譲らせる
        if p["state"] == "self" {
            d.ghost(json!([]), 0.0, || owner(b)["ownerPc"] == "GHOST-PC");
        }
        std::fs::remove_file(&d.mark).ok();
        p = probe(b);
        p["state"] == "none"
    });
    let ok = p["state"] == "none" && p["canTake"] == false && p["note"].as_str().unwrap_or("").contains("巡回");
    t.rec("書込役が居なければ引き取らせない（巡回で決まる）", ok, p.to_string());
}

/// 名前が引けない行き先（届かないが、アプリが落ちたとは分からない）。
const LOST: &str = "http://wl-no-such-host.invalid:5030";

/// 6・7: 応答しない書込役。
fn silent(t: &mut Net, d: &Desk, b: &mut App) {
    let note_has = |p: &Value, w: &str| p["note"].as_str().unwrap_or("").contains(w);
    // 相手の目印を B が読んだ所まで進めて、そのとき確かめた答えを返す
    let stand = |b: &mut App, urls: Value| {
        let mut p = Value::Null;
        d.ghost(urls, 0.0, || {
            p = probe(b);
            p["ownerPc"] == "GHOST-PC"
        });
        p
    };
    let p = stand(b, json!([LOST]));
    t.rec("名前が引けないことを言い分ける", p["state"] == "unknown-host" && p["canTake"] == true, p.to_string());
    let (code, j) = write(b, "add", note("届かない"));
    let ok = code == 200 && marks(&j)[1] && j["relayNote"].as_str().unwrap_or("").contains(LOST) && !one(b, "届かない").is_null();
    t.rec("届かなければ自分で書き、そのことを言う", ok, format!("{code} {j}"));
    t.rec("届かないだけの相手からは、勝手に引き継がない", d.marker()["pc"] == "GHOST-PC", d.marker().to_string());
    let st = owner(b);
    let rest = st["relayDownSec"].as_f64().unwrap_or(0.0);
    let ok = 0.0 < rest && rest <= 30.0 && st["relayDownWhy"].as_str().unwrap_or("").contains(LOST);
    t.rec("休んでいることを画面へ出せる（理由つき）", ok, st.to_string());
    let (code, j) = write(b, "add", note("休み中"));
    let ok = code == 200 && j.get("relayFallback").is_none() && owner(b)["relayFail"] == st["relayFail"];
    t.rec("休んでいるあいだは頼みに行かず、すぐ自分で書く", ok, format!("{code} {j}"));
    let p = stand(b, json!([]));
    t.rec("受け口の書いていない目印も言い分ける", p["state"] == "no-url" && p["canTake"] == true, p.to_string());
    let mute = TcpListener::bind("127.0.0.1:0").expect("黙る相手"); // 繋がるのに黙っている
    let p = stand(b, json!([format!("http://{}", mute.local_addr().expect("口"))]));
    drop(mute);
    t.rec("返事が無いときは、見分けられないと書く", p["state"] == "timeout" && note_has(&p, "見分けられません"), p.to_string());
    let dead = format!("http://127.0.0.1:{}", free_port());
    let p = stand(b, json!([dead]));
    let ok = p["state"] == "refused" && p["canTake"] == true && note_has(&p, "アプリ");
    t.rec("「PCは動いているがアプリが落ちた」を言い分け、引き取れると言う", ok, p.to_string());

    let (code, j) = b.post("/api/schedule/owner-take", json!({}));
    let m = d.marker();
    let ok = code == 200 && j["isOwner"] == true && m["pc"] == "PC-B" && owner(b)["relayDownSec"].as_f64() == Some(0.0);
    t.rec("応答しない書込役は引き取れる", ok, format!("{code} {j}"));
    let from = &m["taken_from"];
    let ok = from["pc"] == "GHOST-PC" && from["by_pc"] == "PC-B" && from["state"] == "refused" && from["auto"] == false;
    t.rec("誰から引き取ったかを目印に残す", ok, from.to_string());
    let open = until(|| d.ping().0 == 200);
    t.rec("引き取ったらすぐ受け口を開く", open && d.ping().1["pc"] == "PC-B", format!("{:?}", d.ping()));
    let (code, j) = write(b, "add", note("自分が書込役"));
    t.rec("自分が書込役なら頼まずに書く", code == 200 && marks(&j) == [false; 2], format!("{code} {j}"));
    let beat = |m: &Value| m["beat"].as_f64().unwrap_or(0.0);
    let later = until(|| beat(&d.marker()) > beat(&m));
    let now = d.marker();
    let same = now["taken_from"] == m["taken_from"] && now["since"] == m["since"];
    t.rec("延ばしても、誰から引き取ったかは消えない", later && same, now["taken_from"].to_string());
}

/// 9: 落ちた書込役は、頼めなかった端末がその場で引き継ぐ（§9.840）。
fn heir(t: &mut Net, d: &Desk, b: &mut App) {
    let dead = format!("http://127.0.0.1:{}", free_port());
    let gone = |b: &mut App, urls: Value, ahead: f64| d.ghost(urls, ahead, || owner(b)["ownerPc"] == "GHOST-PC"); // 次の巡回で譲る
    let ready = gone(b, json!([dead]), 0.0);
    let (code, j) = write(b, "add", note("引き継いで書く"));
    let m = d.marker();
    let ok = ready && code == 200 && marks(&j) == [false; 2] && m["pc"] == "PC-B" && !one(b, "引き継いで書く").is_null();
    t.rec("アプリが落ちた書込役は、頼めなかった端末がその場で引き継いで書く", ok, format!("{code} {j} {}", m["pc"]));
    let ok = m["taken_from"]["pc"] == "GHOST-PC" && m["taken_from"]["auto"] == true && d.ping().1["pc"] == "PC-B";
    t.rec("自分で引き継いだことが目印に残り、受け口も開いている", ok, m["taken_from"].to_string());
    // 繋がるのに答えずに切る相手（混んでいる）は、落ちたのではない
    let busy = TcpListener::bind("127.0.0.1:0").expect("混んでいる相手");
    let at = busy.local_addr().expect("口").to_string();
    let cut = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let n = cut.clone();
    std::thread::spawn(move || busy.incoming().flatten().for_each(|_| {
        n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }));
    let ready = gone(b, json!([format!("http://{at}")]), 0.0);
    let asked = until(|| cut.load(std::sync::atomic::Ordering::SeqCst) >= 2); // 待ちに来て切られ、確かめに来た
    std::thread::sleep(Duration::from_secs(2)); // 待ち: 引き継ぐなら済んでいる長さ
    let still = d.marker()["pc"] == "GHOST-PC";
    t.rec("繋がるのに答えを切る相手からは、落ちたと決めて引き継がない", ready && asked && still, format!("{ready} {asked} {}", d.marker()));
    // 延ばしが途切れたかは自分の時計で測る（相手の時計が進んでいて、目印だけは期限内に見える）
    let ready = gone(b, json!([LOST]), 1000.0);
    let took = until_for(60, || d.marker()["pc"] == "PC-B");
    t.rec("届かない書込役の延ばしも途切れたら、誰も書かなくても引き継ぐ", ready && took, d.marker()["taken_from"].to_string());
}

/// 10: 書込役につないで待ち、書かれたらすぐ取り込む（§9.841）。見張りは60秒ごとなので、速ければ知らせで来た。
fn news(t: &mut Net) {
    let share = Share::new("scowner_news");
    let port = free_port();
    let d = Desk { port, mark: share.file("schedule.owner.json"), sessions: share.file("schedule.sessions.json") };
    let mut all: Vec<App> = (0..3)
        .map(|i| {
            let port = if i == 0 { port } else { free_port() }.to_string();
            let conf = [("schedule_owner_port", &*port), ("schedule_watch_interval_sec", "60"), ("schedule_watch_pause_sec", "60")];
            let mut a = share.pc(&format!("PC-{i}"), &conf);
            a.mode("schedule");
            a.settled();
            until(|| !owner(&mut a)["ownerPc"].as_str().unwrap_or("").is_empty()); // 最初の1台が書込役
            a
        })
        .collect();
    let on = all.iter_mut().all(|a| until(|| owner(a)["news"] == true));
    t.rec("書込役でない PC は、書込役につないで待つ（つながっているかを答える）", on, owner(&mut all[2]).to_string());
    let rev = |a: &mut App| a.get(SYNC)["revision"].as_i64().unwrap_or(-1);
    let mut late = Vec::new();
    for (i, who) in [1, 0, 2, 1].into_iter().enumerate() {
        let (code, j) = write(&mut all[who], "add", note(&format!("知らせ{i}")));
        let (want, from) = (j["revision"].as_i64().unwrap_or(i64::MAX), Instant::now());
        let ok = code == 200 && all.iter_mut().all(|a| until_for(5, || rev(a) >= want && !one(a, &format!("知らせ{i}")).is_null()));
        if !ok || from.elapsed().as_secs_f64() > 3.0 {
            late.push(format!("{i}: {:.1}秒 {ok}", from.elapsed().as_secs_f64()));
        }
        std::thread::sleep(Duration::from_millis(1200)); // 待ち: 知らせを受けた PC が、また待ち始めるまで
    }
    t.none("どの PC が書いても、ほかの全部の PC に3秒かからずに届く", &late, 4);
    let held = d.knock("/owner/news", Some(json!({"after": 0})), "違う");
    t.rec("知らせも合言葉が違えば断る", held.0 == 403, format!("{held:?}"));
    let now = rev(&mut all[1]);
    let from = Instant::now();
    let j = all[1].get(&format!("/api/schedule/news?after={}", now - 1));
    let soon = from.elapsed().as_secs_f64() < 2.0;
    t.rec("画面の問い合わせは、もう変わっていればすぐ答える", soon && j["revision"] == now, format!("{j} {:.1}秒", from.elapsed().as_secs_f64()));

    // つないだ線が切れたら、落ちたと分かる（誰も書かなくても・目印の期限90秒を待たない）
    drop(all.remove(0));
    let heir = until_for(12, || all.iter_mut().any(|a| owner(a)["isOwner"] == true));
    t.rec("書込役が落ちたら、誰も書かなくてもすぐ次が引き継ぐ", heir && d.marker()["taken_from"]["pc"] == "PC-0", d.marker()["taken_from"].to_string());
}

/// 9: 何台もが同時に「頼めなかった」とき。引き継ぐのは1台で、残りはその端末へ頼み直す（1件も断らない）。
fn rush(t: &mut Net) {
    let share = Share::new("scowner_rush");
    let mut all: Vec<App> = (0..6)
        .map(|i| {
            let port = free_port().to_string();
            let mut a = share.pc(&format!("PC-{i}"), &[("schedule_owner_port", &*port)]);
            a.mode("schedule");
            a.settled();
            a
        })
        .collect();
    let known = all.iter_mut().all(|a| until(|| !owner(a)["ownerPc"].as_str().unwrap_or("").is_empty()));
    let who = all.iter_mut().position(|a| owner(a)["isOwner"] == true).unwrap_or(0);
    drop(all.remove(who)); // 書込役が落ちた（目印は残る）
    let one = |i: usize, j: usize| {
        json!({"path": format!("{PLAN}/add"), "body": {"equipment": format!("設備{i}"), "kind": "コメント", "title": format!("{j}人目"), "user_id": "u"}})
    };
    let said: Vec<Value> = std::thread::scope(|s| {
        let ask = |(i, a): (usize, &mut App)| a.post("/__core/together", json!((0..3).map(|j| one(i, j)).collect::<Vec<_>>())).1;
        let all: Vec<_> = all.iter_mut().enumerate().map(|x| s.spawn(move || ask(x))).collect();
        all.into_iter().map(|h| h.join().expect("同時の1台")).collect()
    });
    let took = said.iter().flat_map(|v| v.as_array().into_iter().flatten()).filter(|x| x[0] == 200).count();
    let there = share.column("SELECT COUNT(*) FROM [作業予定]");
    let heirs = until(|| all.iter_mut().filter_map(|a| (owner(a)["isOwner"] == true).then_some(())).count() == 1);
    let ok = known && took == 15 && there == ["15"] && heirs;
    t.rec("書込役が落ちた直後に5台×3人が同時に書いても、1回で全部書け、書込役は1台", ok, format!("書けた {took}・在る {there:?}・{heirs}"));
}

/// 繋いで黙る相手。
fn slow(t: &mut Net, d: &Desk) {
    let mut s = TcpStream::connect(("127.0.0.1", d.port)).expect("受け口");
    s.set_read_timeout(Some(Duration::from_secs(14))).expect("待ちの上限");
    let from = Instant::now();
    let got = s.read(&mut [0; 16]);
    let took = from.elapsed().as_secs_f64();
    t.rec("繋いで黙る相手は時間切れで閉じる（頼む側の待ち12秒より短い）", took < 12.0, format!("{took:.1}秒 {got:?}"));
}
