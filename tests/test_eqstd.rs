//! 設備ごとの「1ロットあたり標準時間」（§9.114）。
//!
//! 見積は実績から作る換算係数モデル（`load_factor.rs`）が出す。だが**実績が1件も無い立ち上げ時**はモデルが組めず、全設備一律の暫定
//! 既定値（120分）になっていた。そこで設備マスタへ標準時間（分）を持たせ、**実績が無いときだけ**使う（実績を上書きしない）。
//! 固定するのは5つ: ①保存できる（登録・編集・空欄に戻す）②空欄・0・負・文字は「未設定」で0分ではない ③実績が無いときの見積が
//! その値になる ④未設定なら今までどおりの暫定既定値 ⑤その設備の実績のモデルが在れば、そちらが優先される。

use crate::app::App;
use crate::kit::{Net, Temp};
use serde_json::{json, Value};
use wavelog_core::plan_estimate::Kit;

const NAME: &str = "標準時間テスト設備";

fn found(app: &mut App) -> Value {
    let list = app.get("/api/equipment-master");
    list["items"].as_array().into_iter().flatten().find(|x| x["name"] == NAME).cloned().unwrap_or(Value::Null)
}

/// 標準時間を入れて保存し、一覧に返った値。
fn saved(app: &mut App, value: Value) -> Value {
    let id = found(app)["id"].clone();
    let (code, j) = app.post("/api/equipment-master/update", json!({"id": id, "name": NAME, "standardMinutes": value}));
    if code == 200 { found(app)["standardMinutes"].clone() } else { j }
}

/// 実績のモデル（`equipment`＝その設備だけ・`pooled`＝全設備まとめ）。
fn model(basis: &str, minutes: f64) -> Value {
    json!({"T0": minutes, "factors": {}, "counts": {}, "boundaries": {}, "sigmaLog": 0.0, "basis": basis, "n": 25, "equipment": NAME})
}

/// 保存したマスタから引いた見積（分, 出どころ）。
fn estimate(app: &App, name: &str, model: Option<Value>) -> (f64, String) {
    let row = json!({"kind": "作業", "title": "L0001", "estimateMinutes": null, "detail": {}});
    let e = Kit::new(&app.master(), &json!(name), model.as_ref()).resolve(&row).expect("見積");
    (e["minutes"].as_f64().unwrap_or(-1.0), e["source"].as_str().unwrap_or("").into())
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("eqstd");
    let mut app = App::new(dir.at("pc"), &[]);
    app.mode("edit");

    let (code, j) = app.post("/api/equipment-master", json!({"name": NAME, "standardMinutes": 45}));
    t.rec("標準時間を付けて設備を登録できる", code == 200 && j["ok"] == true, j.to_string());
    let got = found(&mut app)["standardMinutes"].clone();
    t.rec("登録した標準時間が一覧に返る", got == 45.0, got.to_string());
    let got = saved(&mut app, json!(75));
    t.rec("編集で標準時間を変えられる", got == 75.0, got.to_string());
    let got = saved(&mut app, json!(""));
    t.rec("空欄に戻すと未設定になる（0分にならない）", got == "", got.to_string());

    let mut bad = Vec::new();
    for (v, want) in [
        (json!("0"), json!("")),
        (json!("-5"), json!("")),
        (json!("あ"), json!("")),
        (json!("30"), json!(30.0)),
        (json!("45.5"), json!(45.5)),
        (json!(90), json!(90.0)),
    ] {
        saved(&mut app, json!(12)); // 前の値が残っていても「そのまま」と読み違えないように
        let got = saved(&mut app, v.clone());
        if got != want {
            bad.push(format!("{v}→{got}（期待 {want}）"));
        }
    }
    t.none("0・負・文字は未設定として扱う（数はそのまま）", &bad, 6);
    let got = saved(&mut app, json!("99999"));
    t.rec("現実的でない大きさは上限（1440分）で止める", got.as_f64() == Some(1440.0), got.to_string());

    let is = |t: &mut Net, name: &str, got: (f64, String), want: (f64, &str)| {
        t.rec(name, (got.0, got.1.as_str()) == want, format!("{got:?}（期待 {want:?}）"));
    };
    saved(&mut app, json!(33));
    is(t, "実績が無ければ設備の標準時間を使う", estimate(&app, NAME, None), (33.0, "equipment-standard"));
    // 上書きすると、実績が集まっても精度が上がらない
    let own = estimate(&app, NAME, Some(model("equipment", 200.0)));
    is(t, "その設備自身の実績モデルは標準時間より優先される", own, (200.0, "model"));
    // まとめた値は設備ごとの差をならした物。逆にすると、他設備の実績がある現場ではこの設定が一度も効かない
    let pooled = estimate(&app, NAME, Some(model("pooled", 500.0)));
    is(t, "全設備をまとめたモデルより設備の標準時間が優先される", pooled, (33.0, "equipment-standard"));
    is(t, "知らない設備名でも暫定既定値で済む", estimate(&app, "存在しない設備XYZ", None), (120.0, "default"));
    is(t, "空の設備名でも暫定既定値で済む", estimate(&app, "", None), (120.0, "default"));
    saved(&mut app, json!(""));
    is(t, "標準時間が未設定なら暫定既定値のまま", estimate(&app, NAME, None), (120.0, "default"));
    let pooled = estimate(&app, NAME, Some(model("pooled", 500.0)));
    is(t, "標準時間が未設定ならまとめたモデルをそのまま使う", pooled, (500.0, "model"));
}
