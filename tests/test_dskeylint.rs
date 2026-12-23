//! データソースのキーを決め打ちしていないこと（§9.87）。
//!
//! データソースマスタの「キー」は利用者が自由に付けられる識別子で、画面から変えられる。コードに `SIKALOTNOW`／`SIKALOTDEF`
//! という字が埋め込まれていたため、既定から変えた端末で壊れた（左メニューに古いボタン・同じ名前が2つ・列が黙って消える・
//! 測定画面が開けない）。役割（作業／品質／その他）で見分けるようにしたあとも、人の grep は `!==` の形・`selectDb('…')` の形を
//! 取りこぼして再発した。**実行されるコードに現れるキーの字**だけを数える（コメントの説明は対象外）。

use crate::kit::{head, read, rx, screen_js, tree, Net, Src};

const KEYS: [&str; 2] = ["SIKALOTNOW", "SIKALOTDEF"];
/// 既定の2件の定義そのもの。
const HOME: &str = "desktop/core/src/datasource.rs";
/// 入力欄の例示の行。
const EXAMPLE: &str = r"例:\s*SIKALOT|例）|hint:";

/// コメント（`comment` に当たる所）を空白へ落としてから、キーの出てくる行を数える。
fn fixed_keys(files: &[Src], comment: &str) -> Vec<String> {
    let (comment, example) = (rx(comment), rx(EXAMPLE));
    let mut out = Vec::new();
    for f in files.iter().filter(|f| f.rel != HOME) {
        // 単体の試験は製品に入らない
        let text = f.text.split("#[cfg(test)]\nmod tests").next().unwrap_or_default();
        let mut code = text.as_bytes().to_vec();
        for m in comment.all(text) {
            code[m.start()..m.end()].iter_mut().filter(|b| **b != b'\n').for_each(|b| *b = b' ');
        }
        let code = String::from_utf8(code).expect("コメントを丸ごと空白にした字");
        let hit = |l: &str| KEYS.iter().any(|k| l.contains(k)) && !example.hit(l);
        out.extend(code.lines().enumerate().filter(|(_, l)| hit(l)).map(|(i, l)| format!("{}:{} {}", f.rel, i + 1, head(l.trim(), 80))));
    }
    out
}

const C_LIKE: &str = r"(?s)/\*.*?\*/|//[^\n]*";
const HTML: &str = r"(?s)<!--.*?-->";

pub fn run(t: &mut Net) {
    t.none("画面のコードがデータソースのキーを決め打ちしていない", &fixed_keys(&screen_js(), C_LIKE), 6);
    t.none("業務（Rust）のコードがデータソースのキーを決め打ちしていない", &fixed_keys(&tree("desktop/core/src", "rs"), C_LIKE), 6);
    t.none("HTMLがデータソースのキーを決め打ちしていない", &fixed_keys(&tree("templates", "html"), HTML), 6);

    // 判定の入口が消えると、また各所でキーを比べ始める
    t.rec("業務の側の判定の入口がある（役割から引く）", read(HOME).contains("PURPOSE_WORK"), "");
    let base = read("static/js/core/base.js");
    let doors = ["window.WL.dataSource=", "isWork:", "isQuality:", "workKey:"];
    t.rec("画面側の判定の入口がある（WL.dataSource）", doors.iter().all(|d| base.contains(d)), "");
    let list = read("static/js/list/list-view.js");
    t.rec("左メニューはカタログに無いボタンを消す", ["renderDbNav", "wanted.has", ".remove()"].iter().all(|d| list.contains(d)), "");

    let got = fixed_keys(&[Src::probe("/* SIKALOTNOW の話 */\nif(k!=='SIKALOTNOW')x();// SIKALOTDEF\nselectDb('SIKALOTDEF');\nhint:'例: SIKALOTNOW'\n")], C_LIKE);
    t.rec("網は比較・呼び出しの中のキーを捕まえる（コメントと例示は数えない）", got.len() == 2 && got[0].starts_with("probe.js:2 ") && got[1].starts_with("probe.js:3 "), got.join(" / "));
}
