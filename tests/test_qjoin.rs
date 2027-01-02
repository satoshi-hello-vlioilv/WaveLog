//! 一覧へほかのデータソースの列を足す「クエリ結合」（§9.193・§9.194・§9.452・§9.786・§9.804）。
//!
//! 固定すること: 壊れた定義・同じ名前は断る／当てた結果（接頭辞・取り込む列・突合キーは足さない・列名は1つずつ）／相手が居ない・
//! キーの列が無いときは**理由を返して素通し**（一覧は出る）／1行も当たらない内部の結合で一覧を空にしない／既定の品質データ結合は
//! 保存されない定義で、同じ相手を登録すれば置き換わり、解除もできる／保存前の下見と、スケジュール表向けの引き当て。
//!
//! 6通りの結び方の行の増減は、凍結した試験表（`tests/fixtures/parity/query_join.json`）が全部の組を見る。

use crate::app::App;
use crate::kit::{Net, Temp};
use crate::source_lab::{columns, desk, table, QUALITY, WORK};
use serde_json::{json, Value};

const JOINS: &str = "/api/query-join-master";
const LOT: &str = "ロット番号";

/// 定義の1行（`more` で変える）。
fn def(more: Value) -> Value {
    let mut b = json!({"name": "網の結合", "left": WORK, "right": QUALITY, "prefix": "Q_", "keys": [{"left": LOT, "right": LOT}]});
    b.as_object_mut().expect("定義").extend(more.as_object().expect("変える値").clone());
    b
}

fn update(a: &mut App, id: &Value, more: Value) {
    let mut b = def(more);
    b["id"] = id.clone();
    let (code, j) = a.post(&format!("{JOINS}/update"), b);
    assert!(code == 200, "結合の更新: {j}");
}

fn joined(a: &mut App) -> (Value, Vec<String>) {
    let j = table(a, WORK, &[("join", "1")]);
    let cols = columns(&j).into_iter().filter(|c| c.starts_with("Q_")).collect();
    (j, cols)
}

fn defs(a: &mut App) -> Vec<Value> {
    a.get(&format!("/api/query-join/keys?db={WORK}"))["joins"].as_array().cloned().unwrap_or_default()
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("qjoin");
    let mut a = desk(&dir);
    builtin(t, &mut a);
    let id = saved(t, &mut a);
    applied(t, &mut a, &id);
    reasons(t, &mut a, &id);
    peek(t, &mut a, &id);
    blink(t, &mut a);
    let (code, j) = a.post(&format!("{JOINS}/delete"), json!({"id": id}));
    let (_, cols) = joined(&mut a);
    t.rec("消すと、足した列も消える", code == 200 && j["deleted"] == 1 && !cols.iter().any(|c| c.starts_with("Q_")), format!("{cols:?}"));
}

/// 既定の品質データ結合（保存されない定義・§9.194）。
fn builtin(t: &mut Net, a: &mut App) {
    let b = a.get(JOINS)["builtin"].clone();
    t.rec("既定の品質データ結合は、保存されない定義として名乗る", b["left"] == WORK && b["right"] == QUALITY && b["id"].as_i64().unwrap_or(0) == 0, b["id"].to_string());
    let j = table(a, WORK, &[("join_quality", "1")]);
    let info = &j["joinQuality"];
    t.rec("何も登録しなくても、品質の列が付く", info["applied"] == true && info["matched"].as_i64() > Some(0), info["matched"].to_string());
    let mut set = |on: bool| {
        let (code, j) = a.post(&format!("{JOINS}/builtin"), json!({"enabled": on}));
        assert!(code == 200 && j["enabled"] == on, "既定の結合の切り替え: {j}");
        let (list, m) = (table(a, WORK, &[("join_quality", "1")]), a.get(JOINS));
        let rows = list["rows"].as_array().map_or(0, Vec::len);
        (rows, list["joinQuality"].is_null(), defs(a).len(), m["builtinEnabled"] == on && m["builtin"].is_object())
    };
    let (off, on) = (set(false), set(true));
    t.rec("解除すれば当てない（一覧は出る・定義の中身は見せ続ける）", off == (50, true, 0, true), format!("{off:?}"));
    t.rec("既定へ戻せる", on == (50, false, 1, true), format!("{on:?}"));
}

