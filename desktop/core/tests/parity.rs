//! 試験表（`tests/fixtures/parity/*.json`・§9.634）の問いに、Rust が前の Python と同じ答えを返すか。
//!
//! 表は、Python の側を消す前の答えで凍結してある（どの関数の答えかは `tests/fixtures/parity/README.md`）。**作り直さない**——
//! 答えを変えると決めたときは、その行を手で直して理由を決定記録に書く。1つでも違えば、どの領域のどの問いで何が違ったかを
//! 全部並べて落ちる（最初の1件で止めない）。網 `test_parity`（`tests/test_parity.rs`）も同じ物を通す。

use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use wavelog_core::formula::{self as fx, V};
use wavelog_core::pyish::Date;
use wavelog_core::{
    boot_report, datasource, datetext, filter_sql, flags, logs, master, mirror, mirror_copy, num_expr, paths, rule_cells, safe_regex,
    sort_order, textnorm,
};

/// 試験表の置き場。`desktop/core` の試験からも、`tests/` の網からも同じ物を指す。
pub fn dir() -> PathBuf {
    let up = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors();
    up.map(|a| a.join("tests/fixtures/parity")).find(|d| d.is_dir()).expect("試験表の置き場")
}

/// 有限でない数は Python の表と同じく `{"$float": "inf"}` の形で比べる。
fn float(f: f64) -> Value {
    if f.is_nan() {
        json!({"$float": "nan"})
    } else if f.is_infinite() {
        json!({"$float": if f > 0.0 { "inf" } else { "-inf" }})
    } else {
        json!(f)
    }
}

/// 試験の列の見分け（表を作ったときと同じ）。
fn field_ok(f: &str) -> bool {
    ["板厚", "材質", "幅"].contains(&f) || rule_cells::prefixed_field(&json!(f), "source.")
}

pub fn call(area: &str, fun: &str, a: &[Value]) -> Result<Value, String> {
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    Ok(match (area, fun) {
        ("textnorm", "normalize_equipment_name") => json!(textnorm::normalize_equipment_name(&arg(0))),
        ("textnorm", "search_fold") => json!(textnorm::search_fold(&arg(0))),
        ("flags", "flag_of") => json!(flags::flag_of(&arg(0), flags::OFF_WORDS)),
        ("flags", "text_or") => flags::text_or(arg(0).as_object().ok_or("辞書でない")?, arg(1).as_str().unwrap_or("")),
        ("datetext", "sort_key") => match datetext::sort_key(&arg(0)) {
            datetext::SortKey::Empty => Value::Null,
            datetext::SortKey::Num(f) => float(f),
            datetext::SortKey::Same(v) => v,
            datetext::SortKey::Text(s) => json!(s),
        },
        ("datetext", "to_date") => json!(datetext::to_date(&arg(0))),
        ("datetext", "to_minutes") => json!(datetext::to_minutes(&arg(0)).map(|(h, m, s)| vec![h, m, s])),
        ("datetext", "to_datetime") => json!(datetext::to_datetime(&arg(0), &arg(1))),
        ("safe_regex", "risk") => json!(safe_regex::risk(arg(0).as_str().unwrap_or(""))),
        ("num_expr", "compile_expr") => {
            let (f, msg, text) = num_expr::compile_expr(&arg(0));
            let outs = f.map(|f| {
                arg(1)
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .map(|x| f.apply(x.as_f64().unwrap_or(f64::NAN)).map_or(Value::Null, float))
                    .collect::<Vec<_>>()
            });
            json!([outs, msg, text])
        }
        ("rule_cells", "prefixed_field") => json!(rule_cells::prefixed_field(&arg(0), arg(1).as_str().unwrap_or(""))),
        ("rule_cells", "normalize_conditions") => json!(rule_cells::normalize_conditions(&arg(0), &field_ok)),
        ("rule_cells", "normalize_cols") => json!(rule_cells::normalize_cols(&arg(0), &field_ok)),
        ("rule_cells", "table_cols") => json!(rule_cells::table_cols(&arg(0), &arg(1), &field_ok)),
        ("sort_order", _) => sort_call(fun, a)?,
        ("filter_sql", _) => filter_call(fun, a)?,
        ("formula", _) => formula_call(fun, a)?,
        ("paths", _) => paths_call(fun, a)?,
        ("logs" | "logs_routes" | "logs_report", _) => logs_call(fun, a)?,
        ("mirror", _) => mirror_call(fun, a)?,
        ("datasource", _) => datasource_call(fun, a)?,
        ("tables", _) => tables_call(fun, a)?,
        ("tablesort", _) => tablesort_call(fun, a),
        ("lot_identity" | "lot_key", _) => lot_identity_call(fun, a),
        ("query_join", _) => query_join_call(fun, a),
        ("tableget", _) => tableget_call(&a[0], &a[1]),
        ("xlsxexport", _) => xlsxexport_call(&a[0]),
        ("mirror_targets", "targets") => targets_call(&a[0]),
        ("bladeset_read", "queries") => bladeset_read_call(&a[0], &a[1]),
        ("list_read", "scene") => list_read_scene(a),
        ("stop_read", "scene") => stop_read_scene(a),
        ("master_read", "scene") => master_read_scene(a),
        ("schedule_read", _) => schedule_read_call(fun, a),
        ("access_master", _) => access_master_call(fun, a),
        ("join_write", _) => join_write_call(fun, a),
        ("path_config_write", _) => path_config_write_steps(a),
        ("source_capability", _) => source_capability_call(fun, a),
        ("cleanup", _) => cleanup_call(fun, a),
        ("records_read", _) => records_read_call(a),
        ("date_shift", _) => date_shift_call(a),
        ("actuals", _) => actuals_call(fun, a),
        ("dash_panel", "clean_panel") => {
            match wavelog_core::dash_layout::clean_panel(&arg(0), arg(1).as_u64().unwrap_or(0) as usize, arg(2).as_i64().unwrap_or(8)) {
                Ok(v) => json!(["ok", v]),
                Err(e) => json!(["err", e]),
            }
        }
        ("dash_store", "scene") => dash_store_scene(a),
        ("dash_pivot", _) => dash_pivot_call(fun, a),
        ("dash_answer", _) => dash_answer_scene(a),
        ("presence_admin", "role_capabilities" | "registered_role") => roles_call(fun, a),
        ("presence_admin", _) => presence_admin_call(fun, a),
        ("source_read", _) => source_read_call(fun, a),
        ("join_master", _) => join_master_call(fun, a),
        ("operation_read", _) => operation_read_call(fun, a),
        ("presence", _) => presence_call(fun, a),
        ("presence_files", _) => presence_files_call(a),
        ("presence_write", _) => presence_write_call(&a[0]),
        ("roles", _) => roles_call(fun, a),
        ("access_guard", _) => access_guard_call(fun, a),
        ("edit_levels" | "role_checks", _) => edit_levels_call(fun, a),
        ("load_factor", _) => load_factor_call(fun, a),
        ("schedule_calendar", _) => schedule_calendar_call(fun, a),
        ("schedule_lookback", _) => schedule_lookback_call(fun, a),
        ("schedule_plan", _) => schedule_plan_call(fun, a),
        ("schedule_expand", _) => schedule_expand_call(fun, a),
        ("schedule_estimate", _) => schedule_estimate_call(fun, a),
        ("plan_estimate", _) => plan_estimate_call(fun, a),
        ("plan_read", _) => plan_read_call(fun, a),
        ("lf_model", _) => lf_model_call(fun, a),
        ("schedule_repo" | "schedule_revision", _) => schedule_repo_call(fun, a),
        ("schedule_lookup", "lookup") => lookup_call(a),
        ("schedule_source", _) => source_call(fun, a),
        ("match_io", _) => match_io_call(a),
        ("pattern_pick", _) => pattern_pick_call(a),
        ("lot_equipment", _) => lot_equipment_call(fun, a),
        ("plan_response", _) => plan_response_call(fun, a),
        ("line_ops", _) => line_ops_call(fun, a),
        ("access_state", _) => access_state_call(fun, a),
        ("records_place", "dir_name") => json!(wavelog_core::records_place::dir_name(&arg(0))),
        ("access_repo", _) => access_repo_call(fun, a),
        ("measure_context", _) => measure_context_call(fun, a),
        ("rne_extract", _) => rne_extract_call(fun, a),
        ("identity", _) => identity_call(fun, a),
        ("records_plan", _) => records_plan_call(fun, a),
        ("finish_columns", _) => finish_call(fun, a),
        ("schedule_snapshot", _) => snapshot_call(fun, a),
        ("schedule_placer", _) => schedule_placer_call(fun, a),
        ("schedule_actuals", _) => schedule_actuals_call(fun, a),
        ("schedule_state", _) => schedule_state_call(fun, a),
        ("schedule_unplanned", _) => schedule_unplanned_call(fun, a),
        ("schedule_settle", _) => schedule_settle_call(fun, a),
        ("schedule_strict", _) => schedule_strict_call(fun, a),
        ("schedule_view", _) => schedule_view_call(fun, a),
        ("storage_calc", _) => storage_calc_call(fun, a),
        ("table_def", _) => table_def_call(a),
        ("master_guard", _) => master_guard_call(a),
        ("master_lock", _) => master_lock_call(fun, a),
        ("master_sync", _) => master_sync_call(fun, a),
        ("master_cycle", _) => master_cycle_call(&a[1]),
        ("mirror_state", "scene") => scene(&arg(0)),
        ("terminal_write", "scene") => terminal_scene(&arg(0)),
        ("tabledata", "scenario") => tabledata_scenario(&a[0]),
        ("master", "path_config") => master_path_config(&arg(0)),
        ("master", "share_wanted") => {
            let local = match arg(0) {
                Value::Null => Value::Null,
                m => json!(serde_json::to_string(&json!({"master_share_mode": m}))
                    .unwrap()
                    .bytes()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()),
            };
            in_root(&local, &Value::Null, &[], |r| json!(master::mirror_wanted(r, std::path::Path::new(arg(1).as_str().unwrap_or("")))))
        }
        ("mirror_copy", "scenario") => scenario(&arg(0), &arg(1)),
        _ => return Err(format!("Rust に {area}.{fun} がありません")),
    })
}

/// 置き場の問いの環境変数（表を作ったときと同じ）。
fn penv(k: &str) -> Option<String> {
    match k {
        "WLP_A" => Some("値A".into()),
        "WLP_B" => Some("b b".into()),
        "WLP_C" => Some("$WLP_A".into()),
        "HOME" => Some("/home/wlp/".into()),
        _ => None,
    }
}

/// 一時の置き場を「アプリの根」にして答える（Python の `_in_root` と同じ）。答えの中の根は `<ROOT>`。
fn in_root(local: &Value, seed: &Value, files: &[String], f: impl Fn(&std::path::Path) -> Value) -> Value {
    let hex = |v: &Value| -> Option<Vec<u8>> {
        v.as_str().map(|h| (0..h.len() / 2).map(|i| u8::from_str_radix(&h[2 * i..2 * i + 2], 16).unwrap()).collect())
    };
    let d = temp_dir("root");
    std::fs::create_dir_all(d.join("config")).unwrap();
    let root = d.canonicalize().unwrap();
    for (name, v) in [("local.json", local), ("install.json", seed)] {
        if let Some(b) = hex(v) {
            std::fs::write(root.join("config").join(name), b).unwrap();
        }
    }
    for rel in files {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"").unwrap();
    }
    let out = f(&root);
    std::fs::remove_dir_all(&d).ok();
    unroot(&out, &root.to_string_lossy())
}

fn unroot(v: &Value, root: &str) -> Value {
    match v {
        Value::String(s) => json!(s.replace(root, "<ROOT>")),
        Value::Array(a) => Value::Array(a.iter().map(|x| unroot(x, root)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), unroot(x, root))).collect()),
        other => other.clone(),
    }
}

fn paths_call(fun: &str, a: &[Value]) -> Result<Value, String> {
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let files = || strs(&arg(2));
    Ok(match fun {
        "expand_path" => json!(paths::expand_path(arg(0).as_str().unwrap_or(""), &penv)),
        "load_local_config" => in_root(&arg(0), &arg(1), &[], |r| {
            let c = paths::load_local_config(r);
            json!([c.values, c.error.is_some()])
        }),
        "setting" => in_root(&arg(0), &arg(1), &[], |r| {
            let (v, s) = paths::setting(r, arg(2).as_str().unwrap_or(""));
            json!([v, s.word()])
        }),
        "configured_path" => in_root(&arg(0), &Value::Null, &[], |r| {
            json!(paths::configured_path(r, arg(1).as_str().unwrap_or(""), &penv).map(|p| p.to_string_lossy().into_owned()))
        }),
        "master_db_file" => in_root(&arg(0), &arg(1), &files(), |r| {
            json!([paths::master_db_file(r, &penv).to_string_lossy(), paths::db_dir(r, &penv).to_string_lossy()])
        }),
        "work_dir" => {
            // 作り直せるファイルの置き場: この PC の領域は `/lr` に決め打ち（問いと同じ）。判定は Linux の `is_network_path`
            in_root(&json_hex(&arg(0)), &Value::Null, &[], |r| {
                let lr = std::path::Path::new("/lr");
                let (p, why) = paths::decide_work_dir(r, &penv, lr, &paths::is_network_path);
                json!([p.to_string_lossy(), why])
            })
        }
        "install_id" => json!(paths::install_id(arg(0).as_str().unwrap_or(""))),
        "cloud_sync_hint" => json!(paths::cloud_sync_hint(arg(0).as_str().unwrap_or(""))),
        "is_network_path" => json!(paths::is_network_path(arg(0).as_str().unwrap_or(""))),
        "resolve_db_file" => {
            json!(paths::resolve_db_file(arg(0).as_str().unwrap_or(""), arg(1).as_str().unwrap_or(""))
                .map(|p| p.to_string_lossy().into_owned()))
        }
        _ => return Err(format!("Rust に paths.{fun} がありません")),
    })
}

/// ファイルの中身の指定（Python の `_content` と同じ）: 16進の字、または `[字, 回数]`。
fn content(spec: &Value) -> Vec<u8> {
    match spec {
        Value::String(h) => (0..h.len() / 2).map(|i| u8::from_str_radix(&h[2 * i..2 * i + 2], 16).unwrap()).collect(),
        other => other[0].as_str().unwrap_or("").repeat(other[1].as_u64().unwrap_or(0) as usize).into_bytes(),
    }
}

/// 置き場の設定（`db_dir`）の16進の `config/local.json`（Python の `_p_workdir` が作るのと同じ形）。
fn json_hex(db_dir: &Value) -> Value {
    match db_dir {
        Value::Null => Value::Null,
        d => json!(serde_json::to_string(&json!({"db_dir": d})).unwrap().bytes().map(|b| format!("{b:02x}")).collect::<String>()),
    }
}

fn no_mtime(v: &Value) -> Value {
    match v {
        Value::Array(a) => Value::Array(a.iter().map(no_mtime).collect()),
        Value::Object(o) => Value::Object(o.iter().filter(|(k, _)| *k != "mtime").map(|(k, x)| (k.clone(), no_mtime(x))).collect()),
        other => other.clone(),
    }
}

/// 試すときの作業の置き場。1問ごとの置き場は全部この下に作り、比べ終えたら丸ごと消す（`compare()`）。
fn work_dir() -> PathBuf {
    std::env::temp_dir().join(format!("wl-parity-{}", std::process::id()))
}

fn temp_dir(tag: &str) -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let d = work_dir().join(format!("{tag}-{}", N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

/// 写す対象の数え上げ（Python の `_c_targets` と同じ）: 一時の置き場へ物を作り、差し替えた表で `targets()` を呼ぶ。
fn targets_call(spec: &Value) -> Value {
    use wavelog_core::mirror_targets as mt;
    let d = temp_dir("targets");
    let root = d.to_string_lossy().into_owned();
    let sub = |v: &Value| v.as_str().map(|s| s.replace("{T}", &root));
    for rel in spec["make"].as_array().cloned().unwrap_or_default() {
        let rel = rel.as_str().unwrap();
        let q = d.join(rel);
        if rel.ends_with('/') {
            std::fs::create_dir_all(&q).unwrap();
        } else {
            std::fs::create_dir_all(q.parent().unwrap()).unwrap();
            std::fs::write(&q, b"x").unwrap();
        }
    }
    let sources: Vec<(String, Value)> = spec["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|kv| {
            let mut v = kv[1].clone();
            let p = sub(&v["path"]).unwrap_or_default();
            v["path"] = json!(p);
            (kv[0].as_str().unwrap().to_string(), v)
        })
        .collect();
    let (share, export) = (sub(&spec["share"]).map(PathBuf::from), sub(&spec["export"]).map(PathBuf::from));
    let written: std::collections::HashSet<String> =
        spec["written"].as_array().cloned().unwrap_or_default().iter().filter_map(sub).collect();
    let got = mt::targets(&sources, &mut mt::ShareScan::default(), share.as_deref(), export.as_deref(), &written);
    let back = |p: &PathBuf| p.to_string_lossy().replace(&root, "{T}");
    let ordered: Vec<Value> = got.iter().filter(|(k, _)| !k.contains('@')).map(|(k, p)| json!([k, back(p)])).collect();
    let mut patterns: Vec<(String, String)> = got.iter().filter(|(k, _)| k.contains('@')).map(|(k, p)| (k.clone(), back(p))).collect();
    patterns.sort();
    let _ = std::fs::remove_dir_all(&d);
    json!({"ordered": ordered, "patterns": patterns.into_iter().map(|(k, p)| json!([k, p])).collect::<Vec<_>>()})
}

fn logs_call(fun: &str, a: &[Value]) -> Result<Value, String> {
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let lines = || strs(&arg(0));
    Ok(match fun {
        "splitlines" => json!(logs::splitlines(arg(0).as_str().unwrap_or(""))),
        "parse_records" => json!(logs::parse_records(&lines(), "app", "app.log")),
        "matches" => {
            let recs = logs::parse_records(&lines(), "app", "app.log");
            let (q, lv, since) = (arg(1), arg(2), arg(3));
            json!(recs
                .iter()
                .map(|r| logs::matches(r, q.as_str().unwrap_or(""), lv.as_str().unwrap_or(""), since.as_str().unwrap_or("")))
                .collect::<Vec<_>>())
        }
        "problem_digest" => logs::problem_digest(&logs::parse_records(&lines(), "app", "app.log"), arg(1).as_u64().unwrap_or(0) as usize),
        "tail_lines" => {
            let d = temp_dir("tail");
            std::fs::write(d.join("x.log"), content(&arg(0))).unwrap();
            let (l, size, cut) = logs::tail_lines(&d.join("x.log"), arg(1).as_u64().unwrap_or(0));
            std::fs::remove_dir_all(&d).ok();
            json!([l.len(), l.iter().take(3).collect::<Vec<_>>(), l[l.len().saturating_sub(3)..].to_vec(), size, cut])
        }
        "route" => {
            let d = temp_dir("logs");
            for (name, spec) in obj(&arg(1)) {
                std::fs::write(d.join(name), content(&spec)).unwrap();
            }
            let (kind, query) = (arg(0), arg(2));
            let (kind, query) = (kind.as_str().unwrap_or(""), query.as_str().unwrap_or(""));
            let now = chrono::Local::now();
            let out = if kind == "download" {
                let r = logs::download_in(&d, query, now);
                let stamp = regex::Regex::new(r"\d{8}-\d{6}").unwrap();
                let disp = stamp.replace_all(r.header("Content-Disposition").unwrap_or(""), "STAMP").into_owned();
                let ok = r.status == 200;
                let hex: String = r.body.iter().map(|b| format!("{b:02x}")).collect();
                let body = if ok { json!(hex) } else { serde_json::from_slice(&r.body).unwrap() };
                json!([r.status, r.header("Content-Type"), disp, body])
            } else {
                let v = match kind {
                    "files" => logs::files_in(&d),
                    "read" => logs::read_in(&d, query, now),
                    "problems" => logs::problems_in(&d),
                    _ => return Err(format!("道 {kind} が分からない")),
                };
                unroot(&no_mtime(&json!([200, v])), &d.to_string_lossy())
            };
            std::fs::remove_dir_all(&d).ok();
            out
        }
        "boot_report_text" => {
            let recs = logs::parse_records(&strs(&arg(2)), "app", "app.log");
            let dig = arg(4).as_u64().map(|t| logs::problem_digest(&recs, t as usize));
            json!(boot_report::text_of(&obj(&arg(0)), &arr(&arg(1)), &recs, arg(3) == json!(true), dig.as_ref()))
        }
        "last_boot" => {
            let (r, found) =
                boot_report::last_boot(&logs::parse_records(&lines(), "app", "app.log"), arg(1).as_u64().unwrap_or(0) as usize);
            json!([r.iter().map(|x| x["text"].clone()).collect::<Vec<_>>(), found])
        }
        "context" => {
            let at =
                chrono::NaiveDateTime::parse_from_str(arg(1).as_str().unwrap_or(""), "%Y-%m-%d %H:%M:%S").map_err(|e| e.to_string())?;
            let at = at.and_local_timezone(chrono::Local).unwrap();
            boot_report::context_of(&logs::parse_records(&lines(), "app", "app.log"), at)
        }
        "cut" => {
            let d = temp_dir("logcut");
            std::fs::write(d.join("app.log"), content(&arg(1))).unwrap();
            std::fs::write(d.join("app.log.1"), "").unwrap();
            let r = logs::change_in(&d, arg(0).as_str().unwrap_or(""), &obj(&arg(2)), chrono::Local::now());
            let mut v: Value = serde_json::from_slice(&r.body).unwrap();
            v.as_object_mut().map(|m| m.remove("files"));
            let left = std::fs::read_to_string(d.join("app.log")).unwrap();
            std::fs::remove_dir_all(&d).ok();
            json!([r.status, v, left])
        }
        _ => return Err(format!("Rust に logs.{fun} がありません")),
    })
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

fn arr(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

fn obj(v: &Value) -> serde_json::Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

fn exprs(v: &Value) -> BTreeMap<String, String> {
    obj(v).into_iter().map(|(k, x)| (k, x.as_str().unwrap_or("").to_string())).collect()
}

fn day(v: &Value) -> Result<Date, String> {
    Date::parse_iso(v.as_str().unwrap_or("")).ok_or_else(|| format!("日付でない: {v}"))
}

fn sort_call(fun: &str, a: &[Value]) -> Result<Value, String> {
    use sort_order as so;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let spec = |i: usize| so::Spec::of(&arg(i));
    Ok(match fun {
        "num_of" => json!(so::num_of(&arg(0))),
        "date_key" => json!(so::date_key(&arg(0))),
        "classify" => json!(so::classify(&arg(0))),
        "natural_key" => json!(so::natural_key(&arg(0))),
        "normalize_spec" => so::normalize_spec(&arg(0)).map_or(Value::Null, |s| s.to_value()),
        "spec_json" => json!(so::spec_json(&arg(0))),
        "describe" => json!(so::describe(&arg(0))),
        "value_key" => {
            let k = so::value_key(&spec(0), &arg(1));
            json!([k.0, k.1, k.2])
        }
        "bucket_rank" => json!(so::bucket_rank(&spec(0), &arg(1))),
        "format_value" => json!(so::format_value(&arg(0), &arg(1))),
        "rule_test" => json!(so::rule_test(&arg(0), &obj(&arg(1)), arg(2).as_str().unwrap_or(""))),
        "rule_match" => so::rule_match(&arr(&arg(0)), &obj(&arg(1)), arg(2).as_str().unwrap_or("")).cloned().unwrap_or(Value::Null),
        "rules_need_formula" => json!(so::rules_need_formula(&arr(&arg(0)))),
        "rule_leaves" => json!(so::rule_leaves(&arr(&arg(0)))),
        "display_text" => json!(so::display_text(&arg(0), &arg(1), &arr(&arg(2)), &obj(&arg(3)), arg(4).as_str().unwrap_or(""))),
        "order_rows" => {
            let rows = arr(&arg(0));
            let col = |r: &Value, k: &Value| r.get(k["col"].as_str().unwrap_or("")).cloned().unwrap_or(Value::Null);
            json!(so::order_rows(&rows, &arr(&arg(1)), &col).iter().map(|r| r["id"].clone()).collect::<Vec<_>>())
        }
        _ => return Err(format!("Rust に sort_order.{fun} がありません")),
    })
}

fn filter_call(fun: &str, a: &[Value]) -> Result<Value, String> {
    use filter_sql as fs;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    Ok(match fun {
        "safe_filters" => json!(fs::safe_filters(&arg(0), &strs(&arg(1)), &strs(&arg(2)))),
        "build_filter_where" => {
            let (p, q) = fs::build_filter_where(&arr(&arg(0)), day(&arg(1))?, &exprs(&arg(2)));
            json!([p, q])
        }
        "cutoff_date" => json!(fs::cutoff_date(arg(0).as_str().unwrap_or(""), &arg(1), day(&arg(2))?)),
        "date_range" => {
            let (lo, hi) = fs::date_range(&arg(0));
            json!([lo, hi])
        }
        "slice_key" => json!(fs::slice_key(arg(0).as_str().unwrap_or(""), arg(1).as_str().unwrap_or(""))),
        "search_filter_where" => {
            let (p, q) = fs::search_filter_where(&strs(&arg(0)), &arg(1), &arg(2), day(&arg(3))?, &exprs(&arg(4)));
            json!([p, q])
        }
        "ignored_filter_columns" => json!(fs::ignored_filter_columns(&arg(0), &strs(&arg(1)), &strs(&arg(2)))),
        _ => return Err(format!("Rust に filter_sql.{fun} がありません")),
    })
}

fn formula_call(fun: &str, a: &[Value]) -> Result<Value, String> {
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let calc = || {
        let p = |a: &str, b: &str| (a.to_string(), b.to_string());
        let formulas = [
            p("区分", "if([板厚(表示)] > 1, '厚', '薄')"),
            p("倍", "[重量] * 2"),
            p("倍の倍", "[倍] * 2"),
            p("重量", "[重量] + 1"),
            p("自分", "[自分]"),
            p("壊れ", "[A"),
        ];
        fx::CalcColumns::new(&formulas, &[p("板厚", "板厚(表示)")], &["板厚".to_string(), "重量".to_string()])
    };
    Ok(match fun {
        "answer" => {
            let expr = arg(0).as_str().unwrap_or("").to_string();
            let chk = fx::check(&expr);
            if chk["ok"] != json!(true) {
                return Ok(json!({"ok": false, "error": chk["error"]}));
            }
            let row = obj(&arg(1));
            let f = fx::Formula::new(&expr).map_err(|e| format!("{e:?}"))?;
            let v = f.run(&|c: &str| row.get(c).map_or(V::Null, V::from_json));
            let text = fx::u16_json(&fx::text_of(&v));
            match v {
                V::Num(x) if !x.is_finite() => json!({"ok": true, "value": format!("#{}", fx::js_num_text(x)), "text": text}),
                other => json!({"ok": true, "value": other.to_json(), "text": text}),
            }
        }
        "calc_columns" => {
            let c = calc();
            json!({"calcs": c.calcs, "broken": c.compiled.iter().filter(|(_, f)| f.is_none()).map(|(k, _)| k.clone()).collect::<Vec<_>>()})
        }
        "calc_run" => {
            let c = calc();
            let name = arg(0).as_str().unwrap_or("").to_string();
            if c.broken(&name) {
                json!({"broken": true})
            } else {
                let vals: Vec<V> = arr(&arg(1)).iter().map(V::from_json).collect();
                json!({"deps": c.raw_deps(&name), "value": c.run(&name, &vals).to_json()})
            }
        }
        "sql_value" => fx::sql_value(&V::from_json(&arg(0))).to_json(),
        "clean_calc" => fx::clean_calc(&arg(0)).unwrap_or(Value::Null),
        "check" => fx::check(arg(0).as_str().unwrap_or("")),
        _ => return Err(format!("Rust に formula.{fun} がありません")),
    })
}

/// 式の答えの比べ方（画面との突き合わせ `test_formulaparity.same` と同じ: 壊れた正規表現の理由は前半だけ・数は実数で）。
fn same_answer(got: &Value, want: &Value) -> bool {
    if got == want {
        return true;
    }
    if got["ok"] != want["ok"] {
        return false;
    }
    if want["ok"] == json!(false) {
        let head = "の正規表現として読めません: ";
        let (g, w) = (got["error"].as_str().unwrap_or(""), want["error"].as_str().unwrap_or(""));
        return g.contains(head) && w.contains(head) && g.split(head).next() == w.split(head).next();
    }
    match (got["value"].as_f64(), want["value"].as_f64()) {
        (Some(x), Some(y)) => x == y && got["text"] == want["text"],
        _ => false,
    }
}

/// 場所（パス）の流儀に答えが左右される試験表の領域。
const PATH_AREAS: &[&str] =
    &["paths", "mirror", "mirror_copy", "mirror_targets", "mirror_state", "datasource", "tables", "tabledata", "storage_calc"];

#[test]
fn every_case_matches_python() {
    let (n, bad) = compare(&tables());
    assert!(n > 0, "試験表が1つも無い");
    assert!(bad.is_empty(), "{} / {n} 問が Python と違う:\n{}", bad.len(), bad.join("\n"));
}

/// 領域の名前と問い。直しながら1領域だけ見るときは `WAVELOG_PARITY=list_read cargo test …`（指定が無ければ全部）。
pub fn tables() -> Vec<(String, Vec<Value>)> {
    let only = std::env::var("WAVELOG_PARITY").ok();
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir()).expect("試験表の置き場").filter_map(|e| e.ok().map(|e| e.path())).collect();
    files.retain(|p| p.extension().is_some_and(|x| x == "json"));
    files.sort();
    let named = files.iter().map(|p| (p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string(), p));
    let read = |p: &PathBuf| serde_json::from_str(&std::fs::read_to_string(p).expect("読める")).expect("JSON");
    named.filter(|(area, _)| only.as_ref().is_none_or(|x| x == area)).map(|(area, p)| (area, read(p))).collect()
}

/// 表の問いを Rust に通す。→（通した問いの数, 違った問い）
pub fn compare(tables: &[(String, Vec<Value>)]) -> (usize, Vec<String>) {
    let (mut n, mut bad) = (0, Vec::new());
    for (area, cases) in tables {
        // 場所の答え（paths・写し・データソースの読み先）の表は Linux の Python（POSIX の区切り・`/` 始まりは手元の絶対パス）で作った物。
        // Windows では区切りも「ネットワークか」の判定も OS の流儀で変わる（本物の答え）ので、この表を当てない。
        if cfg!(windows) && PATH_AREAS.contains(&area.as_str()) {
            eprintln!("（Windows では {area} の試験表を当てない）");
            continue;
        }
        for c in cases {
            n += 1;
            let (fun, args, want) = (c["fn"].as_str().unwrap_or(""), c["args"].as_array().cloned().unwrap_or_default(), &c["want"]);
            match call(area, fun, &args) {
                Ok(got)
                    if &got == want
                        || (area == "formula" && fun == "answer" && same_answer(&got, want))
                        || (matches!(area.as_str(), "load_factor" | "lf_model" | "schedule_read" | "dash_pivot" | "dash_answer")
                            && close(&got, want)) => {}
                Ok(got) if matches!(area.as_str(), "dash_pivot" | "dash_answer") => bad.push(first_diff(&got, want, fun)),
                Ok(got) => bad.push(format!("{area}.{fun}({}) → Rust {got} / Python {want}", Value::Array(args))),
                Err(e) => bad.push(e),
            }
        }
        std::fs::remove_dir_all(work_dir()).ok(); // 1領域ごとに片付ける（置いたままだと、通すたびに数千個ずつ溜まる）
    }
    (n, bad)
}

// ---- P3 (a)（§9.649）: 写しを読む側 -------------------------------------------------------------------------------------
/// 一時の `cache/` を写しの置き場にして答える（Python の `_in_cache` と同じ）。引数の `<ROOT>` は根へ、答えの根は `<ROOT>`。
fn in_cache(ledger: &Value, files: &[String], f: impl Fn(&str, &std::path::Path) -> Value) -> Value {
    let d = temp_dir("mirror");
    let root = d.to_string_lossy().into_owned();
    let cache = d.join("cache");
    std::fs::create_dir_all(&cache).unwrap();
    if let Some(h) = ledger.as_str() {
        let bytes: Vec<u8> = (0..h.len() / 2).map(|i| u8::from_str_radix(&h[2 * i..2 * i + 2], 16).unwrap()).collect();
        let text = String::from_utf8_lossy(&bytes).replace("<ROOT>", &root);
        std::fs::write(cache.join("_mirror.json"), if std::str::from_utf8(&bytes).is_ok() { text.into_bytes() } else { bytes }).unwrap();
    }
    for rel in files {
        let p = cache.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"x").unwrap();
    }
    let out = f(&root, &cache);
    std::fs::remove_dir_all(&d).ok();
    unroot(&out, &root)
}

fn mirror_call(fun: &str, a: &[Value]) -> Result<Value, String> {
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let text = |v: Value| v.as_str().unwrap_or("").to_string();
    Ok(match fun {
        "safe_key" => json!(mirror::safe_key(arg(0).as_str().unwrap_or(""))),
        "ledger" => {
            let (key, op, ar) = (text(arg(2)), text(arg(3)), arg(4));
            in_cache(&arg(0), &strs(&arg(1)), |root, cache| {
                let ar = ar.as_str().map(|s| s.replace("<ROOT>", root));
                match op.as_str() {
                    "mirror_path" => json!(mirror::mirror_path(cache, &key).to_string_lossy()),
                    "entry" => mirror::entry(cache, &key).map_or(Value::Null, Value::Object),
                    "copied" => json!(mirror::copied(cache, &key, ar.as_deref().unwrap_or("")).map(|p| p.to_string_lossy().into_owned())),
                    _ => {
                        let f = mirror::source_facts(cache, &key, ar.as_deref());
                        // 時刻そのもの（取り込んだ時・手元のファイルの更新時刻）は実行ごとに違う。有るかだけ比べる
                        json!([
                            f.mirrored,
                            if f.mirrored { f.at.map_or(Value::Null, |x| json!(x)) } else { json!(f.at.is_some()) },
                            f.copied_at.is_some()
                        ])
                    }
                }
            })
        }
        "info" => {
            let (key, state) = (text(arg(2)), arg(4));
            in_cache(&arg(0), &strs(&arg(1)), |root, cache| {
                let ar = arg(3).as_str().map(|s| s.replace("<ROOT>", root));
                let st = state.as_object().cloned().unwrap_or_default();
                let mut v = mirror::source_info(cache, &key, ar.as_deref(), &st);
                // 時刻そのもの（取り込んだ時・手元のファイルの更新時刻）は実行ごとに違う。有るかだけ比べる
                let mirrored = v["mirrored"].as_bool().unwrap_or(false);
                v["at"] = if mirrored { v["at"].clone() } else { json!(!v["at"].is_null()) };
                v["copiedAt"] = json!(!v["copiedAt"].is_null());
                v
            })
        }
        "explain" => mirror::explain(&arg(0)),
        "enabled" => json!(mirror::enabled_of(arg(0).as_str())),
        "update_mode" => json!(mirror::update_mode_of(arg(0).as_str())),
        "interval_sec" => json!(mirror::interval_of(&arg(0))),
        "not_ready_text" => json!(mirror::not_ready_text(arg(0).as_str().unwrap_or(""))),
        _ => return Err(format!("Rust に mirror.{fun} がありません")),
    })
}

// ---- P3 (b)（§9.650）: 共有からの写し取り -------------------------------------------------------------------------------
const T0_CLOCK: f64 = 1_800_000_000.0;

fn set_mtime(p: &std::path::Path, ns: u64) {
    // ファイルにもフォルダにも使う。Windows は読み取りだけで開いたハンドルでは更新時刻を変えられず（アクセス拒否）、
    // フォルダは FILE_FLAG_BACKUP_SEMANTICS で開く必要がある（属性を書く権限 FILE_WRITE_ATTRIBUTES だけで足りる）。
    #[cfg(windows)]
    let f = {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().access_mode(0x100).custom_flags(0x0200_0000).open(p).unwrap()
    };
    #[cfg(not(windows))]
    let f = std::fs::File::open(p).unwrap();
    f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_nanos(ns)).unwrap();
}

