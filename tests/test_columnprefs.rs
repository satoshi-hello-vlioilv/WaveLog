//! 列プリセット3口・表示ルール2口の書き手（§9.768）。
//!
//! 画面と同じ口を筋書き（`steps/columnprefs.json`・[`crate::script`]）どおりに押し、答えも表の中身も変わらないことを見る:
//!  1. 列プリセット: 断り・新規・上書き・名前だけ付け替え・内容の整え方（知らない鍵は捨て・幅は丸める）・消す
//!  2. 表示ルール: 断り・全置換・条件（かっこ・式）と色の整え方・消すとき、使っている列を返す
//!  3. 書いた物を、読む口が返す

use crate::app::App;
use crate::kit::{Net, Temp};
use crate::script;
use serde_json::json;

pub fn run(t: &mut Net) {
    let dir = Temp::new("columnprefs");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    // 「使っている列」を置く表（列の見せ方）は、最初に書いたときにできる
    a.post("/api/column-layout-master", json!({"target": "list:pre", "order": ["p"], "user_id": "pre"}));
    script::play(t, &mut a, "columnprefs");
    let j = a.get("/api/column-preset-master?target=list:cp:b");
    let mut names: Vec<&str> = j["items"].as_array().into_iter().flatten().filter_map(|x| x["name"].as_str()).collect();
    names.sort();
    t.rec("読む: 書いた列プリセットが一覧に出る", names == ["cpA2", "cpB"], format!("{names:?}"));
    let j = a.get("/api/display-rule-master");
    let long: String = format!("cp{}", "L".repeat(58));
    let ok = j["rules"].get("cpR0").is_none() && j["rules"].get(&long).is_some() && j["options"][&long] == json!({"self": "raw"});
    t.rec("読む: 書いた表示ルールが出る（見る列の値つき・0行の物は出ない）", ok, j["options"].to_string());
}