/// 登録と断り。
fn saved(t: &mut Net, a: &mut App) -> Value {
    for (what, body, word) in [
        ("足す先と相手の無い定義", json!({"name": "x"}), ""),
        ("突合キーの無い定義", def(json!({"keys": []})), "キー"),
    ] {
        let (code, j) = a.post(JOINS, body);
        let why = j["error"].as_str().unwrap_or("").to_string();
        t.rec(&format!("{what}は断る"), code == 400 && !why.is_empty() && why.contains(word), why);
    }
    let (code, j) = a.post(JOINS, def(json!({"kind": "inner"})));
    let id = j["id"].clone();
    let (again, no) = a.post(JOINS, def(json!({})));
    t.rec("登録でき、同じ名前の2つめは断る", code == 200 && id.is_i64() && again == 400 && no["error"].as_str().is_some_and(|e| e.contains("既に")), no["error"].to_string());
    let m = a.get(JOINS);
    let row = m["items"].as_array().into_iter().flatten().find(|x| x["id"] == id).cloned().unwrap_or_default();
    let kinds = m["kinds"].as_array().map_or(0, Vec::len);
    t.rec("結び方が保存され、顔ぶれ（6つ・既定は左）はサーバーが答える", row["kind"] == "inner" && kinds == 6 && m["kindDefault"] == "left", format!("{} {kinds}", row["kind"]));
    let now = defs(a);
    t.rec("同じ相手への結合を登録したら、既定は当てない", now.len() == 1 && now[0]["builtin"] != true, format!("{now:?}"));
    id
}

/// 当てた結果。
fn applied(t: &mut Net, a: &mut App, id: &Value) {
    update(a, id, json!({}));
    let (j, cols) = joined(a);
    let want: Vec<String> = columns(&table(a, QUALITY, &[])).into_iter().filter(|c| c != LOT).map(|c| format!("Q_{c}")).collect();
    t.rec("相手の列が接頭辞つきで全部付く（突合キーは足さない）", cols == want, format!("{cols:?}"));
    let info = &j["joinQuality"];
    let named = info["names"].as_array().is_some_and(|n| n.contains(&json!("網の結合")));
    t.rec("当たった件数と、当てた結合の名前を返す", info["applied"] == true && info["matched"].as_i64() > Some(0) && named, info["names"].to_string());
    // 値は、同じロットの品質データの行と同じ
    let quality = |a: &mut App, lot: &Value| {
        let f = json!([{"column": LOT, "op": "eq", "value": lot}]).to_string();
        table(a, QUALITY, &[("filters", &f)])["rows"][0]["検査結果"].clone()
    };
    let hit = j["rows"].as_array().into_iter().flatten().find(|r| !r["Q_検査結果"].is_null()).cloned().unwrap_or_default();
    let real = quality(a, &hit[LOT]);
    t.rec("足した列の値は、同じロットの相手の行の値", !real.is_null() && hit["Q_検査結果"] == real, format!("{} {real}", hit[LOT]));
    let plain = table(a, WORK, &[]);
    t.rec("頼まない問い合わせには当てない", plain["joinQuality"].is_null() && !columns(&plain).iter().any(|c| c.starts_with("Q_")), "");
    update(a, id, json!({"columns": ["検査結果"]}));
    let (_, cols) = joined(a);
    t.rec("取り込む列を絞ると、その列だけが付く", cols == ["Q_検査結果"], format!("{cols:?}"));
}

/// 当てられないときは、理由を返して素通し。
fn reasons(t: &mut Net, a: &mut App, id: &Value) {
    let cases = [
        ("相手が居ない", json!({"right": "NOSUCHDB"}), "NOSUCHDB"),
        ("足す先にキーの列が無い", json!({"keys": [{"left": "そんな列は無い", "right": LOT}]}), "そんな列は無い"),
        ("1行も当たらない（両方に在る行だけ、の結び方でも）", json!({"kind": "inner", "keys": [{"left": "鋳造番号", "right": "検査結果"}]}), "1行も当たらない"),
    ];
    for (what, more, word) in cases {
        update(a, id, more);
        let (j, cols) = joined(a);
        let why = j["joinQuality"]["reason"].as_str().unwrap_or("").to_string();
        let rows = j["rows"].as_array().map_or(0, Vec::len);
        t.rec(&format!("{what}ときは、理由を返して一覧はそのまま出す"), rows == 50 && cols.is_empty() && why.contains(word), format!("{rows}行 {why}"));
    }
    update(a, id, json!({}));
}

