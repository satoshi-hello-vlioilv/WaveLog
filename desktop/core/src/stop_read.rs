//! 設備停止・行表示・勤務体系・稼働カレンダーを読む GET 7本（§9.781）。
//!
//! 停止内容・分類・内訳・停止時間・行表示・勤務体系・稼働カレンダー。**画面へ答える読む側はここの1か所**
//! （書く側は `stop_master`・`stop_rules`・`stop_minutes`・`row_style`・`config_master`）。
//! 消した Python の `routes/schedule.py` の5本と `routes/masters/stop_detail.py` の写しで、答えは凍結した試験表（`stop_read`）で見張る。
//!
//! 約束:
//!   * 答えを作るのは [`answer`] の1か所（口も試験も同じ道を通る）
//!   * 表が無いあいだは空。分類と停止時間だけは**種の値**を返す（番号は無い・最初の書込で本物になる）
//!   * **読めない（錠・壊れ）は空にせず失敗として返す**——稼働カレンダーの保存は設備ごとの全置換なので、
//!     「0件」と見せると、そのまま保存されて行が消える

use crate::config_master as config;
use crate::pyish::{py_float, py_int, py_str_or_empty, py_strip, truthy};
use crate::schedule_repo::{crosses_midnight, is_active, segment_day_offset, stop_equipment_list, stop_equipment_matches};
use crate::table_def::Fail;
use crate::textnorm::normalize_equipment_name;
use crate::{row_style, stop_master as stop, stop_minutes, stop_rules, Ask, Reply};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// 問いの引数（鍵→字。無ければ空）。
pub type Args<'a> = &'a dyn Fn(&str) -> String;

/// 内訳の段の上限（内訳 → 内訳の内訳・§9.390）。
const SUB_MAX_DEPTH: i64 = 2;
/// スライダーの刻み。選択肢の間を埋めるためのもの（選択肢そのものの刻みより細かくてよい）。
const SLIDER_STEP: f64 = 5.0;

fn arg(args: Args, key: &str) -> String {
    py_strip(&args(key)).to_string()
}

/// 有効な行（`flag` 列が空か真）。表が無ければ空、読めなければ失敗。
fn rows(c: &Connection, table: &str, sql: &str, n: usize, flag: usize) -> Result<Vec<Vec<Value>>, Fail> {
    if !crate::master::has_table(c, table)? {
        return Ok(Vec::new());
    }
    let all = crate::filter_preset::fetch(c, sql, vec![], n)?;
    Ok(all.into_iter().filter(|r| is_active(&r[flag])).collect())
}

/// `int(v or 0)`。
fn int(v: &Value) -> i64 {
    v.as_i64().or_else(|| v.as_f64().map(|f| f.trunc() as i64)).or_else(|| v.as_str().and_then(py_int)).unwrap_or(0)
}

/// `float(v or 0)`。
fn float(v: &Value) -> f64 {
    v.as_f64().or_else(|| v.as_str().and_then(py_float)).unwrap_or(0.0)
}

fn updated(at: &Value, by: &Value) -> (Value, String) {
    (crate::list_read::iso(at), py_str_or_empty(by))
}

/// `[(鍵, 呼び名, 説明)]` → 画面の選択肢。
fn choices(table: &[(&str, &str, &str)]) -> Value {
    Value::Array(table.iter().map(|(k, l, n)| json!({"key": k, "label": l, "note": n})).collect())
}

/// 形のそろった応答（`items` のほかは `more`）。
fn items(list: Vec<Value>, more: Value) -> Value {
    let mut m = Map::new();
    m.extend([
        ("ok".into(), json!(true)),
        ("configured".into(), json!(true)),
        ("stale".into(), json!(false)),
        ("items".into(), Value::Array(list)),
    ]);
    if let Value::Object(x) = more {
        m.extend(x);
    }
    Value::Object(m)
}

// ---- 稼働カレンダー ---------------------------------------------------------------------------------------------------

fn calendar(c: &Connection, equipment: &str) -> Result<Value, Fail> {
    let target = normalize_equipment_name(&json!(equipment));
    let sql = "SELECT [カレンダーID],[設備名],[区分],[曜日],[日付],[稼働],[開始時刻],[終了時刻],[表示順],[有効] FROM [稼働カレンダーマスタ] ORDER BY [設備名],[区分],[曜日],[日付],[表示順]";
    let entries: Vec<Value> = rows(c, config::CALENDAR, sql, 10, 9)?
        .iter()
        .filter(|r| normalize_equipment_name(&r[1]) == target)
        .map(|r| json!({"id": r[0], "equipment": r[1], "kind": r[2], "weekday": r[3], "date": r[4], "active": truthy(&r[5]), "start": r[6], "end": r[7]}))
        .collect();
    Ok(json!({"ok": true, "configured": true, "equipment": equipment, "entries": entries, "stale": false}))
}

