//! 資材の並び（`templates/bundle.list`）と、連結した CSS の配信（§9.644・計画 P1d）。
//!
//! **並びの唯一の定義は `templates/bundle.list`**（Python の `backend/bundle.py` も同じ物を読む）。
//! CSS は画面ごとに `static/css/` へ分けてあるが、ブラウザへは起動用（`/css/boot.css`）と本体（`/css/app.css`）の
//! 2本にまとめて返す。同じ `@layer` の中では後に書いたほうが勝つので、**並びがカスケードの順序そのもの**。

use crate::{env, error_reply, Ask, Reply};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

/// 束の名前。
pub const BOOT_CSS: &str = "boot_css";
pub const BODY_CSS: &str = "body_css";
pub const JS: &str = "js";

/// `bundle.list` を読む。`[名前]` が見出し、1行1ファイル、`#` から後ろは説明。
pub fn parse(text: &str) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    let mut cur: Option<String> = None;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            cur = Some(name.to_string());
            out.entry(name.to_string()).or_default();
        } else if let Some(c) = &cur {
            out.entry(c.clone()).or_default().push(line.to_string());
        }
    }
    out
}

/// 連結の記憶（更新時刻が同じなら作り直さない）。
#[derive(Default)]
struct Cache {
    token: Option<u128>,
    body: String,
}

/// 鍵は（根・束の名前）。根ごとに分けるのは、試験が別々の置き場で回るため。
static CACHES: Mutex<Option<HashMap<String, Cache>>> = Mutex::new(None);

const LONG_CACHE: &str = "public, max-age=31536000, immutable";
const NO_CACHE: &str = "no-store, no-cache, must-revalidate, max-age=0";

