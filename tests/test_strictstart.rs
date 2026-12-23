//! 厳密モードのロットの開始（§9.588）——一番上からだけ・上の設備停止を残さない。
//!
//! 利用者の指示: 「ロットの開始を作業スケジュール一覧の一番上のロットからしかできないようにするモード」「スタートしたロットより上の
//! 設備停止は前のロットの終了時間とスタートしたロットの開始時刻の間の時間で実時間を登録を自動的に」「開始判定フラグを設け、管理する」。
//!
//! 物差し（**直す前にも同じ物差しで測った**・前の値は §9.588）:
//!  M1. 一番上以外で開始できるロットの数（前 1/2・仕掛からは予定外も開始できた）
//!  M2. 開始したロットより上で、実際の時刻が無い設備停止の数（前 2/2・どちらも人が入れる）
//!  M3. 開始の記録が予定に残るか（前 なし）
//!
//! ほかに固定すること:
//!  4. 設備停止の時刻は「前のロットの終わり〜開始」を見積の比で分け、最後はちょうど開始で終わる
//!  5. 前の終わりが分からなければ開始から見積ぶん遡る（出どころ「見積」）
//!  6. 作業中のロット（計画内・計画外）があれば、一番上でも開始できない（理由に名前）
//!  7. 既に開始・完了した行は「already」（書き直さない）。開始判定は2回目で上書きしない
//!  8. 開始判定のある行は、測定の開始時刻が無くても着手で、予定の応答に一番上のロットと運用モードが載る
//!  9. 通常モードの設備は一番上のロットを答えない（`strictTop` は null）
//!  10. 運用モードの読み替え（鍵・呼び名・空＝通常）
//!
//! 画面の口（開始・開始／終了・運用モードの切り替え）を通した確かめは `test_planwrite`（§9.792）。

use crate::kit::Net;
use crate::plan_lab::{lot, minute, mins, now, record, stop, Lab, BY, PC};
use serde_json::{json, Value};

