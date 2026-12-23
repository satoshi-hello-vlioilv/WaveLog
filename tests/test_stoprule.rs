//! 設備停止の挿入条件（§9.588・§9.590）——保存の前に整える・読み直す・写す・見送り。
//!
//! 利用者の指示: 「条件は列のデータを組み合わせて条件テーブルを判定条件とし、その設備停止の挿入数、挿入すべきそれぞれの時間と自動挿入か、
//! 警告のみか選べるようにします。」「判定条件は設備停止マスタの設備停止ごとに持たせ」。
//!
//! 固定すること（判定そのものは画面の`firstRule()`の1本・`test_stoprules.js`）:
//!  1. 列は prev./next./chg./diff. の4つの群だけ（仕掛の列名つき）。ほかの列・壊れた条件は1件だけ落とす
//!  2. 答え: 挿入数は 0〜9、時間は挿入数ぶんの並び（空は標準の分）、動作は auto／warn（知らない字は warn）
//!  3. 条件のある行を上から、条件の無い行は最後の1つだけ既定。既定が無ければ「0本（要らない）」を足す
//!  4. 保存→読み直しで同じ表・列の並び。未登録に戻せる。停止内容の複製で表も写る
//!  5. 見送り（今回は入れない）は「停止×前のロット」の組で1つ。外せる。読めない物は落とす
//!  6. 刃組の判定表は仕掛の列（source.）を受け、設備停止の群（prev.）は受けない。比べ方の語彙は2つとも同じ
//!  7. 語彙（列の群・動作・上限）はサーバーが答える
//!  8. 行の条件は式でも持てる（§9.590）: 式のある行は条件の行・組み立ての形も残る・式の行はセルの条件を持たない

use crate::app::App;
use crate::kit::{Net, Temp};
use serde_json::{json, Value};
use wavelog_core::schedule_strict::{stop_skips, stop_skips_merge};

const REASONS: &str = "/api/schedule/stop-reason-master";
const FX: &str = "[前.製造材質] <> [後.製造材質]";

fn cond(field: &str, op: &str, value: &str) -> Value {
    json!({"field": field, "op": op, "value": value})
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}

fn fields(row: &Value) -> Vec<&str> {
    list(&row["conditions"]).iter().filter_map(|c| c["field"].as_str()).collect()
}

/// 停止内容を1つ作る。
fn reason(app: &mut App, name: &str) -> Value {
    let (code, j) = app.post(REASONS, json!({"name": name, "equipment": ["EQ1"], "category": "段取", "standardMinutes": 20}));
    assert!(code == 200, "停止内容を作れない: {j}");
    j["id"].clone()
}

/// 画面が読む、その停止内容の判定表。
fn rule(app: &mut App, id: &Value) -> Value {
    let all = app.get(REASONS);
    list(&all["items"]).iter().find(|x| x["id"] == *id).map(|x| x["insertRule"].clone()).unwrap_or(Value::Null)
}

/// 判定表を保存して、読み直した形。
fn save(app: &mut App, id: &Value, rows: Value, cols: Value) -> Value {
    let (code, j) = app.post("/api/schedule/stop-rule", json!({"stopId": id, "rows": rows, "cols": cols}));
    assert!(code == 200, "判定表を保存できない: {j}");
    rule(app, id)
}

fn copy(app: &mut App, id: &Value) -> Value {
    let made = app.post(&format!("{REASONS}/duplicate"), json!({"id": id})).1;
    rule(app, &made["id"])
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("stoprule");
    let mut app = App::new(dir.at("pc"), &[]);
    app.mode("edit");
    tables(t, &mut app);
    formulas(t, &mut app);
    skips(t);
    words(t, &mut app);
}

