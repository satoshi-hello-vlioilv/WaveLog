//! 仕掛から消えたロットを「実績」で突き合わせる（§9.364）・時刻の登録（§9.514）。
//!
//! 利用者の指示: 「作業スケジュール表に組んだロットが、仕掛データから消えた場合は、作業完了または作業開始したものとして扱いたいです。…
//! 仕掛データから消えたロットを「実績」から「ロット番号」と「鋳造番号」と「前工程実績_作業終了_日付」の組み合わせで検索し、対象のロットが
//! HITした場合、作業完了とし、スケジュールデータにHITした実績データを保存して実績データが今度更新されてなくなっても保持できるように
//! してください。このキーの組み合わせは後から変更できるようにしてほしいです。」
//!
//! ここで固定すること:
//!  1. 役割「実績」が語彙にあり、データソース1件に付けられる
//!  2. 突合の設定は`クエリ結合マスタ`の普通の1行（既定はロット番号／鋳造番号／前工程実績_作業終了_日付・§9.367）
//!  3. **仕掛に在る**ロットは今までどおり「予定」のまま
//!  4. **仕掛から消えて実績にHIT** → 完了。HITした実績の行が付く
//!  5. **仕掛から消えて実績に無い** → 完了（§9.514で改めた・利用者の指示「仕掛からなくなったものは基本的に作業完了している」）。
//!     時刻は「未登録」と名乗る。完了にならない行は、理由を行が名乗る（§9.462）
//!  6. HITした実績は**予定へ保存**され、突合を止めても残る
//!  7. 判定できないときは**状態を1つも動かさない**（分からないことを分かったことにしない）
//!  8. **時刻の登録**: 仕掛落ちのロットと、後ろの作業が始まった設備停止は完了側へ移り「時刻未登録」。開始だけ（見積で終わる）／開始と
//!     終了を登録でき、登録すると段「履歴」にも時刻つきで出る。履歴から直せる

use crate::app::App;
use crate::finish_lab::{change, desk, finishing, joins, row, state, work, END, EQ, JOINS};
use crate::kit::{root, until, until_for, Net};
use crate::share::{plan, rows, Share, PLAN};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use wavelog_core::{schedule_actuals, schedule_unplanned};

pub fn run(t: &mut Net) {
    let share = Share::new("actualmatch");
    let mut a = desk(&share);
    settings(t, &mut a);
    let hit = lots(t, &mut a);
    notes(t);
    kept(t, &mut a, &share, &hit);
    times(t, &mut a);
    let e = work(&mut a, "", "", "");
    let why = e["missingReason"].as_str().unwrap_or("").contains("の値がありません"); // 理由は足りない鍵を名指す（§9.596）
    let ok = e["state"] == "予定" && e["missingFromWork"].is_null() && why;
    t.rec("鍵が揃わない行は状態を動かさない（分からないことを分かったことにしない）", ok, state(&e));
}

/// 1・2. 役割と、突合の設定
fn settings(t: &mut Net, a: &mut App) {
    let got = a.get("/api/data-source-master");
    let purposes = got["purposes"].to_string();
    t.rec("役割の語彙に「実績」がある", purposes.contains("\"実績\""), purposes);
    // 突合キーの欄は**データ接続から消した**（§9.367、利用者の指示「データ接続部にはなくてもよい」）
    let items = got["items"].as_array().cloned().unwrap_or_default();
    let gone = got.get("matchKeyDefaults").is_none() && items.iter().all(|x| x.get("matchKeyList").is_none());
    t.rec("データ接続は突合キーを画面へ返さない（§9.367）", gone, "");
    let act: Vec<&Value> = items.iter().filter(|x| x["purpose"] == "実績").map(|x| &x["key"]).collect();
    t.rec("役割「実績」はデータソース1件に付く", act == ["SIKALOTACT"], format!("{act:?}"));
    let defs = finishing(a);
    let one = defs.first().cloned().unwrap_or(Value::Null);
    let plain = defs.len() == 1 && one["id"].is_i64() && one.get("builtin").is_none_or(|b| b != true);
    t.rec("突合の設定は保存された行だけ（保存されていない既定の1件は無い）", plain, format!("{}件 {}", defs.len(), one["name"]));
    a.mode("edit");
    let r = a.post(&format!("{JOINS}/probe"), one.clone()).1["result"].take();
    a.mode("schedule");
    let read = r["ok"] == true && r["matched"].as_i64().is_some_and(|n| n >= 3);
    t.rec("仕掛と実績を実際に読めている", read, format!("{} {} {}", r["matched"], r["table"], r["reason"]));
    t.rec("移行した行は「前工程実績_作業終了_日付」を完了日時に使う", one["finishColumn"] == END, one["finishColumn"].to_string());
}

