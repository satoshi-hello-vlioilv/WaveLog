//! ダッシュボードのパネルが数える元（§9.628・§9.797）。元の鍵 → 数えるファイルの並び（`dash_pivot::Part`）。
//!
//! 元の鍵（パネルの`source`）は4つの形:
//! - `src:<キー>` … データソースマスタの1行（仕掛・品質・実績・その他）。読むのは写し（`tables::cfg()`・共有は直接読まない）。
//!   設備ごとのファイル（ファイル名の型・§9.595）は設備ごとに1つずつ
//! - `role:<役割>` … 役割（仕掛・品質・実績）を担うデータソース。組み込みのダッシュボードはこれで書く（キーを変えても同じ表が開く）
//! - `rec` … 測定データ（作業の記録）／ `plan` … 作業予定。どちらも設備ごとの表へ写して数える（写しは`dash_material.rs`）
//!
//! 設備の段（@equip）: 設備ごとのファイル・表は1つの設備。1つの表のデータソースは、設備の列（[`EQUIP_COLUMNS`]の最初に在る列）の
//! 値を設備マスタの名前へそろえる（残仕掛設備ｺｰｽは「次の設備」なので前方一致）。

use crate::dash_equip::{norm, Matcher};
use crate::dash_keys::{Clock, Equip};
pub use crate::dash_material::Fail;
use crate::dash_material::{self, Kind};
use crate::dash_pivot::{open, Part, Work};
use crate::pyish::py_str_or_empty;
use crate::tables::{self, ForKey};
use crate::{datasource, mirror, schedule_repo};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

pub const REC: &str = "rec";
pub const PLAN: &str = "plan";
const REC_NAME: &str = "測定データ";
const PLAN_NAME: &str = "作業予定";
const REC_START: &str = "作業開始";
const PLAN_START: &str = "予定開始";
/// 自設備の印（この端末の使用設備。画面が問い合わせる前に置き換える）
pub const MINE: &str = "@mine";
/// 組み込みが名前で言える役割
const ROLES: [&str; 3] = ["仕掛", "品質", "実績"];
/// 1つの表のデータソースで設備を見分ける列（先に在る物）と取り出し方
const EQUIP_COLUMNS: [(&str, &str); 6] = [
    ("設備名", "そのまま"),
    ("設備", "そのまま"),
    ("BOX設計_設備名", "そのまま"),
    ("残仕掛設備ｺｰｽ", "前方一致"),
    ("残仕掛設備コース", "前方一致"),
    ("ZANMC", "前方一致"),
];
/// 所要時間（分）の列。数えた値も分なので、画面は端末の時間の書き方で書く
const MINUTE_COLUMNS: [&str; 4] = ["作業時間（分）", "見積（分）", "経過（分）", "遅れ（分）"];
const MINUTE_AGGS: [&str; 12] = ["sum", "avg", "min", "max", "median", "q1", "q3", "iqr", "range", "sd", "mode", "pct"];

/// 数える元: 並び・読めなかった設備 `[{name, error, kind}]`・元の名前。
#[derive(Debug, Default)]
pub struct Found {
    pub parts: Vec<Part>,
    pub failed: Vec<Value>,
    pub name: String,
}

/// 数える側が元に聞くこと（本物は[`Live`]・網は決めた表を渡す）。
pub trait Sources {
    fn parts(&self, source: &str, equips: &[String], basis: &str) -> Result<Found, Fail>;
    /// その元で設備の段（@equip）を使えるか
    fn equip_ok(&self, source: &str) -> bool;
    /// 設備マスタの有効な設備（表示順）
    fn equipment_names(&self) -> Vec<String>;
    /// パネルに使える元の並び
    fn items(&self) -> Vec<Value>;
}

fn stop(status: u16, kind: &'static str, error: impl Into<String>) -> Fail {
    Fail { error: error.into(), kind, status }
}

/// 値（measure）が所要時間（分）か: 分の列を、分のまま返す集計で数えたとき（件数・割合などの表し方は分でない）。
pub fn minutes_of(m: &Value) -> bool {
    let has = |k: &str, list: &[&str]| m[k].as_str().is_some_and(|s| list.contains(&s));
    has("column", &MINUTE_COLUMNS) && has("agg", &MINUTE_AGGS) && !crate::pyish::truthy(&m["show"])
}

/// この端末の本物の元。
pub struct Live;

fn quiet(what: &str, e: impl std::fmt::Display) {
    crate::mirror_service::app_log(crate::mirror_state::Level::Warning, &format!("{what}: {e}"));
}

