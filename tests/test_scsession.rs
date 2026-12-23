//! 作業スケジュールの編集権（編集セッション・§9.11・§9.211・§9.791）。
//!
//! **設備ごとに編集できるのは1人**という約束。崩れると2台が同時に同じ設備を並べ替え、あとから来た書込が黙って前の並びを踏む（データは
//! 書込の錠が守るが、利用者には「並べ替えたのに戻る」と見える）。2台のアプリに同じ共有のフォルダを指させ、画面の口で取り合わせる。
//! 固定すること: 誰も持っていなければ取れ、自分の分は延長できる／他端末が持っていれば取れず、誰が・何秒後にもう一度かを言う／奪え、
//! 奪われた側は延長できない／返せるのは自分の分だけ／期限が切れたら空く／書く口の入口は他端末が持っているときだけ弾く／許すのは
//! 予定を触れるモードだけ・止めるか（`blocking`）は設定をその場で読む。

use crate::app::App;
use crate::kit::{Net, Temp};
use serde_json::{json, Value};

const EQ: &str = "編集権テスト設備";
const EQ_URL: &str = "%E7%B7%A8%E9%9B%86%E6%A8%A9%E3%83%86%E3%82%B9%E3%83%88%E8%A8%AD%E5%82%99";

fn ask(a: &mut App, op: &str, eq: &str) -> (i64, Value) {
    a.post(&format!("/api/schedule/session/{op}"), json!({"equipment": eq}))
}

fn status(a: &mut App) -> Value {
    a.get(&format!("/api/schedule/session-status?equipment={EQ_URL}"))
}

fn sessions(a: &mut App) -> Value {
    a.get("/api/schedule/sessions")
}

fn column(j: &Value, key: &str) -> Vec<Value> {
    j["sessions"].as_array().into_iter().flatten().map(|x| x[key].clone()).collect()
}