pub fn run(t: &mut Net) {
    let (eq, now) = ("厳密試験設備", now());
    let a_end = now - mins(80);
    let a_done = vec![record("a", "LA", now - mins(160), Some(a_end), eq)];
    let with = |more: Value| [a_done.clone(), vec![more]].concat();
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    // 仕掛の在席は「仕掛にある」に固定する（`Lab` の既定）。この網が見るのは開始の判定で、仕掛の突き合わせではない
    let lab = Lab::new(eq, now, "strict");
    lab.add_equipment("通常試験設備", "");
    let c = lab.plan("main", &[lot("A", "LA"), stop("S1", 30), stop("S2", 10), lot("B", "LB"), lot("C", "LC")]);
    let start = |records: &[Value], key: &str| c.start(records, json!({"id": c.id(key)}));
    let top_of = |records: &[Value]| c.expand_with(now, records).all["strictTop"].clone();

    // M1: 開始できるのは一番上のロットだけ
    let top = top_of(&a_done);
    t.rec("一番上のロットは、完了したAの次の予定のロット（B）", top["id"] == json!(c.id("B")) && top["startable"] == true, top.to_string());
    let (plan_b, plan_c) = (start(&a_done, "B"), start(&a_done, "C"));
    let m1 = usize::from(plan_c["ok"] == true);
    t.rec(&format!("M1: 一番上以外で開始できるロット 0（前 1/2）——今は {m1}"), plan_b["ok"] == true && m1 == 0, "");
    let why = text(&plan_c["error"]);
    t.rec(
        "一番上でないロットは理由と一番上のロットの名前を言って断る",
        plan_c["code"] == "notTop" && why.contains("LB") && why.contains("並べ替え"),
        &why,
    );
    let by_name = |no: &str, cast: &str| c.start(&a_done, json!({"lotNo": no, "castingNo": cast, "mfgMaterial": "A5052"}));
    let p = by_name("LZ", "CLZ");
    t.rec(
        "予定に無いロットは見つからず、「予定に入れて一番上へ」と言って断る",
        p["id"].is_null() && p["ok"] == false && p["code"] == "notPlanned",
        text(&p["error"]),
    );
    let p = by_name(" ＬＢ ", "CLB");
    t.rec("ロット番号＋鋳造番号＋製造材質で予定の行を見つける（全角・空白のゆれも同じ）", p["id"] == json!(c.id("B")), p["id"].to_string());

    // 4: 設備停止の時刻は前の終わり〜開始を見積の比で分ける
    let stops = plan_b["stops"].as_array().cloned().unwrap_or_default();
    let ids: Vec<_> = stops.iter().map(|s| s["id"].clone()).collect();
    t.rec("開始で書く設備停止は、Aとのあいだの2本（並びの順）", ids == [json!(c.id("S1")), json!(c.id("S2"))], format!("{stops:?}"));
    let ends = stops.first().zip(stops.last());
    t.rec(
        "1本目はAの終わりから、最後はちょうど開始で終わる（出どころ「前のロットの終わり〜開始」）",
        ends.is_some_and(|(a, z)| a["startAt"] == json!(minute(a_end)) && z["endAt"] == json!(minute(now)))
            && stops.iter().all(|s| s["endFrom"] == "前のロットの終わり〜開始"),
        "",
    );
    let each: Vec<_> = stops.iter().map(|s| s["minutes"].clone()).collect();
    t.rec("見積の比（30:10）で分ける（80分 → 60分＋20分）", each == [json!(60), json!(20)], format!("{each:?}"));
    t.rec("つなぎ目に隙間も重なりも無い", stops.len() == 2 && stops.windows(2).all(|w| w[0]["endAt"] == w[1]["startAt"]), "");
    t.rec("前のロットの終わりの時刻を返す（画面が「〜から」と言う）", plan_b["prev"]["endAt"] == json!(minute(a_end)), plan_b["prev"].to_string());

    // 書く（口と同じ段取り）→ M2・M3
    c.set_flag("B", &json!({"at": plan_b["start"], "by": BY, "pc": PC}));
    for (key, s) in ["S1", "S2"].iter().zip(&stops) {
        let times = json!({"startAt": s["startAt"], "endAt": s["endAt"], "endFrom": s["endFrom"], "minutes": s["minutes"],
                           "source": "開始で自動", "by": BY, "pc": PC});
        c.set_times(key, &times);
    }
    let by = c.expand_with(now, &a_done);
    let left = 2 - by.timed(&["S1", "S2"]).len();
    t.rec(&format!("M2: 開始したロットより上で実際の時刻が無い設備停止 0（前 2/2）——今は {left}"), left == 0, "");
    let auto = |k: &str| by.state(k) == "完了" && by[k]["actual"]["source"] == "開始で自動" && !by[k]["timesNeeded"].as_bool().unwrap_or(false);
    t.rec("設備停止は完了・時刻の出どころは「開始で自動」・登録を促さない", auto("S1") && auto("S2"), format!("{} {}", by["S1"], by["S2"]));
    let (flag, actual) = (&by["B"]["startFlag"], &by["B"]["actual"]);
    t.rec("M3: 開始判定が予定に残る（誰が・いつ）", flag["at"].is_string() && flag["at"] == plan_b["start"] && flag["by"] == BY, flag.to_string());
    t.rec(
        "測定の開始時刻が無くても、開始判定のある行は着手（開始は押した時刻）",
        by.state("B") == "着手" && actual["startAt"] == plan_b["start"] && actual["startFrom"] == "開始判定",
        format!("{} {actual}", by.state("B")),
    );
    let top = &by.all["strictTop"];
    t.rec(
        "予定の応答は運用モードと一番上のロットを持つ（Bは作業中なので開始できない）",
        by.all["runMode"] == "strict" && top["id"] == json!(c.id("B")) && top["startable"] == false && text(&top["reason"]).contains("作業中"),
        top.to_string(),
    );

    // 6・7: 作業中は次を始めない・2回目は書き直さない
    let p = start(&a_done, "B");
    let writes = p["stops"].as_array().is_some_and(|s| !s.is_empty());
    t.rec("開始済みの行をもう一度開始しても「already」（何も書かない）", p["ok"] == true && p["already"] == true && !writes, p.to_string());
    let p = start(&a_done, "C");
    let why = text(&p["error"]);
    t.rec(
        "作業中のロットがあるあいだは次のロットも始めない——理由は「作業中」（並べ替えに行かせない）",
        p["ok"] == false && p["code"] == "busy" && why.contains("LB が作業中") && !why.contains("並べ替え"),
        &why,
    );
    let b_done = with(record("b", "LB", now, Some(now + mins(1)), eq));
    let top = top_of(&b_done);
    t.rec("Bを測定で完了すると、一番上はCになり開始できる", top["id"] == json!(c.id("C")) && top["startable"] == true, top.to_string());
    let extra = [b_done, vec![record("x", "LX", now - mins(5), None, eq)]].concat();
    let top = top_of(&extra);
    let why = text(&top["reason"]);
    t.rec(
        "予定に無いロットが作業中なら、一番上でも開始できない（理由にそのロット）",
        top["id"] == json!(c.id("C")) && top["startable"] == false && why.contains("LX") && why.contains("予定に無い"),
        top.to_string(),
    );

    // 5: 前の終わりが分からなければ見積ぶん遡る
    let c2 = lab.plan("first", &[stop("S", 15), lot("F", "LF")]);
    let p = c2.start(&[], json!({"lotNo": "LF", "castingNo": "CLF", "mfgMaterial": "A5052"}));
    let s = &p["stops"];
    t.rec(
        "前のロットが無いときは、開始から見積（15分）ぶん遡って入れる（出どころ「見積」）",
        p["ok"] == true
            && s.as_array().is_some_and(|x| x.len() == 1)
            && s[0]["minutes"] == 15
            && s[0]["endFrom"] == "見積"
            && s[0]["endAt"] == json!(minute(now)),
        s.to_string(),
    );

    // 9・10: 通常モード・読み替え
    let cn = lab.plan("normal", &[lot("N", "LN").with("設備名", "通常試験設備")]);
    let on = |name: &str| cn.expand_on(name, now, &[]).all;
    let all = on("通常試験設備");
    t.rec(
        "通常モードの設備は一番上のロットを答えない（今までどおり、どのロットからでも開始できる）",
        all["runMode"] == "normal" && all["strictTop"].is_null(),
        format!("{} {}", all["runMode"], all["strictTop"]),
    );
    let modes = ["strict", "厳密", "通常", "x"].map(|w| {
        lab.add_equipment(&format!("設備{w}"), w);
        text(&on(&format!("設備{w}"))["runMode"])
    });
    t.rec("運用モードの読み替え: 鍵・呼び名を受け、空・知らない字は通常", modes == ["strict", "strict", "normal", "normal"], modes.join("・"));
    t.rec("設備マスタに登録の無い設備は通常", on("知らない設備")["runMode"] == "normal", "");
}
