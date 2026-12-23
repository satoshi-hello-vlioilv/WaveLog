//! 行表示マスタ（予定の行の配色・アイコン・題名の見せ方）の書き手（§9.198・§9.295・§9.748）。
//!
//! 画面と同じ口で固定すること:
//!  1. 登録・同じ区分キーは更新に倒れる・送らない項目は今の値のまま・空で送れば既定・外れた値も既定
//!  2. 断り: 区分キーが空・色キーの形（`class` へ入るため・§9.629）・ID
//!  3. 消せば既定へ戻り、また作れる
//!  4. 画面へ渡す選択肢は、どれもそのまま保存できる（語彙は1つ）

use crate::app::App;
use crate::kit::{Net, Temp};
use serde_json::{json, Value};

const DOOR: &str = "/api/schedule/row-style-master";
const KEY: &str = "cat:見本の区分";

fn row(a: &mut App) -> Value {
    a.get(DOOR)["items"].as_array().into_iter().flatten().find(|x| x["key"] == KEY).cloned().unwrap_or(Value::Null)
}

/// 400 で、理由にその言葉がある。
fn denied(r: &(i64, Value), word: &str) -> bool {
    r.0 == 400 && r.1["error"].as_str().is_some_and(|e| e.contains(word))
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("rowstyle");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    let (update, delete) = (format!("{DOOR}/update"), format!("{DOOR}/delete"));

    let r = a.post(DOOR, json!({"key": KEY, "colorKey": "red", "icon": "bolt", "titleLook": "バッジ"}));
    let id = r.1["id"].clone();
    t.rec("登録できる（作った印つき）", r.0 == 200 && r.1["created"] == true && id.is_i64(), r.1.to_string());
    let v = row(&mut a);
    t.rec("読むと入っている", v["colorKey"] == "red" && v["titleLook"] == "バッジ" && v["icon"] == "bolt", v.to_string());
    let r = a.post(DOOR, json!({"key": KEY, "colorKey": "blue"}));
    t.rec("同じ区分キーの登録は更新に倒れる", r.0 == 200 && r.1["created"] == false && r.1["id"] == id, r.1.to_string());
    let v = row(&mut a);
    t.rec("送らなかった題名の項目は今の値を残す", v["colorKey"] == "blue" && v["titleLook"] == "バッジ", v.to_string());
    let r = a.post(&update, json!({"id": id, "key": KEY, "colorKey": "blue", "titleLook": "", "titleTime": "なし"}));
    let v = row(&mut a);
    t.rec("空で送れば既定へ・ほかの項目は別々に効く", r.0 == 200 && v["titleLook"] == "" && v["titleTime"] == "なし", v.to_string());
    a.post(&update, json!({"id": id, "key": KEY, "titleTime": "へんな値"}));
    let v = row(&mut a);
    t.rec("外れた値は既定へ", v["titleTime"] == "", v["titleTime"].to_string());

    for (what, path, body, word) in [
        ("区分キーが空なら断る", DOOR, json!({"key": ""}), "区分"),
        ("色キーの形が外れれば断る（頭の大文字）", DOOR, json!({"key": "cat:x", "colorKey": "Red"}), "色"),
        ("色キーの形が外れれば断る（中の大文字・記号）", DOOR, json!({"key": "cat:x", "colorKey": "rEd"}), "色"),
        ("更新はIDが要る", &update, json!({"key": KEY}), "ID"),
        ("無いIDの更新は断る", &update, json!({"id": 99999999, "key": "cat:none"}), "見つかりません"),
        ("削除はIDが要る", &delete, json!({}), "ID"),
        ("無いIDの削除は断る", &delete, json!({"id": 99999999}), "見つかりません"),
    ] {
        let r = a.post(path, body);
        t.rec(what, denied(&r, word), r.1.to_string());
    }

    let r = a.post(&delete, json!({"id": id}));
    t.rec("既定へ戻す（行ごと消す）", r.0 == 200 && r.1["deleted"] == 1 && row(&mut a).is_null(), r.1.to_string());
    let r = a.post(DOOR, json!({"key": KEY}));
    let id = r.1["id"].clone();
    t.rec("消した区分はまた作れる", r.0 == 200 && r.1["created"] == true, r.1.to_string());

    let j = a.get(DOOR);
    let mut bad = Vec::new();
    for (field, list) in [("titleLook", "titleLooks"), ("titlePlace", "titlePlaces"), ("titleAlign", "titleAligns"), ("titleTime", "titleTimes")] {
        let words = j[list].as_array().cloned().unwrap_or_default();
        if words.len() < 2 || words[0]["key"] != "" || words.iter().any(|w| w["label"].as_str().is_none_or(str::is_empty)) {
            bad.push(format!("{list}の形: {words:?}"));
        }
        for w in &words {
            a.post(&update, json!({"id": id, "key": KEY, field: w["key"]}));
            let now = row(&mut a)[field].clone();
            if now != w["key"] {
                bad.push(format!("{field}={} が {now}", w["key"]));
            }
        }
    }
    t.none("題名の選択肢は先頭が既定・呼び名を持ち、どれもそのまま保存できる", &bad, 4);
}