fn write_remote(path: &std::path::Path, kind: &str, mtime: u64) {
    if path.is_dir() {
        std::fs::remove_dir(path).unwrap();
    }
    match kind {
        "db" => {
            let _ = std::fs::remove_file(path);
            let c = rusqlite::Connection::open(path).unwrap();
            c.execute_batch("create table t(a); insert into t values('x');").unwrap();
            drop(c);
        }
        "dir" => std::fs::create_dir(path).unwrap(),
        "empty" => std::fs::write(path, b"").unwrap(),
        _ => std::fs::write(path, vec![b'x'; 200]).unwrap(), // garbage
    }
    set_mtime(path, mtime);
}

/// 場面（Python の `_c_scenario` と同じ）: 元ファイルを置く・消す・書き手の印・時計・確かめて写す、の列。毎回の答えを並べる。
fn scenario(key: &Value, steps: &Value) -> Value {
    let key = key.as_str().unwrap_or("").to_string();
    let d = temp_dir("copy");
    let (cache, share) = (d.join("cache"), d.join("share"));
    std::fs::create_dir_all(&share).unwrap();
    let mut tracker = mirror_copy::MarkTracker::default();
    let mut clock = 0.0;
    let mut out = Vec::new();
    for st in steps.as_array().unwrap() {
        let s = |i: usize| st[i].as_str().unwrap_or("").to_string();
        match s(0).as_str() {
            "put" => write_remote(&share.join(s(1)), &s(2), st[3].as_u64().unwrap()),
            "rm" => std::fs::remove_file(share.join(s(1))).unwrap(),
            "mark" => {
                std::fs::write(share.join(s(1)), b"m").unwrap();
                set_mtime(&share.join(s(1)), 1_700_000_000_000_000_000);
            }
            "unmark" => std::fs::remove_file(share.join(s(1))).unwrap(),
            "seed" => {
                std::fs::create_dir_all(&cache).unwrap();
                std::fs::write(cache.join(s(1)), b"x").unwrap();
            }
            "advance" => clock += st[1].as_f64().unwrap(),
            _ => {
                let remote = share.join(s(1));
                let now = T0_CLOCK + clock;
                let mut stale = |marks: &[String], sig: &mirror_copy::Signature| tracker.check(&key, &remote, marks, sig, now);
                let mut o = mirror_copy::Opts { retry: st[2].as_bool().unwrap_or(false), sleep: &|_| {}, stale: &mut stale };
                let r = mirror_copy::refresh_core(&cache, &key, &remote, &mut o);
                let get = |k: &str| r.result.get(k).cloned().unwrap_or(Value::Null);
                let flag = |k: &str| json!(get(k).as_bool().unwrap_or(false));
                let mut ledger = serde_json::Map::new();
                for (k, e) in mirror::load_ledger(&cache) {
                    let sig: serde_json::Map<String, Value> = e["signature"]
                        .as_object()
                        .unwrap()
                        .iter()
                        .filter(|(a, _)| *a != "size")
                        .map(|(a, b)| (a.clone(), b.clone()))
                        .collect();
                    ledger.insert(k, json!({"file": e["file"], "signature": sig}));
                }
                let mut names: Vec<String> = std::fs::read_dir(&cache)
                    .map(|it| it.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
                    .unwrap_or_default();
                names.sort();
                let local = get("local");
                out.push(json!({
                    "updated": flag("updated"), "skipped": flag("skipped"), "busy": r.busy, "unreachable": r.unreachable.is_some(),
                    "error": r.unreachable.as_ref().map(|(_, e)| e.clone()),
                    "reason": if r.unreachable.is_some() { Value::Null } else { get("reason") },
                    "newer": get("newer"), "how": get("how"), "note": get("note"),
                    "local": std::path::Path::new(local.as_str().unwrap_or("")).file_name().map(|n| n.to_string_lossy().into_owned()),
                    "ledger": ledger, "cache": names,
                }));
            }
        }
    }
    let root = d.to_string_lossy().into_owned();
    std::fs::remove_dir_all(&d).ok();
    unroot(&Value::Array(out), &root)
}

// ---- P3（§9.666）: 在席の純粋な計算 -------------------------------------------------------------------------------------
fn presence_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::presence_calc as pc;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let map = |v: &Value| v.as_object().cloned().unwrap_or_default();
    match fun {
        "terminal_key" => json!(pc::terminal_key(&arg(0), &arg(1))),
        "version_key" => json!(pc::version_key(&wavelog_core::pyish::py_str_or_empty(&arg(0)))),
        "counts_for_latest" => json!(pc::counts_for_latest(arg(0).as_str())),
        "latest_version" => json!(pc::latest_version(&list(&arg(0)), &map(&arg(1)))),
        "behind_release" => pc::behind_release(&arg(0), &list(&arg(1)), &list(&arg(2)), &map(&arg(3))),
        "fleet_summary" => pc::fleet_summary(
            &list(&arg(0)),
            &list(&arg(1)),
            arg(2).as_str().unwrap_or(""),
            &map(&arg(3)),
            arg(4).as_str().unwrap_or(""),
            arg(5).as_str().unwrap_or(""),
        ),
        _ => json!(format!("Rust に presence.{fun} がありません")),
    }
}

// ---- P3（§9.667）: 在席のファイルを読む側（置き場を一時に作り、「いま」を固定して読む）----------------------------------------
fn presence_files_call(a: &[Value]) -> Value {
    use wavelog_core::presence_files as pf;
    let d = temp_dir("pfiles");
    for (name, text) in obj(&a[0]) {
        let p = d.join(&name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text.as_str().unwrap_or("")).unwrap();
    }
    let now = pf::parse_naive("2026-12-08T13:00:45").unwrap();
    let out = match a[1].as_str().unwrap_or("") {
        "entries" => Value::Array(pf::entries(&d, now)),
        "history_entries" => Value::Array(pf::history_entries(&d)),
        _ => pf::revocation(&d, a[2].as_str().unwrap_or(""), now).unwrap_or(Value::Null),
    };
    std::fs::remove_dir_all(&d).ok();
    out
}

// ---- P3（§9.668）: 権限区分の純粋な判定 ---------------------------------------------------------------------------------
fn roles_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::roles as r;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let rows = |v: &Value| -> Vec<Vec<Value>> {
        v.as_array().cloned().unwrap_or_default().iter().map(|x| x.as_array().cloned().unwrap_or_default()).collect()
    };
    match fun {
        "normalize_role" => json!(r::normalize_role(&arg(0))),
        "role_rank" => json!(r::role_rank(&arg(0))),
        "role_can" => json!(r::role_can(&arg(0), arg(1).as_str().unwrap_or(""), &arg(2))),
        "role_capabilities" => r::role_capabilities(&arg(0)),
        "permission_row" => r::permission_row(&rows(&arg(0)), &arg(1), &arg(2)).map(|x| x[0].clone()).unwrap_or(Value::Null),
        "registered_role" => json!(r::registered_role(&rows(&arg(0)), arg(1).as_bool().unwrap_or(false), &arg(2), &arg(3))),
        _ => json!(format!("Rust に roles.{fun} がありません")),
    }
}

// ---- P3（§9.682）: 換算係数の純粋な計算 -------------------------------------------------------------------------------
fn load_factor_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::load_factor as lf;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let nums = |v: &Value| -> Vec<f64> { v.as_array().cloned().unwrap_or_default().iter().filter_map(Value::as_f64).collect() };
    let bounds = |v: &Value| -> Option<Vec<f64>> { v.as_array().map(|_| nums(v)) };
    match fun {
        "numeric" => lf::numeric(&arg(0)).map_or(Value::Null, float),
        "fmt_num" => json!(lf::fmt_num(arg(0).as_f64().unwrap_or(0.0))),
        "compute_bin_boundaries" => json!(lf::compute_bin_boundaries(&nums(&arg(0)))),
        "bin_label" => json!(lf::bin_label(arg(0).as_f64().unwrap_or(0.0), bounds(&arg(1)).as_deref())),
        "level_for" => {
            let bm: std::collections::BTreeMap<String, Option<Vec<f64>>> =
                arg(2).as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), bounds(v))).collect()).unwrap_or_default();
            json!(lf::level_for(arg(0).as_str().unwrap_or(""), &arg(1), &bm))
        }
        "outlier_flags" => {
            let m: Vec<f64> = arg(0).as_array().cloned().unwrap_or_default().iter().map(|r| r["minutes"].as_f64().unwrap_or(0.0)).collect();
            json!(lf::outlier_flags(&m))
        }
        "fit" => lf::fit(&arg(0).as_array().cloned().unwrap_or_default()).unwrap_or(Value::Null),
        "estimate_work" => {
            let ov: std::collections::BTreeMap<(String, String), f64> = arg(2)
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|t| (t[0].as_str().unwrap_or("").to_string(), t[1].as_str().unwrap_or("").to_string(), t[2].as_f64().unwrap_or(0.0)))
                .map(|(k, l, v)| ((k, l), v))
                .collect();
            let model = arg(0);
            lf::estimate_work(if model.is_null() { None } else { Some(&model) }, arg(1).as_f64(), &ov, &arg(3), &arg(4))
                .unwrap_or_else(|_| json!("Err"))
        }
        _ => json!(format!("Rust に load_factor.{fun} がありません")),
    }
}

// ---- P5（§9.684）: 作業カレンダー（稼働帯・勤務・時刻の繰り上げ）の純粋な計算 ------------------------------------------
fn schedule_calendar_call(fun: &str, a: &[Value]) -> Value {
    use chrono::{NaiveDate, NaiveDateTime};
    use wavelog_core::schedule_calendar as sc;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let rows = |i: usize| -> Vec<sc::Row> {
        arg(i).as_array().cloned().unwrap_or_default().iter().map(|r| r.as_array().cloned().unwrap_or_default()).collect()
    };
    let date = |i: usize| NaiveDate::parse_from_str(arg(i).as_str().unwrap_or(""), "%Y-%m-%d").expect("試験表の日付");
    let dt = |i: usize| -> Option<NaiveDateTime> {
        arg(i).as_str().map(|s| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S").expect("試験表の時刻"))
    };
    let opt_iso = |t: Option<NaiveDateTime>| t.map_or(Value::Null, |t| json!(sc::iso(t)));
    let pairs = |v: Vec<sc::Slot>| -> Value { json!(v.iter().map(|(s, e)| json!([sc::iso(*s), sc::iso(*e)])).collect::<Vec<_>>()) };
    let err = |e: String| json!(format!("Err: {e}"));
    let (sp, gl) = (rows(0), rows(1));
    match fun {
        "working_slots_for_date" => {
            json!(sc::working_slots_for_date(&sp, &gl, date(2)).iter().map(|(s, e)| json!([s, e])).collect::<Vec<_>>())
        }
        "slots_for_date_abs" => sc::slots_for_date_abs(&sp, &gl, date(2)).map_or_else(err, pairs),
        "build_slot_timeline" => sc::build_slot_timeline(&sp, &gl, date(2), arg(3).as_i64().unwrap_or(0)).map_or_else(err, pairs),
        "resolve_shift_info" => sc::resolve_shift_info(&sp, &gl, dt(2)).map_or_else(err, |(n, off)| json!([n, off])),
        "frame_target" => {
            let (spec, glob) = (rows(1), rows(2));
            sc::frame_target(&arg(0), &spec, &glob).map_or_else(err, |(t, why)| json!([opt_iso(t), why]))
        }
        "round_up" => {
            let (t, m) = (arg(0), arg(1));
            let t = NaiveDateTime::parse_from_str(t.as_str().unwrap_or(""), "%Y-%m-%dT%H:%M:%S").expect("試験表の時刻");
            json!(sc::iso(sc::round_up(t, m.as_i64().unwrap_or(0))))
        }
        "snap_to_working" | "consume_minutes" => {
            let (horizon, cap) = (arg(3).as_i64().unwrap_or(0), arg(4).as_i64().unwrap_or(0));
            let mut tl = match sc::SlotTimeline::new(&sp, &gl, date(2), horizon, cap) {
                Ok(t) => t,
                Err(e) => return err(e),
            };
            let cursor = dt(5).expect("試験表の時刻");
            if fun == "snap_to_working" {
                sc::snap_to_working(cursor, &mut tl).map_or_else(err, |(c, waited)| json!([opt_iso(c), waited, tl.grown, tl.days]))
            } else {
                let minutes = arg(6).as_f64().unwrap_or(0.0);
                sc::consume_minutes(cursor, minutes, &mut tl)
                    .map_or_else(err, |(c, spans, cut)| json!([opt_iso(c), spans, cut, tl.grown, tl.days]))
            }
        }
        _ => json!(format!("Rust に schedule_calendar.{fun} がありません")),
    }
}

fn schedule_lookback_call(fun: &str, a: &[Value]) -> Value {
    use chrono::NaiveDateTime;
    use wavelog_core::schedule_calendar as sc;
    use wavelog_core::schedule_lookback as lb;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let rows = |i: usize| -> Vec<sc::Row> {
        arg(i).as_array().cloned().unwrap_or_default().iter().map(|r| r.as_array().cloned().unwrap_or_default()).collect()
    };
    let now = |i: usize| NaiveDateTime::parse_from_str(arg(i).as_str().unwrap_or(""), "%Y-%m-%dT%H:%M:%S").expect("試験表の時刻");
    match fun {
        "history_mode" => {
            let m = lb::history_mode(&arg(0));
            json!([m.key, m.group, m.label, m.hours, m.note])
        }
        "shift_starts" => lb::shift_starts(&rows(0), &rows(1), now(2))
            .map_or_else(|_| json!("Err"), |v| json!(v.iter().map(|t| sc::iso(*t)).collect::<Vec<_>>())),
        "history_from" => lb::history_from(&arg(0), now(1), &rows(2), &rows(3))
            .map_or_else(|_| json!("Err"), |(at, hours, note)| json!([at.map(sc::iso), hours, note])),
        _ => json!(format!("Rust に schedule_lookback.{fun} がありません")),
    }
}

fn schedule_plan_call(fun: &str, a: &[Value]) -> Value {
    use std::cell::RefCell;
    use wavelog_core::lot_identity as li;
    use wavelog_core::schedule_actuals as sa;
    use wavelog_core::schedule_plan as sp;
    if fun != "plan_entries" {
        return json!(format!("Rust に schedule_plan.{fun} がありません"));
    }
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let rows: Vec<Vec<Value>> =
        arg(0).as_array().cloned().unwrap_or_default().iter().map(|r| r.as_array().cloned().unwrap_or_default()).collect();
    let index = sa::build_actual_index(&arg(1).as_array().cloned().unwrap_or_default());
    let lookups = arg(2);
    let looked = RefCell::new(Vec::<Value>::new());
    let blank = json!({"missing": null, "complete": false, "actual": null, "startedAt": "", "finishedAt": "", "joinName": "", "finishWhen": "", "code": "read", "reason": ""});
    let lookup = |_d: &Value, e: &Value| -> Value {
        let id = e.get("id").cloned().unwrap_or(Value::Null);
        looked.borrow_mut().push(id.clone());
        let k = id.as_i64().map_or_else(|| id.to_string(), |n| n.to_string());
        lookups.get(&k).cloned().unwrap_or_else(|| blank.clone())
    };
    let (entries, keys) = sp::plan_entries(&rows, &index, &li::parse(&arg(3)), &lookup);
    json!([entries, keys, looked.into_inner()])
}

/// 試験表の「表の中身」から作業用の SQLite（メモリ）を作る（`None` は表なし）。DDL は製品（`schedule_repo.py` の `ensure_*`）と同じ。
fn repo_db(rows: &Value, ddl: &str, table: &str, cols: &[&str]) -> rusqlite::Connection {
    let c = rusqlite::Connection::open_in_memory().expect("メモリの DB");
    if let Some(rows) = rows.as_array() {
        c.execute_batch(ddl).expect("DDL");
        let sql = format!(
            "INSERT INTO [{table}] ({}) VALUES ({})",
            cols.iter().map(|x| format!("[{x}]")).collect::<Vec<_>>().join(","),
            vec!["?"; cols.len()].join(",")
        );
        for r in rows {
            let vals: Vec<rusqlite::types::Value> = r
                .as_array()
                .expect("行")
                .iter()
                .map(|v| match v {
                    Value::Null => rusqlite::types::Value::Null,
                    Value::Number(n) if n.is_i64() => rusqlite::types::Value::Integer(n.as_i64().unwrap_or(0)),
                    Value::Number(n) => rusqlite::types::Value::Real(n.as_f64().unwrap_or(0.0)),
                    Value::String(t) => rusqlite::types::Value::Text(t.clone()),
                    other => panic!("表の値 {other}"),
                })
                .collect();
            c.execute(&sql, rusqlite::params_from_iter(vals)).expect("INSERT");
        }
    }
    c
}

fn schedule_repo_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::schedule_repo as sr;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    match fun {
        "calendar_rows" => {
            let c = repo_db(
                &arg(0),
                "CREATE TABLE [稼働カレンダーマスタ] ([カレンダーID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [区分] TEXT, [曜日] INTEGER, [日付] TEXT, [稼働] INTEGER, [開始時刻] TEXT, [終了時刻] TEXT, [表示順] INTEGER, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)",
                "稼働カレンダーマスタ",
                &["カレンダーID", "設備名", "区分", "曜日", "日付", "稼働", "開始時刻", "終了時刻", "表示順", "有効"],
            );
            json!(sr::calendar_rows(&c, &arg(1)))
        }
        "stop_reason_standard_minutes" => {
            let c = repo_db(
                &arg(0),
                "CREATE TABLE [設備停止マスタ] ([停止理由ID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [分類] TEXT, [名称] TEXT, [標準所要分] REAL, [色キー] TEXT, [連携機能] TEXT, [表示順] INTEGER, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)",
                "設備停止マスタ",
                &["設備名", "名称", "標準所要分", "有効"],
            );
            sr::stop_reason_standard_minutes(&c, &arg(1), &arg(2))
        }
        "revision_of" => {
            let ddl = if arg(0).as_str() == Some("nocol") {
                "CREATE TABLE [スケジュールメタ] ([別] INTEGER); INSERT INTO [スケジュールメタ] VALUES (5)"
            } else {
                "CREATE TABLE [スケジュールメタ] ([改訂番号] INTEGER, [最終更新者ID] TEXT, [最終更新日時] DATETIME)"
            };
            let c = if arg(0).is_array() {
                repo_db(&arg(0), ddl, "スケジュールメタ", &["改訂番号"])
            } else {
                rusqlite::Connection::open_in_memory().expect("メモリの DB")
            };
            if arg(0).as_str() == Some("nocol") {
                c.execute_batch(ddl).expect("DDL");
            }
            json!(sr::revision_of(&c))
        }
        "stop_equipment_matches" => json!(sr::stop_equipment_matches(&arg(0), &arg(1))),
        "backup_file_rows" => {
            let c = rusqlite::Connection::open_in_memory().expect("メモリの DB");
            if let Some(ddl) = arg(0).as_str().filter(|d| !d.is_empty()) {
                c.execute_batch(ddl).expect("DDL");
                let n = if ddl.contains("更新時刻ISO") { 15 } else { 9 };
                for r in arg(1).as_array().cloned().unwrap_or_default() {
                    let vals: Vec<rusqlite::types::Value> = r
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                        .iter()
                        .take(n)
                        .map(|v| match v {
                            Value::Null => rusqlite::types::Value::Null,
                            Value::Number(x) if x.is_i64() => rusqlite::types::Value::Integer(x.as_i64().unwrap()),
                            Value::Number(x) => rusqlite::types::Value::Real(x.as_f64().unwrap()),
                            other => rusqlite::types::Value::Text(other.as_str().unwrap_or_default().to_string()),
                        })
                        .collect();
                    c.execute(
                        &format!("INSERT INTO [Web測定バックアップ] VALUES ({})", vec!["?"; n].join(",")),
                        rusqlite::params_from_iter(vals),
                    )
                    .expect("INSERT");
                }
            }
            sr::backup_file_rows(&c).map_or(json!("Err"), Value::Array)
        }
        "merge_backup_rows" => {
            let sources: Vec<(bool, Vec<Value>)> = arg(0)
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|s| (s[0].as_bool().unwrap_or(false), s[1].as_array().cloned().unwrap_or_default()))
                .collect();
            Value::Array(sr::merge_backup_rows(&sources))
        }
        "resolve_overrides" => {
            let c = rusqlite::Connection::open_in_memory().expect("メモリの DB");
            if let Some(ddl) = arg(0).as_str().filter(|d| !d.is_empty()) {
                c.execute_batch(ddl).expect("DDL");
                for r in arg(1).as_array().cloned().unwrap_or_default() {
                    let vals: Vec<rusqlite::types::Value> = r
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                        .iter()
                        .map(|v| match v {
                            Value::Null => rusqlite::types::Value::Null,
                            Value::Number(n) if n.is_i64() => rusqlite::types::Value::Integer(n.as_i64().unwrap()),
                            Value::Number(n) => rusqlite::types::Value::Real(n.as_f64().unwrap()),
                            other => rusqlite::types::Value::Text(other.as_str().unwrap_or_default().to_string()),
                        })
                        .collect();
                    c.execute(
                        "INSERT INTO [負荷率上書きマスタ] ([設備名],[因子],[水準],[係数],[有効]) VALUES (?,?,?,?,?)",
                        rusqlite::params_from_iter(vals),
                    )
                    .expect("INSERT");
                }
            }
            match sr::resolve_overrides(&c, &arg(2)) {
                Ok(m) => Value::Array(m.into_iter().map(|((f, l), v)| json!([f, l, v])).collect()),
                Err(_) => json!("Err"),
            }
        }
        "equipment_standard_minutes" | "equipment_run_mode" => {
            let c = rusqlite::Connection::open_in_memory().expect("メモリの DB");
            let ddl = arg(0);
            if let Some(ddl) = ddl.as_str().filter(|d| !d.is_empty()) {
                c.execute_batch(ddl).expect("DDL");
                let cols: Vec<String> =
                    arg(1).as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str().map(String::from)).collect();
                let sql = format!(
                    "INSERT INTO [設備マスタ] ({}) VALUES ({})",
                    cols.iter().map(|x| format!("[{x}]")).collect::<Vec<_>>().join(","),
                    vec!["?"; cols.len()].join(",")
                );
                for r in arg(2).as_array().cloned().unwrap_or_default() {
                    let vals: Vec<rusqlite::types::Value> = r
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                        .iter()
                        .map(|v| match v {
                            Value::Null => rusqlite::types::Value::Null,
                            Value::Number(n) if n.is_i64() => rusqlite::types::Value::Integer(n.as_i64().unwrap()),
                            Value::Number(n) => rusqlite::types::Value::Real(n.as_f64().unwrap()),
                            other => rusqlite::types::Value::Text(other.as_str().unwrap_or_default().to_string()),
                        })
                        .collect();
                    c.execute(&sql, rusqlite::params_from_iter(vals)).expect("INSERT");
                }
            }
            if fun == "equipment_run_mode" {
                json!(sr::equipment_run_mode(&c, &arg(3)))
            } else {
                sr::equipment_standard_minutes(&c, &arg(3)).map_or(Value::Null, |x| json!(x))
            }
        }
        "plan_rows" => {
            let c = rusqlite::Connection::open_in_memory().expect("メモリの DB");
            let ddl = arg(0);
            if let Some(ddl) = ddl.as_str().filter(|d| !d.is_empty()) {
                c.execute_batch(ddl).expect("DDL");
                let cols: Vec<String> =
                    arg(1).as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str().map(String::from)).collect();
                let sql = format!(
                    "INSERT INTO [作業予定] ({}) VALUES ({})",
                    cols.iter().map(|x| format!("[{x}]")).collect::<Vec<_>>().join(","),
                    vec!["?"; cols.len()].join(",")
                );
                for r in arg(2).as_array().cloned().unwrap_or_default() {
                    let vals: Vec<rusqlite::types::Value> = r
                        .as_array()
                        .expect("行")
                        .iter()
                        .map(|v| match v {
                            Value::Null => rusqlite::types::Value::Null,
                            Value::Number(n) if n.is_i64() => rusqlite::types::Value::Integer(n.as_i64().unwrap_or(0)),
                            Value::Number(n) => rusqlite::types::Value::Real(n.as_f64().unwrap_or(0.0)),
                            Value::String(t) => rusqlite::types::Value::Text(t.clone()),
                            other => panic!("表の値 {other}"),
                        })
                        .collect();
                    c.execute(&sql, rusqlite::params_from_iter(vals)).expect("INSERT");
                }
            }
            json!(sr::plan_rows(&c, &arg(3), arg(4).as_bool().unwrap_or(false)))
        }
        "segment_day_offset" => json!(sr::segment_day_offset(&arg(0), &arg(1), &arg(2))),
        "shift_rows" => {
            let db = arg(0);
            let c = rusqlite::Connection::open_in_memory().expect("メモリの DB");
            if db.is_object() {
                c.execute_batch(
                    "CREATE TABLE [勤務体系マスタ] ([勤務体系ID] INTEGER PRIMARY KEY AUTOINCREMENT, [適用設備] TEXT, [名称] TEXT, [表示順] INTEGER, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME);
                     CREATE TABLE [勤務区分マスタ] ([勤務区分ID] INTEGER PRIMARY KEY AUTOINCREMENT, [勤務体系ID] INTEGER, [名称] TEXT, [開始時刻] TEXT, [終了時刻] TEXT, [表示順] INTEGER, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME, [日付補正] INTEGER);
                     CREATE TABLE [勤務体系設備マスタ] ([ID] INTEGER PRIMARY KEY AUTOINCREMENT, [勤務体系ID] INTEGER, [設備名] TEXT, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME);",
                )
                .expect("DDL");
                let put = |table: &str, cols: &[&str], rows: &Value| {
                    let sql = format!(
                        "INSERT INTO [{table}] ({}) VALUES ({})",
                        cols.iter().map(|x| format!("[{x}]")).collect::<Vec<_>>().join(","),
                        vec!["?"; cols.len()].join(",")
                    );
                    for r in rows.as_array().cloned().unwrap_or_default() {
                        let vals: Vec<rusqlite::types::Value> = r
                            .as_array()
                            .expect("行")
                            .iter()
                            .map(|v| match v {
                                Value::Null => rusqlite::types::Value::Null,
                                Value::Number(n) if n.is_i64() => rusqlite::types::Value::Integer(n.as_i64().unwrap_or(0)),
                                Value::Number(n) => rusqlite::types::Value::Real(n.as_f64().unwrap_or(0.0)),
                                Value::String(t) => rusqlite::types::Value::Text(t.clone()),
                                other => panic!("表の値 {other}"),
                            })
                            .collect();
                        c.execute(&sql, rusqlite::params_from_iter(vals)).expect("INSERT");
                    }
                };
                put("勤務体系マスタ", &["勤務体系ID", "適用設備", "名称", "表示順", "有効"], &db["patterns"]);
                put(
                    "勤務区分マスタ",
                    &["勤務区分ID", "勤務体系ID", "名称", "開始時刻", "終了時刻", "表示順", "有効", "日付補正"],
                    &db["segments"],
                );
                put("勤務体系設備マスタ", &["勤務体系ID", "設備名"], &db["assigns"]);
            }
            sr::shift_rows(&c, &arg(1)).map_or_else(|e| json!(format!("Err: {e}")), |v| json!(v))
        }
        _ => json!(format!("Rust に schedule_repo.{fun} がありません")),
    }
}

