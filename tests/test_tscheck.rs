//! 画面の JS の型と、画面↔サーバーの境界の約束を調べる（§9.566・§9.567）。
//!
//! 実際に起きた不具合を分類すると、**件数でいちばん多いのは JS の型・形**（17件）、次に**言語の境界**（9件）だった（§9.563）。
//! どちらも「書いた本人の意図と違うことが黙って起きる」形で、eslint は型・形の10件のうち1件しか止めない。
//!  - 型: 公開の型は**名乗っている式そのもの**から起こし、全ファイルを TypeScript の検査器（`tests/lib/js_types.js`）で見る。
//!    件数はファイルごとに**今の数を超えない**。
//!  - 境界: 画面が呼ぶ `api('/api/…')` の道とメソッドを、製品の口の表（`routes::ROUTES`）に突き合わせる。食い違いは0件。
//!    送る鍵・返す鍵は Rust の字面から読み出せないので見ない。
//!
//! typescript が無い環境では**落とす**（黙って通さない）。入れ方は `npm i -g typescript@6`（7 系は JS の API を持たない）。

use crate::kit::{head, read, root, rx, Net, Temp};
use crate::node::tool;
use crate::ratchet::Counts;
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;
use wavelog_core::routes::ROUTES;

/// 網そのものを確かめる欠陥（どれも過去に実際に起きた形）。（ファイル, 前, 後, 新しく出る字）
const PROBES: [(&str, &str, &str, &str); 4] = [
    // 型: 名前空間の項目の綴り違い（§9.355）
    (
        "static/js/measure/lot-split.js",
        "if(typeof WL.measureInput.toleranceDetail!=='function'",
        "if(typeof WL.measureInput.toleranceDetial!=='function'",
        "toleranceDetial",
    ),
    // 型: 位置引数の関数をオブジェクトで呼ぶ（§9.241）
    (
        "static/js/schedule/schedule-view.js",
        "const frameShiftCache=WL.ttlCache(5*60*1000,12);",
        "const frameShiftCache=WL.ttlCache({ttl:5*60*1000,max:12});",
        "'{ ttl: number; max: number; }' is not assignable to parameter of type 'number'",
    ),
    // 境界: 無い道を呼ぶ（以前は 404 の HTML がトーストに出た）
    ("static/js/core/base.js", "await api('/api/whoami')", "await api('/api/whoam')", "当たる道が無い"),
    // 境界: 読むだけの口へ書く（メソッドの取り違え）
    (
        "static/js/master/master-data.js",
        "api('/api/measurement/backup/delete',{method:'POST'",
        "api('/api/measurement/backup/delete',{method:'PUT'",
        "メソッドが違う",
    ),
];

/// 検査器を回す。`swaps`（根からの道 → 差し替える中身の在りか）は記憶の中だけで差し替わる。
fn check(swaps: &[(&str, PathBuf)]) -> Result<Value, String> {
    let node = tool("WAVELOG_NODE", "node").ok_or("node が見つかりません")?;
    let mut c = Command::new(node);
    c.arg(root().join("tests/lib/js_types.js")).current_dir(root());
    swaps.iter().for_each(|(rel, at)| {
        c.arg("--override").arg(format!("{rel}={}", at.display()));
    });
    let out = c.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(head(&String::from_utf8_lossy(&out.stderr), 600));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())
}

fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v[key].as_array().map_or(&[], |a| a)
}

/// 画面の呼び出しを口の表に突き合わせる →（ファイル, 食い違いの説明）。
fn boundary(answer: &Value) -> Vec<(String, String)> {
    // 表の `{…}` は1区切り。画面の `{*}` は式で決まる所——空にも（`'/api/x'+q` の q が空）、`/` を含む字にもなる
    let hole = rx(r"\\\{[^}]*\\\}");
    let as_rx = |path: &str, one: &str| {
        let p = fancy_regex::escape(path).into_owned();
        let mut out = String::from("^");
        let mut at = 0;
        for m in hole.all(&p) {
            out += &p[at..m.start()];
            out += one;
            at = m.end();
        }
        rx(&(out + &p[at..] + "$"))
    };
    let filled = |path: &str| rx(r"\{[^}]*\}").all(path).iter().fold(path.to_string(), |s, m| s.replace(m.g(0), "X1"));
    let api = || ROUTES.iter().filter(|r| r.path.starts_with("/api"));
    let table: Vec<_> = api().map(|r| (r.method, as_rx(r.path, "[^/]+"), filled(r.path))).collect();
    let judge = |c: &Value| {
        let (url, method) = (s(c, "url"), s(c, "method"));
        let (mine, call) = (filled(url), as_rx(url, ".*"));
        let hits: Vec<&str> = table.iter().filter(|(_, r, path)| r.hit(&mine) || call.hit(path)).map(|(m, ..)| *m).collect();
        let why = match () {
            _ if hits.is_empty() => "当たる道が無い".to_string(),
            _ if method != "?" && !hits.contains(&method) => format!("メソッドが違う（表は {}）", hits.join("・")),
            _ => return None,
        };
        Some((s(c, "file").to_string(), format!("{why} {}行 {method} {url}", c["line"])))
    };
    list(answer, "calls").iter().filter_map(judge).collect()
}

