//! 一覧の問い合わせ（`GET /api/table`）と、元データの列の読み方（§9.66・§9.94・§9.105・§9.113・§9.785）:
//!
//!  1. 列は開いた元データの物（同じ名前の表を持つ別のファイルと取り違えない）・セルの値は元のファイルと同じ
//!  2. `columns=` は返す量だけを減らす。絞り込みは返さない列でも効く・無い列だけなら素通し
//!  3. `starts_any`（この先頭のどれか）は、1つずつ引いたのと同じ結果
//!  4. 検索・絞り込み・並べ替えが、その元データの列で効く
//!  5. 列の名前は、絞り込み・並べ替え・結合のどの組み合わせでも1つずつ。結合で足した列は名前も返す
//!  6. 品質データ分析は一覧と同じ件数を数え、読む先は共有の元でなく手元の写し

use crate::app::{url, App};
use crate::kit::{Net, Temp};
use crate::source_lab::{columns, desk, file, real, table, QUALITY, QUALITY_TABLE, WORK};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use wavelog_core::lot_identity::ROW_KEY;

pub fn run(t: &mut Net) {
    let dir = Temp::new("tablequery");
    let mut a = desk(&dir);
    cells(t, &mut a);
    fewer(t, &mut a);
    starts(t, &mut a);
    narrow(t, &mut a);
    unique(t, &mut a);
    analysis(t, &mut a);
}

fn rows(j: &Value) -> &[Value] {
    j["rows"].as_array().map_or(&[], Vec::as_slice)
}

/// 行が持つ列の名前（ロットを比べるための鍵は列ではない）。
fn keys(j: &Value) -> BTreeSet<String> {
    rows(j).iter().flat_map(|r| r.as_object().into_iter().flatten().map(|(k, _)| k.clone())).filter(|k| k != ROW_KEY).collect()
}

fn filter(column: &str, op: &str, value: &str) -> String {
    json!([{"column": column, "op": op, "value": value}]).to_string()
}

fn text(v: &Value) -> String {
    v.as_str().map_or_else(|| v.to_string(), str::to_string)
}

/// 1
fn cells(t: &mut Net, a: &mut App) {
    let first = [table(a, WORK, &[]), table(a, QUALITY, &[])];
    let again = [table(a, QUALITY, &[]), table(a, WORK, &[])];
    let same = columns(&first[0]) == columns(&again[1]) && columns(&first[1]) == columns(&again[0]);
    t.rec("開く順番を変えても、列は変わらない", same && columns(&first[0]) != columns(&first[1]), "");
    for (key, j) in [(WORK, &first[0]), (QUALITY, &first[1])] {
        let (names, want) = real(key, rows(j).len());
        t.rec(&format!("{key}: 列は元のファイルのとおり"), columns(j) == names, format!("{}列", names.len()));
        let differ = |(w, g): (&serde_json::Map<String, Value>, &Value)| w.iter().find(|(k, v)| g[k.as_str()] != **v).map(|(k, _)| k.clone());
        let bad: Vec<String> = want.iter().zip(rows(j)).filter_map(differ).collect();
        t.rec(&format!("{key}: セルの値は元のファイルと同じ（別の列へ入らない）"), bad.is_empty() && want.len() == 50, format!("{}行 {bad:?}", want.len()));
    }
}

/// 2
fn fewer(t: &mut Net, a: &mut App) {
    let base = table(a, WORK, &[]);
    let (lot, other) = ("ロット番号", "鋳造番号");
    let j = table(a, WORK, &[("columns", lot)]);
    let only = columns(&j) == [lot] && keys(&j).into_iter().collect::<Vec<_>>() == [lot];
    t.rec("columns= で頼んだ列だけが返る（行の中身も）", only && j["count"] == base["count"], format!("{:?} {}件", columns(&j), j["count"]));
    let f = filter(other, "eq", &text(&base["rows"][0][other]));
    let (few, all) = (table(a, WORK, &[("columns", lot), ("filters", &f)]), table(a, WORK, &[("filters", &f)]));
    let n = few["count"].as_i64().unwrap_or(0);
    t.rec("返さない列でも絞り込みは効く", few["count"] == all["count"] && n >= 1 && few["count"] != base["count"], format!("{n}件"));
    let j = table(a, WORK, &[("columns", "存在しない列")]);
    t.rec("無い列だけを頼まれたら素通しする（空の表を返さない）", columns(&j) == columns(&base), format!("{}列", columns(&j).len()));
}

