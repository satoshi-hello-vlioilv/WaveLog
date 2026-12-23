//! 操業データの項目と選択肢（§9.215）が、マスタで決めたとおりに測定画面へ届くこと。
//!
//! 書く口の1つ1つ（登録・並べ替え・改名・種）は `test_opitemwrite`・`test_opitemlayout`・`test_opchoicewrite`・`test_opitemensure` が
//! 表の中身で見る。ここは**保存した物を読み戻した答え**: 選択肢は名前で解いて届く／値が画面から入る欄はサーバーが言う（§9.234）／
//! 設備ごとの上書きはその設備だけに効き、動かしていない項目は共通に追従する（§9.239）／送らない設定は消えない／効かない設定は
//! 効かないと答え、保存値は残す／よく使う順は「押すと面が開く形」だけ（§9.248）／選ばせ方の語彙は群から漏れない／組み込みの欄の
//! 役割は、開いて保存しても暫定のまま（§9.300）。

use crate::app::{url, App};
use crate::kit::{Net, Temp};
use serde_json::{json, Value};

const ITEM: &str = "/api/operation-item-master";
const CHOICE: &str = "/api/operation-choice-master";
const EQ: &str = "テスト設備A";
const EQ2: &str = "テスト設備B";
const G: &str = "網の群";

pub fn run(t: &mut Net) {
    let dir = Temp::new("opdata");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    seeds(t, &mut a);
    fills(t, &mut a);
    autos(t, &mut a);
    layout(t, &mut a);
    limits(t, &mut a);
    shapes(t, &mut a);
    blank(t, &mut a);
    order(t, &mut a);
    words(t, &mut a);
    role(t, &mut a);
}

fn find(j: &Value, name: &str) -> Value {
    j["items"].as_array().into_iter().flatten().find(|x| x["name"] == name).cloned().unwrap_or_default()
}

/// 項目マスタの1行（その設備から見た物・空ならすべて）。
fn row(a: &mut App, eq: &str, name: &str) -> Value {
    find(&a.get(&url(ITEM, &[("equipment", eq)])), name)
}

/// 測定画面が受け取る1欄。
fn field(a: &mut App, name: &str) -> Value {
    find(&a.get(&url("/api/operation-form", &[("equipment", EQ)])), name)
}

/// 項目を足して番号を返す。`more` は本文へ重ねる。
fn add(a: &mut App, name: &str, more: Value) -> Value {
    let (code, j) = a.post(ITEM, merged(json!({"equipment": "*", "group": G, "name": name, "type": "文字"}), more));
    assert!(code == 200 && !j["id"].is_null(), "項目 {name}: {j}");
    j["id"].clone()
}

fn update(a: &mut App, id: &Value, name: &str, more: Value) {
    let (code, j) = a.post(&format!("{ITEM}/update"), merged(json!({"id": id, "name": name}), more));
    assert!(code == 200, "項目 {name} の更新: {j}");
}

fn merged(mut base: Value, more: Value) -> Value {
    base.as_object_mut().expect("本文").extend(more.as_object().expect("重ねる値").clone());
    base
}

