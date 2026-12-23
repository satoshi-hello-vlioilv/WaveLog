//! アクセス権限マスタの4つの口（一覧・登録・更新・削除）が、門を通しているか（§9.764・§9.787）。
//!
//! 答えの中身（一覧の形・「できること」・区分の門・表の用意）は試験表 `access_master` が見張る。ここが見るのは**つなぎ**——口が「いま操作して
//! いるこの端末」の行をマスタから読み、区分・マスタ編集の段・モードで実際に断ること。この端末の行の区分と段を置き換えて試す:
//!  1. 一覧: 行ごとの「できること」・見張り・語彙が載る
//!  2. 開発者: 下位を登録できる／同じ組み合わせは更新に倒れる／自分の行の区分は変えられない・消せない
//!  3. メンテナンス者: 下位は作れる・開発者は作れない・上限を超えるマスタ編集は断る
//!  4. 一般ユーザー: 同格へ引き上げられない・上位の行は消せない・区分に触らない更新は通る
//!  5. 段とモード: 部分的編集可・設備作業者・閲覧モードでは断る

use crate::app::App;
use crate::kit::{Net, Temp};
use rusqlite::types::Value as Sql;
use serde_json::{json, Value};

const DOOR: &str = "/api/access-permission-master";
const DEV: &str = "開発者";
const KEEP: &str = "メンテナンス者";
const USER: &str = "一般ユーザー";
const WORKER: &str = "設備作業者";
const FULL: &str = "編集可";
const PART: &str = "部分的編集可";
const HIDE: &str = "非表示";

struct Desk(App);

impl Desk {
    /// この端末の区分と段を決める。返すのは行のID。
    fn be(&mut self, role: &str, level: &str) -> i64 {
        let text = |s: &str| Sql::Text(s.to_string());
        self.0.row(&[("編集可否", Sql::Integer(1)), ("権限区分", text(role)), ("マスタ編集", text(level))])
    }
    fn item(&mut self, login: &str) -> Value {
        let j = self.0.get(DOOR);
        j["items"].as_array().into_iter().flatten().find(|x| x["loginId"] == login).cloned().unwrap_or(Value::Null)
    }
    fn add(&mut self, login: &str, role: &str, level: &str) -> (i64, Value) {
        self.0.post(DOOR, json!({"loginId": login, "pcName": format!("PC-{login}"), "canEdit": "編集可", "role": role, "masterEdit": level}))
    }
    fn update(&mut self, body: Value) -> (i64, Value) {
        self.0.post(&format!("{DOOR}/update"), body)
    }
    fn delete(&mut self, id: &Value) -> (i64, Value) {
        self.0.post(&format!("{DOOR}/delete"), json!({"id": id}))
    }
}

/// 403 で、理由にその言葉がある。
fn shut(r: &(i64, Value), word: &str) -> bool {
    r.0 == 403 && r.1["error"].as_str().is_some_and(|e| e.contains(word))
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("accessmaster");
    let mut d = Desk(App::new(dir.at("a"), &[]));
    d.0.mode("edit");
    let me = d.be(DEV, FULL);
    listed(t, &mut d, me);
    developer(t, &mut d, me);
    others(t, &mut d);
    levels(t, &mut d);
}

/// 1
fn listed(t: &mut Net, d: &mut Desk, me: i64) {
    let j = d.0.get(DOOR);
    let caps = |x: &Value| x["caps"].as_array().into_iter().flatten().map(|c| c["key"].clone()).collect::<Vec<_>>();
    let row = j["items"].as_array().into_iter().flatten().find(|x| x["id"] == me).cloned().unwrap_or(Value::Null);
    let words: Vec<Value> = j["capDefs"].as_array().into_iter().flatten().map(|x| x["key"].clone()).collect();
    t.rec("一覧: 行ごとの「できること」が、語彙と同じ11項目・同じ並びで載る", words.len() == 11 && caps(&row) == words, row["caps"].to_string());
    let ok = j["capWatch"]["counts"].is_object()
        && !j["capWatch"]["lone"].is_null()
        && j["roles"] == json!([DEV, KEEP, USER, WORKER])
        && j["masterEditByRole"][WORKER] == json!([HIDE]);
    t.rec("一覧: 見張りと語彙が載る", ok, j["capWatch"].to_string());
    let grant = row["caps"].as_array().into_iter().flatten().find(|c| c["key"] == "role:grant").map(|c| c["state"].clone());
    t.rec("一覧: 開発者の行は区分も変えられる", grant == Some(json!("yes")) && j["roleBootstrap"] == false, format!("{grant:?}"));
}

