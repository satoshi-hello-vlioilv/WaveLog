//! 保存したフィルタのサーバー側（§9.614）。
//!
//! 利用者の指摘「登録したフィルタの再編集もできないため、使えない」。固定すること:
//!  1. 保存したフィルタを**IDで直せる**（名前・条件。送った項目だけ書く）
//!  2. 直すときに同じ場面・同じ持ち主の別の行と名前がぶつかったら 409（`nameTaken`）で断る
//!  3. 他人の個人フィルタは直せない（403）。条件0件には直せない（400）
//!  4. 「名前を付けて保存」（`onExists:'error'`）は同じ名前を黙って上書きしない（409）
//!  5. 前の版の組み合わせ（`[メンバーJSON]`）は、読むときに条件へ展開して1件の保存したフィルタとして返す
//!  6. 条件を直したら`[メンバーJSON]`は空になる（前の版の画面が古い部品で読まない）
//!  7. 条件の上限（60件）を越えたぶんは黙って捨てず、効いていない条件として名乗る
//!  8. 「除く（not_in）」: 選んだ値の行を除き、空欄（NULL）の行は残す。空欄そのものも除ける。値が無い「除く」は絞らない／
//!     値が無い「選ぶ（in）」は1行も出さない

use crate::app::App;
use crate::kit::{Net, Temp};
use crate::list_lab::List;
use serde_json::{json, Value};
use wavelog_core::filter_sql::{ignored_filter_columns, safe_filters, FILTERS_MAX};

const PATH: &str = "/api/filter-presets";
const ME: &str = "tester";

/// この一覧で見える保存したフィルタのうち、その1件。
fn one(app: &mut App, id: &Value) -> Value {
    let list = app.get(&format!("{PATH}?db=TESTDB&table=TESTTABLE&mode=&user={ME}"));
    list["items"].as_array().into_iter().flatten().find(|x| x["id"] == *id).cloned().unwrap_or(Value::Null)
}

fn register(app: &mut App, name: &str, filters: &Value, exists: &str) -> (i64, Value) {
    let on = if exists.is_empty() { Value::Null } else { json!(exists) };
    let body = json!({"name": name, "db": "TESTDB", "table": "TESTTABLE", "mode": "", "filters": filters, "user": ME, "user_id": ME, "onExists": on});
    app.post(PATH, body)
}

