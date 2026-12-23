//! ダッシュボードが数える写し（測定データ`rec`・作業予定`plan`・§9.794）。設備ごとに1つの表を持つ sqlite を作業フォルダへ作る。
//!
//! 約束:
//!   * 材料が前と同じなら作らない（材料の指紋）。元ごとに作るのは同時に1本——画面はパネルを全部いっせいに問い合わせる（§9.631）
//!   * 写しの名前は**中身の指紋**。数えている最中の写しを置き換えない（前の写しも`KEEP_FILES`本まで残す）
//!   * 測定データの行は測定実績の一覧（[`crate::actuals_read`]）、作業予定の行は作業スケジュールの俯瞰と同じ読み方。ここで数え直さない
//!   * 行の無い設備も表を持つ（数は 0 と答える・「無い」と断らない）
//!
//! 数えるのは Python の`backend/dashboard/`（口`POST /__core/dashboard/material`が写しの場所を渡す）。
//! 行の形は凍結した試験表（`actuals`）で見張る。

use crate::actuals_read::{self as ar, first, Item};
use crate::filter_sql::qi;
use crate::master_http::body_of;
use crate::plan_service::{try_open, Env, Opened};
use crate::pyish::{py_float, py_str, py_str_or_empty, py_strip, truthy};
use crate::schedule_state::{parse_dt, JOIN_TIMES_FROM};
use crate::{
    datasource, env, equipment_master, master, match_io, paths, plan_live, plan_read, records_read, schedule_actuals, sqlfn, Ask, Reply,
};
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const KEEP_FILES: usize = 3;
const NO_EQUIPMENT: &str = "（設備なし）";
const GOOD_WEIGHT: &str = "良品重量";
const GOOD_WEIGHT_SOURCE: &str = "BOX実績_良品重量";

/// 測定データの芯の列（操業データ項目の顔ぶれで消えない）。丈数・条数は単位つきの字（図の軸・表で単位を推測させない）。
const REC_CORE: [&str; 18] = [
    "記録ID",
    "設備名",
    "ロット番号",
    "状態",
    "作業開始",
    "作業終了",
    "作業時間（分）",
    "作業日",
    "直",
    "品種",
    "用途名",
    "縦割り数（丈数）",
    "横割り数（条数）",
    "良品重量",
    "作業人数",
    "オペレータ",
    "入力内容",
    "更新日時",
];
/// 芯の列と同じ値の候補（列にしない）。
const REC_SKIP: [&str; 16] = [
    "calc.equipment",
    "calc.workStart",
    "calc.workEnd",
    "calc.workDuration",
    "calc.status",
    "calc.updatedAt",
    "calc.crewSize",
    "workTime.startAt",
    "workTime.endAt",
    "updatedAt",
    "basic.lotNo",
    "basic.purposeName",
    "settings.crewSize",
    "settings.operator",
    "settings.measureType",
    "qualityInfo",
];
/// 作業予定の芯の列。作業名＝ロット番号（設備停止・申し送りは題名）、記録ID＝この行に当たった測定の記録。
const PLAN_CORE: [&str; 18] = [
    "設備名",
    "種類",
    "状態",
    "ロット番号",
    "検査番号",
    "鋳造番号",
    "題名",
    "作業名",
    "予定開始",
    "予定終了",
    "見積（分）",
    "経過（分）",
    "遅れ（分）",
    "作業開始",
    "作業終了",
    "実績の出どころ",
    "備考",
    "記録ID",
];

/// 設備 → 行（どの設備も同じ列）。
pub struct Table {
    pub names: Vec<String>,
    pub by: Vec<(String, Vec<Vec<Value>>)>,
}

/// 用意できない理由（`kind` は画面の出し分け・`status` は状態コード）。
#[derive(Clone, Debug, PartialEq)]
pub struct Fail {
    pub error: String,
    pub kind: &'static str,
    pub status: u16,
}

fn fail(error: impl Into<String>) -> Fail {
    Fail { error: error.into(), kind: "error", status: 503 }
}

fn sub<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(&Value::Null)
}

/// ISO の日時 → `YYYY-MM-DD HH:MM:SS`（地方時）。読めなければ字のまま。
fn stamp(v: &Value) -> Value {
    let s = py_str_or_empty(v);
    let s = py_strip(&s);
    json!(parse_dt(s).ok().flatten().map_or_else(|| s.to_string(), |t| t.format("%Y-%m-%d %H:%M:%S").to_string()))
}

