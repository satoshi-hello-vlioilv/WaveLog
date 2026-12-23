//! 予定の応答 `GET /api/schedule/plan` を、材料をつなぐだけで答える（P5(al)・§9.721）。
//!
//! `backend/routes/schedule.py` の `plan_list` と同じ手順: 設備を読む → 共有の写しを開く（開くだけ・取り直さない）→ 改訂番号 →
//! 展開（`plan_read::read_expand`）→ 設計設備の注意（`lot_equipment::plan_warning`）→ 応答（`plan_response::payload`）。
//! **読むだけ**。実績を予定へ残す書込（`_persist_actual_sources`）はしない（その注意文は空）。
//! 外の物（写し・マスタ・測定の記録・完了突合の読み先・この端末の権限・いま）は [`Env`] が渡す。**まだ誰も呼ばない**。

use crate::lot_equipment::{self, Rows};
use crate::lot_identity::Conf;
use crate::plan_read::{read_expand, Source};
use crate::plan_response::{self, conf_json, history_hours_arg, Input};
use crate::schedule_actuals::build_actual_index;
use crate::{finish_columns, lf_model, line_ops, query, schedule_repo as sr, Ask, Reply};
use chrono::NaiveDateTime;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::time::Instant;

/// 外の答え。
pub trait Env {
    /// 共有の予定の写し（読み取り専用）。写しがまだ無ければ `None`（機能が設定されていない扱い）。
    fn shared(&self) -> Option<Connection>;
    /// マスタ DB（読み取り専用）。
    fn master(&self) -> Option<Connection>;
    /// 測定バックアップの行（`records_plan::merged` の答え）。
    fn backup_rows(&self) -> Vec<Value>;
    fn conf(&self) -> Conf;
    /// 完了突合の定義（役割が「完了突合」で左が仕掛のもの）。
    fn finish_defs(&self) -> Vec<Value>;
    /// 完了突合の問い合わせ（明細・予定の行 → 判定）。
    fn lookup(&self, detail: &Value, plan_row: &Value, defs: &[Value]) -> Value;
    /// 設計設備の確かめに使う仕掛の行の引き方。
    fn lot_rows(&self) -> &dyn Rows;
    fn now(&self) -> NaiveDateTime;
    /// 換算係数のモデルの作成時刻の字（`isoformat`）。
    fn stamp(&self) -> String;
    /// この端末のアクセスモードと権限。
    fn mode(&self) -> String;
    fn flags(&self) -> Value;
    /// 元データが変わったときの扱いの設定値（無ければ空の字）。
    fn sync_raw(&self) -> Value;
    /// 読む前に手元の写しを確かめ、古ければ共有から取り直す（§9.733）。既定は何もしない（写しを持たない試験の材料）。
    fn prepare(&self) -> crate::plan_prep::Prep {
        crate::plan_prep::Prep::Ready { stale: false }
    }
}

/// 機能が設定されていないときの答え。
fn unconfigured(equipment: &str) -> Value {
    json!({"ok": true, "configured": false, "equipment": equipment, "entries": [], "anchor": null, "warnings": []})
}

/// 読める状態の共有の写しとマスタ。`stale` は共有を取り直せず直前の写しで答えるとき。
pub struct Opened {
    pub shared: Connection,
    pub master: Connection,
    pub stale: bool,
}

/// 写しを確かめて開く（予定・俯瞰・過去履歴が同じ道を通る）。機能が設定されていなければ `None`、取り直せず写しも無ければ 503。
pub fn open(env: &dyn Env) -> Result<Option<Opened>, Reply> {
    try_open(env).map_err(|text| Reply::json(503, &json!({"error": text})))
}

/// [`open`] の、読めない理由を字で返す版。
pub fn try_open(env: &dyn Env) -> Result<Option<Opened>, String> {
    let stale = match env.prepare() {
        crate::plan_prep::Prep::Ready { stale } => stale,
        crate::plan_prep::Prep::NotConfigured => return Ok(None),
        crate::plan_prep::Prep::Unavailable(text) => return Err(text),
    };
    let (Some(shared), Some(master)) = (env.shared(), env.master()) else { return Ok(None) };
    Ok(Some(Opened { shared, master, stale }))
}

