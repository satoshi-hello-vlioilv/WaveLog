//! 完了ロットは実績の時刻順に処理する・終了で次の設備停止が始まる・始まった停止の終わり（§9.611）。
//!
//! 利用者の指示: 「完了ロットの時刻順に処理し、そのタイミングで入っている、そのロットより前のスケジュールに組まれている停止項目は
//! そのロットの開始時刻を設備停止の終了時間として」「作業ロットを開始して終了まで時間登録した場合、次の項目が設備停止の時は、
//! 設備停止が開始されたことに…自動的に設定された時間が経過して終了…途中でその開始されている設備停止を終了時間を打つか、次のロットの
//! 開始をする、または次の設備停止の開始を行うと設備停止実績が入るように」（停止の時刻の分け方は §9.605 のまま）。
//!
//! 物差し（**直す前にも同じ材料で測った**・前の値は §9.611）:
//!  D1. 表示順と違う順に終えたとき（表示順 S1・A・S2・B、終えた順 B→A）、上の設備停止に時刻が入った数（あるべき 2/2）
//!  D2. 作業中のロットを「終了」すると、ロットに終わりの時刻が入り、次の設備停止が「始まった」になる
//!  D3. 始まった設備停止は、予定の時間が過ぎたら自動で終わる（終わり＝始まり＋見積）
//!  D4. 予定の時間の前に次のロットが始まったら、その始まりで終わる
//!  D5. 予定の時間の前に次の設備停止が始まったら、その始まりで終わる
//!  D6. 始まった設備停止に「終了」を打つと、その時刻で終わる（次が設備停止なら、それが始まる）
//!  D7. 予定の時間の途中で何も起きていなければ「作業中」のまま（時刻は始まりだけ）
//!  D8. 測定画面でロットを終えたら、次の設備停止は終えた時刻から始まる（開始判定は見回りが残す・開始の口は数えない）
//!  D9. 並びと違う順に流したとき、まだ予定のロットの前に組んだ設備停止が予定のまま残る数（§9.643・あるべき 全部。
//!      直す前は 4本目を先に流すと 0/2・3本目を先に始めると 0/1）。終わった停止には時刻の候補（すぐ後ろのロットの開始）
//!  D10. 完了した測定の記録に作業時間がそろっていないとき、人が入れた時刻が出る（§9.847・直す前は空）
//!  D11. 時刻のそろわない完了した記録で人の入力も無い行は、時刻の登録を促す（§9.848・直す前は 0/3）

use crate::kit::Net;
use crate::plan_lab::{iso, lot, minute, mins, now, record, stamp, stop, Lab, Out};
use chrono::NaiveDateTime;
use serde_json::{json, Value};

/// 行の時刻がその分か。
fn is(v: &Value, t: NaiveDateTime) -> bool {
    *v == json!(minute(t))
}

/// 同じ分か（記録の時刻は秒まで付いて返る）。
fn is_near(v: &Value, t: NaiveDateTime) -> bool {
    v.as_str().is_some_and(|s| s.starts_with(&minute(t)))
}

/// 記録の作業時間だけを差し替える（完了のまま）。
fn with_work_time(mut rec: Value, work: &Value) -> Value {
    let mut body: Value = serde_json::from_str(rec["payload"].as_str().expect("本文")).expect("JSON");
    body["workTime"] = work.clone();
    rec["payload"] = json!(body.to_string());
    rec
}

