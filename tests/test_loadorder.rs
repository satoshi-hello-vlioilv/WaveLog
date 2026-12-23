//! アプリの JS の読み込み順は `templates/bundle.list` の1箇所（§9.324 R3・§9.644）。
//!
//! 起動ローダー（`templates/index.html`）は以前、17→28本のファイル名を自分で並べていた。マスタ管理を5本に分けたことで**順番に意味の
//! ある組**（定義 → 盤 → 専用画面）が増えたので、一覧を1つにし、画面はそれを描くだけにした。ここで固定するのは:
//!  1. `static/js` の全部が **1度ずつ** 載っている（足したのに読まれない／2度読む、を作らない）
//!  2. 順の約束——`core/base.js` が先頭・`core/access-mode.js` が末尾・マスタ管理は 定義 → 盤 → 専用画面
//!  3. `index.html` は一覧を書き写していない
//!  4. 専用画面（`special:`）の鍵が**全部登録簿へ名乗っている**——名乗り忘れた画面は開けない
//!  5. **領域フォルダの約束**（§9.334）——平らに戻るのは1回の判断ではなく小さな判断の積み上がりなので、網で止める
//!  6. 網が開く／取りに行く `static/js` の道は、領域つきで実在する
//!  7. **画面の骨組み**（§9.522）——`WL.template('名前')` と `<template id="tpl-名前">`、差し込み口と JS の名前が過不足なく対応する
//!
//! 骨組みが描けるか（説明に構文の字が紛れていないか）は、製品が描いて確かめる（`index.rs` の `real_template_renders` と煙テスト）。

use crate::kit::{dir, names, read, rx, screen_js, Net, Src};
use std::collections::BTreeSet;
use wavelog_core::bundle;

/// **領域はここの1箇所**。増やすときは理由を添えて1行足す——気軽に増やすと「どこに置くか」を毎回考え直すことになり、
/// 平らな32本と同じ状態へ戻る。
const AREAS: [(&str, &str); 8] = [
    ("core", "土台とアプリ自身のこと（base / 浮き窓 / 紙の共通核 / 権限 / ログ）"),
    ("list", "一覧（仕掛・品質データ分析）と、その列・絞り込み・計算式"),
    ("measure", "測定画面（入力・公差・条割・異常位置・記録の保存）"),
    ("master", "マスタ管理（定義・盤・専用画面）"),
    ("schedule", "作業スケジュールとカレンダー"),
    ("report", "紙にする画面（帳票・実績データ表）"),
    // 測定でも一覧でもスケジュールでもない独立した仕事（§9.377）。他の領域からは `WL.bladeGuide.open()` の1つだけを呼ぶ
    ("bladeset", "刃組ガイダンス（刃・スペーサー・ゴムリング・フィンガーの組み方）"),
    // 数はサーバー（dash_api.rs）が数え、画面はパネルを描いて組むだけ（§9.628）
    ("dash", "ダッシュボード（グリッドのパネル・組む所・スライサー・セット）"),
];

type Names = BTreeSet<String>;

fn all(pattern: &str, text: &str) -> Vec<String> {
    rx(pattern).all(text).iter().map(|m| m.g(1).to_string()).collect()
}

fn less(a: &Names, b: &Names) -> Vec<String> {
    a.difference(b).cloned().collect()
}