/// 表のセルに入る値（入れ子は空の字）。
fn cell(v: &Value) -> Value {
    if v.is_object() || v.is_array() {
        json!("")
    } else {
        v.clone()
    }
}

/// 名前 → 列の名前。SQLite の`[…]`は`]`を書けない（「幅[mm]」という項目が1つあるだけで写しごと作れなかった）ので、全角にして見せる。
fn column(name: &str) -> String {
    name.replace(']', "］")
}

/// 列の名前は大文字小文字を区別しない（SQLite）。新しい名前なら控えて真。
fn fresh(seen: &mut HashSet<String>, name: &str) -> bool {
    seen.insert(name.to_ascii_lowercase())
}

// ---- 測定データ ------------------------------------------------------------------------------------------------------

/// 良品重量: 記録の操業データ → 仕掛の「BOX実績_良品重量」→ 名前に「良品重量」を含む仕掛の列。数に読めた最初の値（0 も 0 として返す）。
fn good_weight(item: &Item) -> Value {
    let (op, src) = (ar::get(item, "opData"), ar::get(item, "source"));
    let others = src.as_object().into_iter().flatten().filter(|(k, _)| k.contains(GOOD_WEIGHT) && *k != GOOD_WEIGHT_SOURCE).map(|(_, v)| v);
    let cands = [sub(op, GOOD_WEIGHT), sub(src, GOOD_WEIGHT_SOURCE)].into_iter().chain(others);
    cands.filter_map(|v| py_float(&py_str(v).replace(',', ""))).find(|f| f.is_finite()).map_or(Value::Null, |f| json!(f))
}

fn rec_core(item: &Item) -> Vec<Value> {
    let (basic, st) = (ar::get(item, "basic"), ar::get(item, "settings"));
    let word = |v: &Value| py_strip(&py_str_or_empty(v)).to_string();
    let or = |s: String, other: &str| if s.is_empty() { other.to_string() } else { s };
    let count = |k: &str| or(py_str_or_empty(sub(st, k)), "1");
    let (purpose, v, h) = (or(word(sub(basic, "purposeName")), "用途未設定"), count("verticalCount"), count("horizontalCount"));
    let crew = word(sub(st, "crewSize"));
    let of = |k: &str| first(&[ar::get(item, k)]);
    vec![
        of("id"),
        of("equipment"),
        of("lotNo"),
        of("status"),
        stamp(ar::get(item, "workStart")),
        stamp(ar::get(item, "workEnd")),
        ar::get(item, "durationMin").clone(),
        of("workDate"),
        of("shift"),
        json!(format!("{purpose} / {v}丈×{h}条")),
        json!(purpose),
        json!(format!("{v}丈")),
        json!(format!("{h}条")),
        good_weight(item),
        json!(if crew.is_empty() || crew == "-" { "人数未設定".to_string() } else { format!("{crew}名班") }),
        json!(or(word(sub(st, "operator")), "-")),
        json!(or(word(sub(st, "measureType")), "-")),
        stamp(&first(&[ar::get(item, "updatedAt"), ar::get(item, "updatedAtDb")])),
    ]
}

/// 候補の列（名前・道）。芯と同じ値の物・同じ名前の3つ目は出さない。
fn rec_columns(groups: &Value) -> Vec<(String, String)> {
    let mut seen: HashSet<String> = REC_CORE.iter().map(|n| n.to_ascii_lowercase()).collect();
    let mut out = Vec::new();
    for g in groups.as_array().into_iter().flatten() {
        for it in sub(g, "items").as_array().into_iter().flatten() {
            let (path, label) = (py_str_or_empty(sub(it, "path")), py_str_or_empty(sub(it, "label")));
            let label = py_strip(&label).to_string();
            if path.is_empty() || label.is_empty() || REC_SKIP.contains(&path.as_str()) {
                continue;
            }
            let long = format!("{label}（{}）", py_str(&first(&[sub(g, "group"), &json!(path)])));
            if let Some(name) = [label, long].into_iter().map(|n| column(&n)).find(|n| fresh(&mut seen, n)) {
                out.push((name, path));
            }
        }
    }
    out
}

