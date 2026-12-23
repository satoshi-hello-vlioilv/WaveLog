//! 「同じことをする実装が複数あり、読む側はどれが効いているのか分からない」を機械的に見つける。
//!
//! - `既存の関数名 = function(){…}` の置き換え（被せ・全置換）: 元の定義を grep で辿っても最終的な実装に行き着かない。
//!   `load()` では「直したのに効いていない」が3回、`compactToleranceScale` では3ファイルが同じ関数を定義し、真ん中の1つは
//!   一度も実行されない死んだコードだった。§9.348・§9.352 で 0 になった。「あとに足す」は `WL.measureHooks.on`／
//!   `WL.listHooks.on*`、「前で断る」は `gate`、「丸ごと持つ」は `own` へ登録する——**1件も増やさない**
//! - 所要時間の書き方（§9.341）: 答えるのは `WL.duration` の1箇所（同じ数が画面をまたぐと「150分」「2時間30分」「2:30」だった）
//! - 公差の答え（§9.348）: `toleranceDetail` の定義は1つ、ほかは `WL.tolerance.register` へ
//! - 素の `alert()`／`confirm()`／`prompt()`（§9.342）: タブ全体を止め、見た目も Esc の効き方もそろわない

use crate::kit::{rx, screen_js, Net, Src};
use std::collections::BTreeSet;

/// 代入の何行前までを「退避」とみなすか。
const LOOKBACK: usize = 6;

/// 関数の置き換え1件。
struct Patch {
    at: String,
    function: String,
    /// 元を退避して呼ぶ形（被せ）か。違えば全置換
    wraps: bool,
}

/// `function 名(` で宣言されている関数名（＝置き換えられうる相手）。
fn declared(files: &[Src]) -> BTreeSet<String> {
    let r = rx(r"(?m)^\s*(?:async\s+)?function\s+([A-Za-z_$][\w$]*)\s*\(");
    files.iter().flat_map(|f| r.all(&f.text).iter().map(|m| m.g(1).to_string()).collect::<Vec<_>>()).collect()
}

fn patches(files: &[Src]) -> Vec<Patch> {
    let known = declared(files);
    // 行頭の `fn=function` と、`{const old=fn;fn=async function` のように行の途中で被せる形の両方
    let assign = rx(r"(?:^|[;{]\s*)(?:window\.)?([A-Za-z_$][\w$]*)\s*=\s*(?:async\s+)?function\b");
    let mut out = Vec::new();
    for f in files {
        let lines: Vec<&str> = f.text.split('\n').collect();
        for (i, line) in lines.iter().enumerate().filter(|(_, l)| !is_comment(l)) {
            // 宣言に無い名前への代入は、新しい名前を作っているだけ
            for m in assign.all(line).iter().filter(|m| known.contains(m.g(1))) {
                let function = m.g(1);
                let before = format!("{}\n{}", lines[i.saturating_sub(LOOKBACK)..i].join("\n"), &line[..m.start()]);
                let saved = rx(&format!(r"\b(?:const|let|var)\s+\w+\s*=\s*(?:typeof\s+)?{}\b", function.replace('$', r"\$")));
                out.push(Patch { at: format!("{}:{}", f.name(), i + 1), function: function.to_string(), wraps: saved.hit(&before) });
            }
        }
    }
    out
}

fn is_comment(line: &str) -> bool {
    ["//", "*", "/*"].iter().any(|h| line.trim_start().starts_with(h))
}

