//! ログの閲覧（読む4つの GET・§9.648）と、消す・区切る4つの POST（§9.802）。試験表 `logs`・`logs_routes`・`logs_report` は凍結。
//!
//! 読むのは `logs_dir()` の `app.log`・`launcher.log`（と世代 `.1`…）だけ。**1件＝見出し1行＋続きの行**（`parse_records`）で扱う——
//! トレースバックは日時を持たない行が続くので、行のまま扱うと「この1件を消す」で見出しだけ消えて中身が残る。
//! ファイルを短くする・世代を送るのは `log_file.rs` の1か所。起動の状況は `boot_report.rs`。
//!
//! 写し方で Python と同じにした所: `splitlines()` の区切り（`\n`・`\r`・`\v`・`\f`・`\x1c`〜`\x1e`・`\x85`・` `・` `）、
//! 壊れた UTF-8 は `U+FFFD` へ、末尾から 2MB だけ読み（途中から始まったら最初の1行を捨てる）、並びは安定。
//! 分からないこと: Python の `isdigit()` が真で `int()` が読めない字（`²` など）を世代の接尾辞に持つファイル名。置かれない。

use crate::master_http::{body_of, denied, known_only};
use crate::{log_file, paths, pyish, query, Ask, Reply};
use chrono::{DateTime, Duration, Local};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// 系統の定義（鍵・表示名・実ファイル名）。
pub const STREAMS: [(&str, &str, &str); 2] = [("app", "アプリ本体", "app.log"), ("launcher", "起動入口", "launcher.log")];
/// 末尾から読む量。
pub const READ_BYTES: u64 = 2 * 1024 * 1024;
pub const DEFAULT_LIMIT: i64 = 1500;
pub const MAX_LIMIT: i64 = 5000;
pub const PROBLEM_TOP: usize = 15;
const BOOT_MARK: &str = "--- 起動 ---";

fn head_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    RX.get_or_init(|| Regex::new(r"^(\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}),(\d{3}) +([A-Z]+) +\[([^\]]*)\] ?(.*)$").unwrap())
}

fn level_of(raw: &str) -> &'static str {
    match raw {
        "ERROR" | "CRITICAL" => "error",
        "WARNING" => "warning",
        "DEBUG" => "debug",
        _ => "info",
    }
}

/// ファイル名から系統の鍵を引く（`app.log.1` のような世代も同じ系統・世代の接尾辞は数字だけ）。
pub fn stream_of(name: &str) -> &'static str {
    for (key, _, file) in STREAMS {
        if name == file {
            return key;
        }
        if let Some(tail) = name.strip_prefix(file).and_then(|r| r.strip_prefix('.')) {
            if !tail.is_empty() && tail.chars().all(pyish::is_digit) {
                return key;
            }
        }
    }
    ""
}

/// 世代番号（現行が 0・`app.log.1` が 1）。
pub fn generation(name: &str) -> i64 {
    let tail = name.rsplit('.').next().unwrap_or("");
    if !tail.is_empty() && tail.chars().all(pyish::is_digit) {
        pyish::py_int(tail).unwrap_or(0)
    } else {
        0
    }
}

pub(crate) fn local_text(t: std::time::SystemTime) -> String {
    DateTime::<Local>::from(t).format("%Y-%m-%d %H:%M:%S").to_string()
}

/// いま置かれているログファイル。系統ごとに現行→古い順。
pub fn log_files(dir: &Path) -> Vec<Value> {
    let mut out = Vec::new();
    let names: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok()).filter(|e| e.path().is_file()).filter_map(|e| e.file_name().into_string().ok()).collect())
        .unwrap_or_default();
    for (key, label, file) in STREAMS {
        let mut found: Vec<&String> = names.iter().filter(|n| n.starts_with(file) && stream_of(n) == key).collect();
        found.sort();
        found.sort_by_key(|n| generation(n));
        for n in found {
            let Ok(meta) = std::fs::metadata(dir.join(n)) else { continue };
            let g = generation(n);
            out.push(json!({
                "name": n, "stream": key, "streamLabel": label, "current": g == 0, "generation": g,
                "size": meta.len(), "mtime": meta.modified().map(local_text).unwrap_or_default(),
            }));
        }
    }
    out
}

