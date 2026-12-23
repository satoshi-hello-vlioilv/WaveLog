//! 列レイアウトマスタ・個人設定マスタの書き手（§9.770）。
//!
//! 画面と同じ口を筋書き（`steps/columnlayout.json`・[`crate::script`]）どおりに押し、答えも表の中身も変わらないことを見る:
//!  1. 保存: 断り（対象・並び・幅・非表示・幅固定の型）・全項目・送った項目だけ書く（残りは今の値のまま）・`clear`・並びに載らない列
//!  2. 個人設定: 切り替え（共通を写す・個人の行は共通と別・共通へ戻しても残す）・scope の値の断り
//!
//! 個人と共通の約束は `test_colscope`、古い表の移行は Rust の単体の試験が見る。

use crate::app::App;
use crate::kit::{Net, Temp};
use crate::script;

pub fn run(t: &mut Net) {
    let dir = Temp::new("columnlayout");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    script::play(t, &mut a, "columnlayout");
}
