//! 設備マスタの書き手（§9.754）。画面と同じ口で固定すること:
//!
//!  1. 登録: 値が整って入る（最大条数は1〜40・標準時間は0.1分刻み・使わない機能は語彙の並び・旧い入力内容の綴りは読み替え・運用モードは鍵）
//!  2. 同じ名前（全角・大文字小文字のゆれも）は新しい行を作らず「登録済み」と答える
//!  3. 入力内容を全部外す・名前が空は400
//!  4. 更新: IDが無いは400・送らない鍵は今の値のまま・別の設備の名前に変えるのは409
//!  5. 改名すると、設備名を字で持つ内部マスタ（アクセス権限の現場段取り対象設備）も追従する（§9.606）
//!  6. 削除は無効化（行は残る）・使っているデータがあれば先に内訳を返す（§9.787）・同じ名前の登録は選択を求め（409）、
//!     復元と「別の設備として登録」ができる・退避した名前へ参照が追従する

use crate::app::App;
use crate::kit::{Net, Temp};
use serde_json::{json, Value};

const DOOR: &str = "/api/equipment-master";
const N1: &str = "ZE設備";
const N2: &str = "ZE別";
const NEW: &str = "ZE設備改";

fn items(a: &mut App) -> Vec<Value> {
    a.get(DOOR)["items"].as_array().cloned().unwrap_or_default()
}

fn item(a: &mut App, name: &str) -> Value {
    items(a).into_iter().find(|i| i["name"] == name).unwrap_or(Value::Null)
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("eqmaster");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    let id = register(t, &mut a);
    update(t, &mut a, &id);
    rename(t, &mut a, &id);
    delete(t, &mut a, &id);
}

/// 1〜3。返すのは最初の設備のID。
fn register(t: &mut Net, a: &mut App) -> Value {
    let r = a.post(
        DOOR,
        json!({"name": N1, "kind": " 板 ", "maxStrips": 99, "standardMinutes": 2.25, "maxLineSpeed": "120.55",
               "disabledFeatures": "report、measure,zzz", "disabledMeasureItems": "母材,丈毎", "runMode": "厳密"}),
    );
    let v = item(a, N1);
    t.rec("登録: 200・新規", r.0 == 200 && r.1["registered"] == true && r.1["name"] == N1, r.1.to_string());
    let near = |k: &str, x: f64| v[k].as_f64().is_some_and(|n| (n - x).abs() < 0.06 && ((n * 10.0).round() / 10.0 - n).abs() < 1e-9);
    let ok = v["maxStrips"] == 40 && v["kind"] == "板" && near("standardMinutes", 2.25) && near("maxLineSpeed", 120.55);
    t.rec("登録: 最大条数99→40・区分の空白を取る・標準時間と速度は0.1刻み", ok, v.to_string());
    let ok = v["disabledFeatures"] == json!(["measure", "report"]) && v["disabledMeasureItems"] == json!(["全長", "寸法・外観"]) && v["runMode"] == "strict";
    t.rec("登録: 使わない機能は語彙の並び・旧い入力内容の綴りは読み替え・運用モードは鍵", ok, "");
    let n = items(a).len();
    let r = [a.post(DOOR, json!({"name": "ze設備"})), a.post(DOOR, json!({"name": "ＺＥ設備"}))];
    let ok = r.iter().all(|r| r.0 == 200 && r.1["registered"] == false && r.1["reused"] == true) && items(a).len() == n;
    t.rec("同じ名前（大小・全角のゆれも）は新しい行を作らず登録済みと答える", ok, format!("{r:?}"));
    let all = "全長,寸法・外観,板厚・板幅,ラテラルボー,バリ,テレスコープ,巻ずれ,フラットネス";
    let r = a.post(DOOR, json!({"name": N2, "disabledMeasureItems": all}));
    let ok = r.0 == 400 && r.1["error"].as_str().is_some_and(|e| e.contains("入力内容をすべて外すことはできません")) && item(a, N2).is_null();
    t.rec("入力内容を全部外すのは400", ok, r.1.to_string());
    let r = a.post(DOOR, json!({"name": "  "}));
    t.rec("名前が空は400", r == (400, json!({"error": "設備名を入力してください。"})), r.1.to_string());
    v["id"].clone()
}

/// 4
fn update(t: &mut Net, a: &mut App, id: &Value) {
    let path = format!("{DOOR}/update");
    let r = a.post(&path, json!({"name": N1}));
    t.rec("IDが無いは400", r == (400, json!({"error": "更新対象IDがありません。"})), r.1.to_string());
    a.post(DOOR, json!({"name": N2}));
    let r = a.post(&path, json!({"id": id, "name": N1, "maxStrips": "", "kind": "コイル"}));
    let v = item(a, N1);
    let kept = v["disabledFeatures"] == json!(["measure", "report"]) && v["disabledMeasureItems"] == json!(["全長", "寸法・外観"]) && v["runMode"] == "strict";
    let ok = r.0 == 200 && kept && v["maxStrips"] == "" && v["kind"] == "コイル" && r.1["renamedReferences"] == 0;
    t.rec("更新: 送らない鍵（機能・入力内容・運用モード）は今の値のまま・空欄の条数は未設定", ok, v.to_string());
    let r = a.post(&path, json!({"id": id, "name": "ze別"}));
    t.rec("別の設備の名前（ゆれも）に変えるのは409", r.0 == 409 && r.1["error"].as_str().is_some_and(|e| e.contains(N2)), r.1.to_string());
}

