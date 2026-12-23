//! ソートプリセット3口・一覧表示設定の保存の書き手（§9.766）。
//!
//! 画面と同じ口を筋書き（`steps/listprefs.json`・[`crate::script`]）どおりに押し、答えも表の中身も変わらないことを見る:
//!  1. ソートの登録・使用回数・削除: 断り・新規・同じ名前（表記ゆれ）は更新に倒れる・並びの整え方・モード違い
//!  2. 行間の保存: 断り・丸め・新規と更新（一意）・読めない値は既定・`inf`は500
//!  3. 書いた物を、読む口が返す

use crate::app::App;
use crate::kit::{Net, Temp};
use crate::script;
use serde_json::json;

pub fn run(t: &mut Net) {
    let dir = Temp::new("listprefs");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    script::play(t, &mut a, "listprefs");
    let j = a.get("/api/sort-presets");
    let back = j["items"].as_array().into_iter().flatten().any(|x| x["name"] == "lp並び" && x["sorts"] == json!([{"column": "z", "dir": "asc"}]));
    t.rec("読む: 書いた並びが一覧に出る（無効にした行は出ない／戻した行は出る）", back, j["items"].to_string());
    let j = a.get("/api/list-view-master?target=lpview");
    t.rec("読む: 行間が返る", j["rowGap"] == 4, j["rowGap"].to_string());
}
