//! 画面の本体（`GET /`・`templates/index.html`・§9.644）。
//!
//! 埋め込む材料は5つ——版・資材の版（`asset_token`）・JS の読み込み順・起動の段・**端末の控えの設定**。
//! 控えの設定は画面のJSが読む前に当てるため HTML へ埋める（取りに行くと、その往復のあいだに古い設定で組み上がる・§9.545）。
//! **読めなくても画面は出す**（控えが無いだけで、ブラウザの保存領域はいつもどおり使える）。

use crate::{bundle, changelog, env, error_reply, Ask, Reply};
use minijinja::value::Serde;
use minijinja::{context, AutoEscape, Environment};
use serde_json::Value;
use std::fmt::Write as _;
use std::path::Path;
use std::time::UNIX_EPOCH;

/// 起動の段の顔ぶれ（`templates/boot.json`）。
pub struct Boot {
    pub phases: Vec<(String, String, String)>,
    pub keys: String,
}

pub fn boot_in(root: &Path) -> Result<Boot, String> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(root.join("templates").join("boot.json")).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let text = |a: &Value, i: usize| a.get(i).and_then(Value::as_str).unwrap_or("").to_string();
    let phases = v["phases"].as_array().ok_or("phases がありません")?.iter().map(|p| (text(p, 0), text(p, 1), text(p, 2))).collect();
    let keys = v["browser_steps"].as_array().ok_or("browser_steps がありません")?.iter().map(|p| text(p, 0)).collect::<Vec<_>>().join(" ");
    Ok(Boot { phases, keys })
}

