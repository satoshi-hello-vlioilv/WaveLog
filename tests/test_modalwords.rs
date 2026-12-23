//! 窓の言葉の見張り（§9.604）。
//!
//! 窓（`confirmModal`／`alertModal`／`promptModal`）は呼び出しが150か所あり、画面の網で全部を開いて回るのは遅く、
//! **開き忘れた1つは永久に見られない**。字を読むだけの網で、新しい呼び出しを足した瞬間から見張る:
//!
//! - ① 英字の小見出し（`eyebrow:'DELETE ALL'`）を渡さない——小見出しは**いる画面の名前**（`whereName()`）が既定
//! - ② 確かめる窓は**決めるボタンの字**（`confirmLabel`・何が起きるかの動詞）を必ず渡す（前は45か所が「OK」だった）
//! - ③ 窓の土台の既定値に英字を戻さない（`base.js`）
//! - ④ 画面の小見出しに大文字の英字の札を書かない
//! - ⑥ 同じ操作は同じ言葉: 削除の決めるボタンは「削除する」、やめる側は既定の「キャンセル」
//! - ⑦ 保存していない変更を捨てるかを聞く窓は `WL.mm.confirmDiscard()` の1つ

use crate::js_text::calls;
use crate::kit::{read, rx, screen_js, Net, Src};

const WINDOWS: [&str; 3] = ["confirmModal", "alertModal", "promptModal"];

/// 窓の呼び出しの全部: (場所, 窓の名前, 引数の字)
fn windows(files: &[Src]) -> Vec<(String, &'static str, &str)> {
    let pairs = files.iter().flat_map(|f| WINDOWS.map(|w| (f, w)));
    pairs.flat_map(|(f, w)| calls(&f.text, w).into_iter().map(move |(line, arg)| (format!("{}:{line}", f.rel), w, arg))).collect()
}

fn english(files: &[Src]) -> Vec<String> {
    let eng = rx(r#"eyebrow\s*:\s*['"`]([A-Z][A-Z0-9 &/()-]{2,})['"`]"#);
    windows(files).iter().flat_map(|(at, _, arg)| eng.all(arg).iter().map(|m| format!("{at} {}", m.g(1))).collect::<Vec<_>>()).collect()
}

fn no_label(files: &[Src]) -> Vec<String> {
    let label = rx(r"confirmLabel\s*:");
    // 土台の中の受け渡し（`{...o,…}` や `o`）は呼ぶ側の字をそのまま運ぶので数えない
    let passed_on = |arg: &str| arg.trim().starts_with('o') || arg.trim().starts_with("{...o");
    windows(files).into_iter().filter(|(_, w, arg)| *w == "confirmModal" && !label.hit(arg) && !passed_on(arg)).map(|(at, ..)| at).collect()
}

/// 同じ操作の言い換え（窓の呼び出しの中だけを見る。ほかの字の「消す」は数えない）
fn synonyms(files: &[Src]) -> Vec<String> {
    let odd = [
        (rx(r#"confirmLabel\s*:\s*['"`]消す['"`]"#), "削除の決めるボタンは「削除する」"),
        (rx(r#"cancelLabel\s*:\s*['"`]やめる['"`]"#), "やめる側は既定の「キャンセル」"),
    ];
    windows(files).iter().flat_map(|(at, _, arg)| odd.iter().filter(|(r, _)| r.hit(arg)).map(|(_, why)| format!("{at} {why}")).collect::<Vec<_>>()).collect()
}

fn discards(files: &[Src]) -> Vec<String> {
    let own = rx(r#"confirmLabel\s*:\s*['"`][^'"`]*捨て"#);
    windows(files).into_iter().filter(|(_, w, arg)| *w == "confirmModal" && own.hit(arg)).map(|(at, ..)| at).collect()
}

fn capitals(files: &[Src]) -> Vec<String> {
    let upper = rx(r"<(small|span|b)[^>]*>([A-Z][A-Z0-9 &/()-]{4,})</\1>");
    files.iter().flat_map(|f| upper.all(&f.text).iter().map(|m| format!("{} {}", f.name(), m.g(2))).collect::<Vec<_>>()).collect()
}

pub fn run(t: &mut Net) {
    let mut files = screen_js();
    let n = windows(&files).len();
    t.rec("前提: 窓の呼び出しを実際に拾えている", n > 120, format!("{n} か所"));
    t.none("① 英字の小見出しを渡さない（小見出しはいる画面の名前）", &english(&files), 6);
    t.none("② 確かめる窓は決めるボタンの字（動詞）を必ず渡す（「OK」にしない）", &no_label(&files), 8);

    let base = read("static/js/core/base.js");
    let old = ["'CONFIRMATION'", "'NOTICE'", "'INPUT'"];
    t.rec("③ 土台の既定の小見出しはいる画面の名前（英字の決まり文句を戻さない）", base.contains("function whereName(") && !old.iter().any(|w| base.contains(w)), "");
    t.rec("③ 1行入力の「やめる」の既定は「キャンセル」（ほかの窓と同じ字）", base.contains("cancelLabel:o.cancelLabel||'キャンセル'"), "");

    t.none("⑥ 同じ操作は同じ言葉（削除は「削除する」・やめる側は「キャンセル」）", &synonyms(&files), 6);
    let own = discards(&files);
    let home = "static/js/master/master-maint.js";
    t.rec(
        "⑦ 捨てるかを聞く窓は confirmDiscard() の1つ（ほかの呼び出しは捨てるボタンを書かない）",
        own.len() == 1 && own[0].starts_with(&format!("{home}:")) && read(home).contains("function confirmDiscard("),
        own.join(" / "),
    );
    files.push(Src { rel: "templates/index.html".into(), text: read("templates/index.html") });
    t.none("④ 画面の小見出しに大文字の英字の札を書かない", &capitals(&files), 6);

    // ---- ⑤ 網が素通りしないこと（欠陥を食わせて捕まえる） ----
    let probe = [Src::probe(
        "confirmModal({title:'x',eyebrow:'DELETE ALL'});\nconfirmModal('消しますか？');\nconfirmModal({message:'y',confirmLabel:'消す'});\nalertModal({eyebrow:'NOTICE',message:'z'});\n",
    )];
    let got = english(&probe);
    t.rec("⑤ 英字の小見出しを入れれば捕まえる（2つ）", got.len() == 2, got.join(" / "));
    let got = no_label(&probe);
    t.rec(
        "⑤ 決めるボタンの字が無い確かめる窓を捕まえる（1・2行目の2つ・字のある窓とお知らせは数えない）",
        got == ["probe.js:1", "probe.js:2"],
        got.join(" / "),
    );
    let got = synonyms(&[Src::probe("confirmModal({message:'a',confirmLabel:'消す',cancelLabel:'やめる'});\nconfirmModal({message:'b',confirmLabel:'削除する'});\n")]);
    t.rec("⑤ 言い換えを入れれば捕まえる（1行目の2つ・「削除する」は数えない）", got.len() == 2 && got.iter().all(|x| x.starts_with("probe.js:1 ")), got.join(" / "));
    let got = discards(&[Src::probe("confirmModal({title:'x',confirmLabel:'捨てて移る'});\n")]);
    t.rec("⑤ 自前の「捨てる」窓を入れれば捕まえる", got == ["probe.js:1"], got.join(" / "));
    let got = capitals(&[Src::probe("<small class=\"x\">CONFIRMATION</small><b>A4</b>")]);
    t.rec("⑤ 大文字の英字の札を入れれば捕まえる（短い記号は数えない）", got == ["probe.js CONFIRMATION"], got.join(" / "));
}
