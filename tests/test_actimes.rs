//! 測定実績の値の出どころ（§9.631 ②・`actuals_read.rs`・§9.794）。
//!
//! 利用者の指示: 「測定データの登録がなくても、作業開始時刻と作業終了時刻の欄は列に出せるようにしてください。現状、入力してあるはずの
//! 操業データや測定データで打ち込まれたなどがほとんど表示されておらず、すべてを対象にしたいです。」
//!
//! 画面と同じ口だけで見る。固定すること:
//!  1. 操業データの道（`settings.opData.<項目名>`）で記録の値が引ける（前は抜粋の置き場と食い違って必ず空だった）
//!  2. 記録に作業開始・作業終了が無ければ、その記録が当たった予定の行の実績で補い、出どころを言う（`timeFrom`）
//!  3. 記録に時刻があれば記録が正（予定の実績で上書きしない）
//!  4. 補った時刻で現場日を決める（期間で絞れる）
//!  5. ダッシュボードが数える測定データの写しは、測定実績と同じ行・候補の列（操業データ等）を持つ。
//!     「幅[mm]」のように`]`のある項目があっても作れる（前は写しごと失敗してダッシュボードの測定データが全部出なかった）
//!  6. 作業予定が未設定でも、測定実績は記録の時刻だけで出る。作業予定の写しは理由を返す
//!  7. 記録を足した・勤務体系を直したらすぐ作り直す・変わらなければ作り直さない
//!
//! 行の細部（壊れた記録・片方だけの時刻・期間の境）は凍結した試験表`actuals`が見る。

use crate::app::App;
use crate::kit::Net;
use crate::share::{Share, PLAN};
use rusqlite::{types::Value as Sql, Connection};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const EQ: &str = "実績試験設備";

/// 記録と予定は ロット番号・鋳造番号・材質 の3つで当たる。
fn keys(lot: &str) -> Value {
    json!({"lotNo": lot, "castingNo": "C1", "mfgMaterial": "M1"})
}

fn ok(what: &str, (code, j): (i64, Value)) -> Value {
    assert!(code == 200, "{what}: {code} {j}");
    j
}

/// 測定記録を1件、本物の書き手から入れる。
fn save(a: &mut App, lot: &str, op: Value, work: Value, status: &str) {
    let settings = json!({"registeredEquipment": EQ, "opData": op});
    let payload = json!({"id": lot, "status": status, "basic": keys(lot), "settings": settings, "workTime": work});
    let body = json!({"id": lot, "equipment": EQ, "lotNo": lot, "status": status, "codec": "json-full-v32", "payload": payload.to_string()});
    ok("測定記録", a.post("/api/measurement/backup", body));
}

fn actuals(a: &mut App, query: &str) -> Value {
    a.get(&format!("/api/measurement/actuals?{query}"))
}

/// 測定実績の1行の時刻と出どころ。
fn times(x: &Value) -> [&str; 3] {
    ["workStart", "workEnd", "timeFrom"].map(|k| x[k].as_str().unwrap_or("?"))
}

fn material(a: &mut App, kind: &str) -> Value {
    a.post("/__core/dashboard/material", json!({"kind": kind})).1
}

/// 写しの、その設備の行（列の名前つき・ロット番号の順）。
fn copied(m: &Value) -> Vec<BTreeMap<String, Sql>> {
    let c = Connection::open(m["path"].as_str().expect("写しの道")).expect("写し");
    let table = m["tables"].as_array().into_iter().flatten().find(|x| x[0] == EQ).expect("設備の表")[1].as_str().expect("表の名前");
    let mut st = c.prepare(&format!("SELECT * FROM {table} ORDER BY [ロット番号]")).expect("写しの表");
    let names: Vec<String> = st.column_names().map(|n| n.to_string()).collect();
    let row = |r: &rusqlite::Row| names.iter().enumerate().map(|(i, n)| Ok((n.clone(), r.get(i)?))).collect();
    let got = st.query_map([], row).expect("写しの行");
    got.collect::<rusqlite::Result<_>>().expect("写しの行")
}

fn text(x: &BTreeMap<String, Sql>, k: &str) -> String {
    match x.get(k) {
        Some(Sql::Text(t)) => t.clone(),
        Some(Sql::Null) | None => String::new(),
        Some(v) => format!("{v:?}"),
    }
}

fn number(x: &BTreeMap<String, Sql>, k: &str) -> Option<f64> {
    match x.get(k) {
        Some(Sql::Integer(n)) => Some(*n as f64),
        Some(Sql::Real(v)) => Some(*v),
        _ => None,
    }
}

