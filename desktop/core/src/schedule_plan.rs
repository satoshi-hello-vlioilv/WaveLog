//! 予定表の行を予定の形にし、測定の実績・完了突合を当てる段（P5(i)・§9.692）。
//!
//! 消した `backend/schedule_calc.py` の `_plan_entries`・`_apply_actual_source`・`_done_by_join` を、同じ手順で答える。
//! 完了突合の問い合わせ（`actual_match.lookup`）だけは共有・設定を読むので、**呼び手が関数で渡す**
//! （Python の側の試験表は同じ答えを返す差し替えで呼ぶ）。それ以外は行・索引・ロットの見分け方だけで決まる。
//! 明細（`detail`）は辞書だけを想定する（辞書でなければ Python は例外）。

use crate::lot_identity::{key_of, Conf};
use crate::pyish::{py_str, py_str_or_empty, truthy};
use crate::schedule_actuals::{assign_actuals, Index, Key};
use crate::schedule_state::{derive_state, has_times, join_times, manual_times, saved_actual_source, PLAN_TERMINAL_STATES};
use crate::schedule_strict::{apply_start_flag, stop_skips};
use crate::schedule_unplanned::{advance_note, lot_index};
use crate::schedule_view::{entry_of_row, record_key};
use serde_json::{json, Map, Value};

pub const FINISH_WHEN_GONE: &str = "gone";
pub const FINISH_WHEN_HIT: &str = "hit";
pub const DONE_BY_HIT: &str = "実績データに見つかったため完了にしました（仕掛に残っていても完了にする設定です）。";
pub const DONE_BY_HIT_SAVED: &str = "実績データで確認済みです（この予定に保存してあります）。";
pub const DONE_BY_GONE: &str = "仕掛から消えており、完了突合で確認できました。";
pub const DONE_BY_GONE_SAVED: &str = "仕掛から消えており、突合で確認済みです（この予定に保存してあります）。";
pub const DONE_GONE_NO_HIT: &str =
    "仕掛から消えています（突合先には見つかりません）。仕掛から無くなったロットは作業が終わったものとして完了にしています。";

/// 完了突合の問い合わせ（明細・予定の行 → 判定）。
pub type Lookup<'a> = &'a dyn Fn(&Value, &Value) -> Value;

fn get<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(&Value::Null)
}

fn text_or_empty(v: &Value) -> String {
    if truthy(v) {
        py_str(v)
    } else {
        String::new()
    }
}

fn text_or_null(v: &Value) -> Value {
    let t = text_or_empty(v);
    if t.is_empty() {
        Value::Null
    } else {
        json!(t)
    }
}

/// 完了突合が予定へ付ける欄と、その空の値。
fn actual_source_blank() -> Value {
    json!({"missingFromWork": null, "missingReason": "", "actualSource": null, "actualSourceSaved": false, "finishedAt": null, "startedAt": null,
           "finishedBy": "", "finishWhen": "", "autoDone": false, "doneReason": ""})
}

fn set(entry: &mut Value, k: &str, v: Value) {
    entry[k] = v;
}

/// 突合で当たった（または保存してあった）行で完了にする。完了日時が読めなくても完了にする。
pub fn done_by_join(entry: &mut Value, found: &Value, saved: bool) {
    let by_hit = get(found, "finishWhen").as_str() == Some(FINISH_WHEN_HIT);
    set(entry, "state", json!("完了"));
    set(entry, "autoDone", json!(true));
    set(entry, "actualSource", get(found, "values").clone());
    set(entry, "actualSourceSaved", json!(saved));
    set(entry, "finishedAt", text_or_null(get(found, "finishedAt")));
    set(entry, "startedAt", text_or_null(get(found, "startedAt")));
    set(entry, "finishedBy", json!(text_or_empty(get(found, "joinName"))));
    let fw = get(found, "finishWhen");
    set(entry, "finishWhen", if truthy(fw) { fw.clone() } else { json!(FINISH_WHEN_GONE) });
    set(entry, "missingFromWork", if by_hit { get(found, "missing").clone() } else { json!(true) });
    set(entry, "doneReason", json!(if by_hit { DONE_BY_HIT } else { DONE_BY_GONE }));
    if saved {
        set(entry, "missingReason", json!(if by_hit { DONE_BY_HIT_SAVED } else { DONE_BY_GONE_SAVED }));
    }
}