/// 保存前の下見と、鍵の値だけ渡す引き当て。
fn peek(t: &mut Net, a: &mut App, id: &Value) {
    let (code, j) = a.post(&format!("{JOINS}/probe"), def(json!({})));
    let (p, n) = (&j["result"], j["result"]["examples"].as_array().map_or(0, Vec::len));
    t.rec("保存する前に当ててみられる（実例は3件まで）", code == 200 && p["ok"] == true && p["matched"].as_i64() > Some(0) && (1..=3).contains(&n), format!("{} {n}件", p["matched"]));
    let (code, j) = a.post(&format!("{JOINS}/probe"), def(json!({"keys": []})));
    t.rec("キーが無ければ「まだ確かめられない」と理由で答える", code == 200 && j["result"]["ok"] == false && j["result"]["reason"].as_str().is_some_and(|r| !r.is_empty()), j["result"]["reason"].to_string());

    let keys = a.get(&format!("/api/query-join/keys?db={WORK}"))["keys"].clone();
    t.rec("突き合わせに要る列だけを先に答える", keys == json!([LOT]), keys.to_string());
    let (list, _) = joined(a);
    let row = list["rows"].as_array().into_iter().flatten().find(|r| !r["Q_検査結果"].is_null()).cloned().unwrap_or_default();
    let (code, j) = a.post("/api/query-join/resolve", json!({"db": WORK, "rows": [{LOT: row[LOT]}, {}]}));
    let same = j["values"][0]["Q_検査結果"] == row["Q_検査結果"] && !row["Q_検査結果"].is_null();
    t.rec("鍵の値だけ渡せば、一覧と同じ値が返る（鍵の無い行は空・行数は崩さない）", code == 200 && same && j["values"][1] == json!({}) && j["values"].as_array().is_some_and(|v| v.len() == 2), j["values"].to_string());
    update(a, id, json!({}));
}

/// マスタを一瞬開けない（ほかのプログラムが掴んでいる）あいだの、足した列と、表示ルールを使う並べ替え（§9.910）。
fn blink(t: &mut Net, a: &mut App) {
    let rows = json!([{"conditions": [{"op": "contains", "left": {"kind": "self"}, "right": {"kind": "value", "value": "1"}}], "text": "!", "color": ""}]);
    let (code, j) = a.post("/api/display-rule-master", json!({"name": "網の順", "rows": rows}));
    assert!(code == 200 && j["rows"] == 1, "表示ルール: {j}");
    let sorts = json!([{"column": LOT, "dir": "asc", "rule": "網の順", "sort": {"on": "display"}}]).to_string();
    let by_rule = |a: &mut App| {
        let j = table(a, WORK, &[("sorts", &sorts)]);
        let lots: Vec<Value> = j["rows"].as_array().into_iter().flatten().map(|r| r[LOT].clone()).collect();
        (json!(lots), j["sortNote"].as_str().unwrap_or("").to_string())
    };
    let keys = format!("/api/query-join/keys?db={WORK}");
    let plain: Vec<Value> = table(a, WORK, &[])["rows"].as_array().into_iter().flatten().map(|r| r[LOT].clone()).collect();
    let (cols, order, told) = (joined(a).1, by_rule(a), a.get(&keys));
    t.rec("前提: 列が足され、表示ルールの字で並ぶ（ふだんの並びと違う）", !cols.is_empty() && order.1.is_empty() && order.0 != json!(plain), format!("{} {}", cols.len(), order.1));
    let (p, kept) = (a.at("db/master.sqlite3"), a.at("db/kept"));
    let shut = || {
        std::fs::rename(&p, &kept).expect("隠す");
        std::fs::create_dir(&p).expect("開けない物を置く");
    };
    let open = || {
        std::fs::remove_dir(&p).expect("どける");
        std::fs::rename(&kept, &p).expect("戻す");
    };
    shut();
    let now = (joined(a).1, by_rule(a), a.get(&keys));
    open();
    t.rec("マスタを一瞬開けなくても、足した列は消えない", now.0 == cols, format!("{}列→{}列", cols.len(), now.0.len()));
    t.rec("並びも変わらない", now.1 == order, now.1.1.clone());
    t.rec("作業スケジュールが聞く突合キーも空にならない", now.2["keys"] == told["keys"] && told["keys"] == json!([LOT]), now.2.to_string());

    // 起こしてから1度も読めていないうちは、覚えが無い。黙って落とさず、理由を言う
    a.restart();
    a.settled();
    a.mode("edit");
    let ready = crate::kit::until(|| a.call("GET", &format!("/api/tables?db={WORK}"), Value::Null).0 == 200);
    assert!(ready, "元データを写し終えない");
    shut();
    let (list, cols) = joined(a);
    let (order, why) = by_rule(a);
    let (code, j) = a.call("GET", &keys, Value::Null);
    open();
    let busy = |w: &str| w.contains("マスタを開けません");
    let reason = list["joinQuality"]["reason"].as_str().unwrap_or("").to_string();
    t.rec("1度も読めていなければ、列を足せない理由を言って一覧は出す", cols.is_empty() && list["rows"].as_array().is_some_and(|r| r.len() == 50) && busy(&reason), reason);
    t.rec("並べ替えも、ふだんの並びで出して理由を言う", order == json!(plain) && busy(&why), why);
    t.rec("突合キーは「無い」と答えず断る", code == 503 && j["error"].as_str().is_some_and(busy), j.to_string());
}
