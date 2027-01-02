//! 完了した測定データはどの PC のどのモードの一覧にも届く（§9.616・§9.790）。
//!
//! 利用者の報告: 「測定完了済みのデータに関して、全PCで見られるようにしてください。自動的に同期されておらず、測定したそのPCでしか
//! 閲覧できないような状態になっている」。共有の置き場（設備ごとのフォルダ）へ**別の PC が書いた完了**を置き、各モードの一覧の口が
//! それを返すかを見る。共有は直接読まず手元の写しから（§9.618）なので、あとから書かれた分が次に開いたときに出るかも見る。

use crate::app::App;
use crate::kit::{Net, Temp};
use crate::records::{ids, seed};
use serde_json::{json, Value};

const RID: &str = "LS4|L1|K1|C1";
const LATER: &str = "LS4|L2|K1|C1";
const LIST: &str = "/api/measurement/backup/summary";
const VIEW: &str = "/api/measurement/backup/list-view";

pub fn run(t: &mut Net) {
    let dir = Temp::new("recshare");
    let share = dir.at("share");
    let file = share.join("LS4/records.sqlite3");
    seed(&file, RID, "LS4", "完了");
    seed(&dir.at("pc/db/records.sqlite3"), "MINE", "LS5", "編集中"); // この端末の手元に在るのは自分の1件だけ
    let mut a = App::new(dir.at("pc"), &[("records_share_dir", &share.to_string_lossy())]);

    let edit = a.get(LIST);
    let light = edit["items"].as_array().is_some_and(|v| v.iter().all(|x| x.get("payload").is_none()));
    t.rec("編集モードの一覧の見出しに別の PC の完了が届く（中身は運ばない）", ids(&edit) == [RID, "MINE"] && light, ids(&edit).join(" / "));
    let one = a.get("/api/measurement/backup/get?id=LS4%7CL1%7CK1%7CC1");
    let body: Value = serde_json::from_str(one["item"]["payload"].as_str().unwrap_or("{}")).unwrap_or(Value::Null);
    t.rec("開くときの1件は中身つき", body["status"] == "完了", body.to_string());
    let no = a.call("GET", "/api/measurement/backup/get?id=%20", Value::Null);
    t.rec("記録IDが無い問い合わせは断る", no == (400, json!({"error": "記録IDがありません。"})), format!("{no:?}"));

    let view = a.get(VIEW);
    let hit = view["items"].as_array().into_iter().flatten().find(|x| x["id"] == RID).cloned().unwrap_or(Value::Null);
    let full = hit["status"] == "完了" && hit["payload"].as_str().is_some_and(|p| !p.is_empty());
    t.rec("閲覧・スケジュールモードの一覧にも別の PC の完了が届く（中身つき）", full, view["count"].to_string());
    let eq = a.get("/api/measurement/actuals/equipments")["items"].clone();
    t.rec("実績のある設備に別の PC の設備も並ぶ", eq == json!([{"name": "LS4", "count": 1}, {"name": "LS5", "count": 1}]), eq.to_string());
    t.rec("置き場があれば一覧は「他の PC の分も入っている」と答える", edit["shared"] == true && view["shared"] == true, "");

    seed(&file, LATER, "LS4", "完了");
    let now = ids(&a.get(LIST));
    t.rec("別の PC があとから書いた完了が、次に開いたときに出る", now.contains(&LATER.into()), now.join(" / "));

    let (code, j) = a.post("/api/measurement/records/recopy", json!({}));
    let files = j["files"].clone();
    let only = files.as_array().is_some_and(|v| v.len() == 1 && v[0]["equipment"] == "LS4" && v[0]["state"] == "copied" && v[0]["why"].is_null());
    t.rec("「写し直す」がファイルごとの読み方を返す（§9.619）", code == 200 && only, files.to_string());
    let layout = a.get("/api/storage-layout");
    let row = layout["items"].as_array().into_iter().flatten().find(|x| x["key"] == "recordsShare").cloned().unwrap_or(Value::Null);
    t.rec("共通設定の置き場の行も同じ答え", row["files"] == files, row["files"].to_string());

    // 中身を読めないファイルがある設備は「無い」と答えずに名指しする（§9.864）
    let (share, whole) = (dir.at("share2"), a.get(LIST).get("unread").is_none());
    let broken = share.join("LS6/records.sqlite3");
    seed(&share.join("LS4/records.sqlite3"), RID, "LS4", "完了");
    std::fs::create_dir_all(share.join("LS6")).expect("LS6 のフォルダ");
    std::fs::write(&broken, b"this is not a database").expect("壊れたファイル");
    let mut c = App::new(dir.at("pc2"), &[("records_share_dir", &share.to_string_lossy())]);
    let gap = |j: &Value| j["unread"].as_array().into_iter().flatten().map(|u| format!("{}: {}", u["equipment"], u["say"])).collect::<Vec<_>>();
    let (list, view, one) = (c.get(LIST), c.get(VIEW), c.get("/api/measurement/backup/get?id=NONE"));
    let named = [&list, &view, &one].iter().all(|j| gap(j).len() == 1 && gap(j)[0].contains("LS6"));
    t.rec("読めないファイルがあれば、一覧も1件も、どの設備かと理由を添える", whole && named && one["item"].is_null(), gap(&one).join(" / "));
    t.rec("読めない設備があっても、ほかの設備の記録は出る", ids(&list) == [RID], ids(&list).join(" / "));
    // 数や一覧を答える口は、少ない数を正しい数に見せない（§9.904）
    let panel = json!({"panel": {"visual": "table", "source": "rec", "body": {"rows": [{"column": "@equip"}], "measures": [{"agg": "count"}]}}});
    let asks = [
        "/api/measurement/actuals?from=2000-01-01&to=2099-12-31",
        "/api/measurement/actuals?equipment=LS6&from=2000-01-01&to=2099-12-31",
        "/api/schedule/history?equipment=LS6",
        "/api/schedule/load-factors?equipment=LS6",
        "/api/schedule/overview",
    ];
    let dash = |c: &mut App| c.post("/api/dashboard/query", panel.clone()).1;
    let silent = |c: &mut App| -> Vec<&str> { asks.iter().copied().filter(|u| gap(&c.get(u)).len() != 1).collect() };
    let quiet = silent(&mut c);
    t.rec("測定実績・過去履歴・換算係数・全設備の空きも、読めない設備を名指しする", quiet.is_empty(), quiet.join(" / "));
    let d = dash(&mut c);
    let told = d["failed"][0]["name"] == "LS6" && d["failed"][0]["error"].as_str().is_some_and(|e| e.contains("読めていません"));
    t.rec("ダッシュボードのパネルは、数に入っていない設備を名指しする", told && d["count"] == 1, d["failed"].to_string());
    let other = c.get("/api/measurement/actuals?equipment=LS4&from=2000-01-01&to=2099-12-31");
    t.rec("選んだ設備が読めていれば、ほかの設備のことは言わない", other.get("unread").is_none() && other["count"] == 1, other["unread"].to_string());
    std::fs::remove_file(&broken).expect("壊れたファイルを片付ける");
    seed(&broken, "LS6|L9|K1|C1", "LS6", "完了");
    c.post("/api/measurement/records/recopy", json!({}));
    let list = c.get(LIST);
    t.rec("読めるようになれば、言わなくなり記録も出る", list.get("unread").is_none() && ids(&list).len() == 2, ids(&list).join(" / "));
    let (quiet, d) = (silent(&mut c), dash(&mut c));
    t.rec("読めるようになれば、数を答える口も言わない", quiet.len() == asks.len() && d["failed"] == json!([]), quiet.join(" / "));

    // 置き場が未設定 → この端末の分だけ。名乗りもそう言う（共有と名乗ると「全部見えている」と読まれる）
    seed(&dir.at("alone/db/records.sqlite3"), "MINE", "LS5", "編集中");
    let mut b = App::new(dir.at("alone"), &[]);
    let (edit, view) = (b.get(LIST), b.get(VIEW));
    let mine = ids(&edit) == ["MINE"] && ids(&view) == ["MINE"];
    let said = edit["shared"] == false && view["shared"] == false && view["configured"] == false;
    t.rec("置き場が未設定なら一覧は「この端末の分だけ」と答える（共有と名乗らない）", mine && said, "");
    t.rec("置き場が未設定なら、読み方の一覧は空", b.post("/api/measurement/records/recopy", json!({})).1["files"] == json!([]), "");
}
