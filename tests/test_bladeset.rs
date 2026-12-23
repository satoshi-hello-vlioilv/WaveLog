//! 刃組のマスタの決まり（§9.377〜§9.574）。画面と同じ口で書いて、画面と同じ口で読み返す:
//!
//!  1. 部材: 行は呼び名も名乗る・無効の行は画面の材料に出ない・設備ごと・下限（§9.539）は受けない
//!  2. ゴムリング: 同じ色は同じ外径（研磨は色の単位・色名は変わらない）・種類を送らなければ変えない・色の足し引き
//!  3. 色の被り（§9.528・§9.529）: 見えている色で比べる・近い色は注意・自分とは比べない・潤滑リングは外径で比べない
//!  4. 刃組基準値: 既定はコード・上書きだけが DB・外した鍵は無い・空にすると既定へ戻る
//!  5. 刃セット（§9.526）: 登録が無ければ旧い「状態」から起こす・刃の行も名乗る・満タンの径（§9.536）
//!  6. 刃選択・保持方式（§9.529・§9.574）: 未登録の表・既定の行は最後に1つ・旧い決まりの読み方・列の並び・条件の整え方
//!  7. 1往復で1画面ぶんの材料と語彙が届く。画面のソースに語彙を書き写していない
//!
//! 書く口の1手ごとの答えと行は `test_bladeparts`・`test_bladerules`・`test_bladelog`、読む側の全部の答えは試験表
//! `bladeset_read` が見る。ここは、読む人が「なぜ」を引ける決まりだけを置く。

use crate::app::App;
use crate::kit::{read, Net, Temp};
use serde_json::{json, Map, Value};

const EQ: &str = "SL1";
const RING: &str = "/api/bladeset-ring-master";
const COLORS: &str = "/api/bladeset/ring-colors";
const STANDARD: &str = "/api/bladeset-standard-master";
const SETS: &str = "/api/bladeset/blade-sets";
const PICK: &str = "/api/bladeset/blade-pick";
const HOLD: &str = "/api/bladeset/hold-pick";

pub fn run(t: &mut Net) {
    let dir = Temp::new("bladeset");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    let empty = context(&mut a, EQ);
    ok(&mut a, "/api/bladeset/seed", json!({"equipment": EQ}));
    parts(t, &mut a);
    rings(t, &mut a);
    conflicts(t, &mut a);
    standard(t, &mut a, &empty);
    blade_sets(t, &mut a);
    picks(t, &mut a, &empty);
    holds(t, &mut a, &empty);
    whole(t, &mut a, &empty);
}

/// 書けるはずの1手。
fn ok(a: &mut App, path: &str, body: Value) -> Value {
    let (code, v) = a.post(path, with_eq(body));
    assert!(code == 200, "POST {path} が {code}: {v}");
    v
}

/// 設備を書かなければ、この網の設備。
fn with_eq(mut body: Value) -> Value {
    if body.get("equipment").is_none() {
        body["equipment"] = json!(EQ);
    }
    body
}

fn context(a: &mut App, eq: &str) -> Value {
    a.get(&format!("/api/bladeset/context?equipment={eq}"))
}

fn list(a: &mut App, path: &str) -> Vec<Value> {
    a.get(&format!("{path}?equipment={EQ}"))["items"].as_array().cloned().expect("行の並び")
}

fn find<'a>(rows: &'a [Value], key: &str, want: Value) -> &'a Value {
    rows.iter().find(|r| r[key] == want).unwrap_or(&Value::Null)
}

/// 行の並びから、1つの鍵の値だけを取り出す。
fn pluck(rows: &Value, key: &str) -> Value {
    rows.as_array().into_iter().flatten().map(|r| r[key].clone()).collect()
}

