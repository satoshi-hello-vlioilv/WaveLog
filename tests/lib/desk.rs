//! 予定の計算へ聞く道具（§9.798・§9.815）: 網が作った**一時のファイル**（予定・マスタ・仕掛・設備ごとの実績）を渡して、製品の呼び口
//! （[`plan_service::expand`]・[`plan_change::decide_start`]・[`plan_change::decide_progress`]）をそのまま通す。
//!
//! Rust の網（`plan_lab.rs`）と、まだ Python の網（`desktop/core/examples/ask.rs` を通して聞く）の両方がここを使う。

use chrono::NaiveDateTime;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use wavelog_core::lot_equipment::Rows;
use wavelog_core::match_io::{Entry, Matcher, Resolve, Unresolved};
use wavelog_core::plan_change::{self, Stop};
use wavelog_core::{config_master, equipment_master, lot_identity, plan_service, schedule_plan_write, schedule_repo, sqlfn, tables};

/// 網が指定した読み先。`{"<鍵>": {"path": ファイルかフォルダ, "pattern": 型, "preferred": 表}}`
struct Sources(Value);

impl Resolve for Sources {
    fn is_pattern(&self, key: &str) -> bool {
        self.0[key]["pattern"].as_str().is_some_and(|p| !p.is_empty())
    }
    fn source(&self, key: &str, equipment: &str) -> Result<Entry, Unresolved> {
        let s = &self.0[key];
        let Some(path) = s["path"].as_str() else { return Err(Unresolved::Other(format!("読み先 {key} がありません"))) };
        let preferred = s["preferred"].clone();
        if !self.is_pattern(key) {
            return Ok(Entry { path: PathBuf::from(path), preferred });
        }
        let pattern = s["pattern"].as_str().unwrap_or("");
        let files = tables::scan_pattern_folder(Path::new(path), pattern);
        // 写しは作らない（一時の置き場をそのまま読む。写す係は別の網が見る）
        match tables::pattern_pick(key, equipment, path, pattern, &files, "", &|_, p| Ok(p.to_path_buf())) {
            Ok(cf) => Ok(Entry { path: cf.path, preferred }),
            Err(tables::ForKey::NoFile(t)) => Err(Unresolved::NoFile(t)),
            Err(tables::ForKey::Fail(f)) => Err(Unresolved::Other(f.msg)),
        }
    }
}

/// 一時のファイルだけを読む端末。`spec`: shared・master（ファイル）・now・records（測定バックアップの行）・conf・defs・
/// sources／work（突き合わせの読み先）・hits（ロット番号 → 突き合わせの答え。読み先を渡さないとき、無いロットは「仕掛にある」）。
struct Desk<'a> {
    spec: &'a Value,
    now: NaiveDateTime,
    matcher: Matcher<'a>,
}

struct NoRows;
impl Rows for NoRows {
    fn work_row(&self, _: &Value, _: &Value) -> Option<Map<String, Value>> {
        None
    }
    fn lot_row(&self, _: &Value) -> Option<Map<String, Value>> {
        None
    }
}

impl plan_service::Env for Desk<'_> {
    fn shared(&self) -> Option<Connection> {
        Connection::open(self.spec["shared"].as_str()?).ok()
    }
    fn master(&self) -> Option<Connection> {
        Connection::open(self.spec["master"].as_str()?).ok()
    }
    fn backup_rows(&self) -> Vec<Value> {
        self.spec["records"].as_array().cloned().unwrap_or_default()
    }
    fn conf(&self) -> lot_identity::Conf {
        lot_identity::parse(&self.spec["conf"])
    }
    fn finish_defs(&self) -> Vec<Value> {
        self.spec["defs"].as_array().cloned().unwrap_or_default()
    }
    fn lookup(&self, detail: &Value, row: &Value, defs: &[Value]) -> Value {
        if self.spec["sources"].is_object() {
            return self.matcher.lookup(detail, row, defs);
        }
        let hit = &self.spec["hits"][row["lotNo"].as_str().unwrap_or("")];
        if hit.is_null() {
            json!({"missing": false, "reason": ""})
        } else {
            hit.clone()
        }
    }
    fn lot_rows(&self) -> &dyn Rows {
        &NoRows
    }
    fn now(&self) -> NaiveDateTime {
        self.now
    }
    fn stamp(&self) -> String {
        "X".into()
    }
    fn mode(&self) -> String {
        "schedule".into()
    }
    fn flags(&self) -> Value {
        json!({})
    }
    fn sync_raw(&self) -> Value {
        json!("")
    }
}