fn schedule_estimate_call(fun: &str, a: &[Value]) -> Value {
    use std::cell::RefCell;
    use wavelog_core::schedule_estimate as se;
    if fun != "resolve_estimate" {
        return json!(format!("Rust に schedule_estimate.{fun} がありません"));
    }
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let (rows, stops, works) = (arg(0), arg(1), arg(2));
    let stop_calls = RefCell::new(Vec::<Value>::new());
    let work_calls = RefCell::new(Vec::<Value>::new());
    let stop = |t: &str| -> Option<f64> {
        stop_calls.borrow_mut().push(json!(t));
        stops.get(t).and_then(Value::as_f64)
    };
    let work = |d: &Value| -> Value {
        work_calls.borrow_mut().push(d.clone());
        let k = match d.get("w") {
            None | Some(Value::Null) => "None".to_string(),
            Some(Value::String(s)) => s.clone(),
            Some(v) => v.to_string(),
        };
        works.get(&k).cloned().unwrap_or_else(|| json!({"minutes": 77.0}))
    };
    let r = se::Resolver::new(&stop, &work);
    let mut out = Vec::new();
    for row in rows.as_array().cloned().unwrap_or_default() {
        match r.resolve(&row) {
            Ok(v) => out.push(v),
            Err(_) => return json!("Err"),
        }
    }
    json!([out, stop_calls.into_inner(), work_calls.into_inner()])
}

/// 予定1本の見積をマスタ DB から引く（§9.706）。表の値（停止・設備・係数の上書き）から作業用 DB を作る。DDL は製品と同じ。
fn plan_estimate_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::plan_estimate::Kit;
    if fun != "resolve" {
        return json!(format!("Rust に plan_estimate.{fun} がありません"));
    }
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let c = rusqlite::Connection::open_in_memory().expect("メモリの DB");
    let sql_val = |v: &Value| match v {
        Value::Null => rusqlite::types::Value::Null,
        Value::Number(n) if n.is_i64() => rusqlite::types::Value::Integer(n.as_i64().unwrap_or(0)),
        Value::Number(n) => rusqlite::types::Value::Real(n.as_f64().unwrap_or(0.0)),
        Value::String(t) => rusqlite::types::Value::Text(t.clone()),
        other => panic!("表の値 {other}"),
    };
    let fill = |rows: &Value, ddl: &str, sql: &str| {
        if let Some(rows) = rows.as_array() {
            c.execute_batch(ddl).expect("DDL");
            for r in rows {
                let vals: Vec<rusqlite::types::Value> = r.as_array().expect("行").iter().map(sql_val).collect();
                c.execute(sql, rusqlite::params_from_iter(vals)).expect("INSERT");
            }
        }
    };
    fill(
        &arg(0),
        "CREATE TABLE [設備停止マスタ] ([停止理由ID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [分類] TEXT, [名称] TEXT, [標準所要分] REAL, [色キー] TEXT, [連携機能] TEXT, [表示順] INTEGER, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)",
        "INSERT INTO [設備停止マスタ] ([設備名],[名称],[標準所要分],[有効]) VALUES (?,?,?,?)",
    );
    fill(
        &arg(1),
        "CREATE TABLE [設備マスタ] ([設備ID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [有効] INTEGER, [標準時間分] REAL, [運用モード] TEXT)",
        "INSERT INTO [設備マスタ] ([設備名],[有効],[標準時間分]) VALUES (?,?,?)",
    );
    fill(
        &arg(2),
        "CREATE TABLE [負荷率上書きマスタ] ([上書きID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [因子] TEXT, [水準] TEXT, [係数] REAL, [理由] TEXT, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)",
        "INSERT INTO [負荷率上書きマスタ] ([設備名],[因子],[水準],[係数],[有効]) VALUES (?,?,?,?,?)",
    );
    let model = arg(4);
    let kit = Kit::new(&c, &arg(3), if model.is_null() { None } else { Some(&model) });
    let mut out = Vec::new();
    for row in arg(5).as_array().cloned().unwrap_or_default() {
        match kit.resolve(&row) {
            Ok(v) => out.push(v),
            Err(_) => return json!("Err"),
        }
    }
    Value::Array(out)
}

/// 試験表の「DB の仕様」（`ddl` の並びと `tables`＝[表, 列, 行]）から作業用の SQLite（メモリ）を作る。
fn spec_db(spec: &Value) -> rusqlite::Connection {
    let c = rusqlite::Connection::open_in_memory().expect("メモリの DB");
    for d in spec["ddl"].as_array().cloned().unwrap_or_default() {
        c.execute_batch(d.as_str().expect("DDL")).expect("DDL");
    }
    for t in spec["tables"].as_array().cloned().unwrap_or_default() {
        let cols: Vec<String> = t[1].as_array().expect("列").iter().filter_map(|v| v.as_str().map(String::from)).collect();
        let sql = format!(
            "INSERT INTO [{}] ({}) VALUES ({})",
            t[0].as_str().expect("表"),
            cols.iter().map(|x| format!("[{x}]")).collect::<Vec<_>>().join(","),
            vec!["?"; cols.len()].join(",")
        );
        for r in t[2].as_array().cloned().unwrap_or_default() {
            let vals: Vec<rusqlite::types::Value> = r
                .as_array()
                .expect("行")
                .iter()
                .map(|v| match v {
                    Value::Null => rusqlite::types::Value::Null,
                    Value::Number(n) if n.is_i64() => rusqlite::types::Value::Integer(n.as_i64().unwrap_or(0)),
                    Value::Number(n) => rusqlite::types::Value::Real(n.as_f64().unwrap_or(0.0)),
                    Value::String(t) => rusqlite::types::Value::Text(t.clone()),
                    other => panic!("表の値 {other}"),
                })
                .collect();
            c.execute(&sql, rusqlite::params_from_iter(vals)).expect("INSERT");
        }
    }
    c
}

/// 予定の展開を DB から読んだ材料で行う（§9.707）。
fn plan_read_call(fun: &str, a: &[Value]) -> Value {
    use chrono::NaiveDateTime;
    use std::cell::RefCell;
    use wavelog_core::lot_identity as li;
    use wavelog_core::plan_read as pr;
    if fun != "expand" {
        return json!(format!("Rust に plan_read.{fun} がありません"));
    }
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let (shared, master) = (spec_db(&arg(0)), spec_db(&arg(1)));
    let equipment = arg(2);
    let now = NaiveDateTime::parse_from_str(arg(3).as_str().unwrap_or(""), "%Y-%m-%dT%H:%M:%S").expect("試験表の時刻");
    let backup = arg(4).as_array().cloned().unwrap_or_default();
    let lookups = arg(5);
    let conf = li::parse(&arg(6));
    let (model, history) = (arg(7), arg(8));
    let blank = json!({"missing": null, "complete": false, "actual": null, "startedAt": "", "finishedAt": "", "joinName": "", "finishWhen": "", "code": "read", "reason": ""});
    let looked = RefCell::new(Vec::<Value>::new());
    let lookup = |_d: &Value, e: &Value| -> Value {
        let id = e.get("id").cloned().unwrap_or(Value::Null);
        looked.borrow_mut().push(id.clone());
        let k = id.as_i64().map_or_else(|| id.to_string(), |n| n.to_string());
        lookups.get(&k).cloned().unwrap_or_else(|| blank.clone())
    };
    let src = pr::Source {
        shared: &shared,
        master: &master,
        equipment: &equipment,
        now,
        index: &wavelog_core::schedule_actuals::build_actual_index(&backup),
        conf: &conf,
        lookup: &lookup,
        model: if model.is_null() { None } else { Some(&model) },
        history: if history.is_null() { None } else { Some(&history) },
        history_hours: arg(9),
        include_unplanned: arg(10).as_bool().unwrap_or(true),
        datetime_cols: false,
    };
    match pr::read_expand(&src) {
        Ok(v) => json!([v, looked.into_inner()]),
        Err(_) => json!("Err"),
    }
}

/// 換算係数のモデルを作る側（§9.708）。`compute_model` の `calculatedAt` は呼び手が渡す字（試験表は `X`）。
fn lf_model_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::lf_model as lm;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let rows = arg(0).as_array().cloned().unwrap_or_default();
    match fun {
        "completed_training_rows" => lm::completed_training_rows(&rows, &arg(1)).map_or(json!("Err"), Value::Array),
        "compute_model" => lm::compute_model(&rows, &arg(1), "X").map_or(json!("Err"), |m| m.unwrap_or(Value::Null)),
        _ => json!(format!("Rust に lf_model.{fun} がありません")),
    }
}

fn schedule_expand_call(fun: &str, a: &[Value]) -> Value {
    use chrono::NaiveDateTime;
    use std::cell::RefCell;
    use wavelog_core::lot_identity as li;
    use wavelog_core::schedule_actuals as sa;
    use wavelog_core::schedule_expand as ex;
    if fun != "expand_plan" {
        return json!(format!("Rust に schedule_expand.{fun} がありません"));
    }
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let rows_of = |v: Value| -> Vec<Vec<Value>> {
        v.as_array().cloned().unwrap_or_default().iter().map(|r| r.as_array().cloned().unwrap_or_default()).collect()
    };
    let plan_rows = rows_of(arg(0));
    let index = sa::build_actual_index(&arg(1).as_array().cloned().unwrap_or_default());
    let lookups = arg(2);
    let conf = li::parse(&arg(3));
    let cals = arg(4);
    let shifts = arg(5);
    let spec_cal = rows_of(cals[0].clone());
    let glob_cal = rows_of(cals[1].clone());
    let spec_shift = rows_of(shifts[0].clone());
    let glob_shift = rows_of(shifts[1].clone());
    let now = NaiveDateTime::parse_from_str(arg(6).as_str().unwrap_or(""), "%Y-%m-%dT%H:%M:%S").expect("試験表の時刻");
    let mins = arg(7);
    let history = arg(8);
    let blank = json!({"missing": null, "complete": false, "actual": null, "startedAt": "", "finishedAt": "", "joinName": "", "finishWhen": "", "code": "read", "reason": ""});
    let looked = RefCell::new(Vec::<Value>::new());
    let lookup = |_d: &Value, e: &Value| -> Value {
        let id = e.get("id").cloned().unwrap_or(Value::Null);
        looked.borrow_mut().push(id.clone());
        let k = id.as_i64().map_or_else(|| id.to_string(), |n| n.to_string());
        lookups.get(&k).cloned().unwrap_or_else(|| blank.clone())
    };
    let est = |e: &Value| -> Value {
        let kind = e.get("kind").and_then(Value::as_str).unwrap_or("");
        let id = e.get("id").map_or(String::new(), |v| v.as_i64().map_or_else(|| v.to_string(), |n| n.to_string()));
        let m = if matches!(kind, "コメント" | "枠") { 0.0 } else { mins.get(&id).and_then(Value::as_f64).unwrap_or(30.0) };
        json!({"minutes": m, "source": "stub", "low": null, "high": null, "sigmaLog": null, "base": null, "factors": []})
    };
    let equipment = json!("設備A");
    let run_mode = arg(11);
    let lf = arg(12);
    let inp = ex::Inputs {
        rows: &plan_rows,
        index: &index,
        conf: &conf,
        lookup: &lookup,
        estimate: &est,
        equipment: &equipment,
        now,
        specific_cal: &spec_cal,
        global_cal: &glob_cal,
        specific_shift: &spec_shift,
        global_shift: &glob_shift,
        history: if history.is_null() { None } else { Some(&history) },
        history_hours: arg(9),
        include_unplanned: arg(10).as_bool().unwrap_or(true),
        run_mode: &run_mode,
        load_factor_model: if lf.is_null() { None } else { Some(&lf) },
        at: None,
    };
    match ex::expand_plan(&inp) {
        Ok(v) => json!([v, looked.into_inner()]),
        Err(_) => json!("Err"),
    }
}

fn schedule_placer_call(fun: &str, a: &[Value]) -> Value {
    use chrono::NaiveDateTime;
    use wavelog_core::schedule_calendar as sc;
    use wavelog_core::schedule_placer as pl;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let rows = |i: usize| -> Vec<sc::Row> {
        arg(i).as_array().cloned().unwrap_or_default().iter().map(|r| r.as_array().cloned().unwrap_or_default()).collect()
    };
    if fun == "finish_join_missing_note" {
        let entries = arg(0).as_array().cloned().unwrap_or_default();
        return pl::finish_join_missing_note(&entries).map_or(Value::Null, |s| json!(s));
    }
    let mut entries = arg(0).as_array().cloned().unwrap_or_default();
    let now = NaiveDateTime::parse_from_str(arg(5).as_str().unwrap_or(""), "%Y-%m-%dT%H:%M:%S").expect("試験表の時刻");
    let mins = arg(6);
    let est = |e: &Value| -> Value {
        let kind = e.get("kind").and_then(Value::as_str).unwrap_or("");
        let id = e.get("id").map_or(String::new(), |v| v.as_i64().map_or_else(|| v.to_string(), |n| n.to_string()));
        let m = if matches!(kind, "コメント" | "枠") { 0.0 } else { mins.get(&id).and_then(Value::as_f64).unwrap_or(30.0) };
        json!({"minutes": m, "source": "stub", "low": null, "high": null, "sigmaLog": null, "base": null, "factors": []})
    };
    match pl::place_all(&mut entries, now, &rows(1), &rows(2), &rows(3), &rows(4), &est) {
        Ok(p) => json!([entries, p.warnings, sc::iso(p.anchor), p.anchor_note, p.ongoing, p.days, p.grown]),
        Err(_) => json!("Err"),
    }
}

// ---- P5(b)（§9.685）: 測定の記録の索引と予定の行への配り方 ------------------------------------------------------------
fn schedule_actuals_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::schedule_actuals as sa;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let rows = || -> Vec<Value> { arg(0).as_array().cloned().unwrap_or_default() };
    let id_of = |v: Option<&Value>| v.map_or(Value::Null, |a| a.get("id").cloned().unwrap_or(Value::Null));
    match fun {
        "build_actual_index" => sa::index_json(&sa::build_actual_index(&rows())),
        "normalize_match_key" => json!(sa::normalize_match_key(&arg(0))),
        "record_finished" => json!(sa::record_finished(&arg(0))),
        "record_at" => json!(sa::record_at(&arg(0))),
        "record_end" => json!(sa::record_end(&arg(0))),
        "match_actual" => id_of(sa::match_actual(&sa::build_actual_index(&rows()), &arg(1), &arg(2), &arg(3))),
        "assign_actuals" => {
            let idx = sa::build_actual_index(&rows());
            let plans: Vec<(i64, sa::Key, String)> = arg(1)
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|p| {
                    let k = p[1].as_array().cloned().unwrap_or_default();
                    let t = |i: usize| k.get(i).and_then(Value::as_str).unwrap_or("").to_string();
                    (p[0].as_i64().unwrap_or(0), [t(0), t(1), t(2)], p[2].as_str().unwrap_or("").to_string())
                })
                .collect();
            let mut out: Vec<(i64, Value)> = sa::assign_actuals(&idx, &plans).into_iter().map(|(p, a)| (p, id_of(Some(a)))).collect();
            out.sort_by_key(|(p, _)| *p);
            json!(out.into_iter().map(|(p, id)| json!([p, id])).collect::<Vec<_>>())
        }
        _ => json!(format!("Rust に schedule_actuals.{fun} がありません")),
    }
}

// ---- P5(c)（§9.686）: 予定の行の状態と時刻の読み書き ---------------------------------------------------------------------
fn schedule_state_call(fun: &str, a: &[Value]) -> Value {
    use chrono::NaiveDateTime;
    use wavelog_core::schedule_state as ss;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let opt = |v: Option<Value>| v.unwrap_or(Value::Null);
    match fun {
        "parse_dt" => match arg(0) {
            Value::String(s) => match ss::parse_dt(&s) {
                Ok(None) => Value::Null,
                Ok(Some(t)) => json!(t.format("%Y-%m-%dT%H:%M:%S%.6f").to_string()),
                Err(_) => json!("err"),
            },
            Value::Null => Value::Null,
            _ => json!("err"),
        },
        "derive_state" => ss::derive_state(&arg(0), if arg(1).is_null() { None } else { Some(&a[1]) }),
        "saved_actual_source" => opt(ss::saved_actual_source(&arg(0))),
        "join_times" => opt(ss::join_times(&arg(0))),
        "manual_times" => opt(ss::manual_times(&arg(0))),
        "manual_payload" => {
            let now = NaiveDateTime::parse_from_str(arg(5).as_str().unwrap_or(""), "%Y-%m-%dT%H:%M:%S").expect("試験表の時刻");
            let text = |i: usize| arg(i).as_str().unwrap_or("").to_string();
            ss::manual_payload(&arg(0), &arg(1), &arg(2), &text(3), &text(4), now).unwrap_or_else(|e| json!(format!("Err: {e}")))
        }
        _ => json!(format!("Rust に schedule_state.{fun} がありません")),
    }
}

// ---- P5(d)（§9.687）: 計画外の実績の合成と「完了にならない理由」 ------------------------------------------------------------
fn schedule_unplanned_call(fun: &str, a: &[Value]) -> Value {
    use chrono::NaiveDateTime;
    use wavelog_core::{schedule_actuals as sa, schedule_unplanned as su};
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let rows = || -> Vec<Value> { arg(0).as_array().cloned().unwrap_or_default() };
    match fun {
        "unplanned_detail" => su::unplanned_detail(&arg(0)),
        "advance_note" => {
            let idx = sa::build_actual_index(&rows());
            su::advance_note(&arg(1), &arg(2), &su::lot_index(&idx)).unwrap_or(Value::Null)
        }
        "unplanned_entries" => {
            let idx = sa::build_actual_index(&rows());
            let matched: Vec<[String; 3]> = arg(2)
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|k| {
                    let t = |i: usize| k[i].as_str().unwrap_or("").to_string();
                    [t(0), t(1), t(2)]
                })
                .collect();
            let now = NaiveDateTime::parse_from_str(arg(3).as_str().unwrap_or(""), "%Y-%m-%dT%H:%M:%S%.f").expect("試験表の時刻");
            match su::unplanned_entries(&idx, &arg(1), &matched, now, &arg(4)) {
                Ok((r, d)) => json!([r, d]),
                Err(e) => json!(format!("Err: {e}")),
            }
        }
        _ => json!(format!("Rust に schedule_unplanned.{fun} がありません")),
    }
}

/// 小数を相対 1e-9 で比べる（対数・指数・合計の順序で最後の桁が変わり得る領域・`load_factor.rs`の頭を見る）。それ以外は完全に一致。
fn close(got: &Value, want: &Value) -> bool {
    match (got, want) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(a), Some(b)) => a == b || (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1e-12),
            _ => x == y,
        },
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(a, b)| close(a, b)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| close(v, w))),
        _ => got == want,
    }
}

/// 大きな答えの、最初に違う所（全部を並べると読めない）。
fn first_diff(got: &Value, want: &Value, at: &str) -> String {
    match (got, want) {
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => match x.iter().zip(y).position(|(a, b)| !close(a, b)) {
            Some(i) => first_diff(&x[i], &y[i], &format!("{at}[{i}]")),
            None => at.to_string(),
        },
        (Value::Object(x), Value::Object(y)) if x.len() == y.len() && x.keys().all(|k| y.contains_key(k)) => {
            match x.iter().find(|(k, v)| !close(v, &y[*k])) {
                Some((k, v)) => first_diff(v, &y[k], &format!("{at}.{k}")),
                None => at.to_string(),
            }
        }
        _ => format!("{at}: Rust {got} / Python {want}"),
    }
}

fn role_rows(v: &Value) -> Vec<Vec<Value>> {
    v.as_array().cloned().unwrap_or_default().iter().map(|x| x.as_array().cloned().unwrap_or_default()).collect()
}

// ---- P3（§9.680）: マスタ編集・表示列の編集の段の純粋な判定 ---------------------------------------------------------
fn edit_levels_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::edit_levels as el;
    use wavelog_core::roles;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let text = |i: usize| arg(i).as_str().unwrap_or("").to_string();
    let pair = |(ok, why): (bool, String)| json!([ok, why]);
    match fun {
        "normalize_master_edit" => json!(el::normalize_master_edit(&arg(0))),
        "master_edit_rank" => json!(el::master_edit_rank(&arg(0))),
        "master_edit_cap" => json!(el::master_edit_cap(&arg(0))),
        "master_edit_options" => json!(el::master_edit_options(&arg(0))),
        "master_edit_effective" => json!(el::master_edit_effective(&arg(0), &arg(1))),
        "master_edit_can" => json!(el::master_edit_can(&arg(0), &text(1), &arg(2))),
        "master_edit_capabilities" => el::master_edit_capabilities(&arg(0), &arg(1)),
        "master_edit_check" => pair(el::master_edit_check(&arg(0), &arg(1))),
        "master_write_scope" => json!(el::master_write_scope(&arg(0), &arg(1))),
        "master_write_check" => pair(el::master_write_check(&arg(0), &arg(1), &arg(2), &arg(3))),
        "normalize_column_edit" => json!(el::normalize_column_edit(&arg(0))),
        "column_edit_can" => json!(el::column_edit_can(&arg(0), &text(1))),
        "column_edit_capabilities" => el::column_edit_capabilities(&arg(0)),
        "column_edit_applies" => json!(el::column_edit_applies(&arg(0))),
        "column_edit_for_target" => el::column_edit_for_target(&arg(0), &arg(1)),
        "column_edit_check" => pair(el::column_edit_check(&arg(0), &arg(1), &arg(2))),
        "default_permission_flags" => roles::default_permission_flags(),
        "permission_flags_from_rows" => roles::permission_flags_from_rows(&role_rows(&arg(0)), &arg(1), &arg(2)),
        "has_admin_in_rows" => json!(roles::has_admin_in_rows(&role_rows(&arg(0)))),
        "identity_covers" => json!(roles::identity_covers(&arg(0), &arg(1), &arg(2), &arg(3))),
        "role_change_decide" => {
            let admin = arg(1).as_bool().unwrap_or(false);
            pair(roles::role_change_decide(&arg(0), || admin, (&arg(2), &arg(3)), &arg(4), &arg(5), (&arg(6), &arg(7), &arg(8))))
        }
        _ => json!(format!("Rust に edit_levels.{fun} がありません")),
    }
}

// ---- P3（§9.678）: 端末のモードと書込ガードの純粋な判定 ---------------------------------------------------------------
fn access_guard_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::access_calc as ac;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let flag = |i: usize| arg(i).as_bool().unwrap_or(false);
    match fun {
        "write_decision" => {
            let (method, ep, bp, mode, mr) = (arg(0), arg(1), arg(2), arg(3), arg(6));
            let (status, msg, rev) = ac::write_decision(
                method.as_str().unwrap_or(""),
                ep.as_str(),
                bp.as_str(),
                mode.as_str().unwrap_or(""),
                &arg(4),
                flag(5),
                mr.as_str(),
                flag(7),
            );
            json!([status, msg, rev])
        }
        "initial_mode" => json!(ac::initial_mode(flag(0), flag(1))),
        "allowed_modes" => {
            let mut m = ac::allowed_modes(flag(0), flag(1));
            m.sort();
            json!(m)
        }
        "usable_pc_name" => json!(ac::usable_pc_name(&arg(0))),
        "pick_pc_name" => {
            let c: Vec<(String, Value)> = arg(0)
                .as_array()
                .map(|a| a.iter().map(|p| (p[0].as_str().unwrap_or("").to_string(), p[1].clone())).collect())
                .unwrap_or_default();
            ac::pick_pc_name(&c)
        }
        "pc_name_stale" => {
            json!(ac::pc_name_stale(arg(0).as_str().unwrap_or(""), arg(1).as_str().unwrap_or(""), arg(2).as_str().unwrap_or("")))
        }
        "first_login_id" => json!(ac::first_login_id(arg(0).as_array().map(|v| v.as_slice()).unwrap_or(&[]))),
        _ => json!(format!("Rust に access_guard.{fun} がありません")),
    }
}