/// 1
fn parts(t: &mut Net, a: &mut App) {
    let path = "/api/bladeset-blade-master";
    let blades = list(a, path);
    let one = &blades[0];
    let names = (one["name"] == "A 10mm", one["enabledText"] == "有効");
    t.rec("刃の行は呼び名（セット＋刃厚）と「有効」の字を名乗る", names == (true, true), one.to_string());
    let id = one["id"].clone();
    ok(a, &format!("{path}/update"), json!({"id": id, "enabled": false}));
    let off = find(&list(a, path), "id", id.clone()).clone();
    let shown = context(a, EQ)["blades"].as_array().map_or(0, Vec::len);
    let said = off["enabledText"] == "無効" && off["enabled"] == false;
    t.rec("無効にした刃は「無効」と名乗り、画面の材料には出ない", said && shown == blades.len() - 1, format!("{off} 材料={shown}"));
    ok(a, &format!("{path}/update"), json!({"id": id, "enabled": true}));

    let path = "/api/bladeset-finger-master";
    let id = ok(a, path, json!({"width": 77, "qty": 3}))["id"].clone();
    let row = find(&list(a, path), "id", id.clone()).clone();
    t.rec("フィンガーは材質を送らなければベークライト（呼び名は材質＋幅）", row["name"] == "ベークライト 77", row.to_string());
    ok(a, &format!("{path}/delete"), json!({"id": id}));

    ok(a, "/api/bladeset-spacer-master", json!({"size": 7.5, "qty": 1, "minQty": 9}));
    let other = context(a, "SL2");
    let alone = ["blades", "spacers", "rings", "fingers", "carriages"].iter().all(|k| other[*k] == json!([]));
    t.rec("部材は設備ごと（別の設備へは混ざらない）", alone, "");
    let all = context(a, EQ).to_string();
    t.rec("下限（minQty）は送られても持たない（§9.539）", !all.contains("minQty"), "");
}

/// 2
fn rings(t: &mut Net, a: &mut App) {
    let seeded = list(a, RING);
    let lube: Vec<&Value> = seeded.iter().filter(|r| r["lube"] == true).collect();
    let size = |r: &Value| (r["width"].as_f64(), r["od"].as_f64(), r["bore"].as_f64());
    let first = lube.len() == 1 && size(lube[0]) == (Some(10.0), Some(270.0), Some(240.0));
    t.rec("初期セットの潤滑リングは1行（幅10・外径270・内径240・色コードは空）", first && lube[0]["hex"] == "", format!("{lube:?}"));
    let red = |a: &mut App| -> Vec<Value> { list(a, RING).into_iter().filter(|r| r["color"] == "赤").collect() };
    let before = red(a);
    let r = ok(a, &format!("{RING}/update"), json!({"id": before[0]["id"], "od": 318.5}));
    let after = red(a);
    let same = after.len() == before.len() && after.iter().all(|r| r["od"] == 318.5);
    t.rec("外径を直すと同じ色がそろう（研磨は色の単位・色名は変わらない）", same && r["aligned"] == before.len() - 1, r.to_string());
    ok(a, &format!("{RING}/update"), json!({"id": before[0]["id"], "od": 322}));

    let id = ok(a, RING, json!({"color": "潤滑", "width": 12, "qty": 3}))["id"].clone();
    let kind = |a: &mut App| find(&list(a, RING), "id", id.clone())["lubeText"].clone();
    let mut seen = vec![kind(a)];
    for body in [json!({"id": id, "qty": 6}), json!({"id": id, "kind": "ゴムリング"}), json!({"id": id, "kind": "潤滑リング"})] {
        ok(a, &format!("{RING}/update"), body);
        seen.push(kind(a));
    }
    let want = json!(["潤滑リング", "潤滑リング", "ゴムリング", "潤滑リング"]);
    t.rec("潤滑リングの色に足した幅は種類も引き継ぐ・送らなければ変えない・ゴムリングへ行って戻れる", json!(seen) == want, format!("{seen:?}"));
    ok(a, &format!("{RING}/delete"), json!({"id": id}));

    let colors = a.get(&format!("{COLORS}?equipment={EQ}"))["colors"].clone();
    let last = colors.as_array().and_then(|c| c.last()).cloned().unwrap_or_default();
    let n = colors.as_array().map(Vec::len);
    let red = &colors[0];
    t.rec("色ごとの一覧: 標準の10色が外径の大きい順、潤滑は後ろ", n == Some(11) && red["color"] == "赤" && last["lube"] == true, pluck(&colors, "color").to_string());
    let widths = red["widths"].as_array().map(Vec::len);
    t.rec("色ごとの一覧: 1色に幅5種と合計本数を添える", widths == Some(5) && red["total"] == 190, red.to_string());
    ok(a, COLORS, json!({"color": "一体緑", "hex": "#1f6b4f", "od": 340, "bore": 241, "integ": true, "widths": [{"width": 50, "qty": 8}, {"width": 10.05, "qty": 4}]}));
    ok(a, RING, json!({"color": "一体緑", "width": 20, "qty": 2}));
    let colors = a.get(&format!("{COLORS}?equipment={EQ}"))["colors"].clone();
    let g = find(colors.as_array().expect("色"), "color", json!("一体緑")).clone();
    let kinds = g["integ"] == true && g["kind"] == "スペーサー一体型" && pluck(&g["widths"], "width") == json!([50.0, 20.0, 10.05]);
    t.rec("スペーサー一体型の色は種類を名乗り、細かい幅も持てる・足した幅も同じ種類（§9.531）", kinds, g.to_string());
}

