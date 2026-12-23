//! 帳票ブロックマスタの書き手（§9.753）。画面と同じ口で固定すること:
//!
//!  1. 作る・幅と行数は規格の数へ寄る・列数は 0〜12・同じ（設備,名前）は新しい行を作らず同じ行を直す
//!  2. 呼び名（`kindText` など）でも受ける・知らない値は既定へ倒す
//!  3. 渡していない設定は今の値のまま（備考だけ直しても内容・繰返・最大表示が残る）
//!  4. 既定の塊と同じ名前の自作は断る・名前が空・IDが無いは400
//!  5. 既定の塊は消せない・自作は消せる
//!  6. 操業データ項目の名前を変えると、`settings.opData.<旧>` を指す塊だけが追従する
//!  7. 既定の塊の用意は、開き直しても増えない

use crate::app::App;
use crate::kit::{Net, Temp};
use serde_json::{json, Value};

const DOOR: &str = "/api/report-block-master";

fn blocks(a: &mut App) -> Vec<Value> {
    a.get(DOOR)["items"].as_array().cloned().unwrap_or_default()
}

fn block(a: &mut App, id: &Value) -> Value {
    blocks(a).into_iter().find(|b| b["id"] == *id).unwrap_or(Value::Null)
}

/// 400 で、理由にその言葉がある。
fn denied(r: &(i64, Value), word: &str) -> bool {
    r.0 == 400 && r.1["error"].as_str().is_some_and(|e| e.contains(word))
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("rbmaster");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    let first = blocks(&mut a);
    a.restart();
    a.mode("edit");
    let ok = !first.is_empty() && first.iter().all(|b| b["builtin"].as_str().is_some_and(|k| !k.is_empty())) && blocks(&mut a) == first;
    t.rec("既定の塊は最初から在り、開き直しても増えない", ok, format!("{}枚", first.len()));
    save(t, &mut a);
    refuse(t, &mut a, &first[0]);
    rename(t, &mut a);
}

/// 1〜3
fn save(t: &mut Net, a: &mut App) {
    let r = a.post(DOOR, json!({"equipment": "*", "name": "塊", "span": 5, "rows": 7, "cols": 99, "content": "ロット=basic.lotNo"}));
    let id = r.1["id"].clone();
    let b = block(a, &id);
    let got = json!([b["span"], b["rows"], b["cols"]]);
    t.rec("作る: 幅5→4・行数7→6・列数99→12", r.0 == 200 && got == json!([4, 6, 12]), got.to_string());
    let r = a.post(DOOR, json!({"equipment": "*", "name": "塊", "note": "同じ行"}));
    let b = block(a, &id);
    t.rec("同じ（設備,名前）は新しい行を作らず同じ行を直す", r.1["id"] == id && b["note"] == "同じ行", r.1.to_string());

    let r = a.post(
        DOOR,
        json!({"equipment": "*", "name": "呼び名", "kindText": "エリア（枠と文字）", "repeatText": "分割後の子ロットごと", "fullText": "記録された数だけ出す",
               "labelPlaceText": "ラベルは上・値は下", "factAlignText": "中央", "repeatDirText": "横に並べる", "enabledText": "無効", "text": "貼る場所"}),
    );
    let b = block(a, &r.1["id"]);
    let got = json!(["kind", "repeat", "full", "labelPlace", "factAlign", "repeatDir", "enabled", "text"].map(|k| b[k].clone()));
    // エリアは子ロットごとに繰り返さない
    let ok = r.0 == 200 && got == json!(["エリア", "", "", "上下", "center", "横", false, "貼る場所"]);
    t.rec("呼び名でも受ける（種別・向き・最大表示・欄の見せ方・無効）", ok, got.to_string());
    let r = a.post(DOOR, json!({"equipment": "*", "name": "不明", "kind": "でたらめ", "full": "でたらめ", "repeat": "でたらめ"}));
    let b = block(a, &r.1["id"]);
    let got = json!(["kind", "full", "repeat"].map(|k| b[k].clone()));
    t.rec("知らない値は既定へ倒す", r.0 == 200 && got == json!(["", "", ""]), got.to_string());

    let r = a.post(DOOR, json!({"equipment": "*", "name": "残す", "content": "a=b|2", "repeat": "子ロット", "full": "最大", "cols": 3}));
    a.post(&format!("{DOOR}/update"), json!({"id": r.1["id"], "name": "残す", "note": "memo"}));
    let b = block(a, &r.1["id"]);
    let got = json!(["content", "repeat", "full", "cols", "note"].map(|k| b[k].clone()));
    t.rec("備考だけ直しても内容・繰返・最大表示・列数は残る", got == json!(["a=b|2", "子ロット", "最大", 3, "memo"]), got.to_string());
}

