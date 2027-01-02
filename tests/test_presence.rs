//! 誰が繋いでいるかを見せ、切断する（§9.272・§9.513・§9.788）。
//!
//! マスタ側は「誰が触っているか」がまったく見えなかった。書込サイクルが塞いでいるのは**ファイルの壊れ方**で、**人と人の衝突**は別の話。
//! 答えの中身（区分ごとの可否・期限・版の配布・開発者を除く最新版・残るファイル）は試験表（`presence_admin`・`presence`・
//! `presence_files`・`presence_write`）が見る。ここが見るのは**つなぎ**——動いているアプリが、本物のマスタの区分と本物の置き場を読んで
//! 実際に断り、書くこと: 区分は在席の自己申告でなくマスタから引く／切断は 権限が無い・相手が上位・もう居ない・自分自身 を言い分ける／
//! 鍵に区切りの入った物は受け取らない（鍵はそのままファイル名になる）／切断されたら**書き込みだけ**が止まる／ハートビートで在席と
//! 接続の記録が書かれ、終わるときに在席だけが消える。

use crate::app::App;
use crate::kit::{root, until, Net, Temp};
use rusqlite::types::Value as Sql;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use wavelog_core::changelog::{version_in, HISTORY};
use wavelog_core::roles::{role_can, DEVELOPER, MAINTAINER, OPERATOR, USER};

/// ほかの端末。
const OTHER: &str = "PC-OTHER@worker";
const BOSS: &str = "PC-BOSS@boss";
const GONE: &str = "PC-GONE@old";

struct Room {
    app: App,
    live: PathBuf,
    key: String,
}

impl Room {
    fn be(&mut self, role: &str) {
        self.app.row(&[("権限区分", Sql::Text(role.into()))]);
    }

    /// 置き場へ、ほかの端末のファイルを1つ置く。
    fn put(&self, name: &str, data: Value) -> PathBuf {
        let p = self.live.join(name);
        std::fs::create_dir_all(p.parent().expect("置き場")).expect("置き場");
        std::fs::write(&p, data.to_string()).expect("在席のファイル");
        p
    }

    /// 在席を1つ置く。`role` は自己申告、`ago` は何秒前の合図か。
    fn online(&self, key: &str, role: &str, ago: i64) {
        let (pc, login) = key.split_once('@').expect("鍵");
        let at = (chrono::Local::now().naive_local() - chrono::Duration::seconds(ago)).format("%Y-%m-%dT%H:%M:%S%.6f").to_string();
        self.put(&format!("{key}.json"), json!({"key": key, "login": login, "pc": pc, "mode": "edit", "view": "master", "at": at, "role": role}));
    }

    /// 相手を指す口（切断・取り消し・記録を消す）→（状態, 断りの字）。
    fn act(&mut self, what: &str, key: &str) -> (i64, String) {
        let (code, j) = self.app.post(&format!("/api/presence/{what}"), json!({"key": key, "reason": "保守のため"}));
        (code, j["error"].as_str().unwrap_or("").into())
    }

    fn list(&mut self) -> Value {
        self.app.get("/api/presence")
    }

    fn seen(&mut self, key: &str) -> Value {
        self.list()["items"].as_array().into_iter().flatten().find(|x| x["key"] == key).cloned().unwrap_or(Value::Null)
    }
}

fn read_json(p: &Path) -> Value {
    std::fs::read_to_string(p).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null)
}

