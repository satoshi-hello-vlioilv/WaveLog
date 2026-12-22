//! 予定1本の見積を、マスタ DB から引いて解く（P5(w)・§9.706）。
//!
//! `backend/schedule_calc.py` の `resolve_estimate`（`load_factor.estimate_work` を含む）の**読む側をつなぐ**。
//! 設備停止の標準所要分・設備の標準時間・係数の上書きは `schedule_repo`（読むだけ）から引き、同じ展開のあいだは
//! 設備ごとに1回しか引かない（Python の `memo`）。換算係数のモデルは呼び手が値で渡す（モデルを作る側は別の単位）。
//! **まだ誰も呼ばない**。

use crate::pyish::py_float;
use crate::schedule_estimate::Resolver;
use crate::schedule_repo as sr;
use rusqlite::Connection;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::BTreeMap;

type Overrides = BTreeMap<(String, String), f64>;

/// 1回の展開のあいだ使い回す見積の入れ物。
pub struct Kit<'c> {
    conn: &'c Connection,
    equipment: Value,
    model: Option<Value>,
    std: RefCell<Option<Option<f64>>>,
    overrides: RefCell<Option<Overrides>>,
    stops: RefCell<BTreeMap<String, Option<f64>>>,
}

impl<'c> Kit<'c> {
    pub fn new(conn: &'c Connection, equipment: &Value, model: Option<&Value>) -> Self {
        Kit {
            conn,
            equipment: equipment.clone(),
            model: model.cloned(),
            std: RefCell::new(None),
            overrides: RefCell::new(None),
            stops: RefCell::new(BTreeMap::new()),
        }
    }

    fn std(&self) -> Option<f64> {
        *self.std.borrow_mut().get_or_insert_with(|| sr::equipment_standard_minutes(self.conn, &self.equipment))
    }

    fn overrides(&self) -> Result<Overrides, String> {
        if let Some(o) = self.overrides.borrow().as_ref() {
            return Ok(o.clone());
        }
        let o = sr::resolve_overrides(self.conn, &self.equipment)?;
        *self.overrides.borrow_mut() = Some(o.clone());
        Ok(o)
    }

    /// 設備停止の標準所要分（`float()` できなければ `Err`・Python と同じ）。
    fn stop_minutes(&self, title: &str) -> Result<Option<f64>, String> {
        let v = sr::stop_reason_standard_minutes(self.conn, &self.equipment, &Value::String(title.to_string()));
        match v {
            Value::Null => Ok(None),
            Value::Number(n) => n.as_f64().map(Some).ok_or_else(|| "数が範囲外です".to_string()),
            Value::String(s) => py_float(&s).map(Some).ok_or_else(|| format!("could not convert string to float: {s:?}")),
            _ => Err("float() argument must be a string or a real number".into()),
        }
    }

    /// 作業1本の見積（明細・作業人数 → 内訳つき）。上書きは要るときだけ引く。
    pub fn work(&self, detail: &Value, crew_size: &Value) -> Result<Value, String> {
        let std = self.std();
        let needs_overrides = !(self.model.is_none()
            || (std.is_some() && self.model.as_ref().is_some_and(|m| m.get("basis").and_then(Value::as_str) != Some("equipment"))));
        let ov = if needs_overrides { self.overrides()? } else { BTreeMap::new() };
        crate::load_factor::estimate_work(self.model.as_ref(), std, &ov, detail, crew_size)
    }

    /// 予定の行（`kind`・`title`・`estimateMinutes`・`detail`）の見積。
    pub fn resolve(&self, row: &Value) -> Result<Value, String> {
        let failed: RefCell<Option<String>> = RefCell::new(None);
        let stop = |t: &str| -> Option<f64> {
            if let Some(m) = self.stops.borrow().get(t) {
                return *m;
            }
            match self.stop_minutes(t) {
                Ok(m) => {
                    self.stops.borrow_mut().insert(t.to_string(), m);
                    m
                }
                Err(e) => {
                    failed.borrow_mut().get_or_insert(e);
                    None
                }
            }
        };
        let work = |detail: &Value| -> Value {
            self.work(detail, &Value::Null).unwrap_or_else(|e| {
                failed.borrow_mut().get_or_insert(e);
                Value::Null
            })
        };
        let out = Resolver::new(&stop, &work).resolve(row);
        if let Some(e) = failed.into_inner() {
            return Err(e);
        }
        out
    }
}
