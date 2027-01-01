//! 設備停止まわり4表（停止内容・分類・内訳・挿入条件）の書き手と、画面が読む答え（§9.389・§9.750）。
//!
//! 利用者の指示「刃組待ちだったら、ゴムリングとフィンガーと刃出しの3種類があります。そのような種類の違いも後でわかるようにしたいが、
//! 同じ刃組というグループには入れておきたい」。画面と同じ口で固定すること:
//!  1. 分類: 登録・改名・削除。使用中は 409 `stop_category_in_use`、`force` で消せる・種の並び
//!  2. 停止内容: 登録・更新・削除（論理）・入れ直すと元の行が戻る・分類を自動で足す・複製（内訳の木と挿入条件も）
//!  3. 内訳: 3階層・同名は同じ行へ・親の無いIDや空名は断る・2段まで・別の停止の内訳は親にできない・改名の衝突
//!  4. 既定の印は兄弟のうち1つ・送らない鍵は触らない・消すと子も消える・既定は「1件ならそれ → 印 → 無し」
//!  5. 挿入条件: 丸ごと保存→読み出し・未登録へ戻せる
//!
//! 既定の分のたどり方（サブ → 親 → 無し）は画面の `stopDefaultMinutesInfo()`（`test_stopflow`）、予定へ入れる写しは `plan_spec.rs` の
//! 単体の試験が見る。

use crate::app::App;
use crate::kit::{Net, Temp};
use serde_json::{json, Value};

const REASON: &str = "/api/schedule/stop-reason-master";
const SUB: &str = "/api/schedule/stop-sub-master";
const CAT: &str = "/api/schedule/stop-category-master";
const RULE: &str = "/api/schedule/stop-rule";
const EQ: &str = "停止設備";
const BLADE: &str = "刃組待ち";

type Reply = (i64, Value);

/// 400 で、理由にその言葉がある。
fn denied(r: &Reply, word: &str) -> bool {
    r.0 == 400 && r.1["error"].as_str().is_some_and(|e| e.contains(word))
}

struct Desk(App);

impl Desk {
    fn list(&mut self, path: &str) -> Vec<Value> {
        self.0.get(path)["items"].as_array().cloned().unwrap_or_default()
    }
    fn reason(&mut self, id: &Value) -> Value {
        self.list(REASON).into_iter().find(|x| x["id"] == *id).unwrap_or(Value::Null)
    }
    fn subs(&mut self, reason: &Value) -> Vec<Value> {
        self.list(&format!("{SUB}?stopReasonId={reason}"))
    }
    /// 内訳を足す。
    fn sub(&mut self, reason: &Value, name: &str, more: Value) -> Reply {
        let mut body = json!({"stopReasonId": reason, "name": name});
        body.as_object_mut().expect("本文").extend(more.as_object().cloned().unwrap_or_default());
        self.0.post(SUB, body)
    }
    fn update_sub(&mut self, id: &Value, reason: &Value, name: &str, more: Value) -> Reply {
        let mut body = json!({"id": id, "stopReasonId": reason, "name": name});
        body.as_object_mut().expect("本文").extend(more.as_object().cloned().unwrap_or_default());
        self.0.post(&format!("{SUB}/update"), body)
    }
}