/// 4・5
fn refuse(t: &mut Net, a: &mut App, builtin: &Value) {
    let (update, delete) = (format!("{DOOR}/update"), format!("{DOOR}/delete"));
    let r = a.post(DOOR, json!({"equipment": "*", "name": builtin["name"]}));
    t.rec("既定の塊と同じ名前の自作は断る（400）", denied(&r, "もともと持っている"), r.1.to_string());
    let r = [a.post(DOOR, json!({"name": "  "})), a.post(&update, json!({"name": "x"})), a.post(&delete, json!({}))];
    let ok = r[0].0 == 400 && denied(&r[1], "ID") && denied(&r[2], "ID");
    t.rec("名前が空・更新と削除でIDが無いは400", ok, format!("{r:?}"));
    let r = a.post(&delete, json!({"id": builtin["id"]}));
    t.rec("既定の塊は消せない（400）", denied(&r, "消せません") && !block(a, &builtin["id"]).is_null(), r.1.to_string());
    let id = blocks(a).into_iter().find(|b| b["name"] == "塊").map_or(Value::Null, |b| b["id"].clone());
    let r = a.post(&delete, json!({"id": id}));
    t.rec("自作は消せる", r.0 == 200 && r.1["deleted"] == 1 && block(a, &id).is_null(), r.1.to_string());
}

/// 6
fn rename(t: &mut Net, a: &mut App) {
    let item = "/api/operation-item-master";
    let id = a.post(item, json!({"equipment": "*", "name": "旧名", "type": "文字"})).1["id"].clone();
    let text = "運転=settings.opData.旧名\n別=settings.opData.旧名2";
    let b = a.post(DOOR, json!({"equipment": "*", "name": "参照", "content": text})).1["id"].clone();
    let r = a.post(&format!("{item}/update"), json!({"id": id, "equipment": "*", "name": "新名", "type": "文字"}));
    let got = block(a, &b)["content"].clone();
    let ok = r.0 == 200 && r.1["renamedRefs"] == 1 && got == "運転=settings.opData.新名\n別=settings.opData.旧名2";
    t.rec("項目名を変えると、旧名を指す所だけが追従する（名前が似た別の項目は触らない）", ok, format!("{got} {}", r.1));
    // 盤で組んだ塊は、内容を並び（JSON）で持つ
    let cells = |x: &str| json!([{"label": "旧名", "path": format!("settings.opData.{x}"), "span": 2}, {"label": "別", "path": "settings.opData.新名2"}]).to_string();
    let b = a.post(DOOR, json!({"equipment": "*", "name": "盤で組んだ塊", "content": cells("新名")})).1["id"].clone();
    a.post(&format!("{item}/update"), json!({"id": id, "equipment": "*", "name": "三つ目", "type": "文字"}));
    let got = block(a, &b)["content"].clone();
    t.rec("盤で組んだ塊（内容が並び）でも、指している道だけが追従する（見出しの字は触らない）", got == cells("三つ目"), got.to_string());
    let r = a.post(&format!("{item}/update"), json!({"id": id, "equipment": "*", "name": "三つ目", "type": "文字"}));
    t.rec("名前を変えない更新では何も付け替えない", r.0 == 200 && r.1["renamedRefs"] == 0, r.1.to_string());
}
