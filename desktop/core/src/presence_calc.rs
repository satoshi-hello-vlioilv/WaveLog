//! 在席（`backend/presence.py`）の**純粋な計算**（§9.666）: 端末キー・版の並べ方・運用中の最新版・配布の集計。
//!
//! Python の `terminal_key()`・`version_key()`・`counts_for_latest()`・`latest_version()`・`behind_release()`・
//! `fleet_summary()` と同じ答えを返す。**まだ誰も呼ばない**（在席のファイルを読み書きする側と、権限の判定は Python のまま）。
//! 答えの正は Python で、試験表（`presence`・`tests/lib/parity_cases.py`）で突き合わせる。呼び手を替えて Python を消すのは次の段。

use crate::pyish::{digit_value, py_str, py_str_or_empty, py_strip, take_chars, truthy};
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};
use std::cmp::Ordering;

pub const HISTORY_SINCE: &str = "2.400.0";
/// 運用中の最新版の判定に数えない区分（§9.516）。
pub const LATEST_EXCLUDED_ROLES: [&str; 1] = ["開発者"];

/// ファイル名に使える1つの鍵（Python の `terminal_key`）。使えない文字を落としたときだけ短い識別子を足す。
pub fn terminal_key(login_id: &Value, pc_name: &Value) -> String {
    let ident = format!("{}@{}", py_strip(&py_str_or_empty(pc_name)), py_strip(&py_str_or_empty(login_id)));
    let safe: String = ident
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 32 { '_' } else { c })
        .collect();
    let safe = safe.trim_end_matches([' ', '.']).to_string();
    let safe = if safe != ident || safe.is_empty() {
        let hex: String = Sha1::digest(ident.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        format!("{}-{}", if safe.is_empty() { "x" } else { &safe }, &hex[..6])
    } else {
        safe
    };
    take_chars(&safe, 120)
}

/// 版の並べ方（`2.10.0` > `2.9.3`）。数字の連なり（他の文字の数字も）の並び。空は最も古い。
pub fn version_key(v: &str) -> Vec<i64> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in v.chars().chain(std::iter::once(' ')) {
        if digit_value(c).is_some() {
            cur.push(c);
        } else if !cur.is_empty() {
            out.push(crate::pyish::py_int(&cur).unwrap_or(i64::MAX));
            cur.clear();
        }
    }
    out
}

fn cmp_key(a: &str, b: &str) -> Ordering {
    version_key(a).cmp(&version_key(b))
}

/// その区分の端末を「運用中の最新版」の判定に数えるか。区分が分からない（None）ときは数える。
pub fn counts_for_latest(role: Option<&str>) -> bool {
    role.is_none_or(|r| !LATEST_EXCLUDED_ROLES.contains(&r))
}

fn role_of<'a>(roles: &'a Map<String, Value>, key: &Value) -> Option<&'a str> {
    roles.get(&py_str(key)).and_then(Value::as_str)
}

/// 運用中の最新版＝数える区分の端末の版の最大（同じ大きさなら先に出た字）。
pub fn latest_version(terminals: &[Value], roles: &Map<String, Value>) -> String {
    let mut best: Option<String> = None;
    for t in terminals {
        let v = t.get("version").unwrap_or(&Value::Null);
        if !truthy(v) || !counts_for_latest(t.get("key").and_then(|k| role_of(roles, k))) {
            continue;
        }
        let s = py_str(v);
        if best.as_ref().is_none_or(|b| cmp_key(&s, b) == Ordering::Greater) {
            best = Some(s);
        }
    }
    best.unwrap_or_default()
}

