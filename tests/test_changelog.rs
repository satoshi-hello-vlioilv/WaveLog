//! 更新履歴の書き方と、印の解き方が1箇所であることを固定する（§9.286 ⑦・§9.336）。
//!
//! 利用者の報告「更新履歴の<b>みたいなタグが出ているので修正をお願いします」。説明文は `esc()` を通してから画面へ入る（順番が逆だと、
//! マスタや更新履歴へ書いた字の中の HTML がそのまま効く）ので、**生の HTML タグを書くと字のまま画面に出る**——実測で `<b>` が186個、
//! `<code>` が29個並んでいた。書くほうの印は `**強調**` とバッククォート囲みの2つだけ、解くのは `WL.markup()` の1箇所。

use crate::kit::{head, read, root, rx, Net};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use wavelog_core::changelog::{is_dev, payload, version_in, HISTORY};

pub fn run(t: &mut Net) {
    let version = version_in(root()).unwrap_or_default();
    let log: Vec<Value> = serde_json::from_str(&read(HISTORY)).expect("更新履歴");
    let of = |e: &Value| e["version"].as_str().unwrap_or("").to_string();
    let notes: Vec<(String, &str)> =
        log.iter().flat_map(|e| e["notes"].as_array().into_iter().flatten().map(move |n| (of(e), n.as_str().unwrap_or("")))).collect();
    t.rec("更新履歴を読める", !log.is_empty() && !notes.is_empty(), format!("{}版 / {}件", log.len(), notes.len()));

    // 1. 生の HTML タグが無い。バッククォート囲みの中は**字として引用しているもの**なので数えない
    let (tag, code) = (rx(r"</?[a-zA-Z][a-zA-Z0-9]*(\s[^<>]*)?/?>"), rx(r"`[^`]*`"));
    let raw = |n: &str| {
        let quoted: Vec<(usize, usize)> = code.all(n).iter().map(|m| (m.start(), m.end())).collect();
        tag.all(n).iter().any(|m| !quoted.iter().any(|(a, b)| *a <= m.start() && m.end() <= *b))
    };
    let pick = |bad: &dyn Fn(&str) -> bool| -> Vec<String> {
        notes.iter().filter(|(_, n)| bad(n)).map(|(v, n)| format!("VER{v} {}", head(n, 60))).collect()
    };
    t.none("更新履歴の本文に生のHTMLタグが無い", &pick(&raw), 4);
    t.rec("注入: 生のタグは見つけ、引用したタグは見つけない", raw("これは<b>太字</b>") && !raw("`<b>`と書けば"), "");
    // 2. 印が閉じている（`**` が奇数個だと、強調がそこから先を全部飲み込む）
    t.none("強調・コードの印が閉じている", &pick(&|n| n.matches("**").count() % 2 + n.matches('`').count() % 2 > 0), 4);

    // 3. 先頭の版がアプリの版（§9.833）。書き足す場所を間違えると版が上がらないので、いちばん新しい数が先頭にあることを見る
    let first = log.first().map(of).unwrap_or_default();
    t.rec("アプリの版は更新履歴の先頭の版", rx(r"^\d+\.\d+\.\d+$").hit(&version) && first == version, format!("版={version} / 先頭={first}"));
    let number = |v: &str| v.split('.').map(|p| p.parse().unwrap_or(0)).collect::<Vec<u64>>();
    let newest = log.iter().map(of).max_by_key(|v| number(v)).unwrap_or_default();
    t.rec("先頭の版がいちばん新しい（足すのは先頭）", newest == version, format!("いちばん新しい={newest}"));
    let mut seen = BTreeSet::new();
    let dup: Vec<String> = log.iter().map(of).filter(|v| !seen.insert(v.clone())).collect();
    t.none("同じ版が2つ無い（レールの跳び先が決まらない）", &dup, 4);

    // 4. 印を解くのは1箇所
    let (base, list) = (read("static/js/core/base.js"), read("static/js/list/list-view.js"));
    t.rec("WL.markup() は先にエスケープしてから印を戻す", base.contains("WL.markup=t=>esc(t)"), "");
    t.rec("強調とコードの2つを解く", base.contains("<b>$1</b>") && base.contains("<code>$1</code>"), "");
    let maint = read("static/js/master/master-maint.js");
    let hint = rx(r"(?s)function hintHtml\(t\)\{(.*?)\n \}").first(&maint).map_or("", |m| m.g(1));
    t.rec("hintHtml() は WL.markup() へ委譲している", hint.contains("WL.markup(") && !hint.contains("<b>$1</b>"), head(hint.trim(), 80));
    t.rec("更新履歴も WL.markup() を通す", list.contains("WL.markup(n)"), "");

    // 5. 開発の記録の分け方（§9.336）。**宣言が無ければ利用者向け**（伏せる側へ倒すと、宣言を忘れた版が黙って現場から消える）
    let dev = log.iter().filter(|e| is_dev(e)).count();
    t.rec("開発の記録の版を分けられている", (5..log.len()).contains(&dev), format!("{dev} / 全{}版", log.len()));
    t.rec("宣言の無い版は利用者向けへ倒れる", !is_dev(&json!({"version": "x", "notes": ["a"]})), "");
    let loose: Vec<String> = log.iter().filter(|e| !e["dev"].is_null() && e["dev"] != true).map(of).collect();
    t.none("宣言は `\"dev\":true` の1つの書き方だけ", &loose, 4);
    // **不具合を直した版に付けていないこと。** 内部の話に見えても「直った」ことは利用者に見える変更
    // （2.206.0 は「作業スケジュールが開けない」、2.214.0 は「タブの中身が入れ替わる」を直した版）
    for (v, want) in [("2.206.0", false), ("2.214.0", false), ("2.218.0", true), ("2.217.0", true), ("2.216.0", true)] {
        let e = log.iter().find(|e| of(e) == v);
        let name = if want { "構造の改善）を開発の記録にしている" } else { "不具合修正）を開発の記録にしていない" };
        t.rec(&format!("VER{v}（{name}"), e.is_some_and(|e| is_dev(e) == want), "");
    }
    // 判定はサーバーの答えが持つ（画面が自分で判定し直さない）
    let answer = payload(&version, &log);
    t.rec("画面への答えが、版ごとの dev と開発の記録の数を持つ", answer["devCount"] == json!(dev), answer["devCount"].to_string());
    t.rec("画面のJSに判定を書き写していない", !list.contains("is_dev") && list.contains("e.dev"), "");
}
