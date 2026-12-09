//! 共有マスタの錠（`backend/master_share.py` の `_read_lock`・`_expired`・`lock_status`・`_is_mine`・`acquire_lock`・`writes_master`）の
//! **純粋な判定**（§9.670）。錠のファイルの字・「いま」・名乗りを引数で受け、答えだけ返す。
//!
//! 答えの正は Python で、試験表（`master_lock`・`tests/lib/parity_cases.py`）で突き合わせる。**まだ誰も呼ばない**。
//! 錠のファイルを書く・消す・待つ・共有の置き場を決める側は Python のまま。
//! 日時は `presence_files::parse_naive` が読める形（時差なし）だけ。時差つき・読めない形は「期限切れ」（Python は
//! 時差つきと素の日時を比べて例外 → 期限切れに倒す）。

use crate::presence_files::parse_naive;
use chrono::{Duration, NaiveDateTime};
use serde_json::{json, Map, Value};

pub const LOCK_TTL_SEC_DEFAULT: i64 = 20;
pub const LOCK_FILE: &str = "master.lock.json";
/// この段（Blueprint）の非 GET はマスタを書きうる（`WRITING_BLUEPRINTS`）。
pub const WRITING_BLUEPRINTS: [&str; 5] = ["masters", "path_config", "master_tables", "schedule", "measurement"];
/// 上の段に居るがマスタは書かない非 GET（`NON_MASTER_ENDPOINTS`）。
pub const NON_MASTER_ENDPOINTS: [&str; 4] = [
    "masters.dashboard_query",
    "masters.dashboard_fields",
    "path_config.storage_layout_prepare",
    "path_config.storage_layout_local_config",
];

/// 錠のファイルの字 → 辞書（読めない・辞書でない・無いは None。Python の `_read_lock`）。
pub fn read_lock(text: Option<&str>) -> Option<Map<String, Value>> {
    match serde_json::from_str::<Value>(text?).ok()? {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

fn s(m: &Map<String, Value>, k: &str) -> String {
    match m.get(k) {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(x)) => x.clone(),
        Some(other) => other.to_string(),
    }
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::String(x)) => !x.is_empty(),
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0).unwrap_or(true),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
        Some(Value::Bool(true)) => true,
    }
}

fn expires_at(lock: &Map<String, Value>) -> Option<NaiveDateTime> {
    parse_naive(lock.get("expires_at")?.as_str()?)
}

/// 期限が切れているか（錠が無い・期限が空・読めないも切れている）。Python の `_expired`。
pub fn expired(lock: Option<&Map<String, Value>>, now: NaiveDateTime) -> bool {
    let Some(l) = lock.filter(|l| !l.is_empty()) else { return true };
    if !truthy(l.get("expires_at")) {
        return true;
    }
    match expires_at(l) {
        Some(t) => t <= now,
        None => true,
    }
}

/// 画面へ渡す錠の状態（Python の `lock_status`）。
pub fn lock_status(lock: Option<&Map<String, Value>>, now: NaiveDateTime) -> Value {
    match lock {
        Some(l) if !expired(Some(l), now) => json!({
            "locked": true, "holderLogin": l.get("holder_login").cloned().unwrap_or(json!("")),
            "holderPc": l.get("holder_pc").cloned().unwrap_or(json!("")),
            "expiresAt": l.get("expires_at").cloned().unwrap_or(Value::Null)}),
        _ => json!({"locked": false}),
    }
}

/// その錠はこの端末のものか（端末の呼び名とログイン ID・名乗れない端末は「自分」と言わない。Python の `_is_mine`）。
pub fn is_mine(lock: Option<&Map<String, Value>>, login_id: &str, pc_name: &str) -> bool {
    let Some(l) = lock.filter(|l| !l.is_empty()) else { return false };
    let pc = pc_name.trim();
    !pc.is_empty() && s(l, "holder_pc").trim() == pc && s(l, "holder_login").trim() == login_id.trim()
}

