//! ファイル間の「契約面」を増やさない。
//!
//! 画面の JS は、順に読み込む1つの名前空間で動く。`window.X = …` や素のグローバル関数が増えるほど、どのファイルが
//! どのファイルに依存しているかが読み取れず、公開し忘れが**例外にならず機能だけ静かに欠ける**（`typeof x==='function'` の
//! 「あれば使う」が素通しになる）。新しく公開するものは `WL.*` へ——を、ここで機械が見る。
//!
//! - `window.X=` の数は現在値で固定し、増えたら落ちる。`WL.*` は増えてよい側なので数えない
//! - 素のグローバル関数は、**新しいファイル**が作らないことだけを見る
//! - 画面の共有状態 `S` の鍵は base.js の1つのリテラルだけが決める（§9.327・綴り違いが静かに新しい鍵になっていた）

use crate::kit::{dir, read, rx, screen_js, Net, Src};
use std::collections::{BTreeMap, BTreeSet};

/// `window.*` への公開の現在値。**増やさない。減ったら下げる。** 上げてよいのは「閉じた結果として公開を宣言した」ときだけ
/// （§9.359 で base.js を閉じたとき 63→79、§9.368 で 78）。
const WINDOW_LIMIT: usize = 78;

/// 前から在るファイル（素のグローバル関数を持っていてよい）。
const LEGACY: [&str; 19] = [
    "access-mode.js",
    "base.js",
    "calendar-view.js",
    "defect-locator.js",
    "filters.js",
    "list-columns.js",
    "list-rules.js",
    "list-view.js",
    "lot-split.js",
    "master-maint.js",
    "measure-input.js",
    "measure-progress.js",
    "measure-tolerance.js",
    "measure-view.js",
    "measure-worklog.js",
    "quality-analysis.js",
    "records-store.js",
    "report-dashboard.js",
    "schedule-view.js",
];

/// `pattern` の1つ目の組に当たった名前の集まり（重なりなし）。
fn names(text: &str, pattern: &str) -> BTreeSet<String> {
    rx(pattern).all(text).iter().map(|m| m.g(1).to_string()).collect()
}

/// `window.X=` で公開している名前。`window.WL=window.WL||{}` は名前空間そのものの用意なので数えない。
fn published(f: &Src) -> BTreeSet<String> {
    let mut got = names(&f.text, r"\bwindow\.([A-Za-z_$][\w$]*)\s*=(?!=)");
    got.remove("WL");
    got
}

/// 行頭（桁0）の `function 名(`。字下げされた宣言は、包んだファイルの中の入れ子なのでグローバルではない。
fn global_functions(f: &Src) -> BTreeSet<String> {
    names(&f.text, r"(?m)^(?:async\s+)?function\s+([A-Za-z_$][\w$]*)\s*\(")
}

/// 即時関数で丸ごと包んであるか。
fn wrapped(f: &Src) -> bool {
    f.text.contains("(function(") && f.text.trim_end().ends_with(");")
}

/// `S` の宣言された鍵（base.js の `S={` から `}` まで）。
fn declared_keys(base: &str) -> BTreeSet<String> {
    let body = rx(r"(?s)\bS\s*=\s*\{(.*?)\}\s*;").first(base).map(|m| m.g(1).to_string()).unwrap_or_default();
    names(&body, r"(?m)(?:^|[{,])\s*([A-Za-z_$][A-Za-z0-9_$]*)\s*:")
}

/// 触っている鍵 → ファイル。鍵はASCIIだけ（コメントの日本語を鍵に数えない）。
fn used_keys(files: &[Src]) -> BTreeMap<String, Vec<&str>> {
    // `const S=M0.sheet` という**別の局所変数**が1つある（紙の1枚ぶん）。その関数の中だけ読み飛ばす
    let sheet = rx(r"(?s)const S=M0\.sheet.*?\n\s*\}");
    let mut used = BTreeMap::<String, Vec<&str>>::new();
    for f in files {
        let mut text = f.text.clone();
        for m in sheet.all(&f.text).iter().rev() {
            text.replace_range(m.start()..m.end(), "");
        }
        for key in names(&text, r"\bS\.([A-Za-z_$][A-Za-z0-9_$]*)") {
            used.entry(key).or_default().push(f.name());
        }
    }
    used
}

