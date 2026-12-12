//! 予定の展開を、DB から読んだ材料で行う呼び口（P5(x)・§9.707）。
//!
//! `schedule_calc._expand_plan_with` の呼び手（`expand_plan`）が集める材料——共有の予定の行・測定バックアップの索引・
//! マスタの稼働カレンダー／勤務区分／運用モード・見積——を、`schedule_repo`（読むだけ）と `plan_estimate::Kit` から集めて
//! `schedule_expand::expand_plan` へ渡す。**書かない**（実績を予定へ残す書込は呼び手の側＝Python のまま）。
//! 完了突合の探し方（`lookup`）と換算係数のモデルは呼び手が渡す。**まだ誰も呼ばない**。

use crate::lot_identity::Conf;
use crate::plan_estimate::Kit;
use crate::schedule_actuals::build_actual_index;
use crate::schedule_expand::{expand_plan, Inputs};
use crate::schedule_plan::Lookup;
use crate::schedule_repo as sr;
use chrono::NaiveDateTime;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::cell::RefCell;

/// 読む材料の置き場と問い合わせ。
pub struct Source<'a> {
    /// 共有の予定の写し（`作業予定` の表）。
    pub shared: &'a Connection,
    /// マスタ（稼働カレンダー・勤務区分・設備・設備停止・係数の上書き）。
    pub master: &'a Connection,
    pub equipment: &'a Value,
    pub now: NaiveDateTime,
    /// 測定バックアップの行（`merge_backup_rows` の答え）。
    pub backup_rows: &'a [Value],
    pub conf: &'a Conf,
    pub lookup: Lookup<'a>,
    pub model: Option<&'a Value>,
    pub history: Option<&'a Value>,
    pub history_hours: Value,
    pub include_unplanned: bool,
    /// Python の接続は `DATETIME` 列を `datetime` へ読む（`isoformat()` は「T」区切り）。実際の DB を読む呼び手だけ真にする（試験表は字のまま）。
    pub datetime_cols: bool,
}

/// 予定を展開して答える（`_expand_plan_with` と同じ形）。見積が読めなければ Err（Python は例外）。
pub fn read_expand(s: &Source) -> Result<Value, String> {
    let mut rows = sr::plan_rows(s.shared, s.equipment, false);
    if s.datetime_cols {
        for r in rows.iter_mut() {
            for i in [15, 16] {
                r[i] = sr::datetime_text(&r[i]);
            }
        }
    }
    let index = build_actual_index(s.backup_rows);
    let blank = json!("");
    let specific_cal = sr::calendar_rows(s.master, s.equipment);
    let global_cal = sr::calendar_rows(s.master, &blank);
    let specific_shift = sr::shift_rows(s.master, s.equipment)?;
    let global_shift = sr::shift_rows(s.master, &blank)?;
    let run_mode = json!(sr::equipment_run_mode(s.master, s.equipment));
    let kit = Kit::new(s.master, s.equipment, s.model);
    let failed: RefCell<Option<String>> = RefCell::new(None);
    let estimate = |e: &Value| -> Value {
        kit.resolve(e).unwrap_or_else(|err| {
            failed.borrow_mut().get_or_insert(err);
            Value::Null
        })
    };
    let out = expand_plan(&Inputs {
        rows: &rows,
        index: &index,
        conf: s.conf,
        lookup: s.lookup,
        estimate: &estimate,
        equipment: s.equipment,
        now: s.now,
        specific_cal: &specific_cal,
        global_cal: &global_cal,
        specific_shift: &specific_shift,
        global_shift: &global_shift,
        history: s.history,
        history_hours: s.history_hours.clone(),
        include_unplanned: s.include_unplanned,
        run_mode: &run_mode,
        load_factor_model: s.model,
        at: None,
    });
    if let Some(e) = failed.into_inner() {
        return Err(e);
    }
    out
}
