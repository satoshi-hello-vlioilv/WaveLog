//! 現場歴の日付補正（§9.195）。
//!
//! 「日付＋勤務」でまとめると、**日を跨ぐ勤務が2つに割れていた**。3直 23:00〜翌7:00 は1回の勤務なのに、23:30の行は「8/18 3直」・
//! 翌2:00の行は「8/19 3直」となり、同じ勤務帯が別々の塊になる（利用者の指摘）。
//! 現場の数え方（現場歴）では、跨いだ後の時間帯も**跨ぐ前の日**として数える。**日付の演算をコードへ埋め込まないこと**が利用者の
//! 指示なので、勤務区分マスタの1列（`[日付補正]`）で決め、区分ごとに直せるようにした。
//!
//! ここで固定するのは、
//!  1. 日付補正の既定（跨ぐ区分は-1／跨がない区分は0）と、明示した値が勝つこと
//!  2. 跨いだ後の時間帯にだけ当たること（跨ぐ前は補正しない）
//!  3. 予定の行の現場歴の日付（まとめの鍵）まで通ること
//!
//! 保存・読み出し（時刻の HH:MM・既定の -1・跨がなければ補正なし）は `test_cfgmaster.py` が HTTP で見張る。

use crate::cfg_tables::{shift_set, Shift};
use crate::kit::Net;
use crate::plan_lab::{at, lot, stamp, Lab};
use serde_json::{json, Value};
use wavelog_core::{schedule_calendar, schedule_repo};

const SHIFTS: [Shift; 3] = [("1直", "07:00", "15:00"), ("2直", "15:00", "23:00"), ("3直", "23:00", "07:00")];

fn offset(start: &str, end: &str, raw: Value) -> i64 {
    schedule_repo::segment_day_offset(&json!(start), &json!(end), &raw)
}

pub fn run(t: &mut Net) {
    // 1. 既定の決め方
    let night = |raw: Value| offset("23:00", "07:00", raw);
    t.rec("日を跨ぐ区分の既定は -1（跨いだ部分は前の日として数える）", night(Value::Null) == -1, night(Value::Null).to_string());
    let day = [offset("08:15", "17:05", Value::Null), offset("08:15", "17:05", json!(-1))];
    t.rec("日を跨がない区分は必ず 0（当てる時間帯が無い）", day == [0, 0], format!("{day:?}"));
    t.rec("明示した 0 は「暦どおり」として効く（解除できる）", night(json!(0)) == 0, "");
    t.rec("とんでもない値は丸める（±7日）", [night(json!(-99)), night(json!(99))] == [-7, 7], "");
    t.rec("壊れた値は既定へ落とす（例外にしない）", night(json!("あ")) == -1, "");

    // 2. 当たる時間帯
    let one = |i: usize, (n, a, b): Shift| vec![json!(i), json!(""), json!(n), json!(a), json!(b), json!(i * 10), json!(-1), json!(offset(a, b, Value::Null))];
    let rows: Vec<Vec<Value>> = SHIFTS.iter().enumerate().map(|(i, s)| one(i + 1, *s)).collect();
    let times = ["2026-08-18T23:30", "2026-08-19T02:00", "2026-08-19T09:00"].map(at);
    let shift = |i: usize| {
        let (name, days) = schedule_calendar::resolve_shift_info(&[], &rows, Some(times[i])).expect("勤務");
        json!([name, days])
    };
    for (i, name, want) in [
        (0, "跨ぐ前（23:30）は補正しない", json!(["3直", 0])),
        (1, "跨いだ後（翌2:00）に補正が当たる", json!(["3直", -1])),
        (2, "跨がない勤務は補正0", json!(["1直", 0])),
    ] {
        t.rec(name, shift(i) == want, shift(i).to_string());
    }

    // 3. 予定の行の現場歴の日付まで通して見る
    let eq = "現場歴試験設備";
    let lab = Lab::new(eq, at("2026-08-18T12:00"), "");
    shift_set(&lab.master, "三交替", &SHIFTS, eq);
    let keys = ["L1", "L2", "L3"];
    let lots: Vec<_> = keys.iter().zip(times).map(|(k, s)| lot(k, k).takes(20).with("固定開始日時", stamp(s))).collect();
    let by = lab.plan("days", &lots).expand();
    let got = keys.map(|k| json!([by[k]["workDate"], by[k]["shift"]]));
    let said = format!("{} {} {}", got[0], got[1], got[2]);
    t.rec("日を跨いでも同じ日付・同じ勤務になる（まとめが割れない）", got[0] == got[1] && got[0] == json!(["2026-08-18", "3直"]), &said);
    t.rec("次の勤務からは暦どおり", got[2] == json!(["2026-08-19", "1直"]), &said);
}
