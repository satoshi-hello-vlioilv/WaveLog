//! CSS の「優先順位の決め方」と、見た目の値をトークンから選ぶ約束を固定する。
//!
//! このアプリの CSS は長く「ファイルの末尾に書いた方が勝つ」が事実上の優先順位だった。詳細度が同点のまま同じプロパティを二重指定
//! している箇所が実測で2403件あり、新機能を末尾へ足すたびに既存のどこかが静かに変わっていた（実例: 実績カレンダーの2択で選択中が
//! 薄く見えた）。VER1.83.0 で `@layer` へ移し、優先順位はレイヤ順だけで決めることにした。その約束が破られていないかを見る。

use crate::css::{Decl, Rule, Sheet};
use crate::kit::{names, read, root, rx, screen_js, tree, Net, Rx, Src};
use crate::ratchet::Counts;
use std::collections::{BTreeMap, BTreeSet};
use wavelog_core::bundle;

/// component から layout を更に切り出すことは、いまはしていない。一度試したが `.right-pane.layout-mother .work-tabs{display:none}`
/// のような「部品を器で絞り込んだ」規則まで器側と見なし、隠れていたタブが出た（45画面中20枚が相違）。
/// 切り出すならセレクタの主語（右端）で判定し、1件ずつ画面で確かめること。
const LAYERS: [&str; 8] = ["reset", "tokens", "base", "component", "state", "mode", "print", "utility"];

/// 役割の決まった汎用のトークン。行の色 `--rs-*`・意匠の `--look-*`・出どころ `--origin-*` は、色が近くても意味が違うので入れない。
const GENERAL: &str = "--surface-2 --surface-3 --bg --card-bg --card-border --line --line-soft --line-mid --line-strong --ink --ink-2 --muted \
    --teal --teal-dark --teal-soft --pale --teal-ink --teal-tint --danger --danger-bg --danger-border --invalid --invalid-bg \
    --success --success-bg --success-border --warn-bg --warn-fg --warn-border";

/// 選ばれた札の束ねた型（§9.353）。増やすときは `90-state.css` と**両方**へ書く（片方だけだと網が緩む）。
const BUNDLED: [&str; 9] = [
    "background:var(--teal);border-color:var(--teal);color:#fff",
    "background:var(--teal);color:#fff",
    "background:var(--teal);border-color:var(--teal)",
    "background:var(--nav);border-color:var(--nav);color:#fff",
    "background:var(--nav);color:#fff",
    "background:var(--pale);border-color:var(--teal);color:var(--teal-dark)",
    "background:var(--pale);border-color:var(--teal)",
    "color:#fff",
    "color:var(--teal-dark)",
];

/// 束ねない族（§9.353 追補）。**値が同じでも、束ねると規則の位置が変わる**——component 層で「後ろの規則に上書きされる」前提だった
/// 物が、state 層へ移ると上書きされなくなる。カスタム色（`--opf-hue` 等）で塗り分ける族がそれで、実際にカードの地が別の色になった。
const NOT_BUNDLED: [&str; 7] = [".opf-", ".op-btint", ".op-look-", ".fc-alert-color", ".sc-row-cat", ".sc-row-line", ".col-head-menu"];

/// 1枚ぶんの欠陥を数える関数を、全部の CSS に当てる（`ファイル: 欠陥`）。
fn all(sheets: &[Sheet], find: impl Fn(&Sheet) -> Vec<String>) -> Vec<String> {
    sheets.iter().flat_map(|s| find(s).into_iter().map(|x| format!("{}: {x}", s.name)).collect::<Vec<_>>()).collect()
}

/// 宣言のうち条件に当たる物（`セレクタ 値`）。
fn pick(s: &Sheet, bad: impl Fn(&Rule, &Decl) -> bool) -> Vec<String> {
    s.decls().filter(|(r, d)| bad(r, d)).map(|(r, d)| format!("{} {}", r.tail(), d.value)).collect()
}

// ---------------------------------------------------------------- 色
const COLOR: &str = r"#[0-9a-fA-F]{3,8}\b|\brgba?\([^)]*\)|\bhsla?\([^)]*\)";

/// トークン定義（`--x:`）でない宣言の中の色リテラル。白は数えない。
fn colors(s: &Sheet) -> Vec<(String, String)> {
    let color = rx(COLOR);
    let used = s.decls().filter(|(_, d)| !d.prop.starts_with("--"));
    used.flat_map(|(r, d)| color.all(&d.value).iter().map(|m| (r.tail(), m.g(0).to_string())).collect::<Vec<_>>())
        .filter(|(_, c)| !["#fff", "#ffffff"].contains(&c.to_lowercase().as_str()))
        .collect()
}

