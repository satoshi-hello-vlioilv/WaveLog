//! 設定系マスタ（稼働カレンダー・勤務体系・換算係数の上書き）の書き手（§9.751）。画面と同じ口で固定すること:
//!
//!  1. 稼働カレンダー: 設備ごとに全置換・区分は曜日／特異日だけ・他の設備の行に触らない・断った保存は元の行を壊さない
//!  2. 勤務体系: 体系と区分を1回で保存（区分は全置換）・名称が空／時刻の形／同じ時刻を断る・1桁の時刻は HH:MM へ
//!  3. 日付補正は日を跨ぐ区分にだけ持つ（跨がなければ 0）・±7 で止める・送らなければ -1
//!  4. 設備の割当（0件＝全設備共通）・体系の更新・削除
//!  5. 換算係数の上書き: 作る・直す（同じ行）・BASE は水準が空・係数なしで解除・数でない係数は断る
//!  6. 予定まわりのマスタを読む7本は、まっさらな端末でも答える（§9.781）
//!
//! 起動のときの表の用意と一度きりの引き継ぎは `test_startup`（§9.806）。

use crate::app::App;
use crate::kit::{Net, Temp};
use serde_json::{json, Value};

const CAL: &str = "/api/schedule/calendar";
const SHIFT: &str = "/api/schedule/shift-pattern-master";
const OVER: &str = "/api/schedule/load-factors/override";
const EQ: &str = "設定設備";

/// 400 で、理由にその言葉がある。
fn denied(r: &(i64, Value), word: &str) -> bool {
    r.0 == 400 && r.1["error"].as_str().is_some_and(|e| e.contains(word))
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("cfgmaster");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    doors(t, &mut a);
    calendar(t, &mut a);
    shifts(t, &mut a);
    overrides(t, &mut a);
}

/// 6
fn doors(t: &mut Net, a: &mut App) {
    let list = ["stop-category-master", "stop-reason-master", "stop-sub-master", "stop-minutes-master", "row-style-master", "shift-pattern-master"];
    let list = list.map(|p| (p, "items")).into_iter().chain([("calendar", "entries")]);
    let bad: Vec<String> = list
        .filter_map(|(path, key)| {
            let j = a.get(&format!("/api/schedule/{path}"));
            let ok = j["ok"] == true && j["configured"] == true && j["stale"] == false && j[key].is_array();
            (!ok).then(|| format!("{path}: {j}"))
        })
        .collect();
    t.none("読む口が7本とも答える", &bad, 3);
    let r = a.call("GET", "/api/schedule/stop-sub-master?stopReasonId=abc", Value::Null);
    t.rec("読めない停止理由IDは400で断る", denied(&r, "停止理由ID"), r.1.to_string());
}

/// 1
fn calendar(t: &mut Net, a: &mut App) {
    let other = "別の設備";
    let read = |a: &mut App, eq: &str| a.get(&format!("{CAL}?equipment={eq}"))["entries"].as_array().cloned().unwrap_or_default();
    let week = json!({"kind": "曜日", "weekday": 0, "active": true, "start": "08:00", "end": "17:00"});
    let rows = json!([week, {"kind": "曜日", "weekday": 1, "active": false, "start": "", "end": ""}, {"kind": "特異日", "date": "2026-08-15", "active": false}]);
    let r = a.post(CAL, json!({"equipment": EQ, "entries": rows}));
    t.rec("カレンダーを保存できる", r.0 == 200 && r.1["ok"] == true && r.1["equipment"] == EQ, r.1.to_string());
    let got = read(a, EQ);
    let ok = got.len() == 3
        && got[0]["weekday"] == 0
        && got[0]["active"] == true
        && got.iter().any(|e| e["kind"] == "特異日" && e["date"] == "2026-08-15" && e["active"] == false);
    t.rec("3行が読める（曜日・稼働の真偽・特異日の日付）", ok, json!(got).to_string());
    a.post(CAL, json!({"equipment": other, "entries": [{"kind": "曜日", "weekday": 3, "active": true, "start": "09:00", "end": "18:00"}]}));
    a.post(CAL, json!({"equipment": EQ, "entries": [week]}));
    let n = [read(a, EQ).len(), read(a, other).len()];
    t.rec("保存し直すと全置換（1行になる）・ほかの設備の行は触らない", n == [1, 1], format!("{n:?}"));
    let r = a.post(CAL, json!({"equipment": EQ, "entries": [{"kind": "週", "weekday": 1}]}));
    t.rec("区分が曜日・特異日でなければ断る", denied(&r, "区分は曜日または特異日"), r.1.to_string());
    t.rec("断った保存は元の行を壊さない（取引ごと戻る）", read(a, EQ).len() == 1, "");
    a.post(CAL, json!({"equipment": EQ, "entries": []}));
    t.rec("空で保存すると消える", read(a, EQ).is_empty(), "");
}

