//! 操業データ項目マスタの「表の作成・最初の種・種の足し直し・列の足し方」（§9.763・§9.606）。起動のときに通る `ensure()` を直に呼ぶ:
//!
//!  1. まっさらなファイル: 表・種・組み込みの欄・品質メモと、1度だけの印3つ。もう1度流しても何も変わらない
//!  2. 前の版のマスタ: 母材の欄と品質メモが戻り、クリアランスは小数2桁へ改まる。利用者が選んだ桁は上書きしない
//!  3. `入力方法` の列が無いマスタ（6マスの時代）は、列を足して列幅を2倍にする（1度だけ）
//!  4. 利用者が消した行は作り直さない
//!
//! 種の中身（1行ずつの値）は `test_opitemwrite` の最初の手が見る。

use crate::kit::Net;
use rusqlite::{types::Value as Sql, Connection};
use wavelog_core::operation_item as item;

const CLEARANCE: &str = "スリット クリアランス";
const MARKS: [&str; 3] = ["__op_mother_seeded__", "__op_quality_note_seeded__", "__op_seed_rev_slit_clearance_dec2__"];

pub fn run(t: &mut Net) {
    fresh(t);
    old_master(t);
    six_columns(t);
    deleted(t);
}

/// 種まで入ったマスタ。
fn seeded() -> Connection {
    let c = Connection::open_in_memory().expect("メモリの DB");
    wavelog_core::sqlfn::register(&c).expect("SQL の関数");
    assert!(ensure(&c), "まっさらなら作る");
    c
}

fn ensure(c: &Connection) -> bool {
    item::ensure(c).expect("用意")
}

fn exec(c: &Connection, sql: &str) {
    c.execute_batch(&sql.replace("{T}", item::TABLE)).expect("前提を置く");
}

/// 行の全部（日時の列を除く・項目ID の順）。
fn rows(c: &Connection) -> Vec<Vec<(String, Sql)>> {
    let mut st = c.prepare(&format!("SELECT * FROM [{}] ORDER BY [項目ID]", item::TABLE)).expect("表");
    let names: Vec<String> = st.column_names().map(|n| n.to_string()).collect();
    let keep = |(i, n): (usize, &String)| (!n.ends_with("日時")).then(|| (i, n.clone()));
    let cols: Vec<(usize, String)> = names.iter().enumerate().filter_map(keep).collect();
    let got = st.query_map([], |r| cols.iter().map(|(i, n)| Ok((n.clone(), r.get(*i)?))).collect());
    got.expect("行").collect::<rusqlite::Result<_>>().expect("行")
}

/// 1度だけの印（パス設定マスタ）。
fn marks(c: &Connection) -> Vec<String> {
    let Ok(mut st) = c.prepare("SELECT [設定キー] FROM [パス設定マスタ] WHERE [設定キー] LIKE '~_~_op~_%' ESCAPE '~' ORDER BY 1") else { return Vec::new() };
    let got = st.query_map([], |r| r.get(0)).expect("印");
    got.collect::<rusqlite::Result<_>>().expect("印")
}

/// 1つの項目の1つの列。
fn cell(c: &Connection, col: &str, name: &str) -> Vec<i64> {
    let mut st = c.prepare(&format!("SELECT [{col}] FROM [{}] WHERE [項目名]=?", item::TABLE)).expect("列");
    let got = st.query_map([name], |r| r.get(0)).expect("行");
    got.collect::<rusqlite::Result<_>>().expect("数")
}

/// 1
fn fresh(t: &mut Net) {
    let c = seeded();
    let n = item::ITEM_SEEDS.len() + item::BUILTIN_SEEDS.len() + 1;
    let first = rows(&c);
    t.rec("まっさら: 種・組み込みの欄・品質メモが1行ずつ入る", first.len() == n, first.len().to_string());
    t.rec("まっさら: クリアランスは小数2桁の種（0.13 が 0.1 に丸まらない）", cell(&c, "小数桁", CLEARANCE) == [2], "");
    t.rec("まっさら: 後から足す種の印も立つ（後で選んだ値を上書きしない）", marks(&c).iter().any(|m| m == MARKS[2]), format!("{:?}", marks(&c)));
    let again = ensure(&c);
    t.rec("2回目: 作っていないと答え、行は1つも変わらない", !again && rows(&c) == first, rows(&c).len().to_string());
    t.rec("2回目: 印は3つそろう", marks(&c) == MARKS, format!("{:?}", marks(&c)));
}