/// 実績の行 → 設備ごとの表。並びは設備マスタの順、マスタに無い設備は名前順で後ろ。
pub fn rec_table(items: &[Item], groups: &Value, equipments: &[String]) -> Table {
    let extra = rec_columns(groups);
    let names = REC_CORE.iter().map(|s| s.to_string()).chain(extra.iter().map(|(n, _)| n.clone())).collect();
    let mut by: Vec<(String, Vec<Vec<Value>>)> = Vec::new();
    for n in equipments {
        if !by.iter().any(|(e, _)| e == n) {
            by.push((n.clone(), Vec::new()));
        }
    }
    let known = by.len();
    for it in items {
        let eq = Some(py_str_or_empty(ar::get(it, "equipment"))).filter(|e| !e.is_empty()).unwrap_or_else(|| NO_EQUIPMENT.into());
        let at = by.iter().position(|(e, _)| *e == eq).unwrap_or_else(|| {
            by.push((eq, Vec::new()));
            by.len() - 1
        });
        let values = extra.iter().map(|(_, p)| cell(&ar::field_value(it, p)));
        by[at].1.push(rec_core(it).into_iter().chain(values).collect());
    }
    by[known..].sort_by(|a, b| a.0.cmp(&b.0));
    Table { names, by }
}

fn build_rec() -> Result<Table, Fail> {
    let found = ar::rows(&ar::Query::default()).map_err(|e| fail(format!("実績データを読めませんでした: {e}")))?;
    let items: Vec<Item> = found.iter().map(ar::Found::full).collect();
    let groups = ar::catalog("")["groups"].take();
    let c = datasource::dbs().and_then(|d| master::open(&d.master_path).ok());
    // 設備マスタを読めなければ、記録に在る設備だけで数える（使う機能を問わない＝空の名前）
    let names = c.and_then(|c| equipment_master::names_using(&c, "").ok()).unwrap_or_default();
    Ok(rec_table(&items, &groups, &names))
}

// ---- 作業予定 --------------------------------------------------------------------------------------------------------

/// 予定の行の実績 → 出どころの字。始まっていなければ空。
fn actual_from(a: &Value) -> Value {
    if !truthy(sub(a, "startAt")) {
        return json!("");
    }
    if sub(a, "endFrom") == JOIN_TIMES_FROM {
        return json!("実績データ（取り込み）");
    }
    first(&[sub(a, "source"), sub(a, "startFrom"), &json!("測定データ")])
}

fn plan_core(eq: &str, e: &Value) -> Vec<Value> {
    let (a, of) = (sub(e, "actual"), |k: &str| first(&[sub(e, k)]));
    let late = Some(sub(e, "overdueMinutes")).filter(|v| truthy(v)).cloned().unwrap_or(json!(0));
    vec![
        json!(eq),
        of("kind"),
        of("state"),
        of("lotNo"),
        of("inspectionNo"),
        of("castingNo"),
        of("title"),
        first(&[sub(e, "lotNo"), sub(e, "title")]),
        stamp(sub(e, "plannedStart")),
        stamp(sub(e, "plannedEnd")),
        sub(sub(e, "estimate"), "minutes").clone(),
        sub(a, "elapsedMinutes").clone(),
        late,
        stamp(sub(a, "startAt")),
        stamp(sub(a, "endAt")),
        actual_from(a),
        of("remark"),
        of("actualRecordId"),
    ]
}

/// 設備ごとの予定の行 → 表。写しの明細に在る項目も列にする（子ロットは時刻を持たないので数えない）。
pub fn plan_table(per: &[(String, Vec<Value>)]) -> Table {
    let mut seen: HashSet<String> = PLAN_CORE.iter().map(|n| n.to_ascii_lowercase()).collect();
    let mut extra: Vec<(String, String)> = Vec::new(); // 列の名前・明細の鍵
    for (k, v) in per.iter().flat_map(|(_, es)| es).filter_map(|e| sub(e, "detail").as_object()).flatten() {
        if !v.is_object() && !v.is_array() && fresh(&mut seen, &column(k)) {
            extra.push((column(k), k.clone()));
        }
    }
    let row = |eq: &str, e: &Value| -> Vec<Value> {
        plan_core(eq, e).into_iter().chain(extra.iter().map(|(_, k)| cell(sub(sub(e, "detail"), k)))).collect()
    };
    let by =
        per.iter().map(|(eq, es)| (eq.clone(), es.iter().filter(|e| sub(e, "parentId").is_null()).map(|e| row(eq, e)).collect())).collect();
    Table { names: PLAN_CORE.iter().map(|s| s.to_string()).chain(extra.into_iter().map(|(n, _)| n)).collect(), by }
}