/// 3
fn starts(t: &mut Net, a: &mut App) {
    let lot = "ロット番号";
    let heads: BTreeSet<String> = rows(&table(a, WORK, &[])).iter().map(|r| text(&r[lot]).chars().take(4).collect()).collect();
    let pick: Vec<String> = heads.into_iter().take(2).collect();
    let mut found = |op: &str, v: &str| -> (BTreeSet<String>, i64) {
        let f = filter(lot, op, v);
        let j = table(a, WORK, &[("page_size", "500"), ("columns", lot), ("filters", &f)]);
        (rows(&j).iter().map(|r| text(&r[lot])).collect(), j["count"].as_i64().unwrap_or(-1))
    };
    let one: BTreeSet<String> = pick.iter().flat_map(|p| found("starts", p).0).collect();
    let (many, n) = found("starts_any", &pick.join(","));
    t.rec("starts_any は1つずつ引いた結果と同じになる", many == one && pick.len() == 2, format!("{pick:?} {}件", many.len()));
    t.rec("starts_any は実際に絞れている（全件ではない）", 0 < n && n < 2003, n.to_string());
    let (_, n) = found("starts_any", "");
    t.rec("starts_any の値が空なら 0件（落ちない）", n == 0, n.to_string());
}

/// 4
fn narrow(t: &mut Net, a: &mut App) {
    let col = "ロット番号";
    let lot = text(&table(a, QUALITY, &[])["rows"][3][col]);
    let j = table(a, QUALITY, &[("search", &lot)]);
    let hit = rows(&j).iter().any(|r| r[col] == lot.as_str());
    t.rec("品質データの検索は、品質データの列を探す", hit && j["count"].as_i64().is_some_and(|n| (1..2000).contains(&n)), format!("{} {}件", lot, j["count"]));
    let f = filter(col, "eq", &lot);
    let j = table(a, QUALITY, &[("filters", &f)]);
    let all = !rows(&j).is_empty() && rows(&j).iter().all(|r| r[col] == lot.as_str());
    t.rec("品質データの絞り込みは条件どおり", j["filters_applied"] == 1 && all, format!("{}件", j["count"]));
    for dir in ["asc", "desc"] {
        let j = table(a, QUALITY, &[("sort", "測定者"), ("sort_dir", dir)]);
        let got: Vec<String> = rows(&j).iter().map(|r| text(&r["測定者"])).collect();
        let mut want = got.clone();
        want.sort();
        if dir == "desc" {
            want.reverse();
        }
        t.rec(&format!("品質データの並べ替え（{dir}）"), got == want, format!("{:?}", got.first()));
    }
}

/// 5
fn unique(t: &mut Net, a: &mut App) {
    let j = table(a, WORK, &[("join_quality", "1")]);
    let info = &j["joinQuality"];
    let added: Vec<String> = info["addedColumnNames"].as_array().into_iter().flatten().map(text).collect();
    let quality = columns(&table(a, QUALITY, &[]));
    let known = !added.is_empty() && added.iter().all(|c| quality.contains(c) && columns(&j).contains(c));
    t.rec("結合で足した列は、名前と数を返す（品質データに在る列だけ）", info["applied"] == true && known && info["addedColumns"] == added.len(), format!("{added:?}"));
    let (sort, join) = ([("sort", "ロット番号"), ("sort_dir", "desc")], ("join_quality", "1"));
    let cases: [(&str, Vec<(&str, &str)>); 6] = [
        ("素の一覧", vec![]),
        ("絞り込み", vec![("search", "A")]),
        ("並べ替え", sort.to_vec()),
        ("絞り込み＋並べ替え", [&[("search", "A")], &sort[..]].concat()),
        ("結合", vec![join]),
        ("結合＋絞り込み＋並べ替え", [&[join, ("search", "A")], &sort[..]].concat()),
    ];
    for (what, more) in cases {
        let j = table(a, WORK, &more);
        let list = columns(&j);
        let set: BTreeSet<String> = list.iter().cloned().collect();
        let ok = set.len() == list.len() && !rows(&j).is_empty() && keys(&j).is_subset(&set);
        t.rec(&format!("列の名前は1つずつで、行に知らない鍵が無い（{what}）"), ok, format!("{}列 {}行", list.len(), rows(&j).len()));
    }
}

/// 6
fn analysis(t: &mut Net, a: &mut App) {
    let j = a.get("/api/quality/analysis?max_rows=20000&dimension=time&bucket=year");
    let list = table(a, QUALITY, &[]);
    let sum: i64 = j["items"].as_array().into_iter().flatten().filter_map(|i| i["count"].as_i64()).sum();
    let same = j["table"] == QUALITY_TABLE && j["total"] == list["countAll"] && j["total"] == sum && sum > 0;
    t.rec("品質データ分析は一覧と同じ件数を数える", same, format!("分析={} 一覧={} 合計={sum}", j["total"], list["countAll"]));
    let j = a.get(&url("/api/db-diagnose", &[("db", QUALITY)]));
    let path = j["path"].as_str().unwrap_or("").to_string();
    let told = j["targets"].as_array().is_some_and(|x| x.iter().any(|t| t["key"] == QUALITY));
    let copy = !path.is_empty() && path != file(QUALITY).to_string_lossy();
    t.rec("接続の診断は最後まで通り、読む先は手元の写し", j["ok"] == true && copy && told, path);
}