// ---- 設備停止（分類 → 停止内容 → 内訳） -------------------------------------------------------------------------------

fn categories(c: &Connection) -> Result<Value, Fail> {
    if !crate::master::has_table(c, stop::CATEGORY)? {
        let seeds = stop::CATEGORY_SEEDS.iter().enumerate();
        let list =
            seeds.map(|(i, n)| json!({"id": null, "name": n, "colorKey": "", "order": (i + 1) * 10, "updatedAt": null, "updatedBy": ""}));
        return Ok(items(list.collect(), Value::Null));
    }
    let sql = "SELECT [分類ID],[名称],[色キー],[表示順],[有効],[更新日時],[更新者ID] FROM [設備停止分類マスタ] ORDER BY [表示順],[名称]";
    let list = rows(c, stop::CATEGORY, sql, 7, 4)?.into_iter().map(|r| {
        let (at, by) = updated(&r[5], &r[6]);
        json!({"id": r[0], "name": r[1], "colorKey": r[2], "order": r[3], "updatedAt": at, "updatedBy": by})
    });
    Ok(items(list.collect(), Value::Null))
}

/// 停止理由ID,設備名,分類,名称,標準所要分,色キー,表示順,有効,更新日時,更新者ID,連携機能
fn reasons(c: &Connection) -> Result<Vec<Vec<Value>>, Fail> {
    let sql = "SELECT [停止理由ID],[設備名],[分類],[名称],[標準所要分],[色キー],[表示順],[有効],[更新日時],[更新者ID],[連携機能] FROM [設備停止マスタ] ORDER BY [設備名],[表示順],[名称]";
    rows(c, stop::REASON, sql, 11, 7)
}

/// この設備を**名指しで**対象にした停止内容の数（設備を消す前の確かめ）。
pub fn reasons_naming(c: &Connection, equipment: &Value) -> Result<usize, Fail> {
    Ok(reasons(c)?.iter().filter(|r| crate::equipment_master::names_it(&stop_equipment_list(&r[1]), equipment)).count())
}

/// 内訳（サブカテゴリID,停止理由ID,名称,標準所要分,表示順,有効,更新日時,更新者ID,親サブカテゴリID,既定）。
/// **並びは「親 → その子」**。親を失った子も落とさない（見えないと消せない）。
fn subs(c: &Connection, reason: Option<i64>) -> Result<Vec<Vec<Value>>, Fail> {
    let sql = "SELECT [サブカテゴリID],[停止理由ID],[名称],[標準所要分],[表示順],[有効],[更新日時],[更新者ID],[親サブカテゴリID],[既定] FROM [設備停止サブカテゴリマスタ] ORDER BY [停止理由ID],[表示順],[名称]";
    let all = rows(c, stop::SUB, sql, 10, 5)?.into_iter().filter(|r| reason.is_none_or(|t| int(&r[1]) == t));
    let (top, kids): (Vec<_>, Vec<_>) = all.partition(|r| int(&r[8]) == 0);
    // 親ごとの子（親が初めて出た順）
    let mut groups: Vec<(i64, Vec<Vec<Value>>)> = Vec::new();
    for k in kids {
        let p = int(&k[8]);
        match groups.iter_mut().find(|g| g.0 == p) {
            Some(g) => g.1.push(k),
            None => groups.push((p, vec![k])),
        }
    }
    let mut out = Vec::new();
    for t in top {
        let id = int(&t[0]);
        out.push(t);
        if let Some(i) = groups.iter().position(|g| g.0 == id) {
            out.extend(groups.remove(i).1);
        }
    }
    out.extend(groups.into_iter().flat_map(|g| g.1));
    Ok(out)
}

/// 最初から選ばれる内訳（`停止理由ID:親ID` → 内訳のID）: ①候補が1つならそれ ②既定の印がある行 ③無し（§9.397）。
fn default_subs(all: &[Vec<Value>]) -> Value {
    let mut groups: BTreeMap<(i64, i64), Vec<&Vec<Value>>> = BTreeMap::new();
    for r in all {
        groups.entry((int(&r[1]), int(&r[8]))).or_default().push(r);
    }
    let pick =
        |g: &[&Vec<Value>]| if g.len() == 1 { Some(g[0][0].clone()) } else { g.iter().find(|r| truthy(&r[9])).map(|r| r[0].clone()) };
    Value::Object(groups.iter().filter_map(|((p, s), g)| Some((format!("{p}:{s}"), pick(g)?))).collect())
}

