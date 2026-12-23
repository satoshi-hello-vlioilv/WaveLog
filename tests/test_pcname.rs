//! この端末の呼び名を確実に取る（§9.208 ⑧）。
//!
//! 利用者の指示: 「PC名が取得できていないようなので工夫してください。起動時に取得して設定情報として保持する形で、確実に取得を
//! お願いします。」 PC 名はアクセス権限マスタとの照合・「誰がどの端末で」・編集セッションの持ち主の全部が見る値なので、欠けると
//! 権限も来歴も分からなくなる。固定すること: 出どころを複数持って使えた最初の物を採る／空・localhost 等は採らない／健全な端末の
//! 答えは変えない／共通設定の `pc_name` で名乗り直せる／起動時に1回決めて持ち続ける。

use crate::app::App;
use crate::kit::{head, Net, Temp};
use serde_json::{json, Value};
use wavelog_core::access_calc::usable_pc_name;
use wavelog_core::identity::PcNames;

const SET: &str = "設定（共通設定のPC名）";

pub fn run(t: &mut Net) {
    // 1. 使える／使えない値の見分け
    let usable = |v: &str| usable_pc_name(&json!(v));
    let odd = ["", "   ", "localhost", "LOCALHOST", "localhost.localdomain", "(none)", "unknown", "127.0.0.1", "::1"];
    let taken: Vec<String> = odd.iter().filter(|x| !usable(x).is_empty()).map(|x| x.to_string()).collect();
    t.none("空・localhost・(none)などは名前として採らない", &taken, 9);
    t.rec("ふつうの名前はそのまま採る（前後の空白と末尾の点だけ落とす）", usable("  LINE1-PC. ") == "LINE1-PC", "");
    t.rec("長すぎる名前は80字で切る", usable(&"x".repeat(500)).len() == 80, "");

    // 2. 使えない値は飛ばして次を採る・覚えている
    let names = PcNames::new();
    let ask = |set: &str, found: &[(&str, &str)]| -> Value {
        names.info(&|| set.to_string(), &|| found.iter().map(|(from, name)| (from.to_string(), json!(name))).collect())
    };
    let a = ask("", &[("socket.gethostname()", "localhost"), ("COMPUTERNAME", "LINE-7")]);
    t.rec("ホスト名が localhost でも別の出どころで名乗れる", a["name"] == "LINE-7" && a["source"] == "COMPUTERNAME", a.to_string());
    let tried: Vec<&Value> = a["tried"].as_array().expect("試した順").iter().map(|x| &x["usable"]).collect();
    t.rec("飛ばした候補も「試した」記録に残る（現地で切り分けられる）", tried == [&json!(false), &json!(true)], "");
    let b = ask("", &[("socket.gethostname()", "別の名前")]);
    t.rec("起動時に1回決めたら覚えている（呼ぶたびに決め直さない）", b["name"] == "LINE-7", b["name"].to_string());
    let c = ask("GENBA-01", &[(SET, "GENBA-01"), ("socket.gethostname()", "LINE-7")]);
    t.rec("共通設定の pc_name が最優先で、その場で効く", c["name"] == "GENBA-01" && c["source"] == SET, c.to_string());

    // 3. 動いているアプリが、本物の出どころから名乗る
    let dir = Temp::new("pcname");
    let mut app = App::new(dir.at("a"), &[]);
    let j = app.get("/api/access-mode");
    let (name, from) = (j["pcName"].as_str().unwrap_or("").to_string(), j["pcNameSource"].as_str().unwrap_or("").to_string());
    t.rec("この端末の名前を決められ、どこから取ったかを答える", !name.is_empty() && !from.is_empty(), format!("{name}（{from}）"));
    let host = usable(std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default().trim());
    if !host.is_empty() {
        t.rec("ホスト名が使えるならその値のまま（既存の権限マスタを無効にしない）", name == host && from.contains("gethostname"), &host);
    }
    let log = std::fs::read_to_string(app.at("local/WaveLog/logs/app.log")).expect("起動の記録");
    let line = log.lines().find(|l| l.contains("この端末の名前")).unwrap_or("");
    let told = line.contains(&name) && line.matches('=').count() >= 5;
    t.rec("起動の記録に、名前・出どころ・試した順が残る（取れない端末の切り分け）", told, head(line, 200));
    app.conf("pc_name", Some("GENBA-01"));
    let j = app.get("/api/access-mode");
    t.rec("共通設定で名乗り直すと、開き直さなくても効く", j["pcName"] == "GENBA-01" && j["pcNameSource"] == SET, j["pcName"].to_string());
    app.conf("pc_name", None);
    t.rec("設定を空へ戻すと自動判定へ戻る", app.get("/api/access-mode")["pcName"] == *name, "");
}
