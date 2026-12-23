//! ダッシュボードのパネルの答え（§9.628・§9.630・§9.797）を、手で数えた答えと比べる。元は決めた中身の sqlite（本物の写しは作らない・
//! いまは 2026-10-02 12:00 に止める）。前の Python との突き合わせは `parity.rs` の dash_pivot・dash_answer。

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use wavelog_core::dash_answer::{Answer, Ctx};
use wavelog_core::dash_keys::{Clock, Equip};
use wavelog_core::dash_pivot::{Part, Work};
use wavelog_core::dash_sources::{Fail, Found, Sources};
use wavelog_core::{dash_api, dash_layout};

const A: &str = "テスト設備A";
const B: &str = "テスト設備B";
const REC: &str = "設備名,ロット番号,状態,作業開始,作業終了,作業時間（分）,用途名,縦割り数（丈数）,横割り数（条数）,良品重量,作業人数";
const PLAN: &str = "設備名,種類,状態,ロット番号,作業名,予定開始,予定終了,見積（分）,経過（分）,遅れ（分）,作業開始,作業終了,実績の出どころ";

/// 設備ごとに1つの sqlite（表 t1）。
struct Src(Vec<(&'static str, PathBuf)>);

impl Sources for Src {
    fn parts(&self, source: &str, equips: &[String], basis: &str) -> Result<Found, Fail> {
        let clock = Arc::new(Clock::new(vec![vec![
            json!(1),
            json!(""),
            json!("昼"),
            json!("07:00"),
            json!("19:00"),
            json!(1),
            json!(1),
            json!(0),
        ]]));
        let start = if source == "plan" { "予定開始" } else { "作業開始" };
        let one = |(name, path): &(&str, PathBuf)| Part {
            path: path.clone(),
            work: Some(Work { clock: clock.clone(), basis: basis.into(), start: start.into() }),
            equip: Some(Equip::Name(name.to_string())),
            name: name.to_string(),
            ..Default::default()
        };
        let parts = self.0.iter().filter(|x| equips.is_empty() || equips.iter().any(|e| e == x.0)).map(one).collect();
        Ok(Found { parts, failed: Vec::new(), name: if source == "plan" { "作業予定" } else { "測定データ" }.into() })
    }

    fn equip_ok(&self, _: &str) -> bool {
        true
    }

    fn equipment_names(&self) -> Vec<String> {
        vec![A.into(), B.into()]
    }

    fn items(&self) -> Vec<Value> {
        Vec::new()
    }
}

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("wl-dash-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Self(d)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn table(d: &Path, file: &str, names: &str, rows: &[Value]) -> PathBuf {
    let p = d.join(file);
    let c = rusqlite::Connection::open(&p).unwrap();
    let cols: Vec<String> = names.split(',').map(|x| format!("[{x}]")).collect();
    c.execute_batch(&format!("CREATE TABLE t1 ({})", cols.join(","))).unwrap();
    let sql = format!("INSERT INTO t1 VALUES ({})", vec!["?"; cols.len()].join(","));
    for r in rows {
        c.execute(&sql, rusqlite::params_from_iter(r.as_array().unwrap().iter().map(wavelog_core::sqlfn::sql_of))).unwrap();
    }
    p
}

fn ask(src: &Src, panel: Value) -> Value {
    let now = chrono::NaiveDate::from_ymd_opt(2026, 10, 2).unwrap().and_hms_opt(12, 0, 0).unwrap();
    let p = dash_layout::clean_panel(&panel, 0, dash_layout::ROWS.1).unwrap();
    let a: Answer = dash_api::panel_answer(&p, &Ctx { now, groups: Vec::new(), src });
    a.map(Value::Object).unwrap_or_else(|f| json!({"error": f.error, "status": f.status}))
}

/// 組み込みのパネル。
fn builtin(board: &str, id: &str) -> Value {
    let all: Value = serde_json::from_str(include_str!("../src/dash_builtins.json")).unwrap();
    let of = |v: &Value, k: &str, x: &str| v.as_array().unwrap().iter().find(|y| y[k] == x).unwrap().clone();
    of(&of(&all["layouts"], "key", board)["body"]["panels"], "id", id)
}

fn with(mut p: Value, more: Value) -> Value {
    for (k, v) in more.as_object().unwrap() {
        p[k] = v.clone();
    }
    p
}

/// 総計のマス（数の並び）。
fn grand(a: &Value) -> Vec<f64> {
    let list = |v: &Value| v.as_array().map_or(0, Vec::len);
    let cells = a["cells"].as_array().unwrap_or_else(|| panic!("数が無い: {a}"));
    cells
        .iter()
        .find(|c| list(&c["r"]) == 0 && list(&c["c"]) == 0)
        .map_or(Vec::new(), |c| c["v"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect())
}

fn at(t: &str) -> String {
    if t.is_empty() {
        String::new()
    } else {
        format!("2026-10-02 {t}:00")
    }
}

/// 測定データ: 設備A＝完了2（30分・300kg／60分・600kg）と編集中1（999kg）、設備B＝完了1（90分）。
fn records(d: &Dir) -> Src {
    let one = |eq: &str, i: i32, state: &str, s: &str, e: &str, min: Value, crew: &str, kg: i32| {
        json!([eq, format!("L{i}"), state, at(s), at(e), min, "用途X", "2丈", "3条", kg, crew])
    };
    let a = [
        one(A, 1, "完了", "08:00", "08:30", json!(30.0), "2名班", 300),
        one(A, 2, "完了", "09:00", "10:00", json!(60.0), "3名班", 600),
        one(A, 3, "編集中", "10:30", "", Value::Null, "2名班", 999),
    ];
    let b = [one(B, 4, "完了", "07:00", "08:30", json!(90.0), "2名班", 999)];
    Src(vec![(A, table(&d.0, "a.sqlite3", REC, &a)), (B, table(&d.0, "b.sqlite3", REC, &b))])
}

#[test]
fn records_are_counted_by_lots_time_day_and_ratio() {
    let d = Dir::new("rec");
    let src = records(&d);
    let done = json!([{"column": "状態", "op": "eq", "value": "完了"}]);
    let base = json!({"source": "rec", "equips": [A], "filters": done});
    let kpi =
        with(base.clone(), json!({"visual": "kpi", "body": {"measures": [{"agg": "lots"}, {"agg": "avg", "column": "作業時間（分）"}]}}));
    assert_eq!(grand(&ask(&src, kpi)), [2.0, 45.0], "完了の作業の本数と平均作業時間");
    let crew = with(base.clone(), json!({"visual": "none", "body": {"rows": [{"column": "作業人数"}], "measures": [{"agg": "lots"}]}}));
    let labels: Vec<Value> = ask(&src, crew)["labels"][0].as_object().unwrap().values().cloned().collect();
    assert_eq!(labels, ["2名班", "3名班"], "作業人数の呼び名");
    let today = json!({"column": "@workday", "kind": "today"});
    let day = with(
        base.clone(),
        json!({"visual": "time", "period": today, "body": {"rows": [{"column": "@workday"}], "measures": [{"agg": "lots"}]}}),
    );
    assert!(
        ask(&src, day)["cells"].as_array().unwrap().iter().any(|c| c["r"] == json!(["2026-10-02"]) && c["v"] == json!([2])),
        "作業日の段"
    );
    let gantt =
        ask(&src, json!({"source": "rec", "equips": [A], "visual": "gantt", "period": today, "body": {"measures": [{"agg": "count"}]}}));
    let eq = &gantt["equips"][0];
    assert_eq!(
        (eq["count"].clone(), eq["ops"].as_array().unwrap().len(), eq["ops"][2][5].clone()),
        (json!(3), 3, json!("r")),
        "終わりの無い作業はいままで"
    );
    assert_eq!(
        (eq["shiftMin"].clone(), eq["busyMin"].clone(), eq["rate"].clone()),
        (json!(720.0), json!(180.0), json!(0.25)),
        "30+60+90分 ÷ 12時間"
    );
    // §9.630 ④: 生産性＝良品重量の合計 ÷ 作業時間の合計（分）× 60 ＝ (300+600)/(30+60)×60（1行ずつの比の平均ではない）
    assert_eq!(grand(&ask(&src, with(builtin("home", "monthRate"), json!({"equips": [A], "filters": done})))), [600.0]);
    assert_eq!(grand(&ask(&src, with(builtin("home", "todayWeight"), json!({"equips": [A]})))), [1899.0], "本日の良品重量");
    let abc = ask(&src, with(builtin("home", "monthAbc"), json!({"equips": [A]})));
    assert_eq!(abc["all"]["items"][0]["parts"], json!(["用途X", "2丈", "3条"]), "品種は 用途名 × 丈数 × 条数");
}

/// 自設備の平均は全設備の平均と比べる: 自 45分・全 (30+60+90)/3＝60分 → 差 −15分。
#[test]
fn own_average_is_compared_with_all() {
    let d = Dir::new("mine");
    let text = builtin("mine", "mineAvg").to_string().replace("\"@mine\"", &json!(A).to_string());
    let a = ask(&records(&d), serde_json::from_str(&text).unwrap());
    assert_eq!(grand(&a), [45.0, 60.0, -15.0]);
    assert!(a["measures"].as_array().unwrap().iter().any(|m| m["name"] == "差（実績−基準）"), "{}", a["measures"]);
}

type Actual<'a> = (&'a str, &'a str, &'a str);

/// 作業予定: 完了（手入力 08:00〜09:00）・作業中（10:00〜・予定は 09:00〜）・予定（12:30〜13:30）・設備停止（13:30〜14:00）。
fn plan(d: &Dir, file: &str, run_end: &str, run_est: i32) -> Src {
    let one = |i: i32, kind: &str, state: &str, s: &str, e: &str, a: Actual, est: i32| {
        let lot = if kind == "作業" { format!("P{i}") } else { String::new() };
        let name = if lot.is_empty() { "段取り替え".into() } else { lot.clone() };
        json!([A, kind, state, lot, name, at(s), at(e), est, null, 0, at(a.0), at(a.1), a.2])
    };
    let rows = [
        one(1, "作業", "完了", "08:00", "08:50", ("08:00", "09:00", "手入力"), 60),
        one(2, "作業", "着手", "09:00", run_end, ("10:00", "", "測定データ"), run_est),
        one(3, "作業", "予定", "12:30", "13:30", ("", "", ""), 60),
        one(4, "設備停止", "予定", "13:30", "14:00", ("", "", ""), 60),
    ];
    Src(vec![(A, table(&d.0, file, PLAN, &rows))])
}

fn names(bars: &Value) -> Vec<&str> {
    bars.as_array().unwrap().iter().map(|x| x[2].as_str().unwrap()).collect()
}

#[test]
fn plan_and_actual_are_layered() {
    let d = Dir::new("plan");
    let src = plan(&d, "p.sqlite3", "12:30", 60);
    let gantt = builtin("home", "planGantt");
    let a = ask(&src, gantt.clone());
    let eq = &a["equips"][0];
    assert_eq!(names(&eq["ops"]), ["P1", "P2"], "実績の棒は完了と作業中");
    assert_eq!(eq["ops"][1][5], "r", "作業中の実績はいままで");
    assert_eq!(names(&eq["plans"]), ["P2", "P3", "段取り替え"], "予定の枠に完了は出さない");
    assert_eq!(eq["plans"][0][1], "2026-10-02 10:00:00", "作業中の予定の枠は 予定開始＋見積");
    assert!(a["sourceName"].as_str().unwrap().contains("実績"), "出どころ: {}", a["sourceName"]);
    assert_eq!(eq["from"], json!({"手入力": 1, "測定データ": 1}));
    assert!(eq.get("now").is_none(), "既定のガントは行にいまの作業を書かない（左上の「いまの作業」が言う）");
    let now = with(gantt.clone(), json!({"visual": "now", "ops": {}, "period": null}));
    let e = ask(&src, now.clone())["equips"][0].clone();
    assert_eq!(
        (e["cur"]["name"].clone(), e["cur"]["end"].clone()),
        (json!("P2"), json!("2026-10-02 11:00:00")),
        "予定完了＝作業開始＋見積"
    );
    assert_eq!(e["next"]["name"], "P3");
    let mut ops = gantt["ops"].clone();
    ops["nowRow"] = json!(true);
    assert_eq!(ask(&src, with(gantt, json!({"ops": ops})))["equips"][0]["now"]["cur"]["name"], "P2", "ガントの行も同じ答え");
    let bad = ask(&src, with(now, json!({"source": "rec"})));
    assert_eq!(bad["status"], 400);
    assert!(bad["error"].as_str().unwrap().contains("作業予定"), "{bad}");
    let first = builtin("home", "now");
    assert_eq!((&first["visual"], &first["x"], &first["y"]), (&json!("now"), &json!(0), &json!(0)), "既定の左上は「いまの作業」");
}

/// 作業中の予定完了（10:00＋180分＝13:00）がいま（12:00）より後なら、後ろの予定をその分ずらして見せる（12:30 → 13:30）。
#[test]
fn plans_behind_a_long_work_are_pushed() {
    let d = Dir::new("push");
    let src = plan(&d, "q.sqlite3", "12:00", 180);
    let gantt = builtin("home", "planGantt");
    let e = ask(&src, with(gantt.clone(), json!({"visual": "now", "ops": {}, "period": null})))["equips"][0].clone();
    assert_eq!((e["next"]["start"].clone(), e["shift"].clone()), (json!("2026-10-02 13:30:00"), json!(60.0)));
    let g = ask(&src, gantt)["equips"][0]["plans"].as_array().unwrap().iter().find(|x| x[2] == "P3").unwrap().clone();
    assert_eq!((g[0].clone(), g[1].clone()), (json!("2026-10-02 13:30:00"), json!("2026-10-02 14:30:00")), "ガントの予定の枠も同じだけ");
}

#[test]
fn a_broken_file_is_skipped_when_there_are_others() {
    let d = Dir::new("bad");
    let mut src = records(&d);
    let bad = d.0.join("bad.sqlite3");
    std::fs::write(&bad, b"not a database").unwrap();
    src.0[1] = (B, bad);
    let p = |eq: Value| json!({"source": "rec", "visual": "none", "equips": eq, "body": {"rows": [{"column": "@equip"}], "measures": [{"agg": "count"}]}});
    let a = ask(&src, p(json!([])));
    assert_eq!((grand(&a), a["skipped"][0]["name"].clone()), (vec![3.0], json!(B)), "{a}");
    assert_eq!(ask(&src, p(json!([B])))["status"], 503);
}
