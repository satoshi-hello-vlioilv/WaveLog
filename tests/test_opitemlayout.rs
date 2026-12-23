//! 操業データ項目の並び・群・記録の配置の書き手（§9.762）。画面と同じ口を筋書き（[`crate::script`]）どおりに押す:
//!
//!  1. 並び: 共通の席の入れ替え・読めない ID は飛ばす・配列でなければ断る
//!  2. 設備を選んだ書込は上書き（`設備別JSON`）へ。共通と同じ値は残さず、2度押しても増えない
//!  3. 記録の配置・群（幅・畳む・開く条件・ダミー）。渡さない物は今の値のまま・無い群は断る

use crate::app::App;
use crate::kit::{Net, Temp};
use crate::script;

pub fn run(t: &mut Net) {
    let dir = Temp::new("opitemlayout");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    a.get("/api/operation-item-master"); // 表と種を用意させる
    script::play(t, &mut a, "opitemlayout");
}
