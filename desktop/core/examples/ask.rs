//! 網（Python）が製品の Rust へ1問ずつ聞く道具（§9.798）。**配らない**（`tests/run_all.sh` が作る）。
//!
//! 標準入力の1行＝1問 `{"area", "fn", "args"}`、標準出力の1行＝1つの答え `{"ok": …}`／`{"error": …}`。
//! 純粋な計算は試験表と同じ振り分け（`tests/parity.rs` の `call`）で答える。領域 `plan`・`records`・`update`・`shortcut`・`logfile`・`demo`・`joins`・`sql` だけは、網が作った**一時のファイル**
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
use wavelog_core::lnk::{Links, Make};
use wavelog_core::lot_equipment::Rows;
use wavelog_core::match_io::{Entry, Matcher, Resolve, Unresolved};
use wavelog_core::plan_change::{self, Stop};
use wavelog_core::records_read::{self, Where};
use wavelog_core::{
    app_icon, app_shortcut, app_update, app_update_http, config_master, demo_seed, equipment_master, formula, join_write, logs,
    lot_identity, paths, plan_service, query_join, schedule_plan_write, schedule_repo, sqlfn, tables,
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

/// アプリの更新（§9.800）。置き場は網が作った一時のフォルダ。ZIP はファイルの道で渡す。
fn update(fun: &str, a: &[Value]) -> Result<Value, String> {
    let s = |i: usize| a.get(i).and_then(Value::as_str).unwrap_or("");
    let p = |i: usize| Path::new(s(i));
    let none = Map::new();
    let map = |i: usize| a.get(i).and_then(Value::as_object).unwrap_or(&none);
    Ok(match fun {
        "publish" => {
            let data = std::fs::read(s(0)).map_err(|e| format!("{}: {e}", s(0)))?;
            let mut ticks = Vec::new();
            let out = app_update::publish_zip(&data, s(1), s(2), p(3), &mut |v| ticks.push(v));
            json!({"out": out, "ticks": ticks})
        }
        "versions" => json!(app_update::versions(p(0))),
        "release" => json!(app_update::release(p(0))),
        "recommendations" => json!(app_update::recommendations(p(0))),
        // 渡す設定は、アプリの場所（3つ目）の config で効いている値
        "set_release" => app_update::set_release(s(0), s(1), &app_update_http::seed_values(p(2)), p(3)),
        "set_recommend" => app_update::set_recommend(s(0), a[1] == json!(true), s(2), s(3), p(4)),
        "delete" => app_update::delete_version(s(0), p(1)),
        "sweep" => json!(app_update::sweep_partial(p(0), app_update::STALE)),
        "entry_info" => app_update::entry_info(p(0)),
        "notice_of" => json!(app_update::notice_of(a[0].as_object().map(|_| &a[0]), map(1), s(2), a[3] == json!(true))),
        "reachable" => json!(app_update_http::reachable(p(0), std::time::Duration::from_secs(1)).err()),
        "dir_choice" => {
            let (dir, from) = app_update_http::dir_choice(p(0), s(1));
            json!([dir.to_string_lossy(), from])
        }
        "remember" => json!(app_update_http::remember(p(0), s(1))),
        "payload_name" => json!(app_update::payload_name(s(0))),
        "words" => json!({"payload": app_update::PAYLOAD, "defaultDir": app_update::DEFAULT_DIR, "noteMax": app_update::NOTE_MAX}),
        _ => return Err(format!("update.{fun} がありません")),
    })
}

/// `.lnk` の代わり: 行き先と引数を JSON で書いた字のファイル（本物は Windows の部品でしか作れない・§9.801）。
/// `refuse` を渡すと、作るのをその理由で断る。
struct TextLinks(String);

impl Links for TextLinks {
    fn make(&self, m: &Make) -> Result<(), String> {
        if !self.0.is_empty() {
            return Err(self.0.clone());
        }
        let v = json!({"target": m.target, "args": m.args, "workdir": m.workdir, "icon": m.icon, "iconIndex": m.icon_index});
        std::fs::write(m.path, v.to_string()).map_err(|e| e.to_string())
    }
    fn read(&self, path: &str) -> Result<String, String> {
        let Ok(b) = std::fs::read(path) else { return Ok(String::new()) };
        let v: Value = serde_json::from_slice(&b).map_err(|e| e.to_string())?;
        Ok(v["target"].as_str().unwrap_or("").into())
    }
}

/// 起動アイコン（§9.801）。1つ目が場面 `{root, entry, desktop, public, runtime:[…], asks, why, before:{…}, refuse}`。
fn shortcut(fun: &str, a: &[Value]) -> Result<Value, String> {
    let s = |i: usize| a.get(i).and_then(Value::as_str).unwrap_or("");
    match fun {
        "safe_name" => return Ok(json!(app_shortcut::safe_name(s(0)))),
        "rename_from" => return Ok(json!(app_shortcut::rename_from(s(0), s(1)))),
        "same_path" => return Ok(json!(app_shortcut::same_path(s(0), s(1)))),
        "default_icon" => return Ok(json!(app_shortcut::default_icon(Path::new(s(0))).map(|p| p.to_string_lossy().into_owned()))),
        "render" => return Ok(json!(app_icon::render(a[0].as_u64().unwrap_or(48) as usize))),
        _ => {}
    }
    let x = a.first().ok_or("場面がありません")?;
    let p = |k: &str| PathBuf::from(x[k].as_str().unwrap_or(""));
    let before = |k: &str| x["before"][k].as_str().unwrap_or("").to_string();
    let links = TextLinks(x["refuse"].as_str().unwrap_or("").into());
    let d = app_shortcut::Desk {
        root: p("root"),
        entry: p("entry"),
        desktop: p("desktop"),
        public: p("public"),
        runtime: x["runtime"].as_array().into_iter().flatten().filter_map(Value::as_str).map(PathBuf::from).collect(),
        asks: x["asks"] == json!(true),
        why: x["why"].as_str().unwrap_or("").into(),
        before: &before,
        links: &links,
    };
    Ok(match fun {
        "status" => d.status(s(1)),
        "create" => d.create(s(1), s(2), "tester", a.get(3) == Some(&json!(true))),
        "migrate" => json!(d.migrate()),
        "decline" => json!(d.decline()),
        _ => return Err(format!("shortcut.{fun} がありません")),
    })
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

/// デモモード（§9.803）。1つ目はデモの置き場。印（`flag`）だけは`LOCALAPPDATA`の下を見る。
fn demo(fun: &str, a: &[Value]) -> Result<Value, String> {
    let file = |v: &Value| v.as_str().map(PathBuf::from);
    let place = || demo_seed::Place::at(a.first().and_then(file).unwrap_or_default());
    match fun {
        "flag" => {
            if let Some(on) = a.first().and_then(Value::as_bool) {
                paths::set_demo(on).map_err(|e| e.to_string())?;
            }
            Ok(json!({"active": paths::demo_active(), "pending": paths::demo_pending(), "root": paths::demo_root()}))
        }
        "kind" => Ok(json!(place().kind())),
        "lots" => Ok(json!(demo_seed::lots())),
        "build" => place().build(a[1] == json!(true)).map(|b| json!(b)),
        "import" => {
            let one = |s: &Value| demo_seed::Real {
                key: s["key"].as_str().unwrap_or("").into(),
                label: s["label"].as_str().unwrap_or("").into(),
                folder: s["folder"] == json!(true),
                files: s["files"].as_array().into_iter().flatten().map(|f| (f[0].as_str().unwrap_or("").into(), file(&f[1]))).collect(),
            };
            let sources: Vec<demo_seed::Real> = a[2].as_array().into_iter().flatten().map(one).collect();
            place().import(&file(&a[1]).ok_or("マスタがありません")?, &sources, file(&a[3]).as_deref())
        }
        _ => Err(format!("demo.{fun} がありません")),
    }
}

/// クエリ結合マスタの書き手（`save(ファイル, 中身, ID か null)`・`delete`・`list`・`migrate`・§9.804）。
/// 起動の種まき（マスタのファイル・`config/local.json` の中身・デモか）。
fn startup_seed(a: &[Value]) -> Result<Value, String> {
    let c = Connection::open(a[0].as_str().unwrap_or("")).map_err(|e| e.to_string())?;
    sqlfn::register(&c).map_err(|e| e.to_string())?;
    let d =
        wavelog_core::startup::seed(&c, &a[1].as_object().cloned().unwrap_or_default(), a[2] == json!(true)).map_err(|e| e.to_string())?;
    Ok(json!({"sources": d.sources, "legacy": d.legacy, "folder": d.folder, "roles": d.roles}))
}

fn joins(fun: &str, a: &[Value]) -> Result<Value, String> {
    let c = Connection::open(a[0].as_str().unwrap_or("")).map_err(|e| e.to_string())?;
    c.busy_timeout(std::time::Duration::from_secs(10)).map_err(|e| e.to_string())?;
    sqlfn::register(&c).map_err(|e| e.to_string())?;
    let text = |e: wavelog_core::table_def::Fail| e.to_string();
    match fun {
        // 画面の口と同じく1つの取引で書く（起動中のアプリが裏で同じ表を用意していても、確かめてから作るまでに割り込まれない）
        "save" => {
            let x = a[1].as_object().cloned().unwrap_or_default();
            wavelog_core::master_http::tx(&c, || join_write::save(&c, &x, "tests", a[2].as_i64())).map(|id| json!(id)).map_err(text)
        }
        "delete" => join_write::delete(&c, a[1].as_i64().unwrap_or(0)).map(|n| json!(n)).map_err(text),
        "list" => query_join::query_joins(&c, true).map(Value::Array),
        "migrate" => join_write::migrate(&c).map(|m| json!([m.finish, m.boxed])).map_err(text),
        _ => Err(format!("joins.{fun} がありません")),
    }
}

/// 測定画面を開くときの選択肢の一式（`measure(マスタ, 設備名)` → `{created, migrated, choices}`・§9.809）。
fn choices(a: &[Value]) -> Result<Value, String> {
    let path = Path::new(a[0].as_str().unwrap_or(""));
    let m = wavelog_core::operation_choice::measure(path, a[1].as_str().unwrap_or("")).map_err(|e| e.to_string())?;
    Ok(json!({"created": m.created, "migrated": m.migrated, "choices": m.choices}))
}

/// ログを消す・区切る（`change(置き場, 道の終わりの字, 本文)` → `[状態, 答え]`・§9.802）。
fn logfile(a: &[Value]) -> Value {
    let x = a[2].as_object().cloned().unwrap_or_default();
    let r = logs::change_in(Path::new(a[0].as_str().unwrap_or("")), a[1].as_str().unwrap_or(""), &x, chrono::Local::now());
    json!([r.status, serde_json::from_slice::<Value>(&r.body).unwrap_or(Value::Null)])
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
            "update" => update(fun, &args),
            "shortcut" => shortcut(fun, &args),
            "logfile" => Ok(logfile(&args)),
            "demo" => demo(fun, &args),
            "joins" => joins(fun, &args),
            "choices" => choices(&args),
            "startup" => startup_seed(&args),
            "formula" if fun == "names" => Ok(json!(formula::FUNCS.to_vec())),
            _ => parity::call(area, fun, &args),
        };
        let v = r.map_or_else(|e| json!({"error": e}), |v| json!({"ok": v}));
        writeln!(out, "{v}").and_then(|_| out.flush()).expect("書ける");
    }
}