/// 前の答えに無かった物（ファイル, 字）。前から在る診断に当たって通らないよう、注ぐ前との差で見る。
fn newly(before: &Value, after: &Value) -> Vec<(String, String)> {
    let all = |v: &Value| -> Vec<(String, String)> { list(v, "diagnostics").iter().map(|d| (s(d, "file").into(), s(d, "msg").into())).collect() };
    let mut old = all(before);
    let mut fresh = all(after);
    fresh.retain(|d| old.iter().position(|o| o == d).map(|i| old.swap_remove(i)).is_none());
    fresh.extend(boundary(after));
    fresh
}

/// 欠陥を全部注いだ写し。ファイルごとに1本（本物の置き場へは書かない・§9.504）。
fn defects(dir: &Temp) -> Result<Vec<(&'static str, PathBuf)>, String> {
    let made = PROBES.iter().enumerate().map(|(i, (rel, old, new, _))| {
        let text = read(rel);
        if !text.contains(old) {
            return Err(format!("注ぐ場所がありません: {rel} の {old}"));
        }
        let at = dir.at(&format!("{i}.js"));
        std::fs::write(&at, text.replacen(old, new, 1)).map_err(|e| e.to_string())?;
        Ok((*rel, at))
    });
    made.collect()
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("tscheck");
    let swaps = defects(&dir);
    t.rec("欠陥を注ぐ場所が在る", swaps.is_ok(), swaps.as_ref().err().map_or("", |e| e));
    let swaps = swaps.unwrap_or_default();
    // 今の姿と、欠陥を注いだ姿を同時に調べる（1回12秒ほど）
    let (now, bad) = std::thread::scope(|sc| {
        let bad = sc.spawn(|| check(&swaps));
        (check(&[]), bad.join().expect("検査器"))
    });
    let (now, bad) = match (now, bad) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => return t.rec("typescript 6 系で調べられる（無ければ npm i -g typescript@6）", false, e),
    };
    let calls = list(&now, "calls").len();
    let size = format!("{}本・WL の項目 {}・土台の名前 {}・画面の呼び出し {calls}", now["files"], now["wlCount"], now["globCount"]);
    t.rec("typescript 6 系で調べられる", calls > 200, size);
    let any: Vec<String> = list(&now, "anyNames").iter().map(Value::to_string).collect();
    t.none("起こした宣言に any へ倒した項目が無い（倒れると見張りが黙る）", &any, 10);

    let mut counts = Counts::new();
    for d in list(&now, "diagnostics") {
        *counts.entry(s(d, "file").into()).or_default().entry("型".into()).or_insert(0) += 1;
    }
    let over = t.ratchet("型: ファイルごとの件数が上限を超えていない（増えたら落ちる）", "test_tscheck", "tscheck_baseline.json", &counts);
    for d in list(&now, "diagnostics").iter().filter(|d| over.iter().any(|o| o.starts_with(&format!("{} ", s(d, "file"))))) {
        println!("  {}:{} TS{} {}", s(d, "file"), d["line"], d["code"], head(s(d, "msg"), 200));
    }
    let odd: Vec<String> = boundary(&now).into_iter().map(|(f, why)| format!("{f} {why}")).collect();
    t.none("境界: 画面の呼び出しが道・メソッドと食い違っていない", &odd, 20);

    let found = newly(&now, &bad);
    for (rel, _, _, says) in PROBES {
        let hit = found.iter().filter(|(f, m)| f == rel && m.contains(says)).count();
        t.rec(&format!("注入: 1件だけ新しく出る（{}）", head(says, 40)), hit == 1, format!("{hit}件"));
    }
}