/// 作業予定を使う設備ごとの予定の行（作業スケジュールの俯瞰と同じ読み方・モデルは予定の時刻に効くので同じ物を渡す）。
pub fn plan_entries(env: &dyn Env) -> Result<Vec<(String, Vec<Value>)>, Fail> {
    let Some(Opened { shared, master, .. }) = try_open(env).map_err(fail)? else {
        return Err(Fail {
            error: "作業予定の共有先が未設定です（マスタ管理 > パス設定）。".into(), kind: "unknown", status: 404
        });
    };
    let bad = |e: String| fail(format!("作業予定を読めません: {e}"));
    let names = equipment_master::names_using(&master, "schedule").map_err(|e| bad(e.to_string()))?;
    let (now, rows) = (env.now(), env.backup_rows());
    let index = schedule_actuals::build_actual_index(&rows);
    let at = env.stamp();
    let models = crate::lf_model::Models::new(&rows, &at).ok();
    let (conf, defs) = (env.conf(), env.finish_defs());
    let lookup = |d: &Value, p: &Value| env.lookup(d, p, &defs);
    let one = |name: String| -> Result<(String, Vec<Value>), String> {
        let equipment = json!(name);
        let model = models.as_ref().and_then(|m| m.of(&equipment));
        let mut plan = plan_read::read_expand(&plan_read::Source {
            shared: &shared,
            master: &master,
            equipment: &equipment,
            now,
            index: &index,
            conf: &conf,
            lookup: &lookup,
            model: model.as_ref(),
            history: None,
            history_hours: Value::Null,
            include_unplanned: true,
            datetime_cols: true,
        })?;
        let entries = plan.get_mut("entries").and_then(Value::as_array_mut).map(std::mem::take).unwrap_or_default();
        Ok((name, entries))
    };
    names.into_iter().map(one).collect::<Result<_, _>>().map_err(bad)
}

fn build_plan() -> Result<Table, Fail> {
    let resolve = match_io::DbsResolve;
    let wk = match_io::work_key();
    plan_entries(&plan_live::Live::new(&resolve, &wk)).map(|per| plan_table(&per))
}

/// 記録ID → `{start, end, from}`（予定の行に当たった記録の、ガントと同じ作業開始・作業終了）。
fn times_of(t: &Table) -> Map<String, Value> {
    let at = |n: &str| PLAN_CORE.iter().position(|c| *c == n).unwrap_or_default();
    let (id, start, end, from) = (at("記録ID"), at("作業開始"), at("作業終了"), at("実績の出どころ"));
    let rows = t.by.iter().flat_map(|(_, rows)| rows).filter(|r| truthy(&r[id]) && (truthy(&r[start]) || truthy(&r[end])));
    rows.map(|r| (py_str(&r[id]), json!({"start": r[start], "end": r[end], "from": r[from]}))).collect()
}

// ---- 写しを作る ------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Rec,
    Plan,
}

#[derive(Clone)]
struct Made {
    /// 材料の指紋（同じなら作らない）。
    inputs: String,
    path: PathBuf,
    tables: Vec<(String, String)>,
    times: Arc<Map<String, Value>>,
    /// 起動してから作った回数（網が「作り直していない」ことを見る）。
    count: u64,
}

static MADE: [Mutex<Option<Made>>; 2] = [Mutex::new(None), Mutex::new(None)];

fn file_mark(p: &Path) -> String {
    let m = std::fs::metadata(p).ok();
    let t = m.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    format!("{}|{}|{}", p.display(), t.map_or(0, |t| t.as_nanos()), m.map_or(0, |m| m.len()))
}

