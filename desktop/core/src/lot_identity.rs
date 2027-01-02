//! 同じロットを見分ける決まり（ロットの見分け方・§9.612）の読む側と書く側（§9.656・§9.807）。
//!
//! 決まりは2つの列の並び: **鍵の列**（同じロットか）と**区別の列**（同じロットの何回目か）。持つのは
//! データソースマスタの役割「仕掛」の行の `[ロット識別JSON]`（`{"keys":[…],"pass":[…]}`・空欄＝既定）。
//! 一覧の行へ鍵（`__lotKey`）を添えるのは `attach()` の1箇所。画面の口は `/api/schedule/lot-identity`（読む・書く）。
//! 決まりは控えない（毎回マスタを読む＝書いた直後から今の値）。

use crate::master;
use crate::pyish::{py_str, py_str_or_empty, py_strip};
use crate::table_def::Fail;
use crate::{master_http, Ask, Reply};
use rusqlite::{params, Connection};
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

/// 同じ意味の列の別名の表（結合・ロットの見分け方・「できること」の判定が同じ表を読む）。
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

fn try_read(master_path: &Path) -> rusqlite::Result<Conf> {
    let c = master::open(master_path)?;
    let sql = format!("SELECT [{COLUMN}] FROM [{DATA_SOURCE_TABLE}] WHERE [役割]=?1 AND ([有効] IS NULL OR [有効]<>0)");
    let mut st = c.prepare(&sql)?;
    let mut rows = st.query(params![PURPOSE_WORK])?;
    Ok(match rows.next()? {
        Some(r) => parse(&crate::sqlfn::json_of(r.get_ref(0)?)),
        None => parse(&json!("")),
    })
}

/// マスタから、いま効いている決まりを読む。読めなければ既定。
pub fn read(master_path: &Path) -> Conf {
    try_read(master_path).unwrap_or_else(|_| parse(&json!("")))
}

/// 既定の置き場のマスタから読む。一瞬開けないときは前に読めた決まり（[`master::Kept`]）、1度も読めていなければ既定。
pub fn identity() -> Conf {
    static SEEN: master::Kept<Conf> = master::Kept::new();
    crate::datasource::dbs().and_then(|d| SEEN.settle(&d.master_path, try_read(&d.master_path).ok())).unwrap_or_else(|| parse(&json!("")))
}

const DENIED: &str = "この端末ではロットの見分け方を変えられません。変えられるのは、アクセス権限マスタの「マスタ編集」で\
                      管理のマスタ（データ接続）を直せる端末です。";

/// この端末が見分け方を変えてよいか（管理のマスタを直せる端末だけ。全端末に効くため）。
fn can_set() -> bool {
    let f = crate::plan_live::live_flags();
    crate::edit_levels::master_edit_capabilities(&f["role"], &f["masterEditStored"])["canEditAdminMaster"] == json!(true)
}

fn conf_json(c: &Conf) -> Value {
    json!({"keys": c.keys, "pass": c.pass, "note": c.note, "isDefault": c.is_default})
}

/// `GET /api/schedule/lot-identity`: いまの見分け方と、この端末が変えられるか（できないなら理由）。
pub fn get(_ask: &Ask) -> Reply {
    let ok = can_set();
    Reply::json(
        200,
        &json!({"ok": true, "identity": conf_json(&identity()), "defaults": DEFAULT_KEYS, "canSet": ok,
                "deniedReason": if ok { "" } else { DENIED }}),
    )
}

/// 役割「仕掛」の行へ書く。既定と同じなら空で残す。行が無ければ断る。
fn write(c: &Connection, raw: &Value, uid: &str) -> Result<Conf, Fail> {
    crate::path_config_write::ensure(c)?;
    let v = parse(raw);
    let saved = if v.is_default { String::new() } else { crate::pyish::py_dumps_ordered(&json!({"keys": v.keys, "pass": v.pass})) };
    let sql = format!("UPDATE [{DATA_SOURCE_TABLE}] SET [{COLUMN}]=?1,[更新者ID]=?2,[更新日時]=Now() WHERE [役割]=?3");
    if c.execute(&sql, params![saved, uid, PURPOSE_WORK])? == 0 {
        return Err(Fail::Value("役割「仕掛」のデータソースがありません（データ接続で役割を付けてから決めてください）。".into()));
    }
    Ok(v)
}

/// `POST /api/schedule/lot-identity`: 見分け方を変える（**全端末に効く**）。スケジュールの画面から変えるので scheduleモードへも開ける。
pub fn set(ask: &Ask) -> Reply {
    let endpoint = "schedule_start.lot_identity_set";
    if let Some(r) = master_http::denied("schedule_start", endpoint) {
        return r;
    }
    let x = match master_http::body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    if !can_set() {
        return Reply::json(403, &json!({"error": DENIED}));
    }
    let uid = master_http::user_id(&x);
    let raw = json!({"keys": x.get("keys"), "pass": x.get("pass")});
    let r =
        master_http::write_in("schedule_start", endpoint, &uid, |c| Ok(json!({"ok": true, "identity": conf_json(&write(c, &raw, &uid)?)})));
    master_http::reply(r, "")
}