pub fn run(t: &mut Net) {
    let share = Share::new("actimes");
    let mut a = share.pc("PC-A", &[("schedule_owner_enabled", "off")]);
    prepare(&mut a, &share);
    screen(t, &mut a);
    copies(t, &mut a);
    both_times(t, &mut a);
    alone(t, &share);
}

/// 設備・操業データの項目・予定2本（どちらも時刻あり）・記録2件。
fn prepare(a: &mut App, share: &Share) {
    a.mode("edit");
    ok("設備", a.post("/api/equipment-master", json!({"name": EQ, "user_id": "test"})));
    for name in ["良品重量", "幅[mm]"] {
        ok("項目", a.post("/api/operation-item-master", json!({"name": name, "type": "number", "user_id": "test"})));
    }
    a.mode("schedule");
    for lot in ["A", "B"] {
        let body = json!({"equipment": EQ, "kind": "作業", "lotNo": lot, "position": "end", "castingNo": "C1", "detail": keys(lot)});
        ok("予定", a.post(&format!("{PLAN}/add"), body));
    }
    let c = Connection::open(share.plan()).expect("共有の予定");
    // A は「開始」を押した（測定画面の打刻は無い）・B は手で時刻を入れた
    let started = json!({"at": "2026-03-09T08:00", "by": "test"}).to_string();
    let by_hand = json!({"startAt": "2026-03-09T08:00:00", "endAt": "2026-03-09T08:45:00", "source": "手入力"}).to_string();
    let put = |set: &str, v: &str, lot: &str| {
        let n = c.execute(&format!("UPDATE [作業予定] SET {set} WHERE [ロット番号]=?"), [v, lot]).expect("時刻を置く");
        assert!(n == 1, "{lot} の行");
    };
    put("[開始判定JSON]=?", &started, "A");
    put("[状態]='完了',[手入力実績JSON]=?", &by_hand, "B");
    // 記録は予定を入れた後（入れる前に終わった記録は予定の行へ当てない・§9.612）
    a.mode("edit"); // 測定記録を書けるのは編集モード
    save(a, "A", json!({"良品重量": 321, "オペレータ": "山田", "幅[mm]": 50}), json!({}), "編集中");
    save(a, "B", json!({}), json!({"startAt": "2026-03-09T09:05:00", "endAt": "2026-03-09T09:20:00"}), "完了");
}

/// 1〜4. 測定実績の行
fn screen(t: &mut Net, a: &mut App) {
    let want = json!({"settings.opData.良品重量": 321, "settings.opData.オペレータ": "山田", "settings.opData.無い項目": "",
                      "settings.opData.幅[mm]": 50});
    let paths: Vec<&String> = want.as_object().expect("道").keys().collect();
    let j = actuals(a, &format!("fields={}", json!(paths)));
    let of = |id: &str| j["items"].as_array().into_iter().flatten().find(|x| x["id"] == id).cloned().unwrap_or(Value::Null);
    let (ra, rb) = (of("A"), of("B"));
    t.rec("1. 操業データの道で記録の値が引ける", ra["fields"] == want, ra["fields"].to_string());
    let [from, to, said] = times(&ra);
    let filled = (from, to) == ("2026-03-09 08:00:00", "") && !["", "?", "測定画面"].contains(&said);
    t.rec("2. 記録に時刻が無ければ予定の実績で補い、出どころを言う", filled, format!("{:?}", times(&ra)));
    let own = times(&rb) == ["2026-03-09T09:05:00", "2026-03-09T09:20:00", "測定画面"];
    t.rec("3. 記録に時刻があれば記録が正（上書きしない）", own, format!("{:?}", times(&rb)));
    let day = actuals(a, &format!("from=2026-03-09&to=2026-03-09&equipment={EQ}&limit=1"));
    let dated = ra["workDate"] == "2026-03-09" && ra["workDateFrom"] == "start";
    let cut = day["total"] == 2 && day["count"] == 1 && day["truncated"] == true;
    let show = ["total", "count", "truncated"].map(|k| day[k].to_string()).join(" ");
    t.rec("4. 補った時刻で現場日を決める（期間で絞れる）・切ったことを言う", dated && cut, show);
    let none = actuals(a, "to=2026-03-08")["total"] == 0 && actuals(a, "equipment=ほか")["total"] == 0;
    t.rec("4. 期間の外・ほかの設備は出ない", none, "");
}