/// 材料の指紋。**共有のファイルは開かない**。作業予定は、手元の写しと「いま」の分（予定の時刻は「いま」から引き直す）も見る——
/// 共有の予定を取り直すか確かめるのは作り直すときだけ＝1分に1回まで。
fn inputs(kind: Kind, work: &Path) -> String {
    let master = datasource::dbs().map(|d| file_mark(&d.master_path)).unwrap_or_default();
    let base = format!("{}\n{master}", records_read::version());
    match kind {
        Kind::Rec => base,
        Kind::Plan => {
            let now = chrono::Local::now().format("%Y-%m-%d %H:%M");
            format!("{base}\n{}\n{now}", file_mark(&work.join(plan_live::CACHE_NAME)))
        }
    }
}

/// 表 → 写しのファイル（在ればそのまま使う）。
fn write(dir: &Path, prefix: &str, t: &Table) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mark = Sha1::digest(serde_json::to_vec(&(&t.names, &t.by)).map_err(|e| e.to_string())?);
    let mark: String = mark.iter().take(8).map(|b| format!("{b:02x}")).collect();
    let path = dir.join(format!("{prefix}-{mark}.sqlite3"));
    if !path.exists() {
        let tmp = path.with_extension("tmp");
        if tmp.exists() {
            std::fs::remove_file(&tmp).map_err(|e| e.to_string())?;
        }
        fill(&tmp, t).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    }
    tidy(dir, prefix, &path);
    Ok(path)
}

fn fill(path: &Path, t: &Table) -> rusqlite::Result<()> {
    let mut c = Connection::open(path)?;
    let tx = c.transaction()?;
    let cols: Vec<String> = t.names.iter().map(|n| qi(n)).collect();
    let marks = vec!["?"; cols.len()].join(",");
    for (i, (_, rows)) in t.by.iter().enumerate() {
        let name = qi(&table_name(i));
        tx.execute(&format!("CREATE TABLE {name} ({})", cols.join(", ")), [])?;
        let mut st = tx.prepare(&format!("INSERT INTO {name} VALUES ({marks})"))?;
        for r in rows {
            st.execute(params_from_iter(r.iter().map(sqlfn::sql_of)))?;
        }
    }
    tx.commit()?;
    c.close().map_err(|(_, e)| e)
}

fn table_name(i: usize) -> String {
    format!("t{}", i + 1)
}

/// 古い写しを消す（数えている最中の問い合わせが読み終えるまで、新しいほうから残す）。消せない物は次の写しのときにもう一度。
fn tidy(dir: &Path, prefix: &str, keep: &Path) {
    let head = format!("{prefix}-");
    let ours = |p: &PathBuf| {
        p != keep && p.extension().is_some_and(|x| x == "sqlite3") && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&head))
    };
    let mut olds: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().filter_map(|e| Some(e.ok()?.path())).filter(ours).collect();
    olds.sort_by_key(|p| std::cmp::Reverse(std::fs::metadata(p).and_then(|m| m.modified()).ok()));
    for p in olds.into_iter().skip(KEEP_FILES - 1) {
        let _ = std::fs::remove_file(p); // 開いている問い合わせがあれば消せない（次の写しのときに消える）
    }
}

fn material(kind: Kind) -> Result<Made, Fail> {
    let root = env::root().ok_or_else(|| fail("アプリの置き場がまだ決まっていません。"))?;
    let work = paths::work_dir(root, &paths::std_env);
    let mut made = MADE[kind as usize].lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = made.as_ref().filter(|m| m.path.exists() && m.inputs == inputs(kind, &work)) {
        return Ok(m.clone());
    }
    let (prefix, table) = match kind {
        Kind::Rec => ("rec", build_rec()?),
        Kind::Plan => ("plan", build_plan()?),
    };
    let path = write(&work.join("dashboard"), prefix, &table).map_err(|e| fail(format!("ダッシュボードの写しを作れません: {e}")))?;
    let m = Made {
        // 指紋は作った後に取り直す（作業予定は作る中で手元の写しを新しくする。前の指紋のままだと次の問い合わせでもう1回作る）
        inputs: inputs(kind, &work),
        path,
        tables: table.by.iter().enumerate().map(|(i, (eq, _))| (eq.clone(), table_name(i))).collect(),
        times: Arc::new(if kind == Kind::Plan { times_of(&table) } else { Map::new() }),
        count: made.as_ref().map_or(0, |m| m.count) + 1,
    };
    *made = Some(m.clone());
    Ok(m)
}

