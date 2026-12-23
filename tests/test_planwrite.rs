//! 予定を書く口（`POST /api/schedule/plan/*` の7本）と運用モードの切り替え（§9.792）。画面が使う口だけで確かめる。固定すること:
//!
//!  1. 追加・更新・削除・並べ替えが、書いた直後の読みに出る。答えに書いたあとの改訂番号が付く
//!  2. 同じ操作（`opId`）は2回入れない。同時に書いても、全部通って並びが重ならない
//!  3. 断ったら1行も書かず、改訂番号も進めない。まとめ書込は1件の失敗をその1件に留める（途中まで書いた分も残さない）
//!  4. 並びの食い違いは 409（いまの並びつき）・ほかの PC の錠は 423（誰が・何秒後）
//!  5. 編集モードの端末が触れるのは、持っている設備の並べ替えと実際の時刻だけ
//!  6. 厳密モード: 開始できるのは一番上だけ・上の設備停止に時刻が入る・2回目は書き直さない。運用モードは語彙の外を断る
//!  7. 行の「開始」「終了」で、次の設備停止も始まる

use crate::app::App;
use crate::kit::Net;
use crate::share::{plan, rows, Share, PLAN, SYNC};
use rusqlite::types::Value as Sql;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const EQ: &str = "予定書込設備";
const EQ2: &str = "予定書込の別設備";
const RUN_MODE: &str = "/api/schedule/run-mode";
const DAY: &str = "2026-12-01T";

type Said = (i64, Value);

/// 1台と、下ごしらえした予定。
struct Bench {
    a: App,
    stop: Value,
    l1: Value,
    l2: Value,
    s1: Value,
}

impl Bench {
    /// 予定を書く口（`door`）へ、設備 [`EQ`] として頼む。
    fn on(&mut self, door: &str, body: Value) -> Said {
        self.at(door, EQ, body)
    }

    fn at(&mut self, door: &str, equipment: &str, mut body: Value) -> Said {
        body["equipment"] = json!(equipment);
        self.raw(door, body)
    }

    fn raw(&mut self, door: &str, body: Value) -> Said {
        self.a.post(&format!("{PLAN}/{door}"), body)
    }

    fn row(&mut self, id: &Value) -> Value {
        rows(&mut self.a, EQ).into_iter().find(|e| e["id"] == *id).unwrap_or(Value::Null)
    }

    /// 親の行の並び。
    fn order(&mut self) -> Vec<Value> {
        rows(&mut self.a, EQ).iter().filter(|e| e["parentId"].is_null()).map(|e| e["id"].clone()).collect()
    }

    fn lot(&mut self, name: &str, more: Value) -> Said {
        let mut b = json!({"kind": "作業", "lotNo": name, "castingNo": format!("C{name}"), "estimateMinutes": 30,
                           "detail": {"lotNo": name, "castingNo": format!("C{name}"), "mfgMaterial": "A5052"}});
        more.as_object().into_iter().flatten().for_each(|(k, v)| b[k] = v.clone());
        self.on("add", b)
    }

    fn revision(&mut self) -> i64 {
        self.a.get(SYNC)["revision"].as_i64().unwrap_or(-1)
    }

    /// 実際の開始・終了が入っているか。
    fn timed(&mut self, id: &Value) -> [bool; 2] {
        let e = self.row(id);
        ["startAt", "endAt"].map(|k| e["actual"][k].as_str().is_some_and(|x| !x.is_empty()))
    }

    /// 予定を組める端末でなくす（組める端末は時刻も入れられるので、「編集だけの端末」にして見る）。
    fn no_schedule(&mut self) {
        self.a.row(&[("スケジュール可否", Sql::Integer(0))]);
    }
}

fn err(j: &Value) -> &str {
    j["error"].as_str().unwrap_or("")
}

fn refused(r: &Said, code: i64, word: &str) -> bool {
    r.0 == code && !err(&r.1).is_empty() && err(&r.1).contains(word)
}

