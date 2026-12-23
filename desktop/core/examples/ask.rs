//! 網（Python）が製品の Rust へ1問ずつ聞く道具（§9.798）。**配らない**（`tests/run_all.sh` が作る）。
//!
//! 標準入力の1行＝1問 `{"area", "fn", "args"}`、標準出力の1行＝1つの答え `{"ok": …}`／`{"error": …}`。
//! 純粋な計算は試験表と同じ振り分け（`tests/parity.rs` の `call`）で答える。領域 `plan`・`records` だけは、網が作った**一時のファイル**
//! （予定・マスタ・仕掛・設備ごとの実績・測定記録）を渡して、製品の呼び口（[`plan_service::expand`]・[`plan_change::decide_start`]・
//! [`plan_change::decide_progress`]）をそのまま通す。

#[allow(dead_code)]
#[path = "../tests/parity.rs"]
mod parity;

use chrono::NaiveDateTime;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use wavelog_core::lot_equipment::Rows;
use wavelog_core::match_io::{Entry, Matcher, Resolve, Unresolved};
use wavelog_core::plan_change::{self, Stop};
use wavelog_core::records_read::{self, Where};
use wavelog_core::{
    config_master, equipment_master, formula, lot_identity, plan_service, schedule_plan_write, schedule_repo, sqlfn, tables,
};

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

/// 測定記録を製品と同じ読み方で（`share`・`files`・`meas`・`export`）。写しは作らない（元をそのまま読む）。
fn records(a: &[Value]) -> Value {
    let s = |k: &str| a[0][k].as_str().map(str::to_string);
    let files = a[0]["files"].as_array().map(|v| v.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
    let w = Where { share: s("share"), files, meas: s("meas").unwrap_or_default(), export: s("export"), ..Where::default() };
    json!({"paths": w.paths(), "rows": records_read::rows_of(&w, &|_, _| None)})
}

fn sql_value(v: &Value) -> rusqlite::types::Value {
    use rusqlite::types::Value as S;
    match v {
        Value::Null => S::Null,
        Value::Number(n) => n.as_i64().map_or_else(|| S::Real(n.as_f64().unwrap_or(0.0)), S::Integer),
        Value::String(t) => S::Text(t.clone()),
        other => S::Text(other.to_string()),
    }
}

/// 一時のファイルで SQL を流して1列目を返す（一覧の絞り込みと同じ関数＝`NumOf` ほかを登録する）。引数は 道・SQL・値の並び。
fn first_column(a: &[Value]) -> Result<Value, String> {
    let run = || -> rusqlite::Result<Vec<Value>> {
        let c = Connection::open(a[0].as_str().unwrap_or(""))?;
        sqlfn::register(&c)?;
        let vals = a[2].as_array().cloned().unwrap_or_default();
        let mut st = c.prepare(a[1].as_str().unwrap_or(""))?;
        let rows = st.query_map(rusqlite::params_from_iter(vals.iter().map(sql_value)), |r| r.get_ref(0).map(sqlfn::json_of))?;
        rows.collect()
    };
    run().map(Value::Array).map_err(|e| e.to_string())
}

fn plan(fun: &str, a: &[Value]) -> Result<Value, String> {
    use wavelog_core::plan_service::Env;
    let null = Value::Null;
    if matches!(fun, "make_shared" | "make_master") {
        return make(fun, a.first().and_then(Value::as_str).unwrap_or(""));
    }
    if matches!(fun, "rows" | "row") {
        return plan_rows(fun, a);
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

fn main() {
    let mut out = std::io::stdout();
    for line in std::io::stdin().lock().lines() {
        let q: Value = serde_json::from_str(&line.expect("読める行")).expect("JSON");
        let (area, fun) = (q["area"].as_str().unwrap_or(""), q["fn"].as_str().unwrap_or(""));
        let args = q["args"].as_array().cloned().unwrap_or_default();
        let r = match area {
            "plan" => plan(fun, &args),
            "records" => Ok(records(&args)),
            "sql" => first_column(&args),
            "formula" if fun == "names" => Ok(json!(formula::FUNCS.to_vec())),
            _ => parity::call(area, fun, &args),
        };
        let v = r.map_or_else(|e| json!({"error": e}), |v| json!({"ok": v}));
        writeln!(out, "{v}").and_then(|_| out.flush()).expect("書ける");
    }
}
