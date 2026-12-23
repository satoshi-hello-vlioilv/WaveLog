//! 選択履歴マスタ（使用回数）の書き手（§9.771）。
//!
//! 画面と同じ口を筋書き（`steps/choiceusage.json`・[`crate::script`]）どおりに押し、答えも表の中身も変わらないことを見る:
//!  1. 断り（設備名が空・picks が辞書でない）
//!  2. 数える（新しい値は1・同じ値をもう一度で2・`-` と空は数えない・数の値も字として）
//!  3. 設備名の全角/半角・大文字小文字のゆれは同じ設備、別の設備は別の行
//!  4. 数えたあと、読む側（測定の文脈 `choice_usage`）にも出る

use crate::app::App;
use crate::kit::{Net, Temp};
use crate::script;

pub fn run(t: &mut Net) {
    let dir = Temp::new("choiceusage");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    script::play(t, &mut a, "choiceusage");
    let j = a.get("/api/measurement/context?equipment=cuＡＢｃ");
    let n = &j["choice_usage"]["operator"]["山田"];
    t.rec("読む側（測定の文脈）にも出る", *n == 4, n.to_string());
}