/// `#rgb`・`#rrggbb` → 赤・緑・青（0〜255）。透明度つきは `None`。
fn rgb(hex: &str) -> Option<[f64; 3]> {
    let h = hex.strip_prefix('#')?;
    let h: String = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect() } else { h.into() };
    let at = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok().map(f64::from);
    (h.len() == 6).then(|| Some([at(0)?, at(2)?, at(4)?]))?
}

/// 赤・緑・青 → L*a*b*。色差 ΔE（CIE76）はこの距離。
fn lab(c: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = c.map(|u| u / 255.0).map(|u| if u > 0.04045 { ((u + 0.055) / 1.055f64).powf(2.4) } else { u / 12.92 });
    let f = |t: f64| if t > 0.008856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 };
    let x = f((r * 0.4124 + g * 0.3576 + b * 0.1805) / 0.95047);
    let y = f(r * 0.2126 + g * 0.7152 + b * 0.0722);
    let z = f((r * 0.0193 + g * 0.1192 + b * 0.9505) / 1.08883);
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

/// 役割のトークンと見分けられない色（ΔE<2）をリテラルで書いた所（§9.572）。
fn near_tokens(s: &Sheet, tokens: &BTreeMap<String, [f64; 3]>) -> Vec<String> {
    let far = |a: &[f64; 3], b: &[f64; 3]| a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f64>().sqrt();
    let near = |(sel, c): (String, String)| {
        let at = lab(rgb(&c)?);
        let (d, name) = tokens.iter().map(|(t, v)| (far(&at, v), t)).min_by(|a, b| a.0.total_cmp(&b.0))?;
        (d < 2.0).then(|| format!("{sel} {c}≈{name}（ΔE{d:.1}）"))
    };
    colors(s).into_iter().filter_map(near).collect()
}

/// 字の灰色を直書きした所（§9.564）。紙・濃い地・使えない状態は別の決まり。
fn grays(s: &Sheet) -> Vec<String> {
    const SKIP: [&str; 7] = [":disabled", "::placeholder", ".nav-group-label", ".os-", ".df-", ".rp-page", ".rp-stat"];
    pick(s, |r, d| {
        let Some(c @ [red, green, blue]) = rgb(&d.value).filter(|_| d.prop == "color" && !SKIP.iter().any(|x| r.sel.contains(x))) else {
            return false;
        };
        let (max, min) = (c.into_iter().fold(0.0, f64::max), c.into_iter().fold(255.0, f64::min));
        max - min <= 45.0 && blue >= red && green >= red - 4.0 && lab(c)[0] < 70.0
    })
}

// ---------------------------------------------------------------- 重ね（同じセレクタ・同じプロパティ）
/// 見た目を決める宣言を（セレクタ・レイヤ・プロパティ）で束ねる。結合子なしのセレクタだけ（同じ詳細度）。
/// `@media`・`@container` の中は「幅で上書きする」ための意図した重ねなので除く。値は（ファイル, 値）。
fn stacked(sheets: &[&Sheet]) -> BTreeMap<(String, String, String), BTreeSet<(String, String)>> {
    let plain = rx(r"^([.#][\w-]+)+$");
    let mut out: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
    for s in sheets {
        for (r, d) in s.decls().filter(|(r, _)| !r.is_in("@media") && !r.is_in("@container")) {
            for sel in r.sel.split(',').map(str::trim).filter(|p| plain.hit(p)) {
                let key = (sel.to_string(), r.layer().to_string(), d.prop.clone());
                out.entry(key).or_default().insert((s.name.clone(), d.value.clone()));
            }
        }
    }
    out
}

/// 2つのファイルが同じ物を宣言した所（後に読まれる側だけが効き、先の側は死んだ写しになる・§9.324 R6）。
fn two_files(sheets: &[&Sheet]) -> Vec<String> {
    let files = |v: &BTreeSet<(String, String)>| v.iter().map(|(f, _)| f.clone()).collect::<BTreeSet<_>>();
    let dup = stacked(sheets).into_iter().map(|((sel, _, p), v)| (sel, p, files(&v))).filter(|(.., f)| f.len() > 1);
    dup.map(|(sel, p, f)| format!("{sel} {p}（{}）", f.into_iter().collect::<Vec<_>>().join("・"))).collect()
}

/// 1つのファイルの中で、違う値を2度書いた所（前の規則は黙って死ぬ・§9.573）。
fn twice(s: &Sheet) -> Vec<String> {
    stacked(&[s]).into_iter().filter(|(_, v)| v.len() > 1).map(|((sel, _, p), _)| format!("{sel} {p}")).collect()
}