/// 予定を展開する（計画外の実績も合わせる）。画面へ答える側と、並べ替えてよい行を決める書く側（[`crate::plan_change`]）が同じ答えを使う。
#[allow(clippy::too_many_arguments)]
pub fn expand(
    env: &dyn Env,
    shared: &Connection,
    master: &Connection,
    equipment: &Value,
    conf: &Conf,
    defs: &[Value],
    history: Option<&Value>,
    history_hours: f64,
) -> Result<Value, String> {
    let rows = env.backup_rows();
    let model = lf_model::compute_model(&rows, equipment, &env.stamp()).unwrap_or(None);
    let lookup = |d: &Value, p: &Value| env.lookup(d, p, defs);
    read_expand(&Source {
        shared,
        master,
        equipment,
        now: env.now(),
        index: &build_actual_index(&rows),
        conf,
        lookup: &lookup,
        model: model.as_ref(),
        history,
        history_hours: json!(history_hours),
        include_unplanned: true,
        datetime_cols: true,
    })
}

pub fn answer(env: &dyn Env, ask: &Ask) -> Reply {
    let t_all = Instant::now();
    let equipment = crate::pyish::py_strip(&query::get(ask.query, "equipment").unwrap_or_default()).to_string();
    if equipment.is_empty() {
        return Reply::json(400, &json!({"error": "どの設備の予定か指定してください(equipment)。"}));
    }
    let history_hours = history_hours_arg(query::get(ask.query, "history_hours").as_deref());
    let history = query::get(ask.query, "history");
    let history_val = history.as_deref().map(|h| json!(h));
    let t = Instant::now();
    let Opened { shared, master, stale } = match open(env) {
        Ok(Some(o)) => o,
        Ok(None) => return Reply::json(200, &unconfigured(&equipment)),
        Err(r) => return r,
    };
    let mut timings = Map::new();
    timings.insert("snapshot".into(), json!(ms(t)));
    let revision = json!(sr::revision_of(&shared));
    let eq_val = json!(equipment);
    let (conf, defs) = (env.conf(), env.finish_defs());
    let mut result = match expand(env, &shared, &master, &eq_val, &conf, &defs, history_val.as_ref(), history_hours) {
        Ok(v) => v,
        Err(e) => return crate::error_reply(500, "plan_expand", &e),
    };
    let lot_warning = match result.get_mut("entries").and_then(Value::as_array_mut) {
        Some(entries) => lot_equipment::plan_warning(env.lot_rows(), &eq_val, entries),
        None => String::new(),
    };
    let keep_pending = take_keep_pending(&mut result);
    let finish_columns = finish_columns::finish_column_names(&defs);
    let times_ok = line_ops::line_ops_decide(&env.mode(), &env.flags(), &eq_val);
    let payload = plan_response::payload(&Input {
        equipment: &equipment,
        result: &result,
        history: history.as_deref(),
        history_hours,
        revision: &revision,
        stale,
        persist_note: &Value::Null,
        lot_warning: &json!(lot_warning),
        finish_columns: &finish_columns,
        lot_conf: &conf_json(&conf),
        sync_raw: &env.sync_raw(),
        times_ok,
        timings: &timings,
        total_ms: t_all.elapsed().as_secs_f64() * 1000.0,
    });
    match payload {
        Ok(mut v) => {
            v["keepPending"] = json!(keep_pending);
            Reply::json(200, &v)
        }
        Err(e) => crate::error_reply(500, "plan_payload", &e),
    }
}

/// まだ予定へ残していない実績・設備停止の時刻の数（§9.734）。残す書き手は Python の見回り1箇所で、
/// 応答は「ある」と言うだけ（画面が見回りを起こす）。残す材料の控え（`stopTimesToSave`／`startFlagToSave`）は
/// 応答へ出さない（Python の`pending_stops()`と同じ）。
fn take_keep_pending(result: &mut Value) -> usize {
    let Some(entries) = result.get_mut("entries").and_then(Value::as_array_mut) else {
        return 0;
    };
    let mut n = 0;
    for e in entries.iter_mut() {
        let Some(o) = e.as_object_mut() else { continue };
        let flag = o.remove("startFlagToSave").is_some_and(|v| truthy_val(&v));
        let times = o.remove("stopTimesToSave").is_some_and(|v| truthy_val(&v));
        let has_id = !matches!(o.get("id"), None | Some(Value::Null));
        if !has_id {
            continue;
        }
        let unsaved =
            !matches!(o.get("actualSource"), None | Some(Value::Null)) && !matches!(o.get("actualSourceSaved"), Some(Value::Bool(true)));
        n += usize::from(unsaved) + usize::from(flag) + usize::from(times);
    }
    n
}

