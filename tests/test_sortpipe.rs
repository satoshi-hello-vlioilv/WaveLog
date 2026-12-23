//! 列ごとの並べ替え（§9.187）のサーバーの側。
//!
//! 見出しのクリックはふだん SQL の ORDER BY で足りる。足りないのは「種類が混ざる列の並び」と「変換後の文字で並べる」の2つで、そこだけを
//! サーバーで並べてからページを切り出す。ここで固定するのは、崩れると**並びが黙って別物になる**次の点。
//!
//!  1. 塊（空欄／数値／日付／文字列）の判定。**8桁の数字を日付として読まないこと**
//!     ——製造番号が日付の塊へ移ると、数値の列の並びが理由なく変わる。
//!  2. 塊の順は利用者の指定どおり。向き（昇順／降順）は**塊の中の値だけ**を反転する（空欄の行き先が向きで変わらない）。
//!  3. 変換後の文字は**画面と同じ順序**で作る（読み替え→書式→整形できなければ生の値）。
//!     ここが違うと「画面の並びと違う並びで並ぶ」ことになる。
//!  4. 指定が無ければ決まりなし＝今までどおり SQL の並び（既定の挙動を変えない）。
//!
//! 判定は画面の側（`static/js/core/base.js` の `WL.sortSpec`・`WL.cellFormat`）にもあるので、**同じ例**（`tests/fixtures/sort_cases.json`）で
//! 両方を確かめる。画面の側は `tests/test_colsort.js`。**片方だけ直さないこと。**

use crate::kit::{read, Net};
use serde_json::{json, Map, Value};
use wavelog_core::sort_order::{classify, display_text, normalize_spec, order_rows, spec_json};

fn spec(v: &Value) -> Value {
    normalize_spec(v).map_or(Value::Null, |s| s.to_value())
}

/// 1列の値の並びを、決まり1つで並べ替える。
fn ordered(values: &Value, dir: &str, rule: &Value) -> Value {
    let keys = [json!({"dir": dir, "spec": spec(rule)})];
    json!(order_rows(values.as_array().expect("値の並び"), &keys, &|v, _| v.clone()))
}

fn row(v: &Value) -> Map<String, Value> {
    Map::from_iter([("v".to_string(), v.clone())])
}

pub fn run(t: &mut Net) {
    let cases: Value = serde_json::from_str(&read("tests/fixtures/sort_cases.json")).expect("例の表");
    let list = |k: &str| cases[k].as_array().filter(|a| !a.is_empty()).unwrap_or_else(|| panic!("例の {k} がありません")).clone();

    // 1. 塊の判定
    let wrong: Vec<String> =
        list("classify").iter().filter(|c| c["kind"] != classify(&c["v"])).map(|c| format!("{}→{}（期待 {}）", c["v"], classify(&c["v"]), c["kind"])).collect();
    t.none("塊の判定が例のとおり", &wrong, 10);

    // 2. 並び
    for (i, c) in list("order").iter().enumerate() {
        let got = ordered(&c["values"], c["dir"].as_str().unwrap_or(""), &c["spec"]);
        let why = c["why"].as_str().map_or(i.to_string(), str::to_string);
        t.rec(&format!("並びが例のとおり（{why}）"), got == c["expect"], format!("{got}（期待 {}）", c["expect"]));
    }

    // 3. 変換後の文字
    let mut wrong = Vec::new();
    for c in list("display") {
        let rules = c["rule"].as_array().cloned().unwrap_or_default();
        let got = display_text(&c["raw"], &c["fmt"], &rules, &row(&c["raw"]), "v");
        if c["expect"] != json!(got) {
            wrong.push(format!("{}→{got:?}（期待 {}）", c["raw"], c["expect"]));
        }
    }
    t.none("変換後の文字が例のとおり", &wrong, 10);

    // 4. 指定なしは決まりなし（＝今までどおり SQL で並べる）
    let nothing = [Value::Null, json!({}), json!({"on": "raw", "natural": false, "buckets": []}), json!("こわれたJSON")];
    let made: Vec<String> = nothing.iter().filter(|v| normalize_spec(v).is_some()).map(Value::to_string).collect();
    t.none("指定なしは「決まりなし」", &made, 4);

    // 5. 書き漏らした塊は落とさず末尾へ（行が消えたように見えないこと）
    let s = spec(&json!({"buckets": ["text"]}));
    t.rec("書き漏らした塊は末尾へ回る", s["buckets"] == json!(["text", "empty", "num", "date"]), s.to_string());

    // 6. 保存する形へ往復できる
    let saved = spec_json(&json!({"buckets": ["empty", "num"], "on": "display", "natural": true}));
    let back = spec(&json!(saved));
    let want = json!({"buckets": ["empty", "num", "date", "text"], "on": "display", "natural": true});
    t.rec("マスタへ入れる形と往復できる", back == want, format!("{saved} → {back}"));
    t.rec("指定なしは空文字で入れる（行を汚さない）", spec_json(&json!({})).is_empty() && spec_json(&Value::Null).is_empty(), "");

    // 7. 日付は区切りの揺れをまたいで年月日の順になる
    let got = ordered(&json!(["2026/12/01", "2026-2-3 09:00", "2026.7.4"]), "asc", &json!({"buckets": ["date"]}));
    t.rec("日付は区切りが揺れても年月日の順", got == json!(["2026-2-3 09:00", "2026.7.4", "2026/12/01"]), got.to_string());

    // 8. 壊れた正規表現の読み替えは「当たらない」で済ませる（並びが壊れない）
    let broken = json!({"op": "regex", "left": {"kind": "self"}, "right": {"kind": "value", "value": "[("}});
    let got = display_text(&json!("abc"), &Value::Null, &[json!({"conditions": [broken], "text": "ヒット"})], &row(&json!("abc")), "v");
    t.rec("壊れた正規表現は当たらないで済む", got == "abc", &got);
}