/// 元の鍵 → データソースのキー（role: は役割を担うキー）。分からなければ空。
fn key_of(source: &str) -> String {
    match (source.strip_prefix("src:"), source.strip_prefix("role:")) {
        (Some(k), _) => k.to_string(),
        (_, Some(r)) if ROLES.contains(&r) => datasource::dbs().and_then(|d| d.purpose_key(r)).unwrap_or("").to_string(),
        _ => String::new(),
    }
}

fn entry(key: &str) -> Option<&'static Value> {
    datasource::dbs()?.entry(key).filter(|e| e["role"] == "readonly")
}

fn text(e: &Value, k: &str) -> String {
    py_str_or_empty(&e[k])
}

/// 元の呼び名（無ければキー）。
fn label(key: &str, e: &Value) -> String {
    Some(text(e, "label")).filter(|s| !s.is_empty()).unwrap_or_else(|| key.to_string())
}

fn from_tables(f: tables::Fail) -> Fail {
    stop(503, if f.copying { "copying" } else { "error" }, f.msg)
}

/// 1つの表のデータソースの設備の段の決め方（設備の列が無ければ None）。
fn equip_spec(path: &Path, preferred: &str, names: impl FnOnce() -> Vec<String>) -> Option<Equip> {
    let cols = || -> Result<Vec<String>, crate::dash_keys::Stop> {
        let c = open(path)?;
        let all = tables::table_names(&c).map_err(|f| crate::dash_keys::Stop::Broken(f.msg))?;
        let part = Part { preferred: preferred.into(), ..Default::default() };
        Ok(part.pick(&all).map(|t| crate::master::columns(&c, &t)).transpose()?.unwrap_or_default())
    };
    let have = cols().map_err(|e| quiet("表の列を読めない（設備の段は使えないものとして続ける）", e.text())).ok()?;
    let (col, mode) = EQUIP_COLUMNS.iter().find(|(c, _)| have.iter().any(|h| h == c))?;
    Some(Equip::Column(col.to_string(), Arc::new(Matcher::new(&names(), mode))))
}

/// 設備ごとの作業日・直の決め方（勤務体系マスタ。設備の体系が無ければ全設備の既定）。読めなければ作業日は暦の日・直は「直の外」。
fn clocks(names: &[&String]) -> HashMap<String, Arc<Clock>> {
    let mut out = HashMap::new();
    let mut run = || -> Result<(), String> {
        let c = crate::master_http::open_master().map_err(|e| e.to_string())?;
        let base = schedule_repo::shift_rows(&c, &json!(""))?;
        for n in names {
            let own = schedule_repo::shift_rows(&c, &json!(n))?;
            out.insert(n.to_string(), Arc::new(Clock::new(if own.is_empty() { base.clone() } else { own })));
        }
        Ok(())
    };
    if let Err(e) = run() {
        quiet("勤務体系を読めない（作業日は暦の日・直は「直の外」で数える）", e);
    }
    out
}

/// 測定データ・作業予定: 設備ごとの表。
fn work_parts(kind: Kind, equips: &[String], basis: &str) -> Result<Found, Fail> {
    let (path, all) = dash_material::file_of(kind)?;
    let pick: Vec<String> = equips.iter().map(|x| norm(x)).collect();
    let all: Vec<(String, String)> = all.into_iter().filter(|(eq, _)| pick.is_empty() || pick.contains(&norm(eq))).collect();
    let (name, start, what) = match kind {
        Kind::Rec => (REC_NAME, REC_START, "測定データ（作業の記録）"),
        Kind::Plan => (PLAN_NAME, PLAN_START, "作業予定"),
    };
    let failed = unread_of(kind, &pick);
    if all.is_empty() {
        return Err(match failed.first() {
            Some(f) => stop(503, if f["kind"] == "copying" { "copying" } else { "error" }, text(f, "error")),
            None => stop(404, "unknown", format!("数える{what}がありません。")),
        });
    }
    let clocks = clocks(&all.iter().map(|(eq, _)| eq).collect::<Vec<_>>());
    let one = |(eq, t): (String, String)| Part {
        path: path.clone(),
        preferred: t.clone(),
        table: t,
        candidates: None,
        work: Some(Work { clock: clocks.get(&eq).cloned().unwrap_or_default(), basis: basis.into(), start: start.into() }),
        equip: Some(Equip::Name(eq.clone())),
        name: eq,
    };
    Ok(Found { parts: all.into_iter().map(one).collect(), failed, name: name.into() })
}

