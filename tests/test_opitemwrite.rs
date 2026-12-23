//! 操業データ項目の登録・更新・削除の書き手（§9.761）。画面と同じ口を筋書き（[`crate::script`]）どおりに押し、答えと表の行を見る:
//!
//!  1. 最初の種（自由項目・組み込みの欄・品質メモの52行）が決めたとおり
//!  2. 断り: 空の名前・読めない数・ID の無い更新と削除
//!  3. 値の整え方: 欄ごとに変な値を171通り（語彙の外・読めない数・範囲の外・前の綴り）送ったときの保存の形
//!  4. 更新は送った欄だけ書く（組み込みの印・上書き・記録の配置は残る）・名前を変えると帳票ブロックの参照も付け替える

use crate::app::App;
use crate::kit::{Net, Temp};
use crate::script;
use serde_json::json;

pub fn run(t: &mut Net) {
    let dir = Temp::new("opitemwrite");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    a.get("/api/operation-item-master"); // 表と種を用意させる
    script::play(t, &mut a, "opitemwrite");

    // 組み込みの欄（オペレータ）を利用者が直しても、画面が欄を見つける印は残る
    let c = a.master();
    let row = |sql: &str| c.query_row(sql, [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))).expect("組み込みの欄");
    let (id, _) = row("SELECT [項目ID],[項目名] FROM [操業データ項目マスタ] WHERE [組み込みキー]='operator'");
    let r = a.post("/api/operation-item-master/update", json!({"id": id, "name": "測った人", "builtin": "inspector", "role": "operator"}));
    let (_, now) = row(&format!("SELECT [項目ID],[組み込みキー]||'/'||[項目名]||'/'||[役割] FROM [操業データ項目マスタ] WHERE [項目ID]={id}"));
    t.rec("組み込みの欄は名前を変えても印が残る（送っても付け替わらない・同じ役割は書かない）", r.0 == 200 && now == "operator/測った人/", now);
}
