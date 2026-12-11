//! 完了突合の1件ぶんの判定（`backend/actual_match.py` の `lookup`・P5(t)・§9.703）。**判定の流れだけ**を Rust にも作る。
//!
//! 流れ: ⓪「実績に当たったら」の定義を表示順に探す → ① 仕掛にまだあるか（1つでも「ある」なら動かさない）→
//! ② 全部が「無い」と言えたら相手で探す（当たらなければ完了・時刻は人）。**分からないとき（`missing: null`）は
//! 呼ぶ側が状態を1つも動かさない**。仕掛と実績を読む・当たった行から値を持ち帰る道は呼び手が渡す（[`Io`]）。
//! **まだ誰も呼ばない**。答えの正は Python で、試験表（`schedule_lookup`）で突き合わせる。

use crate::pyish::{py_str, truthy};
use serde_json::{json, Map, Value};

pub const CODE_HIT: &str = "hit";
pub const CODE_IN_WORK: &str = "inWork";
pub const CODE_GONE: &str = "gone";
pub const CODE_KEYS: &str = "keys";
pub const CODE_NOFILE: &str = "nofile";
pub const CODE_AMBIGUOUS: &str = "ambiguous";
pub const CODE_READ: &str = "read";

/// 読めない・当てられない理由（字・種類・足りない鍵の名前）。字が空なら「理由なし」。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Why {
    pub text: String,
    pub code: String,
    pub names: Vec<String>,
}

/// 呼び手が渡す道（仕掛と実績を読む・当たった行から返す形を作る）。
pub trait Io {
    /// 相手で探す（`_find_right`）: （当たった行・一致に使った鍵の名前・当てられなかった理由）。
    fn find_right(&self, d: &Value) -> (Value, Vec<String>, Option<Why>);
    /// 仕掛にまだあるか（`_in_work`）: （ある／無い／分からない・理由）。
    fn in_work(&self, d: &Value) -> (Option<bool>, Option<Why>);
    /// 当たった行から返す形（`_hit_result`）。
    fn hit_result(&self, d: &Value, hit: &Value, used: &[String], missing: Option<bool>, reason: &str) -> Value;
}

fn blank() -> Map<String, Value> {
    let Value::Object(m) = json!({"missing": null, "complete": false, "actual": null, "startedAt": "", "finishedAt": "", "joinName": "",
        "finishWhen": "", "code": CODE_READ, "reason": ""})
    else {
        unreachable!()
    };
    m
}

fn with(mut m: Map<String, Value>, kv: &[(&str, Value)]) -> Value {
    for (k, v) in kv {
        m.insert((*k).to_string(), v.clone());
    }
    Value::Object(m)
}

fn truthy_why(w: &Option<Why>) -> Option<&Why> {
    w.as_ref().filter(|w| !w.text.is_empty())
}

/// いちばん直す手が分かる種類（鍵 → ファイル → 重なり → 読めない）。
fn worst_code(whys: &[Why]) -> &'static str {
    for c in [CODE_KEYS, CODE_NOFILE, CODE_AMBIGUOUS, CODE_READ] {
        if whys.iter().any(|w| w.code == c) {
            return c;
        }
    }
    ""
}

/// 足りない鍵の名前（重ならないように並べる）。
fn lacking(whys: &[Why]) -> Value {
    let mut out: Vec<String> = Vec::new();
    for w in whys {
        for n in &w.names {
            if !out.contains(n) {
                out.push(n.clone());
            }
        }
    }
    json!(out)
}

fn name_of(d: &Value) -> String {
    py_str(d.get("name").unwrap_or(&Value::Null))
}

/// `finishWhen`（空・無いは「仕掛から消えたら」）。
fn finish_when(d: &Value) -> String {
    match d.get("finishWhen") {
        Some(v) if truthy(v) => py_str(v),
        _ => "gone".to_string(),
    }
}

/// 1件ぶんの判定。`work_db` は役割「仕掛」のデータソースがあるか・`defs` は効いている完了突合の定義（表示順）。
pub fn lookup(work_db: bool, defs: &[Value], io: &dyn Io) -> Value {
    if !work_db {
        return with(blank(), &[("reason", json!("役割「仕掛」のデータソースがありません。"))]);
    }
    if defs.is_empty() {
        return with(blank(), &[("reason", json!("完了突合の設定がありません（マスタ管理 > クエリ結合で「完了突合」を1件登録します）。"))]);
    }
    let (mut reasons, mut whys): (Vec<String>, Vec<Why>) = (Vec::new(), Vec::new());
    for d in defs {
        if finish_when(d) != "hit" {
            continue;
        }
        let (hit, used, why) = io.find_right(d);
        if truthy(&hit) {
            return io.hit_result(d, &hit, &used, None, "");
        }
        if let Some(w) = truthy_why(&why) {
            reasons.push(format!("{}: {}", name_of(d), w.text));
            whys.push(w.clone());
        }
    }
    let mut decided = false;
    for d in defs {
        let (present, why) = io.in_work(d);
        if present == Some(true) {
            let head = if reasons.is_empty() { String::new() } else { format!("{}／", reasons.join("／")) };
            let code = match worst_code(&whys) {
                "" => CODE_IN_WORK,
                c => c,
            };
            return with(
                blank(),
                &[
                    ("missing", json!(false)),
                    ("joinName", join_name(d)),
                    ("code", json!(code)),
                    ("lacking", lacking(&whys)),
                    ("reason", json!(format!("{head}仕掛にあります。"))),
                ],
            );
        }
        if present == Some(false) {
            decided = true;
        } else if let Some(w) = truthy_why(&why) {
            reasons.push(format!("{}: {}", name_of(d), w.text));
            whys.push(w.clone());
        }
    }
    if !decided {
        let code = match worst_code(&whys) {
            "" => CODE_READ,
            c => c,
        };
        let reason = if reasons.is_empty() { "仕掛を読めませんでした。".to_string() } else { reasons.join("／") };
        return with(blank(), &[("code", json!(code)), ("lacking", lacking(&whys)), ("reason", json!(reason))]);
    }
    for d in defs {
        let (hit, used, why) = io.find_right(d);
        if truthy(&hit) {
            return io.hit_result(d, &hit, &used, Some(true), "");
        }
        if let Some(w) = truthy_why(&why) {
            if finish_when(d) != "hit" {
                reasons.push(format!("{}: {}", name_of(d), w.text));
                whys.push(w.clone());
            }
        }
    }
    let tail = if reasons.is_empty() { "。".to_string() } else { format!("（{}）", reasons.join("／")) };
    with(
        blank(),
        &[
            ("missing", json!(true)),
            ("code", json!(CODE_GONE)),
            ("reason", json!(format!("仕掛から消えていますが、突合先に見つかりません{tail}"))),
        ],
    )
}

/// `d.get('name') or ''`。
fn join_name(d: &Value) -> Value {
    match d.get("name") {
        Some(v) if truthy(v) => json!(py_str(v)),
        _ => json!(""),
    }
}
