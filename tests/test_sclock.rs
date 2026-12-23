//! ロック（固定開始）した予定は留まり、ほかは現在時刻に追随して流れる。
//!
//! 時間の経過を扱うので、ブラウザではなく製品の展開へ「いま」を変えて3回聞く。材料は自分で作る。

use crate::kit::Net;
use crate::plan_lab::{at, iso, lot, mins, record, Lab};
use serde_json::json;

const HOURS: [i64; 3] = [0, 2, 6];

pub fn run(t: &mut Net) {
    let (eq, t0) = ("ロック試験設備", at("2026-09-29T10:00"));
    let lab = Lab::new(eq, t0, ""); // 稼働カレンダーの登録なし＝24時間稼働

    // RUN は60分の見積で1時間半前に始まり、まだ終わっていない（予定の終わりを過ぎている）
    let running = [record("r", "RUN", t0 - mins(90), None, eq)];
    let rows = ["RUN", "A", "B", "LOCK", "C"].map(|k| lot(k, k));
    let free = lab.plan("free", &rows).expand_with(t0, &running);
    let lock_at = free["LOCK"]["plannedStart"].as_str().expect("予定の開始").to_string();
    let mut locked = rows.clone();
    locked[3] = rows[3].clone().with("固定開始日時", lock_at.replace('T', " "));
    let p = lab.plan("lock", &locked);
    let snaps = HOURS.map(|h| p.expand_with(t0 + mins(h * 60), &running));

    let starts: Vec<_> = snaps.iter().map(|s| s["LOCK"]["plannedStart"].clone()).collect();
    t.rec("ロックした予定は時間が経っても同じ日時に留まる", starts.iter().all(|s| *s == json!(lock_at)), format!("{starts:?}"));
    let over: Vec<f64> = snaps.iter().filter_map(|s| s["LOCK"]["overdueMinutes"].as_f64()).collect();
    t.rec(
        "ロック行は前工程が押した分をoverdueで知らせる",
        over.len() == 3 && over[0] == 0.0 && over[0] < over[1] && over[1] < over[2],
        format!("{over:?}"),
    );
    t.rec("ロック行は並べ替え対象から外れない（状態は予定のまま）", snaps.iter().all(|s| s.state("LOCK") == "予定"), "");

    let starts: Vec<_> = snaps.iter().map(|s| at(s["A"]["plannedStart"].as_str().unwrap_or(""))).collect();
    let moved: Vec<i64> = starts.iter().map(|s| (*s - starts[0]).num_minutes()).collect();
    t.rec("ロックしていない予定は、経過した時間ぶん後ろへずれる", moved == HOURS.map(|h| h * 60), format!("{moved:?}分"));
    for (h, s) in HOURS.iter().zip(&snaps) {
        let end = &s["RUN"]["plannedEnd"];
        let now = json!(iso(t0 + mins(h * 60)));
        t.rec(&format!("now+{h}h: 作業中の予定終了が現在時刻"), s["RUN"]["ongoing"] == true && *end == now, end.to_string());
        t.rec(&format!("now+{h}h: 直後の予定開始が作業中の終了と一致"), s["A"]["plannedStart"] == *end, s["A"]["plannedStart"].to_string());
    }
}