/// 3
fn conflicts(t: &mut Net, a: &mut App) {
    let mut check = |body: Value| a.post("/api/bladeset/ring-colors/check", with_eq(body)).1;
    let why = |v: &Value, key: &str| pluck(&v[key], if key == "hard" { "why" } else { "color" });
    let v = check(json!({"color": "赤", "hex": "#d93a34", "od": 322}));
    t.rec("被り: 同じ色名・同じ色・同じ外径はどれも断る", why(&v, "hard") == json!(["name", "hex", "od"]), v.to_string());
    let v = check(json!({"color": "赤", "hex": "#d93a34", "od": 322, "current": "赤"}));
    t.rec("被り: 直している色そのものとは比べない", why(&v, "hard") == json!([]), v.to_string());
    let v = check(json!({"color": "紅", "hex": "#d83b35", "od": 330}));
    t.rec("被り: 見分けにくい近い色は注意だけ（断らない）", why(&v, "hard") == json!([]) && why(&v, "near")[0] == "赤", v.to_string());
    let v = check(json!({"color": "新しい", "hex": "#0a0b0c", "od": 340}));
    t.rec("被り: スペーサー一体型とも外径で被らせない（刃組は色を外径で引く）", why(&v, "hard") == json!(["od"]), v.to_string());
    let v = check(json!({"color": "潤滑2", "hex": "", "od": 322, "lube": true}));
    let hard = why(&v, "hard");
    t.rec("被り: 潤滑リングは外径で比べず、色コードが空でも見えている紫で比べる", hard == json!(["hex"]), v.to_string());

    let css = read("static/css/00-base.css");
    let violet = css.split("--look-violet:").nth(1).and_then(|s| s.split(';').next()).map(|s| s.trim().to_lowercase()).expect("紫のトークン");
    let v = check(json!({"color": "回帰_紫", "hex": violet, "od": 299}));
    t.rec("被り: その紫は画面の --look-violet と同じ値（ゴムリングに使えば断る）", v["hard"][0]["color"] == "潤滑" && why(&v, "hard") == json!(["hex"]), v.to_string());
    let v = check(json!({"color": "回帰_紫", "hex": "#7552c8", "od": 299}));
    t.rec("被り: 潤滑リングの紫に近い色も注意に出る", why(&v, "near") == json!(["潤滑"]), v.to_string());
    ok(a, COLORS, json!({"delete": true, "current": "一体緑"}));
    let all = a.get(&format!("{COLORS}?equipment={EQ}"));
    let standard: Vec<Value> = all["colors"].as_array().expect("色").iter().filter(|c| c["lube"] != true).cloned().collect();
    let near = |a: &mut App, c: &Value| {
        let body = json!({"color": format!("x{}", c["color"]), "hex": c["hex"], "od": 400, "current": c["color"]});
        a.post("/api/bladeset/ring-colors/check", with_eq(body)).1["near"].clone()
    };
    let quiet = standard.iter().all(|c| near(a, c) == json!([]));
    t.rec("被り: 標準の10色どうしは注意にならない", quiet && standard.len() == 10, "");
    ok(a, COLORS, json!({"delete": true, "current": "赤"}));
    let next = a.get(&format!("{COLORS}?equipment={EQ}"))["suggest"].clone();
    t.rec("候補: 名前・色・外径のどれも空いている最初の標準色（消した赤）", next["color"] == "赤" && next["od"] == 322.0, next.to_string());
}

