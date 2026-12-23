//! 刃組基準値・刃選択・保持方式の3表の書き手（§9.757）。画面と同じ口を筋書き（[`crate::script`]）どおりに押す:
//!
//!  1. 基準値: 1設備1行（綴り違いも同じ設備）・渡さない鍵は今の値のまま・空欄は未設定・消すと行が無くなる
//!  2. 刃選択: 表ごとに丸ごと置き換え・既定の行は最後に1つ・条件と答えの整え方・未登録へ戻す（旧い行も消える）
//!  3. 保持方式: 同じ作り。「すべての設備」も受ける
//!
//! 読み返した答えは `test_bladeset`、読む側の全部は試験表 `bladeset_read` が見る。

use crate::app::App;
use crate::kit::{Net, Temp};
use crate::script;

pub fn run(t: &mut Net) {
    let dir = Temp::new("bladerules");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    script::play(t, &mut a, "bladerules");
}
