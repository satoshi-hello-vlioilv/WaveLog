//! スケジュール列表示・内容表示の2表の書き手（§9.769）。
//!
//! 画面と同じ口を筋書き（`steps/schedisplay.json`・[`crate::script`]）どおりに押し、答えも表の中身も変わらないことを見る:
//!  1. 断り（設備名が空・一覧が並びでない）・同じ設備（全角・小文字）の入れ直し・空の名前を飛ばす・空の一覧で未設定へ戻る
//!  2. 別の設備の行は触らない・内容表示の表も同じ
//!  3. 読む口が、書いた順で返す

use crate::app::App;
use crate::kit::{Net, Temp};
use crate::script;
use serde_json::json;

pub fn run(t: &mut Net) {
    let dir = Temp::new("schedisplay");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    script::play(t, &mut a, "schedisplay");
    for (what, door, key, list) in
        [("列表示", "column", "columns", json!(["q", "r"])), ("内容表示", "content", "items", json!(["ロット番号", "材質"]))]
    {
        let path = format!("/api/schedule-{door}-master");
        let (code, _) = a.post(&path, json!({"equipment": "ＳＬ１", key: list}));
        let j = a.get(&format!("{path}?equipment=SL1"));
        t.rec(&format!("読む: {what}を書いた順で返す（設備名の全角・半角は同じ）"), code == 200 && j[key] == list, j[key].to_string());
    }
}
