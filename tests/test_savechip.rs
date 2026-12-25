//! 遅い書き込みに「保存しています…」を出す（§9.273）。画面の振る舞いは `test_savechip.js` が測る。
//!
//! 出す・出さないの分かれ目は「そのPOSTが**書くのか読むのか**」で、知っているのはサーバー。画面へ一覧を持つと必ず腐るので、
//! **呼ぶ側が `quiet:true` の印を付ける**。ここで印の付け忘れ・付けすぎを機械で数える:
//!
//! 1. 読むだけのPOSTには全部印が付いている（付け忘れると「保存しています」と嘘をつく）
//! 2. 印が付いているのは読むだけのPOSTだけ（付けすぎると本物の保存で出なくなる）
//! 3. 既定は「出す」（非GETは印が無ければ出る）

use crate::kit::{line_at, read, rx, screen_js, Net, Src};

/// 書かない POST。口の表は `desktop/core/src/routes.rs`。
const READ_ONLY: [&str; 13] = [
    "/api/app/update/say",
    "/api/data-source-master/probe",
    "/api/db-mirror/refresh",
    "/api/measurement/record-dates",
    "/api/measurement/records/recopy",
    "/api/operation-choice-master/used",
    "/api/query-join-master/probe",
    "/api/query-join/resolve",
    "/api/rne-extract/run",
    "/api/schedule/owner-probe",
    "/api/schedule/sync-now",
    "/api/servers/go",
    "/api/servers/update",
];

/// `api('<url>', { method:'POST' … })` の1か所: (場所, 道, 印があるか)
fn posts(files: &[Src]) -> Vec<(String, String, bool)> {
    let call = rx(r"(?s)api\(\s*'(/api/[^']+)'\s*,\s*\{([^{}]*)");
    let method = rx(r"method\s*:\s*'([A-Za-z]+)'");
    let mut out = Vec::new();
    for f in files {
        for m in call.all(&f.text) {
            let (url, opts) = (m.g(1), m.g(2));
            // `method` の無い呼び出しは GET（既定）
            if opts.contains("method") && !method.first(opts).is_some_and(|x| x.g(1).eq_ignore_ascii_case("GET")) {
                out.push((format!("{}:{} {url}", f.name(), line_at(&f.text, m.start())), url.to_string(), opts.contains("quiet:true")));
            }
        }
    }
    out
}

fn wrong(calls: &[(String, String, bool)], quiet: bool) -> Vec<String> {
    calls.iter().filter(|(_, url, q)| *q == quiet && READ_ONLY.contains(&url.as_str()) != quiet).map(|(at, ..)| at.clone()).collect()
}

pub fn run(t: &mut Net) {
    // 一覧に腐った名前が残っていれば、同じ名前を呼んでも守れない
    let routes = read("desktop/core/src/routes.rs");
    let gone: Vec<String> = READ_ONLY.iter().filter(|u| !routes.contains(&format!("\"{u}\""))).map(|u| u.to_string()).collect();
    t.none("読むだけのPOSTの一覧は、どれも口の表に在る", &gone, 10);

    let calls = posts(&screen_js());
    t.rec("前提: 非GETの呼び出しを拾えている", calls.len() >= 20, format!("{}箇所", calls.len()));
    t.none("読むだけのPOSTには全部 quiet:true が付いている", &wrong(&calls, false), 10);
    t.none("本物の保存に quiet:true を付けていない（付けると出なくなる）", &wrong(&calls, true), 10);

    // 綴りで見るのはここだけ（振る舞いは `test_savechip.js` が実際に測る）
    let base = read("static/js/core/base.js").replace([' ', '\n'], "");
    t.rec("api() が非GETで自動的に出す", base.contains("!=='GET'&&!quiet"), "");
    t.rec("やり直しのボタンは自動側では出さない（二重に書かないため）", base.contains("autoEnd") && base.contains("paint('ng','保存できませんでした'"), "");
    t.rec("run() が出しているときは手を出さない（文言が入れ替わらない）", base.contains("if(busy>0||retry)returnfalse;"), "");

    let probe = posts(&[Src::probe(
        "api('/api/rne-extract/run',{method:'POST'});\napi('/api/roll-master',{method:'POST',quiet:true});\napi('/api/roll-master',{method:'GET',quiet:true});\napi('/api/roll-master',{method:'POST'});\n",
    )]);
    let got = [wrong(&probe, false), wrong(&probe, true)].concat();
    t.rec("網は付け忘れ（1行目）と付けすぎ（2行目）を捕まえる", got == ["probe.js:1 /api/rne-extract/run", "probe.js:2 /api/roll-master"], got.join(" / "));
}
