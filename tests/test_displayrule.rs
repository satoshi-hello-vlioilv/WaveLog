//! 表示ルールマスタのサーバーの側（§9.88 段4・§9.768）。画面と同じ口で保存し、読み返して確かめる。
//!
//! 判定そのものは画面の側（`test_colrule.js`）が見るので、ここは「壊れた入力で何が起きるか」に絞る。崩れると設定が黙って消える点:
//! ルール名でまとめて全置換する（行の順＝評価の順）／**壊れた条件は1件だけ落とす**（1つの入力ミスでルール全体が消えると「保存した
//! のに戻っている」としか見えない）／空の行は捨てる／列レイアウトと往復する／消しても列の側の参照は残せる／「または」とかっこの組が
//! 保存を往復し、並べ替えの判定も組で見る。

use crate::app::App;
use crate::kit::{Net, Temp};
use crate::list_lab::List;
use serde_json::{json, Value};
use wavelog_core::sort_order::{num_of, rule_leaves, rule_match, rule_test, rules_need_formula};

struct Rules(App);

impl Rules {
    /// ルールを保存する → 書いた行数。断られたら `Err(理由)`。
    fn save(&mut self, name: &str, rows: Value) -> Result<i64, String> {
        self.save_as(name, rows, "raw")
    }

    fn save_as(&mut self, name: &str, rows: Value, own: &str) -> Result<i64, String> {
        match self.0.post("/api/display-rule-master", json!({"name": name, "rows": rows, "self": own})) {
            (200, a) => Ok(a["rows"].as_i64().expect("行数")),
            (_, a) => Err(a["error"].to_string()),
        }
    }

    fn all(&mut self) -> Value {
        self.0.get("/api/display-rule-master")
    }

    /// 保存されたルールの行。
    fn rows(&mut self, name: &str) -> Vec<Value> {
        self.all()["rules"][name].as_array().cloned().unwrap_or_default()
    }

    /// 1行だけのルールとして保存し、読み返した条件。
    fn round(&mut self, conds: Value) -> Value {
        self.save("往復", json!([{"conditions": conds, "text": "当", "color": ""}])).expect("保存");
        self.rows("往復")[0]["conditions"].clone()
    }

    fn layout(&mut self) -> Value {
        self.0.get("/api/column-layout-master?target=list:X:T")
    }
}

/// 条件1つ（左＝この列・右＝値）。
fn own(op: &str, v: &str) -> Value {
    json!({"left": {"kind": "self"}, "op": op, "right": {"kind": "value", "value": v}})
}

/// 条件1つ（左＝ほかの列）。
fn col(name: &str, op: &str, v: &str) -> Value {
    json!({"left": {"kind": "column", "column": name}, "op": op, "right": {"kind": "value", "value": v}})
}

fn or(mut cond: Value) -> Value {
    cond["join"] = json!("or");
    cond
}

fn group(conds: Value) -> Value {
    json!({"kind": "group", "conditions": conds})
}

fn texts(rows: &[Value]) -> Vec<&str> {
    rows.iter().map(|r| r["text"].as_str().unwrap_or("?")).collect()
}

/// つなぎ方の並び（印が無ければ「かつ」）。
fn joins(conds: &Value) -> Vec<&str> {
    conds.as_array().expect("条件").iter().map(|c| c["join"].as_str().unwrap_or("and")).collect()
}

/// 並べ替え（サーバー）の判定。当たった行の表示値（どれにも当たらなければ `-`）。
fn hit(rules: &[Value], row: Value) -> String {
    let found = rule_match(rules, row.as_object().expect("行"), "W");
    found.map_or("-".into(), |r| r["text"].as_str().unwrap_or("").to_string())
}