/// Python の `str.splitlines()`（区切りの字は返さない・終わりの区切りで空の1行を作らない）。
pub fn splitlines(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\r' => {
                if it.peek() == Some(&'\n') {
                    it.next();
                }
                out.push(std::mem::take(&mut cur));
            }
            '\n' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}' => out.push(std::mem::take(&mut cur)),
            other => cur.push(other),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// 末尾だけを読む（全文をメモリへ載せない）。→ (行, ファイルの大きさ, 切り詰めたか)。切り詰めたら半端な最初の1行を捨てる。
pub fn tail_lines(path: &Path, max_bytes: u64) -> (Vec<String>, u64, bool) {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(size) = std::fs::metadata(path).map(|m| m.len()) else { return (vec![], 0, false) };
    let start = size.saturating_sub(max_bytes);
    let mut raw = Vec::new();
    let read = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::open(path)?;
        if start > 0 {
            f.seek(SeekFrom::Start(start))?;
        }
        f.read_to_end(&mut raw).map(|_| ())
    })();
    if read.is_err() {
        return (vec![], size, false);
    }
    let mut lines = splitlines(&String::from_utf8_lossy(&raw));
    if start > 0 && !lines.is_empty() {
        lines.remove(0);
    }
    (lines, size, start > 0)
}

/// 物理行の並びを「1件＝見出し1行＋続きの行」へ畳む。日時で始まらない行は直前の件へ付け、先頭が続きの行なら日時の無い件を作る。
pub fn parse_records(lines: &[String], source: &str, filename: &str) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for line in lines {
        if let Some(m) = head_rx().captures(line) {
            let (ts, ms, level, logger, body) = (&m[1], &m[2], &m[3], &m[4], &m[5]);
            out.push(json!({
                "ts": ts, "ms": ms, "level": level_of(level), "levelRaw": level, "logger": logger, "text": body,
                "source": source, "file": filename, "lines": [line], "extra": [], "boot": pyish::py_strip(body) == BOOT_MARK,
            }));
        } else if let Some(last) = out.last_mut() {
            last["extra"].as_array_mut().unwrap().push(json!(line));
            last["lines"].as_array_mut().unwrap().push(json!(line));
        } else {
            out.push(json!({
                "ts": "", "ms": "", "level": "info", "levelRaw": "", "logger": "", "text": line,
                "source": source, "file": filename, "lines": [line], "extra": [], "boot": false,
            }));
        }
    }
    out
}

fn s<'a>(r: &'a Value, k: &str) -> &'a str {
    r[k].as_str().unwrap_or("")
}

fn sort_key(r: &Value) -> (&str, &str) {
    (s(r, "ts"), s(r, "ms"))
}

fn strs(v: &Value) -> Vec<&str> {
    v.as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default()
}

/// 絞り込みの1件の判定（`q` は小文字に直してから渡す）。
pub fn matches(rec: &Value, q: &str, level: &str, since: &str) -> bool {
    if !level.is_empty() && level != "all" {
        let lv = s(rec, "level");
        if level == "problem" {
            if lv != "error" && lv != "warning" {
                return false;
            }
        } else if lv != level {
            return false;
        }
    }
    let ts = s(rec, "ts");
    if !since.is_empty() && !ts.is_empty() && ts < since {
        return false;
    }
    if !q.is_empty() {
        let hay = format!("{} {} {}", s(rec, "text"), strs(&rec["extra"]).join(" "), s(rec, "logger")).to_lowercase();
        if !hay.contains(q) {
            return false;
        }
    }
    true
}

pub(crate) fn current_records(dir: &Path) -> Vec<Value> {
    let mut recs = Vec::new();
    for (key, _, file) in STREAMS {
        let (lines, _, _) = tail_lines(&dir.join(file), READ_BYTES);
        if !lines.is_empty() {
            recs.extend(parse_records(&lines, key, file));
        }
    }
    recs.sort_by(|a, b| sort_key(a).cmp(&sort_key(b)));
    recs
}

/// 一覧の検索欄へ入れる語。数字の手前まで（数字は起きるたびに違う）。
fn problem_query(text: &str) -> String {
    let head = pyish::py_strip(text.split(pyish::is_digit).next().unwrap_or("")).to_string();
    let pick = if head.chars().count() >= 4 { head } else { pyish::py_strip(text).to_string() };
    pick.chars().take(40).collect()
}