/// 所要時間を自前で組み立てている行（時と分の両方を書く所）。
fn durations(files: &[Src]) -> Vec<String> {
    let allow = [
        ("base.js", "durationText"),       // `WL.duration` の実装
        ("schedule-view.js", "fmtRelative"), // 「〜後」は所要時間ではなく到達点
        ("master-data.js", "clEvery"),     // 「30分ごと」は間隔
    ];
    let function = rx(r"^\s*(?:async\s+)?function\s+([A-Za-z_$][\w$]*)\s*\(");
    let hours = rx(r"\$\{[^}]*\}\s*時間");
    let point = rx(r#"時間[^`'"]{0,12}?(前|後|ごと|以内|以降)"#);
    let mut out = Vec::new();
    for f in files {
        let mut name = String::from("(無名)");
        for (i, line) in f.text.lines().enumerate() {
            if let Some(m) = function.first(line) {
                name = m.g(1).to_string();
            }
            // 片方だけの「過去8時間」「30分前」は窓の設定や時点であって、ここではない
            if !is_comment(line) && line.contains('分') && hours.hit(line) && !point.hit(line) && !allow.contains(&(f.name(), name.as_str())) {
                out.push(format!("{}:{} {name}", f.name(), i + 1));
            }
        }
    }
    out
}

/// 素のダイアログ。文章の中の言及（`prompt()` のように中身が空）は数えない——本物の呼び出しには必ず引数がある。
fn native_dialogs(files: &[Src]) -> Vec<String> {
    let call = rx(r"(?<![\w.$])(?:window\s*\.\s*)?(alert|confirm|prompt)\(\s*[^\s)]");
    let mut out = Vec::new();
    for f in files {
        let mut in_block = false;
        for (i, line) in f.text.lines().enumerate() {
            let head = line.trim_start();
            if in_block || head.starts_with("//") {
                in_block &= !line.contains("*/");
            } else if head.starts_with("/*") && !line.contains("*/") {
                in_block = true;
            } else if let Some(m) = call.first(line) {
                out.push(format!("{}:{} {}()", f.name(), i + 1, m.g(1)));
            }
        }
    }
    out
}

fn count(files: &[Src], pattern: &str) -> usize {
    let r = rx(pattern);
    files.iter().map(|f| r.all(&f.text).len()).sum()
}

fn told(found: &[Patch], wraps: bool) -> Vec<String> {
    found.iter().filter(|p| p.wraps == wraps).map(|p| format!("{} {}", p.at, p.function)).collect()
}

pub fn run(t: &mut Net) {
    let files = screen_js();
    let known = declared(&files).len();
    t.rec("前提: 宣言された関数を拾えている", known > 500, format!("{known}本"));
    let found = patches(&files);
    t.none("被せ（元を退避して呼ぶ）が1つも無い（登録表へ書く・§9.352）", &told(&found, true), 8);
    t.none("全置換が1つも無い（後から読まれた側が勝ち、前の物は死んだコードになる）", &told(&found, false), 8);
    t.none("所要時間の書き方は`WL.duration`の1箇所だけが組み立てている（§9.341）", &durations(&files), 10);

    let n = count(&files, r"(?m)^\s*(?:function toleranceDetail\b|toleranceDetail\s*=\s*function)");
    t.rec("`toleranceDetail` の定義は1つ（提供者は `WL.tolerance.register` で登録する・§9.348）", n == 1, format!("{n}箇所"));
    let n = count(&files, r"WL\.tolerance\.register\(");
    t.rec("公差の提供者が登録表に載っている", n >= 3, format!("{n}件"));
    t.none("素の alert()/confirm()/prompt() を呼んでいない（§9.342）", &native_dialogs(&files), 10);

    // ---- 網そのものが素通りしないこと ----
    let probe = [Src::probe(
        "function renderGrid(){}\nfunction selectTable(){}\nfunction optionFill(){}\nconst baseX=renderGrid;\nrenderGrid=function(){baseX()};\n\
         {const old=selectTable;selectTable=async function(t){return old(t)}}\n\n\n\n\n\noptionFill=function(){};\nnewName=function(){};\n",
    )];
    let got = patches(&probe);
    t.rec(
        "被せ（行頭・行の途中）と全置換を拾う（新しい名前への代入は数えない）",
        told(&got, true) == ["probe.js:5 renderGrid", "probe.js:6 selectTable"] && told(&got, false) == ["probe.js:12 optionFill"],
        [told(&got, true), told(&got, false)].concat().join(" / "),
    );
    let got = durations(&[Src::probe("function mine(m){return `${h}時間${m}分`}\nfunction ago(m){return `${h}時間前（${m}分）`}\n// `${h}時間${m}分`\n")]);
    t.rec("自前の所要時間を拾う（時点・説明文は数えない）", got == ["probe.js:1 mine"], got.join(" / "));
    let got = native_dialogs(&[Src::probe("/* confirm('a')\n confirm('b') */\nif(confirm('消す？'))x();\nwindow.alert(m);\nWL.confirm('c');confirmModal('d');\n// alert(1)\n")]);
    t.rec("素のダイアログを拾う（説明文・別の名前は数えない）", got == ["probe.js:3 confirm()", "probe.js:4 alert()"], got.join(" / "));
}
