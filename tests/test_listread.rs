//! 一覧の見せ方とフィルタを読む GET 8本（§9.780）の、口のつなぎ。
//!
//! 答えの中身（壊れた値・古い表の移し替えを含む）は凍結した試験表（`tests/fixtures/parity/list_read.json`）が見る。ここは:
//!  1. 書いた1件が、引数（対象・設備・表・人）の字のとおりに引ける。別の引数では出ない
//!  2. 対象（target）が要る口は、無ければ400と理由・この端末の「表示列の編集」が応答に載る

use crate::app::App;
use crate::kit::{Net, Temp};
use serde_json::{json, Value};

/// 対象の字（記号・空白・全角を混ぜる）と、問い合わせに書くときの字。
const T: &str = "list:D:＃ %+x";
const Q: &str = "target=list:D:%EF%BC%83%20%25%2Bx";
const LAYOUT: &str = "/api/column-layout-master";

pub fn run(t: &mut Net) {
    let dir = Temp::new("listread");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    write(t, &mut a);
    read_back(t, &mut a);
    refuse(t, &mut a);
}

fn write(t: &mut Net, a: &mut App) {
    let doors = [
        ("/api/schedule-column-master", json!({"equipment": "設備1", "columns": ["区分", "幅"]})),
        ("/api/schedule-content-master", json!({"equipment": "設備1", "items": ["材質"]})),
        (LAYOUT, json!({"target": T, "order": ["幅", "区分"], "widths": {"幅": 90}, "hidden": ["区分"], "rules": {"区分": "r"}})),
        ("/api/column-preset-master", json!({"target": T, "name": "p", "body": {"order": ["幅"]}})),
        ("/api/display-rule-master", json!({"name": "r", "rows": [{"conditions": [], "text": "なし"}]})),
        ("/api/filter-presets", json!({"name": "f", "db": "D", "table": "T", "filters": [{"column": "幅", "op": "eq", "value": "1"}]})),
        ("/api/sort-presets", json!({"name": "s", "db": "D", "table": "T", "sorts": [{"column": "幅", "dir": "desc"}]})),
        ("/api/list-view-master", json!({"target": T, "rowGap": 5})),
    ];
    let bad: Vec<String> = doors
        .into_iter()
        .filter_map(|(path, mut body)| {
            body["user_id"] = json!("u");
            let (code, j) = a.post(path, body);
            (code != 200).then(|| format!("{path}: {code} {j}"))
        })
        .collect();
    t.rec("前提: 8つの口へ書ける", bad.is_empty(), bad.join(" / "));
}

fn items(j: &Value) -> Vec<Value> {
    j["items"].as_array().cloned().unwrap_or_default()
}

/// 1. 書いた1件が、引数どおりに引ける
fn read_back(t: &mut Net, a: &mut App) {
    let at = |door: &str, q: &str| format!("/api/{door}?{q}");
    let two = [a.get(&at("schedule-column-master", "equipment=設備1")), a.get(&at("schedule-column-master", "equipment=設備2"))];
    let ok = two[0]["columns"] == json!(["区分", "幅"]) && two[0]["equipment"] == "設備1" && two[1]["columns"] == json!([]);
    t.rec("スケジュールの列: その設備の分だけ、書いた順で", ok, format!("{two:?}"));
    let j = a.get(&at("schedule-content-master", "equipment=設備1"));
    t.rec("スケジュールの内容: その設備の分", j["items"] == json!(["材質"]), j.to_string());
    let j = a.get(&format!("{LAYOUT}?{Q}&user=u"));
    let shape = j["order"] == json!(["幅", "区分"]) && j["widths"] == json!({"幅": 90}) && j["hidden"] == json!(["区分"]);
    let whose = j["target"] == T && j["scope"] == "common" && j["canPersonalize"] == true && j["rules"] == json!({"区分": "r"});
    t.rec("列の見せ方: 記号と全角の混ざった対象の字で引ける（みんなの分・その人は個人にもできる）", shape && whose, j.to_string());
    let all = items(&a.get(&format!("{LAYOUT}?all=1")));
    let ok = all.len() == 1 && all[0]["target"] == T && all[0]["order"] == json!(["幅", "区分"]);
    t.rec("列の見せ方: all=1 は持ち出すための全部", ok, format!("{all:?}"));
    let j = a.get("/api/display-rule-master");
    let ok = j["rules"]["r"].as_array().is_some_and(|r| r.len() == 1) && !j["usage"]["r"].is_null() && j["ops"].is_array() && j["colors"].is_array();
    t.rec("表示ルール: 中身・使っている列・語彙が1度に来る", ok, j["usage"].to_string());
    let gaps = [a.get(&at("list-view-master", Q))["rowGap"].clone(), a.get(&at("list-view-master", "target=other"))["rowGap"].clone()];
    t.rec("行間: その対象の分（無い対象は既定）", gaps[0] == 5 && gaps[1] != 5, format!("{gaps:?}"));
    let got = [items(&a.get(&at("column-preset-master", Q))), items(&a.get(&at("column-preset-master", "target=other")))];
    let ok = got[0].len() == 1 && got[0][0]["name"] == "p" && got[0][0]["body"]["order"] == json!(["幅"]) && got[1].is_empty();
    t.rec("列プリセット: その対象の分だけ", ok, format!("{got:?}"));
    let j = a.get(&at("filter-presets", "db=D&table=T&user=u"));
    let one = items(&j);
    let when = one.first().and_then(|x| x["updated_at"].as_str()).is_some_and(|s| s.contains('T'));
    let ok = one.len() == 1 && one[0]["name"] == "f" && one[0]["filters"][0]["column"] == "幅" && when && j["user"] == "u";
    t.rec("保存したフィルタ: 書いた1件が、日時の字と条件つきで出る", ok, j.to_string());
    let got = [items(&a.get(&at("sort-presets", "db=D&table=T"))), items(&a.get(&at("sort-presets", "db=D&table=U")))];
    let ok = got[0].len() == 1 && got[0][0]["sorts"] == json!([{"column": "幅", "dir": "desc"}]) && got[1].is_empty();
    t.rec("並び: その表の分だけ", ok, format!("{got:?}"));
}

/// 2. 断りと、この端末でできること
fn refuse(t: &mut Net, a: &mut App) {
    for path in [LAYOUT, "/api/list-view-master"] {
        let got = a.call("GET", path, Value::Null);
        let ok = got == (400, json!({"error": "対象(target)を指定してください。"}));
        t.rec(&format!("{path}: 対象が無ければ400と理由"), ok, format!("{got:?}"));
    }
    let j = a.get(&format!("{LAYOUT}?{Q}"));
    let ok = ["columnEdit", "canEditOwnColumns", "canEditCommonColumns"].iter().all(|k| j.get(k).is_some());
    t.rec("この端末の「表示列の編集」が応答に載る", ok, j["columnEdit"].to_string());
}
