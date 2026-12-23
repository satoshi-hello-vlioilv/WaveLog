//! 網（Python）が製品の Rust へ1問ずつ聞く道具（§9.798）。**配らない**（`tests/run_all.sh` が作る）。
//!
//! 標準入力の1行＝1問 `{"area", "fn", "args"}`、標準出力の1行＝1つの答え `{"ok": …}`／`{"error": …}`。
//! 純粋な計算は試験表と同じ振り分け（`tests/parity.rs` の `call`）で、予定（`plan`）は `tests/lib/desk.rs` が答える（Rust の網と共有）。
//! 領域 `records`・`update`・`shortcut`・`logfile`・`demo`・`joins`・`sql` などは、網が作った**一時のファイル**を渡して製品の呼び口を通す。

#[path = "../../../tests/lib/desk.rs"]
mod desk;
#[allow(dead_code)]
#[path = "../tests/parity.rs"]
mod parity;

use desk::sql_value;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use wavelog_core::lnk::{Links, Make};
use wavelog_core::records_read::{self, Where};
use wavelog_core::{app_icon, app_shortcut, app_update, app_update_http, demo_seed, formula, join_write, logs, paths, query_join, sqlfn};

/// 測定記録を製品と同じ読み方で（`share`・`files`・`meas`・`export`）。写しは作らない（元をそのまま読む）。
fn records(a: &[Value]) -> Value {
    let s = |k: &str| a[0][k].as_str().map(str::to_string);
    let files = a[0]["files"].as_array().map(|v| v.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
    let w = Where { share: s("share"), files, meas: s("meas").unwrap_or_default(), export: s("export"), ..Where::default() };
    json!({"paths": w.paths(), "rows": records_read::rows_of(&w, &|_, _| None)})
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
            "plan" => desk::plan(fun, &args),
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
