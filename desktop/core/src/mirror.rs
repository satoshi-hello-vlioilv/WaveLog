//! 共有の読み取り専用 DB の「手元の写し」を**読む側**（`backend/db_mirror.py` の読む部分・§9.649）。
//!
//! 写し方（共有を開く・検査・世代の採番・台帳を書く）は [`crate::mirror_copy`]、周回は [`crate::mirror_service`]。
//! ここは**台帳（`_mirror.json`）を読む**だけ。
//! 写しは `<キー>.g<世代>.sqlite3` という毎回新しい名前で置かれ（§9.108）、台帳の `file` が今読む世代を指す。

use crate::{error_reply, pyish, Ask, Reply};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

const CACHE_DIRNAME: &str = "cache";
const LEDGER_FILE: &str = "_mirror.json";
pub const DEFAULT_INTERVAL_SEC: i64 = 60;
pub const MIN_INTERVAL_SEC: i64 = 10;

/// 写しの置き場（作り直せるファイルの置き場の下）。
pub fn cache_dir(work_dir: &Path) -> PathBuf {
    work_dir.join(CACHE_DIRNAME)
}

/// ファイル名に使える形へ（英数字・`-`・`_` 以外は `_`）。空は `db`。
pub fn safe_key(key: &str) -> String {
    let key = if key.is_empty() { "db" } else { key };
    key.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect()
}

/// 台帳ファイルの置き場所。
pub fn ledger_path(cache: &Path) -> PathBuf {
    cache.join(LEDGER_FILE)
}

/// 世代を入れる前の決まった名前（既にある端末のために読むだけ読む）。
pub fn legacy_path(cache: &Path, key: &str) -> PathBuf {
    cache.join(format!("{}.sqlite3", safe_key(key)))
}

/// 台帳。**読めなければ空**（書きかけ・壊れ・形違いで画面を止めない）。
pub fn load_ledger(cache: &Path) -> Map<String, Value> {
    std::fs::read_to_string(cache.join(LEDGER_FILE))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| if let Value::Object(m) = v { Some(m) } else { None })
        .unwrap_or_default()
}

/// 台帳の1件。旧い形（印だけの平らな辞書）も読む——読めないと、世代を入れた版へ上げた瞬間に全部を写し直すことになる。
pub fn entry(cache: &Path, key: &str) -> Option<Map<String, Value>> {
    let Some(Value::Object(raw)) = load_ledger(cache).remove(key) else {
        return None;
    };
    if raw.contains_key("signature") {
        return Some(raw);
    }
    let mut m = Map::new();
    m.insert("signature".into(), Value::Object(raw));
    m.insert("file".into(), json!(legacy_path(cache, key).file_name().map(|n| n.to_string_lossy().into_owned())));
    Some(m)
}

/// そのデータソースの**今の**写しの置き場（台帳が世代を指していればその世代、無ければ旧来の名前）。
pub fn mirror_path(cache: &Path, key: &str) -> PathBuf {
    match entry(cache, key).and_then(|e| e.get("file").cloned()) {
        Some(f) if pyish::truthy(&f) => cache.join(pyish::py_str(&f)),
        _ => legacy_path(cache, key),
    }
}

/// その元ファイルから作った写し（無ければ None）。元のパスまで照合する——読み込み先を切り替えた直後は
/// 写しの中身がまだ前のファイルのものなので使ってはいけない。
pub fn copied(cache: &Path, key: &str, remote: &str) -> Option<PathBuf> {
    let source = entry(cache, key).and_then(|e| e.get("signature").and_then(|s| s.get("source").cloned()));
    if let Some(s) = source.filter(pyish::truthy) {
        if pyish::py_str(&s) != remote {
            return None;
        }
    }
    let local = mirror_path(cache, key);
    local.exists().then_some(local)
}