/// 網が開く `static/js` の道のうち、領域の付いていない物（§9.334 の追補）。
///
/// `fetch('/js/master-defs.js')` は 404 の HTML を返すだけなので、「画面の JS に◯◯を書き写していない」を見る網が
/// **空の材料で必ず通って**いた（3件）。見るのは**道を組み立てている場所だけ**——`'static','js'` の連結と、`/js/`・`/static/js/` への fetch。
/// 名前を鍵として並べているだけの一覧（`path.name` と突き合わせる正しい書き方）は対象外。
fn bare_paths(nets: &[Src], known: &Names) -> Vec<String> {
    let builds = rx(r#"['"]static['"]\s*[,/]\s*['"]js['"]|fetch\([^)]*['"]/(?:static/)?js/['"]"#);
    let word = rx(r#"['"]([A-Za-z0-9_-]+)(?:\.js)?['"]"#);
    let areas = AREAS.map(|(a, _)| a).join("|");
    let mut out = BTreeSet::new();
    for f in nets {
        let lines: Vec<&str> = f.text.split('\n').collect();
        for (i, _) in lines.iter().enumerate().filter(|(_, l)| builds.hit(l)) {
            let near = lines[i.saturating_sub(3)..(i + 2).min(lines.len())].join("\n"); // 名前は fetch の前の行に並ぶ
            for w in word.all(&near) {
                let name = w.g(1);
                let with_area = || rx(&format!(r#"['"](?:{areas})['"]\s*[,/]\s*['"]{name}|(?:{areas})/{name}"#)).hit(&near);
                if known.contains(name) && !with_area() {
                    out.insert(format!("{}:{} {name}", f.name(), i + 1));
                }
            }
        }
    }
    out.into_iter().collect()
}

pub fn run(t: &mut Net) {
    let order = bundle::parse(&read("templates/bundle.list")).remove(bundle::JS).expect("js の並び");
    let files = screen_js();
    let short = |f: &Src| f.rel.trim_start_matches("static/js/").to_string();
    let listed: Names = order.iter().cloned().collect();
    let on_disk: Names = files.iter().map(short).collect();
    let at = |name: &str| order.iter().position(|f| f == name);

    // 1. static/js と1対1
    t.rec("並びに重複が無い", listed.len() == order.len(), "");
    t.none("static/js の全部が並びに載っている", &less(&on_disk, &listed), 10);
    t.none("並びに実体の無いファイルが無い", &less(&listed, &on_disk), 10);

    // 2. 順の約束。base.js より前に置けるのは、画面の JS が設定を読む前に端末の控えを当てる terminal-sync.js だけ（§9.545）
    let head = order.iter().take(2).map(String::as_str).collect::<Vec<_>>();
    t.rec(
        "base.js が先頭（前に置けるのは端末の控えを当てる terminal-sync.js だけ）",
        head[0] == "core/base.js" || head == ["core/terminal-sync.js", "core/base.js"],
        head.join(" / "),
    );
    t.rec("access-mode.js が末尾", order.last().is_some_and(|f| f == "core/access-mode.js"), "");
    let master = ["defs", "maint", "report", "data", "opdata"].map(|n| at(&format!("master/master-{n}.js")));
    t.rec(
        "マスタ管理は 定義 → 盤 → 専用画面 の順",
        master.iter().all(Option::is_some) && master[0] < master[1] && master[2..].iter().all(|m| *m > master[1]),
        format!("{master:?}"),
    );

    // 3. index.html は書き写していない
    let html = read("templates/index.html");
    t.rec("index.html は js_files を描くだけ", html.contains("for f in js_files"), "");
    t.none("index.html にファイル名の一覧を書き写していない", &all(r"(?m)^\s*'([a-z0-9-]+\.js)',?\s*$", &html), 5);

    // 4. special: の鍵は全部登録簿へ名乗っている。**配られる全部を見る**（§9.380: 専用画面は別の領域にも在る）。
    // `WL.mm.registerSpecial` は盤が作るので、**盤より後で読まれること**まで見る（先に読まれると名乗れないまま素通りする）
    let specials: Names = all(r"special:'([a-z-]+)'", &read("static/js/master/master-defs.js")).into_iter().collect();
    let says = |after_board: bool| -> Names {
        let there = |f: &&Src| !after_board || at(&short(f)) > master[1];
        files.iter().filter(there).flat_map(|f| all(r"registerSpecial\('([a-z-]+)'", &f.text)).collect()
    };
    let registered = says(false);
    t.none("専用画面は盤（master-maint.js）より後で読まれる", &less(&registered, &says(true)), 10);
    t.rec("MASTER_DEFS の special: を全部拾えた", specials.len() >= 10, format!("{}個", specials.len()));
    t.none("special: の鍵は全部 registerSpecial で名乗っている", &less(&specials, &registered), 10);
    t.none("名乗っているのに定義に無い鍵が無い", &less(&registered, &specials), 10);
    t.none("盤に special ごとの if が戻っていない", &all(r"special===?'([a-z-]+)'", &read("static/js/master/master-maint.js")), 5);

    // 5. 領域フォルダの約束
    t.none("static/js の直下に .js を置かない（領域フォルダへ入れる）", &dir("static/js", "js").into_iter().map(|f| f.rel).collect::<Vec<_>>(), 10);
    let here: Names = files.iter().filter_map(|f| short(f).split_once('/').map(|(a, _)| a.to_string())).collect();
    let areas: Names = AREAS.iter().map(|(a, _)| a.to_string()).collect();
    t.rec(&format!("領域は宣言した{}つだけ", AREAS.len()), here == areas, format!("{:?}", here.symmetric_difference(&areas).collect::<Vec<_>>()));
    t.rec("領域に説明が書いてある", AREAS.iter().all(|(_, why)| why.chars().count() >= 10), "");
    // 接頭辞の不揃い——`measure-*` と `measurement-*` が同じ領域に混ざっていた。綴りは1つ
    let stray: Vec<String> = names("static/js/measure").into_iter().filter(|n| n.starts_with("measurement-")).collect();
    t.none("measure/ に measurement-* が戻っていない", &stray, 5);

    // 6. 網が開く static/js の道
    let stems: Names = files.iter().map(|f| f.name().trim_end_matches(".js").to_string()).collect();
    let nets: Vec<Src> = ["js", "py", "rs"].iter().flat_map(|x| dir("tests", x)).filter(|f| f.name() != "test_loadorder.rs").collect();
    t.none("網が開く static/js の道に領域が付いている", &bare_paths(&nets, &stems), 6);
    let probe = Src::probe("for(const n of ['base'])\n await fetch(B+'/static/js/'+n+'.js');\n\n\nfetch('/static/js/'+'core/base'+'.js');");
    t.rec("注入: 領域の無い道は見つける", bare_paths(&[probe], &stems) == ["probe.js:2 base"], "");

    // 7. 画面の骨組み
    let called: Names = files.iter().flat_map(|f| all(r#"WL\.template\(\s*['"]([\w-]+)['"]\s*[,)]"#, &f.text)).collect();
    let placed = all(r#"<template id="tpl-([\w-]+)""#, &html);
    let known: Names = placed.iter().cloned().collect();
    t.rec("骨組みが在り、id に重複が無い", !placed.is_empty() && placed.len() == known.len(), placed.join(" / "));
    t.none("WL.template で呼ぶ骨組みは全部 index.html に在る", &less(&called, &known), 10);
    t.none("index.html の骨組みは全部どこかが呼んでいる", &less(&known, &called), 10);
    let slots = all(r#"data-tpl-slot="([\w-]+)""#, &html);
    let unset: Vec<String> = slots.iter().filter(|s| !files.iter().any(|f| f.text.contains(&format!("'{s}':")))).cloned().collect();
    t.none("骨組みの差し込み口は全部 JS が名前で渡している", &unset, 10);
    t.rec("差し込み口の名前に重複が無い", slots.iter().collect::<BTreeSet<_>>().len() == slots.len(), "");
}