/// 3〜5. 仕掛に在る・消えて実績に在る・どこにも無い。→ 実績に当たった予定の ID
fn lots(t: &mut Net, a: &mut App) -> Value {
    // 仕掛には無い列がある（前工程実績_作業終了_日付）。在席は仕掛にも在る列だけで見るので、それでも「仕掛にある」と答える
    let now = root().join("db/test_fixture/sikalotnow_test.sqlite3");
    let c = Connection::open_with_flags(now, OpenFlags::SQLITE_OPEN_READ_ONLY).expect("仕掛");
    let sql = "SELECT [ロット番号],COALESCE([鋳造番号],'') FROM [仕掛] WHERE [ロット番号]<>'' LIMIT 1";
    let (lot, casting): (String, String) = c.query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?))).expect("仕掛の1件");
    let e = work(a, &lot, &casting, "2026-09-01");
    t.rec("仕掛に在るロットは「予定」のまま", e["state"] == "予定" && e["missingFromWork"] == false, state(&e));

    let hit = work(a, "ACT0001", "C9001", "2026-09-01");
    let src = &hit["actualSource"];
    let ok = hit["state"] == "完了" && hit["missingFromWork"] == true && src.is_object();
    t.rec("仕掛から消えて実績にHITしたら「完了」", ok, state(&hit));
    let whole = src["前工程実績_設備名"] == "前工程1号" && src["前工程実績_数量"] == 120;
    t.rec("HITした実績の中身がそのまま付く（列を選り好みしない）", whole, src.to_string());
    // 完了時刻（§9.365）。**さかのぼりで隠せるのはここに時刻が入った行だけ**
    let at = hit["finishedAt"].as_str().unwrap_or("");
    t.rec("完了日時が「指定した列」から入る", at.starts_with("2026-09-01"), at);

    let gone = work(a, "GONE", "C0000", "2026-09-09");
    let ok = gone["state"] == "完了" && gone["missingFromWork"] == true && gone["actualSource"].is_null();
    t.rec("仕掛から消えて実績にも無ければ「完了」（仕掛から無くなった＝作業は終わっている）", ok, state(&gone));
    let said = gone["timesNeeded"] == true && gone["doneReason"].as_str().is_some_and(|r| r.contains("仕掛"));
    t.rec("時刻が分からないことを名乗る（時刻未登録・理由つき）", said, gone["doneReason"].to_string());
    let still = gone["ongoing"] != true && gone["plannedStart"].is_null();
    t.rec("完了側の行は後ろの予定を押さない（作業中として居座らない）", still, format!("{} {}", gone["ongoing"], gone["plannedStart"]));
    hit["id"].clone()
}

/// 5の続き: 完了にならない理由を行が名乗る（§9.462）。3項目の突合で当たらないのに、同じロットの測定データは完了している
/// ——突き合わせの問題なので、**どの項目が違うか**を行に書く。
fn notes(t: &mut Net) {
    let payload = json!({"basic": {"lotNo": "L1", "castingNo": "C1", "mfgMaterial": "M1"},
                         "workTime": {"startAt": "2026-09-01T08:00:00", "endAt": "2026-09-01T09:00:00"}});
    let done = [json!({"id": "x", "status": "完了", "updated_at": "2026-09-01T09:00:00", "equipment": EQ, "payload": payload.to_string()})];
    let index = schedule_actuals::build_actual_index(&done);
    let lots = schedule_unplanned::lot_index(&index);
    let note = |lot: &str, missing: Value, why: &str, detail: Value| {
        let entry = json!({"kind": "作業", "state": "予定", "parentId": null, "lotNo": lot, "castingNo": "",
                           "missingFromWork": missing, "missingReason": why});
        schedule_unplanned::advance_note(&entry, &detail, &lots).unwrap_or(Value::Null)
    };
    let (at_work, in_work) = (json!(false), "仕掛にあります。");
    let n = note("L1", at_work.clone(), in_work, json!({"lotNo": "L1", "castingNo": "C1"}));
    let text = n["text"].as_str().unwrap_or("");
    let ok = n["code"] == "recordMismatch" && text.contains("製造材質（予定: 空") && !text.contains("鋳造番号（");
    t.rec("測定済みなのに製造材質が予定に無ければ「測定済み・不一致」と名指しする", ok, n.to_string());
    let n = note("L1", at_work, in_work, json!({"lotNo": "L1", "castingNo": "C1", "mfgMaterial": "M1"}));
    t.rec("3項目がそろって一致するなら理由を付けない（完了になる側）", n.is_null(), n.to_string());
    let why = "予定の側に突合キー（検査番号）の値が揃っていません。";
    let n = note("L1", Value::Null, why, json!({"lotNo": "L2"}));
    let ok = n["code"] == "finishUnknown" && n["text"].as_str().is_some_and(|x| x.contains("検査番号"));
    t.rec("仕掛から消えたかを判定できない行は「完了判定できず」と理由を出す", ok, n.to_string());
    let n = note("L1", Value::Null, "完了突合の設定がありません", json!({"lotNo": "L2"}));
    t.rec("完了突合が無いことは行には付けない（全行に共通・warningsで1回言う）", n.is_null(), n.to_string());
}