fn seeds(t: &mut Net, a: &mut App) {
    let j = a.get(ITEM);
    let has = ["ラフレベラー 入", "スリット 実ラップ", "ワインダーテンション トータルユニット"].iter().all(|n| !find(&j, n).is_null());
    t.rec("挙がった項目が、最初から入っている", has, "");
    let ring = j["items"].as_array().into_iter().flatten().filter(|x| x["choice"] == "リング色").count();
    t.rec("大径・小径のリング色は、同じ選択肢を使う", ring == 2, ring.to_string());
    t.rec("実ラップだけは、マイナスも入る型", find(&j, "スリット 実ラップ")["type"] == "数値", "");
    let c = a.get(CHOICE);
    let tail: Vec<&str> = c["items"].as_array().into_iter().flatten().filter(|x| x["name"] == "後端").filter_map(|x| x["value"].as_str()).collect();
    t.rec("同じ選択肢を2つ並べない", tail == ["テープ", "青", "パック"], format!("{tail:?}"));
    let f = field(a, "運転方式");
    t.rec("測定画面へは、選択肢の値まで届く", f["choices"] == json!(["D", "SD"]), f["choices"].to_string());
    add(a, "変な型", json!({"type": "まったく知らない型"}));
    t.rec("知らない型は、入力を塞がずに「文字」へ", row(a, "", "変な型")["type"] == "文字", "");
    add(a, "選択肢なし", json!({"type": "選択", "choice": "無い選択肢"}));
    let f = field(a, "選択肢なし");
    t.rec("選択肢が見つからない項目は、消さずにそう言う", f["choices"] == json!([]) && f["choiceMissing"] == true, f.to_string());
}

/// 値が「この画面の外から」入る欄（§9.234）。
fn fills(t: &mut Net, a: &mut App) {
    let j = a.get(ITEM);
    let kinds: Vec<&str> = j["autoFills"].as_array().into_iter().flatten().filter_map(|x| x["key"].as_str()).collect();
    let of = |k: &str| j["items"].as_array().into_iter().flatten().find(|x| x["builtin"] == k).map(|x| x["autoFill"].clone()).unwrap_or_default();
    t.rec("自動で入る欄の分け方は、計算した値と、仕掛から入る初期値の2つ", kinds == ["computed", "preset"], format!("{kinds:?}"));
    for (kind, keys) in [
        ("computed", ["motherOriginalWidth", "motherScrapWidth", "motherCalcLength"]),
        ("preset", ["innerDiameter", "verticalCount", "horizontalCount"]),
        ("", ["operator", "spool", "coilStop"]),
    ] {
        let got = keys.map(of);
        t.rec(&format!("組み込みの欄: {}", keys.join("・")), got.iter().all(|x| x == kind), format!("{got:?}"));
    }
    add(a, "初期値だけ", json!({"initial": "あ"}));
    let r = row(a, "", "初期値だけ");
    t.rec("マスタで決めた初期値は、自動に数えない", r["autoFill"] == "" && r["initial"] == "あ", r["autoFill"].to_string());
}

/// 自動で入る値・計算値を選んだ項目（§9.234）。
fn autos(t: &mut Net, a: &mut App) {
    let list = a.get(ITEM)["autoValues"].as_array().cloned().unwrap_or_default();
    let full = |x: &Value| ["key", "label", "group", "note"].iter().all(|k| x[*k].as_str().is_some_and(|s| !s.is_empty()));
    t.rec("選べる自動の値は、どれも呼び名・群・説明を持つ", list.len() >= 10 && list.iter().all(full), list.len().to_string());
    let id = add(a, "自動値", json!({"autoValue": "lot.mfgThickness"}));
    let r = row(a, "", "自動値");
    t.rec("自動の値の欄は、打てない欄になる", r["widgetFamily"] == "output" && r["autoFill"] == "computed", r["widgetFamily"].to_string());
    t.rec("自動の値の呼び名が行に載る", r["autoValueLabel"] == "製造板厚" && r["autoValueKnown"] == true, r["autoValueLabel"].to_string());
    update(a, &id, "自動値", json!({"equipment": "*", "group": G, "type": "文字"}));
    t.rec("自動の値を送らない更新では、消えない", row(a, "", "自動値")["autoValue"] == "lot.mfgThickness", "");
    add(a, "知らない鍵", json!({"autoValue": "lot.しらない"}));
    let r = row(a, "", "知らない鍵");
    t.rec("知らない鍵は残したまま「引けない」と答える", r["autoValue"] == "lot.しらない" && r["autoValueKnown"] == false, r["autoValue"].to_string());
}