pub fn run(t: &mut Net) {
    let share = Share::new("planwrite");
    let mut a = share.pc("PC-A", &[("schedule_owner_enabled", "off"), ("schedule_watch_pause_sec", "0")]);
    a.mode("edit");
    for eq in [EQ, EQ2] {
        a.post("/api/equipment-master", json!({"name": eq}));
    }
    let reason = json!({"equipment": EQ, "category": "段取り", "name": "刃組待ち", "standardMinutes": 20});
    let (code, stop) = a.post("/api/schedule/stop-reason-master", reason);
    t.rec("下ごしらえ: 設備と停止内容を登録できる", code == 200 && stop["id"].is_number(), stop.to_string());
    a.mode("schedule");
    let mut b = Bench { a, stop: stop["id"].clone(), l1: Value::Null, l2: Value::Null, s1: Value::Null };
    writing(t, &mut b);
    twice(t, &mut b);
    refusing(t, &mut b);
    clashing(t, &share, &mut b);
    editing(t, &mut b);
    let s2 = strict(t, &mut b);
    progress(t, &mut b, &s2);

    b.a.mode("view");
    let doors = ["add", "update", "delete", "reorder", "batch", "start", "progress"];
    let id = b.l1.clone();
    let open: Vec<_> = doors.into_iter().filter(|x| b.on(x, json!({"id": id})).0 != 403).map(String::from).collect();
    t.none("閲覧モードでは何も書けない", &open, 7);

    let mut alone = App::new(share.at("alone"), &[("pc_name", "PC-A")]);
    alone.mode("schedule");
    let r = alone.post(&format!("{PLAN}/add"), json!({"equipment": EQ, "kind": "コメント", "title": "x"}));
    t.rec("共有が未設定なら 400（設定の名前を言う）", refused(&r, 400, "schedule_share_path"), format!("{r:?}"));
}

/// 1: 追加・更新・並べ替え・削除。
fn writing(t: &mut Net, b: &mut Bench) {
    let (code, j) = b.lot("L1", json!({"opId": "op-1", "children": [{"lotNo": "L1-1"}, {"lotNo": ""}, {"lotNo": "L1-2"}], "user_id": "u1"}));
    b.l1 = j["id"].clone();
    let l1 = b.l1.clone();
    let ok = code == 200 && b.row(&l1)["lotNo"] == "L1" && j["revision"] == 1 && b.revision() == 1;
    t.rec("追加が、書いた直後の読みに出る（答えに改訂番号）", ok, format!("{code} {j}"));
    let kids: Vec<Value> = rows(&mut b.a, EQ).iter().filter(|e| e["parentId"] == l1).map(|e| e["lotNo"].clone()).collect();
    t.rec("子ロットはロット番号のある物だけ、親にぶら下がる", kids == ["L1-1", "L1-2"], format!("{kids:?}"));
    let stop = json!({"kind": "設備停止", "stopReasonId": b.stop, "estimateMinutes": ""});
    let (code, j) = b.on("add", stop);
    b.s1 = j["id"].clone();
    let s1 = b.s1.clone();
    let e = b.row(&s1);
    t.rec("設備停止は名称の写しを持つ（見積の空欄は標準の分）", code == 200 && e["title"] == "刃組待ち" && e["estimate"]["minutes"].as_f64() == Some(20.0), e.to_string());
    b.l2 = b.lot("L2", json!({})).1["id"].clone();
    let (l2, l3) = (b.l2.clone(), b.lot("L3", json!({})).1["id"].clone());
    let (code, j) = b.raw("update", json!({"id": l3, "estimateMinutes": 45, "remark": "急ぎ", "detail": {"出荷日": "2026-12-25"}}));
    let e = b.row(&l3);
    let ok = code == 200 && e["estimateMinutes"].as_f64() == Some(45.0) && e["remark"] == "急ぎ" && e["detail"]["出荷日"] == "2026-12-25" && e["detail"]["lotNo"] == "L3";
    t.rec("更新: 見積・備考と、明細へ重ねた値", ok, format!("{j} {e}"));
    let want = vec![l3.clone(), l1.clone(), s1.clone(), l2.clone()];
    let (code, j) = b.on("reorder", json!({"orderedIds": want, "baseOrderedIds": [l1, s1, l2, l3]}));
    let got = b.order();
    t.rec("並べ替えが出る", code == 200 && j["reordered"] == 4 && got == want, format!("{j} {got:?}"));
    let (code, j) = b.raw("delete", json!({"id": l3}));
    t.rec("外せる", code == 200 && b.row(&l3).is_null() && !b.row(&l2).is_null(), j.to_string());
    let (_, j) = b.on("add", json!({"kind": "枠", "detail": {"date": "2099-01-05", "shift": "1直"}, "position": "end"}));
    let f = j["id"].clone();
    let (code, j) = b.raw("update", json!({"id": f, "frame": {"date": "2099-01-06"}}));
    t.rec("枠の行き先を直せる", code == 200 && b.row(&f)["detail"]["frameDate"] == "2099-01-06", j.to_string());
    b.raw("delete", json!({"id": f}));
}