/// 6. HITした実績は予定へ保存され、突合を止めても残る
fn kept(t: &mut Net, a: &mut App, share: &Share, hit: &Value) {
    let pending = |a: &mut App| plan(a, EQ)["keepPending"].as_i64().unwrap_or(-1);
    // 開いたときの保存は、応答が`keepPending`で言い、画面が見回りを起こす（§9.734・§9.735）
    let n = pending(a);
    t.rec("未保存の実績があれば応答が keepPending で言う", n >= 1, n.to_string());
    let saved = until_for(45, || {
        a.post("/api/schedule/keep/wake", json!({})); // 直前に起こされていれば30秒は早まらない（上限は左の45秒）
        row(a, hit)["actualSourceSaved"] == true
    });
    t.rec("見回りが HITした実績を予定へ保存する", saved, "");
    let n = pending(a);
    t.rec("保存したあとは keepPending が0（残すものが無い）", n == 0, n.to_string());
    // 応答は手元の写しから答えるので、共有へ押し出し終わるより先に「保存済み」と言うことがある（main の CI で1回踏んだ）。押し出しを待つ
    let kept = || share.column("SELECT [実績JSON] FROM [作業予定] WHERE [ロット番号]='ACT0001'").concat();
    until(|| !kept().is_empty());
    let there = kept();
    t.rec("共有スケジュールの行に実績の写しが入っている", there.contains("前工程1号"), &there);

    // 見回りは GONE（実績に無い）を残さない。突合を止めると、保存してある行だけが完了のまま（§9.367）
    let one = finishing(a).remove(0);
    let off = change(a, &one, json!({"enabled": "無効"}));
    a.mode("schedule");
    let still = row(a, hit);
    let ok = off == 200 && still["state"] == "完了" && still["actualSource"].is_object();
    t.rec("完了突合を止めても、保存済みなら完了のまま", ok, state(&still));
    let gone = rows(a, EQ).into_iter().find(|e| e["lotNo"] == "GONE").unwrap_or(Value::Null);
    let ok = gone["state"] == "予定" && gone["missingFromWork"].is_null();
    t.rec("完了突合を止めると、保存していない行は状態を動かさない", ok, state(&gone));
    let on = change(a, &one, json!({"enabled": "有効"}));
    a.mode("schedule");
    let back = joins(a).iter().any(|x| x["id"] == one["id"] && x["active"] == true);
    t.rec("止めた完了突合を有効へ戻せる", on == 200 && back, on.to_string());
}

fn update(a: &mut App, id: &Value, more: Value) -> (i64, Value) {
    let mut body = json!({"id": id, "equipment": EQ});
    body.as_object_mut().expect("本文").extend(more.as_object().expect("変える値").clone());
    a.post(&format!("{PLAN}/update"), body)
}

/// 段「履歴」の、その予定の行。
fn history(a: &mut App, id: &Value) -> Value {
    let j = a.get(&format!("/api/schedule/history?equipment={EQ}&from=2026-09-25&to=2026-09-26"));
    j["entries"].as_array().into_iter().flatten().find(|e| e["id"] == *id).cloned().unwrap_or(Value::Null)
}

fn starts(v: &Value, head: &str) -> bool {
    v.as_str().is_some_and(|s| s.starts_with(head))
}

