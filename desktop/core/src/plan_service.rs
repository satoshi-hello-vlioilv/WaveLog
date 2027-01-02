//! 予定の応答 `GET /api/schedule/plan` を、材料をつなぐだけで答える（P5(al)・§9.721）。
//!
//! `backend/routes/schedule.py` の `plan_list` と同じ手順: 設備を読む → 共有の写しを開く（開くだけ・取り直さない）→ 改訂番号 →
//! 展開（`plan_read::read_expand`）→ 設計設備の注意（`lot_equipment::plan_warning`）→ 応答（`plan_response::payload`）。
//! **読むだけ**。実績を予定へ残す書込（`_persist_actual_sources`）はしない（その注意文は空）。
//! 外の物（写し・マスタ・測定の記録・完了突合の読み先・この端末の権限・いま）は [`Env`] が渡す。

use crate::lot_equipment::{self, Rows};
use crate::lot_identity::Conf;
use crate::plan_read::{read_expand, Source};
use crate::plan_response::{self, conf_json, history_hours_arg, Input};
use crate::record_facts::Facts;
use crate::{finish_columns, line_ops, master, query, schedule_repo as sr, Ask, Reply};
use chrono::NaiveDateTime;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::cell::Cell;
use std::sync::Arc;
use std::time::Instant;

/// 外の答え。
pub trait Env {
    /// 共有の予定の写し（読み取り専用）。写しがまだ無ければ `None`（機能が設定されていない扱い）。
    fn shared(&self) -> Option<Connection>;
    /// 写しのファイルは在るか（在るのに開けないのは「設定されていない」ではない）。
    fn shared_there(&self) -> bool {
        false
    }
    /// マスタ DB（読み取り専用）。
    fn master(&self) -> Option<Connection>;
    /// 測定バックアップの行（`records_plan::merged` の答え）。
    fn backup_rows(&self) -> Vec<Value>;
    /// 測定の記録から作る材料（実績の索引・換算係数）。本番は変わらないあいだ使い回す（[`crate::record_facts::live`]）。
    fn records(&self) -> Arc<Facts> {
        Arc::new(Facts::of(&self.backup_rows()))
    }
    /// いまの答えが、ほかの端末の記録を取り込み終える前の物か（画面は取り込み終えたら読み直す）。
    fn records_pending(&self) -> bool {
        false
    }
    /// この設備の測定の記録を読めていないときの注意（読めていれば空・§9.864）。
    fn records_note(&self, _equipment: &str) -> String {
        String::new()
    }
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
    // 在るファイルを開けないのは「機能が設定されていない」ではない（§9.907）
    let Some(shared) = env.shared() else {
        return if env.shared_there() { Err(master::busy_word("作業予定の手元の写し")) } else { Ok(None) };
    };
    let master = env.master().ok_or_else(|| master::busy_word("マスタ"))?;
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
    // 遅いときに「どこが遅いか」を画面が言う（§9.198）。突合に掛けた時間は展開の中で起きるので、分けて数える
    let t = Instant::now();
    let records = env.records();
    let model = records.model(equipment, &env.stamp()).unwrap_or(None);
    let (gathered, matching) = (ms(t), Cell::new(0.0));
    let lookup = |d: &Value, p: &Value| {
        let t = Instant::now();
        let found = env.lookup(d, p, defs);
        matching.set(matching.get() + t.elapsed().as_secs_f64() * 1000.0);
        found
    };
    let t = Instant::now();
    let mut out = read_expand(&Source {
        shared,
        master,
        equipment,
        now: env.now(),
        index: &records.index,
        conf,
        lookup: &lookup,
        model: model.as_ref(),
        history,
        history_hours: json!(history_hours),
        include_unplanned: true,
        datetime_cols: true,
    })?;
    out["timings"] = json!({"actual": round1(gathered + matching.get()), "expand": round1(ms(t) - matching.get())});
    Ok(out)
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
    let pending = env.records_pending(); // 読む前に見る（読んでいる間に終わっても、もう1度読み直すだけで済む）
    let mut result = match expand(env, &shared, &master, &eq_val, &conf, &defs, history_val.as_ref(), history_hours) {
        Ok(v) => v,
        Err(e) => return crate::error_reply(500, "plan_expand", &e),
    };
    let lot_warning = match result.get_mut("entries").and_then(Value::as_array_mut) {
        Some(entries) => lot_equipment::plan_warning(env.lot_rows(), &eq_val, entries),
        None => String::new(),
    };
    let keep_pending = crate::schedule_keep::take(&mut result).len(); // 画面はこの数を見て見回りを早める（§9.734）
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
            v["recordsPending"] = json!(pending);
            let unread = env.records_note(&equipment);
            if let Some(w) = v["warnings"].as_array_mut().filter(|_| !unread.is_empty()) {
                w.push(json!(unread));
            }
            Reply::json(200, &v)
        }
        Err(e) => crate::error_reply(500, "plan_payload", &e),
    }
}

fn ms(t: Instant) -> f64 {
    round1(t.elapsed().as_secs_f64() * 1000.0)
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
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
}