fn stopped(s: Stop) -> String {
    match s {
        Stop::Item(t) | Stop::Error(t) => t,
        Stop::All(r) => String::from_utf8_lossy(&r.body).into_owned(),
    }
}

/// 製品と同じ表を持つ空のファイルを作る。
fn make(kind: &str, path: &str) -> Result<Value, String> {
    let c = Connection::open(path).map_err(|e| e.to_string())?;
    sqlfn::register(&c).map_err(|e| e.to_string())?;
    match kind {
        // 作った直後は後から足した列がまだ無い。2回目で足す
        "make_shared" => (0..2).try_for_each(|_| schedule_plan_write::ensure_table(&c).map(|_| ())).map_err(|_| "予定の表を作れません")?,
        _ => {
            equipment_master::ensure(&c).map_err(|_| "設備マスタを作れません")?;
            equipment_master::ensure(&c).map_err(|_| "設備マスタを作れません")?;
            config_master::ensure_all(&c).map_err(|_| "設定系の表を作れません")?;
        }
    }
    Ok(Value::Null)
}

/// 一時の予定のファイルを**読み取り専用で**読む（`rows`＝設備の行・`row`＝1行）。
fn plan_rows(fun: &str, a: &[Value]) -> Result<Value, String> {
    use rusqlite::OpenFlags;
    let c = Connection::open_with_flags(a[0].as_str().unwrap_or(""), OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| e.to_string())?;
    Ok(match fun {
        "row" => json!(schedule_repo::plan_row(&c, a[1].as_i64().unwrap_or(0))),
        _ => json!(schedule_repo::plan_rows(&c, &a[1], a.get(2) == Some(&json!(true)))),
    })
}

/// SQL の `?` へ渡す値。
pub fn sql_value(v: &Value) -> rusqlite::types::Value {
    use rusqlite::types::Value as S;
    match v {
        Value::Null => S::Null,
        Value::Number(n) => n.as_i64().map_or_else(|| S::Real(n.as_f64().unwrap_or(0.0)), S::Integer),
        Value::String(t) => S::Text(t.clone()),
        other => S::Text(other.to_string()),
    }
}

/// 予定の領域の1問。`make_shared`・`make_master`（空のファイルを作る）／`rows`・`row`（読むだけ）／`add`（製品の書き手で1行足す）／
/// `expand`・`start`・`progress`（展開と、開始・終了で何を書くかの決め）。
pub fn plan(fun: &str, a: &[Value]) -> Result<Value, String> {
    use wavelog_core::plan_service::Env;
    let null = Value::Null;
    if matches!(fun, "make_shared" | "make_master") {
        return make(fun, a.first().and_then(Value::as_str).unwrap_or(""));
    }
    if matches!(fun, "rows" | "row") {
        return plan_rows(fun, a);
    }
    if fun == "add" {
        let mut op = a[1].as_object().cloned().unwrap_or_default();
        op.extend([("op".into(), json!("add")), ("master".into(), json!(""))]);
        let who = schedule_plan_write::Who { uid: "tester".into(), pc: String::new() };
        let r = schedule_plan_write::write_file(Path::new(a[0].as_str().unwrap_or("")), &who, &Value::Object(op));
        return r.map(|v| v["id"].clone()).map_err(|e| format!("{e:?}"));
    }
    let (spec, x) = (a.first().unwrap_or(&null), a.get(1).unwrap_or(&null));
    let now = NaiveDateTime::parse_from_str(spec["now"].as_str().unwrap_or(""), "%Y-%m-%dT%H:%M:%S").map_err(|e| format!("now: {e}"))?;
    let (sources, work) = (Sources(spec["sources"].clone()), spec["work"].as_str().unwrap_or(""));
    let d = Desk { spec, now, matcher: Matcher::new(&sources, work) };
    let (c, mc) = (d.shared().ok_or("予定のファイルを開けません")?, d.master().ok_or("マスタを開けません")?);
    let eq = spec["equipment"].as_str().unwrap_or("");
    let body = x.as_object().cloned().unwrap_or_default();
    match fun {
        "expand" => plan_service::expand(&d, &c, &mc, &json!(eq), &d.conf(), &d.finish_defs(), None, 8.0),
        "start" => plan_change::decide_start(&d, &mc, &c, eq, &body, now).map_err(stopped),
        "progress" => plan_change::decide_progress(&d, &mc, &c, eq, &x["id"], x["action"].as_str().unwrap_or(""), now).map_err(stopped),
        _ => Err(format!("plan.{fun} がありません")),
    }
}