/// 2: 送り直しと、同時の書込。
fn twice(t: &mut Net, b: &mut Bench) {
    let (code, j) = b.on("add", json!({"kind": "作業", "lotNo": "L1", "opId": "op-1"}));
    let n = rows(&mut b.a, EQ).iter().filter(|e| e["lotNo"] == "L1").count();
    t.rec("同じ操作を送り直しても増えず、同じ予定を答える", code == 200 && j["id"] == b.l1 && n == 1, format!("{code} {j} {n}"));
    let one = |i: i32| json!({"path": format!("{PLAN}/add"), "body": {"equipment": EQ2, "kind": "コメント", "title": format!("同時{i}")}});
    let got = b.a.post("/__core/together", json!((0..8).map(one).collect::<Vec<_>>())).1;
    let all = got.as_array().is_some_and(|x| x.len() == 8 && x.iter().all(|r| r[0] == 200));
    let order: BTreeSet<String> = rows(&mut b.a, EQ2).iter().map(|e| e["order"].to_string()).collect();
    t.rec("同時に書いても、全部通って並びが重ならない", all && order.len() == 8, format!("{got} {order:?}"));
}

/// 3: 断りと、まとめ書込。
fn refusing(t: &mut Net, b: &mut Bench) {
    let (rev, n) = (b.revision(), rows(&mut b.a, EQ).len());
    let (l1, l2, s1) = (b.l1.clone(), b.l2.clone(), b.s1.clone());
    let many = vec![json!({"op": "delete", "id": 1}); 201];
    let bad = [
        ("設備なし", "add", json!({"kind": "作業"})),
        ("種別ちがい", "add", json!({"equipment": EQ, "kind": "何か"})),
        ("停止理由なし", "add", json!({"equipment": EQ, "kind": "設備停止"})),
        ("無い予定の更新", "update", json!({"id": 99999, "remark": "x"})),
        ("中身の無い更新", "update", json!({"id": l1})),
        ("予定でない番号", "delete", json!({"id": "unplanned:1"})),
        ("無い内訳", "update", json!({"id": s1, "stopSubId": 777})),
        ("作業に内訳", "update", json!({"id": l1, "stopSubId": ""})),
        ("空のまとめ", "batch", json!({"ops": []})),
        ("多すぎるまとめ", "batch", json!({"ops": many})),
        ("読めない時刻", "update", json!({"id": l1, "actualStart": "きのう"})),
        ("数でない見積", "add", json!({"equipment": EQ, "kind": "作業", "estimateMinutes": "30分"})),
        ("数でない見積へ更新", "update", json!({"id": l1, "estimateMinutes": "x"})),
    ];
    let odd: Vec<_> = bad.into_iter().map(|(name, door, x)| (name, b.raw(door, x))).filter(|(_, r)| !refused(r, 400, "")).map(|x| format!("{x:?}")).collect();
    t.none("断りは全部 400 と理由", &odd, 13);
    let now = (b.revision(), rows(&mut b.a, EQ).len());
    t.rec("断ったら1行も書かず、改訂番号も進めない", now == (rev, n), format!("{:?} → {now:?}", (rev, n)));
    let ops = json!([{"op": "update", "id": l2, "remark": "一"}, {"op": "update", "id": l1, "remark": "残らない", "stopSubId": ""}, {"op": "なに"},
                     {"op": "add", "equipment": EQ, "kind": "コメント", "title": "申し送り"}]);
    let (code, j) = b.raw("batch", json!({"ops": ops}));
    let each: Vec<bool> = j["results"].as_array().into_iter().flatten().map(|r| r["ok"] == true).collect();
    let memo = j["results"][3]["id"].clone();
    let ok = code == 200 && each == [true, false, false, true] && b.row(&l2)["remark"] == "一" && b.row(&memo)["title"] == "申し送り" && b.revision() == rev + 1;
    t.rec("まとめ書込は、1件の失敗をその1件に留める（送った順の答え）", ok, format!("{code} {j}"));
    let left = b.row(&l1)["remark"].clone();
    t.rec("失敗した1件が途中まで書いた分も残さない", left.as_str().unwrap_or("").is_empty(), left.to_string());
    b.raw("delete", json!({"id": memo}));
}