/// 現場段取りの対象設備（人 → 字）。
fn targets(a: &App) -> Vec<(String, String)> {
    let c = a.master();
    let mut st = c.prepare("SELECT [ログインID],[現場段取り対象設備] FROM [アクセス権限マスタ] WHERE [PC名]='zepc' ORDER BY 1").expect("権限の表");
    let got = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).expect("権限の行");
    got.collect::<rusqlite::Result<_>>().expect("権限の行")
}

/// 5
fn rename(t: &mut Net, a: &mut App, id: &Value) {
    a.row(&[]); // 権限の表と、この端末の行
    for (who, eq) in [("a", N1), ("b", "LS3,ze設備"), ("c", "*"), ("d", "ほかの設備")] {
        let q = "INSERT INTO [アクセス権限マスタ] ([ログインID],[PC名],[現場段取り可否],[現場段取り対象設備],[有効]) VALUES (?,'zepc',1,?,1)";
        a.master().execute(q, [who, eq]).expect("対象設備を置く");
    }
    let r = a.post(&format!("{DOOR}/update"), json!({"id": id, "name": NEW}));
    let got = targets(a);
    let list = format!("LS3,{NEW}");
    let want = [("a", NEW), ("b", &list), ("c", "*"), ("d", "ほかの設備")].map(|(k, v)| (k.to_string(), v.to_string()));
    t.rec("改名: 対象設備（1つ・カンマ区切りの中の1つ）が追従し、*と別の設備は触らない", r.0 == 200 && got == want, format!("{got:?}"));
    t.rec("改名: 直した件数を返す", r.1["renamedReferences"] == 2, r.1.to_string());
}

/// 6
fn delete(t: &mut Net, a: &mut App, id: &Value) {
    let path = format!("{DOOR}/delete");
    let r = a.post(&path, json!({"id": id}));
    let keys = ["pendingPlans", "inProgressPlans", "completedPlans", "calendarRows", "stopReasonRows", "loadFactorOverrideRows", "fieldReorderTerminals"];
    let refs = &r.1["references"];
    let shape = refs.as_object().is_some_and(|m| m.len() == keys.len()) && keys.iter().all(|k| refs[k].is_i64());
    // 「A,B」の列挙の中の1つも数える（a と b の2台）
    let ok = r.0 == 409 && r.1["code"] == "schedule_references_exist" && shape && refs["fieldReorderTerminals"] == 2 && !item(a, NEW).is_null();
    t.rec("使っているデータがあれば、消さずに内訳を返す（409）", ok, r.1.to_string());
    let r = a.post(&path, json!({}));
    t.rec("IDの無い削除は400", r.0 == 400 && r.1["error"].as_str().is_some_and(|e| e.contains("ID")), r.1.to_string());
    let r = a.post(&path, json!({"id": id, "force": true}));
    let left: i64 = a.master().query_row("SELECT COUNT(*) FROM [設備マスタ] WHERE [設備名]=?", [NEW], |r| r.get(0)).expect("設備の行");
    t.rec("削除は無効化（一覧から消える・行は残る）", r.0 == 200 && item(a, NEW).is_null() && left == 1, r.1.to_string());
    let r = a.post(DOOR, json!({"name": NEW}));
    let ok = r.0 == 409 && r.1["code"] == "inactive_equipment_name_conflict" && r.1["existingId"] == *id;
    t.rec("削除済みの同名の登録は選択を求める（409）", ok, r.1.to_string());
    let r = a.post(DOOR, json!({"name": NEW, "reuseExisting": true}));
    t.rec("復元: 同じ行が有効に戻る", r.0 == 200 && r.1["reused"] == true && item(a, NEW)["id"] == *id, r.1.to_string());
    a.post(&path, json!({"id": id, "force": true}));
    let r = a.post(DOOR, json!({"name": NEW, "reuseExisting": false}));
    let retired = r.1["retiredAs"].as_str().unwrap_or("").to_string();
    let v = item(a, NEW);
    let ok = r.0 == 200 && r.1["registered"] == true && retired.starts_with(&format!("{NEW}(旧")) && v["id"].is_i64() && v["id"] != *id;
    t.rec("別の設備として登録: 古い行は退避名へ・新しい行が有効", ok, r.1.to_string());
    let got = targets(a);
    let ok = got[0].1 == retired && got[1].1 == format!("LS3,{retired}") && r.1["retiredReferences"] == 2;
    t.rec("別の設備として登録: 参照も退避名へ追従する", ok, format!("{got:?}"));
}