// ---- P3（§9.670）: 共有マスタの錠の純粋な判定 ---------------------------------------------------------------------------
fn master_lock_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::master_lock as ml;
    use wavelog_core::presence_files::parse_naive;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let now = parse_naive(arg(0).as_str().unwrap_or("")).unwrap();
    let lock = ml::read_lock(arg(1).as_str());
    let text = |i: usize| arg(i).as_str().unwrap_or("").to_string();
    match fun {
        "expired" => json!(ml::expired(lock.as_ref(), now)),
        "lock_status" => ml::lock_status(lock.as_ref(), now),
        "is_mine" => json!(ml::is_mine(lock.as_ref(), &text(2), &text(3))),
        "acquire" => match ml::can_acquire(lock.as_ref(), &text(2), &text(3), now) {
            Ok(()) => json!(["ok", ml::new_lock("T", &text(2), &text(3), now, arg(4).as_i64().unwrap_or(ml::LOCK_TTL_SEC_DEFAULT))]),
            Err((l, p, r)) => json!(["held", l, p, r]),
        },
        _ => json!(format!("Rust に master_lock.{fun} がありません")),
    }
}

// ---- P3（§9.671）: 共有マスタの取り込み・押し出しの純粋な判定 -------------------------------------------------------
fn master_sync_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::master_sync as ms;
    use wavelog_core::presence_files::parse_naive;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let found = |v: Value| v.as_bool();
    let now = |v: Value| parse_naive(v.as_str().unwrap_or("")).unwrap();
    match fun {
        "revision" => {
            // 表が無い・行が無い・値が空は0。字が読めないとき、厳密な読みは届かない扱い・緩い読みは0
            let text = match arg(0) {
                Value::Object(m) => m.get("v").and_then(Value::as_str).map(str::to_string),
                _ => return json!(0),
            };
            match ms::parse_revision(text.as_deref()) {
                Some(n) => json!(n),
                None if arg(1).as_bool().unwrap_or(false) => json!("unavailable"),
                None => json!(0),
            }
        }
        "pull" => match ms::pull_plan(arg(0).as_bool().unwrap_or(false), arg(1).as_i64().unwrap(), arg(2).as_i64().unwrap(), found(arg(3)))
        {
            ms::Pull::Copy => json!("copy"),
            ms::Pull::Skip => json!("skip"),
            ms::Pull::Unavailable => json!("unavailable"),
        },
        "settle" => {
            let pend = arg(0).as_object().cloned();
            match ms::settle_plan(pend.as_ref(), found(arg(1)), arg(2).as_i64()) {
                Err(_) => json!(["unavailable"]),
                Ok(ms::Settle::Nothing) => json!(["nothing", false, ""]),
                Ok(ms::Settle::Push) => json!(["push", true, ms::RESENT_NOTE]),
                Ok(ms::Settle::Aside) => json!(["aside", false, ms::aside_note("ASIDE")]),
            }
        }
        "mark" => {
            ms::pending_mark(arg(0).as_object(), arg(1).as_i64().unwrap(), now(json!("2026-12-08T13:00:45")), arg(2).as_str().unwrap_or(""))
        }
        "aside" => json!(ms::aside_name(now(arg(0)))),
        "bump" => {
            let (n, by, at) = ms::bump(arg(0).as_i64().unwrap(), arg(1).as_str().unwrap_or(""), now(arg(2)));
            json!([n, by, at])
        }
        _ => json!(format!("Rust に master_sync.{fun} がありません")),
    }
}

// ---- P3（§9.672）: 共有マスタの書込サイクル（ファイルの上）---------------------------------------------------------------
fn mc_make(path: &std::path::Path, spec: &Value) {
    if spec.is_null() {
        return;
    }
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    if spec["corrupt"].as_bool().unwrap_or(false) {
        std::fs::write(path, b"this is not a sqlite database".repeat(50)).unwrap();
        return;
    }
    let c = rusqlite::Connection::open(path).unwrap();
    c.execute("CREATE TABLE t (k TEXT PRIMARY KEY, v TEXT)", []).unwrap();
    for r in spec["rows"].as_array().cloned().unwrap_or_default() {
        c.execute("INSERT INTO t VALUES (?,?)", [r[0].as_str().unwrap(), r[1].as_str().unwrap()]).unwrap();
    }
    if spec["meta"].as_bool().unwrap_or(false) {
        c.execute("CREATE TABLE [共有メタ] ([キー] TEXT PRIMARY KEY, [値] TEXT)", []).unwrap();
        if let Some(rev) = spec["rev"].as_str() {
            c.execute("INSERT INTO [共有メタ] VALUES (?,?)", ["master_revision", rev]).unwrap();
        }
    }
}

fn mc_dump(path: &std::path::Path) -> Value {
    if !path.exists() {
        return Value::Null;
    }
    let Ok(c) = rusqlite::Connection::open(path) else { return json!("unreadable") };
    let names: Result<Vec<String>, _> = c
        .prepare("SELECT name FROM sqlite_master WHERE type='table'")
        .and_then(|mut s| s.query_map([], |r| r.get::<_, String>(0)).and_then(|it| it.collect()));
    let Ok(names) = names else { return json!("unreadable") };
    let rows = if names.iter().any(|n| n == "t") {
        let mut v: Vec<(String, Option<String>)> = c
            .prepare("SELECT k,v FROM t")
            .unwrap()
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))
            .unwrap()
            .map(|x| x.unwrap())
            .collect();
        v.sort();
        json!(v.into_iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>())
    } else {
        Value::Null
    };
    let meta = if names.iter().any(|n| n == "共有メタ") {
        let m: serde_json::Map<String, Value> = c
            .prepare("SELECT [キー],[値] FROM [共有メタ]")
            .unwrap()
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))
            .unwrap()
            .map(|x| x.unwrap())
            .map(|(k, v)| (k, json!(v)))
            .collect();
        Value::Object(m)
    } else {
        Value::Null
    };
    json!({"rows": rows, "meta": meta})
}

fn mc_files(dir: &std::path::Path, pat: impl Fn(&str) -> bool) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| pat(n)).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn master_cycle_call(scn: &Value) -> Value {
    use wavelog_core::master_cycle as mc;
    let root = temp_dir("mcycle");
    let (src, mirror) = (root.join("share").join("master.sqlite3"), root.join("work").join("master.local.sqlite3"));
    mc_make(&src, &scn["src"]);
    mc_make(&mirror, &scn["mirror"]);
    std::fs::create_dir_all(mirror.parent().unwrap()).unwrap();
    if let Some(l) = scn["lock"].as_str() {
        std::fs::create_dir_all(src.parent().unwrap()).unwrap();
        std::fs::write(src.parent().unwrap().join("master.lock.json"), l).unwrap();
    }
    let pend = mirror.with_file_name("master.local.sqlite3.unpushed.json");
    if !scn["pending"].is_null() {
        std::fs::write(&pend, scn["pending"].to_string()).unwrap();
    }
    let share = mc::Share { src: src.clone(), mirror: mirror.clone() };
    let env = mc::Env { now: mc::at("2026-12-08T13:00:45"), token: "T".into(), verify_delay: std::time::Duration::ZERO };
    let fail = |e: mc::Fail| match e {
        mc::Fail::Held { login, pc, remaining } => json!(["held", login, pc, remaining]),
        mc::Fail::Unavailable(_) => json!(["unavailable"]),
        mc::Fail::Other(_) => json!(["error"]),
    };
    let mut results = Vec::new();
    for op in scn["ops"].as_array().unwrap() {
        let s = |i: usize| op[i].as_str().unwrap_or("").to_string();
        results.push(match op[0].as_str().unwrap() {
            "pull" => share.pull(op[1].as_bool().unwrap(), &env.token).map_or_else(fail, |b| json!(b)),
            "push" => share.push(&env.token).map_or_else(fail, |()| json!(true)),
            "settle" => share.settle_pending(&env).map_or_else(fail, |(b, n)| json!([b, n])),
            "acquire" => share.acquire_lock(&s(1), &s(2), None, &env).map_or_else(fail, |t| json!(t)),
            _ => match mc::Cycle::begin(&share, &s(1), &s(2), &env) {
                Err(e) => fail(e),
                Ok(cyc) => {
                    if op[3].as_bool().unwrap() {
                        std::thread::sleep(std::time::Duration::from_millis(30));
                        let c = rusqlite::Connection::open(&mirror).unwrap();
                        c.execute("INSERT OR REPLACE INTO t VALUES (?,?)", ["cyc", "x"]).unwrap();
                    }
                    let notice = cyc.notice.clone();
                    match cyc.end(&s(4), &env) {
                        Ok(b) => json!([b, notice]),
                        Err(e) => fail(e),
                    }
                }
            },
        });
    }
    let lock = src.parent().unwrap().join("master.lock.json");
    let read =
        |p: &std::path::Path| std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).unwrap_or(Value::Null);
    let tmps: Vec<String> =
        [src.parent().unwrap(), mirror.parent().unwrap()].iter().flat_map(|d| mc_files(d, |n| n.ends_with(".tmp"))).collect();
    let out = json!([
        results,
        {"src": mc_dump(&src), "mirror": mc_dump(&mirror), "lock": read(&lock), "pending": read(&pend),
         "asides": mc_files(mirror.parent().unwrap(), |n| n.starts_with("master.unpushed.") && n.ends_with(".sqlite3")),
         "tmps": tmps}
    ]);
    std::fs::remove_dir_all(&root).ok();
    let work = serde_json::to_string(&mirror.parent().unwrap().to_string_lossy()).unwrap();
    // Windows の区切り（JSON では `\\`）は Python の表の書き方（`/`）にそろえる
    serde_json::from_str(&out.to_string().replace(&work[1..work.len() - 1], "<WORK>").replace("<WORK>\\\\", "<WORK>/")).unwrap()
}

// ---- P3（§9.675）: 在席の書く側 ------------------------------------------------------------------------------------------
/// 場面を一時の置き場へ作り、操作を順に通す。時刻は UTC で数える（表を作る端末の時差に左右されない）。
fn presence_write_call(scn: &Value) -> Value {
    use wavelog_core::presence_write as pw;
    let root = temp_dir("pwrite");
    for (name, text) in scn["files"].as_object().unwrap() {
        let p = root.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, text.as_str().unwrap()).unwrap();
    }
    let clock = |t: f64| pw::Clock {
        epoch: t,
        local: chrono::DateTime::from_timestamp(t.floor() as i64, ((t - t.floor()) * 1e9) as u32).unwrap().naive_utc(),
    };
    let mut w = pw::Writer::default();
    let mut results = Vec::new();
    for op in scn["ops"].as_array().unwrap() {
        let s = |i: usize| op[i].as_str().unwrap_or("").to_string();
        match op[0].as_str().unwrap() {
            "touch" => {
                let (login, pc, mode, role, view, ver, shell) = (s(2), s(3), s(4), s(5), s(6), s(8), s(9));
                let me = pw::Me { login: &login, pc: &pc, mode: &mode, role: &role, view: &view, version: &ver, shell: &shell };
                results.push(json!(w.touch(&root, &me, op[7].as_bool().unwrap(), &clock(op[1].as_f64().unwrap()))));
            }
            "leave" => {
                let (login, pc, ver, shell) = (s(2), s(3), s(4), s(5));
                let me = pw::Me { login: &login, pc: &pc, mode: "", role: "", view: "", version: &ver, shell: &shell };
                w.leave(&root, &me, &clock(op[1].as_f64().unwrap()));
                results.push(Value::Null);
            }
            "disconnect" => {
                results.push(json!(pw::disconnect(&root, &s(2), &s(3), &s(4), &s(5), &clock(op[1].as_f64().unwrap()))));
            }
            "clear" => {
                pw::clear_revocation(&root, &s(1));
                results.push(Value::Null);
            }
            _ => results.push(json!(pw::forget_history(&root, &s(1)))),
        }
    }
    let mut left = serde_json::Map::new();
    let mut stack = vec![root.clone()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            let rel = p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
            let v = std::fs::read_to_string(&p)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .unwrap_or_else(|| json!("unreadable"));
            left.insert(rel, v);
        }
    }
    std::fs::remove_dir_all(&root).ok();
    json!([results, left])
}

// ---- P3（§9.669）: 置き場の答えの純粋な判定 -----------------------------------------------------------------------------
fn storage_calc_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::storage_calc as sc;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    match fun {
        "kind_of" => json!(sc::kind_of(&wavelog_core::pyish::py_str_or_empty(&arg(0)))),
        "is_absolute" => json!(sc::is_absolute(&wavelog_core::pyish::py_str_or_empty(&arg(0)))),
        "validate_local_config" => {
            let pairs: Vec<(String, Value)> = arg(0)
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|p| (wavelog_core::pyish::py_str_or_empty(&p[0]), p[1].clone()))
                .collect();
            match sc::validate_local_config(&pairs, &penv) {
                Ok(m) => json!(["ok", m]),
                Err(e) => json!(["err", e]),
            }
        }
        "same_root" => json!(sc::same_root(&arg(0).as_array().cloned().unwrap_or_default())),
        _ => json!(format!("Rust に storage_calc.{fun} がありません")),
    }
}

// ---- P3（§9.665）: 端末の控えの書き込み（4つの POST）-------------------------------------------------------------------
/// 試験表の問いの本文の略記を実物へ: `{"$rep": [字, 回数]}` は字の繰り返し、並びの中の `{"$many": [前, 数, 更新時刻]}` は
/// 記録（時刻が null なら ID だけ）を数だけ並べる（`tests` の表は小さく保つ）。
fn expand(v: &Value) -> Value {
    match v {
        Value::Object(o) if o.len() == 1 && o.contains_key("$rep") => {
            let a = o["$rep"].as_array().unwrap();
            json!(a[0].as_str().unwrap().repeat(a[1].as_u64().unwrap() as usize))
        }
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), expand(x))).collect()),
        Value::Array(a) => {
            let mut out = Vec::new();
            for x in a {
                match x.as_object().filter(|o| o.len() == 1).and_then(|o| o.get("$many")) {
                    Some(m) => {
                        let (pre, n) = (m[0].as_str().unwrap(), m[1].as_u64().unwrap());
                        for i in 0..n {
                            let id = format!("{pre}{i:04}");
                            out.push(if m[2].is_null() { json!(id) } else { json!({"id": id, "updatedAt": m[2]}) });
                        }
                    }
                    None => out.push(expand(x)),
                }
            }
            Value::Array(out)
        }
        other => other.clone(),
    }
}

/// 場面（Python の生成の場面と同じ）: `[道, 本文, 見出し]` の列を流し、毎回の `[状態, 本文]` と最後の表の中身を並べる。時刻は `NOW` で固定。
fn terminal_scene(steps: &Value) -> Value {
    use wavelog_core::terminal;
    let d = temp_dir("terminal");
    let mut out = Vec::new();
    for st in steps.as_array().unwrap() {
        let body = match st[1].as_object().filter(|o| o.len() == 1).and_then(|o| o.get("$raw")) {
            Some(raw) => raw.as_str().unwrap().as_bytes().to_vec(),
            None => serde_json::to_vec(&expand(&st[1])).unwrap(),
        };
        let origin = st.get(2).and_then(|h| h["Origin"].as_str());
        let r = terminal::post_in(&d, st[0].as_str().unwrap(), &body, origin, "NOW");
        let mut v: Value = serde_json::from_slice(&r.body).unwrap_or_else(|_| json!({"html": true}));
        if let Some(items) = v["items"].as_array().filter(|a| a.len() > 20) {
            let ids: Vec<&str> = items.iter().map(|x| x["id"].as_str().unwrap()).collect();
            v = json!({"ok": v["ok"], "count": ids.len(), "ascending": ids.windows(2).all(|w| w[0] <= w[1])});
        }
        out.push(json!([r.status, v]));
    }
    let c = rusqlite::Connection::open(terminal::store_path(&d)).unwrap();
    let rows = |sql: &str, n: usize| -> Vec<Vec<Value>> {
        let mut st = c.prepare(sql).unwrap();
        st.query_map([], |r| {
            Ok((0..n)
                .map(|i| match r.get_ref(i).unwrap() {
                    rusqlite::types::ValueRef::Null => Value::Null,
                    rusqlite::types::ValueRef::Integer(x) => json!(x),
                    rusqlite::types::ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
                    _ => json!("?"),
                })
                .collect::<Vec<_>>())
        })
        .unwrap()
        .map(|x| x.unwrap())
        .collect()
    };
    let cut = |v: Value| match v.as_str() {
        Some(s) if s.chars().count() > 100 => json!(format!("<{}字>", s.chars().count())),
        _ => v,
    };
    let (mut records, mut many): (Vec<Vec<Value>>, Vec<Vec<Value>>) = (Vec::new(), Vec::new());
    for mut r in rows("SELECT [記録ID],[更新時刻ISO],[削除時刻ISO],[記録JSON],[控えた日時] FROM [端末の測定記録] ORDER BY [記録ID]", 5)
    {
        if let Some(j) = r[3].as_str() {
            r[3] = serde_json::from_str(j).unwrap();
        }
        if r[0].as_str().unwrap().starts_with("m0") {
            many.push(r)
        } else {
            records.push(r)
        }
    }
    records.push(vec![json!("m*"), json!(many.len()), many.first().map_or(Value::Null, |m| m[1].clone())]);
    let settings: Vec<Vec<Value>> = rows("SELECT [名前],[値],[通し番号] FROM [端末の設定] ORDER BY [名前]", 3)
        .into_iter()
        .map(|mut r| {
            r[1] = cut(r[1].clone());
            r
        })
        .collect();
    out.push(json!({
        "records": records,
        "settings": settings,
        "meta": rows("SELECT [名前],[値] FROM [端末の控えメタ] ORDER BY [名前]", 2),
        "origins": rows("SELECT [画面],[初めて],[最後],[送った記録],[送った設定] FROM [控えを使った画面] ORDER BY [画面]", 5),
    }));
    drop(c);
    std::fs::remove_dir_all(&d).ok();
    Value::Array(out)
}

// ---- P3 (c2b)（§9.663）: 写す係の結果の扱い -----------------------------------------------------------------------------
/// 場面（Python の `_c_scene` と同じ）: 元ファイルの操作・モード・間隔・確かめて写す／確かめるだけ、の列。毎回の要約を並べる。
fn scene(steps: &Value) -> Value {
    use wavelog_core::mirror_state::{self, Book, Cfg, Ctx, Level};
    let d = temp_dir("scene");
    let (cache, share) = (d.join("cache"), d.join("share"));
    std::fs::create_dir_all(&share).unwrap();
    let mut book = Book::default();
    let (mut clock, mut cfg) = (0.0, Cfg { auto: true, interval_sec: 60, enabled: true });
    let (mut targets, mut rtargets): (Vec<mirror_state::Target>, Vec<mirror_state::Target>) = (vec![], vec![]);
    let pairs = |v: &Value, share: &std::path::Path| -> Vec<mirror_state::Target> {
        v.as_array().unwrap().iter().map(|p| (p[0].as_str().unwrap().to_string(), share.join(p[1].as_str().unwrap()))).collect()
    };
    let mut out = Vec::new();
    for st in steps.as_array().unwrap() {
        let s = |i: usize| st[i].as_str().unwrap_or("").to_string();
        match s(0).as_str() {
            "put" => write_remote(&share.join(s(1)), &s(2), st[3].as_u64().unwrap()),
            "rm" | "unmark" => std::fs::remove_file(share.join(s(1))).unwrap(),
            "mark" => {
                std::fs::write(share.join(s(1)), b"m").unwrap();
                set_mtime(&share.join(s(1)), 1_700_000_000_000_000_000);
            }
            "advance" => clock += st[1].as_f64().unwrap(),
            "mode" => cfg.auto = s(1) == "auto",
            "interval" => cfg.interval_sec = st[1].as_i64().unwrap(),
            "clear" => book.clear_retry(),
            "enabled" => cfg.enabled = st[1].as_bool().unwrap(),
            "targets" => targets = pairs(&st[1], &share),
            "rtargets" => rtargets = pairs(&st[1], &share),
            "cycle" | "records" => {
                let clock_fn = || T0_CLOCK + clock;
                let (n, now) = if s(0) == "cycle" {
                    let rs = book.cycle(&cache, &targets, cfg, &clock_fn, &|_| {});
                    let n: Vec<Value> = rs
                        .iter()
                        .map(|r| {
                            let b = |k: &str| json!(r.get(k).and_then(Value::as_bool).unwrap_or(false));
                            json!([
                                r["key"],
                                b("updated"),
                                b("skipped"),
                                b("busy"),
                                b("unreachable"),
                                r.get("fails").cloned().unwrap_or(Value::Null),
                                r["reason"]
                            ])
                        })
                        .collect();
                    (json!(n), T0_CLOCK + clock)
                } else {
                    (json!(book.refresh_records(&cache, st[1].as_bool().unwrap(), &rtargets, cfg, &clock_fn, &|_| {})), T0_CLOCK + clock)
                };
                let logs: Vec<String> =
                    book.take_logs().into_iter().map(|(l, t)| format!("{}:{t}", if l == Level::Info { "I" } else { "W" })).collect();
                out.push(json!({"op": s(0), "n": n, "logs": logs, "wait": book.next_wait_sec(cfg), "retry": book.retry_at().map(|t| (t - now).round() as i64)}));
            }
            op => {
                let (key, remote, now) = (s(1), share.join(s(2)), T0_CLOCK + clock);
                let r = if op == "refresh" {
                    book.refresh_one(&cache, &key, &remote, st[3].as_bool(), Ctx { cfg, now }, &|_| {})
                } else {
                    book.check_one(&cache, &key, &remote, Ctx { cfg, now }, &|_| {})
                };
                let mut keys: Vec<String> = book.status().get(&key).map(|i| i.keys().cloned().collect()).unwrap_or_default();
                keys.sort();
                let get = |k: &str| r.get(k).cloned().unwrap_or(Value::Null);
                let flag = |k: &str| json!(get(k).as_bool().unwrap_or(false));
                let logs: Vec<String> =
                    book.take_logs().into_iter().map(|(l, t)| format!("{}:{t}", if l == Level::Info { "I" } else { "W" })).collect();
                out.push(json!({
                    "updated": flag("updated"), "skipped": flag("skipped"), "busy": flag("busy"), "unreachable": flag("unreachable"),
                    "error": get("error"), "reason": get("reason"), "newer": get("newer"), "fails": get("fails"), "note": get("note"),
                    "keys": keys, "logs": logs, "wait": book.next_wait_sec(cfg),
                    "retry": book.retry_at().map(|t| (t - now).round() as i64),
                }));
            }
        }
    }
    let root = d.to_string_lossy().into_owned();
    std::fs::remove_dir_all(&d).ok();
    unroot(&Value::Array(out), &root)
}

// ---- P3 手順 B の3つ目（§9.652）: マスタ DB を読む側 ---------------------------------------------------------------------
fn master_path_config(spec: &Value) -> Value {
    use rusqlite::Connection;
    let d = temp_dir("master");
    let p = d.join("m.sqlite3");
    let flag = |k: &str, dflt: bool| spec.get(k).and_then(Value::as_bool).unwrap_or(dflt);
    if flag("garbage", false) {
        std::fs::write(&p, b"not a database at all").unwrap();
    } else if flag("file", true) {
        let c = Connection::open(&p).unwrap();
        if flag("table", true) {
            c.execute_batch("CREATE TABLE [パス設定マスタ] ([設定キー] TEXT, [設定値] TEXT)").unwrap();
            for row in spec.get("rows").and_then(Value::as_array).cloned().unwrap_or_default() {
                let bind = |v: &Value| -> rusqlite::types::Value {
                    match v {
                        Value::Null => rusqlite::types::Value::Null,
                        Value::String(s) => rusqlite::types::Value::Text(s.clone()),
                        Value::Number(n) if n.is_i64() => rusqlite::types::Value::Integer(n.as_i64().unwrap()),
                        Value::Number(n) => rusqlite::types::Value::Real(n.as_f64().unwrap()),
                        _ => rusqlite::types::Value::Null,
                    }
                };
                // 列の型は TEXT なので、数は SQLite が文字へ直して入れる（Python も同じ）
                c.execute("INSERT INTO [パス設定マスタ] VALUES (?1,?2)", [bind(&row[0]), bind(&row[1])]).unwrap();
            }
        } else {
            c.execute_batch("CREATE TABLE [別の表] (x TEXT)").unwrap();
        }
    }
    let out = Value::Object(master::path_config_at(&p));
    std::fs::remove_dir_all(&d).ok();
    out
}

// ---- P3 手順 B の4a（§9.653）: データソース（`DBS`）を読む側 ---------------------------------------------------------------
fn source_from(v: &Value) -> datasource::Source {
    let t = |k: &str| v.get(k).map(pyish_text).unwrap_or_default();
    datasource::Source {
        id: Value::Null,
        key: t("key"),
        label: t("label"),
        rne: t("rne"),
        table: Some(t("table")).filter(|x| !x.is_empty()).unwrap_or_else(|| "仕掛".into()),
        output: t("output"),
        share: t("share"),
        preferred: t("preferred"),
        order: 0,
        active: true,
        purpose: t("purpose"),
        mode: t("mode"),
        listed: v.get("listed").is_none_or(|x| x.as_bool().unwrap_or_else(|| x.as_i64().unwrap_or(1) != 0)),
        match_keys: String::new(),
        file_pattern: t("filePattern"),
    }
}

fn pyish_text(v: &Value) -> String {
    v.as_str().map(str::to_string).unwrap_or_default()
}

fn datasource_call(fun: &str, a: &[Value]) -> Result<Value, String> {
    use std::path::Path;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let ctx = |local: bool| datasource::Ctx { db_dir: Path::new("/db"), sika_dir: Path::new("/sika"), sikalot_local: local };
    Ok(match fun {
        "data_source_rows" => {
            use rusqlite::Connection;
            let spec = arg(0);
            let d = temp_dir("datasource");
            let c = Connection::open(d.join("m.sqlite3")).unwrap();
            let cols = spec["cols"].as_str().unwrap_or("none");
            if cols != "none" {
                let mut names = vec![
                    "ソースID",
                    "キー",
                    "表示名",
                    "RNEファイル",
                    "抽出テーブル",
                    "出力ファイル",
                    "共有パス",
                    "既定テーブル",
                    "表示順",
                    "有効",
                ];
                if cols == "full" {
                    names.extend(["役割", "読み方", "一覧表示", "突合キー", "ファイル名の型"]);
                }
                c.execute_batch(&format!(
                    "CREATE TABLE [データソースマスタ] ({})",
                    names.iter().map(|n| format!("[{n}]")).collect::<Vec<_>>().join(",")
                ))
                .unwrap();
                for row in spec["rows"].as_array().cloned().unwrap_or_default() {
                    let vals: Vec<rusqlite::types::Value> = row
                        .as_array()
                        .unwrap()
                        .iter()
                        .take(names.len())
                        .map(|v| match v {
                            Value::Null => rusqlite::types::Value::Null,
                            Value::String(s) => rusqlite::types::Value::Text(s.clone()),
                            Value::Bool(b) => rusqlite::types::Value::Integer(i64::from(*b)),
                            Value::Number(n) if n.is_i64() => rusqlite::types::Value::Integer(n.as_i64().unwrap()),
                            Value::Number(n) => rusqlite::types::Value::Real(n.as_f64().unwrap()),
                            _ => rusqlite::types::Value::Null,
                        })
                        .collect();
                    let ph = vec!["?"; names.len()].join(",");
                    c.execute(&format!("INSERT INTO [データソースマスタ] VALUES ({ph})"), rusqlite::params_from_iter(vals)).unwrap();
                }
            }
            let out = match datasource::data_source_rows(&c, arg(1).as_bool().unwrap_or(false)) {
                Ok(rows) => Value::Array(rows.iter().map(datasource::Source::to_json).collect()),
                Err(_) => json!({"error": "ValueError"}),
            };
            drop(c);
            std::fs::remove_dir_all(&d).ok();
            out
        }
        "source_path" => {
            let s = source_from(&arg(0));
            let cfg = arg(1).as_object().cloned().unwrap_or_default();
            let c = ctx(arg(2).as_bool().unwrap_or(false));
            json!([datasource::source_path(&s, &cfg, &c).to_string_lossy(), datasource::source_read_mode(&s, &cfg, &c)])
        }
        "dbs_entry" => {
            let s = source_from(&arg(0));
            datasource::dbs_entry(&s, &Map::new(), &ctx(false))
        }
        _ => return Err(format!("Rust に datasource.{fun} がありません")),
    })
}