/// 標準所要分は数だけ（§9.898）。字のまま入ると、その停止を含む設備の予定が1件も開けなくなる。
fn minutes(t: &mut Net, d: &mut Desk, blade: &Value) {
    let update = format!("{REASON}/update");
    let send = |d: &mut Desk, m: Value| d.0.post(&update, json!({"id": blade, "equipment": EQ, "name": BLADE, "standardMinutes": m}));
    send(d, json!(75));
    for m in ["25分", "-5", "NaN"] {
        let r = send(d, json!(m));
        let now = d.reason(blade)["standardMinutes"].clone();
        t.rec(&format!("標準所要分「{m}」は断り、前の値のまま"), denied(&r, "標準所要分") && now == 75.0, format!("{now} {}", r.1));
    }
    let (r, now) = (send(d, json!("60")), d.reason(blade)["standardMinutes"].clone());
    t.rec("数の字は数として入る", r.0 == 200 && now == 60.0, now.to_string());
    let (r, now) = (send(d, json!("")), d.reason(blade)["standardMinutes"].clone());
    t.rec("空欄は「決めていない」（空の字を残さない）", r.0 == 200 && now.is_null(), now.to_string());
    let r = d.sub(blade, "分の字", json!({"standardMinutes": "10分"}));
    t.rec("内訳の分も断る", denied(&r, "標準所要分"), r.1.to_string());

    // 前の版が字のまま入れた行が残っていても、予定は開く
    d.0.mode("schedule");
    let add = d.0.post("/api/schedule/plan/add", json!({"equipment": EQ, "kind": "設備停止", "stopReasonId": blade, "title": BLADE, "userId": "t"}));
    d.0.master().execute("UPDATE [設備停止マスタ] SET [標準所要分]='25分' WHERE [停止理由ID]=?", [blade.as_i64()]).expect("字のままの行");
    let got = d.0.call("GET", &crate::app::url("/api/schedule/plan", &[("equipment", EQ)]), Value::Null);
    let has = got.1["entries"].as_array().is_some_and(|a| a.iter().any(|e| e["title"] == BLADE));
    let why = format!("{} {} {}", add.1, got.0, got.1["error"]);
    t.rec("字のままの停止が1行あっても、設備の予定は開く（前は500）", add.0 == 200 && got.0 == 200 && has, why);
    d.0.mode("edit");
    send(d, json!(75));
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("stopmaster");
    let share = dir.at("share.sqlite3").to_string_lossy().to_string();
    let conf = [("schedule_share_path", share.as_str()), ("schedule_owner_enabled", "off"), ("schedule_lock_verify_delay_ms", "0")];
    let mut d = Desk(App::new(dir.at("a"), &conf));
    d.0.mode("edit");
    let names: Vec<Value> = d.list(CAT).iter().map(|x| x["name"].clone()).collect();
    t.rec("分類の種は 保全・段取り・待ち・突発 が先", names.starts_with(&["保全", "段取り", "待ち", "突発"].map(Value::from)), format!("{names:?}"));
    t.rec("内訳は、書くまで1件も無い", d.list(SUB).is_empty(), "");
    let blade = reasons(t, &mut d);
    minutes(t, &mut d, &blade);
    let subs = tree(t, &mut d, &blade);
    defaults(t, &mut d, &blade, &subs);
    rules(t, &mut d, &blade);
}