/// 配る版（`want`）と違う版で動いている端末の数。→ `{behind, total}`
pub fn behind_release(want: &Value, online: &[Value], history: &[Value], roles: &Map<String, Value>) -> Value {
    if !truthy(want) {
        return json!({"behind": 0, "total": 0});
    }
    let mut by: Vec<(String, String)> = Vec::new();
    let mut put = |k: String, v: String| match by.iter_mut().find(|(x, _)| *x == k) {
        Some(e) => e.1 = v,
        None => by.push((k, v)),
    };
    for h in history {
        if truthy(h.get("key").unwrap_or(&Value::Null)) {
            put(py_str(&h["key"]), py_str_or_empty(h.get("version").unwrap_or(&Value::Null)));
        }
    }
    for o in online {
        if truthy(o.get("key").unwrap_or(&Value::Null)) && truthy(o.get("version").unwrap_or(&Value::Null)) {
            put(py_str(&o["key"]), py_str(&o["version"]));
        }
    }
    let want = py_str(want);
    let counted: Vec<&(String, String)> = by.iter().filter(|(k, _)| counts_for_latest(roles.get(k).and_then(Value::as_str))).collect();
    json!({"behind": counted.iter().filter(|(_, v)| *v != want).count(), "total": counted.len()})
}

fn int_of(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        Some(Value::Bool(true)) => 1,
        Some(Value::String(s)) => crate::pyish::py_int_str(s).unwrap_or(0),
        _ => 0,
    }
}

fn text(v: Option<&Value>) -> String {
    py_str_or_empty(v.unwrap_or(&Value::Null))
}