// ---- P3 手順B（4b・§9.654）: 表の名前と列の名前 ------------------------------------------------------------------------
fn tables_call(fun: &str, a: &[Value]) -> Result<Value, String> {
    use wavelog_core::tables;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    Ok(match fun {
        "equipment_of_file" => json!(tables::equipment_of_file(arg(0).as_str().unwrap_or(""), arg(1).as_str().unwrap_or(""))),
        "normalize_file_pattern" => json!(datasource::normalize_file_pattern(arg(0).as_str().unwrap_or(""))),
        "norm_name" => json!(tables::norm_name(&wavelog_core::pyish::py_str_or_empty(&arg(0)))),
        "scan_pattern_folder" => {
            let d = temp_dir("tables-scan");
            for n in arg(1).as_array().cloned().unwrap_or_default() {
                let n = n.as_str().unwrap_or("");
                match n.strip_suffix('/') {
                    Some(dir) => std::fs::create_dir_all(d.join(dir)).unwrap(),
                    None => std::fs::write(d.join(n), b"").unwrap(),
                }
            }
            let mut v: Vec<Value> = tables::scan_pattern_folder(&d, arg(0).as_str().unwrap_or(""))
                .into_iter()
                .map(|(_, e, p)| json!([e, p.file_name().unwrap().to_string_lossy()]))
                .collect();
            v.sort_by_key(|x| x.to_string());
            json!(v)
        }
        "scenario" => tables_scenario(&arg(0)),
        _ => return Err(format!("Rust に tables.{fun} がありません")),
    })
}

/// 試験表の「DB の中身」（`{表名: {cols, rows}}`）から、読む場所（`Cf`）を作る。`cfgerr` があれば失敗を返す。
fn scenario_cf(spec: &Value, d: &std::path::Path) -> Result<wavelog_core::tables::Cf, wavelog_core::tables::Fail> {
    use rusqlite::{params_from_iter, types::Value as Sv, Connection};
    use wavelog_core::tables::{self, Cf, Fail};
    let path = d.join("x.sqlite3");
    match spec["file"].as_str().unwrap_or("db") {
        "db" => {
            let c = Connection::open(&path).unwrap();
            for (name, t) in spec["db"].as_object().cloned().unwrap_or_default() {
                let cols: Vec<String> = t["cols"].as_array().unwrap().iter().map(|c| format!("[{}]", c.as_str().unwrap())).collect();
                c.execute_batch(&format!("CREATE TABLE [{name}] ({})", cols.join(","))).unwrap();
                for r in t["rows"].as_array().unwrap() {
                    let vals: Vec<Sv> = r
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| match v {
                            Value::Null => Sv::Null,
                            Value::Number(n) if n.is_i64() => Sv::Integer(n.as_i64().unwrap()),
                            Value::Number(n) => Sv::Real(n.as_f64().unwrap()),
                            other => Sv::Text(other.as_str().unwrap().to_string()),
                        })
                        .collect();
                    c.execute(&format!("INSERT INTO [{name}] VALUES ({})", vec!["?"; cols.len()].join(",")), params_from_iter(vals))
                        .unwrap();
                }
            }
        }
        "text" => std::fs::write(&path, "これはDBではありません".repeat(30)).unwrap(),
        _ => {}
    }
    match spec["cfgerr"].as_array() {
        Some(e) => {
            let msg = e[1].as_str().unwrap().to_string();
            Err(match e[0].as_str().unwrap() {
                "copying" => Fail { status: 503, copying: true, msg, hint: String::new() },
                "notfound" => Fail { status: 500, copying: false, msg, hint: tables::HINT_NOT_FOUND.into() },
                _ => Fail { status: 500, copying: false, msg, hint: String::new() },
            })
        }
        None => Ok(Cf { path: path.clone(), preferred: spec["preferred"].as_str().unwrap_or("").to_string() }),
    }
}

fn tables_scenario(spec: &Value) -> Value {
    use wavelog_core::tables::{self, Cf, Fail, PatternView};
    let d = temp_dir("tables");
    let cf: Result<Cf, Fail> = scenario_cf(spec, &d);
    let q = |k: &str| spec["q"][k].as_str().unwrap_or("").to_string();
    let (status, body) = if spec["route"] == "tables" {
        tables::tables_doc(&q("db"), cf)
    } else {
        let pat = spec.get("pat").filter(|p| !p.is_null());
        let view = pat.map(|p| {
            let mut files: Vec<String> = p["equips"].as_array().unwrap().iter().map(|e| e.as_str().unwrap().to_string()).collect();
            files.sort();
            PatternView {
                files,
                none_text: format!("フォルダ「/f」に、型「{}」に合うファイルがありません。", p["pattern"].as_str().unwrap()),
            }
        });
        let known: Vec<String> = pat
            .map(|p| p["known"].as_array().unwrap().iter().map(wavelog_core::textnorm::normalize_equipment_name).collect())
            .unwrap_or_default();
        let miss = pat.map(|p| p["miss"].as_str().unwrap().to_string()).unwrap_or_default();
        let resolve = |eq: &str| -> Result<Cf, Fail> {
            if pat.is_some() && !known.contains(&wavelog_core::textnorm::normalize_equipment_name(&json!(eq))) {
                return Err(Fail { status: 500, copying: false, msg: miss.clone(), hint: String::new() });
            }
            cf.clone()
        };
        tables::columns_doc(&q("table"), &q("equipment"), q("samples") == "1", view.as_ref(), &resolve, &q("db"))
    };
    let root = d.to_string_lossy().into_owned();
    let text = json!([status, body]).to_string().replace(&root.replace('\\', "\\\\"), "<ROOT>");
    serde_json::from_str(&text).unwrap()
}

/// 問い合わせの字（`k=v&…`・値は %XX で包む）。
fn query_text(q: &Value) -> String {
    let enc = |s: &str| {
        s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>()
    };
    q.as_object()
        .map(|m| m.iter().map(|(k, v)| format!("{}={}", enc(k), enc(v.as_str().unwrap_or("")))).collect::<Vec<_>>().join("&"))
        .unwrap_or_default()
}

fn tabledata_scenario(spec: &Value) -> Value {
    use wavelog_core::tabledata;
    let d = temp_dir("tabledata");
    let cf = scenario_cf(spec, &d);
    let r = tabledata::slicer_with(&query_text(&spec["q"]), &|_| cf.clone());
    let body: Value = serde_json::from_slice(&r.body).unwrap();
    let root = d.to_string_lossy().into_owned();
    let text = json!([r.status, body]).to_string().replace(&root.replace('\\', "\\\\"), "<ROOT>");
    serde_json::from_str(&text).unwrap()
}

fn conf_json(c: &wavelog_core::lot_identity::Conf) -> Value {
    json!([c.keys, c.pass, c.is_default])
}

// ---------------------------------------------------------------- クエリ結合（§9.658）
struct Scn {
    dbs: Map<String, Value>,
    dir: PathBuf,
    work: Option<String>,
    quality: Option<String>,
    off: Option<String>,
}

impl Scn {
    fn path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.sqlite3"))
    }
    fn e(&self, key: &str) -> Option<&Value> {
        self.dbs.get(key)
    }
}

impl wavelog_core::query_join::Sources for Scn {
    fn entry(&self, key: &str) -> Option<wavelog_core::query_join::Entry> {
        let e = self.e(key)?;
        Some(wavelog_core::query_join::Entry {
            label: e.get("label").and_then(Value::as_str).unwrap_or("").to_string(),
            pattern: e.get("pattern").and_then(Value::as_bool).unwrap_or(false),
        })
    }
    fn cfg(&self, key: &str) -> Result<wavelog_core::tables::Cf, wavelog_core::tables::Fail> {
        match self.e(key).and_then(|e| e.get("cfgerr")) {
            Some(Value::String(_)) => {
                return Err(wavelog_core::tables::Fail { status: 503, copying: true, msg: "写し中です".into(), hint: String::new() })
            }
            Some(Value::Bool(true)) => {
                return Err(wavelog_core::tables::Fail { status: 500, copying: false, msg: "読めない".into(), hint: String::new() })
            }
            _ => {}
        }
        Ok(self.raw_cf(key).unwrap())
    }
    fn raw_cf(&self, key: &str) -> Option<wavelog_core::tables::Cf> {
        let e = self.e(key)?;
        Some(wavelog_core::tables::Cf {
            path: self.path(key),
            preferred: e.get("preferred").and_then(Value::as_str).unwrap_or("").to_string(),
        })
    }
    fn work_key(&self) -> Option<String> {
        self.work.clone()
    }
    fn quality_key(&self) -> Option<String> {
        self.quality.clone()
    }
    fn master_path(&self) -> PathBuf {
        self.dir.join("master.sqlite3")
    }
    fn path_config(&self, key: &str) -> Option<String> {
        if key == "builtin_quality_join" {
            self.off.clone()
        } else {
            None
        }
    }
    fn source_kind(&self, key: &str) -> &'static str {
        let b = |k: &str, d: bool| self.e(key).and_then(|e| e.get(k)).and_then(Value::as_bool).unwrap_or(d);
        if b("mirrored", false) {
            "mirror"
        } else if b("readonly", true) {
            "share"
        } else {
            "local"
        }
    }
}

fn sql_value(v: &Value) -> rusqlite::types::Value {
    use rusqlite::types::Value as Sv;
    match v {
        Value::Null => Sv::Null,
        Value::Number(n) if n.is_i64() => Sv::Integer(n.as_i64().unwrap()),
        Value::Number(n) => Sv::Real(n.as_f64().unwrap()),
        other => Sv::Text(other.as_str().unwrap().to_string()),
    }
}

fn write_tables(path: &std::path::Path, tables: &Value) {
    let c = rusqlite::Connection::open(path).unwrap();
    c.execute_batch("PRAGMA synchronous=OFF").unwrap();
    for (name, t) in tables.as_object().cloned().unwrap_or_default() {
        let cols: Vec<String> = t["cols"].as_array().unwrap().iter().map(|c| format!("[{}]", c.as_str().unwrap())).collect();
        c.execute_batch(&format!("CREATE TABLE [{name}] ({})", cols.join(","))).unwrap();
        for r in t["rows"].as_array().unwrap() {
            let vals: Vec<_> = r.as_array().unwrap().iter().map(sql_value).collect();
            c.execute(&format!("INSERT INTO [{name}] VALUES ({})", vec!["?"; cols.len()].join(",")), rusqlite::params_from_iter(vals))
                .unwrap();
        }
    }
}

fn query_join_scn(spec: &Value) -> Scn {
    let dir = temp_dir("qjoin");
    let dbs = spec["dbs"].as_object().cloned().unwrap_or_default();
    for (key, e) in &dbs {
        if !e["tables"].is_null() {
            write_tables(&dir.join(format!("{key}.sqlite3")), &e["tables"]);
        }
    }
    let c = rusqlite::Connection::open(dir.join("master.sqlite3")).unwrap();
    let ms = &spec["master"];
    if ms.is_object() && ms.get("table").and_then(Value::as_bool).unwrap_or(true) {
        const BASE: [&str; 12] = [
            "結合ID",
            "結合名",
            "対象データソース",
            "対象テーブル",
            "相手データソース",
            "相手テーブル",
            "突合キーJSON",
            "取り込む列JSON",
            "接頭辞",
            "複数一致",
            "表示順",
            "有効",
        ];
        const EXTRA: [&str; 7] = ["結合方法", "用途", "完了日時列", "スケジュール除外", "開始日時列", "完了の条件", "持ち帰る値"];
        let mut cols: Vec<&str> = BASE.to_vec();
        if ms.get("extra").and_then(Value::as_bool).unwrap_or(true) {
            cols.extend(EXTRA);
        }
        c.execute_batch(&format!(
            "CREATE TABLE [クエリ結合マスタ] ({})",
            cols.iter().map(|x| format!("[{x}]")).collect::<Vec<_>>().join(",")
        ))
        .unwrap();
        for r in ms["rows"].as_array().unwrap() {
            let use_: Vec<&&str> = cols.iter().filter(|x| r.get(**x).is_some()).collect();
            let vals: Vec<_> = use_.iter().map(|x| sql_value(&r[**x])).collect();
            c.execute(
                &format!(
                    "INSERT INTO [クエリ結合マスタ] ({}) VALUES ({})",
                    use_.iter().map(|x| format!("[{x}]")).collect::<Vec<_>>().join(","),
                    vec!["?"; use_.len()].join(",")
                ),
                rusqlite::params_from_iter(vals),
            )
            .unwrap();
        }
    }
    drop(c);
    if spec["rules"].is_array() {
        make_rule_master(&dir.join("master.sqlite3"), &spec["rules"]);
    }
    let text = |k: &str| spec.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
    Scn { dbs, dir, work: text("work"), quality: text("quality"), off: spec.get("off").and_then(Value::as_str).map(str::to_string) }
}

fn tableget_call(spec: &Value, query: &Value) -> Value {
    use wavelog_core::{display_rules, lot_identity, tableview};
    let scn = query_join_scn(spec);
    let qs: String = query
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| format!("{}={}", urlenc(k), urlenc(v.as_str().unwrap())))
        .collect::<Vec<_>>()
        .join("&");
    let master = scn.dir.join("master.sqlite3");
    let rules = || -> Result<wavelog_core::tabledata::RuleBook, String> {
        let c = rusqlite::Connection::open(&master).map_err(|e| e.to_string())?;
        display_rules::read(&c).map_err(|e| e.to_string())
    };
    let conf = spec["lotconf"].clone();
    let identity = || lot_identity::parse(&conf);
    let fail = spec["infofail"].as_bool().unwrap_or(false);
    let info = |k: &str, p: &std::path::Path| -> Option<Value> {
        (!fail).then(|| json!({"key": k, "file": p.file_name().unwrap().to_string_lossy()}))
    };
    let v = tableview::View { src: &scn, identity: &identity, source_info: &info, rules: &rules };
    let r = tableview::table_with(&qs, &v);
    let mut body: Value = serde_json::from_slice(&r.body).unwrap();
    if let Some(t) = body.get_mut("timing").and_then(Value::as_object_mut) {
        for (k, x) in t.iter_mut() {
            if !["source", "rows", "columns"].contains(&k.as_str()) {
                *x = json!(0);
            }
        }
    }
    let header = r.header("Server-Timing").map(|h| json!(h.split(',').map(|x| x.split(';').next().unwrap()).collect::<Vec<_>>()));
    json!({"status": r.status, "body": body, "header": header.unwrap_or(Value::Null)})
}

fn urlenc(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn query_join_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::query_join as q;
    let scn = query_join_scn(&a[0]);
    let flag = |i: usize| a.get(i).and_then(Value::as_bool).unwrap_or(false);
    let text = |i: usize| a.get(i).and_then(Value::as_str).unwrap_or("").to_string();
    match fun {
        "query_joins" => match wavelog_core::tables::open_ro(&wavelog_core::query_join::Sources::master_path(&scn))
            .map_err(|f| f.msg)
            .and_then(|c| q::query_joins(&c, flag(1)))
        {
            Ok(v) => json!(v),
            Err(_) => json!({"error": true}),
        },
        "definitions" => json!(q::definitions_for(&scn, &text(1), &text(2), flag(3), flag(4))),
        _ => {
            let cols: Vec<String> = a[3].as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_string()).collect();
            let rows: Vec<q::Row> = a[4].as_array().unwrap().iter().map(|r| r.as_object().unwrap().clone()).collect();
            let defs: Vec<Value> = match &a[5] {
                Value::Object(o) => {
                    let f = o["for"].as_array().unwrap();
                    q::definitions_for(
                        &scn,
                        f[0].as_str().unwrap(),
                        f[1].as_str().unwrap(),
                        f[2].as_bool().unwrap(),
                        f[3].as_bool().unwrap(),
                    )
                }
                other => other.as_array().unwrap().clone(),
            };
            let (c, r, infos) = q::apply_joins(&scn, &text(1), &text(2), cols, rows, &defs);
            let summary = q::summarize(&infos);
            json!({"columns": c, "rows": r, "infos": infos, "summary": summary, "defs": defs})
        }
    }
}

fn lot_identity_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::lot_identity as li;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    match fun {
        "parse" => conf_json(&li::parse(&arg(0))),
        "key_of" => json!(li::key_of(arg(0).as_object().unwrap(), &li::parse(&arg(1)))),
        _ => {
            use rusqlite::{params_from_iter, types::Value as Sv, Connection};
            let spec = arg(0);
            let d = temp_dir("lotid");
            let p = d.join("m.sqlite3");
            let flag = |k: &str, dflt: bool| spec.get(k).and_then(Value::as_bool).unwrap_or(dflt);
            if flag("garbage", false) {
                std::fs::write(&p, b"not a database at all").unwrap();
            } else if flag("file", true) {
                let c = Connection::open(&p).unwrap();
                if flag("table", true) {
                    let col = flag("col", true);
                    c.execute_batch(&format!(
                        "CREATE TABLE [データソースマスタ] ([役割] TEXT, [有効] INTEGER{})",
                        if col { ", [ロット識別JSON]" } else { "" }
                    ))
                    .unwrap();
                    for r in spec["rows"].as_array().cloned().unwrap_or_default() {
                        let vals: Vec<Sv> = r
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|v| match v {
                                Value::Null => Sv::Null,
                                Value::Number(n) if n.is_i64() => Sv::Integer(n.as_i64().unwrap()),
                                Value::Number(n) => Sv::Real(n.as_f64().unwrap()),
                                other => Sv::Text(other.as_str().unwrap().to_string()),
                            })
                            .collect();
                        c.execute(
                            &format!("INSERT INTO [データソースマスタ] VALUES (?,?{})", if col { ",?" } else { "" }),
                            params_from_iter(vals),
                        )
                        .unwrap();
                    }
                } else {
                    c.execute_batch("CREATE TABLE [別の表] (x TEXT)").unwrap();
                }
            }
            conf_json(&li::read(&p))
        }
    }
}

fn sv_of(v: &Value) -> rusqlite::types::Value {
    use rusqlite::types::Value as Sv;
    match v {
        Value::Null => Sv::Null,
        Value::Number(n) if n.is_i64() => Sv::Integer(n.as_i64().unwrap()),
        Value::Number(n) => Sv::Real(n.as_f64().unwrap()),
        other => Sv::Text(other.as_str().unwrap().to_string()),
    }
}

/// 表示ルールマスタを作る（`rules` が null なら表そのものを作らない）。
fn make_rule_master(path: &std::path::Path, rules: &Value) {
    let c = rusqlite::Connection::open(path).unwrap();
    if let Some(rows) = rules.as_array() {
        c.execute_batch("CREATE TABLE [表示ルールマスタ] ([ID] INTEGER PRIMARY KEY AUTOINCREMENT, [ルール名] TEXT, [表示順] INTEGER, [条件JSON] TEXT, [表示値] TEXT, [色] TEXT)").unwrap();
        for r in rows {
            let vals: Vec<_> = r.as_array().unwrap().iter().map(sv_of).collect();
            c.execute(
                "INSERT INTO [表示ルールマスタ] ([ルール名],[表示順],[条件JSON],[表示値],[色]) VALUES (?,?,?,?,?)",
                rusqlite::params_from_iter(vals),
            )
            .unwrap();
        }
    }
}

fn tablesort_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::{display_rules, tabledata};
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    match fun {
        "normalize_conditions" => json!(display_rules::normalize_conditions(&arg(0), 0)),
        "display_rules" => {
            let d = temp_dir("rules");
            let p = d.join("m.sqlite3");
            make_rule_master(&p, &arg(0)["rules"]);
            let c = rusqlite::Connection::open(&p).unwrap();
            json!(display_rules::read(&c).unwrap())
        }
        _ => {
            let spec = arg(0);
            let d = temp_dir("tablesort");
            let (p, m) = (d.join("x.sqlite3"), d.join("m.sqlite3"));
            let mut sp = spec.clone();
            sp["file"] = json!("db");
            let cf = scenario_cf(&sp, &d).unwrap();
            assert_eq!(cf.path, p);
            make_rule_master(&m, &spec["rules"]);
            let args = &spec["args"];
            let g = |k: &str| args[k].as_str().unwrap_or("").to_string();
            let c = tabledata::open_fn(&cf).unwrap();
            let t = spec["table"].as_str().unwrap();
            let cs = tabledata::cols_of(&c, t).unwrap();
            let (where_, params) = tabledata::table_where(&cs, &g("search"), &g("filters"));
            let (order, keys) = tabledata::table_order(&cs, &g("sorts"), &g("sort"), &g("sort_dir"));
            let num = |k: &str, dflt: usize| args[k].as_u64().map_or(dflt, |n| n as usize);
            let rules = || -> Result<tabledata::RuleBook, String> {
                let mc = rusqlite::Connection::open(&m).map_err(|e| e.to_string())?;
                display_rules::read(&mc).map_err(|e| e.to_string())
            };
            let mut out = json!({"order": order});
            match tabledata::fetch_custom_sorted(&c, t, &cs, &where_, &params, &keys, num("size", 5), num("start", 0), &rules) {
                Ok(rows) => out["rows"] = json!(rows),
                Err(e) => out["error"] = json!(e.msg),
            }
            out["keys"] = json!(keys);
            out
        }
    }
}

/// `POST /api/table/export-xlsx`（§9.660）。印は固定の字。zip は**本物を読み戻して**（中央ディレクトリ・検査値）部品の字にする。
fn xlsxexport_call(spec: &Value) -> Value {
    use std::io::Read;
    let body = serde_json::to_vec(&spec["json"]).unwrap();
    let r = wavelog_core::xlsx::export_with(&body, "STAMP");
    if r.status != 200 {
        return json!({"status": r.status, "json": serde_json::from_slice::<Value>(&r.body).unwrap()});
    }
    let d = &r.body;
    let u16at = |o: usize| u16::from_le_bytes([d[o], d[o + 1]]) as usize;
    let u32at = |o: usize| u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
    assert_eq!(u32at(d.len() - 22), 0x0605_4b50, "終わりの印");
    let (n, mut at) = (u16at(d.len() - 12), u32at(d.len() - 6) as usize);
    let mut parts = Map::new();
    for _ in 0..n {
        assert_eq!(u32at(at), 0x0201_4b50, "中央ディレクトリの印");
        let (crc, csize, usize_, nl, el, cl, lo) = (
            u32at(at + 16),
            u32at(at + 20) as usize,
            u32at(at + 24) as usize,
            u16at(at + 28),
            u16at(at + 30),
            u16at(at + 32),
            u32at(at + 42) as usize,
        );
        let name = String::from_utf8(d[at + 46..at + 46 + nl].to_vec()).unwrap();
        assert_eq!(u32at(lo), 0x0403_4b50, "ローカルヘッダの印");
        let start = lo + 30 + u16at(lo + 26) + u16at(lo + 28);
        let mut text = Vec::new();
        flate2::read::DeflateDecoder::new(&d[start..start + csize]).read_to_end(&mut text).unwrap();
        assert_eq!(text.len(), usize_, "{name} の大きさ");
        assert_eq!(crc32fast::hash(&text), crc, "{name} の検査値");
        parts.insert(name, Value::String(String::from_utf8(text).unwrap()));
        at += 46 + nl + el + cl;
    }
    json!({"status": 200, "type": r.header("Content-Type"), "disposition": r.header("Content-Disposition"), "parts": parts})
}

fn schedule_settle_call(fun: &str, a: &[Value]) -> Value {
    use chrono::NaiveDateTime;
    use wavelog_core::schedule_settle as se;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let mut entries: Vec<Value> = arg(0).as_array().cloned().unwrap_or_default();
    let mins = if fun == "strict_between" { json!({}) } else { arg(if fun == "strict_allocate" { 4 } else { 2 }) };
    let minutes_of = |e: &Value| -> f64 {
        let id = match &e["id"] {
            Value::String(s) => s.clone(),
            v => v.to_string(),
        };
        mins.get(&id).and_then(Value::as_f64).unwrap_or(0.0)
    };
    let time = |v: &Value| {
        NaiveDateTime::parse_from_str(v.as_str().unwrap_or(""), "%Y-%m-%dT%H:%M")
            .or_else(|_| NaiveDateTime::parse_from_str(v.as_str().unwrap_or(""), "%Y-%m-%dT%H:%M:%S"))
            .expect("試験表の時刻")
    };
    let planned = |es: &[Value]| -> Vec<usize> {
        (0..es.len())
            .filter(|&i| !wavelog_core::pyish::truthy(&es[i]["unplanned"]) && es[i].get("parentId").is_none_or(Value::is_null))
            .collect()
    };
    let iso = |t: Option<NaiveDateTime>| t.map_or(Value::Null, |t| json!(t.format("%Y-%m-%dT%H:%M").to_string()));
    match fun {
        "settle_rows" => match se::settle_rows(&mut entries, time(&arg(1)), &minutes_of, None) {
            Ok(()) => json!(entries),
            Err(_) => json!("Err"),
        },
        "settle_passed_stops" => {
            se::settle_passed_stops(&mut entries, time(&arg(1)), &minutes_of);
            json!(entries)
        }
        "settle_stop_times" => {
            se::settle_stop_times(&mut entries, &minutes_of, None);
            json!(entries)
        }
        "settle_started_stops" => {
            se::settle_started_stops(&mut entries, time(&arg(1)), &minutes_of, arg(3).as_bool().unwrap_or(true), None);
            json!(entries)
        }
        "times_prompts" => match se::times_prompts(&mut entries, &minutes_of) {
            Ok(()) => json!(entries),
            Err(_) => json!("Err"),
        },
        "strict_between" => {
            let pl = planned(&entries);
            let target = pl.iter().position(|&i| i == arg(1).as_u64().unwrap_or(0) as usize).expect("予定の中");
            let (prev, stops, pe) = se::strict_between(&entries, &pl, target);
            json!([prev.map(|p| entries[p]["id"].clone()), stops.iter().map(|&i| entries[i]["id"].clone()).collect::<Vec<_>>(), iso(pe)])
        }
        "strict_allocate" => {
            let idxs: Vec<usize> =
                arg(1).as_array().cloned().unwrap_or_default().iter().map(|v| v.as_u64().unwrap_or(0) as usize).collect();
            let pe = if arg(2).is_null() { None } else { Some(time(&arg(2))) };
            let (out, from) = se::strict_allocate(&entries, &idxs, pe, time(&arg(3)), &minutes_of);
            json!([out, from])
        }
        _ => json!(format!("Rust に schedule_settle.{fun} がありません")),
    }
}

fn schedule_view_call(fun: &str, a: &[Value]) -> Value {
    use chrono::NaiveDateTime;
    use wavelog_core::schedule_view as sv;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let list = |i: usize| -> Vec<Value> { arg(i).as_array().cloned().unwrap_or_default() };
    let rows = |i: usize| -> Vec<Vec<Value>> { list(i).iter().map(|r| r.as_array().cloned().unwrap_or_default()).collect() };
    let now = |i: usize| NaiveDateTime::parse_from_str(arg(i).as_str().unwrap_or(""), "%Y-%m-%dT%H:%M:%S").expect("試験表の時刻");
    match fun {
        "record_key" => sv::record_key(&arg(0), &list(1)).map_or(Value::Null, |k| json!(k)),
        "entry_of_row" => {
            let (e, d) = sv::entry_of_row(&list(0));
            json!([e, d])
        }
        "actual_view" => sv::actual_view(&arg(0), &arg(1), now(2)),
        "finalize_actuals" => {
            let mut es = list(0);
            sv::finalize_actuals(&mut es, now(1));
            json!(es)
        }
        "copy_parent_times" => {
            let mut es = list(0);
            sv::copy_parent_times(&mut es);
            json!(es)
        }
        "assign_work_dates" => {
            let mut es = list(0);
            match sv::assign_work_dates(&mut es, &rows(1), &rows(2)) {
                Ok(()) => json!(es),
                Err(_) => json!("Err"),
            }
        }
        _ => json!(format!("Rust に schedule_view.{fun} がありません")),
    }
}

fn schedule_strict_call(fun: &str, a: &[Value]) -> Value {
    use chrono::NaiveDateTime;
    use wavelog_core::schedule_strict as sx;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let entries: Vec<Value> = arg(0).as_array().cloned().unwrap_or_default();
    let mins = arg(2);
    let minutes_of = |e: &Value| -> f64 {
        let id = match &e["id"] {
            Value::String(s) => s.clone(),
            v => v.to_string(),
        };
        mins.get(&id).and_then(Value::as_f64).unwrap_or(0.0)
    };
    let now = || NaiveDateTime::parse_from_str(arg(1).as_str().unwrap_or(""), "%Y-%m-%dT%H:%M:%S").expect("試験表の時刻");
    match fun {
        "start_flag" => sx::start_flag(&arg(0)).unwrap_or(Value::Null),
        "stop_skips" => json!(sx::stop_skips(&arg(0))),
        "stop_skips_merge" => {
            let cur: Vec<Value> = arg(0).as_array().cloned().unwrap_or_default();
            match sx::stop_skips_merge(&cur, &arg(1), &arg(2), arg(3).as_bool().unwrap_or(true)) {
                Ok(v) => json!(v),
                Err(_) => json!("Err"),
            }
        }
        "apply_start_flag" => {
            let mut e = arg(0);
            sx::apply_start_flag(&mut e, &arg(1), &arg(2));
            e
        }
        "strict_top" => sx::strict_top(&entries).unwrap_or(Value::Null),
        "progress_caps" => json!(entries.iter().map(sx::progress_caps).collect::<Vec<_>>()),
        "strict_start_plan" => sx::strict_start_plan(&entries, &arg(3), now(), &minutes_of),
        "progress_plan" => {
            sx::progress_plan(&entries, &arg(3), arg(4).as_str().unwrap_or(""), now(), &minutes_of, None).unwrap_or_else(|_| json!("Err"))
        }
        _ => json!(format!("Rust に schedule_strict.{fun} がありません")),
    }
}