/// 1・2。返すのは「刃組待ち」のID。
fn reasons(t: &mut Net, d: &mut Desk) -> Value {
    let r = d.0.post(CAT, json!({"name": "分類", "colorKey": ""}));
    let cat = r.1["id"].clone();
    t.rec("分類を登録できる", r.0 == 200 && r.1["created"] == true && cat.is_i64(), r.1.to_string());
    let r = d.0.post(&format!("{CAT}/update"), json!({"id": cat, "name": "分類改"}));
    let ok = r.0 == 200 && d.list(CAT).iter().any(|x| x["id"] == cat && x["name"] == "分類改");
    t.rec("分類を改名できる", ok, r.1.to_string());
    for (what, path, body, word) in [
        ("更新はIDが要る", "/update", json!({"name": "x"}), "ID"),
        ("名前が空なら断る", "", json!({"name": "  "}), "分類名"),
        ("在る名前へは変えられない", "/update", json!({"id": cat, "name": "待ち"}), "既に登録"),
        ("無いIDの更新は断る", "/update", json!({"id": 99999999, "name": "どこにも無い"}), "見つかりません"),
    ] {
        let r = d.0.post(&format!("{CAT}{path}"), body);
        t.rec(&format!("分類: {what}"), denied(&r, word), r.1.to_string());
    }

    let r = d.0.post(REASON, json!({"equipment": EQ, "name": BLADE, "category": "分類改", "standardMinutes": 60}));
    let blade = r.1["id"].clone();
    t.rec("停止内容を登録できる", r.0 == 200 && r.1["created"] == true && blade.is_i64(), r.1.to_string());
    let r = d.0.post(&format!("{CAT}/delete"), json!({"id": cat}));
    let ok = r.0 == 409 && r.1["code"] == "stop_category_in_use" && r.1["references"]["stopReasonRows"] == 1;
    t.rec("使用中の分類は 409 で件数を言う", ok, r.1.to_string());
    let r = d.0.post(REASON, json!({"equipment": EQ, "name": BLADE, "category": "分類改", "standardMinutes": 60}));
    t.rec("同じ(設備,名称)の登録は同じ行（増えない）", r.0 == 200 && r.1["created"] == false && r.1["id"] == blade, r.1.to_string());
    let update = format!("{REASON}/update");
    d.0.post(&update, json!({"id": blade, "equipment": EQ, "name": BLADE, "standardMinutes": 75, "linkKey": "bladeset"}));
    let row = d.reason(&blade);
    t.rec("更新で分と連携機能が変わる", row["standardMinutes"] == 75.0 && row["linkKey"] == "bladeset", row.to_string());
    d.0.post(&update, json!({"id": blade, "equipment": EQ, "name": BLADE}));
    let row = d.reason(&blade);
    t.rec("連携機能を送らない更新では消えない", row["linkKey"] == "bladeset", row["linkKey"].to_string());
    let r = [d.0.post(&update, json!({"name": "x"})), d.0.post(REASON, json!({"equipment": "", "name": "空設備"}))];
    t.rec("停止内容: 更新はIDが要る・対象設備が空なら断る", denied(&r[0], "ID") && denied(&r[1], "対象設備"), format!("{r:?}"));

    let id = d.0.post(REASON, json!({"equipment": EQ, "name": "消す停止", "category": "書いて作る分類"})).1["id"].clone();
    t.rec("停止内容に書いた新しい分類は、分類の表へも足される", d.list(CAT).iter().any(|x| x["name"] == "書いて作る分類"), "");
    let r = d.0.post(&format!("{REASON}/delete"), json!({"id": id}));
    let gone = r.0 == 200 && d.reason(&id).is_null();
    let back = d.0.post(REASON, json!({"equipment": EQ, "name": "消す停止"}));
    t.rec("停止内容を消すと一覧から外れ、入れ直すと元の行が戻る", gone && back.1["id"] == id && !d.reason(&id).is_null(), back.1.to_string());
    let made = d.list(CAT).into_iter().find(|x| x["name"] == "書いて作る分類").unwrap_or(Value::Null);
    let r = d.0.post(&format!("{CAT}/delete"), json!({"id": made["id"], "force": true}));
    t.rec("force なら使用中の分類も消せる", r.0 == 200 && d.list(CAT).iter().all(|x| x["id"] != made["id"]), r.1.to_string());
    blade
}

/// 3。返すのは内訳のID（ゴムリング・フィンガー・刃出し）。
fn tree(t: &mut Net, d: &mut Desk, blade: &Value) -> [Value; 3] {
    let made = [d.sub(blade, "ゴムリング", json!({})), d.sub(blade, "フィンガー", json!({})), d.sub(blade, "刃出し", json!({"standardMinutes": 90}))];
    let ids = made.clone().map(|r| r.1["id"].clone());
    let [ring, finger, _] = &ids;
    let names: Vec<Value> = d.subs(blade).iter().map(|x| x["name"].clone()).collect();
    let ok = made.iter().all(|r| r.0 == 200 && r.1["created"] == true) && names == ["ゴムリング", "フィンガー", "刃出し"].map(Value::from);
    t.rec("内訳を3件登録でき、登録順に並ぶ", ok, format!("{names:?}"));
    let r = d.sub(blade, "ゴムリング", json!({}));
    t.rec("同じ親・同じ名前は同じ行", r.1["id"] == *ring && r.1["created"] == false, r.1.to_string());
    let r = [d.sub(&json!(99999999), "x", json!({})), d.sub(blade, "   ", json!({})), d.0.post(SUB, json!({"name": "x"}))];
    let ok = denied(&r[0], "設備停止が見つかりません") && denied(&r[1], "サブカテゴリ名") && denied(&r[2], "どの設備停止");
    t.rec("内訳: 親の無いID・空の名前・親を選ばずには作れない", ok, format!("{r:?}"));
    let r = d.update_sub(ring, blade, "フィンガー", json!({}));
    t.rec("改名で同じ親の同名とはぶつかる", denied(&r, "既に登録"), r.1.to_string());

    let kids = [d.sub(blade, "交換", json!({"parentSubId": ring})), d.sub(blade, "交換", json!({"parentSubId": finger}))];
    let ok = kids.iter().all(|r| r.0 == 200) && kids[0].1["id"] != kids[1].1["id"];
    t.rec("親が違えば同じ名前の2段目が両立する", ok, "");
    let r = d.sub(blade, "さらに下", json!({"parentSubId": kids[0].1["id"]}));
    t.rec("段は2つまで", denied(&r, "2段"), r.1.to_string());
    let other = d.0.post(REASON, json!({"equipment": EQ, "name": "段取り待ち", "category": "分類改"})).1["id"].clone();
    let r = d.sub(&other, "よそ", json!({"parentSubId": ring}));
    t.rec("別の停止内容の内訳は親にできない", denied(&r, "別の設備停止"), r.1.to_string());
    let one = d.sub(&other, "刃出し", json!({}));
    t.rec("停止内容が違えば同じ名前の内訳が両立する", one.0 == 200 && one.1["id"] != ids[2], one.1.to_string());

    let all = d.subs(blade);
    let at = |id: &Value| all.iter().position(|x| x["id"] == *id);
    t.rec("並びは「親 → その子」（画面が木を組み直さずに描ける）", at(&kids[0].1["id"]) == at(ring).map(|i| i + 1), format!("{all:?}"));
    let depth = |id: &Value| all.iter().find(|x| x["id"] == *id).map(|x| x["depth"].clone());
    let ok = depth(ring) == Some(json!(1)) && depth(&kids[0].1["id"]) == Some(json!(2)) && all.iter().all(|x| x["stopReasonName"] == BLADE);
    t.rec("一覧が段（1・2）と、親の停止内容の名前を添える", ok, "");
    t.rec("停止内容の一覧が数える内訳は1段目だけ", d.reason(blade)["subCount"] == 3, d.reason(blade)["subCount"].to_string());
    let answer = d.0.get(SUB)["defaults"].clone();
    let ok = answer[format!("{other}:0")] == one.1["id"] && answer.get(format!("{blade}:0")).is_none_or(Value::is_null);
    t.rec("既定: 内訳が1件ならそれ・2件以上で印が無ければ無し（推測で選ばない）", ok, answer.to_string());
    ids
}

