//! 更新履歴（`GET /api/changelog`・§9.644）と、アプリの版。本文は `backend/changelog.json`（1版1行・先頭が最新）。
//!
//! 版の答えは [`version_in`]／[`newest`] の1箇所（§9.832・窓も版を置く側もここを読む）: **更新履歴の先頭の版が、アプリの版**。
//! 版だけのファイルは持たない（§9.833）。
//!
//! 「開発の記録か」の答えは [`is_dev`] の1箇所。画面へ判定を写さない。

use crate::{env, error_reply, Ask, Reply};
use serde_json::{json, Value};
use std::io::BufRead;
use std::path::Path;
use std::sync::Mutex;
use std::time::SystemTime;

/// 更新履歴の本文（アプリの根からの道）。
pub const HISTORY: &str = "backend/changelog.json";
/// アプリのフォルダの版。読めなければ `None`。
pub fn version_in(root: &Path) -> Option<String> {
    newest(std::io::BufReader::new(std::fs::File::open(root.join(HISTORY)).ok()?))
}

/// 更新履歴の先頭の版。**先頭の1件だけ読む**（本文は約 1MB あり、起動のたびに全部は読まない）。
pub fn newest(mut history: impl BufRead) -> Option<String> {
    let mut lead = Vec::new();
    history.read_until(b'[', &mut lead).ok()?;
    if lead.pop() != Some(b'[') || !lead.trim_ascii().is_empty() {
        return None;
    }
    let first = serde_json::Deserializer::from_reader(history).into_iter::<Value>().next()?.ok()?;
    first["version"].as_str().filter(|v| plain(v)).map(str::to_string)
}

/// 版の字か（数字で始まり、英数字・点・ハイフンだけ）。
fn plain(v: &str) -> bool {
    v.starts_with(|c: char| c.is_ascii_digit()) && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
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
    let path = root.join(HISTORY);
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
    match (version_in(root), entries_in(root)) {
        (Some(v), Ok(rows)) => Reply::json(200, &payload(&v, &rows)),
        (None, _) => error_reply(500, "version_unreadable", "版（backend/changelog.json の先頭）を読めません。"),
        (_, Err(e)) => error_reply(500, "changelog_unreadable", &format!("更新履歴（backend/changelog.json）を読めません: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_is_the_newest_entry() {
        let of = |history: &str| newest(history.as_bytes());
        let log = "[\n{\"version\":\"2.722.0-ci\",\"notes\":[\"[a]\"]},\n{\"version\":\"2.721.0\",\"notes\":[]}\n]";
        assert_eq!(of(log).as_deref(), Some("2.722.0-ci"));
        assert_eq!(of("[{\"version\":\"9.1.0\"}, ここから先は壊れていても読まない").as_deref(), Some("9.1.0"));
        for bad in ["", "[]", "{}", "[1]", "x[{\"version\":\"1\"}]", "[{\"version\":\"../1\"}]", "[{\"version\":\"\"}]", "[{\"notes\":[]}]"]
        {
            assert_eq!(of(bad), None, "{bad}");
        }
        assert_eq!(version_in(Path::new("/無い")), None);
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
        assert_eq!(rows[0]["version"], version_in(root).unwrap().as_str(), "先頭の版はアプリの版と同じ");
        assert!(rows.len() > 500 && rows.iter().all(|e| e["notes"].is_array()));
    }
}