/// 試験表の定義が持つ「探す／仕掛にあるか」の筋書きで答える道（`actual_lookup::Io`）。
struct ScriptedIo;

fn script_why(v: &Value) -> Option<wavelog_core::actual_lookup::Why> {
    let a = v.as_array()?;
    Some(wavelog_core::actual_lookup::Why {
        text: a[0].as_str().unwrap_or("").to_string(),
        code: a[1].as_str().unwrap_or("").to_string(),
        names: a[2].as_array().map(|x| x.iter().filter_map(|n| n.as_str().map(String::from)).collect()).unwrap_or_default(),
    })
}

impl wavelog_core::actual_lookup::Io for ScriptedIo {
    fn find_right(&self, d: &Value) -> (Value, Vec<String>, Option<wavelog_core::actual_lookup::Why>) {
        let fr = &d["fr"];
        let used = fr[1].as_array().map(|x| x.iter().filter_map(|n| n.as_str().map(String::from)).collect()).unwrap_or_default();
        (fr[0].clone(), used, script_why(&fr[2]))
    }
    fn in_work(&self, d: &Value) -> (Option<bool>, Option<wavelog_core::actual_lookup::Why>) {
        (d["iw"][0].as_bool(), script_why(&d["iw"][1]))
    }
    fn hit_result(&self, d: &Value, hit: &Value, used: &[String], missing: Option<bool>, reason: &str) -> Value {
        json!({"hit": hit, "used": used, "missing": missing, "reason": reason, "d": d.get("name").cloned().unwrap_or(Value::Null)})
    }
}

fn lookup_call(a: &[Value]) -> Value {
    let defs: Vec<Value> = a.get(1).and_then(Value::as_array).cloned().unwrap_or_default();
    wavelog_core::actual_lookup::lookup(a.first().and_then(Value::as_bool).unwrap_or(false), &defs, &ScriptedIo)
}

fn why_json(w: &wavelog_core::actual_lookup::Why) -> Value {
    json!([w.text, w.code, w.names])
}

fn err_json(e: &Option<wavelog_core::actual_source::Err>) -> Value {
    use wavelog_core::actual_source::Err;
    match e {
        Some(Err::Plain(s)) if !s.is_empty() => json!([s, null, []]),
        Some(Err::Why(w)) if !w.text.is_empty() => json!([w.text, w.code, w.names]),
        _ => Value::Null,
    }
}

fn slot_json(s: &wavelog_core::actual_source::Slot) -> Value {
    use wavelog_core::actual_source::Slot;
    match s {
        Slot::Present => json!(true),
        Slot::Ambiguous => Value::Null,
        Slot::Row(_) | Slot::Stored { .. } => s.row().map_or(json!("読めない"), Value::Object),
    }
}

/// 試験表の「表の中身」（表名・列・行）から作業用の SQLite（メモリ）を作る。型は付けない（値は入れたまま）。
fn source_db(tables: &Value) -> rusqlite::Connection {
    let c = rusqlite::Connection::open_in_memory().expect("メモリの DB");
    fill_source_db(&c, tables);
    c
}

fn fill_source_db(c: &rusqlite::Connection, tables: &Value) {
    for t in tables.as_array().cloned().unwrap_or_default() {
        let (name, cols) = (t[0].as_str().unwrap_or(""), strs(&t[1]));
        c.execute_batch(&format!("CREATE TABLE [{name}] ({})", cols.iter().map(|x| format!("[{x}]")).collect::<Vec<_>>().join(",")))
            .expect("DDL");
        for r in t[2].as_array().cloned().unwrap_or_default() {
            let vals: Vec<rusqlite::types::Value> = r
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|v| match v {
                    Value::Null => rusqlite::types::Value::Null,
                    Value::Number(n) if n.is_i64() => rusqlite::types::Value::Integer(n.as_i64().unwrap()),
                    Value::Number(n) => rusqlite::types::Value::Real(n.as_f64().unwrap()),
                    other => rusqlite::types::Value::Text(other.as_str().unwrap_or_default().to_string()),
                })
                .collect();
            c.execute(&format!("INSERT INTO [{name}] VALUES ({})", vec!["?"; cols.len()].join(",")), rusqlite::params_from_iter(vals))
                .expect("INSERT");
        }
    }
}

/// 筋書きどおりの索引を返す控え（呼ばれた引数を控える）。
struct ScriptedCache {
    spec: Value,
    calls: std::cell::RefCell<Vec<Value>>,
}

impl wavelog_core::actual_source::Cached for ScriptedCache {
    fn cached(
        &self,
        key: &str,
        table: &Value,
        key_names: &[String],
        want_rows: bool,
        equipment: &str,
    ) -> std::sync::Arc<wavelog_core::actual_source::Loaded> {
        use wavelog_core::actual_lookup::Why;
        use wavelog_core::actual_source::{Err, Slot};
        self.calls.borrow_mut().push(json!([key, table, key_names, want_rows, equipment]));
        let mut index = wavelog_core::actual_source::Index::new();
        for e in self.spec["index"].as_array().cloned().unwrap_or_default() {
            let slot = match &e[1] {
                Value::Bool(true) => Slot::Present,
                Value::Object(m) => Slot::Row(m.clone()),
                _ => Slot::Ambiguous,
            };
            index.insert(strs(&e[0]), slot);
        }
        let err = match &self.spec["err"] {
            Value::Array(e) => {
                let text = e[0].as_str().unwrap_or("").to_string();
                match e[1].as_str() {
                    None => Some(Err::Plain(text)),
                    Some(code) => Some(Err::Why(Why { text, code: code.to_string(), names: e.get(2).map(strs).unwrap_or_default() })),
                }
            }
            _ => None,
        };
        std::sync::Arc::new((index, strs(&self.spec["used"]), err))
    }
}

/// 試験表の筋書き（`match_io`）が持つデータソースの表から、一時の置き場へ作ったファイルを指す道。
struct ScriptedResolve {
    dir: PathBuf,
    sources: Value,
}

impl ScriptedResolve {
    fn path_of(&self, key: &str, equip: &str) -> PathBuf {
        self.dir.join(format!("{key}__{equip}.sqlite3"))
    }
}

impl wavelog_core::match_io::Resolve for ScriptedResolve {
    fn is_pattern(&self, key: &str) -> bool {
        self.sources[key]["pattern"].as_bool().unwrap_or(false)
    }
    fn source(&self, key: &str, equipment: &str) -> Result<wavelog_core::match_io::Entry, wavelog_core::match_io::Unresolved> {
        use wavelog_core::match_io::{Entry, Unresolved};
        let Some(s) = self.sources.get(key) else { return Err(Unresolved::Other(format!("no source {key}"))) };
        if let Some(e) = s["error"].as_array() {
            let msg = e[1].as_str().unwrap_or("").to_string();
            return Err(if e[0].as_str() == Some("nofile") { Unresolved::NoFile(msg) } else { Unresolved::Other(msg) });
        }
        let pattern = s["pattern"].as_bool().unwrap_or(false);
        if pattern && !strs(&s["equips"]).iter().any(|e| e == equipment) {
            return Err(Unresolved::NoFile(format!("NF {equipment}")));
        }
        Ok(Entry { path: self.path_of(key, if pattern { equipment } else { "" }), preferred: s["preferred"].clone() })
    }
}

fn match_io_call(a: &[Value]) -> Value {
    let scn = a.first().cloned().unwrap_or(Value::Null);
    let dir = temp_dir("matchio");
    let resolve = ScriptedResolve { dir: dir.clone(), sources: scn["sources"].clone() };
    let work = scn["work"].as_str().unwrap_or("").to_string();
    let m = wavelog_core::match_io::Matcher::new(&resolve, &work);
    let defs: Vec<Value> = scn["defs"].as_array().cloned().unwrap_or_default();
    let mut clock = 0u64;
    let mut out = Vec::new();
    for st in scn["steps"].as_array().cloned().unwrap_or_default() {
        if let Some(w) = st.get("write") {
            let (key, equip) = (w[0].as_str().unwrap_or(""), w[1].as_str().unwrap_or(""));
            let pattern = resolve.sources[key]["pattern"].as_bool().unwrap_or(false);
            let p = resolve.path_of(key, if pattern { equip } else { "" });
            // 索引は、当たった行を読むためにファイルを開いたまま持つ（1回の応答のあいだ・§9.829）。Windows は開いているファイルを
            // 作り直せないので、先に手放す（製品の写しは世代ごとに別の名前で、消せなかった古い世代は次の周回が片付ける）
            if cfg!(windows) {
                m.forget();
            }
            let _ = std::fs::remove_file(&p);
            match &w[2] {
                Value::Null => continue,
                Value::String(t) => std::fs::write(&p, t).expect("字のファイル"),
                tables => {
                    let c = rusqlite::Connection::open(&p).expect("ファイル DB");
                    fill_source_db(&c, tables);
                }
            }
            clock += 1;
            let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(10u64.pow(9) + clock);
            std::fs::File::options().write(true).open(&p).and_then(|f| f.set_modified(t)).expect("更新時刻");
        } else if st.get("forget").is_some() {
            m.forget();
        } else {
            out.push(m.lookup(&st["lookup"][0], &st["lookup"][1], &defs));
        }
    }
    // Windows の区切り（JSON では `\\`）は Python の側の表（`/`）へそろえる。
    let esc = serde_json::to_string(&dir.display().to_string()).expect("JSON");
    let text = serde_json::to_string(&out).expect("JSON").replace(&esc[1..esc.len() - 1], "<D>").replace("<D>\\\\", "<D>/");
    let _ = std::fs::remove_dir_all(&dir);
    serde_json::from_str(&text).expect("JSON")
}

fn pattern_pick_call(a: &[Value]) -> Value {
    use wavelog_core::tables::{pattern_pick, Fail, ForKey};
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let text = |i: usize| arg(i).as_str().unwrap_or("").to_string();
    let files: Vec<(String, String, PathBuf)> = arg(4)
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|f| {
            let e = f[0].as_str().unwrap_or("").to_string();
            (wavelog_core::textnorm::normalize_equipment_name(&Value::String(e.clone())), e, PathBuf::from(f[1].as_str().unwrap_or("")))
        })
        .collect();
    let mirrors = arg(6);
    let read = |key: &str, _p: &std::path::Path| -> Result<PathBuf, Fail> {
        match mirrors[key].as_str() {
            Some(p) => Ok(PathBuf::from(p)),
            None => Err(Fail { status: 503, copying: true, msg: format!("写し待ち {key}"), hint: String::new() }),
        }
    };
    match pattern_pick(&text(0), &text(1), &text(2), &text(3), &files, &text(5), &read) {
        Ok(cf) => json!(["ok", cf.path.to_string_lossy(), cf.preferred]),
        Err(ForKey::NoFile(m)) => json!(["nofile", m]),
        Err(ForKey::Fail(f)) => json!(["copying", f.msg]),
    }
}

/// 試験表の筋書きと同じ表を持つ仕掛の行（`lot_equipment::Rows`）。
struct ScriptedRows {
    work: Value,
    lot: Value,
}

impl wavelog_core::lot_equipment::Rows for ScriptedRows {
    fn work_row(&self, _detail: &Value, plan_row: &Value) -> Option<Map<String, Value>> {
        let key = wavelog_core::pyish::py_str(plan_row.get("lotNo").unwrap_or(&Value::Null));
        self.work[key.as_str()].as_object().cloned()
    }
    fn lot_row(&self, lot_no: &Value) -> Option<Map<String, Value>> {
        self.lot[wavelog_core::pyish::py_str(lot_no).as_str()].as_object().cloned()
    }
}

fn lot_equipment_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::lot_equipment as le;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let rows = ScriptedRows {
        work: json!({"L1": {"BOX設計_設備名": "LS4"}, "L2": {"設備": " ＬＳ５ "}, "L3": {}, "L4": null, "L6": {"BOX設計_設備名": "  ", "設備": "ＬＳ4・LS5"}, "L7": {"設備": 12}}),
        lot: json!({"L3": {"設備": "LS4"}, "L4": {"BOX設計_設備名": "", "設備": "X"}, "L5": {"設備": "LS5"}, "L8": {"設備": "ls4"}, "0": {"設備": "ZERO"}}),
    };
    match fun {
        "norm" => json!(le::norm(&arg(0))),
        "matches" => json!(le::matches(&arg(0), &arg(1))),
        "design_of" => {
            let (n, s) = le::design_of(&rows, &arg(0), &arg(1), &arg(2));
            json!([n, s])
        }
        "mismatch" => json!(le::mismatch(&rows, &arg(0), &arg(1), &arg(2), &arg(3))),
        "issue" => json!(le::issue(&rows, &arg(0), &arg(1), &arg(2), &arg(3))),
        "add_issue" => {
            let children: Vec<Value> = arg(5).as_array().cloned().unwrap_or_default();
            json!(le::add_issue(&rows, &arg(0), &arg(1), &arg(2), &arg(3), &arg(4), &children))
        }
        "plan_warning" => {
            let mut entries = arg(1).as_array().cloned().unwrap_or_default();
            let w = le::plan_warning(&rows, &arg(0), &mut entries);
            json!([w, entries])
        }
        _ => json!(format!("Rust に lot_equipment.{fun} がありません")),
    }
}

fn plan_response_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::plan_response as pr;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    match fun {
        "history_hours_arg" => json!(pr::history_hours_arg(arg(0).as_str())),
        "sync_mode_of" => json!(pr::sync_mode_of(&arg(0))),
        "conf_json" => pr::conf_json(&wavelog_core::lot_identity::parse(&arg(0))),
        "payload" => {
            let cols: Vec<String> =
                arg(8).as_array().map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
            let timings = arg(12).as_object().cloned().unwrap_or_default();
            let eq = arg(0);
            let history = arg(2);
            let input = pr::Input {
                equipment: eq.as_str().unwrap_or(""),
                result: &arg(1),
                history: history.as_str(),
                history_hours: arg(3).as_f64().unwrap_or(0.0),
                revision: &arg(4),
                stale: arg(5).as_bool().unwrap_or(false),
                persist_note: &arg(6),
                lot_warning: &arg(7),
                finish_columns: &cols,
                lot_conf: &arg(9),
                sync_raw: &arg(10),
                times_ok: arg(11).as_bool().unwrap_or(false),
                timings: &timings,
                total_ms: arg(13).as_f64().unwrap_or(0.0),
            };
            pr::payload(&input).unwrap_or_else(|_| json!("Err"))
        }
        _ => json!(format!("Rust に plan_response.{fun} がありません")),
    }
}

fn line_ops_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::line_ops as lo;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    match fun {
        "field_reorder_equipment_list" => json!(lo::field_reorder_equipment_list(&arg(0))),
        "field_reorder_equipment_allows" => json!(lo::field_reorder_equipment_allows(&arg(0), &arg(1))),
        "line_ops_decide" => json!(lo::line_ops_decide(arg(0).as_str().unwrap_or("\u{0}"), &arg(1), &arg(2))),
        _ => json!(format!("Rust に line_ops.{fun} がありません")),
    }
}

fn access_state_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::access_state as st;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    match fun {
        "initial_mode" => st::initial_mode(&arg(0)).map_or(json!("Err"), |m| json!(m)),
        "set_decide" => st::set_decide(&arg(0), &arg(1)).map_or(json!("Err"), |(s, e, m)| json!([s, e, m])),
        "payload" => {
            st::payload(arg(0).as_str().unwrap_or(""), &arg(1), &arg(2), &arg(3), &arg(4), &arg(5)).unwrap_or_else(|_| json!("Err"))
        }
        _ => json!(format!("Rust に access_state.{fun} がありません")),
    }
}

/// `table_def`: 筋書き（前置きの SQL → 手の並び）を順に実行し、各手の答えを並べる。日時は「入っていること」だけ見る。
fn table_def_call(a: &[Value]) -> Value {
    use wavelog_core::table_def::{Fail, TableDef};
    let spec = a[0].as_object().expect("spec");
    let text = |k: &str| spec[k].as_str().unwrap_or("").to_string();
    let cols: Vec<(String, String)> = spec["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c[0].as_str().unwrap().to_string(), c[1].as_str().unwrap().to_string()))
        .collect();
    let refs: Vec<(&str, &str)> = cols.iter().map(|c| (c.0.as_str(), c.1.as_str())).collect();
    let t = TableDef::new(&text("table"), &text("key"), &refs, spec.get("order_by").and_then(|v| v.as_str()).unwrap_or("")).unwrap();
    let c = rusqlite::Connection::open_in_memory().expect("メモリの DB");
    wavelog_core::sqlfn::register(&c).unwrap();
    for q in a[1].as_array().cloned().unwrap_or_default() {
        c.execute(q.as_str().unwrap(), []).expect("前置き");
    }
    fn norm(v: Value) -> Value {
        match v {
            Value::Object(m) => Value::Object(
                m.into_iter()
                    .map(|(k, x)| {
                        let day = (k == "登録日時" || k == "更新日時") && x.as_str().is_some_and(|s| s.chars().count() >= 19);
                        (k.clone(), if day { json!("T") } else { norm(x) })
                    })
                    .collect(),
            ),
            Value::Array(v) => Value::Array(v.into_iter().map(norm).collect()),
            other => other,
        }
    }
    let fail = |e: Fail| match e {
        Fail::Value(_) => json!({"error": "value"}),
        Fail::Db(_) => json!({"error": "db"}),
    };
    let row = |m: serde_json::Map<String, Value>| Value::Object(m);
    let mut out = Vec::new();
    for st in a[2].as_array().cloned().unwrap_or_default() {
        let op = st["op"].as_str().unwrap_or("");
        let vals = st.get("vals").and_then(|v| v.as_object()).cloned().unwrap_or_default();
        let uid = st.get("uid").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let r: Value = match op {
            "ensure" => match t.exists(&c) {
                Ok(true) => t.add_missing(&c).map(|v| json!(v)).unwrap_or_else(fail),
                Ok(false) => t.create(&c).map(|_| Value::Null).unwrap_or_else(fail),
                Err(e) => fail(e),
            },
            "exists" => t.exists(&c).map(|b| json!(b)).unwrap_or_else(fail),
            "create_sql" => json!(t.create_sql()),
            "add_missing" => t.add_missing(&c).map(|v| json!(v)).unwrap_or_else(fail),
            "insert" => t.insert(&c, &vals, &uid).map(|n| json!(n)).unwrap_or_else(fail),
            "update" => t.update(&c, &st["key"], &vals, &uid).map(|n| json!(n)).unwrap_or_else(fail),
            "delete" => t.delete(&c, &st["key"]).map(|n| json!(n)).unwrap_or_else(fail),
            "get" => t.get(&c, &st["key"]).map(|o| o.map(row).unwrap_or(Value::Null)).unwrap_or_else(fail),
            _ => {
                let args = st.get("args").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                let filter = st.get("where").and_then(|v| v.as_str()).unwrap_or("");
                t.fetch(&c, filter, &args, st.get("order").and_then(|v| v.as_str()))
                    .map(|rs| Value::Array(rs.into_iter().map(row).collect()))
                    .unwrap_or_else(fail)
            }
        };
        out.push(norm(r));
    }
    Value::Array(out)
}

/// `master_guard`: Python の書込ガードの答え `[状態コード, 断りの文, 切断の指示]` と、Rust の `check` を比べる。
fn master_guard_call(a: &[Value]) -> Value {
    use wavelog_core::master_guard::{check, Sources};
    let text = |i: usize| a[i].as_str().unwrap_or("").to_string();
    let (mode, revoked) = (text(3), a[4].clone());
    let flags = json!({"role": a[5], "masterEditStored": a[6]});
    let (m, r, f) = (|| mode.clone(), || revoked.clone(), || flags.clone());
    match check(&Sources { mode: &m, revoked: &r, flags: &f }, &text(0), &text(1), &text(2)) {
        None => json!([0, "", null]),
        Some(d) => json!([d.status, d.error, d.revoked]),
    }
}

/// 測定画面の材料（`args` は [作る SQL, ロット番号か設備名]）。SQL の誤りは、rusqlite が後ろに足す問い合わせの字を落として比べる。
fn measure_context_call(fun: &str, a: &[Value]) -> Value {
    let dir = temp_dir("context");
    let path = dir.join("t.sqlite3");
    let (sql, word) = (a[0].as_str().unwrap_or(""), a[1].as_str().unwrap_or(""));
    rusqlite::Connection::open(&path).and_then(|c| c.execute_batch(&format!("PRAGMA user_version=1;{sql}"))).expect("材料");
    let short: fn(String) -> String = |m| m.split(" in SELECT").next().unwrap_or("").to_string();
    let r = measure_context_answer(fun, &path, word, short);
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// RNE 抽出の中間 CSV と接続の設定の読み方（バイト列は16進の字で渡す・§9.810）。読めないことは "error" だけを比べる（文は変えた）。
fn rne_extract_call(fun: &str, a: &[Value]) -> Value {
    let hex = a[0].as_str().unwrap();
    let raw: Vec<u8> = (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect();
    let r = match fun {
        "csv" => wavelog_core::rne_extract::parse_csv(&raw).map(|(h, b)| json!([h, b])),
        _ => wavelog_core::rne_extract::conf_doc(&raw),
    };
    r.unwrap_or_else(|_| json!("error"))
}

fn measure_context_answer(fun: &str, path: &std::path::Path, word: &str, short: fn(String) -> String) -> Value {
    use wavelog_core::{measure_context as mc, tables};
    if fun == "quality" {
        if word.is_empty() {
            return json!({"quality": [], "error": null}); // ロット番号が無ければ読みに行かない（口と同じ）
        }
        return match mc::quality_rows(path, word, "") {
            Ok(q) => json!({"quality": q.rows, "error": null}),
            Err(f) => json!({"quality": [], "error": short(f.msg)}),
        };
    }
    let c = tables::open_ro(path).expect("開ける");
    let mut out = serde_json::Map::new();
    out.insert("diagnostics".into(), json!({"matches": {}, "tables": tables::table_names(&c).expect("表")}));
    match mc::equipment_facts(&c, word, &mut out) {
        Ok(()) => Value::Object(out),
        Err(f) => json!({"error": short(f.msg)}),
    }
}

fn access_repo_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::access_repo as ar;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let c = rusqlite::Connection::open_in_memory().expect("メモリの DB");
    if let Some(ddl) = arg(0).as_str().filter(|d| !d.is_empty()) {
        c.execute_batch(ddl).expect("DDL");
        let cols: Vec<String> =
            arg(1).as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str().map(String::from)).collect();
        let sql = format!(
            "INSERT INTO [アクセス権限マスタ] ({}) VALUES ({})",
            cols.iter().map(|x| format!("[{x}]")).collect::<Vec<_>>().join(","),
            vec!["?"; cols.len()].join(",")
        );
        for r in arg(2).as_array().cloned().unwrap_or_default() {
            let vals: Vec<rusqlite::types::Value> = r
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|v| match v {
                    Value::Null => rusqlite::types::Value::Null,
                    Value::Number(n) if n.is_i64() => rusqlite::types::Value::Integer(n.as_i64().unwrap_or(0)),
                    Value::Number(n) => rusqlite::types::Value::Real(n.as_f64().unwrap_or(0.0)),
                    Value::String(s) => rusqlite::types::Value::Text(s.clone()),
                    other => rusqlite::types::Value::Text(other.to_string()),
                })
                .collect();
            c.execute(&sql, rusqlite::params_from_iter(vals)).expect("INSERT");
        }
    }
    match fun {
        "permission_rows" => json!(ar::permission_rows(&c)),
        "permission_flags" => ar::permission_flags(&c, &arg(3), &arg(4)),
        _ => json!(format!("Rust に access_repo.{fun} がありません")),
    }
}

fn identity_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::access_calc::usable_pc_name;
    use wavelog_core::identity as id;
    if fun != "scenario" {
        return json!(format!("Rust に identity.{fun} がありません"));
    }
    let names = id::PcNames::new();
    let mut out = Vec::new();
    for st in a.first().and_then(Value::as_array).cloned().unwrap_or_default() {
        let s = |k: &str| st.get(k).cloned().unwrap_or(Value::Null);
        let cands = || -> id::Candidates {
            s("cands")
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|x| (x[0].as_str().unwrap_or("").to_string(), x[1].clone()))
                .collect()
        };
        let over = || usable_pc_name(&s("override"));
        let r = match s("op").as_str().unwrap_or("") {
            "resolve" => names.resolve(s("force").as_bool().unwrap_or(false), &cands),
            "info" => names.info(&over, &cands),
            "pc" => id::current_pc_name(&|| names.info(&over, &cands)),
            _ => id::current_login_id(&|| s("logins").as_array().cloned().unwrap_or_default()),
        };
        out.push(r);
    }
    json!(out)
}

fn source_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::actual_source as src;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    match fun {
        "load_index" => {
            let c = source_db(&arg(0));
            let want = match arg(4) {
                Value::Null => None,
                Value::String(s) => Some(s),
                _ => Some(String::new()),
            };
            let (index, used, err) = src::load_index(c, &arg(1), &arg(2), &strs(&arg(3)), want.as_deref());
            json!([index.iter().map(|(k, v)| json!([k, slot_json(v)])).collect::<Vec<_>>(), used, err_json(&err)])
        }
        "plan_values" => {
            let work = arg(3);
            let mut calls = 0;
            let r = src::plan_values(&arg(0), &arg(1), &strs(&arg(2)), &mut || {
                calls += 1;
                work.as_object().cloned()
            });
            json!([r, calls])
        }
        "run_in_work" | "run_find_right" => {
            let cache = ScriptedCache { spec: arg(4), calls: Default::default() };
            let work = arg(5);
            let mut wcalls = 0;
            let (d, detail, prow) = (arg(1), arg(2), arg(3));
            let r = if fun == "run_in_work" {
                let (present, why) = src::in_work("W", &d, &detail, &prow, &cache, &mut || {
                    wcalls += 1;
                    work.as_object().cloned()
                });
                json!([present, why_json(&why)])
            } else {
                let (hit, used, why) = src::find_right(&d, &detail, &prow, &cache, &mut || {
                    wcalls += 1;
                    work.as_object().cloned()
                });
                json!([hit, used, why_json(&why)])
            };
            json!({"r": r, "call": cache.calls.borrow().clone(), "wcalls": wcalls})
        }
        _ => json!(format!("Rust に schedule_source.{fun} がありません")),
    }
}

fn snapshot_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::schedule_snapshot as sn;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let flag = |i: usize| arg(i).as_bool().unwrap_or(false);
    let sig = |i: usize| arg(i).as_array().map(|p| (p[0].as_i64().unwrap_or(0), p[1].as_i64().unwrap_or(0)));
    match fun {
        "snapshot_fresh" => {
            json!(sn::snapshot_fresh(
                flag(0),
                arg(1).as_f64().unwrap_or(0.0),
                flag(2),
                sig(3),
                sig(4),
                arg(5).as_f64().unwrap_or(0.0),
                arg(6).as_f64().unwrap_or(0.0),
                flag(7)
            ))
        }
        "check_plan" => json!(sn::check_plan(flag(0), flag(1), flag(2), flag(3), arg(4).as_i64(), sig(5), sig(6), arg(7).as_i64()).word()),
        _ => json!(format!("Rust に schedule_snapshot.{fun} がありません")),
    }
}

fn finish_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::finish_columns as fc;
    let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let row = arg(1).as_object().cloned().unwrap_or_default();
    match fun {
        "parse_finish_time" => json!(fc::parse_finish_time(&arg(0))),
        "take_of" => json!(fc::take_of(&arg(0), &arg(1))),
        "take_columns" => Value::Object(fc::take_columns(&arg(0), &row)),
        "finish_column_names" => json!(fc::finish_column_names(&arg(0).as_array().cloned().unwrap_or_default())),
        "start_time_of" => json!(fc::start_time_of(&arg(0), &row)),
        "finish_time_of" => json!(fc::finish_time_of(&arg(0), &row)),
        _ => json!(format!("Rust に finish_columns.{fun} がありません")),
    }
}

fn records_plan_call(fun: &str, a: &[Value]) -> Value {
    use std::collections::{HashMap, HashSet};
    use wavelog_core::records_plan as rp;
    if fun != "scenario" {
        return json!(format!("Rust に records_plan.{fun} がありません"));
    }
    let spec = a.first().cloned().unwrap_or(Value::Null);
    let strs = |k: &str| -> Vec<String> {
        spec[k].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str().map(String::from)).collect()
    };
    let targets: Vec<(String, String)> = spec["targets"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|t| (t[0].as_str().unwrap_or("").to_string(), t[1].as_str().unwrap_or("").to_string()))
        .collect();
    let copies: HashMap<String, Option<String>> =
        spec["copies"].as_object().cloned().unwrap_or_default().iter().map(|(k, v)| (k.clone(), v.as_str().map(String::from))).collect();
    let mine: HashSet<String> = strs("mine").into_iter().collect();
    let paths = rp::paths_all(&strs("files"), spec["meas"].as_str(), spec["export"].as_str());
    let plan = rp::read_plan(&paths, &targets, &mine, &|k, _| copies.get(k).cloned().flatten());
    let sources = rp::sources(&plan, spec["share"].as_str(), &|u| spec["tables"][u].as_array().cloned().unwrap_or_default());
    let rows = wavelog_core::schedule_repo::merge_backup_rows(&sources);
    json!({"paths": paths, "plan": plan.iter().map(|(r, u)| json!([r, u])).collect::<Vec<_>>(), "rows": rows})
}

