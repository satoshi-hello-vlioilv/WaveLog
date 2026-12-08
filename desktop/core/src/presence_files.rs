//! 在席（`backend/presence.py`）の**ファイルを読む側**（§9.667）: いま繋いでいる端末の一覧・接続の記録・切断の指示。
//!
//! Python の `entries()`・`history_entries()`・`revocation()` と同じ答えを返す。**置き場（在席フォルダ）と「いま」は引数**で受ける
//! （置き場を決めるのは共有の設定＝`presence_dir()`の仕事・時計を持たないので試験で固定できる）。**まだ誰も呼ばない**
//! （呼び手を替えて Python を消すのは次の段）。答えの正は Python で、試験表（`presence_files`）で突き合わせる。
//!
//! **日時の読み方**は WaveLog が書く形だけ（`isoformat()` の `YYYY-MM-DDTHH:MM:SS[.ffffff]`・空白区切り・日付だけ）。
//! Python の `fromisoformat` が読む他の形（`YYYYMMDD`・週番号・区切りが別の字）は**読めない物として捨てる**——
//! 書くのは WaveLog 自身だけなので来ないが、来たときは Python と答えが違う（試験表には入れない）。
//! 時差つき（`Z`・`+09:00`）は Python でも「いま」（時差なし）と引けず読めない物になる＝ここも同じ。

use crate::pyish::{py_int_str, py_str, py_str_or_empty, truthy};
use chrono::{NaiveDate, NaiveDateTime};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

pub const SUFFIX: &str = ".json";
pub const REVOKE_SUFFIX: &str = ".revoke.json";
pub const HISTORY_DIR: &str = "history";
/// 在席とみなす時間（秒）。
pub const TTL_SEC: f64 = 75.0;
/// 切断されたあと、繋ぎ直せるようになるまで（秒）。
pub const REVOKE_COOLDOWN_SEC: f64 = 300.0;

/// `YYYY-MM-DD`＋（`T`か空白＋`HH:MM[:SS[.f…]]`）。時差つき・範囲外・他の形は None。
pub fn parse_naive(s: &str) -> Option<NaiveDateTime> {
    let b = s.as_bytes();
    if b.len() < 10 || !s.is_char_boundary(10) {
        return None;
    }
    let num =
        |t: &str, n: usize| -> Option<u32> { (t.len() == n && t.bytes().all(|c| c.is_ascii_digit())).then(|| t.parse().ok()).flatten() };
    if b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let date = NaiveDate::from_ymd_opt(num(&s[0..4], 4)? as i32, num(&s[5..7], 2)?, num(&s[8..10], 2)?)?;
    if b.len() == 10 {
        return date.and_hms_opt(0, 0, 0);
    }
    if b[10] != b'T' && b[10] != b' ' {
        return None;
    }
    let t = &s[11..];
    let (hms, frac) = match t.split_once('.') {
        Some((h, f)) => (h, Some(f)),
        None => (t, None),
    };
    let mut parts = hms.split(':');
    let h = num(parts.next()?, 2)?;
    let m = num(parts.next()?, 2)?;
    let sec = match parts.next() {
        Some(x) => num(x, 2)?,
        None => 0,
    };
    if parts.next().is_some() || (frac.is_some() && hms.matches(':').count() < 2) {
        return None;
    }
    let micro = match frac {
        Some(f) if !f.is_empty() && f.bytes().all(|c| c.is_ascii_digit()) => format!("{:0<6}", &f[..f.len().min(6)]).parse::<u32>().ok()?,
        Some(_) => return None,
        None => 0,
    };
    date.and_hms_micro_opt(h, m, sec, micro)
}

/// `at` の日時から「いま」までの秒（負は0）。読めなければ None（Python の `_age_sec`）。
fn age_sec(entry: &Map<String, Value>, now: NaiveDateTime) -> Option<f64> {
    let at = parse_naive(entry.get("at")?.as_str()?)?;
    let micros = (now - at).num_microseconds()?;
    Some((micros as f64 / 1e6).max(0.0))
}

/// 接続した時刻から「いま」までの秒（読めなければ None・負は0）。Python の `_since_sec`。
fn since_sec(since: Option<&Value>, now: NaiveDateTime) -> Value {
    let Some(Value::String(s)) = since.filter(|v| truthy(v)) else {
        return Value::Null;
    };
    match parse_naive(s).and_then(|t| (now - t).num_microseconds()) {
        Some(us) => json!(((us as f64 / 1e6) as i64).max(0)),
        None => Value::Null,
    }
}