/// 4
fn defaults(t: &mut Net, d: &mut Desk, blade: &Value, [ring, finger, out]: &[Value; 3]) {
    let flags = |d: &mut Desk| -> Vec<Value> { d.subs(blade).iter().filter(|x| x["isDefault"] == true).map(|x| x["id"].clone()).collect() };
    d.update_sub(out, blade, "刃出し", json!({"standardMinutes": 90, "isDefault": true}));
    d.update_sub(ring, blade, "ゴムリング", json!({"isDefault": true}));
    let answer = d.0.get(SUB)["defaults"][format!("{blade}:0")].clone();
    t.rec("印は兄弟のうち1つだけ（立てると他は降りる）・既定の答えもそれ", flags(d) == [ring.clone()] && answer == *ring, format!("{:?}", flags(d)));
    let deep = d.sub(blade, "増し締め", json!({"parentSubId": ring, "isDefault": true})).1["id"].clone();
    let answer = d.0.get(SUB)["defaults"].clone();
    let ok = answer[format!("{blade}:{ring}")] == deep && answer[format!("{blade}:0")] == *ring;
    t.rec("2段目の既定は親ごとに持てる（1段目の印は降りない）", ok, answer.to_string());
    d.0.post(&format!("{SUB}/delete"), json!({"id": deep}));
    d.update_sub(ring, blade, "ゴムリング2", json!({}));
    t.rec("名前を直しても既定は落ちない（送らない鍵は触らない）", flags(d) == [ring.clone()], "");
    d.update_sub(ring, blade, "ゴムリング", json!({"isDefault": false}));
    t.rec("印は外せる", flags(d).is_empty(), "");
    let min = |d: &mut Desk| d.subs(blade).iter().find(|x| x["id"] == *out).map(|x| x["standardMinutes"].clone());
    let was = min(d);
    d.update_sub(out, blade, "刃出し", json!({}));
    t.rec("内訳の標準所要分は渡した値をそのまま書く（省くと空・親の分に戻る）", was == Some(json!(90.0)) && min(d) == Some(Value::Null), format!("{was:?}"));
    d.update_sub(out, blade, "刃出し", json!({"standardMinutes": 90}));
    let kid = d.subs(blade).iter().find(|x| x["parentSubId"] == *finger).map(|x| x["id"].clone());
    let r = d.0.post(&format!("{SUB}/delete"), json!({"id": finger}));
    let left = d.subs(blade);
    let ok = r.0 == 200 && kid.is_some() && left.iter().all(|x| x["id"] != *finger && Some(&x["id"]) != kid.as_ref());
    t.rec("親を消すと子も消える", ok, r.1.to_string());
    let r = d.sub(blade, "フィンガー", json!({}));
    t.rec("同じ名前を入れ直すと元の行が戻る", r.1["id"] == *finger && d.subs(blade).iter().any(|x| x["id"] == *finger), r.1.to_string());
    let r = d.0.post(&format!("{SUB}/delete"), json!({"id": 99999999}));
    t.rec("無い内訳の削除は断る", denied(&r, "見つかりません"), r.1.to_string());
}