fn shared_state(t: &mut Net, screen: &[Src]) {
    let base = read("static/js/core/base.js");
    let declared = declared_keys(&base);
    let nets = dir("tests", "js");
    let used = [used_keys(screen), used_keys(&nets)];
    let stray: Vec<String> = used.iter().flatten().filter(|(k, _)| !declared.contains(*k)).map(|(k, v)| format!("{k}({})", v.join("/"))).collect();
    t.rec("前提: `S` の鍵の宣言を読めている", declared.len() >= 10, format!("{}つ", declared.len()));
    t.none("`S` の鍵は base.js の宣言に全部載っている（後付け0件）", &stray, 20);
    let idle: Vec<String> = declared.iter().filter(|k| used.iter().all(|u| !u.contains_key(*k))).cloned().collect();
    t.none("宣言だけで誰も触らない鍵が無い", &idle, 20);
    t.rec("`S` は Object.seal で後付けを断っている", base.contains("Object.seal(S)"), "");
    let dynamic = rx(r"\bS\[");
    let found: Vec<String> = screen.iter().chain(&nets).filter(|f| dynamic.hit(&f.text)).map(|f| f.name().to_string()).collect();
    t.none("`S[...]` の動的な鍵で宣言をすり抜けていない", &found, 20);
}

/// 新しいファイル（`LEGACY` に無い物）の約束に外れた物。
fn newcomer_faults(files: &[Src]) -> [Vec<String>; 2] {
    let new = || files.iter().filter(|f| !LEGACY.contains(&f.name()));
    let globals = new().map(|f| (f, global_functions(f))).filter(|(_, g)| !g.is_empty());
    [
        globals.map(|(f, g)| format!("{}: {}", f.name(), g.into_iter().take(4).collect::<Vec<_>>().join(", "))).collect(),
        new().filter(|f| !wrapped(f)).map(|f| f.name().to_string()).collect(),
    ]
}

pub fn run(t: &mut Net) {
    let files = screen_js();
    t.rec("画面側のJSを読めている", files.len() >= 15, format!("{}ファイル", files.len()));
    shared_state(t, &files);

    let total: usize = files.iter().map(|f| published(f).len()).sum();
    t.rec(&format!("`window.*` への公開が増えていない（上限 {WINDOW_LIMIT}）"), total <= WINDOW_LIMIT, format!("{total}件"));
    if total > WINDOW_LIMIT {
        files.iter().map(|f| (f, published(f))).filter(|(_, p)| !p.is_empty()).for_each(|(f, p)| println!("      {}: {}", f.name(), p.into_iter().collect::<Vec<_>>().join(", ")));
    }
    t.rec("上限が実態から離れていない（減ったら上限も下げる）", total + 3 >= WINDOW_LIMIT, format!("{total} / 上限 {WINDOW_LIMIT}"));
    let spaces: BTreeSet<String> = files.iter().flat_map(|f| names(&f.text, r"\bWL\.([A-Za-z_$][\w$]*)\s*=(?!=)")).collect();
    t.rec("`WL.*` の名前空間が使われている", spaces.len() >= 20, format!("{}件", spaces.len()));

    let [globals, naked] = newcomer_faults(&files);
    t.none("新しいJSファイルは素のグローバル関数を作っていない", &globals, 10);
    // 字下げした行頭の宣言は上の数え方をすり抜けるので、包んであることも求めて両方で塞ぐ
    t.none("新しいJSファイルは即時関数で包んでいる", &naked, 10);

    // 足したのに読み込まれない・消したのに残っている、はどちらも静かに壊れる（一覧は templates/bundle.list の [js]）
    let list = read("templates/bundle.list");
    let listed = names(list.split_once("[js]").map_or("", |(_, js)| js), r"(?m)^([a-z0-9-]+/[a-z0-9-]+\.js)");
    let on_disk: BTreeSet<String> = files.iter().map(|f| f.rel.trim_start_matches("static/js/").to_string()).collect();
    t.none("読み込み一覧に無いJSファイルが転がっていない", &on_disk.difference(&listed).cloned().collect::<Vec<_>>(), 10);
    t.none("読み込み一覧のファイルが実在する", &listed.difference(&on_disk).cloned().collect::<Vec<_>>(), 10);

    let probe = [Src::probe("window.WL=window.WL||{};\nwindow.zz=1;\nif(window.yy==2)f();\nfunction zzGlobal(){}\n function inner(){}\nS.zzKey=1;\n")];
    let keys = used_keys(&probe);
    t.rec("網は公開・素のグローバル関数・後付けの鍵を数える（比較と名前空間の用意は数えない）", published(&probe[0]) == BTreeSet::from(["zz".into()]) && keys.keys().eq(["zzKey"]), "");
    t.rec("網は、包んでいない新しいファイルを捕まえる", newcomer_faults(&probe) == [vec!["probe.js: zzGlobal".to_string()], vec!["probe.js".to_string()]], "");
}