/// 辞書として読めて空でない JSON（Python の `_read_json`・空は「無い」と同じ扱い）。
fn read_json(path: &Path) -> Option<Map<String, Value>> {
    let text = std::fs::read_to_string(path).ok()?;
    match serde_json::from_str::<Value>(&text).ok()? {
        Value::Object(m) if !m.is_empty() => Some(m),
        _ => None,
    }
}

/// `*.json` を名前順に（Python の `sorted(d.glob('*.json'))`・読めない置き場は空）。Windows は大小を区別しない。
fn json_files(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            let hit = if cfg!(windows) { n.to_lowercase().ends_with(SUFFIX) } else { n.ends_with(SUFFIX) };
            hit.then(|| (n, e.path()))
        })
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

/// Python の `Path.stem`（最後の `.json` を外す・名前が `.json` だけならそのまま）。
fn stem_of(name: &str) -> String {
    if name.len() > SUFFIX.len() {
        name[..name.len() - SUFFIX.len()].to_string()
    } else {
        name.to_string()
    }
}

/// その端末に効いている切断の指示（無ければ None）。冷却が切れたら効かない。
pub fn revocation(dir: &Path, key: &str, now: NaiveDateTime) -> Option<Value> {
    let data = read_json(&dir.join(format!("{key}{REVOKE_SUFFIX}")))?;
    let age = age_sec(&data, now).filter(|a| *a <= REVOKE_COOLDOWN_SEC)?;
    let s = |k: &str| py_str_or_empty(data.get(k).unwrap_or(&Value::Null));
    Some(json!({"by": s("by"), "byPc": s("byPc"), "reason": s("reason"), "at": s("at"),
                "remainingSec": ((REVOKE_COOLDOWN_SEC - age) as i64).max(0)}))
}

/// いま繋いでいる端末の一覧（新しい順）。期限（75秒）を過ぎた在席・読めない在席は数えない。
pub fn entries(dir: &Path, now: NaiveDateTime) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for (name, path) in json_files(dir) {
        if name.ends_with(REVOKE_SUFFIX) {
            continue;
        }
        let Some(entry) = read_json(&path) else { continue };
        let Some(age) = age_sec(&entry, now).filter(|a| *a <= TTL_SEC) else { continue };
        let s = |k: &str| py_str_or_empty(entry.get(k).unwrap_or(&Value::Null));
        let key = match entry.get("key").filter(|v| truthy(v)) {
            Some(k) => k.clone(),
            None => json!(stem_of(&name)),
        };
        let rev = revocation(dir, &py_str(&key), now).unwrap_or(Value::Null);
        out.push(json!({"key": key, "login": s("login"), "pc": s("pc"), "mode": s("mode"), "role": s("role"), "view": s("view"),
                        "at": s("at"), "version": s("version"), "shell": s("shell"), "since": s("since"),
                        "durationSec": since_sec(entry.get("since"), now), "idleSec": age as i64, "revoked": rev}));
    }
    out.sort_by(|a, b| b["at"].as_str().cmp(&a["at"].as_str()));
    out
}

fn int_of(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        Some(Value::Bool(true)) => 1,
        Some(Value::String(s)) => py_int_str(s).unwrap_or(0),
        _ => 0,
    }
}