/// エラー・警告を「同じ内容」でまとめる（数字だけ違う文は同じ内容・エラーが先・その中は新しい順）。
pub fn problem_digest(records: &[Value], top: usize) -> Value {
    let mut counts = (0u64, 0u64);
    let mut order: Vec<(String, String)> = Vec::new();
    let mut groups: HashMap<(String, String), Map<String, Value>> = HashMap::new();
    for r in records {
        let lv = s(r, "level");
        match lv {
            "error" => counts.0 += 1,
            "warning" => counts.1 += 1,
            _ => continue,
        }
        let masked: String = {
            let mut out = String::new();
            let mut in_digits = false;
            for c in s(r, "text").chars() {
                if pyish::is_digit(c) {
                    if !in_digits {
                        out.push('#');
                    }
                    in_digits = true;
                } else {
                    in_digits = false;
                    out.push(c);
                }
            }
            out.chars().take(160).collect()
        };
        let key = (lv.to_string(), masked);
        let ts = s(r, "ts");
        let g = groups.entry(key.clone()).or_insert_with(|| {
            order.push(key.clone());
            let mut m = Map::new();
            m.insert("level".into(), json!(lv));
            m.insert("text".into(), json!(s(r, "text")));
            m.insert("logger".into(), json!(s(r, "logger")));
            m.insert("source".into(), json!(s(r, "source")));
            m.insert("count".into(), json!(0));
            m.insert("first".into(), json!(ts));
            m.insert("last".into(), json!(ts));
            m.insert("lines".into(), r["lines"].clone());
            m
        });
        let n = g["count"].as_i64().unwrap_or(0) + 1;
        g.insert("count".into(), json!(n));
        let first = g["first"].as_str().unwrap_or("").to_string();
        if !ts.is_empty() && (first.is_empty() || ts < first.as_str()) {
            g.insert("first".into(), json!(ts));
        }
        if ts >= g["last"].as_str().unwrap_or("") {
            // 見本はいちばん新しい1件（トレースバックごと）
            g.insert("last".into(), json!(ts));
            g.insert("text".into(), json!(s(r, "text")));
            g.insert("lines".into(), r["lines"].clone());
        }
    }
    let mut items: Vec<Map<String, Value>> = order.iter().filter_map(|k| groups.remove(k)).collect();
    items.sort_by(|a, b| b["last"].as_str().cmp(&a["last"].as_str()));
    items.sort_by_key(|g| g["level"].as_str() != Some("error"));
    for g in items.iter_mut() {
        let q = problem_query(g["text"].as_str().unwrap_or(""));
        g.insert("query".into(), json!(q));
    }
    let kinds = |lv: &str| items.iter().filter(|g| g["level"].as_str() == Some(lv)).count();
    let (ke, kw) = (kinds("error"), kinds("warning"));
    let more = items.len().saturating_sub(top);
    json!({
        "counts": {"error": counts.0, "warning": counts.1}, "kinds": {"error": ke, "warning": kw},
        "items": items.into_iter().take(top).map(Value::Object).collect::<Vec<_>>(), "more": more,
    })
}

fn dir_text(dir: &Path) -> String {
    dir.to_string_lossy().into_owned()
}

fn streams_json() -> Value {
    json!(STREAMS.iter().map(|(k, l, f)| json!({"key": k, "label": l, "file": f})).collect::<Vec<_>>())
}

/// `/api/logs/files`
pub fn files_in(dir: &Path) -> Value {
    json!({"ok": true, "files": log_files(dir), "dir": dir_text(dir), "streams": streams_json()})
}

