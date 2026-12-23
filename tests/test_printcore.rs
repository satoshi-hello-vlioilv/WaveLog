//! 紙まわりの写しが増えていないこと（§9.332）。
//!
//! 印刷の入口は3つ＋判定書で、紙の性格は違ってよい。しかし「用紙の表／刷れる範囲／`@page` の中身／px→mm／下限つき比例配分／
//! 紙を出して `window.print()` する段取り」は同じもので、写しで散っていた。§9.252 では「片方だけ直さないこと」と書くしか
//! なかった——**注意書きは仕組みではない**（実際、比例配分の丸めは片方だけ直っていた）。
//!
//! `window.print()` を直に呼んでよいのは、共通核と**理由の書けるもの**だけ。
//! コメントと文字列は落としてから数える（説明文に `@page` と書いてあるだけで落ちる網は何も守らない）。

use crate::js_text::{bare, Strings};
use crate::kit::{read, rx, screen_js, Net, Src};

const CORE: &str = "print-core.js";

const ALLOW_PRINT: [(&str, &str); 3] = [
    ("quality-analysis.js", "品質データ分析の「印刷」（#qaPrint）——紙の割り付けを持たず、いま出ているグラフをそのまま刷る"),
    ("base.js", "「画面を印刷」の既定（WL.printCurrentView・§9.525）——画面が印刷を名乗らないときは、いま出ている画面をそのままブラウザの印刷へ"),
    ("report-dashboard.js", "§9.244のiframe印刷が使えなかったときの落とし先（刷れないより刷る）"),
];

/// 共通核だけが持つ物。`@page{size:` はテンプレート文字列の中に在るので、文字列を残して数える
/// （落とすと共通核ですら1件も当たらず、写しが増えても通る）。
const ONLY_CORE: [(&str, &str, Strings); 4] = [
    ("用紙の実寸を持つのは print-core.js だけ", r"w\s*:\s*210\b", Strings::Blank),
    ("@page を組み立てるのは print-core.js だけ", r"@page\{size:", Strings::Keep),
    ("px→mm の換算係数は print-core.js だけ", r"25\.4\s*/\s*96", Strings::Blank),
    ("下限つき比例配分の本体は print-core.js だけ", r"fixed\[i\]", Strings::Blank),
];

fn holders<'a>(files: &'a [Src], pattern: &str, strings: Strings) -> Vec<&'a str> {
    let r = rx(pattern);
    files.iter().filter(|f| r.hit(&bare(&f.text, strings))).map(Src::name).collect()
}

fn printers(files: &[Src]) -> Vec<&str> {
    holders(files, r"window\.print\(\)", Strings::Blank)
}

pub fn run(t: &mut Net) {
    let files = screen_js();
    for (name, pattern, strings) in ONLY_CORE {
        let got = holders(&files, pattern, strings);
        t.rec(name, got == [CORE], got.join(" / "));
    }
    let got = printers(&files);
    let known = |f: &str| f == CORE || ALLOW_PRINT.iter().any(|(a, _)| *a == f);
    let extra: Vec<String> = got.iter().filter(|f| !known(f)).map(|f| f.to_string()).collect();
    t.none("window.print() は共通核と理由付きの一覧だけ", &extra, 10);
    let stale: Vec<String> = ALLOW_PRINT.iter().filter(|(f, _)| !got.contains(f)).map(|(f, why)| format!("{f}（{why}）")).collect();
    t.none("一覧に腐った例外が残っていない", &stale, 10);

    let core = read("static/js/core/print-core.js");
    t.rec("WL.paper と WL.printCore を公開している", core.contains("WL.paper=") && core.contains("WL.printCore="), "");

    // ---- 網そのものが素通りしないこと・説明文では落ちないこと ----
    let count = |text: &str| {
        let probe = [Src::probe(text)];
        ONLY_CORE.iter().filter(|(_, p, s)| !holders(&probe, p, *s).is_empty()).count() + printers(&probe).len()
    };
    let copy = "const K=[{key:\"a4\",w:210,h:297}];\nconst MM=25.4/96;\nfunction r(k){return `@page{size:${k}mm}`}\nfunction s(a){const fixed=[];if(fixed[i])return a;return a}\nfunction p(){window.print()}\n";
    t.rec("網が写しを実際に数えている（5つとも）", count(copy) == 5, count(copy).to_string());
    let talk = "/* @page{size: と 25.4/96 と w:210 の話 */\n// window.print() のこと\nconst a=1;\n";
    t.rec("説明文に書いてあるだけでは数えない", count(talk) == 0, count(talk).to_string());
}