/// 止める設定のとき、この端末は予定を書けるか（書けなければ断りの文）。
fn write(a: &mut App) -> Result<(), String> {
    a.conf("schedule_session_block", Some("on"));
    let (code, j) = a.post("/api/schedule/plan/add", json!({"equipment": EQ, "kind": "コメント", "title": "x"}));
    a.conf("schedule_session_block", None);
    if code == 200 { Ok(()) } else { Err(j["error"].as_str().unwrap_or("").into()) }
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("scsession");
    let share = dir.at("share");
    std::fs::create_dir_all(&share).expect("共有");
    let path = share.to_string_lossy().into_owned();
    let pc = |name: &str| {
        let conf = [("schedule_share_path", &*path), ("pc_name", name), ("schedule_owner_enabled", "off"), ("schedule_lock_verify_delay_ms", "0")];
        let mut a = App::new(dir.at(name), &conf);
        a.mode("schedule");
        a
    };
    let (mut a, mut b) = (pc("PC-A"), pc("PC-B"));
    let me = sessions(&mut a)["me"]["loginId"].as_str().unwrap_or("").to_string();

    // 取れる／延長できる
    let free = status(&mut a);
    t.rec("誰も持っていなければ「空き」", free == json!({"ok": true, "configured": true, "held": false}), free.to_string());
    t.rec("誰も持っていなければ書ける", write(&mut a).is_ok(), "");
    let (code, got) = ask(&mut a, "acquire", EQ);
    let mine = status(&mut a)["mine"] == true;
    t.rec("誰も持っていなければ取れる", code == 200 && got["equipment"] == EQ && got["blocking"] == false && mine, got.to_string());
    let (code, again) = ask(&mut a, "heartbeat", EQ);
    t.rec("自分の分は延長できる（期限が延びる）", code == 200 && again["expiresAt"].as_str() > got["expiresAt"].as_str(), again.to_string());

    // 他端末は取れない
    let (code, no) = ask(&mut b, "acquire", EQ);
    let who = no["sessionLockedBy"] == json!({"loginId": me, "pcName": "PC-A"}) && no["retryAfterSec"] == 5 && no["blocking"] == false;
    let said = no["error"].as_str().unwrap_or("").to_string();
    t.rec("他端末が持っていれば取れず、誰が持っているかを言う", code == 423 && who && said == format!("{EQ}は{me}@PC-Aが編集中です。"), &said);
    let seen = status(&mut b);
    t.rec("他端末から見ると「自分のものではない」", seen["held"] == true && seen["mine"] == false, "");
    t.rec("自分が持っていれば書ける", write(&mut a).is_ok(), "");
    let refused = write(&mut b);
    t.rec("他端末が持っていれば書けず、同じ言い方で断る", refused == Err(said), format!("{refused:?}"));

    // 在席一覧
    ask(&mut b, "acquire", "あ設備");
    let (sa, sb) = (sessions(&mut a), sessions(&mut b));
    t.rec("在席一覧は全部の設備を名前の順に", column(&sa, "equipment") == ["あ設備", EQ], "");
    let own = column(&sa, "mine") == [false, true] && column(&sb, "mine") == [true, false];
    t.rec("在席一覧の「自分のもの」は見る端末で変わる", own, "");
    let me_too = sa["me"]["pcName"] == "PC-A" && sb["me"]["pcName"] == "PC-B" && sa["ttlSec"] == 90;
    t.rec("在席一覧は自分が誰か・持ち時間も返す", me_too, "");
    ask(&mut b, "release", "あ設備");

    // 奪う
    let (code, took) = ask(&mut b, "take-over", EQ);
    let from = json!({"login": me, "pc": "PC-A"});
    t.rec("編集権を奪え、誰から奪ったかを答える", code == 200 && took["takenFrom"] == from, took.to_string());
    let trace = status(&mut b)["mine"] == true && column(&sessions(&mut a), "takenFrom") == [from];
    t.rec("奪ったあとは奪った側が持ち主・在席一覧にも跡が残る", trace, "");
    t.rec("奪われた側は延長できない（気づかないまま書き続けない）", ask(&mut a, "heartbeat", EQ).0 == 423, "");
    t.rec("奪われた側の書込は弾かれ、奪った側は書ける", write(&mut a).is_err() && write(&mut b).is_ok(), "");

    // 返す
    let ok = (200, json!({"ok": true}));
    t.rec("他端末の分は返せない", ask(&mut a, "release", EQ) == ok && status(&mut b)["held"] == true, "");
    b.mode("view");
    t.rec("閲覧モードでは取れない・奪えない", ask(&mut b, "acquire", EQ).0 == 403 && ask(&mut b, "take-over", EQ).0 == 403, "");
    let back = ask(&mut b, "release", EQ) == ok && status(&mut a)["held"] == false;
    t.rec("返すのは閲覧モードからでも通り、返せば空く", back, "");
    b.mode("edit");
    t.rec("編集モード（現場段取り）でも取れる", ask(&mut b, "acquire", EQ).0 == 200, "");

    // 期限切れ
    let file = share.join("schedule.sessions.json");
    let mut held: Value = serde_json::from_str(&std::fs::read_to_string(&file).expect("在席のファイル")).expect("JSON");
    held[EQ]["expires_at"] = json!("2020-01-01T00:00:00");
    std::fs::write(&file, held.to_string()).expect("在席のファイル");
    t.rec("期限が切れたら在席から消え、書ける", sessions(&mut a)["sessions"] == json!([]) && write(&mut a).is_ok(), "");
    t.rec("期限切れなら別の端末が取れる", ask(&mut a, "acquire", EQ).0 == 200, "");

    // 終わるときの片付け
    let gone = [&mut b, &mut a].map(|x| x.post("/__core/schedule/leave", json!({})).1["sessions"].clone());
    t.rec("終わるときは自分の分だけ全部返す", gone == [json!([]), json!([EQ])] && status(&mut a)["held"] == false, format!("{gone:?}"));

    // 止めるかは設定をその場で読む
    a.conf("schedule_session_block", Some("on"));
    let blocking = sessions(&mut a)["blocking"] == true && ask(&mut a, "acquire", EQ).1["blocking"] == true;
    t.rec("止める設定にしたら次の問い合わせから「止める」と答える", blocking && ask(&mut b, "acquire", EQ).1["blocking"] == false, "");

    // 断りの言い方
    let blank = a.call("GET", "/api/schedule/session-status?equipment=%20", Value::Null).0 == 400 && ask(&mut a, "acquire", " ").0 == 400;
    t.rec("設備を言わない問い合わせは断る", blank, "");
    t.rec("設備を言わずに返しても断らない", ask(&mut a, "release", "") == ok, "");
    let mut c = App::new(dir.at("alone"), &[]);
    c.mode("schedule");
    let (code, j) = ask(&mut c, "acquire", EQ);
    let why = j["error"].as_str().unwrap_or("");
    t.rec("置き場が未設定なら取れず、理由を言う", code == 400 && why.contains("schedule_share_path"), why);
    let calm = ask(&mut c, "release", EQ) == ok && sessions(&mut c)["sessions"] == json!([]) && status(&mut c) == json!({"ok": true, "configured": false});
    t.rec("置き場が未設定なら、返す・在席は空で通る", calm, "");
}