pub fn run(t: &mut Net) {
    let (eq, now) = ("完了の流れ試験設備", now());
    let t0 = now - mins(360);
    let lab = Lab::new(eq, now, "");
    let show = |by: &Out, k: &str| format!("{} {}", by.state(k), by[k]["actual"]);

    // D1: 表示順と違う順に終えた（表示順 S1・A・S2・B／終えた順 B→A）
    let c = lab.plan("d1", &[stop("S1", 20), lot("A", "LA"), stop("S2", 40), lot("B", "LB")]);
    c.times("B", t0, 60);
    c.times("A", t0 + mins(120), 60);
    let by = c.expand();
    let got = by.timed(&["S1", "S2"]).len();
    t.rec(&format!("D1: 表示順と違う順に終えても、上の設備停止に時刻が入る 2/2——今は {got}/2"), got == 2, "");
    t.rec("D1: 先に終えたロット B の上の停止 S2 は B の開始で終わる（時刻の順に処理）", is(&by["S2"]["actual"]["endAt"], t0), show(&by, "S2"));

    // D2: 作業中のロットを「終了」すると、次の設備停止が始まる
    let c = lab.plan("d2", &[lot("A", "LA"), stop("S", 30), lot("B", "LB")]);
    c.started("A", now - mins(50));
    let ended = now - mins(10);
    let p = c.progress("A", "end", ended);
    let by = c.expand();
    t.rec(
        "D2: 「終了」でロットに終わりの時刻（押した時刻）が入り完了になる",
        p.is_ok() && by.state("A") == "完了" && is(&by["A"]["actual"]["endAt"], ended),
        format!("{p:?} {}", show(&by, "A")),
    );
    t.rec(
        "D2: 次の項目が設備停止なら「始まった」（作業中・始まりはロットの終わり）",
        by.state("S") == "着手" && is(&by["S"]["actual"]["startAt"], ended),
        show(&by, "S"),
    );
    // D7: 予定の時間の途中で何も起きていなければ作業中のまま
    t.rec(
        "D7: 予定の時間の途中は作業中（終わりは入れない）",
        by.state("S") == "着手" && by["S"]["actual"]["endAt"].as_str().unwrap_or("").is_empty(),
        show(&by, "S"),
    );

    // D3: 予定の時間が過ぎたら自動で終わる
    let by = c.expand_with(now + mins(30), &[]);
    let s = &by["S"];
    t.rec(
        "D3: 始まった停止は予定の時間（30分）が過ぎたら終わる（終わり＝始まり＋見積）",
        by.state("S") == "完了" && is(&s["actual"]["endAt"], ended + mins(30)) && by.minutes("S") == Some(30.0),
        show(&by, "S"),
    );
    t.rec("D3: 自動で終えた時刻は書込役が残す（stopTimesToSave）", s["stopTimesToSave"].is_object(), s["stopTimesToSave"].to_string());

    // D4: 予定の時間の前に次のロットが始まった
    let c = lab.plan("d4", &[lot("A", "LA"), stop("S", 30), lot("B", "LB")]);
    c.times("A", now - mins(70), 60);
    c.started("S", now - mins(10));
    c.started("B", now - mins(2));
    let by = c.expand();
    t.rec(
        "D4: 次のロットが始まったら、その始まりで終わる（8分）",
        by.state("S") == "完了" && is(&by["S"]["actual"]["endAt"], now - mins(2)) && by.minutes("S") == Some(8.0),
        show(&by, "S"),
    );

    // D5: 予定の時間の前に次の設備停止が始まった
    let c = lab.plan("d5", &[lot("A", "LA"), stop("S1", 30), stop("S2", 20), lot("B", "LB")]);
    c.times("A", now - mins(70), 60);
    c.started("S1", now - mins(10));
    let p = c.progress("S2", "start", now - mins(4));
    let by = c.expand();
    t.rec(
        "D5: 次の設備停止を「開始」したら、前の停止はその始まりで終わる（6分）・次の停止は作業中",
        p.is_ok() && by.state("S1") == "完了" && by.minutes("S1") == Some(6.0) && by.state("S2") == "着手",
        format!("{p:?} {} {}", show(&by, "S1"), by.state("S2")),
    );
    // D6: 始まった停止に「終了」を打つ
    let p = c.progress("S2", "end", now - mins(1));
    let by = c.expand();
    t.rec(
        "D6: 始まった停止に「終了」を打つとその時刻で終わる（3分・出どころは手入力）",
        p.is_ok() && by.state("S2") == "完了" && by.minutes("S2") == Some(3.0) && by["S2"]["actual"]["source"] == "手入力",
        format!("{p:?} {}", show(&by, "S2")),
    );

    // D8: 測定画面でロットを終えた
    let c = lab.plan("d8", &[lot("A", "LA"), stop("S", 30), lot("B", "LB")]);
    let ended = now - mins(12);
    let by = c.expand_with(now, &[record("ra", "LA", ended - mins(60), Some(ended), eq)]);
    t.rec(
        "D8: 測定画面でロットを終えたら、次の設備停止は終えた時刻から作業中",
        by.state("S") == "着手" && is(&by["S"]["actual"]["startAt"], ended),
        show(&by, "S"),
    );
    let flag = &by["S"]["startFlagToSave"];
    t.rec("D8: その開始判定を残す材料（控え）を持つ（残すのは見回り・`schedule_keep.rs`）", is(&flag["at"], ended), flag.to_string());
    c.set_flag("S", flag);
    let p = c.progress("S", "end", now);
    t.rec(
        "D8: 残したあとは開始・終了の口も同じ答え（作業中なので「終了」を打てる）",
        p.as_ref().is_ok_and(|p| p["manual"].is_object()),
        format!("{p:?}"),
    );

    // D9: 並びと違う順に流しても、まだ予定のロットの前に組んだ設備停止は予定のまま（§9.643）
    // 終わったと読むのは**すぐ後ろのロットが始まった**停止だけ
    let seven = |name: &str| {
        let rows = [lot("L1", "L1"), stop("S1", 20), lot("L2", "L2"), stop("S2", 20), lot("L3", "L3"), stop("S3", 20), lot("L4", "L4")];
        lab.plan(name, &rows)
    };
    let states = |by: &Out| ["S1", "S2", "S3"].map(|k| by.state(k).to_string());
    let c = seven("d9a");
    c.times("L4", t0, 60); // 4本目だけ先に流した
    let by = c.expand();
    let got = states(&by);
    t.rec(
        "D9: 4本目を先に流しても、予定のロットの前の停止 2/2 は予定のまま・4本目の前の停止だけ完了",
        got == ["予定", "予定", "完了"],
        got.join("・"),
    );
    let hint = &by["S3"]["timesHint"];
    t.rec(
        "D9: 前のロットが予定のままなので時刻は入れず、候補を出す（終わり＝4本目の開始・始まり＝見積ぶん前）",
        by["S3"]["timesNeeded"] == true && is(&hint["end"], t0) && is(&hint["start"], t0 - mins(20)),
        hint.to_string(),
    );
    let c = seven("d9b");
    c.started("L3", now - mins(20)); // 3本目を先に始めた
    let got = states(&c.expand());
    t.rec("D9: 3本目を先に始めても、1本目・2本目のあいだの停止は予定のまま", got == ["予定", "完了", "予定"], got.join("・"));
    // 実績が後から届く（停止を入れた時刻より前に始まっていたロット）: すぐ前の停止は完了し、あいだの時刻が入る
    let c = seven("d9c");
    c.db.execute("UPDATE [作業予定] SET [登録日時]=?", [stamp(now - mins(5))]).expect("登録日時");
    c.times("L1", t0, 60);
    c.times("L2", t0 + mins(90), 60);
    let by = c.expand();
    t.rec(
        "D9: 入れた時刻より前に始まっていたロットの前の停止も完了し、あいだの時刻（60〜90分）が入る",
        by.state("S1") == "完了" && is(&by["S1"]["actual"]["endAt"], t0 + mins(90)) && by.state("S2") == "予定",
        format!("{} {}", show(&by, "S1"), by.state("S2")),
    );

    // D10: 完了した測定の記録に作業時間がそろっていなければ、人が入れた時刻を使う（§9.847）。そろっていれば記録が先
    for (what, work, own) in [
        ("作業時間が無い", json!({}), true),
        ("開始だけ在る", json!({"startAt": iso(t0 + mins(5))}), true),
        ("両方在る", json!({"startAt": iso(t0 + mins(5)), "endAt": iso(t0 + mins(25))}), false),
    ] {
        let c = lab.plan("d10", &[lot("A", "LA"), stop("S", 20), lot("B", "LB")]);
        c.times("A", t0, 60);
        c.times("B", t0 + mins(80), 30);
        let rec = with_work_time(record("R", "LA", t0, Some(t0 + mins(60)), eq), &work);
        let by = c.expand_with(now, &[rec]);
        let a = &by["A"]["actual"];
        let want = if own { (t0, t0 + mins(60), 60.0) } else { (t0 + mins(5), t0 + mins(25), 20.0) };
        let whose = if own { "人が入れた時刻" } else { "記録の時刻" };
        t.rec(
            &format!("D10: 完了した記録に{what} → {whose}で出る（記録との結び付きは残る）"),
            is_near(&a["startAt"], want.0) && is_near(&a["endAt"], want.1) && by.minutes("A") == Some(want.2) && by["A"]["actualRecordId"] == "R",
            show(&by, "A"),
        );
        t.rec(&format!("D10: {what} → 次の設備停止は、出している終わりの時刻から始まる"), is(&by["S"]["actual"]["startAt"], want.1), show(&by, "S"));
    }

    // D11: 時刻のそろわない完了した記録で、人の入力も無い行は、時刻の登録を促す（§9.848）。手がかりは記録に在る片方から
    let none = Value::Null;
    for (what, work, start, end) in [
        ("作業時間が無い", json!({}), none.clone(), none.clone()),
        ("開始だけ在る", json!({"startAt": iso(t0 + mins(5))}), json!(minute(t0 + mins(5))), none.clone()),
        ("終了だけ在る", json!({"endAt": iso(t0 + mins(70))}), json!(minute(t0 + mins(10))), json!(minute(t0 + mins(70)))),
        ("両方在る", json!({"startAt": iso(t0 + mins(5)), "endAt": iso(t0 + mins(25))}), none.clone(), none),
    ] {
        let c = lab.plan("d11", &[lot("A", "LA"), lot("B", "LB")]);
        let by = c.expand_with(now, &[with_work_time(record("R", "LA", t0, Some(t0 + mins(60)), eq), &work)]);
        let (a, asked) = (&by["A"], what != "両方在る");
        let said = !asked || a["doneReason"].as_str().is_some_and(|x| x.contains("作業時間"));
        t.rec(
            &format!("D11: 完了した記録に{what} → 時刻の登録を{}", if asked { "促し、理由を言う" } else { "促さない" }),
            by.state("A") == "完了" && a["timesNeeded"] == json!(asked) && said,
            format!("{} {}", a["timesNeeded"], a["doneReason"]),
        );
        let hint = &a["timesHint"];
        t.rec(&format!("D11: {what} → 入力の候補は記録に在る時刻から"), hint["start"] == start && hint["end"] == end, hint.to_string());
    }
}