/// 2〜4
fn shifts(t: &mut Net, a: &mut App) {
    let item = |a: &mut App, id: &Value| {
        let j = a.get(&format!("{SHIFT}?scope=all"));
        j["items"].as_array().into_iter().flatten().find(|x| x["id"] == *id).cloned().unwrap_or(Value::Null)
    };
    let names = |v: &Value| v["segments"].as_array().into_iter().flatten().map(|s| s["name"].clone()).collect::<Vec<_>>();
    let segs = json!([
        {"name": "1直", "start": "7:00", "end": "15:00"},
        {"name": "2直", "start": "15:00", "end": "23:00", "dayOffset": 3},
        {"name": "3直", "start": "23:00", "end": "07:00", "dayOffset": 99},
    ]);
    let r = a.post(SHIFT, json!({"name": "3交代", "equipment": [EQ], "segments": segs}));
    let id = r.1["id"].clone();
    t.rec("体系と区分を1回で保存できる", r.0 == 200 && r.1["created"] == true && r.1["savedSegments"] == 3, r.1.to_string());
    let it = item(a, &id);
    let s = &it["segments"];
    t.rec("1桁の時刻は HH:MM へそろう", s[0]["start"] == "07:00", s[0].to_string());
    let ok = s[0]["dayOffset"] == 0 && s[1]["dayOffset"] == 0 && s[1]["crossesMidnight"] == false;
    t.rec("跨がない区分の日付補正は 0（値を持たせない）", ok, s[1].to_string());
    t.rec("跨ぐ区分は ±7 で止める", s[2]["crossesMidnight"] == true && s[2]["dayOffset"] == 7, s[2].to_string());
    t.rec("設備の割当が付く", it["equipment"] == json!([EQ]) && it["equipmentText"] == EQ, it["equipmentText"].to_string());
    let night = json!([{"name": "夜勤", "start": "23:00", "end": "7:00"}, {"name": "準夜", "start": "19:00", "end": "3:00", "dayOffset": 0}]);
    let two = a.post(SHIFT, json!({"name": "現場歴", "equipment": [], "segments": night})).1["id"].clone();
    let it = item(a, &two);
    let day = |n: &str| it["segments"].as_array().into_iter().flatten().find(|s| s["name"] == n).map(|s| s["dayOffset"].clone());
    t.rec("日を跨ぐ区分の既定は -1（送らなければ）・明示した 0 は残る", day("夜勤") == Some(json!(-1)) && day("準夜") == Some(json!(0)), it["segments"].to_string());

    let day = json!([{"name": "日勤", "start": "08:15", "end": "17:05"}]);
    let r = a.post(SHIFT, json!({"id": id, "name": "3交代改", "equipment": [], "segments": day}));
    let it = item(a, &id);
    let ok = r.0 == 200 && r.1["created"] == false && it["name"] == "3交代改" && names(&it) == ["日勤"];
    t.rec("更新で名前・区分が入れ替わる（全置換）", ok, it.to_string());
    t.rec("割当が空なら全設備共通", it["equipment"] == json!([]) && it["equipmentText"] == "全設備共通", it["equipmentText"].to_string());
    for (what, body, word) in [
        ("区分の名称が空なら断る", json!({"id": id, "name": "x", "segments": [day[0], {"name": "", "start": "1:00", "end": "2:00"}]}), "勤務区分の名称"),
        ("時刻の形が違えば断る", json!({"id": id, "name": "x", "segments": [{"name": "a", "start": "25:00", "end": "02:00"}]}), "HH:MM"),
        ("開始と終了が同じなら断る", json!({"id": id, "name": "x", "segments": [{"name": "a", "start": "08:00", "end": "08:00"}]}), "同じ"),
        ("体系の名称が空なら断る", json!({"name": "  ", "segments": []}), "勤務体系の名称"),
        ("無い体系の更新は断る", json!({"id": 99999999, "name": "x"}), "見つかりません"),
        ("区分の指定が配列でなければ断る", json!({"name": "x", "segments": "abc"}), "不正"),
    ] {
        let r = a.post(SHIFT, body);
        t.rec(what, denied(&r, word), r.1.to_string());
    }
    let it = item(a, &id);
    t.rec("断った保存は元の体系と区分を壊さない", it["name"] == "3交代改" && names(&it) == ["日勤"], it.to_string());
    let r = a.post(SHIFT, json!({"id": id, "name": "3交代改", "equipment": [EQ]}));
    let ok = r.0 == 200 && r.1["savedSegments"].is_null() && names(&item(a, &id)) == ["日勤"];
    t.rec("区分を送らない更新は区分に触らない", ok, r.1.to_string());
    let delete = format!("{SHIFT}/delete");
    let r = [a.post(&delete, json!({})), a.post(&delete, json!({"id": id}))];
    let ok = denied(&r[0], "ID") && r[1].0 == 200 && item(a, &id).is_null() && !item(a, &two).is_null();
    t.rec("削除はIDが要る・消せば一覧から外れる（ほかの体系は残る）", ok, format!("{r:?}"));
}

