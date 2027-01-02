//! 作業スケジュールの、予定の応答（`plan_service`）のほかに読む GET 2本（§9.784）: 換算係数と全設備の俯瞰。
//!
//! どちらも**予定と同じ部品**から答える——見積は `plan_estimate`、展開は `plan_read`、モデルは `lf_model`。時刻や係数をここで数え直さない。
//! モデルは控えない（いつも今の記録から作る）ので、「再計算」の口は要らない。過去履歴は `schedule_history`。
//! 消した Python の `routes/schedule.py`・`load_factor.points()` の写しで、答えは凍結した試験表（`schedule_read`）で見張る。

use crate::load_factor::{points, round_to, FACTOR_KEYS, FACTOR_LABELS};
use crate::match_io::{work_key, DbsResolve};
use crate::plan_estimate::Kit;
use crate::plan_read::{read_expand, Source};
use crate::plan_service::{open, Env, Opened};
use crate::pyish::{py_str_or_empty, py_strip, truthy};
use crate::record_facts::Facts;
use crate::schedule_calendar::iso;
use crate::schedule_state::{parse_dt, PLAN_REORDERABLE_STATE};
use crate::textnorm::normalize_equipment_name;
use crate::{equipment_master, query, schedule_repo as sr, Ask, Reply};
use chrono::{Duration, NaiveDateTime};
use rusqlite::Connection;
use serde_json::{json, Map, Value};

/// 俯瞰ボードに出す予定は何時間先までか（画面の既定の幅24時間より長く持ち、48時間へ切り替えても取り直さない）。
const OVERVIEW_WINDOW_HOURS: i64 = 48;
/// 俯瞰ボードの1設備の帯の数の上限。
const OVERVIEW_BLOCKS_MAX: usize = 40;

fn get<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(&Value::Null)
}

// ---- 換算係数 ---------------------------------------------------------------------------------------------------------

/// この設備に効く上書きの行（設備専用と、設備名が空の全設備共通）。
fn overrides(master: &Connection, equipment: &Value) -> Vec<Value> {
    let want = normalize_equipment_name(equipment);
    let entry = |r: &Vec<Value>| {
        json!({"id": r[0], "equipment": r[1], "factor": r[2], "level": r[3], "coefficient": r[4], "reason": py_str_or_empty(&r[5]),
               "updatedAt": crate::list_read::iso(&r[7]), "updatedBy": py_str_or_empty(&r[8])})
    };
    let rows = sr::load_factor_override_rows(master);
    rows.iter().filter(|r| !truthy(&r[1]) || normalize_equipment_name(&r[1]) == want).map(entry).collect()
}

/// モデルを画面の形へ（係数は因子の並びの順・3桁）。
fn model_view(m: &Value, overrides: Vec<Value>) -> Value {
    let num = |k: &str, digits: usize| round_to(get(m, k).as_f64().unwrap_or(0.0), digits);
    let mut factors = Vec::new();
    for key in FACTOR_KEYS {
        for (level, value) in get(get(m, "factors"), key).as_object().into_iter().flatten() {
            let n = get(get(get(m, "counts"), key), level).as_i64().unwrap_or(0);
            factors.push(json!({"key": key, "level": level, "value": round_to(value.as_f64().unwrap_or(0.0), 3), "n": n}));
        }
    }
    json!({"basis": get(m, "basis"), "equipment": get(m, "equipment"), "n": get(m, "n"), "excluded": get(m, "excluded"),
           "T0": num("T0", 1), "sigmaLog": num("sigmaLog", 3), "calculatedAt": get(m, "calculatedAt"),
           "boundaries": get(m, "boundaries"), "factors": factors, "overrides": overrides})
}

/// 1台の換算係数・1件ごとの点・要約（`GET /api/schedule/load-factors`）。`records` は測定の記録の材料。
pub fn load_factors(master: &Connection, records: &Facts, equipment: &str, stamp: &str) -> Result<(u16, Value), String> {
    let equipment = py_strip(equipment);
    if equipment.is_empty() {
        return Ok((400, json!({"error": "どの設備の換算係数か指定してください(equipment)。"})));
    }
    let eq = json!(equipment);
    let model = records.model(&eq, stamp)?;
    let (pts, accuracy) = match &model {
        Some(m) => {
            let kit = Kit::new(master, &eq, Some(m));
            points(m, &records.training(&eq)?, &|detail, crew| kit.work(detail, crew))?
        }
        None => (Vec::new(), Value::Null),
    };
    let labels: Map<String, Value> = FACTOR_LABELS.iter().map(|(k, l, u)| (k.to_string(), json!({"label": l, "unit": u}))).collect();
    let view = model.map(|m| model_view(&m, overrides(master, &eq)));
    Ok((
        200,
        json!({"ok": true, "configured": true, "equipment": equipment, "model": view, "points": pts, "accuracy": accuracy,
               "factorLabels": labels, "stale": false}),
    ))
}

