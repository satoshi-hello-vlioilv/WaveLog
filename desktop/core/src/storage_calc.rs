//! 置き場の答え（`backend/storage_layout.py`）の**純粋な判定**（§9.669）: 置き場の種類・絶対パスか・
//! `config/local.json` へ書く値の検め・3つの本体が同じ根の下か。
//!
//! 答えの正は Python で、試験表（`storage_calc`・`tests/lib/parity_cases.py`）で突き合わせる。**まだ誰も呼ばない**。
//! 画面へ返す一覧（`items()`・`layout()`）・存在の確認・`local.json` を書く・置き場を作る側は Python のまま。

use crate::paths::{cloud_sync_hint, expand_path, is_network_path, Env};
use crate::pyish::{py_str_or_empty, py_strip};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// `config/local.json` が受け付ける、パスを書く鍵。
pub const PATH_KEYS: [&str; 3] = ["db_dir", "master_db_path", "records_db_path"];
/// 選ぶ鍵とその選択肢。
pub const CHOICE_KEYS: [(&str, [&str; 3]); 1] = [("master_share_mode", ["auto", "on", "off"])];

/// 置き場の種類。`network`／`cloud`／`local`／空（分からない）。綴りだけで決める（開かない・statしない）。
pub fn kind_of(path: &str) -> &'static str {
    if path.is_empty() {
        return "";
    }
    if is_network_path(path) {
        "network"
    } else if !cloud_sync_hint(path).is_empty() {
        "cloud"
    } else {
        "local"
    }
}

/// 絶対パスか。**Windows の綴りを Linux でも見分ける**（`C:\…`・`\\server\share`・`//server`）。
pub fn is_absolute(raw: &str) -> bool {
    let s = py_strip(raw);
    if s.is_empty() {
        return false;
    }
    if s.starts_with("\\\\") || s.starts_with("//") {
        return true;
    }
    let c: Vec<char> = s.chars().take(3).collect();
    if c.len() == 3 && c[1] == ':' && (c[2] == '\\' || c[2] == '/') && c[0].is_alphabetic() {
        return true;
    }
    Path::new(s).is_absolute()
}

fn trim_seps(s: &str) -> &str {
    s.trim_end_matches(['\\', '/'])
}

/// 末尾の区切りを落とす。ただし落とすと2字以下になる（`C:\`・`/`）ときは残す。
pub fn trim_trailing(raw: &str) -> &str {
    let t = trim_seps(raw);
    if t.chars().count() > 2 {
        t
    } else {
        raw
    }
}

fn why_not_absolute(raw: &str, shown: &str) -> String {
    if shown != raw {
        format!("（「{raw}」は「{shown}」になります）")
    } else if raw.contains('%') || raw.contains('$') {
        format!("（「{raw}」の環境変数がこの端末では空でした。システム環境変数を確かめるか、実際のパスを書いてください）")
    } else {
        format!("（いまは「{raw}」）")
    }
}

/// 受け取った値を確かめる（Python の `validate_local_config`）。→ 直したい値、または「 / 」でつないだ断りの文。
/// 順は送られてきた順（断りの文の並びが変わるため）。**存在は確かめない**（共有が落ちていても保存はできる）。
pub fn validate_local_config(updates: &[(String, Value)], env: Env) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    let mut errors: Vec<String> = Vec::new();
    for (key, value) in updates {
        let choice = CHOICE_KEYS.iter().find(|(k, _)| k == key);
        if choice.is_none() && !PATH_KEYS.contains(&key.as_str()) {
            errors.push(format!("{key} はここでは設定できません。"));
            continue;
        }
        let raw = py_strip(&py_str_or_empty(value)).to_string();
        if let Some((_, allowed)) = choice {
            if !raw.is_empty() && !allowed.contains(&raw.as_str()) {
                let list: Vec<String> = allowed.iter().map(|a| format!("「{a}」")).collect();
                errors.push(format!("{key} は{}のいずれかです。", list.join("")));
                continue;
            }
            out.insert(key.clone(), json!(raw));
            continue;
        }
        let raw = trim_trailing(&raw).to_string();
        // 展開してから確かめ、書くのは生のまま（変数で書けば同じ設定を全端末へ配れる）
        let shown = expand_path(&raw, env);
        if !raw.is_empty() && !is_absolute(&shown) {
            errors.push(format!("{key} は絶対パスで指定してください{}。", why_not_absolute(&raw, &shown)));
            continue;
        }
        out.insert(key.clone(), json!(raw));
    }
    if errors.is_empty() {
        Ok(out)
    } else {
        Err(errors.join(" / "))
    }
}

