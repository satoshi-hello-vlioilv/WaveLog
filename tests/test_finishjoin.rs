//! 完了突合をクエリ結合マスタの1行として持つ（§9.365）。
//!
//! 利用者の指示: 「今回追加した「実績」の完了突合せを、クエリ結合のようなスタイルでデータをキーで突合せする汎用スタイルにしてほしいです。
//! 結合後に、どのデータを使えるようにするか、作業スケジュールに使用可能とするデータも選べるようにしてください。…作業スケジュールで完了と
//! なったものは、指定した作業日時を完了時刻として、記録し…」
//!
//! ここで固定すること:
//!  1. `クエリ結合マスタ`に**用途**があり、「完了突合」で1行登録できる。前の版から移した行も、普通に編集できる（§9.367）
//!  2. **左右で別の列名**を組める
//!  3. **取り込む列と接頭辞**が効く＝「結合後にどのデータを使えるようにするか」
//!  4. **完了日時列**の値が`finishedAt`に入る（時刻まで入っている列も読める）
//!  5. 効くのは登録された行だけ。1件も無ければ変換しない（§9.367）
//!  6. 一覧の結合は「**作業スケジュールでも使う**」を外せる
//!  7. 保存する前の**下見**が相手の側を見て答える

use crate::app::App;
use crate::finish_lab::{change, desk, finishing, joins, state, work, JOINS};
use crate::kit::Net;
use crate::share::Share;
use serde_json::{json, Value};

/// 左右で名前の違う組（既定の設定では作れない。実績の[材料ロット]は[ロット番号]と同じ値を持つ）。
fn other_names() -> Value {
    json!([{"left": "ロット番号", "right": "材料ロット"}, {"left": "鋳造番号", "right": "鋳造番号"}])
}

const ENDS: &str = "前工程実績_作業終了_日時";
const TAKES: [&str; 2] = ["前工程実績_設備名", "前工程実績_数量"];

/// 仕掛（左）→ 実績（右）の結合の本文。
fn body(name: &str, purpose: &str, more: Value) -> Value {
    let mut b = json!({"name": name, "left": "SIKALOTNOW", "right": "SIKALOTACT", "purpose": purpose, "keys": other_names(), "enabled": "有効"});
    b.as_object_mut().expect("本文").extend(more.as_object().expect("足す値").clone());
    b
}

pub fn run(t: &mut Net) {
    let share = Share::new("finishjoin");
    let mut a = desk(&share);
    a.mode("edit");
    moved(t, &mut a);
    renamed(t, &mut a);
    probe(t, &mut a);
    listed(t, &mut a);
}

/// 1・5. 用途の語彙・前の版から移した行・1件も無いとき
fn moved(t: &mut Net, a: &mut App) {
    let got = a.get(JOINS);
    let keys: Vec<&Value> = got["purposes"].as_array().into_iter().flatten().map(|p| &p["key"]).collect();
    t.rec("用途の語彙は「一覧に列を足す」と「完了突合」の2つ", keys == ["", "完了突合"], format!("{keys:?}"));
    let plain = got["purposeDefault"] == "";
    t.rec("用途の既定は「一覧に列を足す」（保存済みの行の意味を変えない）", plain, got["purposeDefault"].to_string());
    // **保存されていない「既定の1件」は持たない**（編集も削除もできないものを残さない）
    let none = got.as_object().is_some_and(|m| !m.keys().any(|k| k.contains("uiltinFinish")));
    t.rec("保存されていない「既定の完了突合」を返さない（§9.367）", none, "");
    let all = finishing(a);
    let ok = all.len() == 1 && all[0]["id"].is_i64() && all[0]["keys"].as_array().is_some_and(|k| !k.is_empty());
    t.rec("旧い突合キーが「普通の1行」へ移行されている（編集できる）", ok, format!("{}件", all.len()));
    let one = all[0].clone();
    // 利用者の指摘「複製してからなら編集できます…普通に編集できるようにしてください」
    let code = change(a, &one, json!({"name": "直した名前"}));
    let now = finishing(a);
    let ok = code == 200 && now.len() == 1 && now[0]["name"] == "直した名前" && now[0]["id"] == one["id"];
    t.rec("移行した行はそのまま編集して保存できる（複製しなくてよい）", ok, format!("{code} {}", now[0]["name"]));
    // 利用者の言葉「データがなければ実績としての変換はしない。というだけで今まで通り」
    change(a, &one, json!({"enabled": "無効"}));
    a.mode("schedule");
    let e = work(a, "ACT0003", "C9003", "2026-09-03");
    let why = e["missingReason"].as_str().unwrap_or("").contains("完了突合の設定がありません");
    let ok = e["state"] == "予定" && e["missingFromWork"].is_null() && why;
    t.rec("完了突合が1件も無ければ、仕掛から消えていても状態を動かさない", ok, state(&e));
}