fn listing(t: &mut Net, r: &mut Room, version: &str) {
    let (login, pc) = r.app.me();
    let d = r.list();
    let from = ["master", "schedule", "local"].iter().any(|s| d["source"] == *s);
    t.rec("一覧が置き場と出どころを答え、読めている", from && d["readable"] == true && d["historyReadable"] == true, d["source"].to_string());
    let me = &d["me"];
    t.rec("この端末の名乗りと区分が載る", me["login"] == *login && me["pc"] == *pc && me["role"] == MAINTAINER, me.to_string());
    t.rec("この端末の版は動いているアプリの版", d["fleet"]["myVersion"] == version, d["fleet"]["myVersion"].to_string());

    r.be(DEVELOPER);
    let add = r.app.post("/api/access-permission-master", json!({"loginId": "boss", "pcName": "", "role": DEVELOPER, "user_id": "t"}));
    t.rec("前提: 別の端末の人を開発者として登録できる", add.0 == 200, add.1["error"].to_string());
    r.be(MAINTAINER);
    r.online(OTHER, DEVELOPER, 0); // 自己申告は開発者
    r.online(BOSS, USER, 0); // 自己申告は一般ユーザー
    r.online(GONE, USER, 105);
    let (other, boss) = (r.seen(OTHER), r.seen(BOSS));
    t.rec("期限切れの在席は出ない・開いている画面も運ばれる", r.seen(GONE).is_null() && other["view"] == "master", "");
    t.rec("区分は在席ファイルではなくマスタから引く", other["role"] == USER && boss["role"] == DEVELOPER, format!("{} {}", other["role"], boss["role"]));
    let buttons = other["canDisconnect"] == true && boss["canDisconnect"] == false;
    t.rec("切断できる相手だけボタンが出る（自己申告で免れられない・開発者は切れない）", buttons, "");
    let d = r.list();
    t.rec("できることも答える", d["can"]["canDisconnect"] == true && d["can"]["canDisconnectDeveloper"] == false, d["can"].to_string());
    let rows = d["items"].as_array().is_some_and(|v| v.iter().all(|x| x.get("outdated").is_some()));
    let sums = d["fleet"]["users"].as_array().is_some_and(|v| !v.is_empty()) && d["fleet"]["latestVersion"].as_str().is_some_and(|s| !s.is_empty());
    t.rec("一覧に最新版・版の状態・利用者ごとの合計が載る（画面は並べるだけ）", rows && sums, d["fleet"]["counts"].to_string());
    let spread = r.app.get(&format!("/api/presence/release-spread?version={version}"))["spread"].clone();
    let n = |k: &str| spread[k].as_i64().unwrap_or(-1);
    let none = r.app.get("/api/presence/release-spread")["spread"].is_null();
    t.rec("配る版と違う版の端末の数を答える（版が無ければ数えない）", n("total") >= n("behind") && n("behind") >= 0 && none, spread.to_string());
}

fn disconnect(t: &mut Net, r: &mut Room) {
    let (login, pc) = r.app.me();
    r.be(USER);
    let (code, why) = r.act("disconnect", OTHER);
    // 「開発者」の字は両方の断りに出るので、別の理由の403と取り違えない字で見る
    t.rec("一般ユーザーは「権限が無い」と断られる（403）", code == 403 && why.contains("だけができます") && why.contains(USER), &why);
    r.be(OPERATOR);
    let codes = ["/api/presence", "/api/presence/release-spread?version=1"].map(|p| r.app.call("GET", p, Value::Null).0);
    t.rec("設備作業者には一覧も数も出さない（403）", codes == [403, 403], "");
    r.be(MAINTAINER);
    let (code, why) = r.act("disconnect", BOSS);
    let above = why.contains("は切断できません") && why.contains(DEVELOPER) && !why.contains("だけができます");
    t.rec("メンテナンス者は開発者を切れず、理由は「相手が上位だから」（403）", code == 403 && above, &why);
    let (code, _) = r.act("disconnect", OTHER);
    let file = r.live.join(format!("{OTHER}.revoke.json"));
    let got = read_json(&file);
    let who = got["by"] == *login && got["byPc"] == *pc && got["reason"] == "保守のため";
    t.rec("切断の指示が残る（誰が・どの端末から・理由）", code == 200 && who, got.to_string());
    t.rec("一覧に切断中と出る", r.seen(OTHER)["revoked"]["reason"] == "保守のため", "");
    let me = r.key.clone();
    let codes = (r.act("disconnect", "PC-ZZ@nobody").0, r.act("disconnect", &me).0);
    t.rec("もう居ない相手は409・自分自身は400", codes == (409, 400), format!("{codes:?}"));
    t.rec("切断を取り消せる", r.act("allow", OTHER).0 == 200 && !file.exists(), "");
}

fn forget(t: &mut Net, r: &mut Room) {
    let victim = r.put("keep.json", json!({"key": "keep", "at": "2020-01-01T00:00:00"}));
    let codes = ["../keep", "..\\keep", "C:keep"].map(|k| r.act("forget", k).0);
    t.rec("区切りの入った鍵は断り、記録の外のファイルを消さない", codes == [400; 3] && victim.exists(), format!("{codes:?}"));
    let [here, gone] = [OTHER, GONE].map(|k| r.put(&format!("history/{k}.json"), json!({"key": k, "login": "x", "pc": "x", "sessions": 1})));
    r.be(USER);
    t.rec("記録を消せるのは開発者・メンテナンス者だけ（403）", r.act("forget", GONE).0 == 403 && gone.exists(), "");
    r.be(MAINTAINER);
    t.rec("接続中の端末の記録は消さない（409）", r.act("forget", OTHER).0 == 409 && here.exists(), "");
    t.rec("使わなくなった端末の記録は消せる", r.act("forget", GONE).0 == 200 && !gone.exists(), "");
}