/// 4
fn standard(t: &mut Net, a: &mut App, empty: &Value) {
    let first = &empty["standard"];
    let v = |k: &str| first.get(k).cloned();
    t.rec("基準値: 登録が無くても値は出て、DB へは書かない", empty["standardStored"] == false && list(a, STANDARD).is_empty(), "");
    let names = (v("sideNameOS"), v("sideNameDS")) == (Some(json!("OS")), Some(json!("DS")));
    let integ = (v("integGapMin"), v("integGapMax"), v("integLube")) == (Some(json!(0.0)), Some(json!(0.0)), Some(json!(false)));
    t.rec("基準値の既定: 呼び方は OS／DS・一体型は空きを作らず潤滑リングも載せない", names && integ, first.to_string());
    let gone = ["datumSide", "viewLabelLeft", "viewLabelRight", "centerFromOS", "fingerMax", "lubeWidth", "lubeOD", "lubeBore"];
    let left: Vec<&&str> = gone.iter().filter(|k| first.get(**k).is_some()).collect();
    t.rec("基準値: 外した鍵は無い（基準面・札の呼び方・切替板厚・潤滑リングの寸法）", left.is_empty() && v("centerFromDatum").is_some(), format!("{left:?}"));

    ok(a, STANDARD, json!({"arborLen": 1600, "canNakanuki": "できない", "sideNameOS": "操作側"}));
    ok(a, STANDARD, json!({"ringBore": 242, "integLube": "載せる", "integGapMax": "12"}));
    let now = |a: &mut App| context(a, EQ)["standard"].clone();
    let got = now(a);
    let kept = got["arborLen"] == 1600.0 && got["canNakanuki"] == false && got["sideNameOS"] == "操作側";
    t.rec("基準値: 後から別の項目を足しても、前の上書きは残る（1設備1行）", kept && got["ringBore"] == 242.0 && list(a, STANDARD).len() == 1, "");
    let row = list(a, STANDARD)[0].clone();
    let said = row["canNakanukiText"] == "できない" && row["integLubeText"] == "載せる" && row["integGapMax"] == 12.0;
    t.rec("基準値: 真偽の項目は呼び名でも返す", said, row.to_string());
    ok(a, STANDARD, json!({"integLube": "載せない", "sideNameOS": ""}));
    let got = now(a);
    t.rec("基準値: 「載せない」は切・呼び方を空にすると既定へ戻る", got["integLube"] == false && got["sideNameOS"] == "OS", "");
    ok(a, &format!("{STANDARD}/delete"), json!({"id": row["id"]}));
    t.rec("基準値: 消すと既定値へ戻る", now(a) == *first, "");
}

