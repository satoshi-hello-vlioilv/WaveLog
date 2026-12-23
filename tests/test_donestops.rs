//! ロットが完了へ移ったら、上の設備停止へ時刻を入れる（§9.605）。
//!
//! 利用者の指示: 「ロットの実績が入って完了に移行したときに、そのロットの開始時間がその前にある設備停止の終了時間ということで処理が可能」。
//!
//! 物差し（**直す前にも同じ材料で測った**・前の値は §9.605）:
//!  M4. 完了したロットより上の設備停止のうち、時刻が入った数（前 0/2）
//!  M5. その時刻の合計が「前のロットの終わり〜このロットの開始」に一致するか（前 0分／あるべき 90分）
//!
//! ほかに固定すること:
//!  1. 分け方は厳密モードの開始と同じ（見積の比・最後はちょうど開始で終わる・つなぎ目に隙間なし）
//!  2. 出どころは「完了で自動」・設備停止は完了・時刻の登録を促さない
//!  3. 前のロットがまだ終わっていない・終わりの時刻が分からないなら**入れない**（推測で埋めない）
//!  4. 前にロットが無ければ開始から見積ぶん遡る（出どころ「見積」）
//!  5. 人が入れた時刻のある設備停止は動かさない（その終わりから後ろを分ける）
//!  6. 完了突合（実績データ）の作業時間で完了したロットでも同じ
//!  7. 残す材料（控え）を持つ・残したあとは控えが出ず、同じ時刻のまま（残すのは見回り・`test_keepactual` が見る・§9.793）

use crate::kit::Net;
use crate::plan_lab::{iso, lot, minute, mins, now, stop, Lab};
use serde_json::{json, Value};

