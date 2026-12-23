//! 列の見せ方の保存は「送った項目だけ書く」（§9.212・§9.234）。
//!
//! 前は常に全部を置き換えていたので、呼ぶ側が1項目でも渡し忘れると、その設定だけが黙って消えた（見出しを1回動かしただけで計算式の列が
//! 全部消えた・§9.113）。呼ぶ側は十数か所に散っているので、口の側で守る。**空と省略は別のこと**——`hidden: []` は「隠す列は無い」、
//! `hidden` が無いのは「触っていない」。

use crate::app::App;
use crate::kit::{Net, Temp};
use serde_json::{json, Value};

const PATH: &str = "/api/column-layout-master";
const TARGET: &str = "list:COLSAVE";
/// 設定の鍵の全部（並びを含む）。
const KEYS: [&str; 10] = ["order", "widths", "hidden", "names", "formats", "rules", "formulas", "locks", "sorts", "aligns"];

pub fn run(t: &mut Net) {
    let dir = Temp::new("colsave");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    let full = json!({
        "order": ["A", "B", "C"], "widths": {"A": 120, "B": 80}, "hidden": ["C"], "names": {"A": "エー"},
        "formats": {"B": {"kind": "number", "decimals": 1}}, "rules": {"A": "ルール1"}, "formulas": {"C": "[A]+[B]"}, "locks": ["A"],
        "sorts": {"B": {"buckets": ["empty", "text", "num", "date"], "on": "raw", "natural": true}},
        "aligns": {"A": {"data": "right", "head": "follow"}, "B": {"data": "", "head": "left"}}
    });
    let base = save(&mut a, full.clone());
    let kept = KEYS.iter().filter(|k| **k != "formats").all(|k| base[*k] == full[*k]) && base["formats"]["B"]["decimals"] == 1;
    t.rec("前提: 全部の設定を保存して読み返せる", kept, base.to_string());

    // 1つだけ送る（ほかは全部そのまま）
    let mut now = base.clone();
    let one = |what: &str, t: &mut Net, a: &mut App, now: &mut Value, key: &str, value: Value| {
        let got = save(a, json!({key: value.clone()}));
        let changed: Vec<&str> = KEYS.into_iter().filter(|k| got[*k] != now[*k]).collect();
        t.rec(&format!("{what}だけ送ると、{what}だけが変わる"), changed == [key] && got[key] == value, format!("{changed:?} {}", got[key]));
        *now = got;
    };
    one("幅", t, &mut a, &mut now, "widths", json!({"A": 200, "B": 80}));
    one("並び", t, &mut a, &mut now, "order", json!(["C", "B", "A"]));
    one("揃え", t, &mut a, &mut now, "aligns", json!({"B": {"data": "center", "head": ""}}));
    one("幅の固定", t, &mut a, &mut now, "locks", json!(["B"]));
    one("空の計算式", t, &mut a, &mut now, "formulas", json!({}));
    let got = save(&mut a, json!({"aligns": {"B": {"data": "ななめ", "head": "うえ"}}}));
    t.rec("知らない揃えは持たない（既定へ倒す）", got["aligns"] == json!({}), got["aligns"].to_string());

    // 式が空の計算列と、計算列ではない列は別（§9.234）
    let got = save(&mut a, json!({"order": ["A", "R"], "formulas": {"R": ""}, "rules": {"R": "なにかのルール"}}));
    t.rec("式が空の列も計算列のまま残る（読み替えだけの列）", got["formulas"] == json!({"R": ""}) && got["rules"]["R"] == "なにかのルール", got["formulas"].to_string());
    let got = save(&mut a, json!({"formulas": {}}));
    t.rec("空の辞書を送れば、式は全部消える", got["formulas"] == json!({}), got["formulas"].to_string());

    // 全部送る・まっさらに戻す
    let mut empty: Value = KEYS.iter().map(|k| (k.to_string(), if full[*k].is_array() { json!([]) } else { json!({}) })).collect();
    let mut small = empty.clone();
    (small["order"], small["widths"]) = (json!(["A"]), json!({"A": 60}));
    let got = save(&mut a, small.clone());
    t.rec("全部送れば全部入れ替わる（設定パネルの保存）", KEYS.iter().all(|k| got[*k] == small[*k]), got.to_string());
    save(&mut a, full.clone());
    let got = save(&mut a, json!({"order": [], "widths": {}}));
    t.rec("空の並びと幅だけでは、送っていない設定は残る", got["formulas"] == full["formulas"] && got["sorts"] == full["sorts"], got.to_string());
    save(&mut a, full);
    empty["clear"] = json!(true);
    let got = save(&mut a, empty.clone());
    t.rec("clear を付ければ全部消える（消し残さない）", KEYS.iter().all(|k| got[*k] == empty[*k]), got.to_string());
}

/// 保存して、読み返す。
fn save(a: &mut App, mut body: Value) -> Value {
    body["target"] = json!(TARGET);
    let (code, j) = a.post(PATH, body);
    assert!(code == 200, "列の見せ方の保存: {j}");
    a.get(&format!("{PATH}?target={TARGET}"))
}
