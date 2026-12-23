//! 列の見せ方を「みんなと同じ／自分だけ」で選ぶ（§9.259）。
//!
//! 利用者の指示「列の表示の部分については、こだわりが強い人もいるので、表示する一覧表毎に共通のものを使うか、個別ID単位のものを使うか
//! 選べるように」。前は全員で1つだったので、こだわりのある人が並びを直すと**全員の見え方が変わった**。画面と同じ口で固定するのは:
//!  1. 既定は共通
//!  2. 個人にすると、いま見えている共通の設定が写る（白紙から始めない）
//!  3. 個人を変えても共通は変わらない／その逆も同じ
//!  4. 他の人は共通のまま
//!  5. 共通へ戻しても個人の行は消えない（また個人へ戻せば続きから）
//!  6. 利用者IDが分からなければ必ず共通（IDを名乗れない端末どうしが同じ「個人設定」を共有しない）
//!  7. 持ち出し（§9.178）は共通の分だけ
//!  8. 紙の割り付けには個人設定を出さない
//!
//! 古い表（持ち主の列が無い）の移行は `column_layout.rs` の単体の試験が見る。

use crate::app::App;
use crate::kit::{read, Net, Temp};
use serde_json::{json, Value};

const DOOR: &str = "/api/column-layout-master";
const T: &str = "list:X:仕掛";
/// 共通を決める人（個人の設定を持たない）。
const ADMIN: &str = "admin";
const ME: &str = "satoshi";

struct Desk(App);

impl Desk {
    fn save(&mut self, who: &str, more: Value) {
        let mut body = json!({"target": T, "user_id": who});
        body.as_object_mut().expect("本文").extend(more.as_object().cloned().unwrap_or_default());
        let (code, j) = self.0.post(DOOR, body);
        assert!(code == 200, "保存: {code} {j}");
    }

    fn scope(&mut self, who: &str, scope: &str) -> (i64, Value) {
        self.0.post(&format!("{DOOR}/scope"), json!({"target": T, "user_id": who, "scope": scope}))
    }

    /// その人が見る物。
    fn see(&mut self, who: &str) -> Value {
        self.0.get(&format!("{DOOR}?target={T}&user={who}"))
    }
}

/// 並び・幅・隠す列。
fn look(v: &Value) -> [Value; 3] {
    ["order", "widths", "hidden"].map(|k| v[k].clone())
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("colscope");
    let mut d = Desk(App::new(dir.at("a"), &[]));
    d.0.mode("edit");
    apart(t, &mut d);
    back(t, &mut d);
    nobody(t, &mut d);
    screens(t);
}

/// 1〜4
fn apart(t: &mut Net, d: &mut Desk) {
    let first = [json!(["A", "B", "C"]), json!({"A": 100}), json!(["C"])];
    d.save(ADMIN, json!({"order": first[0], "widths": first[1], "hidden": first[2]}));
    let all = ["", ADMIN, ME, "taro"].map(|who| d.see(who));
    t.rec("1. 既定では誰でも共通の設定を見る", all.iter().all(|v| v["scope"] == "common" && look(v) == first), "");
    let (code, j) = d.scope(ME, "personal");
    let mine = d.see(ME);
    t.rec("2. 個人へ切り替えると、持ち主が自分になる", code == 200 && mine["scope"] == "personal" && j["personalTargets"] == json!([T]), j["message"].to_string());
    t.rec("2. 切り替えた時は共通と同じ見え方（白紙から始めない）", look(&mine) == first && look(&j) == first, format!("{:?}", look(&mine)));

    // まず個人だけ「隠す列」を共通と**違う値**にする。同じままだと、次の部分保存で残す値を共通から取る欠陥を見分けられない
    d.save(ME, json!({"hidden": ["A"]}));
    let (mine, common) = (d.see(ME), d.see(ADMIN));
    t.rec("3. 個人の隠す列だけを変えられる", mine["hidden"] == json!(["A"]) && common["hidden"] == json!(["C"]), "");
    d.save(ME, json!({"order": ["C", "B", "A"], "widths": {"C": 300}}));
    let (mine, common) = (d.see(ME), d.see(ADMIN));
    t.rec("3. 個人の並びだけが変わり、共通は並び・幅・非表示とも変わらない", mine["order"] == json!(["C", "B", "A"]) && look(&common) == first, format!("{:?}", look(&common)));
    t.rec("3. 個人の触っていない設定は個人の値が残る（共通で塗り替えない）", mine["hidden"] == json!(["A"]), mine["hidden"].to_string());
    d.save(ADMIN, json!({"order": ["B", "A", "C"]}));
    let mine = d.see(ME);
    t.rec("3. 共通を変えても個人は変わらない", mine["order"] == json!(["C", "B", "A"]), mine["order"].to_string());
    let other = d.see("taro");
    t.rec("4. 他の人は共通のまま", other["scope"] == "common" && other["order"] == json!(["B", "A", "C"]), other["order"].to_string());
}