/// 測定の記録を読めていない設備（パネルの足元が「数に入っていない」と言う・§9.904）。作業予定も、完了・作業中は記録から決まる。
fn unread_of(kind: Kind, pick: &[String]) -> Vec<Value> {
    let counted = |u: &Value| pick.is_empty() || u["equipment"] == "この端末" || pick.contains(&norm(&text(u, "equipment")));
    let one = |u: Value| {
        let say = text(&u, "say");
        let error = match kind {
            Kind::Rec => format!("測定の記録を読めていません（{say}）"),
            Kind::Plan => format!("測定の記録を読めていないので、完了・作業中を数えられません（{say}）"),
        };
        json!({"name": u["equipment"], "error": error, "kind": if u["copying"] == true { "copying" } else { "error" }})
    };
    crate::records_read::missing("").into_iter().filter(counted).map(one).collect()
}

impl Live {
    fn src_parts(&self, key: &str, equips: &[String]) -> Result<Found, Fail> {
        let missing =
            || stop(404, "unknown", format!("データソース「{key}」がありません（マスタ管理 > データソースのキーを確かめてください）。"));
        let e = entry(key).ok_or_else(missing)?;
        let (name, pattern) = (label(key, e), text(e, "pattern"));
        if pattern.is_empty() {
            let c = tables::cfg(key).map_err(from_tables)?;
            let equip = equip_spec(&c.path, &c.preferred, || self.equipment_names());
            let part = Part { path: c.path, preferred: c.preferred, equip, name: name.clone(), ..Default::default() };
            return Ok(Found { parts: vec![part], failed: Vec::new(), name });
        }
        let folder = text(e, "path");
        let pick: Vec<String> = equips.iter().map(|x| norm(x)).collect();
        let mut out = Found { name, ..Default::default() };
        let mut copying = None;
        for (k, eq, _) in tables::pattern_files(key, &folder, &pattern) {
            if !pick.is_empty() && !pick.contains(&k) {
                continue;
            }
            match tables::cfg_for_key(key, &eq) {
                Ok(c) => {
                    out.parts.push(Part {
                        path: c.path,
                        preferred: c.preferred,
                        equip: Some(Equip::Name(eq.clone())),
                        name: eq,
                        ..Default::default()
                    });
                }
                Err(e) => {
                    let f = match e {
                        ForKey::NoFile(m) => stop(503, "error", m),
                        ForKey::Fail(f) => from_tables(f),
                    };
                    out.failed.push(json!({"name": eq, "error": f.error, "kind": f.kind}));
                    if f.kind == "copying" {
                        copying.get_or_insert(f);
                    }
                }
            }
        }
        if out.parts.is_empty() {
            let none = || stop(404, "unknown", format!("フォルダ「{folder}」に、型「{pattern}」に合うファイルがありません。"));
            return Err(copying.unwrap_or_else(none));
        }
        Ok(out)
    }
}

impl Sources for Live {
    fn parts(&self, source: &str, equips: &[String], basis: &str) -> Result<Found, Fail> {
        if equips.iter().any(|x| x == MINE) {
            // 自設備は画面が置き換えてから聞く。置き換わらずに来た＝使用設備が決まっていない
            let why = "この端末の使用設備が未登録です（ヘッダーの「使用設備」から登録すると、その設備で数えます）。";
            return Err(stop(404, "unknown", why));
        }
        match source {
            REC => return work_parts(Kind::Rec, equips, basis),
            PLAN => return work_parts(Kind::Plan, equips, basis),
            _ => {}
        }
        let key = key_of(source);
        if key.is_empty() {
            let what = match source.strip_prefix("role:") {
                Some(r) => format!("役割「{r}」のデータソース"),
                None => format!("元「{source}」"),
            };
            return Err(stop(404, "unknown", format!("{what}がありません（マスタ管理 > データソースで役割を選んでください）。")));
        }
        self.src_parts(&key, equips)
    }

    fn equip_ok(&self, source: &str) -> bool {
        if source == REC || source == PLAN {
            return true;
        }
        let key = key_of(source);
        if entry(&key).is_some_and(|e| !text(e, "pattern").is_empty()) {
            return true;
        }
        tables::cfg(&key).is_ok_and(|c| equip_spec(&c.path, &c.preferred, Vec::new).is_some())
    }