/// 5
fn blade_sets(t: &mut Net, a: &mut App) {
    // 旧い刃の行（`状態` つき）。いまの口はもう書かないので、直に置く
    let c = a.master();
    for (set, thick, status) in [("S", 10, "専用"), ("S", 15, "一般"), ("G", 10, "メンテナンス中"), ("N", 10, "")] {
        let sql = "INSERT INTO [刃マスタ] ([設備名],[組],[刃厚],[現状径],[状態],[表示順],[有効]) VALUES (?,?,?,300,NULLIF(?,''),10,-1)";
        c.execute(sql, rusqlite::params![EQ, set, thick, status]).expect("旧い刃");
    }
    drop(c);
    let sets = |a: &mut App| list(a, SETS);
    let state = |rows: &[Value], g: &str| {
        let r = find(rows, "group", json!(g));
        json!([r["category"], r["use"], r["stored"]])
    };
    let now = sets(a);
    let old = json!([state(&now, "S"), state(&now, "G"), state(&now, "N")]);
    let want = json!([["専用刃", "使用中", false], ["通常刃", "研磨中", false], ["通常刃", "使用中", false]]);
    t.rec("刃セット: 登録が無い組は刃の「状態」から起こす", old == want, old.to_string());
    ok(a, SETS, json!({"group": "N", "use": "研磨中"}));
    ok(a, SETS, json!({"group": "N", "category": "専用刃"}));
    let now = state(&sets(a), "N");
    t.rec("刃セット: 送った項目だけ書く（使用状態は残る）", now == json!(["専用刃", "研磨中", true]), now.to_string());
    let blades = list(a, "/api/bladeset-blade-master");
    let n = find(&blades, "name", json!("N 10mm"));
    t.rec("刃セット: 刃の行もセットのカテゴリ・使用状態を名乗る", n["category"] == "専用刃" && n["use"] == "研磨中", n.to_string());
    ok(a, SETS, json!({"group": "N", "reset": true}));
    let now = state(&sets(a), "N");
    t.rec("刃セット: 初期値へ戻すと、起こした値に戻る", now == json!(["通常刃", "使用中", false]), now.to_string());

    let wear = |a: &mut App| a.get(&format!("{SETS}?equipment={EQ}"))["wear"].clone();
    let w = wear(a);
    let base = w["minDia"] == 305.0 && w["grindCycleDays"] == 60 && w["newDia"].is_null();
    t.rec("径ゲージ: 新品径が空なら、満タンは設備でいちばん大きい現状径", base && w["top"] == 318.2 && w["topFrom"] == "max", w.to_string());
    ok(a, STANDARD, json!({"newDia": 322}));
    let w = wear(a);
    t.rec("径ゲージ: 新品径を登録すればそれが満タン", w["top"] == 322.0 && w["topFrom"] == "newDia", w.to_string());
    ok(a, STANDARD, json!({"newDia": 300}));
    let w = wear(a);
    t.rec("径ゲージ: 使用限界径より小さい新品径は使わない", w["top"] == 318.2 && w["topFrom"] == "max", w.to_string());
}

/// 条件1つ。
fn cond(field: &str, op: &str, value: &str) -> Value {
    json!({"field": field, "op": op, "value": value})
}