/// これまでに繋いだ端末の記録（`history/` の中・名前順）。数が読めない記録は Python では例外になるが、ここでは 0 として読む。
pub fn history_entries(dir: &Path) -> Vec<Value> {
    let d = dir.join(HISTORY_DIR);
    if !d.exists() {
        return Vec::new();
    }
    json_files(&d)
        .into_iter()
        .filter_map(|(name, path)| {
            let h = read_json(&path)?;
            let s = |k: &str| py_str_or_empty(h.get(k).unwrap_or(&Value::Null));
            let key = match h.get("key").filter(|v| truthy(v)) {
                Some(k) => py_str(k),
                None => stem_of(&name),
            };
            let versions = match h.get("versions") {
                Some(Value::Object(m)) => Value::Object(m.clone()),
                _ => json!({}),
            };
            Some(json!({"key": key, "login": s("login"), "pc": s("pc"), "version": s("version"), "firstAt": s("firstAt"),
                        "lastAt": s("lastAt"), "sessionAt": s("sessionAt"), "sessions": int_of(h.get("sessions")),
                        "totalSec": int_of(h.get("totalSec")), "versions": versions, "shell": s("shell")}))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> NaiveDateTime {
        parse_naive(s).unwrap()
    }

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wl-presfiles-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(d.join(HISTORY_DIR)).unwrap();
        d
    }

    #[test]
    fn iso_forms() {
        assert!(parse_naive("2026-12-08T13:27:35").is_some());
        assert!(parse_naive("2026-12-08 13:27").is_some());
        assert!(parse_naive("2026-12-08T13:27:35.123456789").is_some());
        assert!(parse_naive("2026-12-08").is_some());
        for bad in [
            "",
            "x",
            "2026-12-08T13:27:35Z",
            "2026-12-08T13:27:35+09:00",
            "2026-13-01",
            "2026-02-30",
            "2026-12-08T24:00:00",
            "2026-12-08T13",
            "2026-12-08T13:27.5",
            "2026-12-08T13:27:35.",
            "20261208",
            "2026-12-08X13:27",
        ] {
            assert!(parse_naive(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn ttl_and_order() {
        let d = scratch("ttl");
        let w = |n: &str, t: &str| std::fs::write(d.join(n), t).unwrap();
        w("a.json", r#"{"key":"a@u","login":"u","pc":"a","at":"2026-12-08T13:00:00","since":"2026-12-08T12:00:00","version":"2.5"}"#);
        w("b.json", r#"{"login":"v","pc":"b","at":"2026-12-08T13:00:30"}"#);
        w("old.json", r#"{"key":"old","at":"2026-12-08T12:00:00"}"#);
        w("bad.json", "{broken");
        w("none.json", r#"{"key":"n"}"#);
        w("a@u.revoke.json", r#"{"by":"m","byPc":"p","reason":"r","at":"2026-12-08T12:59:00"}"#);
        let r = entries(&d, at("2026-12-08T13:00:45"));
        assert_eq!(r.len(), 2);
        assert_eq!(r[0]["key"], "b");
        assert_eq!(r[1]["key"], "a@u");
        assert_eq!(r[1]["idleSec"], 45);
        assert_eq!(r[1]["durationSec"], 3645);
        assert_eq!(r[0]["durationSec"], Value::Null);
        assert_eq!(r[1]["revoked"]["remainingSec"], 195);
        assert_eq!(r[0]["revoked"], Value::Null);
        // 期限ちょうど（75秒）は数え、超えたら数えない
        assert_eq!(entries(&d, at("2026-12-08T13:01:15")).len(), 2);
        assert_eq!(entries(&d, at("2026-12-08T13:01:16")).len(), 1);
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn revoke_cooldown_and_future() {
        let d = scratch("rev");
        std::fs::write(d.join("k.revoke.json"), r#"{"by":"m","at":"2026-12-08T13:00:00"}"#).unwrap();
        assert_eq!(revocation(&d, "k", at("2026-12-08T13:05:00")).unwrap()["remainingSec"], 0);
        assert!(revocation(&d, "k", at("2026-12-08T13:05:01")).is_none());
        // 未来の時刻は経過0（時計のずれ）
        assert_eq!(revocation(&d, "k", at("2026-12-08T12:00:00")).unwrap()["remainingSec"], 300);
        assert!(revocation(&d, "zz", at("2026-12-08T13:00:00")).is_none());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn history_shape() {
        let d = scratch("hist");
        std::fs::write(d.join("history/x@u.json"), r#"{"login":"u","pc":"x","sessions":"3","totalSec":12.9,"versions":{"2.5":"t"}}"#)
            .unwrap();
        std::fs::write(d.join("history/e.json"), "{}").unwrap();
        let h = history_entries(&d);
        assert_eq!(h.len(), 1);
        assert_eq!(h[0]["key"], "x@u");
        assert_eq!(h[0]["sessions"], 3);
        assert_eq!(h[0]["totalSec"], 12);
        assert_eq!(history_entries(&d.join("nowhere")).len(), 0);
        std::fs::remove_dir_all(&d).ok();
    }
}
