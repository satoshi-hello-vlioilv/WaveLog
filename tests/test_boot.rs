//! 起動の画面（窓の `desktop/splash` と、画面の覆い `#appBoot`）は、続けて見える1つの物（§9.411・§9.546・§9.549・§9.580）。
//!
//! 窓の起動画面は exe に入るので、色も段の字も写しを持つ。片方だけ直すと、窓から覆いへ切り替わる所で色や段が入れ替わる。固定すること:
//! 色のトークンと地が本体と同じ／見せる段（鍵・名前・一言）は `templates/boot.json` の1か所／進み具合は窓が渡す60%から続く／無くなった
//! 起動の道・技術の言葉を言わない／画面の JS が読めなくても本体を伏せたままにしない。

use crate::css::Sheet;
use crate::kit::{read, rx, Net, Src};
use serde_json::Value;
use std::collections::BTreeMap;

/// `<style>` の中か、CSS のファイルそのもの。
fn sheet(text: &str) -> Sheet {
    let css = text.split_once("<style>").map_or(text, |(_, x)| x.split("</style>").next().unwrap_or(""));
    Sheet::new(&Src { rel: "x.css".into(), text: css.into() })
}

/// 最初の `:root` の `--名前` → 値。
fn tokens(s: &Sheet) -> BTreeMap<&str, &str> {
    let root = s.rules.iter().find(|r| r.sel.split(',').any(|x| x.trim() == ":root")).expect(":root");
    root.decls.iter().filter(|d| d.prop.starts_with("--")).map(|d| (d.prop.as_str(), d.value.as_str())).collect()
}

fn ground(s: &Sheet, sel: &str) -> String {
    let hit = s.decls().find(|(r, d)| r.sel == sel && d.prop == "background");
    hit.map(|(_, d)| d.value.split_whitespace().collect()).unwrap_or_default()
}

/// HTML・CSS・行のコメントを外した字。
fn said(text: &str) -> String {
    let mut out = text.to_string();
    for h in rx(r"(?s)<!--.*?-->|/\*.*?\*/|(?m:^[ \t]*//[^\n]*)").all(text).iter().rev() {
        out.replace_range(h.start()..h.end(), "");
    }
    out
}

pub fn run(t: &mut Net) {
    let faces: Value = serde_json::from_str(&read("templates/boot.json")).expect("起動の段");
    let phases: Vec<Vec<&str>> = faces["phases"].as_array().expect("見せる段").iter().map(|p| p.as_array().expect("段").iter().filter_map(Value::as_str).collect()).collect();
    let steps = faces["browser_steps"].as_array().expect("進める段");
    let (splash, index, js) = (read("desktop/splash/index.html"), read("templates/index.html"), read("static/js/core/base.js"));

    // 色と地
    let (window, base) = (sheet(&splash), sheet(&read("static/css/00-base.css")));
    let (mine, body) = (tokens(&window), tokens(&base));
    let bad: Vec<String> = mine.iter().filter(|(k, v)| body.get(*k).is_some_and(|b| b != *v)).map(|(k, v)| format!("{k} {v} ≠ {}", body[k])).collect();
    t.rec("前提: 窓の起動画面の色のトークンを読めている", mine.len() > 5, mine.len().to_string());
    t.none("窓の起動画面のトークンは、本体と同じ値", &bad, 4);
    let cover = ground(&sheet(&read("static/css/95-boot.css")), "#appBoot");
    t.rec("窓の起動画面の地は、画面の覆いと同じ", !cover.is_empty() && ground(&window, "body") == cover, &cover);

    // 段
    let rows = rx("<li[^>]*id=\"p-(\\w+)\"[^>]*>.*?<b>([^<]+)</b><span class=\"d\">([^<]*)</span></li>").all(&splash);
    let shown: Vec<Vec<&str>> = rows.iter().map(|h| vec![h.g(1), h.g(2), h.g(3)]).collect();
    t.rec("窓の起動画面の段は、段の一覧（templates/boot.json）と同じ", shown == phases && shown.len() == 4, format!("{shown:?}"));
    let drawn = index.contains("{% for key, label, hint in boot_phases %}") && index.contains("data-boot-keys=\"{{boot_keys}}\"");
    t.rec("覆いの段は、段の一覧から描く（写しを持たない）", drawn, "");
    let num = |k: &str| rx(&format!(r"{k}\s*=\s*(\d+)")).first(&js).map_or(0.0, |h| h.g(1).parse::<f64>().expect("数"));
    let (all, before) = (num("BOOT_TOTAL_STEPS"), num("BOOT_SERVER_STEPS"));
    t.rec("覆いの進み具合は、窓が渡す60%から続く", all - before == steps.len() as f64 && before / all == 0.6, format!("{before}/{all}"));

    // 言葉（§9.549・§9.580）
    let words = phases.concat().join(" ");
    let tech: Vec<String> = ["Python", "窓口", "ポート", "PATH"].iter().filter(|w| words.contains(**w)).map(|w| w.to_string()).collect();
    t.none("見せる段に、技術の言葉を出さない", &tech, 4);
    let area = rx("(?s)id=\"appBoot\".*?id=\"connectionLost\"").first(&index).map_or("", |h| h.g(0));
    let locate = said(&read("desktop/src/locate.rs"));
    let strings: Vec<&str> = rx("\"([^\"]*)\"").all(&locate).iter().map(|h| h.g(1)).collect();
    let spoken = [said(&splash), said(area), strings.join(" "), faces["browser_steps"].to_string()].join(" ");
    let gone: Vec<String> = ["ブラウザ版", "Webサーバー", "「desktop」を付け", "「desktop」から"].iter().filter(|w| spoken.contains(**w)).map(|w| w.to_string()).collect();
    t.none("起動の画面と失敗の理由は、無くなった起動の道を言わない", &gone, 4);

    // 画面の JS が読めなかったとき
    t.rec("起動が終わるまで本体を伏せる印が、最初から付いている", rx("<html[^>]*class=\"[^\"]*\\bapp-booting\\b").hit(&index), "");
    let guard = index.contains("classList.remove('app-booting')") && index.contains("setTimeout");
    t.rec("画面の JS が読めなくても、覆いは外れる", guard, "");
}