/// 2
fn developer(t: &mut Net, d: &mut Desk, me: i64) {
    let r = d.add("A", USER, FULL);
    t.rec("開発者: 一般ユーザーを登録できる", r.0 == 200 && r.1["registered"] == true, r.1.to_string());
    let r = d.add("A", KEEP, HIDE);
    let v = d.item("A");
    let ok = r.0 == 200 && r.1["registered"] == false && v["role"] == KEEP && v["masterEdit"] == HIDE;
    t.rec("開発者: 同じ組み合わせは更新に倒れ、値が入る", ok, v.to_string());
    let (login, _) = d.0.me();
    let mut mine = d.item(&login);
    mine["role"] = json!(USER);
    let r = d.update(mine.clone());
    t.rec("自分の行の区分は自分では変えられない（降格も）", shut(&r, "自分"), r.1.to_string());
    let r = d.delete(&json!(me));
    t.rec("自分の行は消せない（消すと区分が既定へ戻る）", shut(&r, "自分") && !d.item(&login).is_null(), r.1.to_string());
    mine["role"] = json!(DEV);
    let r = d.update(mine);
    t.rec("区分に触らなければ自分の行も更新できる", r.0 == 200, r.1.to_string());
    let r = d.0.post(DOOR, json!({"loginId": " ", "pcName": ""}));
    t.rec("ログインIDもPC名も空は断る（400）", r.0 == 400 && r.1["error"].as_str().is_some_and(|e| e.contains("少なくとも一方")), r.1.to_string());
}

/// 3・4
fn others(t: &mut Net, d: &mut Desk) {
    d.be(KEEP, FULL);
    let r = d.add("C", WORKER, HIDE);
    t.rec("メンテナンス者: 設備作業者を作れる（自分より下位）", r.0 == 200 && d.item("C")["role"] == WORKER, r.1.to_string());
    let r = d.add("B", DEV, FULL);
    t.rec("メンテナンス者: 開発者は作れない", shut(&r, "与えられません") && d.item("B").is_null(), r.1.to_string());
    let r = d.add("E", WORKER, FULL);
    t.rec("上限を超えるマスタ編集は断る", shut(&r, "上限") && d.item("E").is_null(), r.1.to_string());

    d.be(USER, FULL);
    let (a, c) = (d.item("A")["id"].clone(), d.item("C")["id"].clone());
    let body = |role: &str, edit: &str| json!({"id": c, "loginId": "C", "pcName": "PC-C", "masterEdit": HIDE, "role": role, "canEdit": edit});
    let r = d.update(body(USER, "編集可"));
    t.rec("一般ユーザー: 同格へは引き上げられない", r.0 == 403 && d.item("C")["role"] == WORKER, r.1.to_string());
    let r = d.update(body(WORKER, "閲覧のみ"));
    t.rec("一般ユーザー: 区分に触らない更新は通り、値が入る", r.0 == 200 && d.item("C")["canEdit"] == "閲覧のみ", r.1.to_string());
    let r = d.delete(&a);
    t.rec("一般ユーザー: 上位（メンテナンス者）の行は消せない", r.0 == 403 && !d.item("A").is_null(), r.1.to_string());
}

/// 5
fn levels(t: &mut Net, d: &mut Desk) {
    d.be(USER, PART);
    let r = d.add("F", USER, FULL);
    t.rec("部分的編集可の端末は管理のマスタへ書けない", shut(&r, "管理のマスタ"), r.1.to_string());
    d.be(WORKER, FULL);
    let r = d.add("F", USER, FULL);
    t.rec("設備作業者の端末はマスタへ書けない（保存値が編集可でも）", shut(&r, "マスタは変更できません"), r.1.to_string());
    d.be(DEV, FULL);
    d.0.mode("view");
    let r = d.add("F", USER, FULL);
    d.0.mode("edit");
    t.rec("閲覧モードでは登録できない", r.0 == 403 && d.item("F").is_null(), r.1.to_string());
    let id = d.item("A")["id"].clone();
    let r = d.delete(&id);
    let live: i64 = d.0.master().query_row("SELECT [有効] FROM [アクセス権限マスタ] WHERE [権限ID]=?", [id.as_i64()], |r| r.get(0)).expect("消した行");
    t.rec("開発者なら消せる（無効化・行は残る）", r.0 == 200 && d.item("A").is_null() && live == 0, r.1.to_string());
}
