//! 帳票ブロックの `[内容]` を「セル」として読む（§9.274・§9.277・§9.282・§9.285・§9.783）。
//!
//! 画面の盤（`fbParse`/`fbText`）と同じ例（`tests/fixtures/report_cells.json`）で確かめる——読み方が2通りあると、盤で組んだ形と紙が食い違う。
//! 固定すること: 前からの行の形も JSON の形も読める／壊れた JSON・知らない綴りは倒して読む（塊が丸ごと開けなくならない）／語彙（種別・寄せ・
//! 書式）はサーバーが答え、画面へ写さない／統計の候補は軸を「名前→値」で名乗り、置き場は持たない／既定の塊と同じ名前の行は作らせない／
//! 品質等級と母材の欄の呼び名は画面とそろっている（ずれると、選んでも必ず空欄になる）。
//!
//! 書く形（いつ JSON へ切り替えるか）は画面が持ち、`test_rbcells.js` が見る。

use crate::app::App;
use crate::kit::{read, rx, Net, Temp};
use serde_json::{json, Value};
use std::collections::BTreeSet;

const BLOCKS: &str = "/api/report-block-master";
const KEYS: [&str; 10] = ["label", "path", "kind", "span", "rows", "showLabel", "stack", "align", "format", "lot"];

pub fn run(t: &mut Net) {
    let dir = Temp::new("rbcells");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    let doc = a.get(BLOCKS);
    parse(t, &mut a);
    odd(t, &mut a, &doc);
    words(t, &doc);
    axes(t, &doc);
    names(t, &mut a, &doc);
    same_words(t, &doc);
}

fn list<'a>(v: &'a Value, key: &str) -> Vec<&'a str> {
    v.as_array().into_iter().flatten().filter_map(|x| x[key].as_str()).collect()
}

/// `[内容]` の字を塊として保存し、読み出したセルの並びを返す。
fn cells(a: &mut App, text: &str) -> Value {
    let (code, j) = a.post(BLOCKS, json!({"equipment": "*", "name": "網の塊", "content": text}));
    assert!(code == 200, "塊の保存: {j}");
    let got = a.get(BLOCKS)["items"].as_array().into_iter().flatten().find(|x| x["id"] == j["id"]).map(|x| x["fields"].clone());
    a.post(&format!("{BLOCKS}/delete"), json!({"id": j["id"]}));
    got.expect("保存した塊")
}

/// 画面と同じ例のとおりに読む。
fn parse(t: &mut Net, a: &mut App) {
    let cases: Value = serde_json::from_str(&read("tests/fixtures/report_cells.json")).expect("例");
    let cases = cases["parse"].as_array().cloned().unwrap_or_default();
    let shape = |v: &Value| -> Vec<Value> { v.as_array().into_iter().flatten().map(|c| KEYS.map(|k| c[k].clone()).into_iter().collect()).collect() };
    let bad: Vec<String> = cases
        .iter()
        .filter_map(|c| {
            let got = cells(a, c["text"].as_str().unwrap_or(""));
            (shape(&got) != shape(&c["cells"])).then(|| format!("{}: {got}", c["why"]))
        })
        .collect();
    t.rec("前提: 例を読めている", cases.len() >= 5, cases.len().to_string());
    t.none("画面と同じ例のとおりに読む", &bad, 2);
}

/// 壊れた物・知らない物を倒して読む。
fn odd(t: &mut Net, a: &mut App, doc: &Value) {
    let c = cells(a, "|1\nA=basic.lotNo");
    t.rec("空きのマスは `blank` を名乗る（画面と紙がこれを見る）", c[0]["blank"] == true && c[1]["blank"] == false, c.to_string());
    let c = cells(a, "[こわれている");
    t.rec("壊れた JSON は行の形として読む（黙って空にしない）", c.as_array().is_some_and(|x| x.len() == 1), c.to_string());
    let one = |format: Value, align: &str| json!({"label": "x", "path": "basic.lotNo", "kind": "value", "format": format, "align": align});
    let number = |n: Value| json!({"kind": "number", "decimals": n});
    let text = json!([
        one(json!({"kind": "色"}), ""),
        one(json!("x"), ""),
        one(number(json!(99)), ""),
        one(number(json!("あ")), ""),
        one(json!({"kind": "text"}), ""),
        one(json!({"kind": "text", "suffix": "mm"}), ""),
        one(Value::Null, "ななめ"),
        one(Value::Null, "right"),
    ]);
    let c = cells(a, &text.to_string());
    let f = |i: usize| &c[i]["format"];
    t.rec("知らない書式は「そのまま」", f(0).is_null() && f(1).is_null(), "");
    t.rec("小数の桁は範囲へ丸め、数でなければ決めない", f(2)["decimals"] == doc["decimalMax"] && f(3)["decimals"].is_null(), f(2).to_string());
    t.rec("既定だけの「文字」の書式は持たない（保存のたびに形を変えない）", f(4).is_null() && *f(5) == json!({"kind": "text", "suffix": "mm"}), f(5).to_string());
    t.rec("知らない寄せは自動へ倒す", c[6]["align"] == "" && c[7]["align"] == "right", "");
}

/// 語彙はサーバーが答える。
fn words(t: &mut Net, doc: &Value) {
    t.rec("種別は値・見出し・空きの3つ", list(&doc["cellKinds"], "v") == ["value", "head", "blank"], "");
    t.rec("寄せと書式は、一覧の列と同じ綴り", list(&doc["aligns"], "v") == ["", "left", "center", "right"] && list(&doc["formatKinds"], "v") == ["", "number", "datetime", "text"], "");
    let dates = doc["datePatterns"].as_array().map_or(0, Vec::len);
    t.rec("日付の見本を選べる", dates >= 4 && doc["datePatterns"].to_string().contains("yyyy/MM/dd"), dates.to_string());
    let js = read("static/js/master/master-maint.js");
    // `数値`・`文字` は操業データ項目の型の名前でもあるので、見分けの付く呼び名だけを見る
    let copied: Vec<String> = [&list(&doc["cellKinds"], "label")[..], &["日付・時刻"]].concat().into_iter().filter(|w| js.contains(*w)).map(String::from).collect();
    t.none("呼び名を画面へ書き写していない", &copied, 5);
}