// ---- 全設備の俯瞰（§9.9） ---------------------------------------------------------------------------------------------

/// 展開した予定を1設備1行へ圧縮する。
fn overview_row(equipment: &str, plan: &Value, now: NaiveDateTime) -> Value {
    let window_end = now + Duration::hours(OVERVIEW_WINDOW_HOURS);
    let (mut blocks, mut active) = (Vec::new(), Value::Null);
    let (mut pending_minutes, mut pending_count, mut max_overdue) = (0.0_f64, 0, 0.0_f64);
    for e in get(plan, "entries").as_array().into_iter().flatten() {
        let state = get(e, "state").as_str().unwrap_or("");
        let (running, waiting) = (state == "着手", state == PLAN_REORDERABLE_STATE);
        if running {
            active = json!({"id": e["id"], "lotNo": get(e, "lotNo"), "title": get(e, "title"), "elapsedMinutes": get(get(e, "actual"), "elapsedMinutes")});
        } else if waiting {
            pending_count += 1;
            pending_minutes += get(get(e, "estimate"), "minutes").as_f64().unwrap_or(0.0);
        }
        let overdue = get(e, "overdueMinutes");
        max_overdue = max_overdue.max(overdue.as_f64().unwrap_or(0.0));
        let at = |k: &str| get(e, k).as_str().and_then(|t| parse_dt(t).ok().flatten());
        let (true, Some(start), Some(end)) = (running || waiting, at("plannedStart"), at("plannedEnd")) else { continue };
        if end < now || start > window_end {
            continue;
        }
        blocks.push(json!({"id": e["id"], "kind": e["kind"], "state": state, "plannedStart": e["plannedStart"], "plannedEnd": e["plannedEnd"],
                           "lotNo": get(e, "lotNo"), "title": get(e, "title"), "overdueMinutes": if truthy(overdue) { overdue.clone() } else { json!(0) }}));
        if blocks.len() >= OVERVIEW_BLOCKS_MAX {
            break;
        }
    }
    json!({"equipment": equipment, "anchor": get(plan, "anchor"), "active": active, "pendingCount": pending_count,
           "pendingMinutes": round_to(pending_minutes, 1), "maxOverdueMinutes": round_to(max_overdue, 1), "blocks": blocks,
           "warningCount": get(plan, "warnings").as_array().map_or(0, Vec::len)})
}

/// 読めなかった設備の1行（§9.899）。残りは分からないので、0件と言わず空にして理由を持つ。
fn overview_problem(equipment: &str, why: &str) -> Value {
    json!({"equipment": equipment, "problem": why, "anchor": null, "active": null, "pendingCount": null, "pendingMinutes": null,
           "maxOverdueMinutes": null, "blocks": [], "warningCount": 0})
}

/// 「作業予定」で使う設備だけを、1台ずつ展開して並べる（§9.302）。1台が読めなくても、ほかの設備は出す。記録・実績の索引・モデルの材料は1回だけ読む。
pub fn overview(env: &dyn Env) -> Result<(u16, Value), Reply> {
    let now = env.now();
    let Some(Opened { shared, master, stale }) = open(env)? else {
        return Ok((200, json!({"ok": true, "configured": false, "equipment": [], "generatedAt": iso(now)})));
    };
    let fail = |e: String| Reply::json(500, &json!({"error": format!("全設備の予定を読めません: {e}")}));
    let names = equipment_master::names_using(&master, "schedule").map_err(|e| fail(e.to_string()))?;
    let (records, stamp) = (env.records(), env.stamp());
    let (conf, defs) = (env.conf(), env.finish_defs());
    let lookup = |d: &Value, p: &Value| env.lookup(d, p, &defs);
    let one = |name: &String| -> Result<Value, String> {
        let equipment = json!(name);
        let model = records.model(&equipment, &stamp).unwrap_or(None);
        // 見るのは「今どこが動いているか・残りどれだけか」なので、計画外の実績の完了分は混ぜない（さかのぼりの時間なし）
        let plan = read_expand(&Source {
            shared: &shared,
            master: &master,
            equipment: &equipment,
            now,
            index: &records.index,
            conf: &conf,
            lookup: &lookup,
            model: model.as_ref(),
            history: None,
            history_hours: Value::Null,
            include_unplanned: true,
            datetime_cols: true,
        })?;
        Ok(overview_row(name, &plan, now))
    };
    let list: Vec<Value> = names.iter().map(|n| one(n).unwrap_or_else(|why| overview_problem(n, &why))).collect();
    Ok((200, json!({"ok": true, "configured": true, "equipment": list, "generatedAt": iso(now), "stale": stale})))
}

