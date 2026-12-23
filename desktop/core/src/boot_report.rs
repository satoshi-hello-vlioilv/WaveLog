//! 起動の状況（`GET /api/boot-report`・§9.316）と、失敗の「そのとき」の記録（`GET /api/feedback/context`・§9.578）。
//!
//! どちらも**読むだけ・部分的にでも返す**（1つ読めないだけで「何も分からない」にしない）。起動の不具合は起動した端末でしか
//! 分からないので、いまの版・置き場・直近の起動のログを、そのまま貼れる1つの文章にする（[`text_of`]。画面は組み立て直さない）。
//!
//! Python の素性（実行ファイル・版・起動時刻・起動前の確認）は Python にしか分からないので、起動のときに1回だけ
//! 名乗ってもらって控える（[`python_post`]）。Python が無くなったら、この控えごと消す。

use crate::logs;
use crate::pyish::{py_int_str, py_str};
use crate::sort_order::group_thousands;
use crate::{access_service, paths, query, Ask, Reply};
use chrono::{DateTime, Duration, Local};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::sync::Mutex;

/// 直近の起動が見つからないときに末尾から出す件数（見つかったときの上限でもある）。
const BOOT_LIMIT: usize = 400;
const BEFORE_MIN: i64 = 10;
const AFTER_MIN: i64 = 2;
const CONTEXT_TOP: usize = 12;
const STAMP: &str = "%Y-%m-%d %H:%M:%S";

// ---------------------------------------------------------------- Python の名乗り
static PYTHON: Mutex<Option<Map<String, Value>>> = Mutex::new(None);

/// 起動した Python が素性を名乗る（`backend/launcher/services.py`・1回だけ）。
pub fn python_post(ask: &Ask) -> Reply {
    let Ok(Value::Object(m)) = serde_json::from_slice::<Value>(ask.body) else {
        return Reply::json(400, &json!({"ok": false, "error": "本文が JSON の辞書ではありません。"}));
    };
    *PYTHON.lock().unwrap_or_else(|e| e.into_inner()) = Some(m);
    Reply::json(200, &json!({"ok": true}))
}

/// Python が起動した時刻（秒）。まだ名乗っていなければ None。
pub(crate) fn python_started() -> Option<f64> {
    let g = PYTHON.lock().unwrap_or_else(|e| e.into_inner());
    let at = chrono::NaiveDateTime::parse_from_str(g.as_ref()?.get("startedAt")?.as_str()?, STAMP).ok()?;
    Some(at.and_local_timezone(Local).earliest()?.timestamp() as f64)
}

fn python() -> Map<String, Value> {
    PYTHON.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_else(|| {
        let why = "Python がまだ名乗っていません（起動の途中か、起動できていません）";
        json!({"readyMismatch": [why]}).as_object().cloned().unwrap_or_default()
    })
}

/// いま動いているものの素性。**版が最初の分かれ道**（直したはずの版が実際に動いているか）。
fn environment(ask: &Ask) -> Map<String, Value> {
    let mut env = python();
    let (login, pc) = crate::plan_live::me();
    // デスクトップ版にポートは無い。HTTP の入口（開発と網）は、いま叩かれている先を言う
    let host = ask.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("host")).and_then(|(_, v)| v.rsplit_once(':'));
    let port = match host {
        Some((_, p)) if !crate::app_shortcut::in_window() => p,
        _ => "なし（デスクトップ版）",
    };
    let more = json!({"version": crate::presence_admin::running_version(), "appId": "WaveLog", "port": port, "now": Local::now().format(STAMP).to_string(),
                      "loginId": login, "pcName": pc, "mode": access_service::current().0});
    env.extend(more.as_object().cloned().unwrap_or_default());
    env
}