/// 2〜4. 左右で名前の違う列・取り込む列と接頭辞・完了日時の列
fn renamed(t: &mut Net, a: &mut App) {
    a.mode("edit");
    let more = json!({"finishColumn": ENDS, "columns": TAKES, "prefix": "実績_"});
    let (code, j) = a.post(JOINS, body("別名", "完了突合", more));
    t.rec("完了突合を1件登録できる", code == 200 && j["id"].is_i64(), j.to_string());
    let one = joins(a).into_iter().find(|x| x["id"] == j["id"]).unwrap_or(Value::Null);
    let ok = one["purpose"] == "完了突合" && one["finishColumn"] == ENDS && one["columns"] == json!(TAKES) && one["prefix"] == "実績_";
    t.rec("用途・完了日時列・取り込む列・接頭辞がそのまま保存される", ok, one.to_string());
    let on = one["useInSchedule"] == true;
    t.rec("「作業スケジュールでも使う」の既定は使う（保存値は「使わない」側だけ）", on, one["useInSchedule"].to_string());
    let defs: Vec<Value> = finishing(a).into_iter().map(|d| d["name"].clone()).collect();
    t.rec("効くのは登録された行だけ（止めた行・保存されていない定義は当たらない）", defs == ["別名"], format!("{defs:?}"));

    a.mode("schedule");
    let hit = work(a, "ACT0002", "C9002", "2026-09-02");
    let ok = hit["state"] == "完了" && hit["missingFromWork"] == true;
    t.rec("左右で名前の違う列でも突き合わせられる（完了になる）", ok, state(&hit));
    // 作業時間に使う列（ここでは完了日時の列）は選ばなくても必ず残す（§9.605・外せない）
    let want = json!({"実績_前工程実績_設備名": "前工程2号", "実績_前工程実績_数量": 80, "実績_前工程実績_作業終了_日時": "2026-09-02 13:45"});
    let src = &hit["actualSource"];
    t.rec("取り込む列（＋作業時間に使う列）だけが、接頭辞つきで持ち帰られる", *src == want, src.to_string());
    let at = hit["finishedAt"].as_str().unwrap_or("");
    t.rec("完了日時は「指定した列」から（時刻まで入っている列も読める）", at.starts_with("2026-09-02T13:45"), at);
    t.rec("どの定義で当たったかを行が名乗る", hit["finishedBy"] == "別名", hit["finishedBy"].to_string());
}

/// 7. 下見は相手の側を見る
fn probe(t: &mut Net, a: &mut App) {
    a.mode("edit");
    let mut ask = |ends: &str| {
        let more = json!({"finishColumn": ends, "keys": [{"left": "ロット番号", "right": "材料ロット"}]});
        a.post(&format!("{JOINS}/probe"), body("(下見)", "完了突合", more)).1
    };
    let full = ask(ENDS);
    let tr = &full["trial"];
    let sum: i64 = tr["counts"].as_object().into_iter().flatten().filter_map(|(_, n)| n.as_i64()).sum();
    let kinds: Vec<&String> = tr["kinds"].as_object().into_iter().flatten().map(|(k, _)| k).collect();
    let mut order: Vec<&str> = tr["order"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    order.sort();
    let mut named = kinds.clone();
    named.sort();
    let ok = tr.get("error").is_none_or(Value::is_null) && tr["plans"] == 2 && sum == 2 && !order.is_empty() && named == order;
    t.rec("いまの予定で試した内訳は、数えた件数と合う（読めなければ理由・§9.596）", ok, format!("{} {}", tr["plans"], tr["counts"]));
    let r = &full["result"];
    let ok = r["ok"] == true && r["matched"] == 3 && r["finishReadable"] == 3;
    t.rec("下見は相手の行数と「日時を読めた件数」で答える", ok, format!("{} {} {}", r["matched"], r["finishReadable"], r["reason"]));
    let note = ask("")["result"]["note"].take();
    let ok = note.as_str().is_some_and(|n| n.contains("さかのぼり"));
    t.rec("完了日時が未指定なら「さかのぼりでは常に表示される」と断る", ok, note.to_string());
}

/// 6. 一覧の結合はスケジュールで使うかを選べる
fn listed(t: &mut Net, a: &mut App) {
    let more = json!({"columns": ["前工程実績_設備名"], "prefix": "一覧_", "useInSchedule": false});
    let (code, j) = a.post(JOINS, body("一覧", "", more));
    t.rec("一覧の結合を「スケジュールでは使わない」で登録できる", code == 200, j.to_string());
    let one = joins(a).into_iter().find(|x| x["id"] == j["id"]).unwrap_or(Value::Null);
    t.rec("「使わない」が保存される", one["useInSchedule"] == false, one["useInSchedule"].to_string());
    let mut names = |more: &str| -> Vec<Value> {
        let j = a.get(&format!("/api/query-join/keys?db=SIKALOTNOW&builtin=0{more}"));
        j["joins"].as_array().into_iter().flatten().map(|x| x["name"].clone()).collect()
    };
    let (all, sc) = (names(""), names("&for=schedule"));
    let ok = all.contains(&json!("一覧")) && !sc.contains(&json!("一覧"));
    t.rec("一覧には出るが、スケジュール表には出ない", ok, format!("{all:?} / {sc:?}"));
    t.rec("完了突合の行は一覧の結合として当たらない（列を足すものではない）", !all.contains(&json!("別名")), format!("{all:?}"));
}
