//! ダッシュボードの口（§9.628・§9.630・§9.795・§9.797）。
//!
//! 固定すること: 元（測定データ・作業予定・データソース）の並びと役割／組み込みの顔ぶれと、★が無いときに開く物／**組み込みの全部のパネルが
//! 数を返す**（5xx は0）／保存は置き場ごとに名前1つ・★1つ・古い版で直す・消すと 409／組み込みを外す・戻す／設備グループを作る・直す・消す／
//! 当たる行が無くても総計は 0／閲覧モードは読めるだけ。
//!
//! 記録と予定を置いて数を確かめるのは `desktop/core/tests/dashboard.rs`。数え直しの回数は `test_dashperf`。

use crate::app::App;
use crate::dash_lab::{builtins, desk, query, MINE};
use crate::kit::{Net, Temp};
use serde_json::{json, Value};

const BOARDS: &str = "/api/dashboards";
const HIDDEN: &str = "/api/dashboards-hidden";
const GROUPS: &str = "/api/masters/equipgroups";
const EQ: &str = "テスト設備A";

pub fn run(t: &mut Net) {
    let dir = Temp::new("dashapi");
    let mut a = desk(&dir);
    sources(t, &mut a);
    panels(t, &mut a);
    saving(t, &mut a);
    hidden(t, &mut a);
    groups(t, &mut a);
    empty(t, &mut a);
    a.mode("view");
    let (code, j) = query(&mut a, &json!({"visual": "kpi", "source": "rec", "body": {"measures": [{"agg": "lots"}]}}));
    let (no, _) = a.post(BOARDS, board("閲覧", false));
    t.rec("閲覧モードでは、読めるが保存できない", code == 200 && j["cells"].is_array() && no == 403, format!("{code} {no}"));
}

fn list<'a>(v: &'a Value, key: &str) -> Vec<&'a str> {
    v.as_array().into_iter().flatten().filter_map(|x| x[key].as_str()).collect()
}

fn sources(t: &mut Net, a: &mut App) {
    let j = a.get("/api/dashboard/sources");
    let keys = list(&j["items"], "key");
    let ok = keys[..2] == ["rec", "plan"] && keys.contains(&"src:SIKALOTNOW") && keys.contains(&"src:SIKALOTDEF");
    t.rec("元は、測定データ → 作業予定 → データソースの順", ok, format!("{keys:?}"));
    t.rec("役割から元の鍵を引ける・自設備の印を渡す", j["roles"]["仕掛"] == "src:SIKALOTNOW" && j["mine"] == MINE, j["roles"].to_string());
    let (_, j) = a.post("/api/dashboard/fields", json!({"source": "rec"}));
    let cols = list(&j["fields"], "column");
    let lack: Vec<String> = ["作業開始", "作業終了", "作業時間（分）", "設備名", "状態", "品種", "作業日"].iter().filter(|c| !cols.contains(c)).map(|c| c.to_string()).collect();
    t.none("測定データの芯の列がそろっている", &lack, 7);
    t.rec("特別な段（設備・設備グループ・作業日・直）を選べる", list(&j["special"], "column") == ["@equip", "@egroup", "@workday", "@shift"], j["special"].to_string());
    let j = a.get(BOARDS);
    let ids = list(&j["items"], "id");
    t.rec("組み込みの5つが並び、★が無ければ「生産の状況」が開く", ids == ["b:home", "b:status", "b:standard", "b:mine", "b:analysis"] && j["standardId"] == "b:home", format!("{ids:?}"));
}

/// 組み込みの全部のパネルが数を返す。
fn panels(t: &mut Net, a: &mut App) {
    let (mut n, mut bad) = (0, vec![]);
    for (name, p) in builtins(EQ) {
        n += 1;
        let (code, j) = query(a, &p);
        let told = match j["groups"].as_array() {
            Some(g) => g.iter().all(|x| x.get("cells").is_some()),
            None => j.get("cells").is_some() || j.get("equips").is_some(),
        };
        if code != 200 || !told {
            bad.push(format!("{name}/{}: {code} {}", p["title"], j["error"]));
        }
    }
    t.rec("前提: 組み込みのパネルを読めている", n >= 30, n.to_string());
    t.none("組み込みのパネルは、どれも数を返す", &bad, 5);
}

fn board(name: &str, standard: bool) -> Value {
    let panel = json!({"id": "a", "x": 0, "y": 0, "w": 4, "h": 2, "title": "t", "visual": "kpi", "source": "rec", "body": {"measures": [{"agg": "lots"}]}});
    json!({"name": name, "scope": "me", "standard": standard, "body": {"rows": 8, "panels": [panel]}})
}