/// 候補は軸の名前と値だけを名乗る（置き場は盤が決める・§9.277）。
fn axes(t: &mut Net, doc: &Value) {
    let groups = doc["catalog"].as_array().cloned().unwrap_or_default();
    let (stat, other): (Vec<&Value>, Vec<&Value>) = groups.iter().partition(|g| g["group"] == "測定した値の統計");
    let items = |g: &[&Value]| -> Vec<Value> { g.iter().flat_map(|g| g["items"].as_array().cloned().unwrap_or_default()).collect() };
    let (stat, other) = (items(&stat), items(&other));
    let names = doc["pivotAxes"].as_array().cloned().unwrap_or_default();
    let known = |x: &Value| x["axes"].as_object().is_some_and(|m| !m.is_empty() && m.keys().all(|k| names.contains(&json!(k))));
    let min = stat.iter().find(|x| x["path"] == "stat.thickness.min").map(|x| x["axes"].clone()).unwrap_or_default();
    t.rec("統計の候補は、軸を「名前→値」で名乗る", min == json!({"項目": "板厚", "集計": "MIN"}) && stat.iter().all(known), min.to_string());
    t.rec("軸の顔ぶれと並びはサーバーが持つ", names == ["対象", "項目", "集計"] && doc["axisLot"] == "対象", doc["pivotAxes"].to_string());
    let bare = !other.is_empty() && other.iter().all(|x| x.get("axes").is_none_or(|v| v.is_null() || v.as_object().is_some_and(|m| m.is_empty())));
    t.rec("統計でない候補は軸を名乗らない（表に組めないと画面が言える）", bare, other.len().to_string());
    let placed: Vec<String> = stat.iter().chain(&other).filter(|x| x.get("row").is_some() || x.get("col").is_some()).map(|x| x["path"].to_string()).collect();
    t.none("候補は置き場（行・列）を持たない", &placed, 3);
    let dirs = list(&doc["repeatDirs"], "v");
    t.rec("繰り返しの向きは2つで、既定は縦に積む", dirs.len() == 2 && dirs[0].is_empty(), doc["repeatDirs"].to_string());
}

/// 紙は塊を名前で引くので、既定の塊と同じ名前の行を作らせない（§9.282）。
fn names(t: &mut Net, a: &mut App, doc: &Value) {
    let name = &doc["builtinKeys"][0];
    let (code, j) = a.post(BLOCKS, json!({"equipment": "テスト設備A", "name": name, "content": "ロット=basic.lotNo"}));
    let why = j["error"].as_str().unwrap_or("").to_string();
    let now = a.get(BLOCKS);
    let same: Vec<&Value> = now["items"].as_array().into_iter().flatten().filter(|r| r["name"] == *name).collect();
    let told = why.contains("画面がもともと持っている") && why.contains("違う名前");
    t.rec("既定の塊と同じ名前の行は、理由と次の一手を言って断る", code == 400 && told && same.len() == 1, why);
    let (code, _) = a.post(&format!("{BLOCKS}/update"), json!({"id": same[0]["id"], "name": name, "span": 6}));
    t.rec("既定の塊そのものは直せる", code == 200, code.to_string());
}

/// 記録の置き場の綴りが、画面とそろっている（§9.285）。
fn same_words(t: &mut Net, doc: &Value) {
    let vocab: Value = serde_json::from_str(&read("desktop/core/src/report_block_vocab.json")).expect("語彙");
    let js = read("static/js/measure/measure-view.js");
    let block = rx(r"(?s)const QUALITY_GRADE_SOURCE=\{(.*?)\n\};").first(&js).map_or("", |h| h.g(1));
    let hits = rx(r"'([^']+)':\[").all(block);
    let screen: BTreeSet<&str> = hits.iter().map(|h| h.g(1)).collect();
    let server: BTreeSet<&str> = vocab["qualityGrades"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    t.rec("品質等級の呼び名は、画面とサーバーで同じ", !screen.is_empty() && screen == server, format!("{:?}", screen.symmetric_difference(&server)));
    // 母材の欄の記録は `mother.<鍵>`。組み込みキーの綴り（`motherManual`）のまま候補に出すと、実データでは必ず空になる
    let html = read("templates/index.html");
    let hits = rx("data-mother=\"([^\"]+)\"").all(&html);
    let page: BTreeSet<&str> = hits.iter().map(|h| h.g(1)).collect();
    let paths = vocab["builtinPaths"].as_object().cloned().unwrap_or_default();
    let mapped: BTreeSet<&str> = paths.values().filter_map(|v| v.as_str()?.strip_prefix("mother.")).collect();
    t.rec("母材の欄は、記録の置き場（mother.<鍵>）へ読み替える", !page.is_empty() && page == mapped, format!("{:?}", page.symmetric_difference(&mapped)));
    let offered: Vec<&str> = doc["catalog"].as_array().into_iter().flatten().flat_map(|g| list(&g["items"], "path")).collect();
    let ghost: Vec<String> = vocab["unrecordedBuiltins"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|k| paths.contains_key(*k) || offered.iter().any(|p| p.ends_with(&format!(".{k}"))))
        .map(String::from)
        .collect();
    t.none("記録に残らない欄は、候補に出さない", &ghost, 5);
}