/// 5 と、停止内容の複製
fn rules(t: &mut Net, d: &mut Desk, blade: &Value) {
    let rows = json!([
        {"conditions": [{"field": "next.製造板厚", "op": "gt", "value": "1"}], "count": 2, "minutes": [10, 20], "action": "auto", "note": " メモ "},
        {"conditions": [], "count": 0, "minutes": [], "action": "warn"},
    ]);
    let r = d.0.post(RULE, json!({"stopId": blade, "rows": rows, "cols": ["next.製造板厚"]}));
    let got = d.reason(blade)["insertRule"].clone();
    t.rec("条件を保存できる（登録済みの印・行の数）", r.0 == 200 && got["stored"] == true && r.1["rows"] == 2 && got["cols"] == json!(["next.製造板厚"]), r.1.to_string());
    let look: Vec<Value> = got["rows"].as_array().into_iter().flatten().map(|x| json!([x["count"], x["minutes"], x["action"], x["note"]])).collect();
    let ok = json!(look) == json!([[2, [10, 20], "auto", "メモ"], [0, [], "warn", ""]]);
    t.rec("読み出しは整えた形（前後の空白を取る・件数と分はそのまま）", ok, json!(look).to_string());

    // 表示順が親より前の子と、親だけ消えた子（前の版の置き土産）も居る木を写す
    let c = d.0.master();
    let put = "UPDATE [設備停止サブカテゴリマスタ] SET [表示順]=1 WHERE [親サブカテゴリID]<>0";
    let lost = "INSERT INTO [設備停止サブカテゴリマスタ] ([停止理由ID],[親サブカテゴリID],[名称],[表示順],[有効]) VALUES (?,77777,'迷子',1,-1)";
    c.execute(put, []).and_then(|_| c.execute(lost, [blade.as_i64()])).expect("木を崩す");
    let out = d.subs(blade).into_iter().find(|x| x["name"] == "刃出し").map_or(Value::Null, |x| x["id"].clone());
    d.update_sub(&out, blade, "刃出し", json!({"standardMinutes": 90, "isDefault": true}));
    let r = d.0.post(&format!("{REASON}/duplicate"), json!({"id": blade}));
    let dup = r.1["id"].clone();
    let copy = d.reason(&dup);
    let named = copy["name"].as_str().is_some_and(|n| n.starts_with(BLADE) && n != BLADE);
    t.rec("複製は名前に（写し）を付ける", r.0 == 200 && dup != *blade && named, copy["name"].to_string());
    let shape = |v: Vec<Value>| v.iter().map(|x| json!([x["name"], x["depth"], x["standardMinutes"], x["isDefault"]])).collect::<Vec<_>>();
    let (mut from, to) = (shape(d.subs(blade)), shape(d.subs(&dup)));
    let whole = from.len();
    from.retain(|x| x[0] != "迷子");
    t.rec("複製は内訳の木も、分と既定の印ごと写す（親の無い子は置いていく）", from.len() >= 4 && whole == from.len() + 1 && from == to, json!(to).to_string());
    t.rec("複製は挿入条件も写す", copy["insertRule"]["stored"] == true && copy["insertRule"]["rows"] == got["rows"], "");
    let r = d.0.post(&format!("{REASON}/duplicate"), json!({}));
    t.rec("複製元のIDが無ければ断る", denied(&r, "複製元"), r.1.to_string());
    let r = [d.0.post(RULE, json!({"stopId": blade, "reset": true})), d.0.post(RULE, json!({}))];
    let ok = r[0].0 == 200 && d.reason(blade)["insertRule"]["stored"] == false && r[1].0 == 400;
    t.rec("条件は未登録へ戻せる・停止理由IDが無ければ断る", ok, format!("{r:?}"));
}