/// 2
fn old_master(t: &mut Net) {
    let c = seeded();
    let n = rows(&c).len();
    exec(&c, "DELETE FROM [{T}] WHERE [置き場] IN ('母材','品質情報の下')");
    exec(&c, "UPDATE [{T}] SET [小数桁]=1 WHERE [項目名]='スリット クリアランス'");
    exec(&c, "DELETE FROM [パス設定マスタ]");
    let before = rows(&c).len();
    let made = ensure(&c);
    t.rec("前の版: 母材の11欄と品質メモが1度だけ戻る", !made && before == n - 12 && rows(&c).len() == n, format!("{n} → {before} → {}", rows(&c).len()));
    let mother = cell(&c, "列幅", "元幅（実績）");
    let note = cell(&c, "列幅", "品質メモ");
    t.rec("前の版: 戻った欄の幅は種のとおり（元幅 4・品質メモ 12）", mother == [4] && note == [12], format!("{mother:?} {note:?}"));
    t.rec("前の版: 1桁のままのクリアランスは2桁へ上がる", cell(&c, "小数桁", CLEARANCE) == [2], "");
    t.rec("前の版: 印が3つ立つ", marks(&c) == MARKS, format!("{:?}", marks(&c)));

    exec(&c, "UPDATE [{T}] SET [小数桁]=1 WHERE [項目名]='スリット クリアランス'");
    ensure(&c);
    t.rec("印があれば、利用者が1桁へ戻した値を上書きしない", cell(&c, "小数桁", CLEARANCE) == [1], "");
    exec(&c, "DELETE FROM [{T}] WHERE [置き場] IN ('母材','品質情報の下')");
    ensure(&c);
    t.rec("印があれば、消した母材の欄と品質メモを戻さない", rows(&c).len() == n - 12, rows(&c).len().to_string());

    exec(&c, "UPDATE [{T}] SET [小数桁]=3 WHERE [項目名]='スリット クリアランス'");
    exec(&c, "DELETE FROM [パス設定マスタ]");
    ensure(&c);
    t.rec("印が無くても、前の種と違う桁を選んでいた行は触らない", cell(&c, "小数桁", CLEARANCE) == [3], "");
    let c = seeded();
    exec(&c, "DELETE FROM [パス設定マスタ]");
    exec(&c, "UPDATE [{T}] SET [項目名]='別の名前' WHERE [項目名]='品質メモ'");
    ensure(&c);
    t.rec("印が無くても、品質情報の下に欄が在れば足さない", rows(&c).len() == n, rows(&c).len().to_string());
}

/// 3
fn six_columns(t: &mut Net) {
    let c = seeded();
    exec(&c, "UPDATE [{T}] SET [列幅]=3 WHERE [項目名]='リール径'");
    exec(&c, "UPDATE [{T}] SET [列幅]=0 WHERE [項目名]='運転方式'");
    exec(&c, "ALTER TABLE [{T}] DROP COLUMN [入力方法]");
    let had = rows(&c).len();
    let width = |c: &Connection| (cell(c, "列幅", "リール径"), cell(c, "列幅", "運転方式"));
    ensure(&c);
    let first = width(&c);
    t.rec("6マスの時代: 列幅は2倍（3→6・未設定の 0 はそのまま）", first == (vec![6], vec![0]), format!("{first:?}"));
    let col = rows(&c)[0].iter().any(|(n, _)| n == "入力方法");
    t.rec("6マスの時代: 無かった列が足され、行は増えない", col && rows(&c).len() == had, "");
    ensure(&c);
    t.rec("列が在る2回目は、列幅を倍にしない", width(&c) == first, format!("{:?}", width(&c)));
}

/// 4
fn deleted(t: &mut Net) {
    let c = seeded();
    exec(&c, "DELETE FROM [{T}] WHERE [項目名] IN ('リール径','オペレータ')");
    let had = rows(&c).len();
    ensure(&c);
    t.rec("利用者が消した行（自由項目・組み込みの欄）は作り直さない", rows(&c).len() == had, had.to_string());
    let gone = cell(&c, "列幅", "リール径").is_empty() && cell(&c, "列幅", "オペレータ").is_empty();
    t.rec("消した2行は無いまま", gone, "");
}