// ---- 設備を消す前の確かめ -----------------------------------------------------------------------------------------------

/// この設備に紐づくスケジュール側のデータの件数（設備マスタの削除の前に見せる内訳）。機能が未設定なら全部 0・共有を読めなければ `None`。
/// 予定は**実績を突き合わせた後の状態**で数え、計画外の実績（共有に行が無い）は数えない。
pub fn references(env: &dyn Env, equipment: &str) -> Result<Option<Value>, String> {
    let answer = |n: [usize; 6]| {
        json!({"pendingPlans": n[0], "inProgressPlans": n[1], "completedPlans": n[2], "calendarRows": n[3], "stopReasonRows": n[4],
               "loadFactorOverrideRows": n[5]})
    };
    let Opened { shared, master, .. } = match open(env) {
        Ok(Some(o)) => o,
        Ok(None) => return Ok(Some(answer([0; 6]))),
        Err(_) => return Ok(None),
    };
    let eq = json!(equipment);
    let records = env.records();
    let model = records.model(&eq, &env.stamp())?;
    let (conf, defs) = (env.conf(), env.finish_defs());
    let lookup = |d: &Value, p: &Value| env.lookup(d, p, &defs);
    let plan = read_expand(&Source {
        shared: &shared,
        master: &master,
        equipment: &eq,
        now: env.now(),
        index: &records.index,
        conf: &conf,
        lookup: &lookup,
        model: model.as_ref(),
        history: None,
        history_hours: json!(crate::plan_response::DEFAULT_HISTORY_HOURS),
        include_unplanned: false,
        datetime_cols: true,
    })?;
    let entries = get(&plan, "entries").as_array().cloned().unwrap_or_default();
    let state = |s: &str| entries.iter().filter(|e| get(e, "state").as_str() == Some(s)).count();
    let want = normalize_equipment_name(&eq);
    Ok(Some(answer([
        state(PLAN_REORDERABLE_STATE),
        state("着手"),
        state("完了"),
        sr::calendar_rows(&master, &eq).len(),
        crate::stop_read::reasons_naming(&master, &eq).map_err(|e| e.to_string())?,
        sr::load_factor_override_rows(&master).iter().filter(|r| normalize_equipment_name(&r[1]) == want).count(),
    ])))
}

// ---- 口 --------------------------------------------------------------------------------------------------------------

pub fn load_factors_get(ask: &Ask) -> Reply {
    let resolve = DbsResolve;
    let wk = work_key();
    let env = crate::plan_live::Live::new(&resolve, &wk);
    let equipment = query::get(ask.query, "equipment").unwrap_or_default();
    let run = || -> Result<(u16, Value), String> {
        let master = crate::master_http::open_master().map_err(|e| e.to_string())?;
        load_factors(&master, &env.records(), &equipment, &env.stamp())
    };
    match run() {
        Ok((status, mut body)) => {
            crate::records_read::tell_missing(&mut body, &equipment);
            Reply::json(status, &body)
        }
        Err(e) => Reply::json(500, &json!({"error": format!("換算係数を読めません: {e}")})),
    }
}

pub fn overview_get(ask: &Ask) -> Reply {
    let resolve = DbsResolve;
    let wk = work_key();
    let live = crate::plan_live::Live::new(&resolve, &wk).for_screen(ask);
    let pending = live.records_pending(); // 読む前に見る
    match overview(&live) {
        Ok((status, mut body)) => {
            body["recordsPending"] = json!(pending);
            crate::records_read::tell_missing(&mut body, "");
            Reply::json(status, &body)
        }
        Err(r) => r,
    }
}