// ---- 刃組の読み出し（§9.779・凍結した表） -------------------------------------------------------------------------------

/// `{表: [行…]}` をそのまま入れる。
fn fill(c: &rusqlite::Connection, db: &Value) {
    for (table, rows) in db.as_object().expect("表の集まり") {
        for r in rows.as_array().expect("行の並び") {
            let r = r.as_object().expect("行");
            let cols: Vec<String> = r.keys().map(|k| format!("[{k}]")).collect();
            let vals: Vec<rusqlite::types::Value> = r
                .values()
                .map(|v| match v {
                    Value::Null => rusqlite::types::Value::Null,
                    Value::Number(n) if n.is_i64() => rusqlite::types::Value::Integer(n.as_i64().unwrap_or(0)),
                    Value::Number(n) => rusqlite::types::Value::Real(n.as_f64().unwrap_or(0.0)),
                    Value::String(t) => rusqlite::types::Value::Text(t.clone()),
                    other => panic!("表の値 {other}"),
                })
                .collect();
            let sql = format!("INSERT INTO [{table}] ({}) VALUES ({})", cols.join(","), vec!["?"; cols.len()].join(","));
            c.execute(&sql, rusqlite::params_from_iter(vals)).expect("INSERT");
        }
    }
}

/// 場面で変わらない部分（語彙・見本の測定値・候補の決まった群）を本文から外して返す。正解表は1回だけ持つ。
fn operation_static(kind: &str, body: &mut Value) -> Value {
    let keys: Vec<&str> = match kind {
        "item" => {
            return wavelog_core::operation_read::vocabulary()
                .into_iter()
                .map(|(k, _)| (k.clone(), take(body, &k)))
                .collect::<serde_json::Map<_, _>>()
                .into()
        }
        "form" => "autoValues autoFormulaKey limitSources gridCols spanUnit widgets widgetFamilies places".split(' ').collect(),
        "block" => "spans rows builtinKeys kinds repeats repeatDirs fulls pivotAxes axisLot factLabelPlaces factAligns contentColsMax \
                    contentEditable defaultCells autoSeededCells cellKinds aligns formatKinds datePatterns decimalMax fields"
            .split_whitespace()
            .collect(),
        "record" => return json!({"measurements": take(&mut body["record"], "measurements")}),
        _ => Vec::new(),
    };
    let mut out: serde_json::Map<String, Value> = keys.iter().map(|k| (k.to_string(), take(body, k))).collect();
    if kind == "block" {
        let changes = |g: &Value| ["準備で", "操業データ", "仕掛の生"].iter().any(|h| g["group"].as_str().unwrap_or("").starts_with(h));
        let all = body["catalog"].as_array().cloned().unwrap_or_default();
        out.insert("catalogFixed".into(), all.iter().filter(|g| !changes(g)).cloned().collect());
        body["catalog"] = all.iter().map(|g| if changes(g) { g.clone() } else { g["group"].clone() }).collect();
    }
    Value::Object(out)
}

fn take(v: &mut Value, k: &str) -> Value {
    v.as_object_mut().and_then(|o| o.remove(k)).unwrap_or(Value::Null)
}

/// 操業データ・帳票ブロックを読む GET 5本（§9.783）。仕掛の列は場面が渡す。
fn operation_read_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::{
        choice_link, equipment_master, operation_choice, operation_item, operation_read, report_block, report_block_read, report_sample,
    };
    if fun == "sample" {
        return json!(report_sample::sample_for(a[0].as_str().unwrap_or(""), a[1].as_object().map(|x| (x, None))));
    }
    let c = rusqlite::Connection::open_in_memory().expect("メモリの DB");
    wavelog_core::sqlfn::register(&c).expect("SQL 関数");
    equipment_master::ensure(&c).expect("表");
    choice_link::ensure(&c).expect("表");
    for f in [operation_choice::ensure, operation_item::ensure, report_block::ensure] {
        f(&c).expect("表");
    }
    c.execute_batch("DELETE FROM [操業データ選択肢マスタ]; DELETE FROM [操業データ項目マスタ]; DELETE FROM [帳票ブロックマスタ]; DELETE FROM sqlite_sequence")
        .expect("種を外す");
    let columns = |v: &Value| -> Vec<(String, String)> {
        let word = |x: &Value| x.as_str().unwrap_or("").to_string();
        v.as_array().into_iter().flatten().map(|x| (word(&x[0]), word(&x[1]))).collect()
    };
    let ask = |kind: &str, eq: &str, src: &Value| -> Value {
        let src = columns(src);
        match kind {
            "item" => operation_read::item_list(&c, eq).expect("項目"),
            "choice" => operation_read::choice_list(&c).expect("選択肢"),
            "form" => operation_read::form(&c, eq).expect("フォーム"),
            "block" => report_block_read::list(&c, eq, &src).expect("塊"),
            _ => json!({"ok": true, "equipment": eq, "id": report_sample::RECORD_ID, "record": report_sample::sample_record(&c, eq, &src)}),
        }
    };
    if fun == "static" {
        let kinds = ["item", "choice", "form", "block", "record"];
        return kinds
            .iter()
            .map(|k| (k.to_string(), operation_static(k, &mut ask(k, "", &json!([])))))
            .collect::<serde_json::Map<_, _>>()
            .into();
    }
    fill(&c, &a[1]);
    let answers = a[2].as_array().expect("問いの並び").iter().map(|q| {
        let kind = q[0].as_str().unwrap_or("");
        let mut body = ask(kind, q[1].as_str().unwrap_or("").trim(), &a[3]);
        operation_static(kind, &mut body);
        json!([200, body])
    });
    answers.collect()
}

/// 設備・ロール・選択肢の親子を読む GET（§9.782）。Excel は zip へ詰める前の部品と見出しで比べる（時刻は渡す）。
fn master_read_scene(a: &[Value]) -> Value {
    use wavelog_core::{choice_link, equipment_master, operation_choice, roll, xlsx};
    let c = rusqlite::Connection::open_in_memory().expect("メモリの DB");
    wavelog_core::sqlfn::register(&c).expect("SQL 関数");
    let full = a[0] == json!("full");
    if full {
        equipment_master::ensure(&c).expect("表");
        operation_choice::ensure(&c).expect("表");
        roll::ensure(&c).expect("表");
        choice_link::ensure(&c).expect("表");
        c.execute_batch("DELETE FROM [操業データ選択肢マスタ]; DELETE FROM sqlite_sequence").expect("種を外す");
    }
    fill(&c, &a[1]);
    let ask = |q: &Value| {
        let eq = q[1].as_str().unwrap_or("").trim();
        match q[0].as_str().unwrap_or("") {
            "/api/equipment-master" => json!([200, equipment_master::list(&c, !full).expect("設備")]),
            "/api/choice-link-master" => json!([200, choice_link::list(&c).expect("親子")]),
            "/api/roll-master" => json!([200, roll::list(&c, eq).expect("ロール")]),
            _ => {
                let (file, parts) = roll::export_parts(&c, eq, a[3].as_str().unwrap_or("")).expect("書き出し");
                let part = |n: &str| parts.iter().find(|p| p.0 == n).expect("部品").1.clone();
                let r = xlsx::download(&file, Vec::new());
                json!([200, r.headers[0].1, r.headers[1].1, part("xl/worksheets/sheet1.xml"), part("xl/workbook.xml")])
            }
        }
    };
    Value::Array(a[2].as_array().expect("問いの並び").iter().map(ask).collect())
}

/// 換算係数・俯瞰・過去履歴の材料（§9.784）。引数は（問い・共有・マスタ・測定の行・いま・古い写しか・突合の答え・見分け方）。
struct ReadScene<'a> {
    a: &'a [Value],
    rows: NoWorkRows,
}
struct NoWorkRows;
impl wavelog_core::lot_equipment::Rows for NoWorkRows {
    fn work_row(&self, _: &Value, _: &Value) -> Option<Map<String, Value>> {
        None
    }
    fn lot_row(&self, _: &Value) -> Option<Map<String, Value>> {
        None
    }
}
impl wavelog_core::plan_service::Env for ReadScene<'_> {
    fn shared(&self) -> Option<rusqlite::Connection> {
        Some(spec_db(&self.a[1]))
    }
    fn master(&self) -> Option<rusqlite::Connection> {
        Some(spec_db(&self.a[2]))
    }
    fn backup_rows(&self) -> Vec<Value> {
        self.a[3].as_array().cloned().unwrap_or_default()
    }
    fn conf(&self) -> wavelog_core::lot_identity::Conf {
        wavelog_core::lot_identity::parse(&self.a[7])
    }
    fn finish_defs(&self) -> Vec<Value> {
        vec![]
    }
    fn lookup(&self, _: &Value, row: &Value, _: &[Value]) -> Value {
        let blank = json!({"missing": null, "complete": false, "actual": null, "startedAt": "", "finishedAt": "", "joinName": "", "finishWhen": "", "code": "read", "reason": ""});
        self.a[6].get(row["id"].to_string()).cloned().unwrap_or(blank)
    }
    fn lot_rows(&self) -> &dyn wavelog_core::lot_equipment::Rows {
        &self.rows
    }
    fn now(&self) -> chrono::NaiveDateTime {
        self.a[4].as_str().and_then(|t| t.parse().ok()).expect("試験表の時刻")
    }
    fn stamp(&self) -> String {
        "X".into()
    }
    fn mode(&self) -> String {
        "view".into()
    }
    fn flags(&self) -> Value {
        json!({})
    }
    fn sync_raw(&self) -> Value {
        json!("")
    }
    fn prepare(&self) -> wavelog_core::plan_prep::Prep {
        wavelog_core::plan_prep::Prep::Ready { stale: self.a[5] == json!(true) }
    }
}

fn schedule_read_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::plan_service::Env;
    use wavelog_core::{schedule_history, schedule_read};
    let env = ReadScene { a, rows: NoWorkRows };
    let args = |k: &str| a[0][k].as_str().unwrap_or("").to_string();
    let out = match fun {
        "load-factors" => {
            schedule_read::load_factors(&env.master().expect("マスタ"), &env.records(), &args("equipment"), "X").expect("答え")
        }
        "overview" => schedule_read::overview(&env).expect("答え"),
        "history" => schedule_history::answer(&env, &args).expect("答え"),
        "refs" => return schedule_read::references(&env, &args("equipment")).expect("答え").expect("読めた"),
        _ => return json!(format!("Rust に schedule_read.{fun} がありません")),
    };
    json!([out.0, out.1])
}

/// アクセス権限マスタの一覧・書く操作の並び（§9.787）。設備を消す前の確かめ（`refs`）は予定の材料なので `schedule_read_call` と同じ組み立て。
/// クエリ結合の書き手（§9.804）。保存・削除の並び（1手ごとの答えと残った行）と、起動のときの一度きりの引き継ぎ。
fn join_write_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::join_write as jw;
    let c = rusqlite::Connection::open_in_memory().expect("一時の DB");
    wavelog_core::sqlfn::register(&c).expect("SQL 関数");
    let rows = |table: &str, by: &str| -> Vec<Value> {
        let Ok(mut st) = c.prepare(&format!("SELECT * FROM [{table}] ORDER BY [{by}]")) else { return vec![] };
        let names: Vec<String> = st.column_names().map(|s| s.to_string()).collect();
        let row = |r: &rusqlite::Row| {
            let mut m = Map::new();
            for (i, n) in names.iter().enumerate().filter(|(_, n)| !n.ends_with("日時")) {
                let v = wavelog_core::sqlfn::json_of(r.get_ref(i)?);
                let v = if n.ends_with("JSON") { serde_json::from_str(v.as_str().unwrap_or("")).unwrap_or(v) } else { v };
                m.insert(n.clone(), v);
            }
            Ok(Value::Object(m))
        };
        st.query_map([], row).expect("行").collect::<Result<_, _>>().expect("行")
    };
    let joins = || rows("クエリ結合マスタ", "結合ID");
    let save = |x: &Value, id: Option<i64>| match jw::save(&c, x.as_object().expect("本文"), "u1", id) {
        Ok(id) => json!(id),
        Err(e) => json!({"refused": e.to_string()}),
    };
    match fun {
        "steps" => {
            let step = |s: &Value| {
                let id = s[2].as_i64();
                let got = if s[0] == json!("save") { save(&s[1], id) } else { json!(jw::delete(&c, id.unwrap_or(0)).expect("消す")) };
                json!([got, joins()])
            };
            json!(a[0].as_array().expect("手順").iter().map(step).collect::<Vec<_>>())
        }
        "migrate" => {
            for sql in a[0].as_array().expect("表") {
                c.execute_batch(sql.as_str().unwrap_or("")).expect("表");
            }
            for r in a[1].as_array().expect("データソース") {
                let vals = r.as_array().expect("行").iter().map(wavelog_core::sqlfn::sql_of);
                let sql = "INSERT INTO [データソースマスタ] ([キー],[表示名],[表示順],[有効],[役割],[ファイル名の型],[突合キー]) VALUES (?,?,?,?,?,?,?)";
                c.execute(sql, rusqlite::params_from_iter(vals)).expect("行");
            }
            for x in a[2].as_array().expect("結合") {
                save(x, None);
            }
            let run = || jw::migrate(&c).map(|m| json!([m.finish, m.boxed])).expect("引き継ぎ");
            json!([[run(), run()], joins(), rows("パス設定マスタ", "設定キー")])
        }
        _ => json!(format!("Rust に join_write.{fun} がありません")),
    }
}

/// パス設定とデータソースの保存の並び（§9.805）。`@キー` は行の番号に置き換える。→ 1手ごとの[答え, 残ったデータソース, 残った設定]
fn path_config_write_steps(a: &[Value]) -> Value {
    use wavelog_core::path_config_write as pw;
    let c = rusqlite::Connection::open_in_memory().expect("一時の DB");
    wavelog_core::sqlfn::register(&c).expect("SQL 関数");
    let cols = strs(&a[2]);
    let list = cols.iter().map(|x| format!("[{x}]")).collect::<Vec<_>>().join(",");
    c.execute_batch(&format!(
        "CREATE TABLE [データソースマスタ] ([ソースID] INTEGER PRIMARY KEY AUTOINCREMENT, {list});
         CREATE TABLE [パス設定マスタ] ([設定キー] TEXT PRIMARY KEY, [設定値] TEXT, [登録者ID] TEXT, [更新者ID] TEXT)"
    ))
    .expect("表");
    for (table, names, rows) in
        [("データソースマスタ", list.as_str(), &a[0]), ("パス設定マスタ", "[設定キー],[設定値],[登録者ID],[更新者ID]", &a[1])]
    {
        for r in rows.as_array().expect("行") {
            let vals: Vec<_> = r.as_array().expect("行").iter().map(sql_value).collect();
            let sql = format!("INSERT INTO [{table}] ({names}) VALUES ({})", vec!["?"; vals.len()].join(","));
            c.execute(&sql, rusqlite::params_from_iter(vals)).expect("行");
        }
    }
    let dump = |names: &str, table: &str, by: &str| -> Value {
        let mut st = c.prepare(&format!("SELECT {names} FROM [{table}] ORDER BY [{by}]")).expect("読む");
        let n = st.column_count();
        let row = |r: &rusqlite::Row| (0..n).map(|i| Ok(wavelog_core::sqlfn::json_of(r.get_ref(i)?))).collect::<Result<Vec<_>, _>>();
        json!(st.query_map([], row).expect("行").collect::<Result<Vec<_>, _>>().expect("行"))
    };
    let id_of = |k: &str| c.query_row("SELECT [ソースID] FROM [データソースマスタ] WHERE [キー]=?", [k], |r| r.get::<_, i64>(0)).ok();
    let step = |s: &Value| {
        let mut x = s[1].as_object().expect("本文").clone();
        if let Some(k) = x.get("id").and_then(Value::as_str).and_then(|t| t.strip_prefix('@')).map(str::to_string) {
            x.insert("id".into(), json!(id_of(&k)));
        }
        let r = match s[0].as_str().unwrap_or("") {
            "settings" => pw::save_settings(&c, &x, "cmp").map(|()| Value::Null),
            "save" => pw::save_source(&c, &x, "cmp", None).map(|(_, k, made)| json!([k, made])),
            "update" if x.get("id").is_none_or(|v| v == "") => Err(wavelog_core::table_def::Fail::Value("更新対象IDがありません。".into())),
            "update" => pw::save_source(&c, &x, "cmp", x["id"].as_i64()).map(|(_, k, made)| json!([k, made])),
            _ => pw::disable_source(&c, &x, "cmp").map(|k| json!([k, null])),
        };
        let r = r.unwrap_or_else(|e| json!({"refused": e.to_string()}));
        json!([r, dump(&list, "データソースマスタ", "キー"), dump("[設定キー],[設定値],[更新者ID]", "パス設定マスタ", "設定キー")])
    };
    json!(a[3].as_array().expect("手順").iter().map(step).collect::<Vec<_>>())
}

/// データソース1件の「できること」（§9.805）。`file`＝1つのファイル／`folder`＝設備ごとのファイル。
fn source_capability_call(fun: &str, a: &[Value]) -> Value {
    let dir = plain_dir(temp_dir("cap"));
    let (path, src) = if fun == "file" {
        let p = dir.join(a[0].as_str().expect("名前"));
        if !a[1].is_null() {
            write_tables(&p, &a[1]);
        }
        (p, &a[2])
    } else {
        for n in strs(&a[0]) {
            std::fs::write(dir.join(n), "").expect("ファイル");
        }
        (dir.clone(), &a[1])
    };
    let got = wavelog_core::source_capability::of_draft(&source_from(src), &path);
    let got = same_paths(got, dir.to_str().unwrap_or(""));
    let _ = std::fs::remove_dir_all(&dir);
    got
}

fn access_master_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::access_master as am;
    let named = |c: &rusqlite::Connection, sql: &str| -> Vec<Map<String, Value>> {
        let mut st = c.prepare(sql).expect("SQL");
        let names: Vec<String> = st.column_names().map(|s| s.to_string()).collect();
        let row = |r: &rusqlite::Row| {
            names
                .iter()
                .enumerate()
                .map(|(i, n)| Ok((n.clone(), wavelog_core::sqlfn::json_of(r.get_ref(i)?))))
                .collect::<rusqlite::Result<_>>()
        };
        let rows = st.query_map([], row).expect("行").collect::<Result<_, _>>();
        rows.expect("行")
    };
    match fun {
        "refs" => schedule_read_call(fun, a),
        "list" => {
            let c = spec_db(&a[0]);
            json!([200, am::list(&c, a[0]["ddl"] == json!([]))])
        }
        "write" => {
            let c = spec_db(&json!({"ddl": a[1], "tables": []}));
            wavelog_core::sqlfn::register(&c).expect("SQL 関数");
            let step = |s: &Value| {
                let actor = am::Actor { login: s[1][0].clone(), pc: s[1][1].clone() };
                if s[0] == json!("ensure") {
                    return json!(am::ensure(&c).expect("表"));
                }
                let x = s[2].as_object().expect("本文");
                let out = am::change(&c, s[0].as_str().unwrap_or(""), &actor, x, s[3].as_str().unwrap_or("")).expect("答え");
                json!([out.0, out.1])
            };
            let got: Vec<Value> = a[0].as_array().expect("手順").iter().map(step).collect();
            if named(&c, "SELECT 1 FROM sqlite_master WHERE name='アクセス権限マスタ'").is_empty() {
                return json!([got, [], []]);
            }
            let mut cols: Vec<Value> =
                named(&c, "PRAGMA table_info([アクセス権限マスタ])").into_iter().map(|m| m["name"].clone()).collect();
            cols.sort_by_key(|v| v.as_str().unwrap_or("").to_string());
            let rows = named(&c, "SELECT * FROM [アクセス権限マスタ] ORDER BY [権限ID]").into_iter().map(|mut m| {
                m.retain(|k, _| k != "登録日時" && k != "更新日時");
                Value::Object(m)
            });
            json!([got, cols, rows.collect::<Vec<_>>()])
        }
        _ => json!(format!("Rust に access_master.{fun} がありません")),
    }
}

/// 頭の `\\?\` を外した道（`temp_dir` は Windows ではこの形で返す。利用者の設定に書かれる形にそろえる）。
fn plain_dir(dir: PathBuf) -> PathBuf {
    dir.to_str().and_then(|s| s.strip_prefix(r"\\?\")).map(PathBuf::from).unwrap_or(dir)
}

/// 値の中の `dir` を `<ROOT>` に、その下の区切りを `/` にそろえる（表は Linux で作った）。
fn same_paths(v: Value, dir: &str) -> Value {
    match v {
        Value::String(s) if s.contains(dir) => json!(s.replace(dir, "<ROOT>").replace('\\', "/")),
        Value::Array(a) => a.into_iter().map(|x| same_paths(x, dir)).collect(),
        Value::Object(m) => Value::Object(m.into_iter().map(|(k, x)| (k, same_paths(x, dir))).collect()),
        other => other,
    }
}

/// 品質データ分析・接続の診断・結合の下調べ（§9.785）。状態コードと本文。
fn source_read_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::tables::{Cf, Fail};
    use wavelog_core::{quality_analysis, source_read};
    let answer = |r: wavelog_core::Reply| json!([r.status, serde_json::from_slice::<Value>(&r.body).expect("本文")]);
    match fun {
        "quality" => {
            let dir = temp_dir("quality");
            let path = dir.join("Q.sqlite3");
            let cf = (!a[0].is_null()).then(|| {
                let c = rusqlite::Connection::open(&path).expect("DB");
                c.execute_batch("PRAGMA synchronous=OFF").expect("速く書く");
                for s in a[0]["ddl"].as_array().expect("ddl") {
                    c.execute_batch(s.as_str().expect("字")).expect("表");
                }
                for (name, rows) in a[0]["rows"].as_object().expect("rows") {
                    for r in rows.as_array().expect("行") {
                        let v: Vec<_> = r.as_array().expect("値").iter().map(sql_value).collect();
                        let marks = vec!["?"; v.len()].join(",");
                        c.execute(&format!("INSERT INTO [{name}] VALUES ({marks})"), rusqlite::params_from_iter(v)).expect("行");
                    }
                }
                Ok(Cf { path: path.clone(), preferred: a[0]["preferred"].as_str().unwrap_or("").into() })
            });
            answer(quality_analysis::analysis_with(&query_text(&a[1]), cf))
        }
        "diagnose" => {
            let dir = plain_dir(temp_dir("diagnose"));
            write_tables(
                &dir.join("W.sqlite3"),
                &json!({"a": {"cols": ["x"], "rows": []}, "b": {"cols": ["x"], "rows": []}, "c": {"cols": ["x"], "rows": []}}),
            );
            std::fs::write(dir.join("bad.sqlite3"), "not a database file....".repeat(60)).expect("書く");
            let file = |k: &str| match k {
                "W" | "MASTER" => Some(dir.join("W.sqlite3")),
                "BAD" => Some(dir.join("bad.sqlite3")),
                "GONE" => Some(dir.join("no").join("gone.sqlite3")),
                _ => None,
            };
            let k = source_read::diagnose_key(&query_text(&a[1]), a[0].as_str());
            let cf = file(&k).map(|path| Cf { path, preferred: String::new() }).ok_or_else(|| Fail {
                status: 500,
                copying: false,
                msg: "指定が不正です".into(),
                hint: String::new(),
            });
            let targets = json!([
                {"key": "W", "label": "仕掛", "role": "readonly"}, {"key": "BAD", "label": "BAD", "role": "readonly"},
                {"key": "GONE", "label": "無い", "role": "readonly"}, {"key": "MASTER", "label": "マスタ", "role": "rw"}]);
            let mut out = source_read::diagnose_with(&k, cf, targets);
            for s in out["steps"].as_array_mut().expect("段") {
                // 失敗の文は言語で違うので「失敗した」だけを比べる。ファイルの大きさは作った DB で違うので数かだけを見る
                if s.get("error").is_some() {
                    s["error"] = json!(true);
                }
                if s.get("winerror").is_some() {
                    s["winerror"] = Value::Null; // 番号が付くのは Windows だけ（表は Linux の Python が作った）
                }
                if s["name"].as_str().is_some_and(|n| n.starts_with("サイズ")) && s["ok"] == json!(true) {
                    s["value"] = json!(s["value"].as_str().is_some_and(|v| v.parse::<u64>().is_ok_and(|n| n > 0)));
                }
            }
            json!([200, same_paths(out, &dir.to_string_lossy())])
        }
        "join_keys" => json!([200, source_read::join_keys_with(&query_text(&a[1]), &query_join_scn(&a[0]))]),
        "join_resolve" => answer(source_read::join_resolve_with(a[1].as_str().expect("本文").as_bytes(), &query_join_scn(&a[0]))),
        _ => json!(format!("Rust に source_read.{fun} がありません")),
    }
}

/// クエリ結合マスタの一覧と下見（§9.786）。下見の場面（DB の群）は大きいので表の先頭に2つだけ置き、最初の1回で作る。
fn join_master_call(fun: &str, a: &[Value]) -> Value {
    use std::sync::Mutex;
    use wavelog_core::join_master::{self as jm, Side};
    use wavelog_core::tables::Cf;
    static SCENES: Mutex<Vec<(Value, Scn)>> = Mutex::new(Vec::new());
    match fun {
        "specs" => {
            let mut g = SCENES.lock().expect("場面");
            *g = a.iter().map(|spec| (spec.clone(), query_join_scn(spec))).collect();
            json!(g.len())
        }
        "probe" => {
            let g = SCENES.lock().expect("場面");
            let (spec, scn) = &g[a[0].as_u64().expect("場面の番号") as usize];
            let sides = |key: &str| -> Vec<Side> {
                let Some(files) = spec["dbs"][key]["files"].as_array() else { return jm::sides(scn, key) };
                if files.is_empty() {
                    return vec![Side { equipment: String::new(), cf: Err("ファイルが無い".into()) }];
                }
                let one = |f: &Value| {
                    let equipment = f[0].as_str().expect("設備").to_string();
                    let path = scn.dir.join(format!("{key}_{equipment}.sqlite3"));
                    if f[1] == json!("err") {
                        return Side { equipment, cf: Err("写し中です".into()) };
                    }
                    if !path.exists() {
                        write_tables(&path, &f[1]);
                    }
                    let preferred = spec["dbs"][key]["preferred"].as_str().unwrap_or("").to_string();
                    Side { equipment, cf: Ok(Cf { path, preferred }) }
                };
                files.iter().map(one).collect()
            };
            jm::probe_with(a[1].as_object().expect("本文"), scn, &sides, &|d| json!({"called": d["name"]}))
        }
        "list" => {
            let scn = query_join_scn(&a[0]);
            let mut entries: Vec<(String, Value)> = Vec::new();
            for (k, e) in a[0]["dbs"].as_object().expect("dbs") {
                let role = if e.get("readonly") == Some(&json!(false)) { "" } else { "readonly" };
                let pattern = if e["pattern"] == json!(true) { "x" } else { "" };
                entries.push((k.clone(), json!({"label": e["label"], "preferred": e["preferred"], "pattern": pattern, "role": role})));
            }
            entries.push(("MASTER".into(), json!({"label": "マスタ", "role": "master"})));
            match jm::list_with(&scn, &entries) {
                Ok(v) => json!([200, v]),
                Err(e) => json!([500, {"error": format!("クエリ結合マスタ読込失敗: {e}")}]),
            }
        }
        "trial_plans" => {
            let c = rusqlite::Connection::open_in_memory().expect("メモリの DB");
            c.execute_batch(a[0].as_str().expect("DDL")).expect("表");
            let cols: Vec<String> = a[1].as_array().expect("列").iter().map(|x| format!("[{}]", x.as_str().expect("列"))).collect();
            for r in a[2].as_array().expect("行") {
                let v: Vec<_> = r.as_array().expect("値").iter().map(sql_value).collect();
                let marks = vec!["?"; v.len()].join(",");
                c.execute(&format!("INSERT INTO [作業予定] ({}) VALUES ({marks})", cols.join(",")), rusqlite::params_from_iter(v))
                    .expect("行");
            }
            let out = jm::trial_plans(&c);
            json!(out.iter().map(|(e, d)| json!([e["lotNo"], e["castingNo"], e["equipment"], d])).collect::<Vec<_>>())
        }
        "trial" => {
            let plans: Vec<(Value, Value)> = a[0].as_array().expect("予定").iter().map(|p| (p[0].clone(), p[1].clone())).collect();
            jm::trial(&plans, &|_, detail| a[1][detail["i"].as_u64().expect("番号") as usize].clone())
        }
        _ => json!(format!("Rust に join_master.{fun} がありません")),
    }
}

/// 設備停止・行表示・勤務体系・稼働カレンダーを読む GET（§9.781）。表の用意 → 行 → 問いの答え（状態コード・本文）。
fn stop_read_scene(a: &[Value]) -> Value {
    use wavelog_core::{config_master, row_style, stop_minutes, stop_read, stop_rules};
    let c = rusqlite::Connection::open_in_memory().expect("メモリの DB");
    wavelog_core::sqlfn::register(&c).expect("SQL 関数");
    if a[0] == json!("full") {
        for f in [config_master::ensure_all, row_style::ensure, stop_minutes::ensure, stop_rules::ensure] {
            f(&c).expect("表");
        }
        // 作るときに入る種は、この試験の行と混ぜない
        c.execute_batch("DELETE FROM [設備停止分類マスタ]; DELETE FROM [設備停止時間マスタ]; DELETE FROM sqlite_sequence")
            .expect("種を外す");
    }
    fill(&c, &a[1]);
    let ask = |q: &Value| {
        let get = |k: &str| q[1][k].as_str().unwrap_or("").to_string();
        let (status, body) = stop_read::answer(&c, q[0].as_str().unwrap_or(""), &get).expect("答え");
        json!([status, body])
    };
    Value::Array(a[2].as_array().expect("問いの並び").iter().map(ask).collect())
}

/// 一覧の見せ方・フィルタを読む GET（§9.780）。表の用意 → 行 → 問いの答え（状態コード・本文）→ 用意のあとの表の形。
fn list_read_scene(a: &[Value]) -> Value {
    use wavelog_core::{column_layout as cl, column_prefs as cp, filter_preset as fp, list_prefs as lp};
    let c = rusqlite::Connection::open_in_memory().expect("メモリの DB");
    wavelog_core::sqlfn::register(&c).expect("SQL 関数");
    match a[0].as_array() {
        Some(sql) => sql.iter().for_each(|x| c.execute_batch(x.as_str().unwrap_or("")).expect("表")),
        None => {
            for f in [
                cl::ensure_layout,
                cl::ensure_scope,
                cp::ensure_preset,
                cp::ensure_rule,
                fp::ensure_preset,
                fp::ensure_personal,
                lp::ensure_sort,
                lp::ensure_view,
                wavelog_core::schedule_display::ensure_columns,
                wavelog_core::schedule_display::ensure_items,
            ] {
                f(&c).expect("表");
            }
        }
    }
    fill(&c, &a[1]);
    let mut out: Vec<Value> = Vec::new();
    for q in a[3].as_array().expect("問いの並び") {
        let get = |k: &str| q[1][k].as_str().unwrap_or("").to_string();
        let (status, mut body) = wavelog_core::list_read::answer(&c, q[0].as_str().unwrap_or(""), &get, &a[2]).expect("答え");
        for x in body.get_mut("items").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
            x.remove("updatedAt"); // 消す前は HTTP の日時の字だった（画面は読まない）
            if x.get("updated_by") == Some(&json!("migrate")) {
                x.insert("updated_at".into(), json!("T"));
            }
        }
        out.push(json!([status, body]));
    }
    let mut shapes = serde_json::Map::new();
    for t in [
        "列プリセットマスタ",
        "表示ルールマスタ",
        "フィルタプリセットマスタ",
        "フィルタ個人設定マスタ",
        "ソートプリセットマスタ",
        "一覧表示設定マスタ",
        "列レイアウトマスタ",
    ] {
        let pairs = |sql: &str| -> Vec<(String, String)> {
            let mut st = c.prepare(sql).expect("SQL");
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).expect("行");
            rows.map(|r| r.expect("行")).collect()
        };
        let cols: serde_json::Map<String, Value> =
            pairs(&format!("SELECT name,type FROM pragma_table_info('{t}')")).into_iter().map(|(k, v)| (k, json!(v))).collect();
        let idx = pairs(&format!(
            "SELECT name,type FROM sqlite_master WHERE type='index' AND tbl_name='{t}' AND name NOT LIKE 'sqlite_%' ORDER BY name"
        ));
        shapes.insert(t.into(), json!({"cols": cols, "index": idx.into_iter().map(|x| x.0).collect::<Vec<_>>()}));
    }
    out.push(Value::Object(shapes));
    Value::Array(out)
}