/// 6（刃のカテゴリと刃厚）
fn picks(t: &mut Net, a: &mut App, empty: &Value) {
    let first = &empty["pickTables"];
    let seed = |k: &str| json!([first[k]["stored"], pluck(&first[k]["rows"], "answer"), pluck(&first[k]["rows"], "conditions")]);
    let ok_seed = seed("category") == json!([false, ["通常刃"], [[]]]) && seed("thickness")[0] == false && seed("thickness")[2] == json!([[]]);
    t.rec("刃選択: 未登録の2つの表は、今までの選び方の1行だけ", ok_seed, first.to_string());
    let tables = |a: &mut App| a.get(&format!("{PICK}?equipment={EQ}"))["tables"].clone();
    let rows = json!([
        {"conditions": [cond("thickness", "ge", "1.6")], "answer": "専用刃", "group": "B", "note": "厚板"},
        {"conditions": [cond("hold", "eq", "フィンガー")], "answer": "通常刃", "group": "B"},
        {"conditions": [cond("category", "eq", "専用刃")], "answer": "専用刃"},
        {"conditions": [], "answer": "知らない"}
    ]);
    ok(a, PICK, json!({"table": "category", "rows": rows}));
    let got = tables(a)["category"].clone();
    let answers = json!([pluck(&got["rows"], "answer"), pluck(&got["rows"], "group")]);
    let want = json!([["専用刃", "通常刃", "通常刃"], ["B", "", ""]]);
    t.rec("刃選択: 専用刃だけがセットを持ち、知らない答えは通常刃（既定の行は最後に1つ）", answers == want, got.to_string());
    let fields = pluck(&got["rows"][1]["conditions"], "field") == json!(["hold"]) && !got["rows"].to_string().contains("\"category\"");
    t.rec("刃選択: 前の表の答え（板押さえ）は条件に使え、同じ表の答えは使えない", fields, got["rows"].to_string());
    let rows = json!([{"conditions": [cond("category", "eq", "専用刃")], "answer": "5"}, {"conditions": [], "answer": "10.0"}]);
    ok(a, PICK, json!({"table": "thickness", "rows": rows, "cols": ["category", "thickness"]}));
    let got = tables(a);
    let thick = &got["thickness"];
    t.rec("刃選択: 刃厚の答えは数の字（10.0→10）・条件の無い列も並びに残る", pluck(&thick["rows"], "answer") == json!(["5", "10"]) && thick["cols"] == json!(["category", "thickness"]), thick.to_string());
    ok(a, PICK, json!({"table": "thickness", "reset": true}));
    let got = tables(a);
    t.rec("刃選択: 表は別々（刃厚を未登録へ戻してもカテゴリは残る）", got["thickness"]["stored"] == false && got["category"]["stored"] == true, "");
    ok(a, PICK, json!({"table": "category", "reset": true}));

    // 旧い「専用刃の決まり」（`表` が空・名称つき）
    let c = a.master();
    for (name, set, order, conditions) in [("厚板は専用", "X", 10, r#"[{"field":"thickness","op":"ge","value":"1.6"}]"#), ("条件なし", "Y", 20, "[]")] {
        let sql = "INSERT INTO [刃選択マスタ] ([設備名],[名称],[刃の組],[表示順],[有効],[条件JSON]) VALUES (?,?,?,?,-1,?)";
        c.execute(sql, rusqlite::params![EQ, name, set, order, conditions]).expect("旧い決まり");
    }
    let legacy = tables(a)["category"].clone();
    let read_as = json!([pluck(&legacy["rows"], "answer"), pluck(&legacy["rows"], "group"), pluck(&legacy["rows"], "note")]);
    let want = json!([["専用刃", "通常刃"], ["X", ""], ["厚板は専用", ""]]);
    t.rec("刃選択: 旧い決まりはカテゴリの表の行として読む（条件の無い旧い行は読まない）", read_as == want, legacy.to_string());
    ok(a, PICK, json!({"table": "category", "rows": legacy["rows"]}));
    let sql = "SELECT SUM(COALESCE([表],'')=''), COUNT(*) FROM [刃選択マスタ] WHERE [設備名]=?";
    let left: (i64, i64) = c.query_row(sql, [EQ], |r| Ok((r.get(0)?, r.get(1)?))).expect("行の数");
    t.rec("刃選択: 保存し直すと旧い行は残らない", left == (0, 2), format!("{left:?}"));
    ok(a, PICK, json!({"table": "category", "reset": true}));
}

/// 6（保持方式と、条件の整え方）
fn holds(t: &mut Net, a: &mut App, empty: &Value) {
    let got = |a: &mut App| a.get(&format!("{HOLD}?equipment={EQ}"));
    let first = got(a);
    let plain = first["stored"] == false && pluck(&first["rows"], "hold") == json!(["ゴムリング"]) && first["cols"] == json!([]);
    t.rec("保持方式: 未登録は列なし・既定の行（ゴムリング）だけ（§9.574）", plain && first["rows"][0]["material"] == "", first.to_string());
    let rows = json!([
        {"conditions": [], "hold": "フィンガー"},
        {"conditions": [cond("strips", "ge", "20")], "hold": "フィンガー", "material": "アルミニウム"},
        {"conditions": [cond("thickness", "lt", "1")], "hold": "フィンガー", "material": "鉄"},
        {"conditions": [cond("source.製造材質", "eq", "SUS")], "hold": "知らない", "material": "アルミニウム"}
    ]);
    ok(a, HOLD, json!({"rows": rows, "cols": ["thickness", "coilWidth", "strips", "hold", "thickness", "source.製造材質"]}));
    let v = got(a);
    let holds = pluck(&v["rows"], "hold") == json!(["フィンガー", "フィンガー", "ゴムリング", "フィンガー"]);
    t.rec("保持方式: 既定の行は最後に1つ・知らない方式はゴムリング", holds && v["rows"][3]["conditions"] == json!([]), v["rows"].to_string());
    let material = pluck(&v["rows"], "material");
    t.rec("保持方式: 材質はフィンガーの行だけが持つ（知らない字は空欄＝既定）", material == json!(["アルミニウム", "", "", ""]), material.to_string());
    t.rec("保持方式: 列の並びは条件が無くても残り、重ねず、使えない列は落とす", v["cols"] == json!(["thickness", "coilWidth", "strips", "source.製造材質"]), v["cols"].to_string());
    ok(a, HOLD, json!({"rows": [{"conditions": [cond("strips", "ge", "20")], "hold": "フィンガー"}]}));
    let v = got(a);
    t.rec("保持方式: 既定の行が無ければゴムリングで足し、列は条件から起こす", pluck(&v["rows"], "hold") == json!(["フィンガー", "ゴムリング"]) && v["cols"] == json!(["strips"]), v.to_string());

    let or = |mut c: Value| {
        c["or"] = json!(true);
        c
    };
    let given = json!([
        or(cond("thickness", "lt", "0.6")),
        or(cond("thickness", "gt", "0.9")),
        cond("material", "startsWith", "SUS"),
        cond("temper", "notEmpty", "x"),
        cond("temper", "regex", "^H\\d+$"),
        cond("居ない項目", "eq", "1"),
        cond("strips", "知らない", "1"),
        cond("source.", "eq", "x"),
        cond("source.a]b", "eq", "x")
    ]);
    ok(a, HOLD, json!({"rows": [{"conditions": given, "hold": "フィンガー"}]}));
    let c = got(a)["rows"][0]["conditions"].clone();
    t.rec("条件: 知らない項目・比べ方・形の違う仕掛の列は、その1件だけ落とす", pluck(&c, "op") == json!(["lt", "gt", "startsWith", "notEmpty", "regex"]), c.to_string());
    let or = pluck(&c, "or") == json!([null, true, null, null, null]);
    t.rec("条件: 「または」は同じ列の2つ目からだけ残り、空でないは右辺を持たない（§9.533）", or && c[3]["value"] == "", c.to_string());
    ok(a, HOLD, json!({"reset": true}));
    t.rec("保持方式: 未登録へ戻すと最初の答えに戻る", got(a) == first, "");

    let by = |fields: &Value| -> Value { fields.as_array().into_iter().flatten().filter(|f| f["group"] == "answer").map(|f| f["field"].clone()).collect() };
    let defs = pluck(&empty["pickTableDefs"], "fields");
    let used: Value = defs.as_array().into_iter().flatten().map(by).collect();
    let want = json!([[], ["hold", "fingerMaterial"], ["hold", "fingerMaterial", "category"]]);
    t.rec("条件に使えるのは材料と、前の表の答え（保持方式 → カテゴリ → 刃厚）", used == want, used.to_string());
    let told = |f: &Value| f["desc"].as_str().is_some_and(|d| !d.is_empty());
    let all = defs[2].as_array().expect("刃厚の項目");
    t.rec("条件に使える項目はどれも、何の値かの説明を持つ（§9.574）", all.iter().all(told), format!("{}項目", all.len()));
}

/// 7
fn whole(t: &mut Net, a: &mut App, empty: &Value) {
    let have = empty.as_object().map(Map::len).unwrap_or(0);
    let words = ["bladeStatus", "spacerUses", "ringColors", "carriageSeed", "fingerMaterials", "bladeCatSpecial", "bladeUseGrind", "carriageNone"];
    let missing: Vec<&&str> = words.iter().filter(|k| empty[**k].is_null() || empty[**k] == json!([])).collect();
    t.rec("何も登録が無くても、1往復で画面の材料と語彙がそろう", missing.is_empty(), format!("{have}鍵 無い物={missing:?}"));
    let status = json!(["一般", "メンテナンス中", "専用"]);
    let materials = json!(["ベークライト", "アルミニウム"]);
    t.rec("語彙: 旧い刃の状態は3つ・フィンガーの材質は既定が先頭", empty["bladeStatus"] == status && empty["fingerMaterials"] == materials, "");
    let now = context(a, EQ);
    let cars = pluck(&now["carriages"], "name");
    let none = cars.as_array().is_some_and(|c| c.contains(&now["carriageNone"]));
    t.rec("初期セットの台車は A台車・B台車（「台車なし」は自動で入れない・§9.424）", cars == json!(["A台車", "B台車"]) && !none, cars.to_string());

    let c = a.master();
    let sql = "INSERT INTO [条設計マスタ] ([設備名],[親ロット番号],[条数],[明細JSON],[有効]) VALUES (?,'P1',5,'{',-1)";
    ok(a, "/api/bladeset/strip-design", json!({"lot": "P0", "strips": 2, "groups": [{"lot": "C1", "count": 2, "width": 65}]}));
    c.execute(sql, [EQ]).expect("壊れた明細");
    let design = |a: &mut App, lot: &str| a.get(&format!("/api/bladeset/strip-design?equipment={EQ}&lot={lot}"))["item"].clone();
    let (broken, none) = (design(a, "P1"), design(a, "P9"));
    t.rec("条の設計: 壊れた明細は空の設計として読む・無いロットは既定を作らない", broken["groups"] == json!([]) && broken["strips"] == 5 && none.is_null(), broken.to_string());

    let defs = read("static/js/master/master-defs.js");
    let field = defs.split("k:'linkKey'").nth(1).and_then(|s| s.split("},").next()).unwrap_or("bladeset");
    t.rec("設備停止の行き先の語彙を、マスタの定義へ書き写していない（サーバーの語彙から出す）", defs.contains("source:{key:'linkFeatures'}") && !field.contains("bladeset"), "");
    let view = read("static/js/schedule/schedule-view.js");
    t.rec("予定の画面は行き先の開き方だけを持つ（呼び名はサーバーの答え）", view.contains("SC_LINK_TARGETS") && view.contains("linkLabel"), "");
    let stops = a.get("/api/schedule/stop-reason-master")["linkFeatures"].clone();
    let told = stops.as_array().is_some_and(|f| f.len() >= 2 && f.iter().all(|x| ["key", "label", "note"].iter().all(|k| x[*k].is_string())));
    t.rec("行き先の語彙はサーバーの1か所（鍵・呼び名・説明）", told && pluck(&stops, "label").to_string().contains("刃組ガイダンス"), stops.to_string());
}