/// 送った項目だけを直す。
fn update(app: &mut App, who: &str, id: &Value, change: Value) -> (i64, Value) {
    let mut body = change;
    (body["id"], body["user"], body["user_id"]) = (id.clone(), json!(who), json!(who));
    app.post(&format!("{PATH}/update"), body)
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("filtersaved");
    let mut app = App::new(dir.at("pc"), &[]);
    app.mode("edit");
    let f1 = json!([{"column": "製造材質", "op": "in", "value": ["A5052", "A6061"]}]);
    let f2 = json!([{"column": "用途名", "op": "contains", "value": "一般"}]);
    let both = json!([f1[0], f2[0]]);
    let taken = |r: &(i64, Value)| r.0 == 409 && r.1["code"] == "nameTaken";

    let (code, a) = register(&mut app, "A系の残", &f1, "");
    t.rec("前提: 保存できる", code == 200 && !a["id"].is_null(), a.to_string());
    let b = register(&mut app, "一般だけ", &f2, "").1["id"].clone();
    let a = a["id"].clone();

    let (code, _) = update(&mut app, ME, &a, json!({"name": "A系の残（直した）", "filters": both}));
    let got = one(&mut app, &a);
    t.rec("1: 名前と条件をIDで直せる", code == 200 && got["name"] == "A系の残（直した）" && got["filters"] == both, got.to_string());
    let (code, _) = update(&mut app, ME, &a, json!({"name": "A系の残（名前だけ）"}));
    let got = one(&mut app, &a);
    let ok = code == 200 && got["name"] == "A系の残（名前だけ）" && got["filters"] == both;
    t.rec("1: 送らなかった条件は残る（名前だけ直す）", ok, got.to_string());

    let r = update(&mut app, ME, &a, json!({"name": "一般だけ"}));
    t.rec("2: 同じ場面の別の行と同じ名前は 409", taken(&r), format!("{r:?}"));
    let r = update(&mut app, "other", &a, json!({"filters": f2}));
    t.rec("3: 他人の個人フィルタは直せない（403）", r.0 == 403 && one(&mut app, &a)["filters"] == both, format!("{r:?}"));
    let r = update(&mut app, ME, &a, json!({"filters": []}));
    t.rec("3: 条件0件には直せない（400）", r.0 == 400, format!("{r:?}"));
    let r = register(&mut app, "一般だけ", &f1, "error");
    t.rec("4: 名前を付けて保存は同じ名前を黙って上書きしない（409）", taken(&r), format!("{r:?}"));
    let got = one(&mut app, &b);
    t.rec("4: 断ったときは元の条件のまま", got["filters"] == f2, got.to_string());

    let combo = {
        let c = app.master();
        let sql = "INSERT INTO [フィルタプリセットマスタ] ([名称],[対象DB],[対象テーブル],[対象モード],[条件JSON],[メンバーJSON],[使用回数],[表示順],\
                   [有効],[所有者ID],[グループ],[登録者ID],[更新者ID],[登録日時],[更新日時]) \
                   VALUES ('前の組み合わせ','TESTDB','TESTTABLE','','[]',?1,0,999,-1,?2,'',?2,?2,Now(),Now())";
        c.execute(sql, [json!([a, b]).to_string(), ME.into()]).expect("前の版の行");
        json!(c.last_insert_rowid())
    };
    let got = one(&mut app, &combo);
    // a は両方・b は f2 だけ → 同じ条件は1つ
    t.rec("5: 前の版の組み合わせは条件へ展開して返す（同じ条件は1つ）", got["filters"] == both, got.to_string());
    let (code, _) = update(&mut app, ME, &combo, json!({"filters": f2}));
    let got = one(&mut app, &combo);
    let ok = code == 200 && got["members"] == json!([]) && got["filters"] == f2;
    t.rec("6: 条件を直したらメンバーは空（展開ではなく書いた条件を返す）", ok, got.to_string());

    let k = ["k".to_string()];
    let many: Vec<Value> = (0..FILTERS_MAX + 3).map(|i| json!({"column": "k", "op": "eq", "value": i.to_string()})).collect();
    let many = json!(json!(many).to_string());
    let (kept, ignored) = (safe_filters(&many, &k, &[]).len(), ignored_filter_columns(&many, &k, &[]));
    t.rec(
        "7: 上限まで当て、越えたぶんは効いていない条件として名乗る",
        FILTERS_MAX == 60 && kept == 60 && ignored.iter().any(|x| x.contains("越えた3件")),
        format!("{kept} {ignored:?}"),
    );

    let list = List::new(&["no", "k"], &[json!(["1", "A"]), json!(["2", "B"]), json!(["3", "C"]), json!(["4", null]), json!(["5", ""])]);
    let hits = |op: &str, values: &[&str]| list.picked(&json!([{"column": "k", "op": op, "value": values}]), "").concat();
    let got = hits("not_in", &["A", "B"]);
    t.rec("8: 除く（not_in）は選んだ値だけを除き、空欄の行は残す", got == "345", got);
    let got = hits("not_in", &[""]);
    t.rec("8: 空欄を除くと空欄（NULL と空の字）の行が消える", got == "123", got);
    let got = [hits("not_in", &[]), hits("in", &[]), hits("in", &["A"])];
    t.rec("8: 値の無い「除く」は絞らない・値の無い「選ぶ」は1行も出さない", got == ["12345", "", "1"], format!("{got:?}"));
    let kept = safe_filters(&json!(json!([{"column": "k", "op": "not_in", "value": ["A"]}]).to_string()), &k, &[]).len();
    t.rec("8: not_in は効く条件として受け付ける（捨てない）", kept == 1, kept.to_string());
}