/// 取れるか。他の端末の生きた錠があれば `Err((持ち主のログイン, 端末, あと何秒))`（あと秒は1以上・読めなければ1）。
pub fn can_acquire(
    lock: Option<&Map<String, Value>>,
    login_id: &str,
    pc_name: &str,
    now: NaiveDateTime,
) -> Result<(), (String, String, i64)> {
    match lock {
        Some(l) if !l.is_empty() && !expired(Some(l), now) && !is_mine(Some(l), login_id, pc_name) => {
            let remaining = expires_at(l).and_then(|t| (t - now).num_microseconds()).map(|us| (us as f64 / 1e6) as i64).unwrap_or(1).max(1);
            Err((s(l, "holder_login"), s(l, "holder_pc"), remaining))
        }
        _ => Ok(()),
    }
}

/// Python の `datetime.isoformat()`（マイクロ秒が0なら省く）。
pub fn isoformat(t: NaiveDateTime) -> String {
    let base = t.format("%Y-%m-%dT%H:%M:%S").to_string();
    let us = t.and_utc().timestamp_subsec_micros();
    if us == 0 {
        base
    } else {
        format!("{base}.{us:06}")
    }
}

/// 書く錠の中身（Python の `acquire_lock` が書く辞書）。
pub fn new_lock(token: &str, login_id: &str, pc_name: &str, now: NaiveDateTime, ttl_sec: i64) -> Value {
    json!({"token": token, "holder_login": login_id, "holder_pc": pc_name,
           "acquired_at": isoformat(now), "expires_at": isoformat(now + Duration::seconds(ttl_sec))})
}

/// このリクエストはマスタを書きうるか（共有でなければ常に false。Python の `writes_master`）。
pub fn writes_master(shared: bool, blueprint: &str, method: &str, endpoint: &str) -> bool {
    shared && !method.to_uppercase().eq("GET") && !NON_MASTER_ENDPOINTS.contains(&endpoint) && WRITING_BLUEPRINTS.contains(&blueprint)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> NaiveDateTime {
        parse_naive(s).unwrap()
    }

    #[test]
    fn expiry_and_status() {
        let now = t("2026-12-08T13:00:45");
        let live = read_lock(Some(r#"{"holder_login":"a","holder_pc":"P","expires_at":"2026-12-08T13:01:00"}"#));
        assert!(!expired(live.as_ref(), now));
        assert_eq!(lock_status(live.as_ref(), now)["locked"], json!(true));
        let edge = read_lock(Some(r#"{"expires_at":"2026-12-08T13:00:45"}"#));
        assert!(expired(edge.as_ref(), now));
        assert!(expired(None, now));
        assert!(expired(read_lock(Some(r#"{"expires_at":"2026-12-08T13:01:00Z"}"#)).as_ref(), now));
        assert_eq!(read_lock(Some("[1]")), None);
    }

    #[test]
    fn acquire_decision_and_payload() {
        let now = t("2026-12-08T13:00:45");
        let other = read_lock(Some(r#"{"holder_login":"a","holder_pc":"P","expires_at":"2026-12-08T13:01:00"}"#));
        assert_eq!(can_acquire(other.as_ref(), "b", "Q", now), Err(("a".into(), "P".into(), 15)));
        assert_eq!(can_acquire(other.as_ref(), "a", "P", now), Ok(()));
        assert!(can_acquire(other.as_ref(), "a", "", now).is_err());
        let p = new_lock("T", "a", "P", now, 20);
        assert_eq!(p["expires_at"], json!("2026-12-08T13:01:05"));
    }

    #[test]
    fn writes_master_rules() {
        assert!(writes_master(true, "masters", "post", ""));
        assert!(!writes_master(true, "masters", "GET", ""));
        assert!(!writes_master(false, "masters", "POST", ""));
        assert!(!writes_master(true, "masters", "POST", "masters.dashboard_query"));
        assert!(!writes_master(true, "other", "POST", ""));
    }
}