    fn equipment_names(&self) -> Vec<String> {
        let read = || crate::master_http::open_master().and_then(|c| crate::equipment_master::names_using(&c, ""));
        read().unwrap_or_else(|e| {
            quiet("設備マスタを読めない（設備の列の値をそのまま設備名にする）", e);
            Vec::new()
        })
    }

    /// 測定データ → 作業予定 → データソース（表示順）。
    fn items(&self) -> Vec<Value> {
        let work = |key: &str, name: &str, hint: &str| json!({"key": key, "name": name, "role": "", "equip": true, "work": true, "state": "ready", "hint": hint});
        let mut out = vec![
            work(REC, REC_NAME, "作業の記録（実績データリストと同じ行）。設備ごと・作業日・直で数えられます"),
            work(PLAN, PLAN_NAME, "作業スケジュールの予定（予定・作業中・完了）。予定開始で作業日・直を決めます"),
        ];
        let Some(d) = datasource::dbs() else { return out };
        let copies = copies();
        let copied = |key: &str, path: &str| copies.as_ref().is_none_or(|d| mirror::copied(d, key, path).is_some()); // 待たない・写さない
        for (key, e) in d.entries.iter().filter(|(_, e)| e["role"] == "readonly") {
            let (name, by_file) = (label(key, e), !text(e, "pattern").is_empty());
            let tail = if by_file { "（設備ごとのファイル）" } else { "" };
            out.push(json!({"key": format!("src:{key}"), "name": name, "role": text(e, "purpose"), "equip": if by_file { json!(true) } else { Value::Null },
                            "work": false, "state": state_of(key, e, &copied), "hint": format!("データソース「{name}」{tail}")}));
        }
        out
    }
}

/// 手元の写しの置き場（写して読まない端末は None＝いつでも読める）。
fn copies() -> Option<std::path::PathBuf> {
    let root = crate::env::root()?;
    let live = crate::master::path_config(root, &crate::paths::std_env);
    let on = mirror::enabled_of(crate::master::path_config_value(&live, "db_mirror_enabled").as_deref());
    on.then(|| mirror::cache_dir(&crate::paths::work_dir(root, &crate::paths::std_env)))
}

/// データソースの元の状態（§9.630）: ready（読める）・copying（共有の元をまだ手元へ写せていない＝選べるが、写し終えてから数える）・
/// unset（置き場が未設定＝選べない）。設備ごとのファイルは ready（読めない設備は数えるときに名指しする）。
pub fn state_of(key: &str, e: &Value, copied: &dyn Fn(&str, &str) -> bool) -> &'static str {
    let path = text(e, "path");
    if crate::pyish::py_strip(&path).is_empty() {
        "unset"
    } else if !text(e, "pattern").is_empty() || copied(key, crate::pyish::py_strip(&path)) {
        "ready"
    } else {
        "copying"
    }
}

/// 役割 → その役割を担う元の鍵（組み込みの role: を画面が名前で言うため）。
pub fn roles() -> Value {
    let one = |r: &&str| Some((r.to_string(), json!(format!("src:{}", datasource::dbs()?.purpose_key(r)?))));
    Value::Object(ROLES.iter().filter_map(one).collect::<Map<_, _>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_says_ready_copying_or_unset() {
        let e = |path: &str, pattern: &str| json!({"path": path, "pattern": pattern});
        assert_eq!(state_of("X", &e(" ", ""), &|_, _| true), "unset");
        assert_eq!(state_of("X", &e("/far/a.sqlite3", ""), &|_, _| false), "copying");
        assert_eq!(state_of("X", &e("/far/a.sqlite3", ""), &|k, p| k == "X" && p == "/far/a.sqlite3"), "ready");
        assert_eq!(state_of("X", &e("/far", "{設備}.sqlite3"), &|_, _| false), "ready");
    }

    #[test]
    fn minutes_are_only_minute_columns_kept_as_minutes() {
        assert!(minutes_of(&json!({"column": "作業時間（分）", "agg": "avg"})));
        assert!(!minutes_of(&json!({"column": "作業時間（分）", "agg": "n"})));
        assert!(!minutes_of(&json!({"column": "作業時間（分）", "agg": "avg", "show": "pct_total"})));
        assert!(!minutes_of(&json!({"column": "重量", "agg": "avg"})));
    }

    #[test]
    fn own_equipment_must_be_replaced_first() {
        let f = Live.parts(REC, &[MINE.to_string()], "work").unwrap_err();
        assert_eq!((f.status, f.kind), (404, "unknown"));
        assert!(f.error.contains("使用設備が未登録"));
    }
}