/// `/api/logs`（絞り込んだ末尾を1本の時間軸で）。`now` は絞り込みの起点を決める「いま」。
pub fn read_in(dir: &Path, query_text: &str, now: DateTime<Local>) -> Value {
    let arg = |k: &str| query::get(query_text, k);
    let want: Vec<String> =
        arg("files").unwrap_or_default().split(',').map(|x| pyish::py_strip(x).to_string()).filter(|x| !x.is_empty()).collect();
    let files = log_files(dir);
    let name_of = |f: &Value| f["name"].as_str().unwrap_or("").to_string();
    let mut targets: Vec<String> = want.into_iter().filter(|n| files.iter().any(|f| name_of(f) == *n)).collect();
    if targets.is_empty() {
        targets = files.iter().filter(|f| f["current"] == json!(true)).map(name_of).collect();
    }
    let q = pyish::py_strip(&arg("q").unwrap_or_default()).to_lowercase();
    let level = pyish::py_strip(&arg("level").filter(|l| !l.is_empty()).unwrap_or_else(|| "all".into())).to_string();
    let days = arg("days").filter(|d| !d.is_empty()).map_or(0, |d| pyish::py_int_str(&d).unwrap_or(0));
    let since = if days > 0 {
        now.checked_sub_signed(Duration::days(days)).map(|t| t.format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_default()
    } else {
        String::new()
    };
    let limit = arg("limit")
        .filter(|l| !l.is_empty())
        .map_or(DEFAULT_LIMIT, |l| pyish::py_int_str(&l).unwrap_or(DEFAULT_LIMIT))
        .clamp(1, MAX_LIMIT) as usize;

    let (mut records, mut total, mut clipped, mut sizes) = (Vec::new(), 0usize, false, Map::new());
    for name in &targets {
        let (lines, size, cut) = tail_lines(&dir.join(name), READ_BYTES);
        clipped |= cut;
        sizes.insert(name.clone(), json!(size));
        let recs = parse_records(&lines, stream_of(name), name);
        total += recs.len();
        records.extend(recs);
    }
    records.sort_by(|a, b| sort_key(a).cmp(&sort_key(b)));
    let matched: Vec<&Value> = records.iter().filter(|r| matches(r, &q, &level, &since)).collect();
    let shown: Vec<Value> = matched[matched.len().saturating_sub(limit)..].iter().map(|r| (*r).clone()).collect();
    let mut counts = Map::new();
    for k in ["error", "warning", "info", "debug"] {
        counts.insert(k.into(), json!(0));
    }
    for r in &records {
        let e = counts.entry(s(r, "level").to_string()).or_insert(json!(0));
        *e = json!(e.as_i64().unwrap_or(0) + 1);
    }
    json!({
        "ok": true, "records": shown, "total": total, "matched": matched.len(), "shown": shown.len(), "clipped": clipped,
        "counts": counts, "windowBytes": READ_BYTES, "files": files, "targets": targets, "sizes": sizes, "dir": dir_text(dir),
    })
}

/// `/api/logs/problems`
pub fn problems_in(dir: &Path) -> Value {
    let mut v = problem_digest(&current_records(dir), PROBLEM_TOP);
    v["ok"] = json!(true);
    v
}

/// 扱ってよいファイルか（ログ置き場の中で、系統として知っているものだけ・パスを組み立てさせない）。
pub fn resolve(dir: &Path, name: &str) -> Option<PathBuf> {
    let name = pyish::py_strip(name);
    if name.is_empty() || name.contains('/') || name.contains('\\') || stream_of(name).is_empty() {
        return None;
    }
    let p = dir.join(name);
    p.exists().then_some(p)
}

/// `/api/logs/download`（そのままの1本・貼り付けでは崩れる長いログを渡すため）。
pub fn download_in(dir: &Path, query_text: &str, now: DateTime<Local>) -> Reply {
    let Some(path) = resolve(dir, &query::get(query_text, "file").unwrap_or_default()) else {
        return Reply::json(400, &json!({"ok": false, "error": "そのログは扱えません"}));
    };
    let Ok(body) = std::fs::read(&path) else { return Reply::json(500, &json!({"ok": false, "error": "読めませんでした"})) };
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // `Path(名前).stem`（最後の `.` から後ろを除く。先頭だけの `.` は除かない）
    let stem = match name.rfind('.') {
        Some(i) if i > 0 => &name[..i],
        _ => name.as_str(),
    };
    let stamp = now.format("%Y%m%d-%H%M%S");
    Reply {
        status: 200,
        headers: vec![
            ("Content-Type".into(), "text/plain; charset=utf-8".into()),
            ("Content-Disposition".into(), format!("attachment; filename={stem}-{stamp}.log")),
        ],
        body,
    }
}

fn here(f: impl Fn(&Path) -> Reply) -> Reply {
    f(&paths::logs_dir())
}

pub fn files_get(_ask: &Ask) -> Reply {
    here(|d| Reply::json(200, &files_in(d)))
}

pub fn read_get(ask: &Ask) -> Reply {
    here(|d| Reply::json(200, &read_in(d, ask.query, Local::now())))
}

pub fn problems_get(_ask: &Ask) -> Reply {
    here(|d| Reply::json(200, &problems_in(d)))
}

pub fn download_get(ask: &Ask) -> Reply {
    here(|d| download_in(d, ask.query, Local::now()))
}

// ---------------------------------------------------------------- 消す・区切る（編集可能モードだけ）
fn no(status: u16, error: &str) -> Reply {
    Reply::json(status, &json!({"ok": false, "error": error}))
}

fn text(bytes: &[u8]) -> Vec<String> {
    splitlines(&String::from_utf8_lossy(bytes))
}

fn joined(lines: &[&String]) -> String {
    lines.iter().map(|l| format!("{l}\n")).collect()
}

/// 選んだ件を消す（送られてくるのは**物理行の集合**で、畳んだ続きの行も入っている）。→（残す中身・消えた行数）
fn without_lines(bytes: &[u8], drop: &HashSet<&str>) -> (String, usize) {
    let lines = text(bytes);
    let keep: Vec<&String> = lines.iter().filter(|l| !drop.contains(l.as_str())).collect();
    (joined(&keep), lines.len() - keep.len())
}

/// `cutoff` より前の件を消す。**件の単位**なので続きの行だけが残らない。日時の読めない件は残す（消す根拠が無い）。→（残す中身・消えた件数）
fn without_old(bytes: &[u8], cutoff: &str) -> (String, usize) {
    let recs = parse_records(&text(bytes), "", "");
    let old = |r: &&Value| !s(r, "ts").is_empty() && s(r, "ts") < cutoff;
    let keep: String = recs.iter().filter(|r| !old(r)).flat_map(|r| strs(&r["lines"])).map(|l| format!("{l}\n")).collect();
    (keep, recs.iter().filter(old).count())
}

/// 残す日数（空・0・読めない値は30日、1〜3650日に収める）。
fn days_of(v: &Value) -> i64 {
    let n = match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(t) => pyish::py_int_str(t),
        _ => None,
    };
    n.filter(|n| *n != 0).unwrap_or(30).clamp(1, 3650)
}

