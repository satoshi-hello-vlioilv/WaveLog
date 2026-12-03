//! 画面の本体（`GET /`・`templates/index.html`・§9.644）。
//!
//! 埋め込む材料は5つ——版・資材の版（`asset_token`）・JS の読み込み順・起動の段・**端末の控えの設定**。
//! 控えの設定は画面のJSが読む前に当てるため HTML へ埋める（取りに行くと、その往復のあいだに古い設定で組み上がる・§9.545）。
//! **読めなくても画面は出す**（控えが無いだけで、ブラウザの保存領域はいつもどおり使える）。

use crate::{bundle, changelog, env, error_reply, Ask, Reply};
use minijinja::value::Serde;
use minijinja::{context, AutoEscape, Environment};
use serde_json::{json, Value};
use std::fmt::Write as _;
use std::path::Path;
use std::time::UNIX_EPOCH;

/// 起動の段の顔ぶれ（`templates/boot.json`・Python の `boot_status` も同じ物を読む）。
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

/// 端末の控えの設定（`terminal.sqlite3` の `端末の設定`・読むだけ）。
/// 控えの表がまだ無い（Python が作る前）なら「まだ何も控えていない」答え。読めなければ `Null`（画面は控え無しで開く）。
pub fn terminal_settings(local_root: &Path) -> Value {
    let empty = json!({"rev": 0, "revs": {}, "values": {}});
    let path = local_root.join("terminal").join("terminal.sqlite3");
    if !path.exists() {
        return empty;
    }
    let read = || -> rusqlite::Result<Value> {
        let c = rusqlite::Connection::open_with_flags(
            &path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
        )?;
        c.busy_timeout(std::time::Duration::from_secs(10))?;
        let rev: i64 = c
            .query_row("SELECT [値] FROM [端末の控えメタ] WHERE [名前]='settings_rev'", [], |r| r.get::<_, Option<String>>(0))
            .ok()
            .flatten()
            .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let mut st = c.prepare("SELECT [名前],[値],[通し番号] FROM [端末の設定] ORDER BY [通し番号]")?;
        let (mut values, mut revs) = (serde_json::Map::new(), serde_json::Map::new());
        for row in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, i64>(2)?)))? {
            let (k, v, n) = row?;
            values.insert(k.clone(), v.map_or(Value::Null, Value::String));
            revs.insert(k, json!(n));
        }
        Ok(json!({"rev": rev, "revs": revs, "values": values}))
    };
    match read() {
        Ok(v) => v,
        Err(e) if e.to_string().contains("no such table") => empty,
        Err(_) => Value::Null,
    }
}

/// 描く。材料は呼ぶ側が渡す（試験で置き場を差し替えられる）。
pub fn render(template: &str, version: &str, token: &str, js: &[String], terminal: &Value, boot: &Boot) -> Result<String, String> {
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
        terminal => Serde(terminal), boot_phases => Serde(&boot.phases), boot_keys => &boot.keys,
    })
    .map_err(|e| format!("{e:#}"))
}

pub fn home(_ask: &Ask) -> Reply {
    let Some(root) = env::root() else {
        return error_reply(503, "root_unset", "アプリの置き場が決まっていません。");
    };
    let fail = |what: &str, e: String| error_reply(500, "index_unreadable", &format!("{what}を読めません: {e}"));
    let version =
        match std::fs::read_to_string(root.join("backend").join("changelog_data.py")).ok().and_then(|t| changelog::app_version(&t)) {
            Some(v) => v,
            None => return fail("版（backend/changelog_data.py の APP_VERSION）", "読めません".into()),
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
    match render(&template, &version, &token, &get(bundle::JS), &terminal_settings(&env::local_root()), &boot) {
        Ok(html) => {
            Reply { status: 200, headers: vec![("Content-Type".into(), "text/html; charset=utf-8".into())], body: html.into_bytes() }
        }
        Err(e) => error_reply(500, "index_render", &format!("画面の骨組みを描けません: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let html = render(TPL, "2.1.0", "123", &js, &json!({"rev": 1}), &boot()).unwrap();
        assert!(html.contains("<b>VER2.1.0</b>'core/a.js','list/b.js'"), "/ を逃がさない（<script> の中は実体参照を解かない）: {html}");
        assert!(html.contains(r#"<li data-phase="update" class="is-done">版をそろえる</li>"#));
        assert!(html.contains(r#"<li data-phase="screen" data-boot-keys="assets list" class="is-current">画面</li>"#));
    }

    #[test]
    fn escapes_only_what_jinja_escapes() {
        let t = render("{{ app_version }}", "<a&'\">/", "t", &[], &json!(null), &boot()).unwrap();
        assert_eq!(t, "&lt;a&amp;&#39;&#34;&gt;/", "& < > ' \" だけ逃がす");
        let j = render("{{ terminal|tojson }}", "v", "t", &[], &json!({"x": "<script>&'日本"}), &boot()).unwrap();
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
        assert_eq!(terminal_settings(&dir), json!({"rev": 0, "revs": {}, "values": {}}), "メタの表が無くても空と同じ（Python が作る前）");
        c.execute_batch(
            "CREATE TABLE [端末の控えメタ] ([名前] TEXT PRIMARY KEY, [値] TEXT);\
             INSERT INTO [端末の控えメタ] VALUES ('settings_rev','3');\
             INSERT INTO [端末の設定] VALUES ('表示','値',1),('b',NULL,3);",
        )
        .unwrap();
        drop(c);
        assert_eq!(terminal_settings(&dir), json!({"rev": 3, "revs": {"表示": 1, "b": 3}, "values": {"表示": "値", "b": null}}));
        std::fs::write(dir.join("terminal").join("terminal.sqlite3"), b"not a database").unwrap();
        assert_eq!(terminal_settings(&dir), Value::Null, "読めなければ null（画面は控え無しで開く）");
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
        let html =
            render(&t, "2.0.0", "TOK", &list[bundle::JS], &json!({"rev": 0, "revs": {}, "values": {}}), &boot_in(root).unwrap()).unwrap();
        assert!(html.contains("/css/boot.css?t=TOK") && html.contains("VER2.0.0"));
        assert!(html.contains("'core/terminal-sync.js',"), "JS は先頭が控え");
        assert!(!html.contains("{{") && !html.contains("{%"), "式が残っていない");
    }
}
