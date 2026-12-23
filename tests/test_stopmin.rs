//! 設備停止時間マスタ（分の選択肢）の書き手と、スライダーの範囲（§9.389・§9.749）。
//!
//! 時間を停止内容から切り離して、自由に登録した分だけから選ばせる表。画面と同じ口で固定すること:
//!  1. 書くまでは種を返す（IDは無い・分の小さい順）。スライダーの両端は**選択肢そのもの**
//!  2. 登録・0.05分未満の差は同じ時間・0以下と数でない値は断る
//!  3. 直す・消す・入れ直すと元の行が戻る・無いIDと在る分へは断る

use crate::app::App;
use crate::kit::{Net, Temp};
use serde_json::{json, Value};

const DOOR: &str = "/api/schedule/stop-minutes-master";

fn minutes(a: &mut App) -> Vec<f64> {
    a.get(DOOR)["items"].as_array().into_iter().flatten().filter_map(|x| x["minutes"].as_f64()).collect()
}

/// 400 で、理由にその言葉がある。
fn denied(r: &(i64, Value), word: &str) -> bool {
    r.0 == 400 && r.1["error"].as_str().is_some_and(|e| e.contains(word))
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("stopmin");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    let j = a.get(DOOR);
    let seeds = minutes(&mut a);
    let ok = seeds.contains(&30.0) && seeds.is_sorted() && j["items"].as_array().is_some_and(|v| v.iter().all(|x| x["id"].is_null()));
    t.rec("書くまでは種を返す（IDは無い・分の小さい順）", ok, format!("{seeds:?}"));

    // 種と重ならない分（0.1刻み）
    let r = a.post(DOOR, json!({"minutes": 7.3}));
    let id = r.1["id"].clone();
    t.rec("登録できる（作った印つき）", r.0 == 200 && r.1["created"] == true && id.is_i64(), r.1.to_string());
    let all = minutes(&mut a);
    let ok = all.contains(&7.3) && all.is_sorted() && seeds.iter().all(|m| all.contains(m));
    t.rec("一覧に入り、分の小さい順（種も残る）", ok, format!("{all:?}"));
    a.post(DOOR, json!({"minutes": 0.5}));
    a.post(DOOR, json!({"minutes": 999.5}));
    let s = a.get(DOOR)["slider"].clone();
    t.rec("スライダーの両端は選択肢そのもの（足せば広がる）", s["min"] == 0.5 && s["max"] == 999.5 && s["step"].as_f64().is_some(), s.to_string());
    let r = a.post(DOOR, json!({"minutes": 7.32}));
    t.rec("0.05分未満の差は同じ時間（増えない）", r.0 == 200 && r.1["created"] == false && r.1["id"] == id, r.1.to_string());
    for (v, word) in [(json!(0), "0より大きい"), (json!(-3), "0より大きい"), (json!("あ"), "数値"), (Value::Null, "数値")] {
        let r = a.post(DOOR, json!({"minutes": v}));
        t.rec(&format!("断る: {v}"), denied(&r, word), r.1.to_string());
    }

    let update = format!("{DOOR}/update");
    for (what, body, word) in [
        ("更新はIDが要る", json!({"minutes": 8}), "ID"),
        ("無いIDの更新は断る", json!({"id": 99999999, "minutes": 8.1}), "見つかりません"),
        ("在る分へ直すのは断る", json!({"id": id, "minutes": 30}), "既に"),
    ] {
        let r = a.post(&update, body);
        t.rec(what, denied(&r, word), r.1.to_string());
    }
    let r = a.post(&update, json!({"id": id, "minutes": 7.4}));
    let all = minutes(&mut a);
    t.rec("自分の行を直せる", r.0 == 200 && all.contains(&7.4) && !all.contains(&7.3), r.1.to_string());

    let delete = format!("{DOOR}/delete");
    let r = [a.post(&delete, json!({})), a.post(&delete, json!({"id": 99999999}))];
    t.rec("削除はIDが要る・無いIDは断る", r[0].0 == 400 && denied(&r[1], "見つかりません"), format!("{r:?}"));
    let r = a.post(&delete, json!({"id": id}));
    t.rec("消せる", r.0 == 200 && !minutes(&mut a).contains(&7.4), r.1.to_string());
    let r = a.post(DOOR, json!({"minutes": 7.4}));
    t.rec("同じ分を入れ直すと元の行が戻る", r.0 == 200 && r.1["id"] == id && minutes(&mut a).contains(&7.4), r.1.to_string());
}