/// 設備ごとの項目とレイアウト（§9.239）。
fn layout(t: &mut Net, a: &mut App) {
    add(a, "A専用", json!({"equipment": EQ, "type": "正の数"}));
    let seen = [row(a, EQ, "A専用"), row(a, EQ2, "A専用")].map(|r| !r.is_null());
    t.rec("設備を名指しした項目は、その設備だけに出る", seen == [true, false], format!("{seen:?}"));

    let name = "ラフレベラー 入";
    let was = row(a, EQ, name);
    let moved = json!([{"id": was["id"], "group": "A専用の群", "place": "入力内容", "span": 12, "required": false, "enabled": true}]);
    a.post(&format!("{ITEM}/layout"), json!({"equipment": EQ, "items": moved}));
    let (mine, other) = (row(a, EQ, name), row(a, EQ2, name));
    let put = mine["span"] == 12 && mine["group"] == "A専用の群" && mine["place"] == "入力内容" && mine["layoutFrom"] == EQ;
    t.rec("設備を選んで動かすと、その設備で効く", put, mine["layoutFrom"].to_string());
    let same = ["span", "group", "place"].iter().all(|k| other[*k] == was[*k]) && other["layoutFrom"] == "共通";
    t.rec("別の設備は、共通のまま", same, other["layoutFrom"].to_string());
    t.rec("測定画面の欄にも効く", field(a, name)["span"] == 12, "");
    a.post(&format!("{ITEM}/group"), json!({"equipment": EQ, "place": "入力内容", "group": "A専用の群", "fold": true, "showWhen": []}));
    let folded = [row(a, EQ, name), row(a, EQ2, name)].map(|r| r["fold"] == true);
    t.rec("群を畳むのも、その設備だけ", folded == [true, false], format!("{folded:?}"));

    let free = "スリット 実ラップ";
    let id = row(a, "", free)["id"].clone();
    update(a, &id, free, json!({"group": "共通を直した群"}));
    let (follow, stay) = (row(a, EQ, free), row(a, EQ, name));
    t.rec("動かしていない項目は、共通を直すと追従する", follow["group"] == "共通を直した群" && follow["layoutFrom"] == "共通", follow["group"].to_string());
    t.rec("動かした項目は、その設備の設定のまま", stay["span"] == 12 && stay["layoutFrom"] == EQ, stay["layoutFrom"].to_string());

    let id = row(a, EQ, "A専用")["id"].clone();
    let before = row(a, EQ, "A専用")["order"].clone();
    update(a, &id, "A専用", json!({"equipment": EQ, "group": G, "type": "正の数"}));
    t.rec("並び順を送らない更新では、並びが動かない", !before.is_null() && row(a, EQ, "A専用")["order"] == before, before.to_string());
}

/// 上下限の出どころ（§9.231）。
fn limits(t: &mut Net, a: &mut App) {
    let list = a.get(ITEM)["limitSources"].as_array().cloned().unwrap_or_default();
    let keys: Vec<&str> = list.iter().filter_map(|x| x["key"].as_str()).collect();
    let told = list.iter().all(|x| x["label"].is_string() && x["unit"].as_str().is_some_and(|u| !u.is_empty()));
    t.rec("上下限の出どころは、呼び名と単位を持つ", keys == ["equipment.maxLineSpeed", "equipment.maxStrips"] && told, format!("{keys:?}"));
    let id = add(a, "上限", json!({"type": "正の数", "max": 99, "maxFrom": "equipment.maxStrips"}));
    let mut after = |more: Value| {
        update(a, &id, "上限", merged(json!({"equipment": "*", "group": G, "type": "正の数", "max": 99}), more));
        row(a, "", "上限")["maxFrom"].clone()
    };
    let got = [after(json!({"note": "メモ"})), after(json!({"maxFrom": ""})), after(json!({"maxFrom": "なんでも.いい"}))];
    t.rec("出どころは、送らなければ残り、空なら外れ、知らない鍵は入らない", got == [json!("equipment.maxStrips"), json!(""), json!("")], format!("{got:?}"));
}