/// 一覧が読んでいるデータの「いつのものか」のうち、**ファイルから分かる部分**（`source_info` の前半）。
/// 取れないものは None（「分からない」を 0 や「たった今」にしない）。
pub struct SourceFacts {
    pub mirrored: bool,
    /// 中身がいつのものか（epoch 秒）。写しなら元ファイルの更新時刻（台帳の印）、写していなければ手元のファイルの更新時刻
    pub at: Option<f64>,
    /// 写しをいつ取り込んだか（写しファイル自身の更新時刻）
    pub copied_at: Option<f64>,
}

fn mtime_secs(p: &Path) -> Option<f64> {
    let t = std::fs::metadata(p).ok()?.modified().ok()?;
    Some(t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0))
}

/// **共有をここで stat しない**（共有が不調なとき一覧そのものが止まる）。元の更新時刻は台帳の `signature.mtime_ns` から。
pub fn source_facts(cache: &Path, key: &str, path: Option<&str>) -> SourceFacts {
    let e = entry(cache, key).unwrap_or_default();
    let local = mirror_path(cache, key);
    let mirrored = e.get("file").is_some_and(pyish::truthy) && local.exists();
    let mut out = SourceFacts { mirrored, at: None, copied_at: None };
    if mirrored {
        // Python では bool も数（isinstance(True, int)）
        out.at = match e.get("signature").and_then(|s| s.get("mtime_ns")) {
            Some(Value::Number(n)) => n.as_f64().map(|f| f / 1e9),
            Some(Value::Bool(b)) => Some(f64::from(u8::from(*b)) / 1e9),
            _ => None,
        };
        out.copied_at = mtime_secs(&local);
    } else if let Some(p) = path.filter(|p| !p.is_empty()) {
        out.at = mtime_secs(Path::new(p)); // 写していない手元のファイルは stat してよい
    }
    out
}

/// 写し待ちの文の、一覧の画面に向けた結び。一覧でない画面（測定）は外して使う。
pub const LIST_TAIL: &str = "写し終えると一覧が出ます。";

/// 写しがまだ無いときに画面へ出す文（なぜ無いか＋写し終えたら出ること）。
pub fn not_ready_text(why: &str) -> String {
    let tail = if why.is_empty() { String::new() } else { format!("（{why}）") };
    format!("共有の元ファイルを、まだ手元へ写せていません{tail}。{LIST_TAIL}")
}

// ---------------------------------------------------------------- 状態の控え（§9.651）
/// Python の写す係が周回ごとに書く 1 ファイル（直近の結果・設定・読み込み先）。書くのは Python だけ・ここは読むだけ。
/// 写す係を Rust へ移すとき、書き手ごと置き換わる。
pub const STATE_FILE: &str = "_mirror_state.json";

pub fn state_path(cache: &Path) -> PathBuf {
    cache.join(STATE_FILE)
}

/// 控えを読む。まだ無い・読めない・形が違うなら None（「まだ控えていない」と言う）。
pub fn load_state(cache: &Path) -> Option<Map<String, Value>> {
    let bytes = std::fs::read(state_path(cache)).ok()?;
    match serde_json::from_slice::<Value>(&bytes).ok()? {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

fn num_of(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::Bool(b)) => Some(f64::from(u8::from(*b))), // Python では bool も数
        _ => None,
    }
}

fn item_of<'a>(state: &'a Map<String, Value>, key: &str) -> Option<&'a Map<String, Value>> {
    state.get("items")?.get(key)?.as_object().filter(|m| !m.is_empty())
}

/// そのデータソースが写せていない理由（写す係の直近の結果・無ければ空）。
pub fn reason_of(cache: &Path, key: &str) -> String {
    load_state(cache).and_then(|s| item_of(&s, key).and_then(|m| m.get("reason").map(pyish::py_str_or_empty))).unwrap_or_default()
}

/// その鍵が「データソース」か（読み込み先の控え `sources` に在るか）と、その読み込み先。
pub fn source_path<'a>(state: &'a Map<String, Value>, key: &str) -> Option<Option<&'a str>> {
    let src = state.get("sources")?.as_object()?;
    src.get(key).map(|v| v.as_str())
}