/// 4: ほかの端末との食い違い。
fn clashing(t: &mut Net, share: &Share, b: &mut Bench) {
    let now = b.order();
    let (mut back, mut old) = (now.clone(), now.clone());
    back.reverse();
    old.swap(0, 1);
    let r = b.on("reorder", json!({"orderedIds": back, "baseOrderedIds": old}));
    let ok = refused(&r, 409, "ほかの端末が先に") && r.1["code"] == "reorderStale" && r.1["currentIds"] == json!(now);
    t.rec("ほかの端末が先に並べ替えていたら 409（いまの並びつき）", ok, format!("{r:?}"));
    let lock = share.file("schedule.lock.json");
    let held = json!({"token": "t", "holder_login": "別の人", "holder_pc": "PC-Z", "acquired_at": "2026-01-01T00:00:00", "expires_at": "2099-01-01T00:00:00"});
    std::fs::write(&lock, held.to_string()).expect("錠");
    let (code, j) = b.on("add", json!({"kind": "コメント", "title": "錠"}));
    let who = j["lockedBy"] == json!({"loginId": "別の人", "pcName": "PC-Z"});
    let ok = code == 423 && who && j["retryAfterSec"].as_f64() > Some(0.0) && lock.exists();
    t.rec("ほかの PC が書いている最中は 423（誰が・何秒後にもう一度）", ok, format!("{code} {j}"));
    std::fs::remove_file(&lock).expect("錠");
}

/// 5: 編集モードの端末。
fn editing(t: &mut Net, b: &mut Bench) {
    b.a.mode("edit");
    b.no_schedule();
    let (ids, l1) = (b.order(), b.l1.clone());
    let r = b.on("reorder", json!({"orderedIds": ids}));
    t.rec("編集モード: 現場段取りの無い端末は並べ替えられない", refused(&r, 403, "現場段取り"), format!("{r:?}"));
    let got = [b.on("add", json!({"kind": "コメント"})).0, b.raw("delete", json!({"id": l1})).0, b.raw("batch", json!({"ops": [{"op": "delete", "id": l1}]})).0];
    t.rec("編集モード: 追加・削除・まとめ書込は断る", got == [403; 3], format!("{got:?}"));
    let r = b.raw("update", json!({"id": l1, "actualStart": format!("{DAY}08:00")}));
    t.rec("編集モード: 権限の無い端末は実際の時刻も入れられない（理由つき）", refused(&r, 403, "現場段取り"), format!("{r:?}"));
    let (login, name) = b.a.me();
    let give = json!({"loginId": login, "pcName": name, "canEdit": "編集可", "canSchedule": "不可", "canFieldReorder": "可", "fieldReorderEquipment": EQ});
    b.a.post("/api/access-permission-master", give);
    let mut back = ids.clone();
    back.reverse();
    let (code, j) = b.on("reorder", json!({"orderedIds": back}));
    t.rec("編集モード: 現場段取りを持つ設備は並べ替えられる", code == 200 && b.order() == back, format!("{code} {j}"));
    b.on("reorder", json!({"orderedIds": ids}));
    let r = b.at("reorder", EQ2, json!({"orderedIds": [1]}));
    t.rec("編集モード: 持っていない設備は断る", refused(&r, 403, "この設備の現場段取り"), format!("{r:?}"));
    let r = b.raw("update", json!({"id": l1, "remark": "x", "actualStart": format!("{DAY}08:00")}));
    t.rec("編集モード: 時刻と一緒でも、予定そのものは直せない", refused(&r, 403, "実際の時刻だけ"), format!("{r:?}"));
}