/// 表の中身を持つ作業用の DB を作り、問いを順に答える。
fn bladeset_read_call(db: &Value, queries: &Value) -> Value {
    use wavelog_core::bladeset_read as br;
    let c = rusqlite::Connection::open_in_memory().expect("メモリの DB");
    wavelog_core::sqlfn::register(&c).expect("SQL 関数");
    for t in br::ALL_TABLES {
        wavelog_core::bladeset_log::ensure(&c, t).expect("表");
    }
    fill(&c, db);
    let ok = |r: Result<Value, wavelog_core::table_def::Fail>| r.unwrap_or_else(|e| json!({"失敗": e.to_string()}));
    let maps = |v: Vec<serde_json::Map<String, Value>>| Value::Array(v.into_iter().map(Value::Object).collect());
    let answers = queries.as_array().expect("問いの並び").iter().map(|q| {
        let name = q[0].as_str().unwrap_or("");
        let text = |i: usize| q[i].as_str().unwrap_or("").to_string();
        ok(match name {
            "context" => br::context(&c, &text(1)).map(Value::Object),
            "equipments" => br::equipments(&c).map(|v| json!(v)),
            "list" => br::list(&c, &text(1), q[2] == json!(true), q[3].as_str()).map(maps),
            "pick_tables" => br::pick_tables(&c, &text(1)),
            "hold_rows" => br::hold_rows(&c, &text(1)).map(|(rows, stored, cols)| json!({"rows": rows, "stored": stored, "cols": cols})),
            "blade_sets" => br::blade_sets(&c, &text(1)).map(maps),
            "wear" => br::blade_wear_scale(&c, &text(1)),
            "carriage_state" => br::carriage_state(&c, q[1].as_str()).map(Value::Array),
            "ring_colors" => br::ring_colors(&c, q[1].as_str()).map(|v| Value::Array(v.iter().map(br::Color::json).collect())),
            "suggest" => br::ring_color_suggest(&c, &text(1)),
            "check" => br::ring_color_check(&c, q[1].as_object().expect("本文")),
            "fields" => Ok(br::pick_fields_for(q[1].as_i64().unwrap_or(9))),
            other => panic!("知らない問い {other}"),
        })
    });
    Value::Array(answers.collect())
}

// ---- §9.789: 不要ファイルの掃除（一時の置き場に材料を並べ、答えと消えたファイルを比べる。時刻は「何十秒前か」に直す）----------------
fn cleanup_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::cleanup as cl;
    if fun == "failed_note" {
        return json!(cl::failed_note(&a[0]));
    }
    let t = temp_dir("cleanup");
    let now = std::time::SystemTime::now();
    let sec = now.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
    let files = obj(&a[0]);
    for d in ["local", "app"] {
        std::fs::create_dir_all(t.join(d)).unwrap();
    }
    for (name, v) in &files {
        let p = t.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let body = v[0].as_str().map_or_else(|| vec![b'x'; v[0].as_u64().unwrap() as usize], |s| s.as_bytes().to_vec());
        std::fs::write(&p, body).unwrap();
        let at = now - std::time::Duration::from_secs(v[1].as_u64().unwrap());
        std::fs::File::options().write(true).open(&p).and_then(|f| f.set_modified(at)).expect("更新時刻");
    }
    let at = cl::Places {
        local: t.join("local"),
        twins: vec![],
        work: t.join(a[6].as_str().unwrap()),
        db: t.join("app/db"),
        app: t.join("app"),
        visible: vec![t.join("vis")],
    };
    let pol = cl::policy_of(&obj(&a[1]));
    let keys = a[3].as_array().map(|k| k.iter().map(|k| k.as_str().unwrap().to_string()).collect()).unwrap_or_default();
    let want = cl::Want { keys, dry_run: a[4] == json!(true), auto_only: a[5] == json!(true) };
    let (mut out, last) = if a[2] == json!("survey") {
        (cl::survey(&at, &pol, sec, &cl::Last::default()), cl::Last::default())
    } else {
        let got = cl::run(&at, &pol, sec, &want);
        let last = if want.dry_run { cl::Last::default() } else { cl::last_of(&got, sec) };
        (got, last)
    };
    let age = |v: &Value| v.as_f64().map_or(Value::Null, |x| json!(((sec - x) / 10.0).round() as i64));
    for c in out.get_mut("categories").and_then(Value::as_array_mut).into_iter().flatten() {
        c["oldest"] = age(&c["oldest"]);
        for e in c["examples"].as_array_mut().unwrap() {
            e["mtime"] = age(&e["mtime"]);
        }
        for k in ["examples", "keptExamples"] {
            c[k].as_array_mut().unwrap().sort_by_key(|e| e["name"].as_str().unwrap().to_string());
        }
        if c["kept"].as_u64() > Some(4) {
            c["keptExamples"] = json!("many"); // 前の答えはフォルダの並び任せだった
        }
    }
    if let Some(p) = out.get_mut("places").and_then(Value::as_object_mut) {
        for v in p.values_mut() {
            *v = json!(std::path::Path::new(v.as_str().unwrap()).strip_prefix(&t).unwrap().to_string_lossy().replace('\\', "/"));
        }
        out.as_object_mut().unwrap().remove("state");
    }
    let mut gone: Vec<&String> = files.keys().filter(|n| !t.join(n).exists()).collect();
    gone.sort();
    let r = json!([out, {"lastRemoved": last.removed, "lastFreed": last.freed, "lastError": last.error, "ran": last.at.is_some()}, gone]);
    let _ = std::fs::remove_dir_all(&t);
    r
}

// ---- §9.788: 接続状況の5本（置き場を一時に作り、「いま」を固定して、答えと残ったファイルを比べる）------------------------------
fn presence_admin_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::presence_admin as pa;
    let root = temp_dir("padmin").join("presence");
    let files = obj(&a[0]);
    for (name, text) in &files {
        let p = root.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text.as_str().unwrap_or("")).unwrap();
    }
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    let rows = |v: &Value| v.as_array().map(|rs| rs.iter().map(|r| r.as_array().cloned().unwrap_or_default()).collect::<Vec<_>>());
    let local = wavelog_core::presence_files::parse_naive("2026-12-08T13:00:45").unwrap();
    let c = pa::Ctx {
        dir: root.clone(),
        source: match a[6].as_str().unwrap_or("") {
            "master" => "master",
            "schedule" => "schedule",
            _ => "local",
        },
        clk: wavelog_core::presence_write::Clock { epoch: 0.0, local },
        login: a[1]["login"].clone(),
        pc: a[1]["pc"].clone(),
        // 口は空の区分を既定へ直してから渡す（Python の`flags.get('role') or ROLE_DEFAULT`）
        role: a[1]["role"].as_str().filter(|r| !r.is_empty()).unwrap_or(wavelog_core::roles::DEFAULT).to_string(),
        mode: s(&a[1]["mode"]),
        roles: if a[2] == json!("none") { Some((vec![], false)) } else { rows(&a[2]).map(|r| (r, true)) },
        version: s(&a[4]),
        placed: s(&a[5]),
    };
    let body = obj(&a[3]);
    let r = match fun {
        "list" => pa::list(&c),
        "spread" => pa::spread(&c, &s(&a[3])),
        "disconnect" => pa::disconnect(&c, &body),
        "allow" => pa::allow(&c, &body),
        "forget" => pa::forget(&c, &body),
        _ => return json!(format!("Rust に presence_admin.{fun} がありません")),
    };
    let mut out: Value = serde_json::from_slice(&r.body).unwrap();
    if out.get("dir").is_some() {
        out["dir"] = json!("DIR");
    }
    let mut left: Vec<String> = Vec::new();
    for (d, pre) in [(root.clone(), ""), (root.join("history"), "history/")] {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten().filter(|e| e.path().is_file()) {
            left.push(format!("{pre}{}", e.file_name().to_string_lossy()));
        }
    }
    left.sort();
    let wrote: serde_json::Map<String, Value> = left
        .iter()
        .filter(|n| n.ends_with(".revoke.json") && !files.contains_key(*n))
        .map(|n| (n.clone(), serde_json::from_str(&std::fs::read_to_string(root.join(n)).unwrap()).unwrap()))
        .collect();
    std::fs::remove_dir_all(root.parent().unwrap()).ok();
    json!([r.status, out, left, wrote])
}

/// 測定記録を読む口（§9.790）: 置いたファイル・読む先・鍵ごとの写し・写す係の直近の結果 → 口の答え。道は一時の置き場を `T` に畳んで比べる。
fn records_read_call(a: &[Value]) -> Value {
    use std::collections::HashSet;
    use wavelog_core::records_read as rr;
    let t = temp_dir("records-read");
    let at = |f: &str| f.split('/').fold(t.clone(), |p, x| p.join(x)).to_string_lossy().into_owned();
    const COLS: [&str; 15] = [
        "記録ID",
        "設備",
        "ロット番号",
        "検査番号",
        "鋳造番号",
        "状態",
        "更新日時",
        "圧縮形式",
        "ペイロード",
        "登録者ID",
        "登録端末名",
        "更新者ID",
        "更新端末名",
        "登録日時",
        "更新時刻ISO",
    ];
    for (f, rows) in &obj(&a[0]) {
        let p = std::path::PathBuf::from(at(f));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let c = rusqlite::Connection::open(&p).unwrap();
        let old = rows == "legacy";
        let cols = if old { &COLS[..9] } else { &COLS[..] };
        if rows == "none" {
            c.execute_batch("VACUUM").unwrap();
            continue;
        }
        let ty = |n: &str| if matches!(n, "更新日時" | "登録日時") { "DATETIME" } else { "TEXT" };
        let ddl: Vec<String> = cols.iter().map(|n| format!("[{n}] {}", ty(n))).collect();
        c.execute_batch(&format!("CREATE TABLE [Web測定バックアップ] ({})", ddl.join(","))).unwrap();
        let one = json!([["OLD", "LS4", "L1", "K1", "C1", "完了", "2026-10-21 09:00:00", "json-full-v32", "{\"a\":1}"]]);
        for r in (if old { &one } else { rows }).as_array().unwrap() {
            let v = r.as_array().unwrap().iter().map(|x| x.as_str().map(str::to_string));
            let marks = vec!["?"; cols.len()].join(",");
            c.execute(&format!("INSERT INTO [Web測定バックアップ] VALUES ({marks})"), rusqlite::params_from_iter(v)).unwrap();
        }
    }
    let conf = &a[1];
    let list = |k: &str| -> Vec<String> { conf[k].as_array().unwrap().iter().map(|f| at(f.as_str().unwrap())).collect() };
    let w = rr::Where {
        share: (conf["share"] == true).then(|| at("share")),
        files: list("files"),
        meas: at("db/records.sqlite3"),
        export: conf["export"].as_str().map(at),
        targets: conf["targets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| (t[0].as_str().unwrap().to_string(), at(t[1].as_str().unwrap())))
            .collect(),
        written: list("written").into_iter().collect::<HashSet<_>>(),
    };
    let read = |key: &str, _: &str| conf["copies"][key].as_str().map(at);
    let items = rr::rows_of(&w, &read);
    let out = match a[2].as_str().unwrap() {
        "summary" => rr::summary(&w, items),
        "list" => rr::list(&w, items),
        "list-view" => rr::list_view(&w, items),
        "equipments" => rr::equipments(&items),
        "get" => rr::one(&w, items, a[3].as_str().unwrap()),
        _ => json!(rr::copy_report(&w, &read, &obj(&conf["items"]))),
    };
    let _ = std::fs::remove_dir_all(&t);
    // 道の区切りと一時の置き場をそろえる（Windows は `\\`）
    let root = json!(t.to_string_lossy()).to_string();
    let text = out.to_string().replace(root.trim_matches('"'), "T");
    serde_json::from_str(&text.replace("\\\\", "/")).unwrap()
}

fn date_shift_call(a: &[Value]) -> Value {
    let rows = |i: usize| -> Vec<Vec<Value>> { a[i].as_array().unwrap().iter().map(|r| r.as_array().unwrap().clone()).collect() };
    wavelog_core::records_read::date_shift(&rows(0), &rows(1), a[2].as_str().unwrap()).unwrap_or_else(|e| json!(e))
}

/// 測定実績の一覧と、ダッシュボードが数える写しの行（§9.794）。
fn actuals_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::{actuals_read as ar, dash_material as dm};
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let words = |v: &Value| -> Vec<String> { list(v).iter().map(|x| x.as_str().unwrap_or("").to_string()).collect() };
    let shown = |t: dm::Table| json!(t.by.iter().map(|(eq, rows)| json!([eq, t.names, rows])).collect::<Vec<_>>());
    match fun {
        "rows" => {
            let shifts = |eq: &str| -> Vec<Vec<Value>> { list(&a[1][eq]).iter().map(list).collect() };
            let of = |k: &str| a[2][k].as_str().unwrap_or("");
            let q = ar::Query {
                equipment: of("equipment"),
                from: of("from"),
                to: of("to"),
                calendar: of("basis") == "cal",
                times: a[3].as_object(),
            };
            json!(ar::rows_from(&ar::extract_all(&list(&a[0])), &shifts, &q).expect("行").iter().map(ar::Found::full).collect::<Vec<_>>())
        }
        "values" => Value::Object(ar::field_values(a[0].as_object().unwrap(), &words(&a[1]))),
        "catalog" => ar::catalog_from(&a[0]),
        "rec" => shown(dm::rec_table(&list(&a[0]).iter().map(obj).collect::<Vec<_>>(), &a[1], &words(&a[2]))),
        "plan" => shown(dm::plan_table(&list(&a[0]).iter().map(|x| (x[0].as_str().unwrap().to_string(), list(&x[1]))).collect::<Vec<_>>())),
        _ => json!(format!("Rust に actuals.{fun} がありません")),
    }
}

// ---- §9.795: ダッシュボードの組み・セット・外した組み込みの置き場（1つの場面＝始めの行と、人ごとの手の並び）--------------------
fn dash_store_scene(a: &[Value]) -> Value {
    use wavelog_core::{dash_store as st, dashboard_master as dm};
    let c = rusqlite::Connection::open_in_memory().unwrap();
    wavelog_core::sqlfn::register(&c).unwrap();
    let t = dm::dashboard();
    t.ensure(&c).unwrap();
    for r in a[0].as_array().unwrap() {
        let mut r = r.as_object().cloned().unwrap();
        r.insert("版".into(), json!(1));
        t.insert(&c, &r, "").unwrap();
    }
    let step = |s: &Value| -> Value {
        let who = st::Who { login: s[0][0].as_str().unwrap().into(), common: s[0][1] == true, default: s[0][2] == true };
        let x = s[3].as_object().cloned().unwrap_or_default();
        let mut out = st::trial(&c, &who, s[1].as_str().unwrap(), s[2].as_i64().unwrap(), &x, s[4].as_i64()).unwrap();
        // 書いた時刻は場面ごとに違うので落とす。組み込みの中身は最初の場面だけで見る（表が大きくなる）
        fn blank_time(v: &mut Value) {
            match v {
                Value::Object(m) => {
                    for k in ["updatedAt", "updated_at"] {
                        if let Some(t) = m.get_mut(k) {
                            *t = json!("");
                        }
                    }
                    m.values_mut().for_each(blank_time);
                }
                Value::Array(l) => l.iter_mut().for_each(blank_time),
                _ => {}
            }
        }
        blank_time(&mut out);
        if a[2] != true {
            for x in out[1].get_mut("items").and_then(Value::as_array_mut).into_iter().flatten().filter(|x| x["builtin"] == true) {
                x["body"] = Value::Null;
            }
        }
        out
    };
    Value::Array(a[1].as_array().unwrap().iter().map(step).collect())
}

// ---- ダッシュボードの集計（§9.796）: 表の中身から同じ sqlite を作って数える ------------------------------------------------
fn dash_pivot_call(fun: &str, a: &[Value]) -> Value {
    use wavelog_core::dash_equip as eq;
    let empty = Vec::new();
    match fun {
        "group_row" => match eq::clean_row(a[0].as_object().unwrap(), a[1] == json!(true)) {
            Ok(v) => json!(["ok", v]),
            Err(e) => json!(["err", e]),
        },
        "group_views" => {
            let (rows, names) = (a[0].as_array().unwrap_or(&empty), strs(&a[1]));
            let sets = eq::sets(rows);
            let within: Vec<_> =
                sets.iter().flat_map(|s| s["groups"].as_array().unwrap_or(&empty)).map(|g| eq::members_in(g, &names)).collect();
            let of = |n: &&str| eq::groups_for(rows, &json!(n));
            let by_name: Vec<Value> = ["工場別", "ｸﾞﾙｰﾌﾟ", "ライン", "無い"].iter().map(of).collect();
            json!({"sets": sets, "for": by_name, "in": within})
        }
        _ => dash_pivot_scene(a),
    }
}

fn dash_pivot_scene(a: &[Value]) -> Value {
    use wavelog_core::dash_pivot::{fields, query_many, Query};
    let d = temp_dir("dash_pivot");
    let files: Vec<PathBuf> = a[0].as_array().unwrap().iter().enumerate().map(|(i, t)| dash_pivot_db(&d, i, t)).collect();
    let now = chrono::NaiveDateTime::parse_from_str(a[2].as_str().unwrap(), "%Y-%m-%d %H:%M:%S").unwrap();
    let mut out = Vec::new();
    for ask in a[1].as_array().unwrap() {
        let parts: Vec<_> = ask[0].as_array().unwrap().iter().map(|p| dash_pivot_part(p, &files)).collect();
        let q = &ask[1];
        let calc = json!({"formulas": {"倍": "[重さ] * 2", "重軽": "if([重量] >= 1000, '重', '軽')", "倍倍": "[倍] + 1", "壊れ": "if(1", "板幅": "[板幅] + 1"},
                          "names": {"重量": "重さ"}});
        if q.is_null() {
            out.push(fields(&parts[0], &calc).unwrap());
            continue;
        }
        let get = |k: &str| q[k].clone();
        let query = Query {
            search: get("search"),
            filters: get("filters"),
            rows: get("rows"),
            cols: get("cols"),
            measures: get("measures"),
            month: q["month"].as_str().unwrap().into(),
            spread: q["box"].as_str().unwrap_or("").into(),
            period: get("period"),
            calc: get("calc"),
            equips: strs(&q["equips"]),
            egroups: get("egroups"),
            sets: get("sets"),
        };
        out.push(match query_many(&parts, &query, now) {
            Ok(mut v) => {
                v.as_object_mut().unwrap().remove("timing");
                v
            }
            Err(e) => json!({"error": e.text(), "kind": "invalid"}),
        });
    }
    std::fs::remove_dir_all(&d).ok();
    Value::Array(out)
}

fn dash_pivot_db(d: &std::path::Path, i: usize, t: &Value) -> PathBuf {
    let p = d.join(format!("{i}.sqlite3"));
    let c = rusqlite::Connection::open(&p).unwrap();
    let cols: Vec<String> = strs(&t["cols"]).iter().map(|x| format!("[{x}]")).collect();
    let name = t["table"].as_str().unwrap();
    c.execute_batch(&format!("CREATE TABLE [{name}] ({})", cols.join(", "))).unwrap();
    let sql = format!("INSERT INTO [{name}] VALUES ({})", vec!["?"; cols.len()].join(", "));
    for r in t["rows"].as_array().unwrap() {
        c.execute(&sql, rusqlite::params_from_iter(r.as_array().unwrap().iter().map(wavelog_core::sqlfn::sql_of))).unwrap();
    }
    p
}

fn dash_pivot_part(p: &Value, files: &[PathBuf]) -> wavelog_core::dash_pivot::Part {
    use std::sync::Arc;
    use wavelog_core::{dash_equip::Matcher, dash_keys::Clock, dash_keys::Equip, dash_pivot::Part, dash_pivot::Work};
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    let e = &p["equip"];
    let own = strs(&e["names"]);
    let names = if own.is_empty() { ["CR", "CR2", "L-1", "Ｌ-２", " ", "TLV"].map(String::from).to_vec() } else { own };
    let equip = match (e["name"].as_str(), e["column"].as_str()) {
        (Some(n), _) => Some(Equip::Name(n.into())),
        (_, Some(c)) => Some(Equip::Column(c.into(), Arc::new(Matcher::new(&names, e["mode"].as_str().unwrap_or("そのまま"))))),
        _ => None,
    };
    let clock = || Arc::new(Clock::new(p["shifts"].as_array().unwrap().iter().map(|r| r.as_array().unwrap().clone()).collect()));
    let work = p["work"].as_str().map(|b| Work { clock: clock(), basis: b.into(), start: String::new() });
    Part { path: files[p["db"].as_u64().unwrap() as usize].clone(), work, equip, name: text(&p["name"]), ..Default::default() }
}

/// パネルの答え（§9.797）が数える元。場面の表（`{名前: {parts, failed, equip_ok} か {fail}}`）から答える。
struct FakeSources<'a> {
    files: Vec<PathBuf>,
    all: &'a Value,
}

impl wavelog_core::dash_sources::Sources for FakeSources<'_> {
    fn parts(
        &self,
        source: &str,
        equips: &[String],
        basis: &str,
    ) -> Result<wavelog_core::dash_sources::Found, wavelog_core::dash_sources::Fail> {
        use wavelog_core::{dash_equip::norm, dash_sources::Fail, dash_sources::Found};
        let (s, fail) = (&self.all[source], |f: &Value| Fail {
            error: f[0].as_str().unwrap().into(),
            kind: Box::leak(f[1].as_str().unwrap().to_string().into_boxed_str()),
            status: f[2].as_u64().unwrap() as u16,
        });
        if s["fail"].is_array() {
            return Err(fail(&s["fail"]));
        }
        let pick: Vec<String> = equips.iter().map(|x| norm(x)).collect();
        let mine = |p: &&Value| s["work"] != true || pick.is_empty() || pick.contains(&norm(p["name"].as_str().unwrap()));
        let one = |p: &Value| {
            let mut x = p.clone();
            x["work"] = if p["shifts"].is_array() { json!(basis) } else { Value::Null };
            let mut part = dash_pivot_part(&x, &self.files);
            if let Some(w) = part.work.as_mut() {
                w.start = p["start"].as_str().unwrap_or("").into();
            }
            part
        };
        let parts: Vec<_> = s["parts"].as_array().unwrap().iter().filter(mine).map(one).collect();
        if parts.is_empty() {
            return Err(fail(&json!(["数える記録がありません。", "unknown", 404])));
        }
        Ok(Found { parts, failed: s["failed"].as_array().cloned().unwrap_or_default(), name: s["name"].as_str().unwrap().into() })
    }

    fn equip_ok(&self, source: &str) -> bool {
        self.all[source]["equip_ok"] == true
    }

    fn equipment_names(&self) -> Vec<String> {
        ["CR", "CR2", "L-1", "TLV"].map(String::from).to_vec()
    }

    fn items(&self) -> Vec<Value> {
        let one = |(k, n, e): (&str, &str, Value)| json!({"key": k, "name": n, "equip": e});
        [
            ("rec", "測定データ", json!(true)),
            ("plan", "作業予定", json!(true)),
            ("src:W", "仕掛データ", Value::Null),
            ("src:N", "素", Value::Null),
            ("src:E", "無し", json!(true)),
        ]
        .map(one)
        .to_vec()
    }
}

fn dash_answer_scene(a: &[Value]) -> Value {
    use wavelog_core::{dash_answer as da, dash_api};
    let d = temp_dir("dash_answer");
    let files = a[0].as_array().unwrap().iter().enumerate().map(|(i, t)| dash_pivot_db(&d, i, t)).collect();
    let src = FakeSources { files, all: &a[1] };
    let now = chrono::NaiveDateTime::parse_from_str(a[3].as_str().unwrap(), "%Y-%m-%d %H:%M:%S").unwrap();
    let ctx = da::Ctx { now, groups: a[4].as_array().unwrap().clone(), src: &src };
    let told = |r: da::Answer| match r {
        Ok(v) => Value::Object(v),
        Err(f) => json!({"error": f.error, "kind": f.kind, "status": f.status}),
    };
    let one = |q: &Value| match (q[0].as_str().unwrap(), &q[1]) {
        ("seen", _) => {
            let s = da::equipment_seen(&ctx);
            let names: Vec<String> = s.iter().map(|x| x["name"].as_str().unwrap().into()).collect();
            json!([s, da::equip_tree(&names, &ctx.groups)])
        }
        ("fields", p) => {
            let calc = wavelog_core::formula::clean_calc(&p["calc"]).unwrap_or_default();
            da::fields_answer(p["source"].as_str().unwrap(), &strs(&p["equips"]), &calc, &src).unwrap_or_else(|f| told(Err(f)))
        }
        (_, p) => {
            let mut v = told(dash_api::panel_answer(p, &ctx));
            let untimed = |x: &mut Value| drop(x.as_object_mut().and_then(|o| o.shift_remove("timing")));
            untimed(&mut v);
            v["groups"].as_array_mut().into_iter().flatten().for_each(untimed);
            if v["groups"].is_null() {
                v.as_object_mut().unwrap().shift_remove("groups");
            }
            v
        }
    };
    let out = a[2].as_array().unwrap().iter().map(one).collect();
    std::fs::remove_dir_all(&d).ok();
    out
}
