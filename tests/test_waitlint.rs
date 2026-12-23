//! 固定待ちと、網の土台の写しを「増やさない」（§9.347・§9.451）。
//!
//! 固定待ち（`waitForTimeout(N)`）は速い画面では無駄に待ち、遅い画面では足りない（§9.102）。実測で **967箇所・792秒＝通し39分の34%**
//! あり、置き換え終わった今は理由の無い物が**0**。わざと待つ物は行に `固定待ち:` と理由を書く（`test_scsave` の4000ms＝遅らせた
//! 応答を待つ時間そのものが検証の材料）。ブラウザの起動（`chromium.launch(`）も土台の1箇所だけ——写しが多いほど、横断の変更が
//! 本数ぶんの問題になる。
//!
//! 黙って握りつぶす待ち（`waitFor…(…).catch(()=>{})`・§9.360）は時間切れを無かったことにするので、失敗が「古い値のまま比べて
//! 不一致」という**別の顔**で出る。全部が悪いわけではない（「出ないことを確かめる待ち」は正しい）ので、本ごとの上限で増やさない。

use crate::js_text::{bare, Strings};
use crate::kit::{dir, line_at, read, rx, screen_js, Net, Src};
use crate::ratchet::Counts;
use std::collections::{BTreeMap, BTreeSet};

const MARK: &str = "固定待ち:";
const FIXED: &str = r"waitForTimeout\(\s*\d+\s*\)";
const SILENT: &str = r"(?s)waitFor(?:Function|Selector)\((?:[^()]|\([^()]*\))*\)\s*\.catch\(\s*\(\s*\)\s*=>\s*\{\s*\}\s*\)";
/// `waitForFunction` の述語が Promise を返す形（§9.376）。Playwright は返された Promise を**待たない**——それ自体が真なので、
/// その場で抜ける（3秒後にだけ真になる述語が82msで成立した）。判定は何も見ていないのに緑になるので、上限で許さず0件にする。
/// サーバーへ聞き直す待ちは `tests/lib/wait.js` の `poll()` で置く。
const PROMISE: &str = concat!(
    r"waitForFunction\(\s*(?:async|(?:\([^()]*\)|[A-Za-z_$][\w$]*)\s*=>\s*(?:",
    r"fetch\(|new\s+Promise|[A-Za-z_$][\w$.]*\s*\([^()]*\)\s*\.then))"
);
/// 画面の JS が名前空間（`WL.<領域>`）で公開する面。素の名前で呼ぶと `ReferenceError` になる（§9.359）。
const FACES: [(&str, &str); 5] = [
    ("measure/records-store.js", "records"),
    ("core/base.js", "base"),
    ("list/list-view.js", "list"),
    ("measure/measure-input.js", "measureInput"),
    ("measure/measure-view.js", "measureView"),
];

/// 当たった行（`本:行`）。理由の印のある行は数えない。
fn fixed(f: &Src) -> Vec<String> {
    let wait = rx(FIXED);
    let bad = f.text.lines().enumerate().filter(|(_, l)| !l.contains(MARK) && wait.hit(l));
    bad.map(|(i, _)| format!("{}:{}", f.name(), i + 1)).collect()
}

fn promises(f: &Src) -> Vec<String> {
    let code = bare(&f.text, Strings::Keep);
    rx(PROMISE).all(&code).iter().map(|m| format!("{}:{}", f.name(), line_at(&code, m.start()))).collect()
}

/// 調べるための一時的な細工の残り（§9.432 ⑤）。画面を撮る細工は在ってよいが、**指定が無い環境では1行も動かない**こと。
fn leftovers(f: &Src) -> Vec<String> {
    let guarded = rx(r"if\s*\(\s*process\.env\.WAVELOG_SHOT").hit(&f.text);
    let probe = f.text.contains("/*PROBE*/").then_some("調べ用の印が残っている");
    let shot = (f.text.contains("WAVELOG_SHOT") && !guarded).then_some("撮る細工に囲いが無い");
    probe.into_iter().chain(shot).map(|why| format!("{} {why}", f.name())).collect()
}

/// `WL.<領域>` にだけ載っている名前。**実物から作る**——手で並べた一覧は、面が増えた日から黙って穴になる。
/// `window.X=X` で素の名前としても公開している物と、同名の局所変数と見分けの付かない短い名前（`get`・`api` 等）は除く。
fn faces() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (file, key) in FACES {
        let src = read(&format!("static/js/{file}"));
        let body = rx(&format!(r"(?s)WL\.{key}\s*=\s*\{{(.*?)\n\}}")).first(&src).unwrap_or_else(|| panic!("{file} の面が読めません")).g(1);
        out.extend(rx(r"(?<![\w$.])([A-Za-z_$][\w$]*)(?=\s*[,:}\n])").all(body).iter().map(|m| m.g(1).to_string()));
    }
    let open = rx(r"window\.([A-Za-z_$][\w$]*)\s*=");
    for f in screen_js() {
        open.all(&f.text).iter().for_each(|m| {
            out.remove(m.g(1));
        });
    }
    out.retain(|n| n.len() >= 4);
    out
}