/// 区切りの重なり・`.`・末尾の区切りを畳んだ姿（`str(Path(p))`）。
fn norm(p: &str) -> PathBuf {
    Path::new(p).components().collect()
}

/// 3つの「本体」が同じ場所の下にあるか。**1つでも未設定なら言わない**。同じなら、その根（無ければ空）。
/// 行は `{"key", "path"}`。
pub fn same_root(rows: &[Value]) -> String {
    let mut roots: Vec<String> = Vec::new();
    for x in rows {
        let key = x["key"].as_str().unwrap_or("");
        if !["master", "schedule", "recordsShare"].contains(&key) {
            continue;
        }
        let path = py_str_or_empty(&x["path"]);
        if path.is_empty() {
            return String::new();
        }
        let p = norm(&path);
        let root = if key == "recordsShare" { p } else { p.parent().map(Path::to_path_buf).unwrap_or_default() };
        let root = root.to_string_lossy().into_owned();
        roots.push(if root.is_empty() { ".".to_string() } else { root });
    }
    let first = roots.first().cloned().unwrap_or_default();
    if roots.len() == 3 && roots.iter().all(|r| *r == first) {
        first
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(_: &str) -> Option<String> {
        None
    }

    /// 「/」で書いた絶対パスをこの OS の綴りへ（Windows は `C:` を付けて `\` に・Python の `pathlib` も OS で答えが違う）。
    fn os(p: &str) -> String {
        if cfg!(windows) && p.starts_with('/') {
            format!("C:{}", p.replace('/', "\\"))
        } else {
            p.to_string()
        }
    }

    #[test]
    fn kinds_and_absolute() {
        assert_eq!(kind_of(""), "");
        assert_eq!(kind_of("\\\\srv\\share"), "network");
        assert_eq!(kind_of("D:\\Box\\x"), "cloud");
        assert_eq!(kind_of(&os("/data/db")), "local");
        for ok in [os("/x"), "C:\\x".into(), "c:/x".into(), "\\\\srv\\s".into(), "//srv/s".into()] {
            assert!(is_absolute(&ok), "{ok}");
        }
        for ng in ["", "  ", "x", "C:", "C:x", "./x", "1:\\x"] {
            assert!(!is_absolute(ng), "{ng}");
        }
    }

    #[test]
    fn validation() {
        let u = |k: &str, v: Value| vec![(k.to_string(), v)];
        assert_eq!(validate_local_config(&u("db_dir", json!(format!(" {}\\ ", os("/data/db")))), &env).unwrap()["db_dir"], os("/data/db"));
        assert_eq!(validate_local_config(&u("master_share_mode", json!("on")), &env).unwrap()["master_share_mode"], "on");
        assert_eq!(validate_local_config(&u("db_dir", json!("")), &env).unwrap()["db_dir"], "");
        assert!(validate_local_config(&u("master_share_mode", json!("x")), &env).unwrap_err().contains("「auto」「on」「off」"));
        assert!(validate_local_config(&u("nope", json!("x")), &env).unwrap_err().contains("ここでは設定できません"));
        assert!(validate_local_config(&u("db_dir", json!("%NOPE%/x")), &env).unwrap_err().contains("環境変数がこの端末では空でした"));
        let two = vec![("db_dir".to_string(), json!("rel")), ("zz".to_string(), json!("x"))];
        assert!(validate_local_config(&two, &env).unwrap_err().contains(" / "));
    }

    #[test]
    fn roots() {
        let r = |a: &str, b: &str, c: &str| {
            vec![
                json!({"key": "master", "path": a}),
                json!({"key": "schedule", "path": b}),
                json!({"key": "recordsShare", "path": c}),
                json!({"key": "x", "path": ""}),
            ]
        };
        let (m, p, t, s) = (os("/s/m.db"), os("/s/p.db"), os("/t/p.db"), os("/s"));
        assert_eq!(same_root(&r(&m, &p, &s)), s);
        assert_eq!(same_root(&r(&m, &t, &s)), "");
        assert_eq!(same_root(&r(&m, "", &s)), "");
        assert_eq!(same_root(&[]), "");
    }
}