/// 5・7. ダッシュボードが数える写し
fn copies(t: &mut Net, a: &mut App) {
    let m = material(a, "rec");
    let rows = copied(&m);
    let first = rows.first().cloned().unwrap_or_default();
    let heads: Vec<&String> = first.keys().collect();
    let op = number(&first, "良品重量") == Some(321.0) && text(&first, "ロット番号") == "A";
    t.rec("5. 測定データの写しに候補の列が入り、良品重量は操業データから", op, format!("{heads:?}"));
    let width = number(&first, "幅[mm］");
    t.rec("5. `]`のある項目があっても写しを作れる（列の名前は全角の括弧）", width == Some(50.0), format!("{width:?}"));
    t.rec("7. 記録が変わらなければ作り直さない", material(a, "rec")["made"] == m["made"], "");
    save(a, "C", json!({}), json!({}), "完了");
    let m2 = material(a, "rec");
    let next = m2["made"].as_i64() == m["made"].as_i64().map(|n| n + 1) && m2["path"] != m["path"];
    t.rec("7. 記録を足したらすぐ作り直す（新しいファイル）", next, format!("{} → {}", m["made"], m2["made"]));
    let shift = json!({"user_id": "test", "name": "日勤だけ", "equipment": [EQ], "segments": [{"name": "日勤", "start": "08:00", "end": "20:00"}]});
    ok("勤務体系", a.post("/api/schedule/shift-pattern-master", shift));
    let m3 = material(a, "rec");
    let of_b = copied(&m3).iter().find(|x| text(x, "ロット番号") == "B").map(|x| text(x, "直"));
    let again = of_b.as_deref() == Some("日勤") && m3["path"] != m2["path"];
    t.rec("7. 勤務体系を直したら、記録が同じでも新しい直で作り直す", again, format!("{of_b:?}"));
    let plan = copied(&material(a, "plan"));
    let got: Vec<[String; 3]> = plan.iter().map(|x| ["ロット番号", "作業開始", "記録ID"].map(|k| text(x, k))).collect();
    let hit = got.len() == 2 && got[0] == ["A", "2026-03-09 08:00:00", "A"] && got[1][0] == "B" && got[1][2].is_empty();
    let name = "5. 作業予定の写しは実績の時刻と、当たった記録のIDを持つ（予定を入れる前に終わった B は当たらない）";
    t.rec(name, hit, format!("{got:?}"));
}

/// 3. 記録にも、当たった予定の行にも時刻があるとき（B を、予定を入れた後の時刻で書き直して予定の行へ当てる）
fn both_times(t: &mut Net, a: &mut App) {
    save(a, "B", json!({}), json!({"startAt": "2099-03-09T09:05:00", "endAt": "2099-03-09T09:20:00"}), "完了");
    let hit = copied(&material(a, "plan")).iter().any(|x| text(x, "ロット番号") == "B" && text(x, "記録ID") == "B");
    let j = actuals(a, "");
    let row = j["items"].as_array().into_iter().flatten().find(|x| x["id"] == "B").cloned().unwrap_or(Value::Null);
    let own = times(&row) == ["2099-03-09T09:05:00", "2099-03-09T09:20:00", "測定画面"];
    t.rec("3. 予定の行に手で入れた時刻があっても、記録の時刻が正", hit && own, format!("当たった={hit} {:?}", times(&row)));
}

/// 6. 作業予定が未設定の端末
fn alone(t: &mut Net, share: &Share) {
    let mut b = App::new(share.at("alone"), &[("pc_name", "PC-B")]);
    b.mode("edit");
    save(&mut b, "B", json!({}), json!({"startAt": "2026-03-09T09:05:00", "endAt": "2026-03-09T09:20:00"}), "完了");
    let j = actuals(&mut b, "");
    let rows: Vec<(&Value, &str)> = j["items"].as_array().into_iter().flatten().map(|x| (&x["id"], times(x)[2])).collect();
    t.rec("6. 作業予定が未設定でも記録の時刻だけで出る", rows == [(&json!("B"), "測定画面")], format!("{rows:?}"));
    let m = material(&mut b, "plan");
    let why = m["fail"]["status"] == 404 && m["fail"]["error"].as_str().is_some_and(|e| e.contains("共有先が未設定"));
    t.rec("6. 作業予定の写しは理由を返す", why, m.to_string());
    let (code, _) = b.post("/__core/dashboard/material", json!({"kind": "x"}));
    t.rec("6. 知らない元は断る", code == 400, code.to_string());
}