/// 1〜4: 整える・保存・読み直し・複製・未登録へ戻す。
fn tables(t: &mut Net, app: &mut App) {
    let id = reason(app, "判定表の停止");
    let unset = json!({"rows": [], "cols": [], "stored": false});
    let got = rule(app, &id);
    t.rec("未登録は空の表（登録していない印つき）", got == unset, got.to_string());

    let mut band = cond("next.製造板厚", "between", "0.5");
    band["value2"] = json!("1.2");
    let mut also = cond("next.製造板厚", "gt", "3");
    also["or"] = json!(true);
    let first = json!({"conditions": [
            cond("chg.製造材質", "eq", "変わる"),
            cond("source.板厚", "gt", "1"),   // 群の外の列は落とす
            band, also,
            cond("prev.[x]", "eq", "1"),      // 字の形が崩れた列は落とす
            cond("diff.製造板幅", "nope", "1"), // 知らない比べ方は落とす
        ], "count": "2", "minutes": "30,15", "action": "auto", "note": "材質替え"});
    let rows = json!([
        first,
        {"conditions": [], "count": 1, "minutes": [10], "action": "warn"}, // 途中に置いた既定
        {"conditions": [cond("diff.製造板幅", "ge", "100")], "count": 99, "minutes": [], "action": "x"},
    ]);
    let got = save(app, &id, rows, json!(["next.製造板厚", "chg.製造材質", "source.x"]));
    let r = &got["rows"];
    let ends = list(r).len() == 3 && fields(&r[2]).is_empty() && r[2]["count"] == 1;
    t.rec("条件のある行を上から、既定は最後の1つ（途中の既定は捨てない＝最後の既定になる）", ends && got["stored"] == true, r.to_string());
    t.rec(
        "群の外の列・字の崩れた列・知らない比べ方は1件ずつ落とし、残りは残す",
        fields(&r[0]) == ["chg.製造材質", "next.製造板厚", "next.製造板厚"],
        r[0].to_string(),
    );
    let c = &r[0]["conditions"];
    t.rec("セルの中の「または」は同じ列の2つ目から残る", c[2]["or"] == true && c[1].get("or").is_none(), c.to_string());
    let answer = |r: &Value| json!([r["count"], r["minutes"], r["action"]]);
    t.rec("答え: 挿入数2・時間は挿入数ぶん（30, 15）・自動", answer(&r[0]) == json!([2, [30, 15], "auto"]), r[0].to_string());
    t.rec(
        "挿入数は 9 まで・時間が足りなければ空（標準の分）・知らない動作は知らせるだけ",
        answer(&r[1]) == json!([9, vec![Value::Null; 9], "warn"]),
        r[1].to_string(),
    );
    t.rec(
        "列の並びは保存した順（群の外は落とし、条件にあって並びに無い列は後ろへ）",
        got["cols"] == json!(["next.製造板厚", "chg.製造材質", "diff.製造板幅"]),
        got["cols"].to_string(),
    );
    let twin = copy(app, &id);
    t.rec("停止内容を複製すると表も写る", twin == got, twin.to_string());

    let other = reason(app, "既定の無い停止");
    let plain = copy(app, &other);
    t.rec("登録の無い停止内容を写しても何も作らない", plain == unset, plain.to_string());
    let none = json!({"conditions": [], "formula": "", "build": null, "count": 0, "minutes": [], "action": "warn", "note": ""});
    let got = save(app, &other, json!([{"conditions": [cond("chg.製造材質", "eq", "変わる")], "count": 2, "minutes": [0, 9999]}]), Value::Null);
    t.rec("既定の行が無い表には「0本（要らない）」の既定を足す", list(&got["rows"]).last() == Some(&none), got.to_string());
    t.rec("時間は 1〜1440 分に丸める", got["rows"][0]["minutes"] == json!([1, 1440]), got["rows"][0].to_string());

    let (code, _) = app.post("/api/schedule/stop-rule", json!({"stopId": id, "reset": true}));
    let left = [rule(app, &id), rule(app, &other)];
    t.rec("未登録に戻せる（ほかの停止内容の表は残る）", code == 200 && left[0] == unset && left[1] == got, left[0].to_string());
}

