//! 更新履歴（`GET /api/changelog`・§9.644）。本文は `backend/changelog.json`（1版1行・先頭が最新）、
//! 版は `backend/changelog_data.py` の `APP_VERSION='…'` の1行——窓（`update.rs`）・CI・Python と同じ読み方の約束。
//!
//! 「開発の記録か」の答えは [`is_dev`] の1箇所（Python の `changelog_data.is_dev()` と同じ）。画面へ判定を写さない。

use crate::{env, error_reply, Ask, Reply};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Mutex;
use std::time::SystemTime;

/// 手元の版（`APP_VERSION='…'` の行）。読めなければ `None`。
pub fn app_version(py_text: &str) -> Option<String> {
    py_text.lines().find_map(|l| {
        let rest = l.strip_prefix("APP_VERSION")?.trim_start().strip_prefix('=')?.trim();
        let q = rest.chars().next().filter(|c| *c == '\'' || *c == '"')?;
        let body = &rest[1..];
        let v = &body[..body.find(q)?];
        (!v.is_empty() && v.chars().next()?.is_ascii_digit() && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-'))
            .then(|| v.to_string())
    })
}

/// Python の真偽（`bool(x)`）と同じ。`dev` の宣言が無い・空・0 なら利用者向け。
pub fn is_dev(entry: &Value) -> bool {
    match entry.get("dev") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// 答えの本文（版・各版（`dev` つき）・開発の記録の数）。
pub fn payload(version: &str, entries: &[Value]) -> Value {
    let rows: Vec<Value> = entries
        .iter()
        .map(|e| {
            let mut e = e.clone();
            if let Some(o) = e.as_object_mut() {
                o.insert("dev".into(), Value::Bool(is_dev(&Value::Object(o.clone()))));
            }
            e
        })
        .collect();
    let dev_count = rows.iter().filter(|e| e["dev"] == Value::Bool(true)).count();
    json!({"version": version, "entries": rows, "devCount": dev_count})
}

/// 読んだ本文の記憶（更新時刻が同じなら読み直さない・約 1MB）。
static CACHE: Mutex<Option<(SystemTime, Vec<Value>)>> = Mutex::new(None);

fn entries_in(root: &Path) -> Result<Vec<Value>, String> {
    let path = root.join("backend").join("changelog.json");
    let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).map_err(|e| e.to_string())?;
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((t, v)) = guard.as_ref() {
        if *t == mtime {
            return Ok(v.clone());
        }
    }
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let rows = v.as_array().cloned().ok_or("先頭が配列ではありません")?;
    *guard = Some((mtime, rows.clone()));
    Ok(rows)
}

pub fn changelog(_ask: &Ask) -> Reply {
    let Some(root) = env::root() else {
        return error_reply(503, "root_unset", "アプリの置き場が決まっていません。");
    };
    let version = std::fs::read_to_string(root.join("backend").join("changelog_data.py")).ok().and_then(|t| app_version(&t));
    match (version, entries_in(root)) {
        (Some(v), Ok(rows)) => Reply::json(200, &payload(&v, &rows)),
        (None, _) => error_reply(500, "version_unreadable", "版（backend/changelog_data.py の APP_VERSION）を読めません。"),
        (_, Err(e)) => error_reply(500, "changelog_unreadable", &format!("更新履歴（backend/changelog.json）を読めません: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_version_line_like_the_window_does() {
        assert_eq!(app_version("# x\nAPP_VERSION='2.536.0'\n").as_deref(), Some("2.536.0"));
        assert_eq!(app_version("APP_VERSION = \"9-ci2\"").as_deref(), Some("9-ci2"));
        assert_eq!(app_version("APP_VERSION='' \n"), None);
        assert_eq!(app_version("# APP_VERSION='1'\n"), None, "コメントは読まない");
        assert_eq!(app_version("APP_VERSION=x\n"), None);
    }

    #[test]
    fn dev_follows_python_truthiness() {
        assert!(is_dev(&json!({"dev": true})));
        assert!(!is_dev(&json!({"dev": false})));
        assert!(!is_dev(&json!({"version": "1"})), "宣言が無ければ利用者向け");
        assert!(!is_dev(&json!({"dev": null})) && !is_dev(&json!({"dev": 0})) && !is_dev(&json!({"dev": ""})));
        assert!(is_dev(&json!({"dev": 1})) && is_dev(&json!({"dev": "x"})));
    }

    #[test]
    fn payload_marks_every_entry_and_counts() {
        let p = payload("2", &[json!({"version": "2", "dev": true, "notes": ["a"]}), json!({"version": "1", "notes": []})]);
        assert_eq!(p["version"], "2");
        assert_eq!(p["entries"][0]["dev"], true);
        assert_eq!(p["entries"][1]["dev"], false, "宣言が無い版にも dev を付けて返す");
        assert_eq!(p["devCount"], 1);
    }

    #[test]
    fn real_data_is_sound() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let rows = entries_in(root).unwrap();
        let v = app_version(&std::fs::read_to_string(root.join("backend/changelog_data.py")).unwrap()).unwrap();
        assert_eq!(rows[0]["version"], v.as_str(), "先頭の版は APP_VERSION と同じ");
        assert!(rows.len() > 500 && rows.iter().all(|e| e["notes"].is_array()));
    }
}
