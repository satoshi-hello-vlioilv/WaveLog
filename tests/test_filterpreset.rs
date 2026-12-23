//! 保存したフィルタ7口・その人の印の書き手（§9.767）。
//!
//! 画面と同じ口を筋書き（`steps/filterpreset.json`・[`crate::script`]）どおりに押し、答えも表の中身も変わらないことを見る:
//!  1. 登録・更新: 断り・同じ名前（表記ゆれ）は更新に倒れる・他人の物は403・消した行へ同じ名前で登録すると戻る
//!  2. 持ち主（みんなの物／自分の物）・使用回数・印（既定・鍵）の1件とまとめて
//!  3. 前の版の組み合わせ・消し方（みんなの物は誰でも・他人の物は消せない）
//!  4. 書いた物を、読む口が条件へ展開して返す

use crate::app::App;
use crate::kit::{Net, Temp};
use crate::script;

pub fn run(t: &mut Net) {
    let dir = Temp::new("filterpreset");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    script::play(t, &mut a, "filterpreset");
    let j = a.get("/api/filter-presets?user_id=fpme&db=D&table=T");
    let names: Vec<&str> = j["items"].as_array().into_iter().flatten().filter_map(|x| x["name"].as_str()).collect();
    let ok = names.contains(&"fpA2") && names.contains(&"fpC3");
    t.rec("読む: 書いた保存したフィルタが一覧に出る（組み合わせも）", ok, format!("{names:?}"));
}
