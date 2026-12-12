//! この端末の名乗り（PC 名・ログイン ID）を決めて覚える側（P5(ag)・§9.716）。
//!
//! `backend/access_mode.py` の `resolve_pc_name`・`pc_name_info`・`current_pc_name`・`current_login_id` と同じ手順。
//! 出どころの読み出し（ホスト名・環境変数・設定のPC名）と、中継されてきた依頼の名乗りは呼び手が渡す。
//! 決めた PC 名は `PcNames` が1つだけ持つ（起動時に決めて持ち続け、設定で名乗り直したときだけ決め直す）。
//! 判定そのもの（使える名前か・使えた最初の名前・食い違い）は `access_calc`。**まだ誰も呼ばない**。

use crate::access_calc::{first_login_id, pc_name_stale, pick_pc_name};
use crate::pyish::truthy;
use serde_json::{json, Value};
use std::sync::Mutex;

/// 出どころの並び（札と値）。
pub type Candidates = Vec<(String, Value)>;

pub struct PcNames(Mutex<Value>);

impl Default for PcNames {
    fn default() -> Self {
        Self::new()
    }
}

impl PcNames {
    pub fn new() -> Self {
        Self(Mutex::new(json!({"name": "", "source": "", "tried": []})))
    }

    /// 決めて覚える。`force` でなければ、覚えている名前があればそれを返す。
    pub fn resolve(&self, force: bool, candidates: &dyn Fn() -> Candidates) -> Value {
        let mut g = self.0.lock().expect("pc name lock");
        if !force && g.get("name").and_then(Value::as_str).is_some_and(|n| !n.is_empty()) {
            return g.clone();
        }
        *g = pick_pc_name(&candidates());
        g.clone()
    }

    /// 画面へ出す素性（名前・出どころ・試した順）。設定の名乗りが食い違っていたらその場で決め直す。
    pub fn info(&self, override_name: &dyn Fn() -> String, candidates: &dyn Fn() -> Candidates) -> Value {
        let info = self.resolve(false, candidates);
        let s = |k: &str| info.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        if pc_name_stale(&s("name"), &s("source"), &override_name()) {
            return self.resolve(true, candidates);
        }
        info
    }
}

/// 中継された依頼の名乗り（`(ログイン ID, PC 名)`）。
pub type Relayed<'a> = Option<(&'a Value, &'a Value)>;

/// この端末の PC 名。中継された依頼なら頼んだ端末の名乗りが先。
pub fn current_pc_name(relayed: Relayed, info: &dyn Fn() -> Value) -> Value {
    if let Some((_, pc)) = relayed {
        if truthy(pc) {
            return pc.clone();
        }
    }
    info().get("name").cloned().unwrap_or(Value::Null)
}

/// この端末のログイン ID。中継された依頼なら頼んだ端末の名乗りが先。
pub fn current_login_id(relayed: Relayed, values: &dyn Fn() -> Vec<Value>) -> Value {
    if let Some((login, _)) = relayed {
        if truthy(login) {
            return login.clone();
        }
    }
    json!(first_login_id(&values()))
}