/// 1回ぶんの書き換え（`what`＝道の終わりの字）。答えには今のファイルの一覧を添える（画面はそれで描き直す）。
pub fn change_in(dir: &Path, what: &str, x: &Map<String, Value>, now: DateTime<Local>) -> Reply {
    let name = match x.get("file") {
        None | Some(Value::Null) => "",
        Some(Value::String(t)) => pyish::py_strip(t),
        Some(_) => return no(400, "file は文字で送ってください"),
    };
    // 消す側（件・期間）は名前が要る。区切る・空にするは、無ければアプリ本体のログ
    let name = if name.is_empty() && matches!(what, "rotate" | "clear") { "app.log" } else { name };
    let Some(path) = resolve(dir, name) else { return no(400, "そのログは扱えません") };
    let mut out = Map::new();
    let done = match what {
        "rotate" if generation(name) != 0 => return no(400, "古い世代のログは区切れません（いま書いているログだけ区切れます）"),
        "rotate" => {
            out.insert("size".into(), json!(std::fs::metadata(&path).map_or(0, |m| m.len())));
            log_file::roll(&path)
        }
        "clear" => log_file::rewrite(&path, |_| (String::new(), ())),
        "delete-lines" => {
            let lines = match x.get("lines") {
                None | Some(Value::Null) => vec![],
                Some(v @ Value::Array(_)) => strs(v),
                Some(_) => return no(400, "lines は並びで送ってください"),
            };
            if lines.is_empty() {
                return Reply::json(200, &json!({"ok": true, "removed": 0}));
            }
            let drop: HashSet<&str> = lines.into_iter().collect();
            log_file::rewrite(&path, |b| without_lines(b, &drop)).map(|n| {
                out.insert("removed".into(), json!(n));
            })
        }
        _ => {
            let days = days_of(x.get("days").unwrap_or(&Value::Null));
            let cutoff = (now - Duration::days(days)).format("%Y-%m-%d %H:%M:%S").to_string();
            log_file::rewrite(&path, |b| without_old(b, &cutoff)).map(|n| {
                out.insert("removed".into(), json!(n));
                out.insert("days".into(), json!(days));
            })
        }
    };
    if let Err(e) = done {
        return no(500, &format!("ログ（{name}）を書き換えられませんでした: {e}。少し待ってもう一度お試しください。"));
    }
    out.insert("ok".into(), json!(true));
    out.insert("files".into(), json!(log_files(dir)));
    Reply::json(200, &Value::Object(out))
}

