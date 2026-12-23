//! 説明文に生のHTMLタグを書かない（§9.276 ④・利用者の報告「説明文に<b>タグが見えている」）。
//!
//! `hintHtml()` は**エスケープしてから** `**強調**` だけを `<b>` へ変える（§9.222 ⑧）。マスタへ入れた字の中の HTML を
//! 効かせないための順番なので変えられない。だから説明文へ生の `<b>` を書くと、画面に `<b>` という字がそのまま出る。
//!
//! 説明はマスタごと・欄ごとに散っていて、全部を開いて回る網では開き忘れた1つを見られない。ここは字を見るだけ。

use crate::kit::{rx, tree, Net};

/// 説明として画面に出る（`hintHtml()` か `esc()` を通る）鍵の始まり。
const STARTS: &str = r#"\b(?:hint|hintShort|more)\s*:\s*['"]"#;
const TAG: &str = r"</?[a-zA-Z][a-zA-Z0-9]*\s*/?>";

/// `hint:'…'` とその継続行（次の行が `+'…'`）。（行番号, 本文）
///
/// **継続行まで見る**——`more:` は3行に割って書いてあり、生のタグは2・3行目に居た（1行目だけ見る網は素通りする）。
/// 「行末が `+`」では拾えない（1行目を `'` で閉じてから、次の行の頭に `+` を書く）。
fn hint_lines(text: &str) -> Vec<(usize, &str)> {
    let starts = rx(STARTS);
    let mut inside = false;
    let mut on = |line: &str| {
        let cont = line.trim_start().starts_with("+'") || line.trim_start().starts_with("+\"");
        inside = starts.hit(line) || (inside && cont);
        inside
    };
    text.lines().enumerate().filter(|(_, l)| on(l)).map(|(i, l)| (i + 1, l)).collect()
}

fn tags(text: &str) -> Vec<(usize, String)> {
    let tag = rx(TAG);
    hint_lines(text).into_iter().flat_map(|(n, l)| tag.all(l).iter().map(|m| (n, m.g(0).to_string())).collect::<Vec<_>>()).collect()
}

pub fn run(t: &mut Net) {
    let files = tree("static/js/master", "js");
    let n: usize = files.iter().map(|f| hint_lines(&f.text).len()).sum();
    t.rec("前提: 説明文の行を実際に拾えている", n > 40, format!("{n}行"));
    let bad: Vec<String> = files.iter().flat_map(|f| tags(&f.text).into_iter().map(|(n, tag)| format!("{}:{n} {tag}", f.rel)).collect::<Vec<_>>()).collect();
    t.none("① 説明文に生のHTMLタグを書いていない（画面に字のまま出る）", &bad, 6);

    // ---- 網が素通りしないこと・誤検出しないこと ----
    let of = |text: &str| tags(text).into_iter().map(|(_, tag)| tag).collect::<Vec<_>>();
    let got = of("   hint:'これは<b>強調</b>です。',\n");
    t.rec("② 生のタグを入れれば捕まえる", got == ["<b>", "</b>"], got.join(" "));
    t.rec("② `**強調**`と不等号は捕まえない（誤検出しない）", of("   hint:'これは**強調**です。（1 < 2 の比較は素通しでよい）',\n").is_empty(), "");
    let sample = "   {k:'x',label:'y',\n    more:'1行目。'\n         +'2行目に<b>タグ</b>を書いた。'\n         +'3行目。'},\n   {k:'z'},\n";
    let lines: Vec<usize> = hint_lines(sample).into_iter().map(|(n, _)| n).collect();
    t.rec("③ 継続行（`+'…'`）まで読み、続きでない行は拾わない", lines == [2, 3, 4], format!("{lines:?}"));
    t.rec("③ 継続行の中のタグを捕まえる", of(sample) == ["<b>", "</b>"], of(sample).join(" "));
}