/// 6: 運用モードと、厳密モードの開始 → 足した設備停止。
fn strict(t: &mut Net, b: &mut Bench) -> Value {
    let (l1, l2) = (b.l1.clone(), b.l2.clone());
    let r = b.a.post(RUN_MODE, json!({"equipment": EQ2, "mode": "strict"}));
    t.rec("運用モード: 並べ替えられない設備は切り替えられない（理由つき）", refused(&r, 403, "運用モードを切り替えられません"), format!("{r:?}"));
    b.a.mode("schedule");
    let asks = [json!({"mode": "strict"}), json!({"equipment": EQ, "mode": "厳しい"}), json!({"equipment": "無い設備", "mode": "strict"})];
    let said = asks.map(|x| b.a.post(RUN_MODE, x));
    t.rec("運用モード: 設備なし・語彙の外・知らない設備は 400", said.iter().all(|r| r.0 == 400), format!("{said:?}"));
    let stop = json!({"kind": "設備停止", "stopReasonId": b.stop, "position": format!("before:{l2}")});
    let s2 = b.on("add", stop).1["id"].clone();
    b.a.mode("edit");
    let named = |no: &str, cast: &str| json!({"lotNo": no, "castingNo": cast, "mfgMaterial": "A5052"});
    let r = b.on("start", named("L2", "CL2"));
    t.rec("通常モードの設備では、開始の口は何も書かない", r == (200, json!({"ok": true, "strict": false})), format!("{r:?}"));
    let (code, j) = b.a.post(RUN_MODE, json!({"equipment": EQ, "mode": "strict"}));
    let ok = code == 200 && j["runMode"] == "strict" && j["updated"] == 1 && plan(&mut b.a, EQ)["runMode"] == "strict";
    t.rec("運用モード: 持っている設備は編集モードからも切り替えられ、予定の応答に出る", ok, format!("{code} {j}"));
    let rev = b.revision();
    let (code, j) = b.on("start", named("L2", "CL2"));
    let ok = code == 409 && j["code"] == "notTop" && j["top"]["id"] == l1 && j["strict"] == true;
    t.rec("一番上でないロットは 409（理由の種類と一番上のロット）", ok, format!("{code} {j}"));
    let (code, j) = b.on("start", named("無いロット", "C"));
    t.rec("予定に無いロットは 409（予定へ入れてから）", code == 409 && j["code"] == "notPlanned" && b.revision() == rev, format!("{code} {j}"));
    let (code, j) = b.on("start", named(" Ｌ１ ", "CL1"));
    let flag = b.row(&l1)["startFlag"].clone();
    let ok = code == 200 && j["id"] == l1 && flag["at"] == j["startAt"] && !flag["at"].is_null() && flag["pc"] == "PC-A";
    t.rec("一番上のロットは開始でき、印が残る（全角・空白のゆれも同じロット）", ok, format!("{code} {j} {flag}"));
    let rev = b.revision();
    let (code, j) = b.on("start", json!({"id": l1}));
    t.rec("もう一度開始しても書き直さない", code == 200 && j["already"] == true && b.revision() == rev, format!("{code} {j}"));
    let (code, j) = b.on("start", json!({"id": l2}));
    t.rec("作業中のロットがあるあいだは、次を始めない（理由は「作業中」）", code == 409 && j["code"] == "busy", format!("{code} {j}"));
    s2
}

/// 7: 行の「開始」「終了」。
fn progress(t: &mut Net, b: &mut Bench, s2: &Value) {
    let (l1, l2, s1) = (b.l1.clone(), b.l2.clone(), b.s1.clone());
    let end = |id: &Value| json!({"id": id, "action": "end"});
    let (code, j) = b.on("progress", end(&l1));
    let ok = code == 200 && j["next"]["id"] == s1 && b.timed(&l1) == [true; 2] && b.row(&s1)["startFlag"].is_object();
    t.rec("終了を押すと実際の時刻が入り、次の設備停止が始まる", ok, format!("{code} {j}"));
    let r = b.on("progress", end(&l1));
    t.rec("済んだ行の終了は断る（理由つき）", refused(&r, 400, ""), format!("{r:?}"));
    let (code, j) = b.on("start", json!({"id": l2}));
    let stops: Vec<Value> = j["stops"].as_array().into_iter().flatten().map(|s| s["id"].clone()).collect();
    let ok = code == 200 && stops == std::slice::from_ref(s2) && b.timed(&s1) == [true; 2] && b.timed(s2) == [true; 2];
    t.rec("次のロットを開始すると、上の設備停止に時刻が入る（残らない）", ok, format!("{code} {j}"));
    b.no_schedule();
    let r = b.at("progress", EQ2, end(&l2));
    t.rec("持っていない設備の行は、開始も終了も押せない", refused(&r, 403, ""), format!("{r:?}"));
    b.a.mode("schedule");
    let set = |from: &str, to: &str| json!({"id": l1, "actualStart": format!("{DAY}{from}"), "actualEnd": format!("{DAY}{to}")});
    let r = b.raw("update", set("08:00", "07:00"));
    t.rec("終わりが始まりより前の時刻は断る", refused(&r, 400, ""), format!("{r:?}"));
    let (code, j) = b.raw("update", set("08:00", "09:30"));
    let now = b.row(&l1)["actual"].clone();
    let is = |k: &str, at: &str| now[k].as_str().unwrap_or("").starts_with(&format!("{DAY}{at}"));
    t.rec("実際の時刻を人が直せる", code == 200 && is("startAt", "08:00") && is("endAt", "09:30"), format!("{j} {now}"));
}