/// その一覧の元データは「いつのものか」（`db_mirror.source_info`）。**共有を見に行かない**。
/// 取れないものは None（「分からない」を 0 や「たった今」にしない）。
pub fn source_info(cache: &Path, key: &str, path: Option<&str>, state: &Map<String, Value>) -> Value {
    let f = source_facts(cache, key, path);
    let st = item_of(state, key);
    json!({
        "at": f.at,
        "mirrored": f.mirrored,
        "copiedAt": f.copied_at,
        "checkedAt": st.and_then(|m| num_of(m.get("at"))),
        "newer": st.and_then(|m| m.get("newer")).map(pyish::truthy),
        "mode": update_mode_of(state.get("mode").and_then(Value::as_str)),
    })
}

/// 共有 DB の写しの状態（`GET /api/db-mirror`）。置き場の答えは呼ぶ側が渡す。
pub fn status_doc(cache: &Path, state: &Map<String, Value>, relocated_reason: &str) -> Value {
    json!({
        "ok": true,
        "enabled": state.get("enabled").is_none_or(pyish::truthy),
        "interval_sec": state.get("intervalSec").map_or(DEFAULT_INTERVAL_SEC, interval_of),
        "cacheDir": cache.to_string_lossy(),
        "cacheRelocated": !relocated_reason.is_empty(),
        "cacheRelocatedReason": relocated_reason,
        "cacheCloudSync": crate::paths::cloud_sync_hint(&cache.to_string_lossy()),
        "replaceStats": state.get("replaceStats").cloned().unwrap_or_else(|| json!({})),
        "items": state.get("items").cloned().unwrap_or_else(|| json!({})),
    })
}

/// 設定（写して読むか・自動か手動か・間隔）は控えの値でなく**マスタの今の値**で答える（控えは周回の頭の値で、変えた直後は古い）。
/// 読み込み先と直近の結果は控えのまま（写す係のメモリにしか無い）。
pub fn with_live_config(state: &Map<String, Value>, cfg: &Map<String, Value>) -> Map<String, Value> {
    let get = |k: &str| crate::master::path_config_value(cfg, k);
    let mut s = state.clone();
    s.insert("enabled".into(), json!(enabled_of(get("db_mirror_enabled").as_deref())));
    s.insert("mode".into(), json!(update_mode_of(get("db_mirror_update").as_deref())));
    let sec = get("db_mirror_interval_sec").map_or(json!(DEFAULT_INTERVAL_SEC), Value::String);
    s.insert("intervalSec".into(), json!(interval_of(&sec)));
    s
}

// ---------------------------------------------------------------- ルート
fn cache_and_state() -> Result<(PathBuf, Map<String, Value>), Reply> {
    let Some(root) = crate::env::root() else {
        return Err(error_reply(503, "root_unset", "アプリの置き場が決まっていません。"));
    };
    let cache = cache_dir(&crate::paths::work_dir(root, &crate::paths::std_env));
    match load_state(&cache) {
        Some(s) => Ok((cache, with_live_config(&s, &crate::master::path_config(root, &crate::paths::std_env)))),
        None => Err(error_reply(503, "copying", "共有の写しの状態を、まだ控えていません。しばらくしてからもう一度開いてください。")),
    }
}

/// 本番の `source_info`（写しの控えから。控えが無ければ None）。
pub fn live_source_info(key: &str, path: &Path) -> Option<Value> {
    let (cache, state) = cache_and_state().ok()?;
    Some(source_info(&cache, key, Some(&path.to_string_lossy()), &state))
}

pub fn api_get(_ask: &Ask) -> Reply {
    match cache_and_state() {
        Ok((cache, state)) => {
            let root = crate::env::root().expect("cache_and_state が確かめた");
            let why = crate::paths::work_dir_reason(root, &crate::paths::std_env);
            Reply::json(200, &status_doc(&cache, &state, &why))
        }
        Err(r) => r,
    }
}