/// CSS の更新時刻の最大値（起動用＋本体の全部・ns）。取れなかったファイルは飛ばす（共有越しの一瞬の断で落とさない）。
fn newest(dir: &Path, files: &[String]) -> u128 {
    files
        .iter()
        .filter_map(|n| std::fs::metadata(dir.join(n)).and_then(|m| m.modified()).ok())
        .filter_map(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .max()
        .unwrap_or(0)
}

/// 連結した CSS を作る。戻り値は（本文・読めなかった数）。
fn concat(dir: &Path, files: &[String]) -> (String, usize) {
    let mut parts = Vec::new();
    let mut failed = 0;
    for n in files {
        match std::fs::read_to_string(dir.join(n)) {
            Ok(t) => parts.push(format!("/* ===== {n} ===== */\n{t}")),
            Err(_) => failed += 1,
        }
    }
    (parts.join("\n"), failed)
}

/// `/css/boot.css`・`/css/app.css` の答え。URL に `?t=`（更新時刻）が付いていれば内容が変わるとき URL ごと変わるので
/// 長く使い回す。読めない1枚があっても**画面は出す**——直前に読めた中身が残っていればそれを `no-store` で返す。
fn css_reply(which: &'static str, ask: &Ask) -> Reply {
    match env::root() {
        Some(root) => css_reply_in(root, which, ask),
        None => error_reply(503, "root_unset", "アプリの置き場が決まっていません。"),
    }
}

fn css_reply_in(root: &Path, which: &'static str, ask: &Ask) -> Reply {
    let list = match std::fs::read_to_string(root.join("templates").join("bundle.list")) {
        Ok(t) => parse(&t),
        Err(e) => return error_reply(500, "bundle_unreadable", &format!("資材の並び（templates/bundle.list）を読めません: {e}")),
    };
    let files = |k: &str| list.get(k).cloned().unwrap_or_default();
    let (all, mine) = (
        files(BOOT_CSS).into_iter().chain(files(BODY_CSS)).collect::<Vec<_>>(),
        if which == BOOT_CSS { files(BOOT_CSS) } else { files(BODY_CSS) },
    );
    let dir = root.join("static").join("css");
    let tok = newest(&dir, &all);

    let mut guard = CACHES.lock().unwrap_or_else(|e| e.into_inner());
    let cache = guard.get_or_insert_with(HashMap::new).entry(format!("{}|{which}", root.display())).or_default();
    let mut degraded = false;
    if cache.token != Some(tok) || tok == 0 {
        let (body, failed) = concat(&dir, &mine);
        if failed > 0 && !cache.body.is_empty() {
            degraded = true; // 前の中身を使い、キャッシュさせない
        } else {
            cache.token = Some(tok);
            cache.body = body;
        }
    }
    let versioned = ask.query.split('&').any(|kv| kv.split('=').next() == Some("t") && kv.len() > 2);
    let mut headers = vec![("Content-Type".to_string(), "text/css; charset=utf-8".to_string())];
    if degraded {
        headers.push(("Cache-Control".into(), "no-store".into()));
    } else if versioned {
        headers.push(("Cache-Control".into(), LONG_CACHE.into()));
    } else {
        headers.push(("Cache-Control".into(), NO_CACHE.into()));
        headers.push(("Pragma".into(), "no-cache".into()));
        headers.push(("Expires".into(), "0".into()));
    }
    Reply { status: 200, headers, body: cache.body.clone().into_bytes() }
}

pub fn boot_css(ask: &Ask) -> Reply {
    css_reply(BOOT_CSS, ask)
}

pub fn app_css(ask: &Ask) -> Reply {
    css_reply(BODY_CSS, ask)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    fn ask(query: &str) -> Ask<'_> {
        Ask { method: "GET", path: "/css/app.css", query, headers: vec![], body: b"" }
    }

    /// 試しの根（static/css と templates/bundle.list）。
    fn fake_root(tag: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("wl-bundle-{tag}-{}", std::process::id()));
        let css = root.join("static").join("css");
        std::fs::create_dir_all(&css).unwrap();
        std::fs::create_dir_all(root.join("templates")).unwrap();
        std::fs::write(root.join("templates").join("bundle.list"), "[boot_css]\nb.css\n[body_css]\na.css  # 説明\nc.css\n").unwrap();
        for (n, t) in [("b.css", "B{}"), ("a.css", "A{}"), ("c.css", "C{}")] {
            std::fs::write(css.join(n), t).unwrap();
        }
        root
    }

    fn header<'a>(r: &'a Reply, k: &str) -> Option<&'a str> {
        r.header(k)
    }

    #[test]
    fn joins_in_list_order_with_a_banner_per_file() {
        let root = fake_root("join");
        let r = css_reply_in(&root, BODY_CSS, &ask("t=1"));
        assert_eq!(
            String::from_utf8(r.body.clone()).unwrap(),
            "/* ===== a.css ===== */\nA{}\n/* ===== c.css ===== */\nC{}",
            "並びは bundle.list のとおり・間は改行1つ"
        );
        assert_eq!(header(&r, "Content-Type"), Some("text/css; charset=utf-8"));
        let b = css_reply_in(&root, BOOT_CSS, &ask(""));
        assert_eq!(String::from_utf8(b.body).unwrap(), "/* ===== b.css ===== */\nB{}", "起動用は起動用の1本だけ");
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn cache_header_follows_the_version_mark() {
        let root = fake_root("cache");
        let v = css_reply_in(&root, BODY_CSS, &ask("t=123"));
        assert_eq!(header(&v, "Cache-Control"), Some("public, max-age=31536000, immutable"), "版付きは長く使い回す");
        assert_eq!(header(&v, "Pragma"), None);
        for q in ["", "x=1", "t="] {
            let r = css_reply_in(&root, BODY_CSS, &ask(q));
            assert_eq!(
                header(&r, "Cache-Control"),
                Some("no-store, no-cache, must-revalidate, max-age=0"),
                "版が無ければ毎回取り直す: {q:?}"
            );
            assert_eq!((header(&r, "Pragma"), header(&r, "Expires")), (Some("no-cache"), Some("0")));
        }
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn an_unreadable_file_keeps_the_screen_up() {
        let root = fake_root("degraded");
        let first = css_reply_in(&root, BODY_CSS, &ask("t=1"));
        assert_eq!(first.status, 200);
        // 1枚が読めなくなり、ほかの更新時刻は進む（共有の一瞬の断）。直前に読めた中身を no-store で返す
        std::fs::remove_file(root.join("static/css/a.css")).unwrap();
        let later = SystemTime::now() + Duration::from_secs(5);
        std::fs::File::options().write(true).open(root.join("static/css/c.css")).unwrap().set_modified(later).unwrap();
        let r = css_reply_in(&root, BODY_CSS, &ask("t=1"));
        assert_eq!((r.status, r.body.clone()), (200, first.body.clone()), "画面は出す・直前の中身");
        assert_eq!(header(&r, "Cache-Control"), Some("no-store"), "読めなかった回は長期キャッシュさせない");
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn no_root_says_so() {
        // 根を決めていない（このプロセスでは env::init を呼ばない）なら 503 で言う
        let r = css_reply(BODY_CSS, &ask(""));
        assert_eq!(r.status, 503);
    }

    #[test]
    fn parses_sections_and_comments() {
        let t = "# 見出し\n\n[a]\nx.css  # 説明\n# 区切りの説明\ny.css\n\n[b]\nz.js\n";
        let p = parse(t);
        assert_eq!(p["a"], vec!["x.css", "y.css"]);
        assert_eq!(p["b"], vec!["z.js"]);
    }

    #[test]
    fn real_list_is_sound() {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../templates/bundle.list")).unwrap();
        let p = parse(&text);
        assert_eq!(p[BOOT_CSS], vec!["00-base.css", "95-boot.css"], "起動用は2本");
        assert!(p[BODY_CSS].len() > 10 && p[JS].len() > 50);
        assert_eq!(p[JS].last().map(String::as_str), Some("core/access-mode.js"), "入口のガードが末尾");
    }
}