/// 完了突合で予定を完了へ移す。触るのは親の作業行で、まだ「予定」のものだけ（確定した完了／取消・測定の実績・子ロットは触らない）。
/// 保存済みの実績が最優先・次に突合の判定（当たれば完了・仕掛から消えていれば完了・判定できなければ動かさない）。
pub fn apply_actual_source(entry: &mut Value, detail: &Value, stored: &Value, lookup: Lookup) {
    if let Some(o) = actual_source_blank().as_object() {
        for (k, v) in o {
            entry[k] = v.clone();
        }
    }
    if get(entry, "kind").as_str() != Some("作業") || !get(entry, "parentId").is_null() {
        return;
    }
    let state = get(entry, "state").as_str().unwrap_or("").to_string();
    if PLAN_TERMINAL_STATES.contains(&state.as_str()) || !get(entry, "actual").is_null() {
        return;
    }
    if let Some(saved) = saved_actual_source(stored) {
        done_by_join(entry, &saved, true);
        return;
    }
    let hit = lookup(detail, entry);
    set(entry, "missingReason", json!(text_or_empty(get(&hit, "reason"))));
    if truthy(get(&hit, "complete")) {
        let mut found = hit.clone();
        found["values"] = get(&hit, "actual").clone();
        done_by_join(entry, &found, false);
        return;
    }
    set(entry, "missingFromWork", get(&hit, "missing").clone());
    if get(&hit, "missing") != &json!(true) {
        return;
    }
    set(entry, "state", json!("完了"));
    set(entry, "autoDone", json!(true));
    set(entry, "doneReason", json!(DONE_GONE_NO_HIT));
}

fn cell(r: &[Value], i: usize) -> &Value {
    r.get(i).unwrap_or(&Value::Null)
}

/// ① 予定表の行を予定の形にし、測定の実績・仕掛から消えたロットの扱いを当てる。
/// 戻り値は（予定の並び, 実績と突き合わせた鍵の集合＝並べ替え済み）。
pub fn plan_entries(rows: &[Vec<Value>], index: &Index, conf: &Conf, lookup: Lookup) -> (Vec<Value>, Vec<Key>) {
    let lots = lot_index(index);
    let parsed: Vec<(Value, Value)> = rows.iter().map(|r| entry_of_row(r)).collect();
    let mut plans: Vec<(i64, Key, String)> = Vec::new();
    for ((e, d), r) in parsed.iter().zip(rows) {
        if get(e, "kind").as_str() != Some("作業") {
            continue;
        }
        if let Some(k) = record_key(d, r) {
            plans.push((get(e, "id").as_i64().unwrap_or(0), k, get(e, "createdAt").as_str().unwrap_or("").to_string()));
        }
    }
    let owned = assign_actuals(index, &plans);
    let mut entries = Vec::new();
    let mut matched: Vec<Key> = Vec::new();
    for ((mut entry, detail), r) in parsed.into_iter().zip(rows) {
        let work = get(&entry, "kind").as_str() == Some("作業");
        let lot_key = if work {
            let mut m = Map::new();
            m.insert("lotNo".into(), get(&entry, "lotNo").clone());
            m.insert("castingNo".into(), get(&entry, "castingNo").clone());
            if let Some(o) = detail.as_object() {
                for (k, v) in o {
                    m.insert(k.clone(), v.clone());
                }
            }
            key_of(&m, conf)
        } else {
            String::new()
        };
        set(&mut entry, "lotKey", json!(lot_key));
        let id = get(&entry, "id").as_i64();
        let actual: Option<&Value> = if work { owned.iter().find(|(p, _)| Some(*p) == id).map(|(_, a)| *a) } else { None };
        let derived = derive_state(get(&entry, "storedState"), actual);
        set(&mut entry, "state", derived);
        set(&mut entry, "actual", actual.cloned().unwrap_or(Value::Null));
        set(&mut entry, "unplanned", json!(false));
        apply_actual_source(&mut entry, &detail, cell(r, 22), lookup);
        // 測定の記録の時刻が先。記録が無い・終えた記録に作業時間がそろっていないなら、人が入れた時刻（§9.847）
        let short = get(&entry, "state").as_str() == Some("完了") && actual.is_some_and(|a| !has_times(a));
        let manual = if actual.is_none() || short { manual_times(cell(r, 23)) } else { None };
        set(&mut entry, "manual", manual.clone().unwrap_or(Value::Null));
        if short && manual.is_some() {
            // 時刻は人が入れたものだけにし、記録との結び付きは残す（片方だけの時刻を混ぜない）
            let id = get(get(&entry, "actual"), "id").clone();
            set(&mut entry, "actualRecordId", id);
            set(&mut entry, "actual", Value::Null);
        }
        if actual.is_none() && manual.is_none() {
            let joined = join_times(&entry).unwrap_or(Value::Null);
            set(&mut entry, "manual", joined);
        }
        if let Some(a) = actual {
            let key: Vec<String> = get(a, "key").as_array().map(|k| k.iter().map(py_str_or_empty).collect()).unwrap_or_default();
            if let Ok(k) = <Key>::try_from(key) {
                if !matched.contains(&k) {
                    matched.push(k);
                }
            }
        }
        apply_start_flag(&mut entry, actual.unwrap_or(&Value::Null), cell(r, 24));
        set(&mut entry, "stopSkips", json!(stop_skips(cell(r, 25))));
        let note = advance_note(&entry, &detail, &lots);
        set(&mut entry, "advanceNote", note.unwrap_or(Value::Null));
        entries.push(entry);
    }
    matched.sort();
    (entries, matched)
}