pub fn source_get(ask: &Ask) -> Reply {
    let key = crate::query::get(ask.query, "db").unwrap_or_default();
    let key = pyish::py_strip(&key);
    match cache_and_state() {
        Ok((cache, state)) => match source_path(&state, key) {
            None => Reply::json(404, &json!({"error": "データソースがありません。"})),
            Some(path) => Reply::json(200, &json!({"ok": true, "source": source_info(&cache, key, path, &state)})),
        },
        Err(r) => r,
    }
}

// ---------------------------------------------------------------- 写せない理由の言葉（§9.619）
const DENIED_WORDS: [&str; 5] = ["winerror 5]", "errno 13", "permission", "アクセスが拒否", "access is denied"];

/// 種類 → (人の言葉の一文, 次の一手の札, 自動で直るか, 詳しい手立て)
fn explain_words(kind: &str) -> (&'static str, &'static str, bool, &'static str) {
    match kind {
        "busy" => ("ほかの PC が書いている途中です", "自動で写し直します", true, ""),
        "changing" => ("写しているあいだにファイルが変わりました", "自動で写し直します", true, ""),
        "denied" => (
            "共有のファイルを読む権限がありません",
            "要対応: 読む権限",
            false,
            "読み取り権限を、この PC の Windows アカウントに付けてもらってください。",
        ),
        "unreachable" => (
            "共有のファイルに届きません",
            "要対応: つながり",
            false,
            "ネットワークと共有フォルダの場所を確かめてください（つながれば自動で写します）。",
        ),
        "broken" => (
            "共有のファイルを SQLite として読めません（壊れているか書きかけです）",
            "要対応: 書いた PC で確かめる",
            false,
            "そのファイルを書いた PC で一覧が開けるかを確かめてください。",
        ),
        _ => (
            "手元へ写せません（この PC の写しの置き場に書けません）",
            "要対応: この PC の置き場",
            false,
            "共通設定の「作り直せるファイル」の置き場に書けるかを確かめてください。",
        ),
    }
}

/// 直近の結果（`refresh_one` の戻り）が写せていないなら、その種類と人の言葉。写せていれば Null。
pub fn explain(result: &Value) -> Value {
    let get = |k: &str| result.get(k).cloned().unwrap_or(Value::Null);
    if !pyish::truthy(result) || pyish::truthy(&get("updated")) || pyish::truthy(&get("skipped")) || !pyish::truthy(&get("reason")) {
        return Value::Null;
    }
    let why = pyish::py_str(&get("reason"));
    let denied = |text: &str| {
        let low = text.to_lowercase();
        DENIED_WORDS.iter().any(|w| low.contains(w))
    };
    let kind = if pyish::truthy(&get("unreachable")) {
        let text = format!("{}{why}", pyish::py_str_or_empty(&get("error")));
        if denied(&text) {
            "denied"
        } else {
            "unreachable"
        }
    } else if pyish::truthy(&get("busy")) {
        if why.contains("入れ替わった") {
            "changing"
        } else {
            "busy"
        }
    } else if why.starts_with("写しが正しくない") {
        "broken"
    } else if why.starts_with("写せませんでした") {
        if denied(&why) {
            "denied"
        } else {
            "local"
        }
    } else {
        "local"
    };
    let (say, act, auto, hint) = explain_words(kind);
    json!({"kind": kind, "say": say, "act": act, "auto": auto, "hint": hint, "detail": why})
}

// ---------------------------------------------------------------- 設定（値は呼ぶ側が渡す）
// 値の出どころ（パス設定マスタ）は P4 で移す。ここは「値 → 答え」だけ。

/// 写して読むか。既定は有効（`db_mirror_enabled`）。
pub fn enabled_of(v: Option<&str>) -> bool {
    let t = pyish::py_strip(v.filter(|s| !s.is_empty()).unwrap_or("auto")).to_lowercase();
    !matches!(t.as_str(), "off" | "no" | "false" | "0")
}