/// 接続中と記録を合わせた「版の配布」の答え（Python の `fleet_summary`）。
pub fn fleet_summary(
    online: &[Value],
    history: &[Value],
    my_version: &str,
    roles: &Map<String, Value>,
    my_key: &str,
    placed_shell: &str,
) -> Value {
    let mut all: Vec<Value> = online.iter().chain(history.iter()).cloned().collect();
    all.push(json!({"key": my_key, "version": my_version}));
    let latest = latest_version(&all, roles);
    let lk = version_key(&latest);
    // 端末ごと（記録が先・在席だけの端末はあとから足す）
    let mut by: Vec<(String, Map<String, Value>)> = Vec::new();
    for h in history {
        let mut t = h.as_object().cloned().unwrap_or_default();
        t.insert("online".into(), json!(false));
        let k = py_str(h.get("key").unwrap_or(&Value::Null));
        match by.iter_mut().find(|(x, _)| *x == k) {
            Some(e) => e.1 = t,
            None => by.push((k, t)),
        }
    }
    for o in online {
        let k = py_str(&o["key"]);
        let i = match by.iter().position(|(x, _)| *x == k) {
            Some(i) => i,
            None => {
                let t = json!({"key": o["key"], "login": o.get("login").cloned().unwrap_or(json!("")), "pc": o.get("pc").cloned().unwrap_or(json!("")),
                    "version": "", "firstAt": "", "lastAt": o.get("at").cloned().unwrap_or(json!("")),
                    "sessionAt": o.get("since").cloned().unwrap_or(json!("")), "sessions": 0, "totalSec": 0, "versions": {}});
                by.push((k, t.as_object().cloned().unwrap()));
                by.len() - 1
            }
        };
        let t = &mut by[i].1;
        t.insert("online".into(), json!(true));
        // いま動いている版は在席のほうが新しい（記録は最大60秒遅れる）
        if truthy(o.get("version").unwrap_or(&Value::Null)) {
            t.insert("version".into(), o["version"].clone());
        }
        if truthy(o.get("shell").unwrap_or(&Value::Null)) {
            t.insert("shell".into(), o["shell"].clone());
        }
    }
    let mut terms: Vec<Map<String, Value>> = Vec::new();
    for (_, mut t) in by {
        let k = t.get("key").cloned().unwrap_or(Value::Null);
        let role = role_of(roles, &k);
        let counted = counts_for_latest(role);
        let sh = text(t.get("shell"));
        let shell_outdated = counted && !placed_shell.is_empty() && !["", "?"].contains(&sh.as_str()) && sh != placed_shell;
        let version = text(t.get("version"));
        let outdated = counted && ((!latest.is_empty() && version_key(&version) < lk) || shell_outdated);
        t.insert("role".into(), json!(role.unwrap_or("")));
        t.insert("counted".into(), json!(counted));
        t.insert("shell".into(), json!(sh));
        t.insert("shellOutdated".into(), json!(shell_outdated));
        t.insert("outdated".into(), json!(outdated));
        terms.push(t);
    }
    // 古い版が先・その中は最後に使った順（どちらも安定）
    terms.sort_by_key(|t| std::cmp::Reverse(text(t.get("lastAt"))));
    terms.sort_by_key(|t| !t["outdated"].as_bool().unwrap_or(false));
    let mut users: Vec<Map<String, Value>> = Vec::new();
    for t in &terms {
        let login = text(t.get("login"));
        let u = match users.iter().position(|u| u["login"] == json!(login)) {
            Some(i) => i,
            None => {
                users.push(
                    json!({"login": login, "terminals": 0, "pcs": [], "sessions": 0, "totalSec": 0, "lastAt": "", "versions": [], "online": false, "outdated": false, "counted": false})
                        .as_object()
                        .cloned()
                        .unwrap(),
                );
                users.len() - 1
            }
        };
        let u = &mut users[u];
        let add = |u: &mut Map<String, Value>, k: &str, n: i64| {
            u.insert(k.into(), json!(u[k].as_i64().unwrap_or(0) + n));
        };
        add(u, "terminals", 1);
        u["pcs"].as_array_mut().unwrap().push(json!(text(t.get("pc"))));
        add(u, "sessions", int_of(t.get("sessions")));
        add(u, "totalSec", int_of(t.get("totalSec")));
        let last = text(u.get("lastAt")).max(text(t.get("lastAt")));
        u.insert("lastAt".into(), json!(last));
        let v = json!(text(t.get("version")));
        if !u["versions"].as_array().unwrap().contains(&v) {
            u["versions"].as_array_mut().unwrap().push(v);
        }
        for (k, src) in [("online", "online"), ("outdated", "outdated"), ("counted", "counted")] {
            let on = u[k].as_bool().unwrap_or(false) || t.get(src).is_some_and(truthy);
            u.insert(k.into(), json!(on));
        }
    }
    users.sort_by_key(|u| std::cmp::Reverse(text(u.get("lastAt"))));
    users.sort_by_key(|u| !u["outdated"].as_bool().unwrap_or(false));
    for u in &mut users {
        let mut vs: Vec<String> = u["versions"].as_array().unwrap().iter().map(py_str).collect();
        vs.sort_by(|a, b| cmp_key(b, a));
        u.insert("versions".into(), json!(vs));
    }
    let n = |f: &dyn Fn(&Map<String, Value>) -> bool| terms.iter().filter(|t| f(t)).count();
    let counts = json!({"terminals": terms.len(), "users": users.len(),
        "online": n(&|t| t.get("online").is_some_and(truthy)),
        "outdated": n(&|t| t["outdated"] == json!(true)),
        "outdatedOnline": n(&|t| t["outdated"] == json!(true) && t.get("online").is_some_and(truthy))});
    json!({"latestVersion": latest, "myVersion": my_version, "recordingSince": HISTORY_SINCE, "placedShell": placed_shell,
        "excludedRoles": LATEST_EXCLUDED_ROLES, "terminals": terms, "users": users, "counts": counts})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_numbers() {
        assert!(version_key("2.10.0") > version_key("2.9.3"));
        assert!(version_key("") < version_key("0"));
        assert_eq!(version_key("v2.5.1-b3"), vec![2, 5, 1, 3]);
    }

    #[test]
    fn terminal_key_marks_what_it_dropped() {
        assert_eq!(terminal_key(&json!("u"), &json!("PC1")), "PC1@u");
        assert!(terminal_key(&json!("u"), &json!("a/b")).starts_with("a_b@u-"));
        assert_eq!(terminal_key(&json!(""), &json!("")), "@");
        assert!(terminal_key(&json!("u."), &json!("a")).contains("u-"), "末尾の . を落とした");
    }

    #[test]
    fn developers_do_not_set_the_latest_version() {
        let ts = [json!({"key": "a", "version": "3.0.0"}), json!({"key": "b", "version": "2.0.0"})];
        let roles = json!({"a": "開発者", "b": "一般ユーザー"});
        assert_eq!(latest_version(&ts, roles.as_object().unwrap()), "2.0.0");
        assert_eq!(latest_version(&ts, &Map::new()), "3.0.0");
    }
}