/// 数える写し → (ファイル, [(設備, 表)])。材料が同じなら作らない。
pub(crate) fn file_of(kind: Kind) -> Result<(PathBuf, Vec<(String, String)>), Fail> {
    material(kind).map(|m| (m.path, m.tables))
}

/// 測定実績の一覧が、記録に無い時刻を補う材料。作業予定が未設定・読めないときは空（記録の時刻だけで出す）。
pub fn plan_times() -> Arc<Map<String, Value>> {
    material(Kind::Plan).map(|m| m.times).unwrap_or_default()
}

/// 口 `POST /__core/dashboard/material`（`{kind: rec|plan}`）→ `{path, tables: [[設備, 表]…], made}`。用意できなければ `fail`。
pub fn material_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let kind = match x.get("kind").and_then(Value::as_str) {
        Some("rec") => Kind::Rec,
        Some("plan") => Kind::Plan,
        _ => return Reply::json(400, &json!({"error": "kind は rec か plan です。"})),
    };
    Reply::json(
        200,
        &match material(kind) {
            Ok(m) => json!({"ok": true, "path": m.path.to_string_lossy(), "tables": m.tables, "made": m.count}),
            Err(f) => json!({"ok": true, "fail": {"error": f.error, "kind": f.kind, "status": f.status}}),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(names: &[&str], rows: Vec<Vec<Value>>) -> Table {
        Table { names: names.iter().map(|s| s.to_string()).collect(), by: vec![("設備A".into(), rows), ("設備B".into(), vec![])] }
    }

    #[test]
    fn 写しは中身で名前が決まり_古い物から片付く() {
        let d = std::env::temp_dir().join(format!("wl-dash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let one = table(&["a[b］", "数"], vec![vec![json!("x"), json!(1.5)], vec![Value::Null, json!(true)]]);
        let p = write(&d, "rec", &one).unwrap();
        assert_eq!(write(&d, "rec", &one).unwrap(), p, "同じ中身なら同じファイル");
        let c = Connection::open(&p).unwrap();
        let got: (i64, f64) = c.query_row("SELECT count(*), sum([数]) FROM [t1]", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(got, (2, 2.5));
        assert_eq!(c.query_row("SELECT count(*) FROM [t2]", [], |r| r.get::<_, i64>(0)).unwrap(), 0, "行の無い設備も表を持つ");
        drop(c);
        std::fs::write(d.join("plan-x.sqlite3"), "").unwrap();
        let made: Vec<PathBuf> = (0..5).map(|i| write(&d, "rec", &table(&["n"], vec![vec![json!(i)]])).unwrap()).collect();
        let left: Vec<String> = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(made[4].exists());
        assert_eq!(left.iter().filter(|n| n.starts_with("rec-")).count(), KEEP_FILES, "{left:?}");
        assert!(left.contains(&"plan-x.sqlite3".to_string()), "ほかの元の写しは触らない");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn 大文字小文字だけ違う列は作らない() {
        let e = |d: Value| json!({"id": 1, "detail": d, "parentId": null});
        let t = plan_table(&[("設備A".into(), vec![e(json!({"lotNo": 1, "LotNo": 2})), e(json!({"LOTNO": 3}))])]);
        assert_eq!(t.names.len(), PLAN_CORE.len() + 1);
        let g = json!([{"group": "群", "items": [{"path": "source.a", "label": "Ab"}, {"path": "source.b", "label": "aB"}, {"path": "source.c", "label": "AB"}]}]);
        let names: Vec<String> = rec_columns(&g).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["Ab", "aB（群）"]);
        let g = json!([{"group": "群", "items": [{"path": "source.a", "label": "幅[mm]"}]}]);
        assert_eq!(rec_columns(&g), [("幅[mm］".to_string(), "source.a".to_string())], "閉じ括弧は全角（道は元のまま）");
    }

    #[test]
    fn 予定の実績は記録ごとに引ける() {
        let per = vec![(
            "設備A".to_string(),
            vec![
                json!({"actualRecordId": "R1", "actual": {"startAt": "2026-10-01T08:00:00", "source": "手入力"}, "parentId": null}),
                json!({"actualRecordId": "R2", "actual": null, "parentId": null}),
            ],
        )];
        let t = times_of(&plan_table(&per));
        assert_eq!(json!(t), json!({"R1": {"start": "2026-10-01 08:00:00", "end": "", "from": "手入力"}}));
    }
}
