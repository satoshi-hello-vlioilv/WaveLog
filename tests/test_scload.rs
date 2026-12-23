//! 予定の起点の5分刻みと、足りなくなったら伸びる稼働カレンダー（§9.198・§9.291・§9.522）。
//!
//! ここで固定するのは、
//!  1. 予定の起点は5分刻みへ**切り上げ**、丸める前の時刻も返す（黙って動かさない）
//!  2. 置ける稼働帯が60日ぶんで足りなければ伸ばす。ただし上限（5年）で止まる
//!     （以前は60日を超える予定が「未定」になり、「それ以上のロットを受け付けてくれない」と見えた）
//!  3. 稼働帯が尽きたあとの行があっても展開は止まらず、置けない行は置けないと言う（以前は例外で設備の予定が開けなかった）
//!
//! 結合の相手を写しから読む・要る列だけ読む・見積のマスタ引きは1回だけ（§9.198 の1・2・4）は `query_join.rs` の `Sources` と
//! `plan_estimate.rs` の `Kit` の作りが持つ。

use crate::cfg_tables::calendar_set;
use crate::kit::Net;
use crate::plan_lab::{at, frame, iso, lot, mins, stamp, Lab};
use serde_json::{json, Value};
use wavelog_core::schedule_calendar::{consume_minutes, round_up, SlotTimeline};

const DAY: i64 = 1440;

fn warnings(all: &Value) -> Vec<&str> {
    all["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

pub fn run(t: &mut Net) {
    // 1. 起点は5分刻みへ切り上げ
    let cases = [("10:23:11", "10:25"), ("10:25:00", "10:25"), ("10:25:30", "10:30"), ("10:00:00", "10:00"), ("10:56:00", "11:00")];
    let day = |hm: &str| at(&format!("2026-08-19T{hm}"));
    let wrong: Vec<String> = cases
        .iter()
        .filter(|(src, want)| round_up(day(src), 5) != day(want))
        .map(|(src, want)| format!("{src}→{}（期待 {want}）", iso(round_up(day(src), 5))))
        .collect();
    t.none("起点は5分刻みへ切り上げる（切り下げない）", &wrong, 5);
    t.rec("刻みが0なら何もしない", round_up(day("10:23"), 0) == day("10:23"), "");

    let (eq, now) = ("稼働帯切れ試験設備", at("2026-09-29T09:00"));
    let lab = Lab::new(eq, now, "");
    // **着手中の作業が無い状態で見る**——あるときは実績の開始をそのまま起点にする（丸めない）
    let out = lab.plan("empty", &[]).expand_with(at("2026-09-29T09:23:41"), &[]);
    let (anchor, a) = (&out.all["anchor"], &out.all["anchorRounded"]);
    t.rec("展開まで通しても起点が5分刻みになる", *anchor == "2026-09-29T09:25:00" && a["unitMinutes"] == 5, format!("{anchor} {a}"));
    let from = a["from"].as_str().unwrap_or("");
    t.rec("丸める前の時刻も返す（黙って動かさない）", from.starts_with("2026-09-29T09:23:41"), a.to_string());

    // 2. 稼働カレンダーは足りなくなったら伸びる（登録が1件も無ければ24時間稼働）
    let out = lab.plan("long", &[lot("L", "L").takes(200 * DAY)]).expand();
    let (s, e) = (out["L"]["plannedStart"].as_str(), out["L"]["plannedEnd"].as_str());
    t.rec(
        "60日を超える予定でも置ける（足りなければ伸ばす）",
        s.zip(e).is_some_and(|(s, e)| at(e) - at(s) == mins(200 * DAY)),
        format!("{s:?} {e:?}"),
    );
    let far = now + mins(300 * DAY);
    let out = lab.plan("far", &[lot("F", "F").takes(30).with("固定開始日時", stamp(far))]).expand();
    let s = &out["F"]["plannedStart"];
    t.rec("先の時刻を指しても稼働帯を見つける（探す側も伸びる）", *s == json!(iso(far)), s.to_string());
    let first = at("2026-01-01T00:00");
    let mut tl = SlotTimeline::new(&[], &[], first.date(), 60, 1830).expect("稼働帯");
    let (end, _, cut) = consume_minutes(first, (5000 * DAY) as f64, &mut tl).expect("置く");
    t.rec(
        "上限（5年）に達したら打ち切る（無限には伸ばさない）",
        cut && tl.days == 1830 && tl.grown >= 1,
        format!("{end:?} {cut} {}日 {}回", tl.days, tl.grown),
    );
    let out = lab.plan("cap", &[lot("X", "X").takes(5000 * DAY)]).expand();
    let w = warnings(&out.all);
    t.rec("上限を超える長さの予定は、展開まで通しても止まらず理由を言う", out["X"].is_object() && !w.is_empty(), w.join(" / "));

    // 3. 稼働帯が尽きたあとの行でも展開は止まらない
    // 起きる形は2つ——固定開始の打ち間違い（2062年など）と、全曜日を休みにした稼働カレンダー
    let one = |k: &str| lot(k, k).takes(30);
    let late = one("A2").with("固定開始日時", "2040-01-06 08:00:00");
    let week = |active: &[i64]| -> Vec<Value> {
        (0..7).map(|w| json!({"kind": "曜日", "weekday": w, "start": "07:00", "end": "23:00", "active": active.contains(&w)})).collect()
    };
    let weekdays = [0, 1, 2, 3, 4];
    let cuts = [
        ("固定開始が上限より先 → 枠", &weekdays[..], [one("A1"), late.clone(), frame("W", "2026-10-01")]),
        ("固定開始が上限より先 → 作業", &weekdays[..], [one("A1"), late, one("A3")]),
        ("全曜日が休み → 枠", &[], [one("A1"), frame("W", "2026-10-01"), one("A3")]),
    ];
    for (i, (name, active, rows)) in cuts.iter().enumerate() {
        calendar_set(&lab.master, eq, &week(active));
        let out = lab.plan(&format!("cut{i}"), rows).expand();
        let entries = out.all["entries"].as_array().expect("entries");
        t.rec(&format!("稼働帯が尽きたあとも展開は止まらない（{name}）"), entries.len() == rows.len(), format!("{}行", entries.len()));
        let tail = &entries[1..];
        let w = warnings(&out.all);
        let said = w.iter().filter(|x| x.contains("置ける稼働帯がありません")).count();
        t.rec(
            &format!("尽きたあとの行は置かず、理由を言う（{name}）"),
            !tail.is_empty() && tail.iter().all(|e| e["plannedStart"].is_null()) && said >= tail.len(),
            format!("{}行・{}", tail.len(), w.iter().take(3).copied().collect::<Vec<_>>().join(" / ")),
        );
    }
}
