//! サーバーの式（`formula.rs`）が、画面の式（`static/js/list/list-formula.js`）と同じ答えを出すか（§9.628）。
//!
//! ダッシュボードの数はサーバーが数えるので、パネルの計算列の式もサーバーで計算する。食い違うと、一覧に見える値とダッシュボードの数が
//! 合わなくなる。同じ式・同じ行を両方で計算して突き合わせる:
//! - 書いた例（`fixtures/formula_cases.json`・違いが出やすい所を人が選んだ物）
//! - 作った例（決まった種から、関数・演算子・列・値をでたらめに組んだ式 1,500個）
//!
//! 答え（数・字・空）と、その字（`String(値)`）と、読めない式の理由が全部合えば通る。

use crate::kit::{head, read, Net};
use crate::node::eval;
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use wavelog_core::formula::{check, lossy, text_of, u16_json, Formula, FUNCS, V};

const COLUMNS: [&str; 4] = ["A", "B", "C", "日本"];
const REGEX: [&str; 15] =
    ["[0-9]+", r"\d+", "^L", r"C(\d)", r"\s", r"(?<n>\d)", ".", r"\w+$", "[^]", "a|b", "^$", "(x)?y", "[A-Z]{2,}", r"\.", r"\bdef"];
const SWAP: [&str; 9] = ["$1", "$&", "[$`]", "$'", "$<n>", "$$", "$9", "-", ""];
const ONE: &str = "num text abs len trim upper lower hankaku lenb int ceil sqrt isnum isblank year month day hour minute weekday date \
    roundup rounddown min max sum avg";
const TWO: &str = "round left right find contains startswith endswith cmp mid padleft extract match count regcount rept roundup rounddown \
    datediff ifs min max sum avg kamadate";
const THREE: &str = "replace split mid padleft extract regreplace datediff switch ifs min sum";

/// 画面の側の計算。JSON に書けない物は印にする: 数でない数は `#Infinity`、絵文字を半分に切った字は `{"$u16": […]}`。
const SCREEN: &str = "const F=WL.formula;\
    const safe=v=>typeof v==='string'&&!v.isWellFormed()?{$u16:Array.from({length:v.length},(_,i)=>v.charCodeAt(i))}:v;\
    input.map(({expr,row})=>{const chk=F.check(expr);if(!chk.ok)return {error:safe(chk.error)};const v=F.compile(expr).run(row);\
    return {value:typeof v==='number'&&!Number.isFinite(v)?`#${v}`:v===undefined?null:safe(v),text:safe(v==null?'':String(v))}})";

/// 決まった種から同じ並びを出す（xorshift）。
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }

    /// `percent`% の確からしさで真。
    fn hit(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn pick<'a, T: ?Sized>(&mut self, from: &[&'a T]) -> &'a T {
        from[self.below(from.len())]
    }

    fn word(&mut self, from: &'static str) -> &'static str {
        self.pick(&from.split_whitespace().collect::<Vec<_>>())
    }

    fn row(&mut self, values: &[Value]) -> Value {
        let mut row = Map::new();
        for c in COLUMNS {
            if self.hit(95) {
                row.insert(c.into(), values[self.below(values.len())].clone());
            }
        }
        Value::Object(row)
    }

    /// いちばん小さい式（列・数・字）。
    fn leaf(&mut self, values: &[Value]) -> String {
        match self.below(100) {
            0..=44 => format!("[{}]", self.pick(&COLUMNS)),
            45..=74 => self.pick(&["0", "1", "2", "3", "10", "2.5", "0.5", "1000", "7"]).into(),
            _ => {
                let texts: Vec<&str> = values.iter().filter_map(Value::as_str).filter(|s| !s.contains(['\'', '\n'])).collect();
                format!("'{}'", self.pick(&texts))
            }
        }
    }

    fn expr(&mut self, values: &[Value], depth: usize) -> String {
        if depth > 3 {
            return self.leaf(values);
        }
        let roll = self.below(100);
        let sub = |d: &mut Dice| d.expr(values, depth + 1);
        match roll {
            0..=24 => self.leaf(values),
            25..=44 => {
                let op = self.pick(&["+", "-", "*", "/", "%", "=", "<>", "<", ">=", "and", "or"]);
                format!("({} {op} {})", sub(self), sub(self))
            }
            45..=49 => format!("{}{}", self.pick(&["-", "not "]), sub(self)),
            50..=57 => format!("if({}, {}, {})", sub(self), sub(self), sub(self)),
            58..=65 => {
                let (name, n) = (self.pick(&["concat", "coalesce"]), 1 + self.below(3));
                format!("{name}({})", (0..n).map(|_| sub(self)).collect::<Vec<_>>().join(", "))
            }
            66..=75 => format!("{}({})", self.word(ONE), sub(self)),
            _ => self.call(values, depth),
        }
    }

    /// 引数が2つか3つの関数。
    fn call(&mut self, values: &[Value], depth: usize) -> String {
        let three = self.hit(45);
        let name = self.word(if three { THREE } else { TWO });
        let first = self.expr(values, depth + 1);
        let rest: Vec<String> = match name {
            "extract" | "match" | "regreplace" => {
                let last = if name == "regreplace" { format!("'{}'", self.pick(&SWAP)) } else { self.pick(&["0", "1", "2", "1.5"]).into() };
                [format!("'{}'", self.pick(&REGEX))].into_iter().chain(three.then_some(last)).collect()
            }
            "round" => vec![self.pick(&["0", "1", "2", "-1", "9"]).into()], // 桁に小数を書いたときの最後の桁は合わない（formula.rs の説明）
            _ => (0..1 + usize::from(three)).map(|_| self.argument(values, depth)).collect(),
        };
        format!("{name}({first}, {})", rest.join(", "))
    }

    fn argument(&mut self, values: &[Value], depth: usize) -> String {
        match self.hit(50) {
            true => self.expr(values, depth + 1),
            false => self.pick(&["0", "1", "2", "3", "-1", "2.5", "', '", "''"]).into(),
        }
    }
}

