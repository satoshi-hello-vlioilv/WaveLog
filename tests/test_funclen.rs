//! 長い関数を「増やさない」（§9.522）。
//!
//! 1つの関数が数百行あると、途中の1行を直すにも全体の局所変数を頭に置くことになる。80行を超える関数について、ファイルごとの
//! **本数**と**超過行数の合計**（各関数の「行数−80」）を `tests/fixtures/funclen_baseline.json` に固定し、下げる方向だけ動かす。
//! 関数の名前や行番号では固定しない（上に1行足しただけで落ちる網は、直す人を止めるだけになる）。
//!
//! 数え方は eslint の `max-lines-per-function`。ファイルを丸ごと包む IIFE は数えない。空行と説明の行も数える。

use crate::eslint::{Eslint, Finding};
use crate::kit::{root, rx, Net};
use crate::ratchet::Counts;

const LIMIT: u64 = 80;

/// 長い関数1本。
struct Long {
    rel: String,
    line: u64,
    name: String,
    lines: u64,
}

fn long(found: Vec<Finding>) -> Vec<Long> {
    let (name, lines) = (rx(r"^(.*?) has too many lines"), rx(r"\((\d+)\)"));
    let one = |f: Finding| Long {
        name: name.first(&f.message).map_or("?".into(), |m| m.g(1).to_string()),
        lines: lines.first(&f.message).and_then(|m| m.g(1).parse().ok()).expect("行数の入った知らせ"),
        rel: f.rel,
        line: f.line,
    };
    found.into_iter().filter(|f| f.rule == "max-lines-per-function").map(one).collect()
}

pub fn run(t: &mut Net) {
    let eslint = Eslint::find();
    t.rec("eslint がある（無いと JS を数えられない・黙って通さない）", eslint.is_some(), eslint.as_ref().map_or("npm i -g eslint（v9以上）".into(), Eslint::path));
    let Some(eslint) = eslint else { return };
    let rule = format!(r#"{{"max-lines-per-function":["warn",{{"max":{LIMIT},"IIFEs":false}}]}}"#);

    let mut found = long(eslint.run(&["--rule", &rule, "static/js"]));
    let mut now = Counts::new();
    for f in &found {
        let file = now.entry(f.rel.clone()).or_default();
        *file.entry("本数".into()).or_default() += 1;
        *file.entry("超過行数".into()).or_default() += f.lines - LIMIT;
    }
    t.rec("数える相手がいる（網が空振りしていない）", now.len() >= 10, format!("{}ファイル", now.len()));
    t.ratchet(&format!("{LIMIT}行を超える関数がファイルごとの上限を超えていない（本数・超過行数とも・増えたら落ちる）"), "test_funclen", "funclen_baseline.json", &now);

    let body: String = (0..LIMIT + 5).map(|i| format!(" x+={i};\n")).collect();
    let js = format!("(function(){{\nfunction longOne(){{\n let x=0;\n{body} return x;\n}}\nwindow.zzLong=longOne;\n}})();\n");
    let got = long(eslint.run_in(root(), &["--rule", &rule, "--stdin", "--stdin-filename", "static/js/_funclen_probe.js"], Some(&js)));
    let names: Vec<&str> = got.iter().map(|f| f.name.as_str()).collect();
    t.rec("網そのものが素通りしない（長い関数を1本数え、包んだ IIFE は数えない）", names == ["Function 'longOne'"], names.join(" / "));

    found.sort_by_key(|f| std::cmp::Reverse(f.lines));
    let top: Vec<String> = found.iter().take(8).map(|f| format!("{}（{}:{}）{}行", f.name, f.rel, f.line, f.lines)).collect();
    println!("  残っている上位: {}", top.join(", "));
}