/// 選ばせ方・並べ方・群の幅（§9.226）。
fn shapes(t: &mut Net, a: &mut App) {
    let j = a.get(ITEM);
    let has = |k: &str, w: &str| j["widgetFamilies"][k].as_array().is_some_and(|v| v.iter().any(|x| x == w));
    let ok = has("choice", "段階") && has("choice", "入切") && has("number", "メーター") && has("text", "定型文") && !has("number", "段階");
    t.rec("選ばせ方は、型ごとに選べる物だけ", ok, j["widgetFamilies"].to_string());
    let base = json!({"equipment": "*", "group": G, "type": "選択", "layout": "2列", "groupSpan": 6});
    let id = add(a, "並べ方", merged(base.clone(), json!({"widget": "ボタン群"})));
    let r = row(a, "", "並べ方");
    t.rec("並べ方と群の幅を保存できる", r["layout"] == "2列" && r["groupSpan"] == 6, r["layout"].to_string());
    update(a, &id, "並べ方", merged(base, json!({"widget": "プルダウン"})));
    let r = row(a, "", "並べ方");
    t.rec("並べる先の無い形では効かず、保存値は残る", r["layout"] == "自動" && r["layoutSaved"] == "2列", format!("{} {}", r["layout"], r["layoutSaved"]));
    let mut group = |more: Value| {
        a.post(&format!("{ITEM}/group"), merged(json!({"place": "準備", "group": G, "fold": false, "showWhen": []}), more));
        row(a, "", "並べ方")["groupSpan"].clone()
    };
    let got = [group(json!({})), group(json!({"groupSpan": 0}))];
    t.rec("群の幅は、送らなければ残り、送れば群ごと変わる", got == [json!(6), json!(0)], format!("{got:?}"));
}

/// 「空欄の札を出さない」は、選択肢を持つ欄だけの設定（§9.244）。型でなく、選ばせ方の族で見る。
fn blank(t: &mut Net, a: &mut App) {
    let was = row(a, "", "内径");
    let known = !was["builtin"].is_null() && was["widgetFamily"] == "choice" && was["type"] != "選択";
    t.rec("前提: 組み込みの内径は、型は「選択」でないが選択肢を持つ", known, format!("{} {}", was["type"], was["widgetFamily"]));
    let mut keep = json!({"equipment": "*"});
    for k in ["group", "place", "type", "unit", "choice", "decimals", "min", "max", "widget", "order", "required", "enabled", "initial"] {
        keep[k] = was[k].clone();
    }
    let mut set = |v: bool| {
        update(a, &was["id"], "内径", merged(keep.clone(), json!({"noBlank": v})));
        row(a, "", "内径")
    };
    let (on, off) = (set(true), set(false));
    t.rec("組み込みの選択欄でも、出さない・出すを切り替えられる", on["noBlank"] == true && off["noBlank"] == false, on["noBlank"].to_string());
    t.rec("ほかの設定は巻き添えにならない", on["group"] == was["group"], on["group"].to_string());
    let id = add(a, "空欄", json!({"type": "正の数", "noBlank": true}));
    let number = row(a, "", "空欄");
    update(a, &id, "空欄", json!({"equipment": "*", "group": G, "type": "文字", "autoValue": "lot.mfgThickness", "noBlank": true}));
    let auto = row(a, "", "空欄");
    let ok = [&number, &auto].iter().all(|r| r["noBlank"] == false) && number["widgetFamily"] == "number" && auto["widgetFamily"] == "output";
    t.rec("数の欄と自動の欄は、空欄の札を持たない", ok, format!("{} {}", number["noBlank"], auto["noBlank"]));
}