/// 5
fn overrides(t: &mut Net, a: &mut App) {
    // 効いている行（因子・水準・係数）
    let rows = |a: &App| -> Vec<(String, String, f64)> {
        let c = a.master();
        let q = "SELECT [因子],Nz([水準],''),[係数] FROM [負荷率上書きマスタ] WHERE [設備名]=? AND ([有効] IS NULL OR [有効]<>0) ORDER BY 1,2";
        let mut st = c.prepare(q).expect("上書きの表");
        let got = st.query_map([EQ], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).expect("上書きの行");
        got.collect::<rusqlite::Result<_>>().expect("上書きの行")
    };
    let row = |f: &str, l: &str, k: f64| (f.to_string(), l.to_string(), k);
    let one = |more: Value| {
        let mut b = json!({"equipment": EQ, "factor": "thickness", "level": "厚い"});
        b.as_object_mut().expect("本文").extend(more.as_object().cloned().unwrap_or_default());
        b
    };
    let r = a.post(OVER, one(json!({"coefficient": 1.25, "reason": "試し"})));
    let id = r.1["id"].clone();
    t.rec("上書きを作れる", r.0 == 200 && r.1["created"] == true && id.is_i64(), r.1.to_string());
    let r = a.post(OVER, one(json!({"coefficient": 1.5})));
    let ok = r.0 == 200 && r.1["created"] == false && r.1["id"] == id && rows(a) == [row("thickness", "厚い", 1.5)];
    t.rec("同じ(設備,因子,水準)は同じ行を直す", ok, format!("{:?}", rows(a)));
    let r = a.post(OVER, one(json!({"factor": "BASE", "level": "無視される", "coefficient": 30})));
    t.rec("BASE の水準は空に固定", r.0 == 200 && rows(a)[0] == row("BASE", "", 30.0), format!("{:?}", rows(a)));
    let r = [a.post(OVER, one(json!({"coefficient": "あ"}))), a.post(OVER, one(json!({"factor": "", "coefficient": 1})))];
    t.rec("数でない係数・因子が無い物は断る", denied(&r[0], "float") && denied(&r[1], "因子"), format!("{r:?}"));
    let r = a.post(OVER, one(json!({})));
    let ok = r.0 == 200 && r.1["cleared"] == true && rows(a) == [row("BASE", "", 30.0)];
    t.rec("係数を送らなければ解除（ほかの因子は残る）", ok, format!("{:?}", rows(a)));
    let r = a.post(OVER, one(json!({})));
    t.rec("解除する行が無ければ断る", denied(&r, "見つかりません"), r.1.to_string());
}