/// 切断されたら書き込みだけが止まる。
fn revoked(t: &mut Net, r: &mut Room) {
    r.be(DEVELOPER);
    let at = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
    let key = r.key.clone();
    r.put(&format!("{key}.revoke.json"), json!({"key": key, "by": "boss", "byPc": "PC-BOSS", "reason": "点検", "at": at}));
    let doors = [
        ("マスタを書く口", "/api/access-permission-master/delete", json!({"id": -1})),
        ("測定の保存", "/api/measurement/backup", json!({"user_id": "x"})),
        ("モードの切り替え", "/api/access-mode", json!({"mode": "view"})),
    ];
    for (name, path, body) in doors {
        let (code, j) = r.app.post(path, body);
        let why = j["error"].as_str().unwrap_or("");
        t.rec(&format!("切断されると{name}は403で、切断した人と理由を言う"), code == 403 && why.contains("boss") && why.contains("点検"), why);
    }
    t.rec("いまのモードを読むと、切断の指示も載る", r.app.get("/api/access-mode")["revoked"]["by"] == "boss", "");
    t.rec("読みと接続状況の口は止まらない（そこにしか状態が出ない）", r.list()["revoked"]["by"] == "boss", "");
}

/// ハートビートが在席と接続の記録を書く。**切断されていても断らない**（§9.808）——断ると画面は「サーバーとの接続が切れました」と
/// 別の理由を言い、在席も期限で消えて、管理する側の一覧から取り消す相手がいなくなる。
fn heartbeat(t: &mut Net, r: &mut Room, version: &str) {
    let (login, pc) = r.app.me();
    let key = r.key.clone();
    let (here, history) = (r.live.join(format!("{key}.json")), r.live.join(format!("history/{key}.json")));
    let (code, j) = r.app.post(&format!("/api/heartbeat?view={}", "v".repeat(60)), json!({}));
    let mut keys: Vec<&String> = j.as_object().into_iter().flatten().map(|(k, _)| k).collect();
    keys.sort();
    t.rec("切断されていてもハートビートは通る。応答は更新の席・頼まれている更新・版（§9.843）・マスタの見かけ（§9.930）と、ブラウザの申し込み（§9.837）だけ", code == 200 && keys == ["browser", "masters", "ok", "update", "updateAsk", "version"], j.to_string());
    t.rec("ハートビートで在席と記録ができる（裏で書く）", until(|| !read_json(&here).is_null() && !read_json(&history).is_null()), "");
    let e = read_json(&here);
    let who = e["login"] == *login && e["pc"] == *pc && e["mode"] == "edit" && e["role"] == DEVELOPER;
    t.rec("在席に 名乗り・モード・区分・画面（40字まで）・版 が載る", who && e["view"] == "v".repeat(40) && e["version"] == version, e.to_string());
    let h = read_json(&history);
    t.rec("接続の記録にも版が載り、1回目の接続と数える", h["sessions"] == 1 && h["version"] == version, h.to_string());
    let when = |p: &Path| p.metadata().and_then(|m| m.modified()).ok();
    let was = when(&here);
    r.app.post("/api/heartbeat", json!({}));
    t.rec("20秒たたないうちは書き直さない（共有への往復を増やさない）", was.is_some() && when(&here) == was, "");
    t.rec("切断中の端末も一覧に残る（取り消す相手が見える）", r.seen(&key)["revoked"]["by"] == "boss", "");
    let back = r.act("allow", &key).0 == 200 && r.app.post("/api/access-permission-master/delete", json!({"id": -1})).0 != 403;
    t.rec("自分への指示を取り消せば書けるようになる", back, "");
    let (code, _) = r.app.post("/__core/schedule/leave", json!({}));
    t.rec("終わるときに在席だけが消え、接続の記録は残る", code == 200 && !here.exists() && history.exists(), "");
}

pub fn run(t: &mut Net) {
    let can = |r: &str, act: &str| role_can(&json!(r), act, &json!(""));
    let three = [DEVELOPER, MAINTAINER, USER].iter().all(|r| can(r, "presence:view"));
    t.rec("接続状況は設備作業者のほかの全員が見られる（利用者の指示）", three && !can(OPERATOR, "presence:view"), "");
    t.rec("知らない行為はできない扱い", !can(DEVELOPER, "presence:shutdown"), "");

    let dir = Temp::new("presence");
    let version = version_in(root()).expect("版");
    std::fs::create_dir_all(dir.at("a/backend")).expect("版の置き場"); // 版は起動のときに読んで覚える
    std::fs::write(dir.at("a").join(HISTORY), json!([{"version": version, "notes": []}]).to_string()).expect("版");
    let mut app = App::new(dir.at("a"), &[("pc_name", "PC-ME")]);
    app.row(&[("権限区分", Sql::Text(MAINTAINER.into()))]);
    let d = app.get("/api/presence");
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    let mut r = Room { app, live: PathBuf::from(s(&d["dir"])), key: s(&d["me"]["key"]) };
    listing(t, &mut r, &version);
    disconnect(t, &mut r);
    forget(t, &mut r);
    revoked(t, &mut r);
    heartbeat(t, &mut r, &version);
}