fn saving(t: &mut Net, a: &mut App) {
    let (code, one) = a.post(BOARDS, board("網1", true));
    let (again, _) = a.post(BOARDS, board("網1", true));
    t.rec("自分だけに置ける。同じ置き場に同じ名前は置けない", code == 201 && one["scope"] == "me" && again == 400, format!("{code} {again}"));
    let (_, two) = a.post(BOARDS, board("網2", true));
    let j = a.get(BOARDS);
    let mine: Vec<&Value> = j["items"].as_array().into_iter().flatten().filter(|x| x["scope"] == "me" && x["standard"] == true).collect();
    t.rec("★は置き場ごとに1つ（後から立てた物が開く）", mine.len() == 1 && mine[0]["id"] == two["id"] && j["standardId"] == two["id"], j["standardId"].to_string());

    let path = format!("{BOARDS}/{}", one["id"].as_str().map_or_else(|| one["id"].to_string(), String::from));
    let rev_of = |a: &mut App| a.get(BOARDS)["items"].as_array().into_iter().flatten().find(|x| x["id"] == one["id"]).map(|x| x["rev"].as_i64().unwrap_or(0));
    let rev = rev_of(a).expect("置いた物"); // ★を降ろしたぶんも版が上がる
    let (stale, j) = a.call("PUT", &path, json!({"name": "網1b", "base_rev": rev + 5}));
    t.rec("古い版で直すと 409（今の行を返す）", stale == 409 && j["current"].is_object(), stale.to_string());
    let (code, j) = a.call("PUT", &path, json!({"name": "網1b", "base_rev": rev}));
    t.rec("今の版なら直せる（版が上がる）", code == 200 && j["rev"].as_i64() > Some(rev), j["rev"].to_string());
    let (stale, _) = a.call("DELETE", &format!("{path}?base_rev={rev}"), Value::Null);
    let still = rev_of(a);
    let (code, _) = a.call("DELETE", &format!("{path}?base_rev={}", still.unwrap_or(0)), Value::Null);
    t.rec("古い版では消せず（409）、今の版なら消える", stale == 409 && still.is_some() && code == 200 && rev_of(a).is_none(), format!("{stale} {code}"));
}

fn hidden(t: &mut Net, a: &mut App) {
    let mut set = |keys: Value| {
        let (code, j) = a.call("PUT", HIDDEN, json!({"scope": "me", "keys": keys}));
        assert!(code == 200, "組み込みを外す: {j}");
        let j = a.get(BOARDS);
        (list(&j["items"], "id").contains(&"b:analysis"), list(&j["hidden"], "id") == ["b:analysis"])
    };
    let (off, on) = (set(json!(["analysis"])), set(json!([])));
    t.rec("組み込みを自分の一覧から外せて、戻せる", off == (false, true) && on == (true, false), format!("{off:?} {on:?}"));
    let (code, s) = a.post("/api/dashboard-sets", json!({"name": "網のセット", "scope": "me", "body": {"items": ["b:standard", "b:status"]}}));
    t.rec("セットを置ける", code == 201 && s["body"]["items"] == json!(["b:standard", "b:status"]), s["error"].to_string());
}

fn groups(t: &mut Net, a: &mut App) {
    let body = |eq: &str| json!({"name": "網G", "set": "網まとめ", "equipment": [eq]});
    let (code, j) = a.post(GROUPS, body(EQ));
    let id = j["created"].clone();
    let (again, _) = a.post(GROUPS, body("テスト設備B"));
    t.rec("設備グループを作れる。同じまとめ方に同じ名前は作れない", code == 201 && !id.is_null() && again == 400, format!("{code} {again}"));
    let tree = a.get("/api/dashboard/equip-tree");
    let set = tree["sets"].as_array().into_iter().flatten().find(|s| s["name"] == "網まとめ").cloned().unwrap_or_default();
    t.rec("スライサーの設備の木にグループが出る", set["groups"][0]["members"] == json!([EQ]), set.to_string());
    let mut update = |more: Value| {
        let mut b = json!({"id": id});
        b.as_object_mut().expect("本文").extend(more.as_object().expect("変える値").clone());
        a.post(&format!("{GROUPS}/update"), b)
    };
    let (code, j) = update(json!({"rulesText": "テスト設備 で始まる"}));
    let row = j["items"].as_array().into_iter().flatten().find(|x| x["name"] == "網G").cloned().unwrap_or_default();
    let rules = row["rules"] == json!([{"op": "prefix", "value": "テスト設備"}]) && row["rulesText"] == "テスト設備 で始まる";
    t.rec("決まりを字で直せて、当てはまる設備だけが入る", code == 200 && rules && row["matched"] == json!([EQ, "テスト設備B"]), row["matched"].to_string());
    let (code, j) = update(json!({"rulesText": "テスト設備"}));
    t.rec("比べ方の無い決まりは、例を言って断る", code == 400 && j["error"].as_str().is_some_and(|e| e.contains('例')), j["error"].to_string());
    let (all, _) = update(json!({"equipment": "*"}));
    let (none, _) = a.post(&format!("{GROUPS}/update"), json!({"name": "x"}));
    t.rec("「すべての設備」と、番号の無い書き込みは断る", all == 400 && none == 400, format!("{all} {none}"));
    let (code, j) = a.post(&format!("{GROUPS}/delete"), json!({"id": id}));
    t.rec("設備グループを消せる", code == 200 && !list(&j["items"], "name").contains(&"網G"), code.to_string());
}

fn empty(t: &mut Net, a: &mut App) {
    let p = json!({"visual": "kpi", "source": "plan", "body": {"rows": [], "measures": [{"agg": "count"}, {"agg": "distinct", "column": "設備名"}]},
                   "filters": [{"column": "状態", "op": "eq", "value": "無い状態"}]});
    let (code, j) = query(a, &p);
    t.rec("当たる行が無くても、総計は 0（「–」にしない）", code == 200 && j["cells"][0]["v"] == json!([0, 0]), j["cells"].to_string());
    let p = json!({"visual": "abc", "source": "rec", "body": {"rows": [], "cols": [], "measures": [{"agg": "count"}], "grand": false, "labels": true},
                   "period": {"column": "@workday", "kind": "this_month"}, "ops": {"cls": ["用途名"], "qty": "lots"}});
    let (code, j) = query(a, &p);
    let said = j.to_string();
    t.rec("実績が1件も無い期間の ABC 分析の計は 0（「-0」にしない）", code == 200 && said.contains("\"occ\":0.0") && !said.contains("-0.0"), said);
}