// ---------------------------------------------------------------- 置き場
/// 置き場1つぶんの事実。`optional` は**無いのがふつう**の物（健全な端末でも無いので、赤で出すと毎回偽の警告になる）。
/// `bad`＝直すべきか、の答えはここの1箇所（画面も文章も読むだけ）。**在るだけでは足りない**ので、中身が読めるかまで見る。
pub fn place(label: &str, path: &Path, note: &str, optional: bool) -> Value {
    let mut out = json!({"label": label, "path": path.to_string_lossy(), "exists": null, "size": null, "mtime": "", "readable": null,
                         "note": note, "error": "", "optional": optional, "bad": false});
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => {
            // 無い物は「読めるか」を問わない（無い・読めない、と二重に言わない）
            out["exists"] = json!(false);
            out["bad"] = json!(!optional);
            return out;
        }
        Err(e) => {
            // 確かめられなかった（共有が応答しないなど）。「無い」とは言わない
            out["error"] = json!(e.to_string());
            out["readable"] = json!(false);
            out["bad"] = json!(true);
            return out;
        }
    };
    let readable = if meta.is_dir() {
        std::fs::read_dir(path).is_ok()
    } else {
        std::fs::File::open(path).and_then(|mut f| std::io::Read::read(&mut f, &mut [0u8; 1])).is_ok_and(|n| n > 0)
    };
    out["exists"] = json!(true);
    out["size"] = json!(meta.len());
    out["mtime"] = json!(meta.modified().map(logs::local_text).unwrap_or_default());
    out["isDir"] = json!(meta.is_dir());
    out["readable"] = json!(readable);
    out["bad"] = json!(!readable);
    out
}

/// 調べるときに見る置き場を、**いま見に行っている実際のパス**で並べる（設定の綴りではない）。
fn places() -> Vec<Value> {
    let Some(root) = crate::env::root() else { return vec![] };
    let env = &paths::std_env;
    let run = paths::runtime_dir();
    let local_error = paths::load_local_config(root).error;
    let mut out = vec![
        place("アプリ本体", root, "backend・static・program の置き場（初めての起動で %USERPROFILE%\\WaveLog へ写す）", false),
        place(
            "デスクトップ版の本体",
            &root.join("program").join("WaveLog.exe"),
            "入口がこの PC の版ごとの写しへ写して起動する物（main へは CI が置く）",
            false,
        ),
        place("ローカル領域", &crate::env::local_root(), "%LOCALAPPDATA%\\WaveLog 相当。書ける場所を順に探した結果", false),
        place("ログ", &paths::logs_dir(), "", false),
        place("起動前確認の刻印", &run.join("ready.json"), "", false),
        place("作業用フォルダ", &paths::work_dir(root, env), &paths::work_dir_reason(root, env), false),
        place(
            "config/local.json",
            &root.join("config").join("local.json"),
            local_error.as_deref().unwrap_or("端末ごとの設定（無ければ既定で動く）"),
            true,
        ),
    ];
    out.insert(4, place("runtime", &run, "刻印などの置き場", false));
    if let Some(m) = crate::datasource::dbs().and_then(|d| d.entry("MASTER").cloned()) {
        let label = format!("DB: {}", m["label"].as_str().unwrap_or("MASTER"));
        out.push(place(&label, Path::new(m["path"].as_str().unwrap_or("")), "", false));
    }
    out
}

// ---------------------------------------------------------------- 直近の起動
/// 直近の起動1回ぶん（`--- 起動 ---` から後ろ）と、区切りが見つかったか。見つからなければ末尾から返す
/// （「区切りが無いから何も出せない」では、いちばん知りたい初回起動で使えない）。
pub fn last_boot(recs: &[Value], limit: usize) -> (Vec<Value>, bool) {
    let mark = recs.iter().rposition(|r| r["boot"] == json!(true));
    let from = mark.unwrap_or(recs.len().saturating_sub(limit));
    (recs[from..].iter().take(limit).cloned().collect(), mark.is_some())
}

// ---------------------------------------------------------------- そのまま貼れる文章
fn comma(v: &Value) -> String {
    group_thousands(&v.as_i64().unwrap_or(0).to_string())
}

fn str_of<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v[k].as_array().map_or(&[], Vec::as_slice)
}

fn place_lines(p: &Value, out: &mut Vec<String>) {
    let mark = match (p["exists"].as_bool(), p["optional"] == json!(true)) {
        (Some(true), _) => "あり",
        (Some(false), true) => "無し（ふつう）",
        (Some(false), false) => "**無い**",
        (None, _) => "確かめられず",
    };
    let size = if p["size"].is_null() { String::new() } else { format!(" {}バイト", p["size"]) };
    let read = if p["readable"] == json!(false) { " **読めない**" } else { "" };
    out.push(format!("  [{mark}]{size}{read} {}: {}", str_of(p, "label"), str_of(p, "path")));
    for (key, head) in [("mtime", "更新 "), ("note", ""), ("error", "！ ")] {
        if !str_of(p, key).is_empty() {
            out.push(format!("        {head}{}", str_of(p, key)));
        }
    }
}

