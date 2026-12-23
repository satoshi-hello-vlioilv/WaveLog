//! JS の標準の lint（eslint）を網にする（§9.326）。規則は `eslint.config.mjs` の1箇所（網とエディタが同じ物を見る）。
//!
//! 自前の網（`test_patchlint`）は「別ファイルからの置き換え」だけを見ており、**同じファイルの中で同じ関数を2度定義する**形は
//! 素通りしていた（`fmtMin` の先の定義は一度も実行されない死んだコードだった）。固定するのは2つ:
//!
//! 1. `error` の規則（二重定義・到達しない文・呼んでいるのに無い名前）が **0件**
//! 2. `warn` の規則がファイルごとに今の件数を超えない（`tests/fixtures/eslint_baseline.json`・下げる方向だけ）
//!
//! eslint が無ければ**落とす**（黙って通さない）。入れ方は `npm i -g eslint`（v9以上）。

use crate::eslint::{Eslint, Finding};
use crate::kit::{read, Net};
use crate::ratchet::Counts;

const CAPPED: [&str; 2] = ["no-unused-vars", "no-empty"];

fn errors(found: &[Finding]) -> Vec<String> {
    found.iter().filter(|f| f.error).map(|f| format!("{}:{} {} {}", f.rel, f.line, f.rule, f.message)).collect()
}

/// 試しの置き場（本物の `static/js` へは書かない・§9.504）で1本を見て、当たった `error` の規則の名前を返す。
/// `eslint.config.mjs` は、名前の表を隣の `static/js` の実物から作るので、一緒に写す。
fn probe(eslint: &Eslint, files: &[(&str, &str)], target: &str) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("wl_eslint_{}_{target}", std::process::id()));
    std::fs::create_dir_all(dir.join("static/js")).expect("試しの置き場");
    std::fs::write(dir.join("eslint.config.mjs"), read("eslint.config.mjs")).expect("規則の写し");
    files.iter().for_each(|(name, text)| std::fs::write(dir.join("static/js").join(name), text).expect("試しの1本"));
    let found = eslint.run_in(&dir, &[&format!("static/js/{target}")], None);
    let _ = std::fs::remove_dir_all(&dir); // 一時の置き場。消せなくても次の回と混ざらない（番号つき）
    found.into_iter().filter(|f| f.error).map(|f| f.rule).collect()
}

pub fn run(t: &mut Net) {
    let eslint = Eslint::find();
    t.rec("eslint が使える（無ければ npm i -g eslint）", eslint.is_some(), "");
    let Some(eslint) = eslint else { return };

    let found = eslint.run(&["static/js", "tests"]);
    t.none("'error' の規則（二重定義・到達しない文・危ない書き方）が0件", &errors(&found), 20);
    let mut now = Counts::new();
    for f in found.iter().filter(|f| CAPPED.contains(&f.rule.as_str())) {
        *now.entry(f.rel.clone()).or_default().entry(f.rule.clone()).or_default() += 1;
    }
    t.ratchet("'warn' の規則がファイルごとの上限を超えていない（増えたら落ちる）", "test_eslint", "eslint_baseline.json", &now);

    let got = probe(&eslint, &[("twice.js", "function a(){return 1}\nfunction a(){return 2}\na();\n")], "twice.js");
    t.rec("網そのものが素通りしない（二重定義を no-redeclare で数える）", got == ["no-redeclare"], got.join(" / "));
    // 名前の表は実物から作るので、IIFE で閉じた瞬間にその名前は表から外れ、外から呼んでいれば出る（§9.354）
    let wrapped = ("wrapped.js", "(function(){\nfunction zzInside(){return 1}\nzzInside();\n})();\n");
    let got = probe(&eslint, &[wrapped, ("outside.js", "function zzOutside(){ return zzInside() }\nzzOutside();\n")], "outside.js");
    t.rec("閉じたファイルの中身を外から呼んだら no-undef で落ちる", got == ["no-undef"], got.join(" / "));
    let open = ("open.js", "function zzInside(){return 1}\nzzInside();\n");
    let got = probe(&eslint, &[open, ("caller.js", "function zzOutside(){ return zzInside() }\nzzOutside();\n")], "caller.js");
    t.rec("閉じていないファイルの関数を呼ぶのは数えない（誤検出しない）", got.is_empty(), got.join(" / "));
}