/// サーバーの側の計算（画面の側と同じ形で返す）。
fn server(case: &Value) -> Value {
    let expr = case["expr"].as_str().expect("式");
    let Ok(f) = Formula::new(expr) else { return json!({"error": check(expr)["error"]}) };
    let v = f.run(&|name| case["row"].get(name).map_or(V::Null, V::from_json));
    let value = match &v {
        V::Num(n) if !n.is_finite() => json!(format!("#{}", lossy(&text_of(&v)))),
        v => v.to_json(),
    };
    json!({"value": value, "text": u16_json(&text_of(&v))})
}

fn same(screen: &Value, server: &Value) -> bool {
    match (screen["error"].as_str(), server["error"].as_str()) {
        // 壊れた正規表現の理由の後半は、正規表現の仕組みの言葉（JavaScript と Rust で違う）。前半が合えばよい
        (Some(a), Some(b)) => {
            let said = |s: &str| s.split_once("の正規表現として読めません: ").map_or(s.to_string(), |(a, _)| a.to_string());
            said(a) == said(b)
        }
        _ => {
            let alike = match (screen["value"].as_f64(), server["value"].as_f64()) {
                (Some(a), Some(b)) => a == b,
                _ => screen["value"] == server["value"],
            };
            alike && screen["text"] == server["text"] && screen["error"] == server["error"]
        }
    }
}

pub fn run(t: &mut Net) {
    let given: Value = serde_json::from_str(&read("tests/fixtures/formula_cases.json")).expect("書いた例");
    let values = given["values"].as_array().expect("値");
    let mut dice = Dice(20_261_016);
    let rows = [
        json!({"A": 1200, "B": 400, "C": "A5052", "日本": "仕掛"}),
        json!({"A": "010", "B": 10, "C": null, "日本": ""}),
        dice.row(values),
    ];
    let written = given["written"].as_object().expect("書いた式").values().flat_map(|v| v.as_array().expect("式の並び"));
    let mut cases: Vec<Value> = written.flat_map(|e| rows.iter().map(move |r| json!({"expr": e, "row": r}))).collect();
    t.rec("前提: 書いた例を読めている", cases.len() >= 600, format!("{}件", cases.len()));
    cases.extend((0..1500).map(|_| json!({"expr": dice.expr(values, 0), "row": dice.row(values)})));

    let screen = eval("static/js/list/list-formula.js", SCREEN, &json!(cases));
    let screen = screen.as_array().expect("画面の答え");
    let readable = screen.iter().filter(|a| a.get("error").is_none()).count();
    t.rec("読める式が6割より多い（作った例の作り方が効いている）", readable * 10 > cases.len() * 6, format!("{readable}/{}", cases.len()));
    let odd = |(case, a): (&Value, &Value)| {
        let b = server(case);
        (!same(a, &b)).then(|| head(&format!("{case} 画面 {a} サーバー {b}"), 400))
    };
    let bad: Vec<String> = cases.iter().zip(screen).filter_map(odd).collect();
    t.none(&format!("サーバーの式が画面と同じ答え（{}件）", cases.len()), &bad, 5);

    // 計算列の引き方（表示名・ほかの式の列を1段たどる・自分は空）は試験表 `formula`（`calc_columns`・`calc_run`）が見る
    let names = eval("static/js/list/list-formula.js", "WL.formula.sigs.map(x=>x[0])", &json!(null));
    let screen: BTreeSet<&str> = names.as_array().expect("関数").iter().filter_map(Value::as_str).filter(|n| !["if", "and", "or", "not"].contains(n)).collect();
    let server: BTreeSet<&str> = FUNCS.iter().copied().filter(|n| *n != "_").collect(); // `_` は演算子の内側の名前
    let differ: Vec<String> = screen.symmetric_difference(&server).map(|n| n.to_string()).collect();
    t.none("画面とサーバーの関数の顔ぶれが同じ（足したら両方へ）", &differ, 10);
}