fn reason_list(c: &Connection, equipment: &str) -> Result<Value, Fail> {
    // 数えるのは1段目だけ（2段目まで足すと「3件」が何の数か読めない）
    let mut counts: BTreeMap<i64, i64> = BTreeMap::new();
    for r in subs(c, None)?.iter().filter(|r| int(&r[8]) == 0) {
        *counts.entry(int(&r[1])).or_default() += 1;
    }
    let mut rules = stop_rules::all(c)?;
    let unset = json!({"rows": [], "cols": [], "stored": false});
    let mut list = Vec::new();
    for r in reasons(c)?.iter().filter(|r| equipment.is_empty() || stop_equipment_matches(&r[1], &json!(equipment))) {
        let id = int(&r[0]);
        let link = stop::link_key(&r[10]);
        let (at, by) = updated(&r[8], &r[9]);
        list.push(json!({
            "id": r[0], "equipment": r[1], "equipmentList": stop_equipment_list(&r[1]), "equipmentLabel": stop::equipment_label(&py_str_or_empty(&r[1])),
            "subCount": counts.get(&id).copied().unwrap_or(0), "category": r[2], "name": r[3], "standardMinutes": r[4], "colorKey": r[5],
            "linkLabel": stop::link_label(&link), "linkKey": link, "insertRule": rules.remove(&id).unwrap_or_else(|| unset.clone()),
            "updatedAt": at, "updatedBy": by,
        }));
    }
    Ok(items(list, json!({"linkFeatures": choices(&stop::LINKS), "insertRuleVocab": stop_rules::vocab()})))
}

fn sub_list(c: &Connection, reason: &str) -> Result<(u16, Value), Fail> {
    let want = match (reason.is_empty(), py_int(reason)) {
        (true, _) => None,
        (_, Some(n)) => Some(n),
        _ => return Ok((400, json!({"error": "停止理由ID(stopReasonId)の指定が不正です。"}))),
    };
    let mut parents: Vec<Value> = Vec::new();
    for r in reasons(c)? {
        let equipment = py_str_or_empty(&r[1]);
        let (name, label) = (py_str_or_empty(&r[3]), stop::equipment_label(&equipment));
        // 設備が違えば同じ名前の停止が並ぶので、一覧の1行に出す字（label）は設備まで言う
        parents.push(json!({"id": int(&r[0]), "label": format!("{name}（{label}）"), "name": name, "equipment": equipment, "equipmentLabel": label, "standardMinutes": r[4]}));
    }
    parents.sort_by(|a, b| a["label"].as_str().cmp(&b["label"].as_str()));
    let list = subs(c, want)?.into_iter().map(|r| {
        let (pid, parent) = (int(&r[1]), int(&r[8]));
        let p = parents.iter().find(|p| p["id"] == json!(pid));
        let of = |k: &str| p.map_or(json!(""), |p| p[k].clone());
        let (at, by) = updated(&r[6], &r[7]);
        json!({"id": r[0], "stopReasonId": pid, "stopReasonName": of("name"), "stopReasonLabel": of("label"), "parentSubId": parent, "depth": if parent == 0 { 1 } else { 2 },
               // 登録された印そのもの（「1つしかないから既定」は`defaults`が答える）
               "isDefault": truthy(&r[9]), "name": r[2], "standardMinutes": r[3], "order": r[4], "updatedAt": at, "updatedBy": by})
    });
    let list: Vec<Value> = list.collect();
    let defaults = default_subs(&subs(c, None)?);
    Ok((200, items(list, json!({"parents": parents, "maxDepth": SUB_MAX_DEPTH, "defaults": defaults}))))
}

/// 停止時間の選択肢（**分の小さい順**）と、選択肢そのものから作るスライダーの範囲（2つ以上あるときだけ）。
fn minutes(c: &Connection) -> Result<Value, Fail> {
    let mut list: Vec<Value> = if crate::master::has_table(c, stop_minutes::TABLE)? {
        let sql = "SELECT [時間ID],[分],[有効],[更新日時],[更新者ID] FROM [設備停止時間マスタ]";
        let all = rows(c, stop_minutes::TABLE, sql, 5, 2)?;
        all.iter()
            .map(|r| {
                let (at, by) = updated(&r[3], &r[4]);
                json!({"id": r[0], "minutes": r[1], "updatedAt": at, "updatedBy": by})
            })
            .collect()
    } else {
        stop_minutes::SEEDS.iter().map(|m| json!({"id": null, "minutes": *m as f64, "updatedAt": null, "updatedBy": ""})).collect()
    };
    list.sort_by(|a, b| float(&a["minutes"]).total_cmp(&float(&b["minutes"])));
    let slider = match (list.first(), list.last()) {
        (Some(a), Some(b)) if float(&b["minutes"]) > float(&a["minutes"]) => {
            json!({"min": float(&a["minutes"]), "max": float(&b["minutes"]), "step": SLIDER_STEP})
        }
        _ => Value::Null,
    };
    Ok(items(list, json!({"slider": slider})))
}