/// 選択肢の「よく使う順」（§9.248）。
fn order(t: &mut Net, a: &mut App) {
    for v in ["あ", "い", "う"] {
        a.post(CHOICE, json!({"name": "網の並び", "value": v}));
    }
    for v in ["い", "い", "い", "う"] {
        a.post(&format!("{CHOICE}/used"), json!({"name": "網の並び", "value": v}));
    }
    let id = add(a, "並び項目", json!({"type": "選択", "choice": "網の並び", "widget": "プルダウン"}));
    t.rec("既定は登録した順", field(a, "並び項目")["choices"] == json!(["あ", "い", "う"]), "");
    for (widget, live) in [("プルダウン", true), ("メニュー", true), ("パネル", true), ("セグメント", false)] {
        let body = json!({"equipment": "*", "group": G, "type": "選択", "choice": "網の並び", "widget": widget, "choiceOrder": "よく使う順"});
        update(a, &id, "並び項目", body);
        let f = field(a, "並び項目");
        let want = if live { json!(["い", "う", "あ"]) } else { json!(["あ", "い", "う"]) };
        let name = if live { "は、よく使う順に並ぶ" } else { "（札を並べる形）は並びを変えず、保存値は残す" };
        t.rec(&format!("{widget}{name}"), f["choices"] == want && f["choiceOrder"] == "よく使う順", f["choices"].to_string());
    }
}

/// 選ばせ方の群と、帳票ブロックの候補。
fn words(t: &mut Net, a: &mut App) {
    let j = a.get(ITEM);
    let sorted = |mut v: Vec<String>| {
        v.sort();
        v
    };
    let list = |v: &Value| v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>();
    let groups = j["widgetGroups"].as_array().cloned().unwrap_or_default();
    let inside = sorted(groups.iter().flat_map(|g| list(&g["items"])).collect());
    t.rec("どの選ばせ方も、ちょうど1つの群に居る", groups.len() >= 5 && inside == sorted(list(&j["widgets"])), inside.len().to_string());
    t.rec("群には、見出しと一言が付いている", groups.iter().all(|g| g["label"].is_string() && g["note"].as_str().is_some_and(|n| !n.is_empty())), "");
    let r = a.get("/api/report-block-master");
    let paths: Vec<&str> = r["catalog"].as_array().into_iter().flatten().flat_map(|g| g["items"].as_array().into_iter().flatten()).filter_map(|x| x["path"].as_str()).collect();
    let ok = paths.contains(&"settings.opData.並び項目") && paths.contains(&"settings.operator");
    t.rec("足した項目も組み込みの欄も、帳票ブロックの候補に出る", ok, paths.len().to_string());
}

/// 組み込みの欄の役割は暫定。開いて保存しただけで明示にしない（§9.300）。
fn role(t: &mut Net, a: &mut App) {
    let spool = |a: &mut App| {
        let j = a.get(&url(ITEM, &[("equipment", EQ)]));
        j["items"].as_array().into_iter().flatten().find(|x| x["builtin"] == "spool").cloned().unwrap_or_default()
    };
    let was = spool(a);
    let name = was["name"].as_str().unwrap_or("").to_string();
    update(a, &was["id"], &name, json!({"equipment": "*", "type": was["type"], "role": was["roleLive"]}));
    let now = spool(a);
    t.rec("開いて保存しても、役割は暫定のまま", was["roleLive"] == "spool" && now["role"] == "" && now["roleLive"] == "spool", now["role"].to_string());
    add(a, "巻取り", json!({"equipment": EQ, "role": "spool"}));
    let report = a.get(&url(ITEM, &[("equipment", EQ)]))["roleReport"].clone();
    let off = a.get(&url("/api/operation-form", &[("equipment", EQ)]))["builtinOff"].clone();
    let told = |v: &Value| v.as_array().is_some_and(|v| v.iter().any(|x| x == "spool"));
    t.rec("別の欄へ同じ役割を与えると、組み込みの欄が下がる", !told(&report["duplicated"]) && told(&off), off.to_string());
}