fn saving(t: &mut Net, r: &mut Rules) {
    let n = r.save("有無", json!([
        {"conditions": [own("eq", "00")], "text": "なし", "color": ""},
        {"conditions": [own("eq", "01")], "text": "あり", "color": "ok"},
    ]));
    let got = r.rows("有無");
    t.rec("保存した順に読み出せ、色も残る", n == Ok(2) && texts(&got) == ["なし", "あり"] && got[1]["color"] == "ok", texts(&got).join(" / "));
    r.save("有無", json!([{"conditions": [own("eq", "9")], "text": "不明", "color": ""}])).expect("保存");
    t.rec("全置換（前の行は残らない）", texts(&r.rows("有無")) == ["不明"], "");

    let broken = json!([
        own("eq", "A"),
        own("そんな演算子は無い", "B"),
        {"op": "eq", "right": {"kind": "value", "value": "C"}},
        col("", "eq", "D"),
    ]);
    t.rec("壊れた条件だけを落とす（行そのものは捨てない）", r.round(broken) == json!([own("eq", "A")]), "");
    r.save("色", json!([{"conditions": [own("eq", "X")], "text": "x", "color": "まぶしい"}])).expect("保存");
    t.rec("知らない色は色なしへ倒す（保存を失敗させない）", r.rows("色")[0]["color"] == "", "");

    let rows = json!([
        {"conditions": [own("eq", "1")], "text": "A", "color": ""},
        {"conditions": [], "text": "", "color": ""},
        {"conditions": [], "text": "", "color": "muted"},
        {"conditions": [], "text": "その他", "color": ""},
    ]);
    let n = r.save("空", rows);
    t.rec("空の行だけを捨てる（条件が空の既定の行は残る）", n == Ok(3) && texts(&r.rows("空")) == ["A", "", "その他"], format!("{n:?}"));
    t.rec("空のルール名は断る", r.save("   ", json!([{"conditions": [], "text": "x"}])).is_err(), "");
}

/// 式の条件と「=式」の表示値（§9.464・§9.474・利用者の指示「文字列からの抽出や変換処理も」）。
fn formulas(t: &mut Net, r: &mut Rules) {
    let calc = |expr: &str| json!({"kind": "calc", "expr": expr});
    let left = calc("num(extract([この列],'[0-9]+'))");
    let good = json!({"left": left, "op": "gt", "right": {"kind": "value", "value": "100"}});
    let got = r.round(json!([good, {"left": calc("   "), "op": "notEmpty"}]));
    t.rec("式の条件を保存できる（空の式の条件だけを落とす）", got == json!([good]), got.to_string());
    let long = format!("=concat({})", vec!["[a]"; 60].join(","));
    r.save("長い", json!([{"conditions": [], "text": long, "color": ""}])).expect("保存");
    t.rec("「=」で始まる表示値は式の長さまで残す（120字で切らない）", texts(&r.rows("長い")) == [long.as_str()], format!("{}字", long.len()));
    let max = json!([{"conditions": [], "text": format!("={}", "1".repeat(3000)), "color": ""}]);
    r.save("長い", max).expect("保存");
    t.rec("式の上限は画面と同じ2000字", r.rows("長い")[0]["text"].as_str().map(str::len) == Some(2000), "");

    let truth = json!({"left": calc("len([この列]) > 3"), "op": "formula"});
    let rows = json!([
        {"conditions": [truth], "text": "長い", "color": ""},
        {"conditions": [{"left": {"kind": "self"}, "op": "formula"}], "text": "捨てる", "color": ""},
    ]);
    r.save_as("式ルール", rows, "shown").expect("保存");
    let got = r.rows("式ルール");
    t.rec("「式が真なら」は右辺なしで保存できる", got[0]["conditions"] == json!([truth]), got[0].to_string());
    t.rec("「式が真なら」は左辺が式でなければ落とす（その条件だけ）", got.len() == 2 && got[1]["conditions"] == json!([]), "");
    let own_value = |r: &mut Rules| r.all()["options"]["式ルール"]["self"].clone();
    t.rec("列の値（表示の値）をルールごとに保存して読み返せる", own_value(r) == "shown", "");
    r.save("式ルール", json!([{"conditions": [], "text": "x", "color": ""}])).expect("保存");
    t.rec("列の値を指定しなければ元のデータ（今までどおり）", own_value(r) == "raw", "");
}