fn change(ask: &Ask, endpoint: &str, what: &str, keys: &[&str]) -> Reply {
    if let Some(r) = denied("logs", endpoint) {
        return r;
    }
    let x = match body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    match known_only(&x, keys) {
        Ok(()) => here(|d| change_in(d, what, &x, Local::now())),
        Err(e) => no(400, &e),
    }
}

pub fn rotate_post(ask: &Ask) -> Reply {
    change(ask, "logs.rotate_now", "rotate", &["file"])
}

pub fn clear_post(ask: &Ask) -> Reply {
    change(ask, "logs.clear_log", "clear", &["file"])
}

pub fn delete_lines_post(ask: &Ask) -> Reply {
    change(ask, "logs.delete_lines", "delete-lines", &["file", "lines"])
}

pub fn delete_old_post(ask: &Ask) -> Reply {
    change(ask, "logs.delete_old", "delete-old", &["file", "days"])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(t: &str) -> Vec<String> {
        splitlines(t)
    }

    #[test]
    fn splitlines_like_python() {
        assert_eq!(lines("a\nb\r\nc\rd"), ["a", "b", "c", "d"]);
        assert_eq!(lines("a\n"), ["a"], "終わりの区切りで空の1行を作らない");
        assert_eq!(lines("a\n\nb"), ["a", "", "b"]);
        assert_eq!(lines("x\u{2028}y\x0cz\x1ew\u{85}v"), ["x", "y", "z", "w", "v"]);
        assert!(lines("").is_empty());
    }

    #[test]
    fn records_fold_continuation_lines() {
        let l =
            lines("2026-08-12 10:23:45,123 ERROR   [app] 失敗\nTraceback\n  x\n2026-08-12 10:23:46,000 INFO    [launcher] --- 起動 ---");
        let r = parse_records(&l, "app", "app.log");
        assert_eq!(r.len(), 2);
        assert_eq!(r[0]["level"], "error");
        assert_eq!(r[0]["extra"], json!(["Traceback", "  x"]));
        assert_eq!(r[1]["boot"], json!(true));
        let r = parse_records(&lines("途中から\n2026-08-12 10:23:45,123 INFO    [a] x"), "app", "app.log");
        assert_eq!((r[0]["ts"].clone(), r[0]["text"].clone()), (json!(""), json!("途中から")), "先頭の続きの行も捨てない");
    }

    #[test]
    fn stream_and_generation() {
        assert_eq!(stream_of("app.log"), "app");
        assert_eq!(stream_of("app.log.2"), "app");
        assert_eq!(stream_of("app.log.1.bak"), "");
        assert_eq!(stream_of("launcher.log.10"), "launcher");
        assert_eq!(stream_of("other.log"), "");
        assert_eq!((generation("app.log"), generation("app.log.3")), (0, 3));
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wl-logs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn lists_reads_and_digests() {
        let d = dir("e2e");
        std::fs::write(
            d.join("app.log"),
            "2026-08-12 10:00:00,001 WARNING [a] 待ち 12秒\n2026-08-12 10:00:05,001 WARNING [a] 待ち 99秒\n2026-08-12 10:00:09,001 ERROR   [a] 落ちた\nTraceback x\n",
        )
        .unwrap();
        std::fs::write(d.join("app.log.1"), "2026-08-11 09:00:00,000 INFO    [a] 古い\n").unwrap();
        std::fs::write(d.join("app.log.1.bak"), "x").unwrap();
        let files = files_in(&d);
        let names: Vec<&str> = files["files"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["app.log", "app.log.1"], "控え（.bak）は拾わない・現行が先");
        let now = Local::now();
        let r = read_in(&d, "level=problem&q=%E5%BE%85", now);
        assert_eq!((r["total"].clone(), r["matched"].clone()), (json!(3), json!(2)), "targets は現行だけ・問題だけ・「待」を含む");
        assert_eq!(r["targets"], json!(["app.log"]));
        let r = read_in(&d, "files=app.log.1%2Capp.log&limit=2", now);
        assert_eq!(r["shown"], json!(2), "limit は新しい側から");
        assert_eq!(r["records"][1]["ts"], json!("2026-08-12 10:00:09"));
        let p = problems_in(&d);
        assert_eq!(p["counts"], json!({"error": 1, "warning": 2}));
        assert_eq!(p["items"][0]["level"], json!("error"), "エラーが先");
        assert_eq!(p["items"][1]["count"], json!(2), "数字だけ違う文は1つ");
        assert_eq!(p["items"][1]["text"], json!("待ち 99秒"), "見本はいちばん新しい1件");
        assert_eq!(p["items"][1]["query"], json!("待ち 99秒"), "数字の手前が4字未満なら全文");
        let dl = download_in(&d, "file=app.log.1", now);
        assert_eq!(dl.status, 200);
        assert!(dl.header("Content-Disposition").unwrap().starts_with("attachment; filename=app.log-"), "{:?}", dl.headers);
        assert_eq!(download_in(&d, "file=..%2Fx", now).status, 400);
        assert_eq!(download_in(&d, "file=nothing.log", now).status, 400);
        std::fs::remove_dir_all(&d).ok();
    }

    /// Python の `test_logs.py` から移した絞り込みの確かめ（§9.648）: 期間・続きの行も検索の対象・件数・まとめの語で絞ると件数が合う。
    #[test]
    fn filters_like_the_old_python_test() {
        let d = dir("filters");
        let now = Local::now();
        let at = |days: i64, hms: &str| (now - Duration::days(days)).format("%Y-%m-%d ").to_string() + hms;
        let text = format!(
            "{a},100 INFO    [app] 一覧を開いた db=X\n{b},200 ERROR   [app] 予期しないエラー\nTraceback (most recent call last):\n  File \"app.py\", line 1\nValueError: 壊れた値\n{c},300 WARNING [app] 共有が遅い elapsed=9s\n{e},400 WARNING [app] 共有が遅い elapsed=12s\n{f},000 INFO    [app] 9日前の記録\n",
            a = at(0, "10:00:01"), b = at(0, "10:00:02"), c = at(0, "10:00:03"), e = at(0, "10:00:04"), f = at(9, "09:00:00")
        );
        std::fs::write(d.join("app.log"), text).unwrap();
        let n = |q: &str| read_in(&d, q, now)["records"].as_array().unwrap().len();
        assert_eq!(n("files=app.log&level=problem"), 3, "警告とエラー");
        assert_eq!(n("files=app.log&q=%E5%85%B1%E6%9C%89"), 2, "文字で絞れる");
        assert_eq!(n("files=app.log&q=ValueError"), 1, "畳んだ続きの行も検索の対象");
        assert_eq!(n("files=app.log&days=3"), 4, "期間で絞れる（9日前の1件が落ちる）");
        let all = read_in(&d, "files=app.log", now);
        assert_eq!((all["total"].clone(), all["matched"].clone()), (json!(5), json!(5)), "何件中の何件かが分かる");
        let p = problems_in(&d);
        assert_eq!((p["items"].as_array().unwrap().len(), p["items"][1]["count"].clone()), (2, json!(2)));
        let q = p["items"][1]["query"].as_str().unwrap().to_string();
        assert_eq!(q, "共有が遅い elapsed=", "絞り込みの語は数字の手前まで");
        let enc: String = q.bytes().map(|b| format!("%{b:02X}")).collect();
        assert_eq!(n(&format!("files=app.log&q={enc}")), 2, "その語で絞ると、まとめた件数と同じだけ出る");
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn tail_drops_the_cut_line() {
        let d = dir("tail");
        std::fs::write(d.join("app.log"), "AAAAAAAAAA\nBBBB\nCCCC\n").unwrap();
        let (l, size, cut) = tail_lines(&d.join("app.log"), 12);
        assert_eq!((l, size, cut), (vec!["BBBB".to_string(), "CCCC".to_string()], 21, true), "半端な最初の行（A）は捨てる");
        assert_eq!(tail_lines(&d.join("none.log"), 12), (vec![], 0, false));
        std::fs::remove_dir_all(&d).ok();
    }
}
