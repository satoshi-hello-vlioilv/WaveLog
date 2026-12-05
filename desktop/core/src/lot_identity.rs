//! 同じロットを見分ける決まり（`backend/lot_identity.py` の読む側の写し・§9.656）。
//!
//! 決まりは2つの列の並び: **鍵の列**（同じロットか）と**区別の列**（同じロットの何回目か）。持つのは
//! データソースマスタの役割「仕掛」の行の `[ロット識別JSON]`（`{"keys":[…],"pass":[…]}`・空欄＝既定）。
//! 一覧の行へ鍵（`__lotKey`）を添えるのは `attach()` の1箇所。**書き手は Python のまま**（`write()` は移さない）。
//!
//! Python と変わる所:
//!   - 決まりを20秒控えない（毎回マスタを読む＝書いた直後から今の値）
//!   - JSON を読めなかったときの `note` の文は、Python の `json.loads` の言い回しでなく serde の言い回し（鍵・既定の判定は同じ）

use crate::master;
use crate::pyish::{py_str, py_str_or_empty, py_strip};
use rusqlite::params;
use serde_json::{json, Map, Value};
use std::path::Path;
use unicode_normalization::UnicodeNormalization;

pub const DEFAULT_KEYS: [&str; 3] = ["ロット番号", "鋳造番号", "製造材質"];
pub const COLUMN: &str = "ロット識別JSON";
pub const SEP: char = '\u{1f}';
/// 一覧の応答の行に添える鍵の名前（列ではない＝`columns` に載せない）。
pub const ROW_KEY: &str = "__lotKey";
const DATA_SOURCE_TABLE: &str = "データソースマスタ";
const PURPOSE_WORK: &str = "仕掛";

/// `source_capability.FEATURE_ALIASES`（同じ意味の別名の表）。
pub const FEATURE_ALIASES: [(&str, &[&str]); 5] = [
    ("lotNo", &["ロット番号", "ﾛｯﾄ番号", "ロット№", "LTNO"]),
    ("castingNo", &["鋳造番号", "ﾁｭｳｿﾞｳ番号", "CYNO"]),
    ("mfgMaterial", &["製造材質", "ﾒｲｿﾞｳ材質", "LTA"]),
    ("equipment", &["BOX設計_設備名", "設備"]),
    ("residualCourse", &["残仕掛設備ｺｰｽ", "残仕掛設備コース", "ZANMC"]),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Conf {
    pub keys: Vec<String>,
    pub pass: Vec<String>,
    pub note: String,
    pub is_default: bool,
}

/// 書き方の違いを同じと読む（NFKC・前後の空白を落として大文字）。
pub fn norm(value: &str) -> String {
    py_strip(&value.nfkc().collect::<String>()).to_uppercase()
}

fn names(v: Option<&Value>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in v.and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]) {
        let n = py_strip(&py_str_or_empty(x)).to_string();
        if !n.is_empty() && !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

/// 保存値（JSON の字か辞書）→ 決まり。読めない・空なら既定（理由は `note`）。
pub fn parse(raw: &Value) -> Conf {
    let mut note = String::new();
    let v: Value = match raw {
        Value::String(s) => {
            let t = py_strip(s);
            if t.is_empty() {
                json!({})
            } else {
                match serde_json::from_str::<Value>(t) {
                    Ok(v) => v,
                    Err(e) => {
                        note = format!("ロットの見分け方を読めませんでした（{e}）。既定（{}）で見分けます。", DEFAULT_KEYS.join("・"));
                        json!({})
                    }
                }
            }
        }
        other => other.clone(),
    };
    let obj = v.as_object().cloned().unwrap_or_default();
    let keys = names(obj.get("keys"));
    let pass: Vec<String> = names(obj.get("pass")).into_iter().filter(|n| !keys.contains(n)).collect();
    let is_default = keys.is_empty() && pass.is_empty();
    Conf { keys: if keys.is_empty() { DEFAULT_KEYS.iter().map(|s| s.to_string()).collect() } else { keys }, pass, note, is_default }
}

/// その名前と同じ意味の列名（別名の表の1組＋画面の鍵の名前）。無ければその名前だけ。
fn alias_group(name: &str) -> Vec<String> {
    for (key, group) in FEATURE_ALIASES {
        if name == key || group.contains(&name) {
            let mut v = vec![name.to_string()];
            v.extend(group.iter().filter(|g| **g != name).map(|g| g.to_string()));
            if key != name {
                v.push(key.to_string());
            }
            return v;
        }
    }
    vec![name.to_string()]
}

/// 行のその列の値（名前 → 同じ意味の別名の順）。無ければ ''。
pub fn value_of(row: &Map<String, Value>, name: &str) -> Value {
    for n in alias_group(name) {
        if let Some(v) = row.get(&n) {
            if !v.is_null() && !py_strip(&py_str(v)).is_empty() {
                return v.clone();
            }
        }
    }
    json!("")
}

/// 1行の鍵。鍵の列の先頭（ふつうはロット番号）が空なら ''。
pub fn key_of(row: &Map<String, Value>, conf: &Conf) -> String {
    let parts: Vec<String> = conf.keys.iter().chain(conf.pass.iter()).map(|n| norm(&py_str(&value_of(row, n)))).collect();
    if parts.first().is_none_or(|p| p.is_empty()) {
        return String::new();
    }
    parts.join(&SEP.to_string())
}

/// 一覧の行へ鍵を添える（`ROW_KEY`）。列を絞る前の行で呼ぶ。
pub fn attach(rows: &mut [Map<String, Value>], conf: &Conf) {
    for r in rows {
        let k = key_of(r, conf);
        r.insert(ROW_KEY.into(), json!(k));
    }
}

/// マスタから、いま効いている決まりを読む。読めなければ既定。
pub fn read(master_path: &Path) -> Conf {
    let run = || -> rusqlite::Result<Conf> {
        let c = master::open(master_path)?;
        let sql = format!("SELECT [{COLUMN}] FROM [{DATA_SOURCE_TABLE}] WHERE [役割]=?1 AND ([有効] IS NULL OR [有効]<>0)");
        let mut st = c.prepare(&sql)?;
        let mut rows = st.query(params![PURPOSE_WORK])?;
        Ok(match rows.next()? {
            Some(r) => parse(&crate::sqlfn::json_of(r.get_ref(0)?)),
            None => parse(&json!("")),
        })
    };
    run().unwrap_or_else(|_| parse(&json!("")))
}

/// 既定の置き場のマスタから読む（アプリの根が決まっていなければ既定）。
pub fn identity() -> Conf {
    match crate::datasource::dbs() {
        Some(d) => read(&d.master_path),
        None => parse(&json!("")),
    }
}