/// 5・7
fn back(t: &mut Net, d: &mut Desk) {
    let (_, j) = d.scope(ME, "common");
    let see = d.see(ME);
    let ok = see["scope"] == "common" && see["order"] == json!(["B", "A", "C"]) && j["personalTargets"] == json!([]);
    t.rec("5. 共通へ戻すと共通を見る・個人設定の一覧から外れる", ok, j["personalTargets"].to_string());
    let (_, j) = d.scope(ME, "personal");
    let see = d.see(ME);
    let ok = see["order"] == json!(["C", "B", "A"]) && j["personalTargets"] == json!([T]);
    t.rec("5. もう一度個人にすると続きから使える（個人の行は消えていない）", ok, see["order"].to_string());
    let only = "list:X:自分だけ";
    d.0.post(&format!("{DOOR}/scope"), json!({"target": only, "user_id": ME, "scope": "personal"}));
    d.0.post(DOOR, json!({"target": only, "user_id": ME, "order": ["Z"]}));
    let mine = d.0.get(&format!("{DOOR}?target={only}&user={ME}"))["order"] == json!(["Z"]);
    let out = d.0.get(&format!("{DOOR}?all=1"));
    let all: Vec<(&str, String)> =
        out["items"].as_array().into_iter().flatten().map(|x| (x["target"].as_str().unwrap_or(""), x["order"].to_string())).collect();
    t.rec("7. 持ち出しは共通の分だけ（個人だけの対象は出ず、中身も共通）", mine && all == [(T, r#"["B","A","C"]"#.to_string())], format!("{all:?}"));
}

/// 6. 利用者IDが空なら必ず共通
fn nobody(t: &mut Net, d: &mut Desk) {
    let see = d.see("");
    let ok = see["scope"] == "common" && see["canPersonalize"] == false && see["order"] == json!(["B", "A", "C"]);
    t.rec("6. 利用者IDが空なら共通・個人にはできないと答える", ok, see["canPersonalize"].to_string());
}

/// 8. 同じ名前の紙を2人が刷って中身が違う、を作らない。印の書き忘れは画面を開かないと気づけないので、字で見る。
fn screens(t: &mut Net) {
    let personal_off = |f: &str| read(&format!("static/js/{f}")).replace(' ', "").contains("personalScope:false");
    t.rec("8. 操業データ表（紙）の口は personalScope:false を宣言している", personal_off("report/opsheet-print.js"), "");
    let lists = ["list/list-columns.js", "measure/records-store.js", "schedule/schedule-view.js", "report/actuals-view.js"];
    let shut: Vec<&str> = lists.into_iter().filter(|f| personal_off(f)).collect();
    t.rec("8. 表示する一覧の口は個人設定を塞いでいない", shut.is_empty(), shut.join(", "));
}