pub fn run(t: &mut Net) {
    let now = now();
    let a0 = now - mins(300);
    let a_end = a0 + mins(60);
    let b0 = a_end + mins(90);
    let lab = Lab::new("完了停止試験設備", now, "");

    // M4・M5・1・2: 前後のロットが終わったら、あいだの2本へ時刻
    let c = lab.plan("s1", &[lot("A", "LA"), stop("S1", 20), stop("S2", 40), lot("B", "LB"), lot("C", "LC")]);
    c.times("A", a0, 60);
    c.times("B", b0, 60);
    let by = c.expand();
    let (s1, s2) = (&by["S1"], &by["S2"]);
    let (a1, a2) = (&s1["actual"], &s2["actual"]);
    let got = by.timed(&["S1", "S2"]);
    t.rec(&format!("M4: 完了したロットより上の設備停止に時刻が入る 2/2（前 0/2）——今は {}/2", got.len()), got.len() == 2, got.join("・"));
    let each: Vec<f64> = ["S1", "S2"].iter().filter_map(|k| by.minutes(k)).collect();
    let total: f64 = each.iter().sum();
    t.rec(&format!("M5: 時刻の合計は前のロットの終わり〜このロットの開始の90分（前 0分）——今は {total}分"), total == 90.0, "");
    t.rec(
        "1: 1本目は前のロットの終わりから、最後はちょうどこのロットの開始で終わる・つなぎ目に隙間なし",
        a1["startAt"] == json!(minute(a_end)) && a2["endAt"] == json!(minute(b0)) && a1["endAt"] == a2["startAt"],
        format!("{a1} {a2}"),
    );
    t.rec("1: 見積の比（20:40）で分ける（90分 → 30分＋60分）", each == [30.0, 60.0], format!("{each:?}"));
    let auto = |e: &Value| {
        let needed = e["timesNeeded"].as_bool().unwrap_or(false);
        e["state"] == "完了" && e["actual"]["source"] == "完了で自動" && e["actual"]["manual"] == true && !needed
    };
    t.rec("2: 出どころは「完了で自動」・設備停止は完了・時刻の登録を促さない", auto(s1) && auto(s2), format!("{s1} {s2}"));

    // 7: 残したあと
    let keep = [("S1", &s1["stopTimesToSave"]), ("S2", &s2["stopTimesToSave"])];
    t.rec("7: 残す材料（控え）は2本とも「完了で自動」と名乗る", keep.iter().all(|(_, v)| v["source"] == "完了で自動"), format!("{keep:?}"));
    keep.iter().for_each(|(k, v)| c.set_times(k, v));
    let by2 = c.expand();
    let quiet = ["A", "S1", "S2", "B", "C"].iter().all(|k| by2[k].get("stopTimesToSave").is_none());
    let same = ["S1", "S2"].iter().all(|k| by2[k]["actual"]["startAt"] == by[k]["actual"]["startAt"]);
    t.rec("7: 残したあとは控えが出ない・同じ時刻のまま", quiet && same, "");

    // 3: 前のロットがまだ終わっていない
    let c = lab.plan("s3", &[lot("A", "LA"), stop("S1", 20), lot("B", "LB")]);
    c.times("B", b0, 60);
    let by = c.expand();
    let none = by.timed(&["S1"]).is_empty() && by["S1"].is_object();
    t.rec(
        "3: 前のロットがまだ終わっていなければ入れない（分かったときに入れる）",
        none && by["S1"].get("stopTimesToSave").is_none(),
        by["S1"]["actual"].to_string(),
    );
    c.db.execute("UPDATE [作業予定] SET [状態]='完了' WHERE [予定ID]=?", [c.id("A")]).expect("完了にする");
    let by = c.expand();
    t.rec(
        "3: 前のロットが完了でも終わりの時刻が分からなければ入れない（時刻の登録を促すまま）",
        by.timed(&["S1"]).is_empty() && by["S1"].is_object(),
        by["S1"]["actual"].to_string(),
    );

    // 4: 前にロットが無い
    let c = lab.plan("s4", &[stop("S1", 15), lot("B", "LB")]);
    c.times("B", b0, 60);
    let by = c.expand();
    let a = &by["S1"]["actual"];
    t.rec(
        "4: 前にロットが無ければ開始から見積（15分）ぶん遡る（出どころ「見積」）",
        by.minutes("S1") == Some(15.0) && a["endAt"] == json!(minute(b0)) && a["endFrom"] == "見積" && a["source"] == "完了で自動",
        a.to_string(),
    );

    // 5: 人が入れた時刻の設備停止は動かさない
    let c = lab.plan("s5", &[lot("A", "LA"), stop("S1", 20), stop("S2", 40), lot("B", "LB")]);
    c.times("A", a0, 60);
    c.times("S1", a_end, 30);
    c.times("B", b0, 60);
    let by = c.expand();
    let (a1, a2) = (&by["S1"]["actual"], &by["S2"]["actual"]);
    t.rec(
        "5: 人が入れた時刻はそのまま・残りはその終わりから開始まで",
        a1["source"] == "手入力" && a2["startAt"] == json!(minute(a_end + mins(30))) && a2["endAt"] == json!(minute(b0)) && by.minutes("S2") == Some(60.0),
        format!("{a1} {a2}"),
    );

    // 6: 完了突合の作業時間で完了したロット
    let c = lab.plan("s6", &[lot("A", "LA"), stop("S1", 20), lot("B", "LB")]);
    c.times("A", a0, 60);
    lab.hit(
        "LB",
        json!({"missing": false, "complete": true, "actual": {}, "startedAt": iso(b0), "finishedAt": iso(b0 + mins(50)),
               "joinName": "BOX実績突合", "finishWhen": "hit", "code": "hit", "reason": ""}),
    );
    let by = c.expand();
    let a = &by["S1"]["actual"];
    t.rec(
        "6: 完了突合（実績データ）の作業時間で完了したロットでも、上の設備停止へ入れる",
        by.state("B") == "完了" && a["startAt"] == json!(minute(a_end)) && a["endAt"] == json!(minute(b0)),
        format!("{} {a}", by.state("B")),
    );
}