fn problem_lines(problems: &Value, out: &mut Vec<String>) {
    let (c, k) = (&problems["counts"], &problems["kinds"]);
    out.push("---- エラー・警告のまとめ（起動をまたいで・同じ内容は1つに） ----".into());
    out.push(format!(
        "  エラー {}件（{}種類） / 警告 {}件（{}種類）",
        comma(&c["error"]),
        k["error"].as_i64().unwrap_or(0),
        comma(&c["warning"]),
        k["warning"].as_i64().unwrap_or(0)
    ));
    for g in list(problems, "items") {
        let (first, last) = (str_of(g, "first"), str_of(g, "last"));
        let span = if first == last { last.to_string() } else { format!("{first} 〜 {last}") };
        let word = if str_of(g, "level") == "error" { "エラー" } else { "警告" };
        out.push(format!("  [{word}] ×{}  {span}  [{}] {}", comma(&g["count"]), str_of(g, "logger"), str_of(g, "text")));
        // エラーはトレースバックごと（原因の行はそこにしか無い）
        if str_of(g, "level") == "error" {
            out.extend(list(g, "lines").iter().take(40).skip(1).map(|x| format!("        {}", x.as_str().unwrap_or(""))));
        }
    }
    if problems["more"].as_i64().unwrap_or(0) > 0 {
        out.push(format!("  （ほかに {}種類。画面の「ログを見る」で読めます）", problems["more"]));
    }
    out.push(String::new());
}

/// そのまま貼れる1つの文章。**画面の見た目ではなく中身を運ぶ**——受け取る側は字しか見ない。
pub fn text_of(env: &Map<String, Value>, places: &[Value], records: &[Value], found: bool, problems: Option<&Value>) -> String {
    let e = |k: &str, none: &str| env.get(k).map_or_else(|| none.to_string(), py_str);
    let mismatch: Vec<String> = env.get("readyMismatch").and_then(Value::as_array).into_iter().flatten().map(py_str).collect();
    let ready = if mismatch.is_empty() { "済み（刻印あり）".to_string() } else { format!("要確認: {}", mismatch.join(" / ")) };
    let mut out = vec![
        "==== WaveLog 起動の状況 ====".to_string(),
        format!("版        : VER{}   （{} 時点）", e("version", "?"), e("now", "")),
        format!("起動時刻  : {}", e("startedAt", "")),
        format!("端末      : {} / ログインID {} / モード {}", e("pcName", "?"), e("loginId", "?"), e("mode", "?")),
        format!("Python    : {}  {}", e("pythonVersion", "?"), e("python", "")),
        format!("OS        : {}", e("platform", "")),
        format!("ポート    : {}   作業フォルダ: {}", e("port", ""), e("cwd", "")),
        format!("起動前確認: {ready}"),
        String::new(),
        "---- 置き場（いま見に行っている先） ----".to_string(),
    ];
    for p in places {
        place_lines(p, &mut out);
    }
    out.push(String::new());
    if let Some(p) = problems {
        problem_lines(p, &mut out);
    }
    let tail = if found { "" } else { "（起動の区切りが見つからないので末尾を出しています）" };
    out.push(format!("---- 直近の起動のログ ----{tail}"));
    for r in records {
        let level = Some(str_of(r, "levelRaw")).filter(|l| !l.is_empty()).unwrap_or("-");
        let head = format!("{}.{} {level:<7} [{}] {}", str_of(r, "ts"), str_of(r, "ms"), str_of(r, "logger"), str_of(r, "text"));
        out.push(format!("  {}", head.trim_end_matches(crate::pyish::is_py_space)));
        out.extend(list(r, "extra").iter().map(|x| format!("      {}", x.as_str().unwrap_or(""))));
    }
    out.push("==== ここまで ====".into());
    out.join("\n")
}

/// `GET /api/boot-report`
pub fn report_get(ask: &Ask) -> Reply {
    let (env, places) = (environment(ask), places());
    let recs = logs::current_records(&paths::logs_dir());
    let (records, found) = last_boot(&recs, BOOT_LIMIT);
    let problems = logs::problem_digest(&recs, logs::PROBLEM_TOP);
    let text = text_of(&env, &places, &records, found, Some(&problems));
    Reply::json(
        200,
        &json!({"ok": true, "env": env, "places": places, "records": records, "bootMarkFound": found, "problems": problems, "text": text}),
    )
}