/// 素の名前での呼び出し（自分で宣言した同名は除く）。`catch` が握ると、後片付けが何もしないまま緑になる。
fn bare_calls(f: &Src, faces: &BTreeSet<String>) -> Vec<String> {
    let code = bare(&f.text, Strings::Keep);
    let mut own: BTreeSet<&str> = rx(r"(?:function|const|let|var)\s+([A-Za-z_$][\w$]*)").all(&code).iter().map(|m| m.g(1)).collect();
    own.extend(rx(r"\{([^{}\n]*)\}\s*=\s*require").all(&code).iter().flat_map(|m| m.g(1).split(',').map(str::trim)));
    let calls = rx(r"(?<![\w$.])([A-Za-z_$][\w$]*)\s*\(").all(&code);
    let bad = calls.iter().filter(|m| faces.contains(m.g(1)) && !own.contains(m.g(1)));
    bad.map(|m| format!("{}:{} {}", f.name(), line_at(&code, m.start()), m.g(1))).collect()
}

pub fn run(t: &mut Net) {
    let nets: Vec<Src> = dir("tests", "js").into_iter().filter(|f| f.name().starts_with("test_")).collect();
    let all = |find: &dyn Fn(&Src) -> Vec<String>| -> Vec<String> { nets.iter().flat_map(find).collect() };
    t.rec("見る本がある", nets.len() >= 100, format!("{}本", nets.len()));

    t.none("理由の無い固定待ちは0（残すなら行に「固定待ち:」と理由を書く・§9.451）", &all(&fixed), 8);
    // 印の書き方が変わると黙って全部が数から外れるので、印のある行が実在することも見る
    let wait = rx(FIXED);
    let marked = nets.iter().flat_map(|f| f.text.lines()).filter(|l| l.contains(MARK) && wait.hit(l)).count();
    t.rec("「固定待ち:」と理由を書いた行だけが数から外れる", marked >= 1, format!("{marked}行"));
    let probe = Src::probe("await page.waitForTimeout(1234);\nawait page.waitForTimeout(5); // 固定待ち: 印の例\n");
    t.rec("注入: 固定待ちを数え、印の行は数えない", fixed(&probe) == ["probe.js:1"], "");

    let start = "chromium.launch(";
    t.none(
        "ブラウザを起動するのは土台（tests/lib/harness.js）の1箇所だけ（本は run() を使う）",
        &all(&|f| f.text.contains(start).then(|| f.name().to_string()).into_iter().collect()),
        8,
    );
    t.rec("前提: 土台がブラウザを起動している", read("tests/lib/harness.js").contains(start), "");

    let silent = rx(SILENT);
    let mut now = Counts::new();
    for (f, n) in nets.iter().map(|f| (f, silent.all(&f.text).len() as u64)).filter(|(_, n)| *n > 0) {
        now.insert(f.name().into(), BTreeMap::from([("黙る待ち".into(), n)]));
    }
    t.ratchet("時間切れを握りつぶす待ちが、本ごとの上限を超えていない", "test_waitlint", "wait_baseline.json", &now);

    t.none("調べるための細工は指定があるときだけ動く（印も残さない）", &all(&leftovers), 6);
    let probe = Src::probe("/*PROBE*/ await page.screenshot({path:process.env.WAVELOG_SHOT+'/x.png'});");
    t.rec("注入: 残った印と、囲いの無い撮る細工を数える", leftovers(&probe).len() == 2, "");

    t.none("`waitForFunction`の述語がPromiseを返していない（返すと即座に抜ける・§9.376）", &all(&promises), 8);
    let probe = Src::probe(
        "await page.waitForFunction(()=>fetch('/x').then(r=>r.ok),null,{timeout:1});\n\
         await page.waitForFunction(()=>document.body.children.length>0);\n",
    );
    t.rec("注入: Promiseを返す述語だけを数える", promises(&probe) == ["probe.js:1"], "");

    let faces = faces();
    t.rec("名前空間の面を実物から数えられる", faces.len() >= 50, format!("{}個", faces.len()));
    t.none("網が素の名前で画面の関数を呼んでいない（呼ぶと ReferenceError・§9.359）", &all(&|f| bare_calls(f, &faces)), 6);
    let one = faces.first().expect("面の名前");
    let probe = Src::probe(&format!("/* {one}() は説明文なので数えない */\nawait {one}([1]);\nWL.x.{one}();\n"));
    t.rec("注入: 素の呼び出しだけを数える", bare_calls(&probe, &faces) == [format!("probe.js:2 {one}")], "");
}
