//! 完了突合（仕掛から消えたロットを実績で探す・§9.364）の網の道具（§9.820）。
//!
//! 検証用の仕掛（`db/test_fixture/sikalotnow_test.sqlite3`）と実績（`sikalotact_test.sqlite3`・仕掛に**居ない**ロットを3件だけ持つ）を
//! 読む端末を1台立てる。突合の定義は、前の版の突合キーから移した「実績突合」の1行（起動の引き継ぎがそのまま作る）。

use crate::app::App;
use crate::kit::{root, until};
use crate::share::{rows, Share, PLAN};
use serde_json::{json, Value};

/// 検証用の仕掛の、頭のロットの設計設備（ほかの設備の予定には入らない・§9.637）。
pub const EQ: &str = "テスト設備A";
pub const JOINS: &str = "/api/query-join-master";
/// 利用者が名指しした、完了日時の列（§9.364）。
pub const END: &str = "前工程実績_作業終了_日付";

/// 仕掛と実績を読む端末（スケジュールモード）。
pub fn desk(share: &Share) -> App {
    let of = |n: &str| root().join(format!("db/test_fixture/sikalot{n}_test.sqlite3")).to_string_lossy().into_owned();
    let conf = [("sikalotnow_path", &*of("now")), ("schedule_owner_enabled", "off"), ("__box_actual_join_registered__", "done")];
    let mut a = share.pc("PC-A", &conf);
    a.mode("edit");
    // 前の版のマスタの形: 1つのファイルの「実績」が在り、設備ごとのファイルの実績（後の版の既定）は無い・引き継ぎはまだ
    a.master().execute("DELETE FROM [データソースマスタ] WHERE [キー]='BOXACT'", []).expect("既定のデータソース");
    let source =
        json!({"key": "SIKALOTACT", "label": "実績データ", "purpose": "実績", "preferred": "実績", "order": 30, "overridePath": of("act")});
    let (code, j) = a.post("/api/data-source-master", source);
    assert!(code == 200, "実績のデータソース: {j}");
    a.conf("__finish_join_migrated__", None);
    a.restart();
    until(|| !joins(&mut a).is_empty());
    until(|| ["SIKALOTNOW", "SIKALOTACT"].iter().all(|k| a.call("GET", &format!("/api/tables?db={k}"), Value::Null).0 == 200)); // 写し終えるまで
    a.mode("schedule");
    a
}

/// 登録してある結合の全部。
pub fn joins(a: &mut App) -> Vec<Value> {
    a.get(JOINS)["items"].as_array().cloned().unwrap_or_default()
}

/// 効いている完了突合だけ。
pub fn finishing(a: &mut App) -> Vec<Value> {
    joins(a).into_iter().filter(|x| x["purpose"] == "完了突合" && x["active"] == true).collect()
}

/// 結合の1行を、いくつかの値だけ変えて保存する。
pub fn change(a: &mut App, one: &Value, more: Value) -> i64 {
    let mut body = one.clone();
    let b = body.as_object_mut().expect("結合の1行");
    b.extend(more.as_object().expect("変える値").clone());
    a.mode("edit");
    let (code, _) = a.post(&format!("{JOINS}/update"), body);
    code
}

/// 作業の予定を1件足す。**明細（仕掛の行の写し）に突合キーの値を入れる**——実運用でも、入れた時の写しがそのまま鍵になる。
pub fn work(a: &mut App, lot: &str, casting: &str, end: &str) -> Value {
    let detail = json!({"ロット番号": lot, "鋳造番号": casting, END: end});
    let body =
        json!({"equipment": EQ, "kind": "作業", "lotNo": lot, "castingNo": casting, "title": lot, "detail": detail, "position": "end"});
    let (code, j) = a.post(&format!("{PLAN}/add"), body);
    assert!(code == 200, "予定 {lot}: {j}");
    row(a, &j["id"])
}

/// その予定の、いまの行。
pub fn row(a: &mut App, id: &Value) -> Value {
    rows(a, EQ).into_iter().find(|e| e["id"] == *id).unwrap_or(Value::Null)
}

/// 行の状態と、その理由（報告に載せる字）。
pub fn state(e: &Value) -> String {
    format!("{} missing={} {}", e["state"], e["missingFromWork"], e["missingReason"])
}