// ---------------------------------------------------------------- 役割のトークン
/// 選ばれた札の規則（セレクタ, 並べ直した宣言）。
fn chosen(s: &Sheet) -> Vec<(&Rule, String)> {
    let on = rx(r#"\.(?:active|is-active|is-on|is-selected|current|selected)\b|\[aria-selected="?true"?\]"#);
    let set = |r: &Rule| r.decls.iter().map(|d| format!("{}:{}", d.prop, d.value)).collect::<BTreeSet<_>>();
    s.rules.iter().filter(|r| on.hit(&r.sel)).map(|r| (r, set(r).into_iter().collect::<Vec<_>>().join(";"))).collect()
}

/// 束ねた型と同じ見た目を持つ規則のセレクタ（束ねない族は除く）。
fn like_bundled(s: &Sheet) -> Vec<String> {
    let own = |r: &Rule| r.sel.split(',').any(|p| NOT_BUNDLED.iter().any(|x| p.trim().starts_with(x)));
    chosen(s).into_iter().filter(|(r, d)| BUNDLED.contains(&d.as_str()) && !own(r)).map(|(r, _)| r.sel.clone()).collect()
}

fn weights(s: &Sheet) -> Vec<String> {
    let ok = rx(r"^(var\(--fw-(body|ui|strong)\)|inherit|normal)$");
    pick(s, |_, d| d.prop == "font-weight" && !ok.hit(&d.value))
}

/// `box-shadow` の値を、括弧の外の `,` で分ける。
fn layers_of(value: &str) -> Vec<&str> {
    let mut deep = 0;
    let cut = |c: char| {
        deep += i32::from(c == '(') - i32::from(c == ')');
        c == ',' && deep == 0
    };
    value.split(cut).map(str::trim).collect()
}

/// 浮きの影を字面で書いた所・焦点の輪が二重の輪でない所（§9.569）。`@keyframes` の中は絵なので見ない。
fn shadows(s: &Sheet) -> Vec<String> {
    let (color, num) = (rx(r"rgba?\([^)]*\)|color-mix\(.*\)|#[0-9a-fA-F]+"), rx(r"(-?[\d.]+)(?:px)?(?=[\s,]|$)"));
    let floats = |part: &str| {
        let skip = color.all(part).iter().map(|m| (m.start(), m.end())).collect::<Vec<_>>();
        let nums = num.all(part);
        let sizes: Vec<&str> = nums.iter().filter(|m| !skip.iter().any(|(a, b)| (a..b).contains(&&m.start()))).map(|m| m.g(1)).collect();
        !part.contains("inset") && !part.starts_with("var(") && sizes.get(2).and_then(|n| n.parse::<f64>().ok()).is_some_and(|blur| blur > 0.0)
    };
    pick(s, |r, d| {
        let ring = r.sel.contains(":focus") && d.value.starts_with("0 0 0 ") && !d.value.contains("var(--ring-w)");
        d.prop == "box-shadow" && !r.is_in("@keyframes") && (ring || layers_of(&d.value).into_iter().any(floats))
    })
}

/// 使えない・外した物の透明度を字面で書いた所（§9.570）。動き（`@keyframes`）・掴んでいる物は見ない。
fn opacities(s: &Sheet) -> Vec<String> {
    let off = rx(r#":disabled|\[disabled\]|aria-disabled="true"|\.is-off\b|\.is-disabled\b|-dead\b|-locked\b|view-mode"#);
    let held = rx("drag|ghost|col-resize");
    pick(s, |r, d| {
        let watched = d.prop == "opacity" && !r.is_in("@keyframes") && off.hit(&r.sel) && !held.hit(&r.sel);
        watched && !["0", "1", "var(--op-disabled)"].contains(&d.value.as_str())
    })
}

/// 定義の無いトークンを使った所（§9.569）。代わりの値を持つ `var(--x,…)` は数えない。
fn undefined(sheets: &[Sheet], others: &[Src]) -> Vec<String> {
    let set = |r: &Rx, text: &str| r.all(text).iter().map(|m| m.g(1).to_string()).collect::<Vec<_>>();
    let (used, defined, given) = (rx(r"var\(\s*(--[\w-]+)\s*\)"), rx(r"(--[\w-]+)\s*:"), rx(r#"setProperty\(\s*['"`](--[\w-]+)"#));
    let mut known: BTreeSet<String> = sheets.iter().flat_map(|s| set(&defined, &s.bare)).collect();
    known.extend(others.iter().flat_map(|f| [set(&defined, &f.text), set(&given, &f.text)].concat()));
    sheets.iter().flat_map(|s| set(&used, &s.bare)).filter(|t| !known.contains(t)).collect::<BTreeSet<_>>().into_iter().collect()
}

/// 形を名乗っているのに CSS が1つも無い部品（§9.858）。①同じ頭（`lh-…`）の名前を3つ以上使い、その頭の規則が1つも無い
/// ②絵（`<svg class="…">`）の名前に規則が無い（絵は大きさの規則が無いと器いっぱいに広がる）。
fn unstyled(sheets: &[Sheet], pages: &[Src]) -> Vec<String> {
    let set = |r: &Rx, text: &str| r.all(text).iter().map(|m| m.g(1).to_string()).collect::<Vec<_>>();
    let head = |name: &str| name.split_once('-').map(|(h, _)| h.to_string());
    let (in_css, in_page, icon) = (rx(r"\.([A-Za-z][\w-]*)"), rx(r#"class="([\w -]+)["$]"#), rx(r#"<svg class="([\w -]+)""#));
    let known: BTreeSet<String> = sheets.iter().flat_map(|s| set(&in_css, &s.bare)).collect();
    let heads: BTreeSet<String> = known.iter().filter_map(|n| head(n)).collect();
    let mut out = vec![];
    for f in pages {
        let mut parts: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for name in set(&in_page, &f.text).iter().flat_map(|x| x.split_whitespace()) {
            if let Some(h) = head(name).filter(|h| !heads.contains(h)) {
                parts.entry(h).or_default().insert(name.to_string());
            }
        }
        out.extend(parts.iter().filter(|(_, n)| n.len() >= 3).map(|(h, n)| format!("{} {h}-（{}個）", f.rel, n.len())));
        let bare = |x: &String| !x.split_whitespace().any(|n| known.contains(n));
        out.extend(set(&icon, &f.text).iter().filter(|x| bare(x)).map(|x| format!("{} svg.{x}", f.rel)));
    }
    out
}

// ---------------------------------------------------------------- 確かめる
/// レイヤ——並び・綴り・外に書いた規則・コメントの閉じ方。
fn layers(t: &mut Net, sheets: &[Sheet]) {
    let line = sheets[0].top.iter().find(|p| p.starts_with("@layer") && p.contains(',')).cloned().unwrap_or_default();
    let got: Vec<&str> = line.trim_start_matches("@layer").split(',').map(str::trim).collect();
    t.rec("レイヤの並びを1箇所で宣言し、順序が設計どおり", got == LAYERS, got.join(" → "));
    let again = |s: &Sheet| s.top.iter().filter(|p| p.starts_with("@layer") && p.contains(',')).cloned().collect();
    t.none("レイヤの並びを宣言しているのは 00-base.css だけ", &all(&sheets[1..], again), 4);
    // **宣言に無い名前を書くと「全部の後ろ」の別レイヤになる**——`!important` より静かで強い。`72-bladeset.css` が `@layer components`
    // （複数形）と書いており、刃組画面では「選ばれた札の見た目」が1つも効いていなかった（§9.427・利用者の報告「ONOFFが読み取れません」）
    let used = |s: &Sheet| -> BTreeSet<String> { s.rules.iter().map(|r| r.layer().to_string()).filter(|l| !l.is_empty()).collect() };
    let odd = |s: &Sheet| used(s).into_iter().filter(|l| !LAYERS.contains(&l.as_str())).collect();
    t.none("使っているレイヤ名が宣言した並びの中にある（綴り違いは全部の後ろへ回る）", &all(sheets, odd), 4);
    let present: BTreeSet<String> = sheets.iter().flat_map(used).collect();
    let empty: Vec<String> = LAYERS.iter().filter(|l| !present.contains(**l)).map(|l| l.to_string()).collect();
    t.none("宣言した全レイヤに中身がある", &empty, 8);
    // レイヤの外に書かれた規則は**全レイヤに勝つ**ので、1本でもあると「レイヤ順で決まる」という前提が崩れる
    let outside = |s: &Sheet| s.top.iter().filter(|p| !p.starts_with("@layer") && !p.starts_with("@charset")).cloned().collect();
    t.none("レイヤの外に書かれたルールが無い", &all(sheets, outside), 5);
    t.none("!important が1つも無い", &sheets.iter().flat_map(|s| s.lines(&s.bare, |l| l.contains("!important"))).collect::<Vec<_>>(), 6);
    // 強調の `**…**` の直後が `/` だと**そこでコメントが閉じ**、すぐ後ろの規則ごと消える。除いたあとでは検出できないので生の字で見る
    t.none(
        "コメントの中に `**/` が無い（そこで閉じてルールが消える）",
        &sheets.iter().flat_map(|s| s.lines(&s.raw, |l| l.contains("**/"))).collect::<Vec<_>>(),
        4,
    );
    t.none("コメントを外したCSSに散文が残っていない（早く閉じたコメントが無い）", &sheets.iter().flat_map(prose).collect::<Vec<_>>(), 4);
    let leak = Sheet::probe("/* `.rp-*/.df-*` の話。 */\n.a{content:\"変更。\"}\n.op-look-既定{color:red}");
    t.rec("早く閉じたコメントの見張りは同じ形を数える（字の中身・日本語のクラス名は数えない）", prose(&leak).len() == 1, "");
}

/// コメントを外した CSS に残った散文（§9.237）。`.rp-*/.df-*` のような綴りでコメントが早く閉じ、`--radius-xs:4px;` が捨てられて
/// **12ファイル128箇所の角丸が全部0**になっていた。**綴りを増やして追いかけない**——残るのは CSS の構文だけのはずなので、日本語の
/// 「約物」が残っていれば散文が漏れている（クラス名には日本語を使うことがあるので、文字そのものでは見ない）。
fn prose(s: &Sheet) -> Vec<String> {
    let (quoted, marks) = (rx(r#""[^"]*"|'[^']*'"#), rx("[。、「」（）]|——"));
    s.lines(&s.bare, |l| {
        let strings: Vec<(usize, usize)> = quoted.all(l).iter().map(|m| (m.start(), m.end())).collect();
        marks.all(l).iter().any(|m| !strings.iter().any(|(a, b)| (*a..*b).contains(&m.start())))
    })
}

/// 画面の JS・雛形の側の約束と、読み込みの並び。
fn loading(t: &mut Net, order: &[String], boot: &[String]) {
    // インラインはどのレイヤより強いので、CSS の側から打ち消せなくなる（`!important` が生まれる元凶）。計算の結果はカスタムプロパティで渡す
    let ban = rx(r"\.style\.(background|backgroundColor|color|fontSize|display|transform)\s*=");
    let allowed = "static/js/master/master-maint.js"; // display の切り替えだけ。hidden 属性へ移すのは別途
    let inline = |f: &Src| -> Vec<String> {
        f.text.split('\n').enumerate().filter(|(_, l)| ban.hit(l)).map(|(i, _)| format!("{}:{}", f.rel, i + 1)).collect()
    };
    let bad: Vec<String> = screen_js().iter().filter(|f| f.rel != allowed).flat_map(inline).collect();
    t.none("JSが見た目のプロパティをインラインで直書きしていない", &bad, 6);
    t.rec("帳票の拡大率は--rp-scaleで渡している", read("static/js/report/report-dashboard.js").contains("--rp-scale"), "");

    // 分けた CSS は Rust がまとめて返す（<link> を分けた数だけ並べると往復が増え、起動直後の一覧取得と競合した。実測で網が13件落ちた）
    let html = read("templates/index.html");
    t.rec(
        "CSSはまとめて2本で読み込む（起動用と本体）",
        html.contains("href=\"/css/boot.css?t=") && html.contains("href=\"/css/app.css?t=") && !html.contains("filename='css/"),
        "",
    );
    // 起動用は「最初の描画で起動オーバーレイを出す」ための最小限。ここへ画面の CSS を足すと、また白い画面が戻る（§9.86）
    t.rec("起動用CSSは最小限（トークンと起動オーバーレイだけ）", boot == ["00-base.css", "95-boot.css"], boot.join(" / "));
    t.rec("本体CSSは描画をブロックしない形で読み込む", html.contains("id=\"appCss\"") && html.contains("media=\"print\""), "");
    let on_disk: Vec<String> = names("static/css").into_iter().filter(|n| n.ends_with(".css")).collect();
    let mut listed = order.to_vec();
    listed.sort();
    t.rec("static/css の中身と読み込み一覧が一致している", on_disk == listed, format!("{}枚", on_disk.len()));
    t.rec("分割前の app.css は残っていない", !root().join("static/app.css").exists(), "");
}

/// 寸法——文字の大きさ・角丸・役割ごとの寸法の置き場。
fn sizes(t: &mut Net, sheets: &[Sheet]) {
    // 紙（rp-=帳票／df-=異常位置判定／sp-=作業予定表／os-=操業データ表）は表示サイズの倍率へ追随させない（紙の行数が変わる）
    let (paper, px, some) = (rx(r"\.(rp|df|sp|os)-|ui-size-swatch"), rx(r"^[0-9.]+px"), rx("[0-9]"));
    let fs = |s: &Sheet| pick(s, |r, d| d.prop == "font-size" && px.hit(&d.value) && !paper.hit(&r.sel));
    t.none("文字サイズのリテラルpxは印刷物とサイズ見本だけ", &all(sheets, fs), 5);
    // 文字サイズはトークンにしたのに「揃って見えない」原因は箱の側だった（実測で角丸28種・高さ15種・横余白11種・§9.71）
    let tokens = "--radius-xs --radius-sm --radius-md --radius-lg --radius-pill --radius-round --ctl-pad-x-xs --ctl-pad-x-sm --ctl-pad-x";
    let has = |t: &str| sheets.iter().any(|s| s.decls().any(|(_, d)| d.prop == t));
    let missing: Vec<String> = tokens.split(' ').filter(|x| !has(x)).map(String::from).collect();
    t.none("箱のスケール（角丸・コントロール余白）のトークンが揃っている", &missing, 9);
    // 紙の中の部品だけは用紙の割り付けのため px 固定が正しい（紙の外に置いた組み換えの帯 `.rp-arrange-*` はトークンを使う）
    let on_paper = rx(
        r"\.(rp|df)-(page|report|section|field|dim|grade|info|note|wide|product|label|defect|strip|table|head|answer|foot|print|block|blocks|ghost)",
    );
    let zero = rx(r"^0(\s|$)");
    let radius = |s: &Sheet| {
        pick(s, |r, d| {
            let literal = some.hit(&d.value) && !zero.hit(&d.value) && !d.value.contains("var(--radius");
            d.prop == "border-radius" && literal && !on_paper.hit(&r.sel)
        })
    };
    t.none("角丸のリテラルpxは帳票だけ", &all(sheets, radius), 5);
    let raw = |w: &str| sheets.iter().any(|s| s.raw.contains(w));
    t.rec("役割ごとの寸法を1箇所で決めるブロックがある", raw("0. 役割ごとの寸法") && raw("文字の役割（見出し・要約・バッジ）"), "");
}

/// 重ね——同じセレクタの同じプロパティを2度書かない。
fn stacks(t: &mut Net, sheets: &[Sheet]) {
    // 直したつもりの1行が効かない（`.work-time-item`）、別の画面の枠が漏れる（`.cl-search`）を実際に踏んだ。15件あった
    let every: Vec<&Sheet> = sheets.iter().collect();
    t.none("同じセレクタの同じプロパティを2ファイルが宣言していない（後勝ちで片方が死ぬ）", &two_files(&every), 6);
    let extra = Sheet::probe("@layer component{.mm-btn-primary{font-weight:800}}");
    let found = two_files(&[&every[..], &[&extra]].concat());
    t.rec("見張りは同じ形を注ぎ込むと数える", found.len() == 1 && found[0].starts_with(".mm-btn-primary "), found.join(" / "));
    // 刃マスタの頭が縦書きに崩れたのは、`.bk-mini`（頭の小さな欄）を後から端数の図の名前にも使ったため（§9.573）。前からの重ねは上限で固める
    ratchet(t, sheets, "同じファイル・同じレイヤで同じセレクタのプロパティを違う値で重ねていない", "重ね", "css_selfdup_baseline.json", twice);
    let probe = Sheet::probe(
        "@layer component{.bk-mini{display:inline-flex;gap:4px}\n.bk-fracmap{display:grid}\n\
         .bk-mini{display:grid;grid-template-columns:repeat(20,1fr)}}\n@media (max-width:900px){.bk-fracmap{display:block}}",
    );
    t.rec("重ねの見張りは同じ形を数える（`@media` の中は数えない）", twice(&probe) == [".bk-mini display"], twice(&probe).join(" / "));
}

/// ファイルごとの上限と比べ、超えたファイルは中身も言う。
fn ratchet(t: &mut Net, sheets: &[Sheet], name: &str, kind: &str, fixture: &str, find: impl Fn(&Sheet) -> Vec<String>) {
    let found: Vec<(&Sheet, Vec<String>)> = sheets.iter().map(|s| (s, find(s))).filter(|(_, f)| !f.is_empty()).collect();
    let now: Counts = found.iter().map(|(s, f)| (s.name.clone(), BTreeMap::from([(kind.to_string(), f.len() as u64)]))).collect();
    let over = t.ratchet(&format!("{name}（ファイルごとの上限を超えない）"), "test_csslint", fixture, &now);
    for (s, f) in found.iter().filter(|(s, _)| over.iter().any(|o| o.starts_with(&format!("{} ", s.name)))) {
        println!("  {}: {}", s.name, f.join(" / "));
    }
}

/// 色——リテラルを増やさない・トークンと見分けられない色を書かない・字の灰色は3段。
fn paints(t: &mut Net, sheets: &[Sheet]) {
    // 色リテラルが実測 1,517（398種）あった。398種は「同じ意味に違う色」が混ざっていることの現れ（§9.350）
    let list = |s: &Sheet| colors(s).into_iter().map(|(sel, c)| format!("{sel} {c}")).collect();
    ratchet(t, sheets, "色のリテラルを増やしていない", "色", "color_baseline.json", list);
    let probe = Sheet::probe(".a{color:#60747b;--x:#173842;background:#fff;border:1px solid rgba(0,0,0,.2)} /* #123456 */");
    t.rec("色の見張りは同じ形を注ぎ込むと数える（トークン行・白・コメントは数えない）", colors(&probe).len() == 2, "");
    let own = rx(r"^var\(--([a-z0-9-]+)\)$");
    let loops = |s: &Sheet| pick(s, |_, d| own.first(&d.value).is_some_and(|m| d.prop == format!("--{}", m.g(1))));
    t.none("トークンが自分自身を参照していない（循環でトークンが無効になる。置換の道具が実際に作った）", &all(sheets, loops), 4);

    // 同じ役目に「ほとんど同じ別の色」（#075e67／#0c5d67／#0b5e68…）が散ると、1つ直しても残りがずれる（§9.572）
    let mut tokens = BTreeMap::new();
    for (_, d) in sheets[0].decls().filter(|(_, d)| GENERAL.split_whitespace().any(|g| g == d.prop)) {
        if let Some(c) = rgb(&d.value) {
            tokens.entry(d.prop.clone()).or_insert_with(|| lab(c));
        }
    }
    let missing: Vec<String> = GENERAL.split_whitespace().filter(|g| !tokens.contains_key(*g)).map(String::from).collect();
    t.none("汎用のトークンが揃っている（見張りの物差し）", &missing, 10);
    t.none("役割のトークンと見分けられない色（ΔE<2）をリテラルで書いていない（§9.572）", &all(sheets, |s| near_tokens(s, &tokens)), 6);
    let probe = Sheet::probe(".a{color:#0c5d67;--x:#075e67;background:#fff;border-color:#ff00ff}");
    t.rec("見分けられない色の見張りは同じ形を注ぎ込むと数える（定義行・白・遠い色は数えない）", near_tokens(&probe, &tokens).len() == 1, "");

    // 直書きの灰色は約45種あり、`--ink-2` と `--ink-3` は明るさが5しか違わず、`--ink-soft` は白地で 3.4:1 だった
    t.none("字の灰色は3段のトークン（--ink／--ink-2／--muted）から選ぶ（§9.564）", &all(sheets, grays), 6);
    let probe = Sheet::probe(".x{color:#526970}.y{color:var(--muted)}.z:disabled{color:#888}");
    t.rec("灰色の見張りは同じ形を注ぎ込むと数える", grays(&probe) == [".x #526970"], grays(&probe).join(" / "));
    let old = |s: &Sheet| pick(s, |_, d| d.value.contains("var(--ink-3)") || d.value.contains("var(--ink-soft)"));
    t.none("まとめた灰色のトークン（--ink-3／--ink-soft）を使っていない", &all(sheets, old), 6);
}

/// 役割——選ばれた札・字の太さ・影・薄さ・トークンの定義。
fn roles(t: &mut Net, sheets: &[Sheet]) {
    // 同じ3行を23族が各自書いていた（選択中の規則168・宣言セット109）。1つ直すと残りとずれる（§9.353）
    let state = sheets.iter().find(|s| s.name == "90-state.css").expect("90-state.css");
    let bundle: BTreeSet<String> = like_bundled(state).into_iter().collect();
    let own = |s: &Sheet| like_bundled(s).into_iter().filter(|sel| !bundle.contains(sel)).collect();
    t.none("選ばれた札の見た目を族が自前で書いていない（束ねた規則へセレクタを足す・§9.353）", &all(sheets, own), 5);
    t.rec("束ねた規則が `@layer state` の1ファイルに揃っている", bundle.len() >= 8, format!("{}本", bundle.len()));
    let probe = Sheet::probe(".zz-x.is-on{background: var(--teal);color:#fff;border-color:var(--teal)}.zz-y.is-on{color:red}");
    t.rec("見張りは同じ形を注ぎ込むと数える（束ねた型と同じ3行）", like_bundled(&probe) == [".zz-x.is-on"], "");

    // Yu Gothic UI が描き分けられるのは 400/600/700 だけ。500 は 400 と同じに、800・900 は英数字だけ Black になる（§9.562）
    t.none("字の太さは3段のトークン（--fw-body／--fw-ui／--fw-strong）から選ぶ（§9.562）", &all(sheets, weights), 6);
    let probe = Sheet::probe(".x{font-weight:800}.y{font-weight:var(--fw-ui)}");
    t.rec("太さの見張りは同じ形を注ぎ込むと数える", weights(&probe) == [".x 800"], "");
    let set = |sel: &str, p: &str, v: &str| sheets[0].decls().any(|(r, d)| r.sel.split(',').next() == Some(sel) && d.prop == p && d.value == v);
    let three = [("--fw-body", "400"), ("--fw-ui", "600"), ("--fw-strong", "700")].iter().all(|(p, v)| set(":root", p, v));
    let bold = set("b", "font-weight", "var(--fw-strong)");
    t.rec("太さのトークンは 400／600／700 の3つ・<b> は 700 に止める（既定の bolder は 900 になる）", three && bold, "");

    t.none("影は役割のトークンから選ぶ（浮き＝--elev-*・焦点＝二重の輪・§9.569）", &all(sheets, shadows), 6);
    let probe = Sheet::probe(
        ".a{box-shadow:0 4px 12px #0003}.b:focus{box-shadow:0 0 0 2px #087c89}.c{box-shadow:var(--elev-pop)}\
         .d:focus{box-shadow:0 0 0 var(--ring-gap) var(--surface),0 0 0 var(--ring-w) var(--teal)}\
         .e{box-shadow:inset 0 7px 9px -9px #0002}@keyframes k{0%{box-shadow:0 0 8px #f00}}",
    );
    t.rec("影の見張りは同じ形を注ぎ込むと数える", shadows(&probe).len() == 2, shadows(&probe).join(" / "));

    t.none("使えない・外した物の薄さは --op-disabled の1つ（§9.570）", &all(sheets, opacities), 6);
    let probe = Sheet::probe(
        ".a:disabled{opacity:.4}.b.is-off{opacity:var(--op-disabled)}.c.is-dragging{opacity:.4}.d:hover{opacity:.7}.e[disabled]{opacity:0}",
    );
    t.rec("薄さの見張りは同じ形を注ぎ込むと数える", opacities(&probe) == [".a:disabled .4"], opacities(&probe).join(" / "));

    // 影のトークンの定義を落としたとき、影が全部消えたのに網はどれも通った（踏んだ）
    let others = screen_js().into_iter().chain(tree("templates", "html")).collect::<Vec<_>>();
    t.none("CSS が使うトークンはどれも定義されている（定義の無い var() は黙って効かない）", &undefined(sheets, &others), 10);
    let probe = Sheet::probe(":root{--a:1px}.x{width:var(--a);height:var(--b);top:var(--c,0)}");
    t.rec("トークンの見張りは同じ形を注ぎ込むと数える", undefined(&[probe], &[]) == ["--b"], "");

    t.none("画面が名乗る部品には CSS がある（絵の大きさ・部品の頭・§9.858）", &unstyled(sheets, &others), 10);
    let page = Src::probe(r#"<p class="zz-a"><p class="zz-b on"><p class="zz-c"><p class="yy-a"><svg class="yy-i"><svg class="xx-i">"#);
    let found = unstyled(&[Sheet::probe(".xx-i{width:1em}.on{top:0}")], &[page]);
    t.rec("形の無い部品の見張りは同じ形を数える", found == ["probe.js zz-（3個）", "probe.js svg.yy-i"], found.join(" / "));
}

pub fn run(t: &mut Net) {
    let mut lists = bundle::parse(&read("templates/bundle.list"));
    let boot = lists.remove(bundle::BOOT_CSS).expect("起動用の並び");
    // 読み込み順＝カスケードの順序（起動用 → 本体）
    let order = [&boot[..], &lists.remove(bundle::BODY_CSS).expect("本体の並び")].concat();
    let file = |n: &String| Src { rel: format!("static/css/{n}"), text: read(&format!("static/css/{n}")) };
    let sheets: Vec<Sheet> = order.iter().map(|n| Sheet::new(&file(n))).collect();
    let count: usize = sheets.iter().map(|s| s.rules.len()).sum();
    t.rec("前提: 規則を読めている", sheets.len() >= 10 && count > 3000, format!("{}枚 / 規則 {count}", sheets.len()));
    layers(t, &sheets);
    loading(t, &order, &boot);
    sizes(t, &sheets);
    stacks(t, &sheets);
    paints(t, &sheets);
    roles(t, &sheets);
}