/// 8: 式の行（§9.590）。
fn formulas(t: &mut Net, app: &mut App) {
    let id = reason(app, "式の停止");
    let build = json!({"kind": "cond", "clauses": [{"subj": "chg", "col": "製造材質", "cmp": "changed"}]});
    let rows = json!([
        {"formula": format!("  {FX}\n"), "build": build, "conditions": [cond("chg.製造材質", "eq", "変わる")], "count": 1, "minutes": [45], "action": "auto"},
        {"formula": "", "build": {"x": 1}, "count": 0},
    ]);
    let got = save(app, &id, rows, json!([]));
    let r = &got["rows"];
    t.rec(
        "式のある行は条件の行（前後の空白と改行を整える）・セルの条件は持たない",
        list(r).len() == 2 && r[0]["formula"] == FX && fields(&r[0]).is_empty() && r[1]["formula"] == "",
        r.to_string(),
    );
    t.rec("組み立ての形は式のある行だけ残る", r[0]["build"] == build && r[1]["build"].is_null(), r.to_string());
    let again = save(app, &id, r.clone(), got["cols"].clone());
    t.rec("読み直した表をそのまま保存しても変わらない", again == got, again.to_string());
    let got = save(app, &id, json!([{"formula": "a".repeat(5000), "count": 1}]), json!([]));
    let n = got["rows"][0]["formula"].as_str().unwrap_or("").len();
    t.rec("式は一覧の式と同じ長さ（2000字）まで", n == 2000, n.to_string());
}

/// 5: 見送り（今回は入れない）。
fn skips(t: &mut Net) {
    let merge = |cur: &[Value], stop: Value, prev: Value, on| stop_skips_merge(cur, &stop, &prev, on);
    let (a, b) = (json!({"stopId": 3, "prevId": 11}), json!({"stopId": 4, "prevId": 11}));
    let m = [(3, 11), (3, 11), (4, 11)].iter().fold(vec![], |cur, (s, p)| merge(&cur, json!(s), json!(p), true).expect("足せる"));
    t.rec("見送りは「停止×前のロット」の組で1つ（2回足しても1つ）", m == [a.clone(), b.clone()], format!("{m:?}"));
    let got = merge(&m, json!(3), json!(11), false);
    t.rec("見送りを外せる", got == Ok(vec![b]), format!("{got:?}"));
    let got = stop_skips(&json!(r#"[{"stopId":3,"prevId":11},{"stopId":"x"},5]"#));
    t.rec("見送りの読み: 読めない1件は落とし、ほかは残す", got == [a], format!("{got:?}"));
    let got = merge(&[], json!("a"), Value::Null, true);
    t.rec("見送りの停止・前のロットが読めなければ断る", got.is_err(), format!("{got:?}"));
}

/// 6・7: 語彙と、刃組の判定表との線引き。
fn words(t: &mut Net, app: &mut App) {
    let v = app.get(REASONS)["insertRuleVocab"].clone();
    let keys = |k: &str, of: &str| list(&v[k]).iter().map(|x| x[of].clone()).collect::<Vec<_>>();
    t.rec(
        "語彙: 列の群は4つ（前・後ろ・変わったか・差）、動作は2つ、上限つき",
        keys("sets", "key") == ["prev", "next", "chg", "diff"]
            && keys("actions", "key") == ["warn", "auto"]
            && (&v["countMax"], &v["minutesMax"]) == (&json!(9), &json!(1440))
            && v["sets"][2]["options"] == json!(["変わる", "同じ"])
            && v["sets"][3]["kind"] == "num",
        v["sets"].to_string(),
    );
    t.rec("語彙は式の名前の頭（前.・後.）も答える", keys("formulaPrefixes", "prefix") == ["前.", "後."], v["formulaPrefixes"].to_string());

    let hold = "/api/bladeset/hold-pick";
    let three = [cond("source.製造材質", "eq", "SUS"), cond("thickness", "lt", "0.6"), cond("prev.製造材質", "eq", "SUS")];
    let (code, j) = app.post(hold, json!({"equipment": "EQ1", "rows": [{"conditions": three, "method": "rubber"}]}));
    let h = app.get(&format!("{hold}?equipment=EQ1"));
    t.rec(
        "刃組の表は仕掛の列（source.）と計算値を受け、設備停止の群（prev.）は受けない",
        code == 200 && fields(&h["rows"][0]) == ["source.製造材質", "thickness"],
        format!("{j} {}", h["rows"]),
    );
    t.rec("比べ方の語彙は1つ（刃組と設備停止が同じ組を使う）", !list(&v["ops"]).is_empty() && v["ops"] == h["ops"], v["ops"].to_string());
}