/// 列レイアウトとの往復と、ルールの削除。
fn columns(t: &mut Net, r: &mut Rules) {
    r.0.post("/api/column-layout-master", json!({"target": "list:X:T", "order": ["ロット番号", "区分"], "rules": {"区分": "有無"}}));
    let got = r.layout()["rules"].clone();
    t.rec("列に読み替えルールを紐づけられる（紐づけていない列は入らない）", got == json!({"区分": "有無"}), got.to_string());
    r.0.post("/api/column-layout-master", json!({"target": "list:X:T", "order": ["区分", "ロット番号"]}));
    let after = r.layout();
    t.rec("並びだけを送っても、読み替えの指定が残る", after["rules"] == json!({"区分": "有無"}) && after["order"][0] == "区分", "");

    let (code, a) = r.0.post("/api/display-rule-master/delete", json!({"name": "有無"}));
    let used = a["used_by"].clone();
    t.rec("ルールを消せて、どこで使っていたかが分かる", code == 200 && a["deleted"] == 1 && used == json!([{"target": "list:X:T", "column": "区分"}]), a.to_string());
    t.rec("消したルールは読み出されず、列の側の参照は残る（一覧は出せる）", r.rows("有無").is_empty() && r.layout()["rules"]["区分"] == "有無", "");
    let (code, a) = r.0.post("/api/display-rule-master/delete", json!({"name": "存在しない"}));
    t.rec("無いルールを消してもエラーにしない", code == 200 && a["deleted"] == 0, "");
}

/// 行の中の「または」と、かっこ（2段まで）。保存で印が落ちると、組が「かつ」でつながって当たる行が黙って変わる。
fn groups(t: &mut Net, r: &mut Rules) {
    let rows = json!([
        {"conditions": [own("eq", "1"), col("K", "eq", "x"), or(col("K", "startsWith", "y"))], "text": "当", "color": ""},
        {"conditions": [], "text": "他", "color": ""},
    ]);
    r.save("または", rows).expect("保存");
    let got = r.rows("または");
    t.rec("「または」の印が保存を往復する（先頭は持たない）", joins(&got[0]["conditions"]) == ["and", "and", "or"], "");
    let seen = [json!({"W": "1", "K": "x"}), json!({"W": "1", "K": "q"}), json!({"W": "9", "K": "yy"}), json!({"W": "9", "K": "x"})].map(|x| hit(&got, x));
    t.rec("並べ替えの判定: (W=1 かつ K=x) または K が y で始まる", seen == ["当", "他", "当", "他"], seen.join(" "));
    let kept = r.round(json!([own("eq", "1"), or(own("nope", "x")), col("K", "eq", "z")]));
    t.rec("壊れて落ちた組の頭は、次の条件が継ぐ（前の組へ「かつ」でつながらない）", joins(&kept) == ["and", "or"], kept.to_string());
    let first = |r: &mut Rules, c: Value| r.round(json!([or(c)]))[0].get("join").is_none();
    let alone = first(r, own("eq", "1")) && first(r, group(json!([own("eq", "1")])));
    t.rec("先頭の条件・かっこに付いた「または」は捨てる", alone, "");

    let nested = json!([own("eq", "1"), or(group(json!([col("K", "eq", "x"), group(json!([col("V", "eq", "a"), or(col("V", "eq", "b"))]))])))]);
    let same = r.round(nested.clone()) == nested;
    t.rec("かっこの組が保存を往復する（2段の入れ子まで）", same, "");
    let got = r.rows("往復");
    let seen = [json!({"W": "1"}), json!({"W": "9", "K": "x", "V": "a"}), json!({"W": "9", "K": "x", "V": "c"}), json!({"W": "9", "K": "q", "V": "a"})]
        .map(|x| hit(&got, x));
    t.rec("並べ替えの判定: W=1 または (K=x かつ (V=a または V=b))", seen == ["当", "当", "-", "-"], seen.join(" "));
    let conds = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let seen: Vec<String> = rule_leaves(&conds(&nested)).iter().map(|c| c["left"]["column"].as_str().unwrap_or("").to_string()).collect();
    t.rec("見る列はかっこの中まで数える", seen == ["", "K", "V", "V"], seen.join(" / "));
    let two = json!([col("V", "eq", "a"), or(col("V", "eq", "b"))]);
    let flat = r.round(json!([group(json!([group(json!([or(group(two))]))]))]));
    let inner = &flat[0]["conditions"][0];
    let deep = inner["kind"] == "group" && inner["conditions"][0].get("kind").is_none() && joins(&inner["conditions"]) == ["and", "or"];
    t.rec("3段より深いかっこは中の条件を平らに並べる（捨てない）", rule_leaves(&conds(&flat)).len() == 2 && deep, flat.to_string());
    t.rec("空のかっこは保存しない", r.round(json!([own("eq", "1"), group(json!([]))])) == json!([own("eq", "1")]), "");
}