// ---- 行表示 -----------------------------------------------------------------------------------------------------------

fn row_styles(c: &Connection) -> Result<Value, Fail> {
    use row_style::{norm, ALIGNS, LOOKS, PLACES, TIMES};
    let sql = "SELECT [行表示ID],[区分キー],[色キー],[アイコン],[アイコン表示],[有効],[更新日時],[更新者ID],[題名の見せ方],[題名の位置],[題名の揃え],[題名に時間] FROM [行表示マスタ] ORDER BY [区分キー]";
    let list = rows(c, row_style::TABLE, sql, 12, 5)?.into_iter().map(|r| {
        let (at, by) = updated(&r[6], &r[7]);
        json!({"id": r[0], "key": py_str_or_empty(&r[1]), "colorKey": py_str_or_empty(&r[2]), "icon": py_str_or_empty(&r[3]), "showIcon": r[4].is_null() || truthy(&r[4]),
               "titleLook": norm(&r[8], &LOOKS), "titlePlace": norm(&r[9], &PLACES), "titleAlign": norm(&r[10], &ALIGNS), "titleTime": norm(&r[11], &TIMES),
               "updatedAt": at, "updatedBy": by})
    });
    let list = list.collect();
    Ok(items(
        list,
        json!({"titleLooks": choices(&LOOKS), "titlePlaces": choices(&PLACES), "titleAligns": choices(&ALIGNS), "titleTimes": choices(&TIMES)}),
    ))
}

// ---- 勤務体系 ---------------------------------------------------------------------------------------------------------

/// 勤務体系の一覧。設備の指定が無い・`scope=all` なら全部、あればその設備に効く体系（専用が無ければ全設備共通）。
fn patterns(c: &Connection, equipment: &str, scope: &str) -> Result<Value, Fail> {
    let sql = "SELECT [勤務体系ID],[名称],[有効] FROM [勤務体系マスタ] ORDER BY [表示順],[勤務体系ID]";
    let all = rows(c, config::PATTERN, sql, 3, 2)?;
    let mut assigned: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    for r in rows(c, config::ASSIGN, "SELECT [勤務体系ID],[設備名],1 FROM [勤務体系設備マスタ] ORDER BY [設備名]", 3, 2)?
    {
        let name = py_strip(&py_str_or_empty(&r[1])).to_string();
        if !name.is_empty() {
            assigned.entry(int(&r[0])).or_default().push(name);
        }
    }
    // 日付補正は後から足した列。まだ無い表でも読む（未設定と同じ）
    let has_offset =
        crate::master::has_table(c, config::SEGMENT)? && crate::master::columns(c, config::SEGMENT)?.iter().any(|n| n == "日付補正");
    let sql = format!(
        "SELECT [勤務区分ID],[勤務体系ID],[名称],[開始時刻],[終了時刻],[有効],{} FROM [勤務区分マスタ] ORDER BY [表示順],[勤務区分ID]",
        if has_offset { "[日付補正]" } else { "NULL" }
    );
    let segments = rows(c, config::SEGMENT, &sql, 7, 5)?;
    let names = |r: &[Value]| assigned.get(&int(&r[0])).cloned().unwrap_or_default();
    let target = normalize_equipment_name(&json!(equipment));
    let mut hit: Vec<&Vec<Value>> = if scope == "all" || equipment.is_empty() {
        all.iter().collect()
    } else {
        all.iter().filter(|r| names(r).iter().any(|n| normalize_equipment_name(&json!(n)) == target)).collect()
    };
    if hit.is_empty() {
        hit = all.iter().filter(|r| names(r).is_empty()).collect();
    }
    let list = hit.into_iter().map(|r| {
        let own = names(r);
        let segs: Vec<Value> = segments
            .iter()
            .filter(|s| s[1] == r[0])
            .map(|s| {
                json!({"id": s[0], "name": s[2], "start": config::pad_hm(&py_str_or_empty(&s[3])), "end": config::pad_hm(&py_str_or_empty(&s[4])),
                       "crossesMidnight": crosses_midnight(&s[3], &s[4]), "dayOffset": segment_day_offset(&s[3], &s[4], &s[6])})
            })
            .collect();
        json!({"id": r[0], "equipmentText": if own.is_empty() { "全設備共通".to_string() } else { own.join("、") }, "equipment": own, "name": r[1], "segments": segs})
    });
    Ok(items(list.collect(), Value::Null))
}