/// 写しを**自分で更新するか**（`db_mirror_update`）。`auto`＝元が変われば写し直す（既定）／`manual`＝「再読込」のときだけ。
pub fn update_mode_of(v: Option<&str>) -> &'static str {
    let t = pyish::py_strip(v.filter(|s| !s.is_empty()).unwrap_or("auto")).to_lowercase();
    if t == "manual" {
        "manual"
    } else {
        "auto"
    }
}

/// 周回の間隔（秒）。読めなければ既定、下限 10 秒（`db_mirror_interval_sec`）。
pub fn interval_of(v: &Value) -> i64 {
    let f = match v {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::String(s) => pyish::py_float(s),
        _ => None,
    };
    match f {
        Some(f) if f.is_finite() => (f.trunc() as i64).max(MIN_INTERVAL_SEC),
        _ => DEFAULT_INTERVAL_SEC,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wl-mirror-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn keys_become_file_names() {
        assert_eq!(safe_key("SIKALOT"), "SIKALOT");
        assert_eq!(safe_key("records:設備A/1"), "records_設備A_1");
        assert_eq!(safe_key(""), "db");
    }

    #[test]
    fn ledger_points_at_the_generation_and_reads_the_old_shape() {
        let c = temp("ledger");
        assert_eq!(mirror_path(&c, "K"), c.join("K.sqlite3")); // 台帳なし → 旧来の名前
        std::fs::write(
            c.join(LEDGER_FILE),
            r#"{"K":{"signature":{"source":"/s/k.db","size":3,"mtime_ns":1700000000500000000},"file":"K.g7.sqlite3"},
                "OLD":{"source":"/s/o.db","size":1,"mtime_ns":1}}"#,
        )
        .unwrap();
        assert_eq!(mirror_path(&c, "K"), c.join("K.g7.sqlite3"));
        assert_eq!(mirror_path(&c, "OLD"), c.join("OLD.sqlite3"));
        assert_eq!(entry(&c, "OLD").unwrap()["signature"]["size"], json!(1));
        assert!(copied(&c, "K", "/s/k.db").is_none()); // 写しの実体が無い
        std::fs::write(c.join("K.g7.sqlite3"), b"x").unwrap();
        assert_eq!(copied(&c, "K", "/s/k.db"), Some(c.join("K.g7.sqlite3")));
        assert!(copied(&c, "K", "/other.db").is_none()); // 読み込み先が変わった直後は使わない
        let f = source_facts(&c, "K", None);
        assert!(f.mirrored && f.copied_at.is_some());
        assert_eq!(f.at, Some(1_700_000_000.5));
        std::fs::remove_dir_all(&c).ok();
    }

    #[test]
    fn a_broken_ledger_is_empty() {
        let c = temp("broken");
        for text in ["", "[1]", "{oops", "\"x\""] {
            std::fs::write(c.join(LEDGER_FILE), text).unwrap();
            assert!(load_ledger(&c).is_empty(), "{text}");
        }
        std::fs::remove_dir_all(&c).ok();
    }

    #[test]
    fn explains_why_it_could_not_copy() {
        let r = |v: Value| explain(&v)["kind"].as_str().map(str::to_string);
        assert_eq!(explain(&Value::Null), Value::Null);
        assert_eq!(explain(&json!({"updated": true, "reason": "x"})), Value::Null);
        assert_eq!(
            r(json!({"unreachable": true, "reason": "a", "error": "[WinError 5] アクセスが拒否されました"})).as_deref(),
            Some("denied")
        );
        assert_eq!(r(json!({"unreachable": true, "reason": "a"})).as_deref(), Some("unreachable"));
        assert_eq!(r(json!({"busy": true, "reason": "入れ替わった"})).as_deref(), Some("changing"));
        assert_eq!(r(json!({"busy": true, "reason": "書き途中"})).as_deref(), Some("busy"));
        assert_eq!(r(json!({"reason": "写しが正しくない: x"})).as_deref(), Some("broken"));
        assert_eq!(r(json!({"reason": "写せませんでした: Permission denied"})).as_deref(), Some("denied"));
        assert_eq!(r(json!({"reason": "写せませんでした: disk"})).as_deref(), Some("local"));
    }

    #[test]
    fn settings_read_like_python() {
        assert!(enabled_of(None) && enabled_of(Some(" ON ")) && !enabled_of(Some("Off")) && !enabled_of(Some(" 0 ")));
        assert_eq!(update_mode_of(Some(" Manual ")), "manual");
        assert_eq!(update_mode_of(Some("x")), "auto");
        assert_eq!(interval_of(&json!(5)), 10);
        assert_eq!(interval_of(&json!("120.9")), 120);
        assert_eq!(interval_of(&json!("abc")), 60);
        assert_eq!(interval_of(&Value::Null), 60);
        assert_eq!(not_ready_text(""), "共有の元ファイルを、まだ手元へ写せていません。写し終えると一覧が出ます。");
    }

    #[test]
    fn state_file_gives_status_and_source() {
        let c = temp("state");
        assert!(load_state(&c).is_none(), "控えが無い");
        std::fs::write(state_path(&c), "[1]").unwrap();
        assert!(load_state(&c).is_none(), "形が違う");
        std::fs::write(
            state_path(&c),
            r#"{"enabled":false,"mode":"manual","intervalSec":5,"replaceStats":{"a":{"retried":1}},
                "sources":{"K":"/s/k.db","N":null},"items":{"K":{"at":1700000100.5,"newer":true,"reason":"x"}}}"#,
        )
        .unwrap();
        let st = load_state(&c).unwrap();
        assert_eq!(source_path(&st, "K"), Some(Some("/s/k.db")));
        assert_eq!(source_path(&st, "N"), Some(None));
        assert_eq!(source_path(&st, "Z"), None, "データソースではない鍵");
        let info = source_info(&c, "K", Some("/s/k.db"), &st);
        assert_eq!(info["checkedAt"], json!(1700000100.5));
        assert_eq!(info["newer"], json!(true));
        assert_eq!(info["mode"], json!("manual"));
        assert_eq!(info["mirrored"], json!(false));
        let none = source_info(&c, "N", None, &st);
        assert!(none["checkedAt"].is_null() && none["newer"].is_null(), "確かめていなければ分からない");
        let doc = status_doc(&c, &st, "共有の上");
        assert_eq!(doc["enabled"], json!(false));
        assert_eq!(doc["interval_sec"], json!(10), "下限");
        assert_eq!(doc["cacheRelocated"], json!(true));
        assert_eq!(doc["items"]["K"]["reason"], json!("x"));
        assert_eq!(doc["replaceStats"]["a"]["retried"], json!(1));
        let empty = status_doc(&c, &Map::new(), "");
        assert_eq!(empty["enabled"], json!(true));
        assert_eq!(empty["interval_sec"], json!(60));
    }

    #[test]
    fn live_config_overrides_the_state_file() {
        let st: Map<String, Value> = serde_json::from_str(r#"{"enabled":true,"mode":"auto","intervalSec":60,"items":{}}"#).unwrap();
        let cfg: Map<String, Value> =
            serde_json::from_str(r#"{"db_mirror_enabled":"off","db_mirror_update":"manual","db_mirror_interval_sec":"5"}"#).unwrap();
        let live = with_live_config(&st, &cfg);
        assert_eq!(
            (live["enabled"].clone(), live["mode"].clone(), live["intervalSec"].clone()),
            (json!(false), json!("manual"), json!(10))
        );
        let dflt = with_live_config(&st, &Map::new());
        assert_eq!((dflt["enabled"].clone(), dflt["mode"].clone(), dflt["intervalSec"].clone()), (json!(true), json!("auto"), json!(60)));
        assert!(live.contains_key("items"), "控えのほかの項目はそのまま");
    }
}