/// 時刻の登録（8）。並び: …（前の節の行）→ 停止S1 → 仕掛落ちGONE2 → 停止S2。GONE2 は完了側へ移るので、その前の S1 は「後ろの作業が始まった」＝
/// 済んだ停止。S2 の後ろには何も無いので予定のまま（対照）。
fn times(t: &mut Net, a: &mut App) {
    a.mode("edit");
    let (_, reason) = a.post("/api/schedule/stop-reason-master", json!({"equipment": EQ, "category": "段取り", "name": "段取り替え"}));
    a.mode("schedule");
    let stop = |a: &mut App| {
        let body = json!({"equipment": EQ, "kind": "設備停止", "stopReasonId": reason["id"], "estimateMinutes": 30, "position": "end"});
        let (code, j) = a.post(&format!("{PLAN}/add"), body);
        assert!(code == 200, "設備停止: {j}");
        j["id"].clone()
    };
    let s1 = stop(a);
    let lot = work(a, "GONE2", "C0001", "2026-09-09")["id"].clone();
    let s2 = stop(a);
    let e = row(a, &s1);
    let ok = e["state"] == "完了" && e["timesNeeded"] == true && e["doneReason"].as_str().is_some_and(|r| r.contains("後ろ"));
    t.rec("後ろの作業が始まった設備停止は完了側へ移り、時刻未登録と名乗る", ok, format!("{} {}", e["state"], e["doneReason"]));
    let e = row(a, &s2);
    let ok = e["state"] == "予定" && e["timesNeeded"] != true;
    t.rec("後ろに何も始まっていない設備停止は予定のまま（対照）", ok, e["state"].to_string());
    let hint = row(a, &lot)["timesHint"].take();
    let ok = hint["minutes"].as_f64().is_some_and(|m| m > 0.0) && hint.get("startFrom").is_some();
    t.rec("入力の手がかり（開始の候補とその出どころ・見積の分）をサーバーが添える", ok, hint.to_string());

    let (code, j) = update(a, &lot, json!({"actualStart": "2026-09-26T08:00"}));
    let e = row(a, &lot);
    let at = &e["actual"];
    let ends = at["endAt"].is_string() && at["source"] == "手入力" && at["endFrom"] == "見積";
    let ok = code == 200 && starts(&at["startAt"], "2026-09-26T08:00") && ends && e["timesNeeded"] != true;
    t.rec("開始だけ登録すると、終わりは開始＋見積（出どころ「見積」）", ok, format!("{code} {at} {}", j["error"]));
    let (code, j) = update(a, &s1, json!({"actualStart": "2026-09-26T07:30", "actualEnd": "2026-09-26T07:55"}));
    let e = row(a, &s1);
    let at = &e["actual"];
    let ends = starts(&at["endAt"], "2026-09-26T07:55") && at["minutes"].as_f64() == Some(25.0) && at["endFrom"] == "手入力";
    let ok = code == 200 && ends && e["state"] == "完了" && e["timesNeeded"] != true;
    t.rec("開始と終了を登録できる（分単位・完了が確定する）", ok, format!("{code} {at} {}", j["error"]));
    let (code, j) = update(a, &s1, json!({"actualStart": "2026-09-26T08:00", "actualEnd": "2026-09-26T07:00"}));
    let ok = code == 400 && j["error"].as_str().is_some_and(|e| e.contains("前"));
    t.rec("終わりが始まりより前なら断る（理由を言う）", ok, format!("{code} {j}"));
    until(|| !history(a, &s1).is_null());
    let h = history(a, &lot);
    let by = h["atSource"].as_str().is_some_and(|x| x.contains("手入力"));
    let ok = h["cat"] == "done" && starts(&h["start"], "2026-09-26T08:00") && by;
    t.rec("登録した作業は段「履歴」に完了として時刻つきで出る（出どころ＝手入力）", ok, h.to_string());
    let h = history(a, &s1);
    let ok = h["cat"] == "stop" && starts(&h["start"], "2026-09-26T07:30") && h["minutes"].as_f64() == Some(25.0);
    t.rec("登録した設備停止も段「履歴」に止めた時刻で出る", ok, h.to_string());
    t.rec("履歴の行は時刻を直せるかを名乗る（手で入れた時刻だけ）", h["timesEditable"] == true, h["timesEditable"].to_string());
    let (code, _) = update(a, &s1, json!({"actualStart": "2026-09-26T07:35", "actualEnd": "2026-09-26T08:05"}));
    let h = history(a, &s1);
    let ok = code == 200 && starts(&h["start"], "2026-09-26T07:35") && h["minutes"].as_f64() == Some(30.0);
    t.rec("履歴から時刻を直せる（直した時刻がそのまま出る）", ok, h.to_string());
}