// ---- 口 ---------------------------------------------------------------------------------------------------------------

/// 道（パス）と引数 → 状態コードと本文。
pub fn answer(c: &Connection, path: &str, args: Args) -> Result<(u16, Value), Fail> {
    let equipment = arg(args, "equipment");
    Ok((
        200,
        match path {
            "/api/schedule/calendar" => calendar(c, &equipment)?,
            "/api/schedule/stop-category-master" => categories(c)?,
            "/api/schedule/stop-reason-master" => reason_list(c, &equipment)?,
            "/api/schedule/stop-sub-master" => return sub_list(c, &arg(args, "stopReasonId")),
            "/api/schedule/stop-minutes-master" => minutes(c)?,
            "/api/schedule/row-style-master" => row_styles(c)?,
            "/api/schedule/shift-pattern-master" => patterns(c, &equipment, &args("scope"))?,
            _ => return Ok((404, json!({"error": format!("知らない口です: {path}")}))),
        },
    ))
}

/// 失敗したときの頭の字。
fn fail_word(path: &str) -> &'static str {
    match path {
        "/api/schedule/calendar" => "稼働カレンダーの読込に失敗しました",
        "/api/schedule/stop-category-master" => "設備停止分類マスタの読込に失敗しました",
        "/api/schedule/stop-reason-master" => "設備停止マスタの読込に失敗しました",
        "/api/schedule/stop-sub-master" => "設備停止サブカテゴリマスタの読込に失敗しました",
        "/api/schedule/stop-minutes-master" => "設備停止時間マスタの読込に失敗しました",
        "/api/schedule/row-style-master" => "行表示マスタの読込に失敗しました",
        _ => "勤務体系マスタの読込に失敗しました",
    }
}

/// 7本の GET の口。読む前に、足りない表・列だけ用意する（種の番号が無いままだと、画面で直せない）。
pub fn get(ask: &Ask) -> Reply {
    let run = || -> Result<(u16, Value), Fail> {
        let c = crate::master_http::open_master()?;
        if let Err(e) = config::prepare_missing(&c) {
            let text = format!("設定系マスタの表を用意できません（在るぶんだけ読みます）: {e}");
            crate::mirror_service::app_log(crate::mirror_state::Level::Warning, &text);
        }
        answer(&c, ask.path, &|k| crate::query::get(ask.query, k).unwrap_or_default())
    };
    match run() {
        Ok((status, body)) => Reply::json(status, &body),
        Err(e) => Reply::json(500, &json!({"error": format!("{}: {e}", fail_word(ask.path))})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 読めないときは「0件」にしない（稼働カレンダーの保存は全置換なので、空に見せると行が消える）。
    #[test]
    fn unreadable_is_not_empty() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE [稼働カレンダーマスタ] ([カレンダーID] INTEGER)").unwrap();
        assert!(answer(&c, "/api/schedule/calendar", &|_| String::new()).is_err());
    }

    /// 足りない表・列だけ用意する。2回目は何もしない。用意すると分類の種が番号を持つ。
    #[test]
    fn prepares_only_what_is_missing() {
        let c = Connection::open_in_memory().unwrap();
        crate::sqlfn::register(&c).unwrap();
        let ids = |c: &Connection| answer(c, "/api/schedule/stop-category-master", &|_| String::new()).unwrap().1["items"][0]["id"].clone();
        assert_eq!(ids(&c), Value::Null);
        assert!(config::prepare_missing(&c).unwrap());
        assert_eq!(ids(&c), json!(1));
        assert!(!config::prepare_missing(&c).unwrap());
        c.execute_batch("ALTER TABLE [勤務区分マスタ] DROP COLUMN [日付補正]").unwrap();
        assert!(config::prepare_missing(&c).unwrap());
    }

    #[test]
    fn bad_reason_id_is_refused() {
        let c = Connection::open_in_memory().unwrap();
        assert_eq!(answer(&c, "/api/schedule/stop-sub-master", &|_| "abc".into()).unwrap().0, 400);
    }
}
