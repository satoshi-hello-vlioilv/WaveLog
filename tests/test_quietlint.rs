//! 「黙って捨てる」を0件に固定する（§9.328）。
//!
//! `catch(e){}` は**何が起きても誰にも見えない**。§9.190 で「`.catch(()=>{})` が403を握り潰し、鍵が外れる不具合に
//! 誰も気づけなかった」が起きている。捨てること自体は正しい場面が多いので禁じない。要求するのは**なぜ捨ててよいのかを
//! 1行書くこと**だけで、書けば `WL.quiet` が `console.debug` へ残す。理由の空文字は数える。
//!
//! 対象は `static/js` だけ（網の中の見送りは製品の挙動ではない）。Rust の側は失敗が `Result` で届き、捨てると clippy が言う。

use crate::js_text::{bare, Strings};
use crate::kit::{read, rx, screen_js, Net, Src};

fn silent(files: &[Src]) -> Vec<String> {
    let empty_catch = rx(r"catch\s*(?:\(\s*[A-Za-z_$][\w$]*\s*\))?\s*\{\s*\}");
    let empty_then = rx(r"\.catch\(\s*\(\s*[A-Za-z_$]?[\w$]*\s*\)\s*=>\s*\{\s*\}\s*\)");
    // 理由の空文字（`quiet('')`・`quiet.note(" ")`）。中身は生の字で見る（落とした字ではどの理由も空に見える）
    let blank_why = rx(r#"\bquiet(?:\.note)?\(\s*(['"])\s*\1"#);
    let mut out = Vec::new();
    for f in files {
        // 本体の有無は字句を落としてから見る: 中身がコメントだけの catch は、読む人には理由が見えても実行時には何も残らない
        for (i, (code, raw)) in bare(&f.text, Strings::Blank).lines().zip(f.text.lines()).enumerate() {
            let kinds = [(&empty_catch, code, "空のcatch"), (&empty_then, code, ".catch(()=>{})"), (&blank_why, raw, "理由が空")];
            out.extend(kinds.iter().filter(|(r, text, _)| r.hit(text)).map(|(.., why)| format!("{}:{} {why}", f.rel, i + 1)));
        }
    }
    out
}

pub fn run(t: &mut Net) {
    let files = screen_js();
    t.rec("対象のJSが集まっている", files.len() > 20, files.len().to_string());
    t.none("JS: 空のcatch・`.catch(()=>{})`・理由の空が無い", &silent(&files), 20);

    let base = read("static/js/core/base.js");
    t.rec("WL.quiet が base.js に在る（`WL.quiet(理由)`と`WL.quiet.note`）", base.contains("WL.quiet=") && base.contains("f.note=note"), "");

    let got = silent(&[Src::probe(
        "function f(){try{g()}catch(e){}\nh().catch(()=>{});\ntry{g()}catch(e){WL.quiet.note(\"\",e)}\ntry{g()}catch(e){/* 中身はコメントだけ */}\n\
         /* 説明文の中の catch(e){} は数えない */\ns.replace(/'/g,'');try{g()}catch(e){}\ntry{g()}catch(e){WL.quiet.note(\"理由あり\",e)}}\n",
    )]);
    let want = ["probe.js:1 空のcatch", "probe.js:2 .catch(()=>{})", "probe.js:3 理由が空", "probe.js:4 空のcatch", "probe.js:6 空のcatch"];
    t.rec("網は欠陥を数える（空catch・捨て手・理由の空・コメントだけ・正規表現の後ろの5件。説明文の中の引用は数えない）", got == want, got.join(" / "));
}
