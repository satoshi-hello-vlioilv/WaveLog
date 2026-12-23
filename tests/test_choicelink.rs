//! 選択肢の親子（選択肢リンクマスタ・§9.306・§9.746）。
//!
//! 固定すること: 1つの子に親は1つ（張り直せば付け替え）／親子は1段だけで、断るときはどれを外せばよいかまで言う／リンクを張っただけでは
//! 候補は減らない（`[親の値]` が空欄＝どの親でも出る）／親を選んでいなければ絞らない／カンマ区切りで何人かの親に属せる・`*` は全部の親／
//! 測定画面の定義（`/api/operation-form`）が親の欄と、親の値ごとの候補を先に解いて渡す／外しても値の `[親の値]` は残る。
//!
//! 「リンクが保存できた」だけを見る網は、候補が1つも絞られない作りでも通る。**実際に返る値の並び**で見る。

use crate::app::{url, App};
use crate::kit::{Net, Temp};
use serde_json::{json, Value};

const LINKS: &str = "/api/choice-link-master";
const CHOICES: &str = "/api/operation-choice-master";
const EQ: &str = "テスト設備A";

/// 並びの中の、鍵がその値の1件。
fn find<'a>(list: &'a Value, key: &str, value: &str) -> &'a Value {
    list.as_array().into_iter().flatten().find(|x| x[key] == value).unwrap_or(&Value::Null)
}

fn sorted(v: &Value) -> Vec<&str> {
    let mut out: Vec<&str> = v.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    out.sort();
    out
}

fn link(a: &mut App, parent: &str, child: &str) -> (i64, String) {
    let (code, j) = a.post(LINKS, json!({"parent": parent, "child": child}));
    (code, j["error"].as_str().unwrap_or("").to_string())
}

fn kid(a: &mut App) -> Value {
    find(&a.get(&url("/api/operation-form", &[("equipment", EQ)]))["items"], "name", "子欄").clone()
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("choicelink");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    let rows = [
        ("親", "甲", ""),
        ("親", "乙", ""),
        ("子", "甲専用", "甲"),
        ("子", "乙専用", "乙"),
        ("子", "共用", "甲,乙"),
        ("子", "全部", "*"),
        ("子", "どこでも", ""),
        ("別親", "X", ""),
        ("孫", "Y", ""),
    ];
    for (group, value, parent) in rows {
        let (code, j) = a.post(CHOICES, json!({"name": group, "value": value, "parentValue": parent}));
        assert!(code == 200, "選択肢 {group}/{value}: {j}");
    }
    for (name, group) in [("親欄", "親"), ("子欄", "子")] {
        let body = json!({"name": name, "equipment": EQ, "group": "網", "kind": "選択", "choice": group});
        let (code, j) = a.post("/api/operation-item-master", body);
        assert!(code == 200, "項目 {name}: {j}");
    }
    pairs(t, &mut a);
    narrowing(t, &mut a);
}

/// 張る・張り直す・断る。
fn pairs(t: &mut Net, a: &mut App) {
    let first = link(a, "別親", "子");
    let again = link(a, "親", "子");
    let j = a.get(LINKS);
    let items = j["items"].as_array().cloned().unwrap_or_default();
    let one = items.len() == 1 && items[0]["parent"] == "親" && items[0]["child"] == "子";
    t.rec("1つの子に親は1つだけ（張り直せば付け替えになる）", first.0 == 200 && again.0 == 200 && one, j["items"].to_string());
    t.rec("親と子の件数もサーバーが数える", items[0]["parentCount"] == 2 && items[0]["childCount"] == 5, items[0].to_string());
    let role = |n: &str| (find(&j["groups"], "name", n)["isParent"] == true, find(&j["groups"], "name", n)["isChild"] == true);
    t.rec("まとまりが親か子かもサーバーが答える", [role("親"), role("子"), role("孫")] == [(true, false), (false, true), (false, false)], "");

    let (code, why) = link(a, "子", "孫");
    t.rec("子のまとまりは親にできない（1段だけ・外すリンクを名指す）", code == 400 && why.contains("「子」") && why.contains("外して"), &why);
    let (code, why) = link(a, "別親", "親");
    t.rec("親のまとまりは子にできない（1段だけ・外すリンクを名指す）", code == 400 && why.contains("「親」") && why.contains("外して"), &why);
    let (code, why) = link(a, "祖", "親");
    t.rec("無いまとまりは名指しで断る", code == 400 && why.contains("祖"), &why);
    let (code, why) = link(a, "孫", "孫");
    t.rec("自分を自分の親にはできない", code == 400, &why);
    let n = a.get(LINKS)["items"].as_array().map_or(0, Vec::len);
    t.rec("断ったぶんは1本も入らない", n == 1, n.to_string());
}

/// 測定画面で実際に絞られる。
fn narrowing(t: &mut Net, a: &mut App) {
    let all = ["どこでも", "乙専用", "全部", "共用", "甲専用"];
    let k = kid(a);
    t.rec("子の欄が、親のまとまりと、親の値を持つ欄を知っている", k["choiceParent"] == "親" && k["parentField"]["name"] == "親欄", k["parentField"].to_string());
    t.rec("親を選んでいないときは全部出す", sorted(&k["choices"]) == all, k["choices"].to_string());
    let by = &k["choicesByParent"];
    t.rec("親＝甲では甲のものだけ（空欄と * はどの親でも・カンマは何人かの親）", sorted(&by["甲"]) == ["どこでも", "全部", "共用", "甲専用"], by["甲"].to_string());
    t.rec("親＝乙では乙のものだけ", sorted(&by["乙"]) == ["どこでも", "乙専用", "全部", "共用"], by["乙"].to_string());
    let form = a.get(&url("/api/operation-form", &[("equipment", EQ)]));
    let par = find(&form["items"], "name", "親欄");
    let bare = par.is_object() && par["choiceParent"] == "" && par["choicesByParent"].as_object().is_none_or(|m| m.is_empty());
    t.rec("親のいない欄には親子の情報を付けない", bare, par["choicesByParent"].to_string());
    let j = a.get(CHOICES);
    t.rec("値を直す画面へは、自分の親と、選べる親の値を返す", find(&j["items"], "value", "甲専用")["parent"] == "親" && sorted(&j["parentValues"]["子"]) == ["乙", "甲"], j["parentValues"].to_string());

    let id = a.get(LINKS)["items"][0]["id"].clone();
    let (code, _) = a.post(&format!("{LINKS}/delete"), json!({"id": id}));
    let k = kid(a);
    t.rec("外すと絞り込みも止まる（候補が元へ戻る）", code == 200 && k["choiceParent"] == "" && sorted(&k["choices"]) == all, k["choices"].to_string());
    let kept = find(&a.get(CHOICES)["items"], "value", "甲専用")["parentValue"].clone();
    t.rec("外しても値の「親の値」は残る（また張れば続きから）", kept == "甲", kept.to_string());
}