// ---------------------------------------------------------------- 失敗の「そのとき」
/// 失敗の時刻の前後のサーバーの警告・エラー（まとめ方は `problem_digest()` の1箇所）。
pub fn context_of(recs: &[Value], at: DateTime<Local>) -> Value {
    let lo = (at - Duration::minutes(BEFORE_MIN)).format(STAMP).to_string();
    let hi = (at + Duration::minutes(AFTER_MIN)).format(STAMP).to_string();
    let near: Vec<Value> = recs
        .iter()
        .filter(|r| (lo.as_str()..=hi.as_str()).contains(&str_of(r, "ts")) && matches!(str_of(r, "level"), "error" | "warning"))
        .cloned()
        .collect();
    let mut dig = logs::problem_digest(&near, CONTEXT_TOP);
    let items: Vec<Value> = list(&dig, "items")
        .iter()
        .map(|g| {
            json!({"level": g["level"], "text": g["text"], "logger": g["logger"], "count": g["count"], "first": g["first"], "last": g["last"],
                   "lines": list(g, "lines").iter().take(8).collect::<Vec<_>>()})
        })
        .collect();
    json!({"from": lo, "to": hi, "counts": dig["counts"].take(), "items": items, "more": dig["more"].take()})
}

/// 共有の置き場（マスタ・作業予定）の今の状態。画面が読む口と同じ答え。
fn share_state(ask: &Ask) -> Value {
    let read = |r: Reply| serde_json::from_slice::<Value>(&r.body).unwrap_or(Value::Null);
    let m = read(crate::master_service::status_get(ask));
    json!({"master": {"shared": m["shared"], "revision": m["revision"].as_i64().unwrap_or(0), "pending": m["pending"], "lock": m["lock"]},
           "schedule": {"lock": read(crate::schedule_watcher::lock_get(ask)), "watch": read(crate::schedule_watcher::status_get(ask))}})
}

/// `GET /api/feedback/context?at=<ミリ秒>`（無い・読めないなら今）
pub fn context_get(ask: &Ask) -> Reply {
    let at = query::get(ask.query, "at").and_then(|t| py_int_str(&t)).filter(|n| *n != 0);
    let at = at.and_then(DateTime::from_timestamp_millis).map_or_else(Local::now, |t| t.with_timezone(&Local));
    let mut out = context_of(&logs::current_records(&paths::logs_dir()), at);
    out["ok"] = json!(true);
    out["share"] = share_state(ask);
    Reply::json(200, &out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_says_what_is_wrong() {
        let d = std::env::temp_dir().join(format!("wl-bootrep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("empty"), "").unwrap();
        std::fs::write(d.join("ok"), "x").unwrap();
        let see = |n: &str, opt: bool| {
            let p = place("x", &d.join(n), "", opt);
            (p["exists"].as_bool(), p["readable"].as_bool(), p["bad"] == json!(true))
        };
        assert_eq!(see("ok", false), (Some(true), Some(true), false));
        assert_eq!(see("empty", false), (Some(true), Some(false), true), "在っても読めなければ直すべき（在る、で済ませない）");
        assert_eq!(see("no", false), (Some(false), None, true));
        assert_eq!(see("no", true), (Some(false), None, false), "無いのがふつうの物は警告にしない");
        assert_eq!(see("", false), (Some(true), Some(true), false), "フォルダ");
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// 名乗る前は「確認済み」と言わず、名乗った後はその中身が載る。
    #[test]
    fn python_says_who_it_is() {
        let post = |b: &[u8]| python_post(&Ask { method: "POST", path: "", query: "", headers: vec![], body: b }).status;
        assert!(text_of(&python(), &[], &[], true, None).contains("要確認: Python がまだ名乗っていません"));
        assert_eq!((post(b"[1]"), post(br#"{"python":"C:/p.exe","pythonVersion":"3.11.4","readyMismatch":[]}"#)), (400, 200));
        let t = text_of(&python(), &[], &[], true, None);
        assert!(t.contains("3.11.4  C:/p.exe") && t.contains("済み（刻印あり）"), "{t}");
    }
}
