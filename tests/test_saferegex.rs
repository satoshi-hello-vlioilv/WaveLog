//! 照合が止まらなくなる正規表現を断る（§9.629・評価関数）。
//!
//! 利用者が書く正規表現（表示ルール・ダッシュボードの式・設備グループの決まり・判定表の条件）は共有のマスタに置く。
//! 入れ子の繰り返し（`(a+)+$` など）は、当たらない字が1文字増えるたびに照合の時間がおよそ倍になる。
//! 直す前は、25 文字の字で 6 つの見本のうち 5 つが 0.6〜2.3 秒かかった（30 文字では数十秒〜1分ほどの見込み）。ここで見ること:
//! - サーバーの `risk()` が危ない形を断り、ふつうの形は通す
//! - 画面の `WL.formula.regexRisk()`（`list-formula.js`）がサーバーと同じ答えを出す（同じ見本で突き合わせる）
//! - 表示ルールの照合（`sort_order`）・ダッシュボードの式で、危ない形はすぐ「当たらない／断る」になる

use crate::kit::Net;
use crate::node;
use serde_json::{json, Map, Value};
use std::time::{Duration, Instant};
use wavelog_core::formula;
use wavelog_core::safe_regex::risk;
use wavelog_core::sort_order::rule_test;

const BAD: [&str; 12] = [
    r"(a+)+$",
    r"(a*)*b",
    r"([a-z]+)*$",
    r"(\w+\s?)+$",
    r"(.*a){12}$",
    r"((ab)*)+",
    r"(?:a+)+",
    r"(a+){2,}",
    r"(x+x+)+y",
    r"(?P<n>a+)+",
    r"(?<n>\d+)*",
    r"(a+?)+",
];
const GOOD: [&str; 18] = [
    r"^L-\d+$",
    r"(ab)+",
    r"[a-z]+\d*",
    r"(a|b)+",
    r"a{2,5}",
    r"(\d+)-\1",
    r"\(a+\)+",
    r"[(a+)]+",
    r"^(L|M)-\d{3}$",
    r"(a?)+",
    r"(ab){3}",
    r"C(\d)",
    r"\w+$",
    r"[^]]+",
    r"(?:x)?y",
    r"[A-Z]{2,}",
    r"a{2}",
    r"(a){1}",
];

pub fn run(t: &mut Net) {
    let of = |list: &[&str], refused: bool| -> Vec<String> {
        list.iter().filter(|p| risk(p).is_empty() == refused).map(|p| p.to_string()).collect()
    };
    t.none(&format!("危ない形（入れ子の繰り返し）は {} 個とも断る", BAD.len()), &of(&BAD, true), 20);
    t.none(&format!("ふつうの形 {} 個は通す", GOOD.len()), &of(&GOOD, false), 20);

    // 画面の判定と同じ答え・同じ字
    let all = [&BAD[..], &GOOD[..]].concat();
    let js = node::eval("static/js/list/list-formula.js", "input.map(p=>WL.formula.regexRisk(p)||'')", &json!(all));
    let differ: Vec<String> = all
        .iter()
        .enumerate()
        .filter(|(i, p)| js[i] != json!(risk(p)))
        .map(|(i, p)| format!("{p} 画面 {} サーバー {:?}", js[i], risk(p)))
        .collect();
    t.none("画面（WL.formula.regexRisk）とサーバー（safe_regex::risk）が同じ答え・断る理由も同じ字", &differ, 5);

    // 照合の時間。表示ルールの照合（一覧の並べ替えが行ごとに呼ぶ）で測る
    let cond = |p: &str| json!({"op": "regex", "left": {"kind": "self"}, "right": {"kind": "value", "value": p}});
    let row = |v: &str| Map::from_iter([("c".to_string(), json!(v))]);
    let long = "a".repeat(30) + "!";
    let mut slowest = Duration::ZERO;
    let mut hit = Vec::new();
    for p in BAD {
        let start = Instant::now();
        if rule_test(&cond(p), &row(&long), "c") {
            hit.push(p);
        }
        slowest = slowest.max(start.elapsed());
    }
    t.rec(
        "表示ルールの危ない形はすぐ「当たらない」（30 文字の字・1 本 50ms 未満）",
        slowest < Duration::from_millis(50) && hit.is_empty(),
        format!("最大 {:.1}ms・当たり {hit:?}", slowest.as_secs_f64() * 1000.0),
    );
    t.rec("表示ルールのふつうの形は今までどおり当たる", rule_test(&cond(GOOD[0]), &row("L-123"), "c"), "");

    // ダッシュボードの式は断る理由を返す
    let got: Value = formula::check("match([a], '(a+)+$')");
    let why = got["error"].as_str().unwrap_or("");
    t.rec("ダッシュボードの式は危ない正規表現を断る（理由つき）", got["ok"] == false && why.contains(risk(BAD[0])), got.to_string());
}