/// 資材の更新時刻（ns）の最大値。ブラウザのキャッシュを捨てさせるためだけの値なので、取れなかった物は飛ばす。
/// 全部取れなければ版の字で代える（更新で必ず変わる）。
pub fn asset_token(root: &Path, css: &[String], version: &str) -> String {
    fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "js") {
                out.push(p);
            }
        }
    }
    let mut files = Vec::new();
    walk(&root.join("static").join("js"), &mut files);
    files.extend(css.iter().map(|n| root.join("static").join("css").join(n)));
    let newest = files
        .iter()
        .filter_map(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
        .filter_map(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .max()
        .unwrap_or(0);
    if newest > 0 {
        newest.to_string()
    } else {
        version.to_string()
    }
}

/// 端末の控えの設定（読み方は `terminal::settings` の1箇所・§9.646）。読めなければ `Null`（画面は控え無しで開く）。
pub fn terminal_settings(local_root: &Path) -> Value {
    crate::terminal::healing(local_root, || crate::terminal::settings(local_root, 0)).unwrap_or(Value::Null)
}

/// 画面のJSが読む前に要る印。
#[derive(Clone, Copy, Default)]
pub struct Marks {
    /// デモモードか（§9.765）。
    pub demo: bool,
    /// ほかの PC のブラウザで開いているか（§9.837）。
    pub browser: bool,
}

/// 描く。材料は呼ぶ側が渡す（試験で置き場を差し替えられる）。
pub fn render(
    template: &str,
    version: &str,
    token: &str,
    js: &[String],
    terminal: &Value,
    marks: Marks,
    boot: &Boot,
) -> Result<String, String> {
    let mut env = Environment::new();
    // Jinja（Flask）と同じ逃がし方: `& < > ' "` だけ。minijinja の既定は `/` も逃がす（`&#x2f;`）が、
    // `<script>` の中は実体参照を解かないので JS のファイル名が壊れる。`|tojson` の出力は安全な字として通す
    env.set_auto_escape_callback(|_| AutoEscape::None);
    env.set_formatter(|out, _state, value| {
        if value.is_safe() {
            write!(out, "{value}")?;
        } else {
            for c in value.to_string().chars() {
                match c {
                    '&' => out.write_str("&amp;")?,
                    '<' => out.write_str("&lt;")?,
                    '>' => out.write_str("&gt;")?,
                    '\'' => out.write_str("&#39;")?,
                    '"' => out.write_str("&#34;")?,
                    c => out.write_char(c)?,
                }
            }
        }
        Ok(())
    });
    env.add_template("index.html", template).map_err(|e| e.to_string())?;
    let t = env.get_template("index.html").map_err(|e| e.to_string())?;
    t.render(context! {
        build => "current", asset_token => token, app_version => version, js_files => Serde(js),
        terminal => Serde(terminal), demo => marks.demo, browser => marks.browser, boot_phases => Serde(&boot.phases), boot_keys => &boot.keys,
    })
    .map_err(|e| format!("{e:#}"))
}

pub fn home(_ask: &Ask) -> Reply {
    let Some(root) = env::root() else {
        return error_reply(503, "root_unset", "アプリの置き場が決まっていません。");
    };
    let fail = |what: &str, e: String| error_reply(500, "index_unreadable", &format!("{what}を読めません: {e}"));
    let Some(version) = changelog::version_in(root) else {
        return fail("版（backend/changelog.json の先頭）", "版の字がありません".into());
    };
    let list = match std::fs::read_to_string(root.join("templates").join("bundle.list")) {
        Ok(t) => bundle::parse(&t),
        Err(e) => return fail("資材の並び（templates/bundle.list）", e.to_string()),
    };
    let get = |k: &str| list.get(k).cloned().unwrap_or_default();
    let css: Vec<String> = get(bundle::BOOT_CSS).into_iter().chain(get(bundle::BODY_CSS)).collect();
    let boot = match boot_in(root) {
        Ok(b) => b,
        Err(e) => return fail("起動の段（templates/boot.json）", e),
    };
    let template = match std::fs::read_to_string(root.join("templates").join("index.html")) {
        Ok(t) => t,
        Err(e) => return fail("画面の骨組み（templates/index.html）", e.to_string()),
    };
    let token = asset_token(root, &css, &version);
    // 端末の控えは**この PC の人の**設定。ほかの PC のブラウザへ渡すと、使用設備や列の見せ方がサーバー役の PC の物に変わってしまう（§9.836）
    let browser = crate::peer::now().is_some();
    let mine = if browser { Value::Null } else { terminal_settings(&crate::paths::terminal_root()) };
    match render(&template, &version, &token, &get(bundle::JS), &mine, Marks { demo: crate::paths::demo_active(), browser }, &boot) {
        Ok(html) => {
            Reply { status: 200, headers: vec![("Content-Type".into(), "text/html; charset=utf-8".into())], body: html.into_bytes() }
        }
        Err(e) => error_reply(500, "index_render", &format!("画面の骨組みを描けません: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn boot() -> Boot {
        Boot {
            phases: vec![
                ("update".into(), "版をそろえる".into(), "確かめています".into()),
                ("screen".into(), "画面".into(), "読み込み".into()),
            ],
            keys: "assets list".into(),
        }
    }

    const TPL: &str = "<b>VER{{app_version}}</b>{% for f in js_files %}'{{ f }}'{{ ',' if not loop.last else '' }}{% endfor %}\
<script>window.__wlTerminal={{ terminal|tojson }};</script>\
{% for key, label, hint in boot_phases %}<li data-phase=\"{{key}}\"{% if key == 'screen' %} data-boot-keys=\"{{boot_keys}}\" class=\"is-current\"{% elif loop.index0 < 1 %} class=\"is-done\"{% endif %}>{{label}}</li>{% endfor %}";

    #[test]
    fn renders_like_jinja() {
        let js = vec!["core/a.js".to_string(), "list/b.js".to_string()];
        let html = render(TPL, "2.1.0", "123", &js, &json!({"rev": 1}), Marks::default(), &boot()).unwrap();
        assert!(html.contains("<b>VER2.1.0</b>'core/a.js','list/b.js'"), "/ を逃がさない（<script> の中は実体参照を解かない）: {html}");
        assert!(html.contains(r#"<li data-phase="update" class="is-done">版をそろえる</li>"#));
        assert!(html.contains(r#"<li data-phase="screen" data-boot-keys="assets list" class="is-current">画面</li>"#));
    }

    #[test]
    fn escapes_only_what_jinja_escapes() {
        let t = render("{{ app_version }}", "<a&'\">/", "t", &[], &json!(null), Marks::default(), &boot()).unwrap();
        assert_eq!(t, "&lt;a&amp;&#39;&#34;&gt;/", "& < > ' \" だけ逃がす");
        let j = render("{{ terminal|tojson }}", "v", "t", &[], &json!({"x": "<script>&'日本"}), Marks::default(), &boot()).unwrap();
        assert!(!j.contains('<') && !j.contains('&') && !j.contains('\'') && j.contains("日本"), "{j}");
        assert!(j.contains("\\u003c") && j.contains("\\u0026") && j.contains("\\u0027"), "{j}");
    }

    #[test]
    fn terminal_settings_reads_what_python_wrote() {
        let dir = std::env::temp_dir().join(format!("wl-term-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("terminal")).unwrap();
        assert_eq!(terminal_settings(&dir), json!({"rev": 0, "revs": {}, "values": {}}), "控えがまだ無い");
        let c = rusqlite::Connection::open(dir.join("terminal").join("terminal.sqlite3")).unwrap();
        c.execute_batch("CREATE TABLE [端末の設定] ([名前] TEXT PRIMARY KEY, [値] TEXT, [通し番号] INTEGER NOT NULL);").unwrap();
        assert_eq!(terminal_settings(&dir), json!({"rev": 0, "revs": {}, "values": {}}), "メタの表が無くても空と同じ（控えを作る前）");
        c.execute_batch(
            "CREATE TABLE [端末の控えメタ] ([名前] TEXT PRIMARY KEY, [値] TEXT);\
             INSERT INTO [端末の控えメタ] VALUES ('settings_rev','3');\
             INSERT INTO [端末の設定] VALUES ('表示','値',1),('b',NULL,3);",
        )
        .unwrap();
        drop(c);
        assert_eq!(terminal_settings(&dir), json!({"rev": 3, "revs": {"表示": 1, "b": 3}, "values": {"表示": "値", "b": null}}));
        std::fs::write(dir.join("terminal").join("terminal.sqlite3"), b"not a database").unwrap();
        assert_eq!(
            terminal_settings(&dir),
            json!({"rev": 0, "revs": {}, "values": {}}),
            "壊れていたら空から始める（画面が送り直す・§9.903）"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn asset_token_is_the_newest_mtime_and_falls_back_to_the_version() {
        let dir = std::env::temp_dir().join(format!("wl-tok-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("static/js/core")).unwrap();
        std::fs::create_dir_all(dir.join("static/css")).unwrap();
        assert_eq!(asset_token(&dir, &["x.css".into()], "9.9.9"), "9.9.9", "何も読めなければ版の字");
        std::fs::write(dir.join("static/js/core/a.js"), "1").unwrap();
        std::fs::write(dir.join("static/css/x.css"), "1").unwrap();
        let t = asset_token(&dir, &["x.css".into(), "gone.css".into()], "9.9.9");
        assert!(t.parse::<u128>().unwrap() > 1_000_000_000_000_000_000, "ns の数: {t}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn real_boot_faces_are_read() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let b = boot_in(root).unwrap();
        assert_eq!(b.phases.len(), 4);
        assert_eq!(b.phases[2].0, "screen");
        assert_eq!(b.keys, "assets permission list layout");
    }

    #[test]
    fn real_template_renders() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let t = std::fs::read_to_string(root.join("templates/index.html")).unwrap();
        let list = bundle::parse(&std::fs::read_to_string(root.join("templates/bundle.list")).unwrap());
        let html = render(
            &t,
            "2.0.0",
            "TOK",
            &list[bundle::JS],
            &json!({"rev": 0, "revs": {}, "values": {}}),
            Marks::default(),
            &boot_in(root).unwrap(),
        )
        .unwrap();
        assert!(html.contains("/css/boot.css?t=TOK") && html.contains("VER2.0.0"));
        assert!(html.contains("window.__wlDemo=false;"), "通常はブラウザの保存の名前にデモの印を付けない（§9.765）");
        let demo =
            render(&t, "2.0.0", "TOK", &list[bundle::JS], &json!(null), Marks { demo: true, ..Marks::default() }, &boot_in(root).unwrap())
                .unwrap();
        assert!(demo.contains("window.__wlDemo=true;"));
        assert!(html.contains("'core/terminal-sync.js',"), "JS は先頭が控え");
        assert!(!html.contains("{{") && !html.contains("{%"), "式が残っていない");
    }
}