/// 数の読み方（§9.581）。画面の `WL.formula` と同じ決まり: 3桁区切りは正しい位置のときだけ・字の全体だけを読む。
fn numbers(t: &mut Net) {
    let cases = [
        ("1,200", Some(1200.0)), ("12.50", Some(12.5)), ("+5", Some(5.0)), (".5", Some(0.5)), ("010", Some(10.0)), ("-1,500", Some(-1500.0)),
        ("1,2", None), ("12,00", None), ("1,2,3", None), ("12A", None), ("2026-10-11", None),
    ];
    let bad: Vec<String> = cases.iter().filter(|(v, w)| num_of(&json!(v)) != *w).map(|(v, _)| format!("{v}→{:?}", num_of(&json!(v)))).collect();
    t.none("サーバーの数の読み方は画面と同じ", &bad, 11);
    let less = |a: &str, b: &str| rule_test(&own("lt", b), json!({"x": a}).as_object().expect("行"), "x");
    t.rec("空欄は「より小さい」に当たらない", !less("", "5") && !less("  ", "5") && less("3", "5") && less("1,200", "2,000"), "");
    let calc = json!({"kind": "calc", "expr": "1"});
    let needs = |conds: Value, text: &str| rules_need_formula(&[json!({"conditions": conds, "text": text})]);
    let all = needs(json!([{"left": calc, "op": "formula"}]), "")
        && needs(json!([]), "=[x]*2")
        && needs(json!([{"left": {"kind": "self"}, "op": "gt", "right": calc}]), "");
    t.rec("式を使う表示ルールを見分ける（サーバーでは表示の値を作れない）", all && !needs(json!([own("gt", "3")]), "大"), "");
    // 一覧の絞り込みの大小
    let cases = [
        (json!("1,200"), "gt", "1000", true), (json!(""), "lt", "5", false), (json!("12A"), "gt", "10", false), (json!("2026-10-11"), "gt", "100", false),
        (json!("1,200"), "lt", "5", false), (json!("-1,500"), "lt", "-1000", true), (json!(1200), "gte", "1,200", true), (json!("5"), "lt", "abc", false),
    ];
    let picks = |v: &Value, op: &str, lim: &str| !List::new(&["x"], &[json!([v])]).picked(&json!([{"column": "x", "op": op, "value": lim}]), "").is_empty();
    let bad: Vec<String> = cases.iter().filter(|(v, op, lim, w)| picks(v, op, lim) != *w).map(|(v, op, lim, _)| format!("{v} {op} {lim}")).collect();
    t.none("一覧の絞り込みの大小は、字の全体を数として読む", &bad, 8);
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("displayrule");
    let mut r = Rules(App::new(dir.at("a"), &[]));
    r.0.mode("edit");
    saving(t, &mut r);
    formulas(t, &mut r);
    columns(t, &mut r);
    groups(t, &mut r);
    numbers(t);
}