fn truthy_val(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn ms(t: Instant) -> f64 {
    (t.elapsed().as_secs_f64() * 10_000.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Nothing;
    /// 空のマスタと空の写しを持つ端末。
    struct Empty;
    struct NoRows;
    impl Rows for NoRows {
        fn work_row(&self, _: &Value, _: &Value) -> Option<Map<String, Value>> {
            None
        }
        fn lot_row(&self, _: &Value) -> Option<Map<String, Value>> {
            None
        }
    }
    impl Env for Nothing {
        fn shared(&self) -> Option<Connection> {
            None
        }
        fn master(&self) -> Option<Connection> {
            None
        }
        fn backup_rows(&self) -> Vec<Value> {
            vec![]
        }
        fn conf(&self) -> Conf {
            crate::lot_identity::parse(&json!(""))
        }
        fn finish_defs(&self) -> Vec<Value> {
            vec![]
        }
        fn lookup(&self, _: &Value, _: &Value, _: &[Value]) -> Value {
            Value::Null
        }
        fn lot_rows(&self) -> &dyn Rows {
            &NoRows
        }
        fn now(&self) -> NaiveDateTime {
            chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap().and_hms_opt(0, 0, 0).unwrap()
        }
        fn stamp(&self) -> String {
            String::new()
        }
        fn mode(&self) -> String {
            "edit".into()
        }
        fn flags(&self) -> Value {
            json!({})
        }
        fn sync_raw(&self) -> Value {
            json!("")
        }
    }

    impl Env for Empty {
        fn shared(&self) -> Option<Connection> {
            Connection::open_in_memory().ok()
        }
        fn master(&self) -> Option<Connection> {
            Connection::open_in_memory().ok()
        }
        fn backup_rows(&self) -> Vec<Value> {
            Nothing.backup_rows()
        }
        fn conf(&self) -> Conf {
            Nothing.conf()
        }
        fn finish_defs(&self) -> Vec<Value> {
            vec![]
        }
        fn lookup(&self, _: &Value, _: &Value, _: &[Value]) -> Value {
            Value::Null
        }
        fn lot_rows(&self) -> &dyn Rows {
            &NoRows
        }
        fn now(&self) -> NaiveDateTime {
            Nothing.now()
        }
        fn stamp(&self) -> String {
            String::new()
        }
        fn mode(&self) -> String {
            "schedule".into()
        }
        fn flags(&self) -> Value {
            json!({})
        }
        fn sync_raw(&self) -> Value {
            json!("confirm")
        }
    }

    fn ask(q: &str) -> Ask<'_> {
        Ask { method: "GET", path: "/api/schedule/plan", query: q, headers: vec![], body: b"" }
    }

    #[test]
    fn answers_before_reading_anything() {
        let r = answer(&Nothing, &ask(""));
        assert_eq!(r.status, 400, "設備が無ければ断る");
        let r = answer(&Nothing, &ask("equipment=+"));
        assert_eq!(r.status, 400, "空白だけも無いのと同じ");
        let r = answer(&Nothing, &ask("equipment=%E8%A8%AD%E5%82%99A"));
        let v: Value = serde_json::from_slice(&r.body).unwrap();
        assert_eq!((r.status, v["configured"].clone(), v["equipment"].clone()), (200, json!(false), json!("設備A")));
    }

    #[test]
    fn answers_from_empty_files() {
        let r = answer(&Empty, &ask("equipment=A&history=today"));
        let v: Value = serde_json::from_slice(&r.body).unwrap();
        assert_eq!(r.status, 200, "{v}");
        assert_eq!(
            (v["configured"].clone(), v["revision"].clone(), v["canEnterTimes"].clone(), v["sourceSyncMode"].clone()),
            (json!(true), json!(0), json!(true), json!("confirm"))
        );
        assert_eq!(v["entries"], json!([]));
    }

    #[test]
    fn keep_pending_counts_unsaved_and_strips_notes() {
        let mut r = json!({"entries": [
            {"id": 1, "actualSource": {"a": 1}, "actualSourceSaved": false},
            {"id": 2, "actualSource": {"a": 1}, "actualSourceSaved": true},
            {"id": 3, "actualSource": null},
            {"id": 4, "stopTimesToSave": {"x": 1}, "startFlagToSave": {"y": 1}},
            {"id": null, "actualSource": {"a": 1}, "stopTimesToSave": {"x": 1}},
            {"id": 5, "stopTimesToSave": {}}
        ]});
        assert_eq!(take_keep_pending(&mut r), 3);
        for e in r["entries"].as_array().unwrap() {
            assert!(e.get("stopTimesToSave").is_none() && e.get("startFlagToSave").is_none());
        }
        assert_eq!(take_keep_pending(&mut json!({})), 0);
    }
}
