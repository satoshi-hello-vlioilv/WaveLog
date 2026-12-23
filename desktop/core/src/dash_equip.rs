//! ダッシュボードの設備の見分け方（§9.628・§9.796）。
//!
//! - `Matcher` … 列の値 → 設備名。「そのまま」（知っている設備名と NFKC・大文字で同じなら、その書き方へ）と「前方一致」
//!   （値が設備名で始まる物・長い名前が先。仕掛の 残仕掛設備ｺｰｽ「CR1 L-1 LS3」の先頭が次の設備）。どれにも当たらない値は最初の空白まで
//! - `Groups` … 設備のまとめ（まとまりごとに合算）。書いた設備 → 名前の決まり（で始まる・で終わる・を含む・と同じ・正規表現）の順
//! - 設備グループマスタの行の決まり（掃除・決まりを 1 行 1 つの字で読み書き・まとめ方ごとの並び）

use crate::pyish::{py_dumps_ordered, py_int_str, py_str, py_str_or_empty, py_strip, take_chars};
use crate::safe_regex;
use crate::textnorm::normalize_equipment_name;
use fancy_regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

/// 設備名を比べる形。
pub fn norm(s: &str) -> String {
    normalize_equipment_name(&json!(s))
}

// ---------------------------------------------------------------- 列の値 → 設備名
/// 列の値から設備名を見分ける係。
#[derive(Debug, Clone)]
pub struct Matcher {
    prefix: bool,
    names: Vec<(String, String)>,
}

impl Matcher {
    pub fn new(names: &[String], mode: &str) -> Matcher {
        let mut all: Vec<String> = names.iter().map(|n| py_strip(n).to_string()).collect();
        all.sort_by_key(|n| std::cmp::Reverse(norm(n).chars().count()));
        let mut seen = HashSet::new();
        let names = all.into_iter().map(|n| (norm(&n), n)).filter(|(k, _)| !k.is_empty() && seen.insert(k.clone())).collect();
        Matcher { prefix: mode == "前方一致", names }
    }

    pub fn name(&self, value: &Value) -> String {
        let raw = if value.is_null() { String::new() } else { py_str(value) };
        let v = py_strip(&raw);
        if v.is_empty() {
            return String::new();
        }
        let k = norm(v);
        let hit = self.names.iter().find(|(n, _)| if self.prefix { k.starts_with(n) } else { *n == k });
        match hit {
            Some((_, n)) => n.clone(),
            None if self.prefix => v.split(crate::pyish::is_py_space).next().unwrap_or("").to_string(),
            None => v.to_string(),
        }
    }
}

// ---------------------------------------------------------------- 名前の決まり
/// 比べ方の語彙（この並びで断りの字にも出る）。
pub const RULE_OPS: &[(&str, &str)] =
    &[("prefix", "で始まる"), ("suffix", "で終わる"), ("contains", "を含む"), ("equals", "と同じ"), ("regex", "に当たる（正規表現）")];

fn op_word(op: &str) -> Option<&'static str> {
    RULE_OPS.iter().find(|(k, _)| *k == op).map(|(_, w)| *w)
}

enum Rule {
    Prefix(String),
    Suffix(String),
    Contains(String),
    Equals(String),
    Pattern(Box<Regex>),
}

/// 設備グループの決まり（どれか 1 つに当たれば入る）。
#[derive(Default)]
pub struct Rules(Vec<Rule>);

fn pattern(v: &str) -> Result<Regex, String> {
    Regex::new(&format!("(?i){v}")).map_err(|e| e.to_string())
}

impl Rules {
    /// [{op, value}] → 決まり。読めない正規表現・空の値は当たらない。
    pub fn new(rules: &Value) -> Rules {
        let mut out = Vec::new();
        for r in rules.as_array().into_iter().flatten() {
            let get = |k: &str| r.get(k).map(py_str_or_empty).unwrap_or_default();
            let (op, value) = (get("op"), get("value"));
            let v = py_strip(&value);
            if v.is_empty() || op_word(&op).is_none() {
                continue;
            }
            let n = norm(v);
            out.push(match op.as_str() {
                "prefix" => Rule::Prefix(n),
                "suffix" => Rule::Suffix(n),
                "contains" => Rule::Contains(n),
                "equals" => Rule::Equals(n),
                _ => match pattern(v) {
                    Ok(rx) if safe_regex::risk(v).is_empty() => Rule::Pattern(Box::new(rx)),
                    _ => continue,
                },
            });
        }
        Rules(out)
    }

    /// 設備名（`norm()` 済み）がどれかに当たるか。
    pub fn hit(&self, k: &str) -> bool {
        self.0.iter().any(|r| match r {
            Rule::Prefix(v) => k.starts_with(v.as_str()),
            Rule::Suffix(v) => k.ends_with(v.as_str()),
            Rule::Contains(v) => k.contains(v.as_str()),
            Rule::Equals(v) => k == v,
            Rule::Pattern(rx) => rx.is_match(k).unwrap_or(false),
        })
    }
}

// ---------------------------------------------------------------- 設備のまとめ
pub const OTHER_EQUIP: &str = "その他の設備";

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

/// 設備のまとめ。rest … どのまとまりにも入らない設備: keep（その設備のまま）・other（合算）・hide（数えない）。
pub struct Groups {
    names: Vec<String>,
    members: HashMap<String, usize>,
    rules: Vec<(usize, Rules, HashSet<String>)>,
    rest: String,
    other: String,
}

impl Groups {
    pub fn new(groups: &Value, rest: &str, other: &str) -> Groups {
        let rest = if matches!(rest, "keep" | "other" | "hide") { rest } else { "keep" }.to_string();
        let other = Some(py_strip(other)).filter(|s| !s.is_empty()).unwrap_or(OTHER_EQUIP).to_string();
        let mut out = Groups { names: Vec::new(), members: HashMap::new(), rules: Vec::new(), rest, other };
        for g in list(groups) {
            let name = py_strip(&py_str_or_empty(&g["name"])).to_string();
            if name.is_empty() {
                continue;
            }
            let at = out.names.iter().position(|n| *n == name).unwrap_or_else(|| {
                out.names.push(name);
                out.names.len() - 1
            });
            for m in list(&g["members"]) {
                out.members.entry(normalize_equipment_name(m)).or_insert(at);
            }
            if !list(&g["rules"]).is_empty() {
                out.rules.push((at, Rules::new(&g["rules"]), list(&g["except"]).iter().map(normalize_equipment_name).collect()));
            }
        }
        out
    }

    /// パネルのまとめ {groups, rest, other} から。
    pub fn of(v: &Value) -> Groups {
        Groups::new(&v["groups"], v["rest"].as_str().unwrap_or(""), &py_str_or_empty(&v["other"]))
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    pub fn hides(&self) -> bool {
        self.rest == "hide"
    }

    fn group_of(&self, name: &str) -> Option<usize> {
        let k = norm(name);
        self.members.get(&k).copied().or_else(|| self.rules.iter().find(|(_, t, ex)| !ex.contains(&k) && t.hit(&k)).map(|(at, _, _)| *at))
    }

    /// 設備名 → (まとまりの名前, 並び〈まとまりの番号。入らない設備は None〉)。
    pub fn place(&self, name: &str) -> (String, Option<usize>) {
        if let Some(at) = self.group_of(name) {
            return (self.names[at].clone(), Some(at));
        }
        if self.rest == "other" {
            return (self.other.clone(), Some(self.names.iter().position(|n| *n == self.other).unwrap_or(self.names.len())));
        }
        (name.to_string(), None)
    }

    pub fn keeps(&self, name: &str) -> bool {
        !self.hides() || self.group_of(name).is_some()
    }
}

// ---------------------------------------------------------------- 設備グループマスタの行
const NAME_MAX: usize = 40;
const MAX_RULES: usize = 12;
const SET_DEFAULT: &str = "グループ";
static EQ_SPLIT: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new("[,、，\n]+").expect("区切りの型"));

/// 設備（カンマ区切りの字・並び）→ 設備名の並び（同じ名前は 1 つ）。
pub fn equipment_list(v: &Value) -> Vec<String> {
    let items: Vec<String> = match v {
        Value::Array(a) => a.iter().map(py_str_or_empty).collect(),
        _ => EQ_SPLIT.split(&py_str_or_empty(v)).map(str::to_string).collect(),
    };
    let mut seen = HashSet::new();
    items.iter().map(|x| py_strip(x)).filter(|s| !s.is_empty() && seen.insert(norm(s))).map(str::to_string).collect()
}

/// 画面から来た値（name・set・equipment・rules／rulesText・except・order・note）→ マスタの行。partial は直すとき（来た物だけ）。
pub fn clean_row(data: &Map<String, Value>, partial: bool) -> Result<Map<String, Value>, String> {
    let stripped = |k: &str| data.get(k).map(py_str_or_empty).map(|s| py_strip(&s).to_string()).unwrap_or_default();
    let has = |k: &str| !partial || data.contains_key(k);
    let mut out = Map::new();
    if has("name") {
        let name = stripped("name");
        if name.is_empty() {
            return Err("グループの名称を入れてください。".into());
        }
        out.insert("名称".into(), json!(take_chars(&name, NAME_MAX)));
    }
    if has("set") {
        let set = Some(stripped("set")).filter(|s| !s.is_empty()).unwrap_or_else(|| SET_DEFAULT.to_string());
        out.insert("まとめ方".into(), json!(take_chars(&set, NAME_MAX)));
    }
    if has("equipment") || has("rules") || has("rulesText") {
        let eq = equipment_list(data.get("equipment").unwrap_or(&Value::Null));
        if eq.iter().any(|x| x == "*") {
            return Err("グループに「すべての設備」は入れられません。入れる設備を選ぶか、名前の決まりを書いてください。".into());
        }
        let rules = clean_rules(&match data.get("rulesText") {
            Some(t) => parse_rules_text(t)?,
            None => data.get("rules").cloned().unwrap_or(Value::Null),
        })?;
        if eq.is_empty() && rules.is_empty() {
            return Err("グループに入れる設備を 1 つ以上選ぶか、設備の名前の決まり（ルール）を 1 つ以上入れてください。".into());
        }
        out.insert("設備".into(), json!(eq.join(",")));
        out.insert("ルール".into(), json!(rules_json(&rules, &equipment_list(data.get("except").unwrap_or(&Value::Null)))));
    }
    if let Some(o) = data.get("order") {
        out.insert("表示順".into(), json!(int_of(o).map(|n| n.to_string()).unwrap_or_default()));
    }
    if has("note") {
        out.insert("備考".into(), json!(take_chars(&stripped("note"), 200)));
    }
    Ok(out)
}

fn rules_json(rules: &[Value], except: &[String]) -> String {
    if rules.is_empty() {
        return String::new();
    }
    let mut d = json!({"rules": rules});
    if !except.is_empty() {
        d["except"] = json!(except);
    }
    py_dumps_ordered(&d)
}

fn int_of(v: &Value) -> Option<i64> {
    match v {
        Value::Bool(b) => Some(i64::from(*b)),
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f.trunc() as i64)),
        Value::String(s) => py_int_str(s),
        _ => None,
    }
}

/// 画面から来た決まり → [{op, value}]（知らない比べ方・空の値は外す。正規表現は読めなければ断る）。
pub fn clean_rules(v: &Value) -> Result<Vec<Value>, String> {
    let mut out: Vec<Value> = Vec::new();
    for r in list(v).iter().take(MAX_RULES) {
        let Some(op) = r.get("op").and_then(Value::as_str).filter(|o| op_word(o).is_some()) else { continue };
        let val = take_chars(py_strip(&r.get("value").map(py_str_or_empty).unwrap_or_default()), 80);
        if val.is_empty() {
            continue;
        }
        if op == "regex" {
            let risk = safe_regex::risk(&val);
            if !risk.is_empty() {
                return Err(format!("正規表現「{val}」は使えません（{risk}）。"));
            }
            if let Err(e) = pattern(&val) {
                return Err(format!("正規表現「{val}」が読めません（{e}）。"));
            }
        }
        let x = json!({"op": op, "value": val});
        if !out.contains(&x) {
            out.push(x);
        }
    }
    Ok(out)
}

/// 決まり → 1 行に 1 つの字（「L- で始まる」）。マスタ管理の画面の欄が読み書きする形。
pub fn rules_text(rules: &[Value]) -> String {
    let one = |r: &Value| op_word(r["op"].as_str()?).map(|w| format!("{} {w}", py_str(&r["value"])));
    rules.iter().filter_map(one).collect::<Vec<_>>().join("\n")
}

/// `rules_text()` の字 → [{op, value}]。行の終わりが比べ方の言葉でない行は、どう比べるか分からないので断る。
pub fn parse_rules_text(text: &Value) -> Result<Value, String> {
    let mut words = RULE_OPS.to_vec();
    words.sort_by_key(|(_, w)| std::cmp::Reverse(w.chars().count()));
    let mut out = Vec::new();
    let all = py_str_or_empty(text);
    for line in all.split(['\n', '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}', '\u{2029}']).map(py_strip) {
        if line.is_empty() {
            continue;
        }
        let hit = words.iter().find_map(|(op, w)| line.strip_suffix(w).map(|v| (op, py_strip(v))));
        let Some((op, v)) = hit.filter(|(_, v)| !v.is_empty()) else {
            let all: Vec<&str> = RULE_OPS.iter().map(|(_, w)| *w).collect();
            return Err(format!(
                "決まり「{line}」の比べ方が読めません。行の終わりに「{}」のどれかを書いてください（例: L- で始まる）。",
                all.join("」「")
            ));
        };
        out.push(json!({"op": op, "value": v}));
    }
    Ok(Value::Array(out))
}

/// マスタの行 → (決まり, 除く設備)。無い・壊れていれば空。
fn rules_of(row: &Value) -> (Vec<Value>, Vec<String>) {
    let d: Value = row["ルール"].as_str().and_then(|s| serde_json::from_str(s).ok()).unwrap_or(Value::Null);
    let rules = clean_rules(&d["rules"]).unwrap_or_default();
    let except = if rules.is_empty() { Vec::new() } else { equipment_list(&d["except"]) };
    (rules, except)
}

fn order_of(row: &Value) -> i64 {
    int_of(&row["表示順"]).unwrap_or(0)
}

/// 画面へ出す形。
pub fn view(row: &Value) -> Value {
    let or = |k: &str, d: Value| if crate::pyish::truthy(&row[k]) { row[k].clone() } else { d };
    let (rules, except) = rules_of(row);
    json!({"id": row["id"], "name": or("名称", json!("")), "set": or("まとめ方", json!(SET_DEFAULT)), "equipment": equipment_list(&row["設備"]),
           "rulesText": rules_text(&rules), "rules": rules, "except": except, "order": order_of(row), "note": or("備考", json!("")),
           "rev": row.get("rev").cloned().unwrap_or(json!(1)), "updated_at": row.get("updated_at").cloned().unwrap_or(json!("")),
           "updated_by": or("updated_by", json!({}))})
}

/// 画面へ出す形の並び（表示順・ID の順）。
pub fn views(rows: &[Value]) -> Vec<Value> {
    let mut rows: Vec<&Value> = rows.iter().collect();
    rows.sort_by_key(|r| (order_of(r), int_of(&r["id"]).unwrap_or(0)));
    rows.into_iter().map(view).collect()
}

/// まとめ方の並び（表示順の最初のグループの順）→ [{name, groups: [view]}]。
pub fn sets(rows: &[Value]) -> Vec<Value> {
    let mut out: Vec<(Value, Vec<Value>)> = Vec::new();
    for v in views(rows) {
        match out.iter_mut().find(|(k, _)| *k == v["set"]) {
            Some((_, g)) => g.push(v),
            None => out.push((v["set"].clone(), vec![v])),
        }
    }
    out.into_iter().map(|(k, g)| json!({"name": k, "groups": g})).collect()
}

/// まとめ方 set_name のグループ → 数える形 [{name, members, rules?, except?}]。無ければ空。
pub fn groups_for(rows: &[Value], set_name: &Value) -> Value {
    let key = normalize_equipment_name(set_name);
    let one = |v: Value| {
        let mut g = json!({"name": v["name"], "members": v["equipment"]});
        if !list(&v["rules"]).is_empty() {
            g["rules"] = v["rules"].clone();
            g["except"] = v["except"].clone();
        }
        g
    };
    views(rows).into_iter().filter(|v| normalize_equipment_name(&v["set"]) == key).map(one).collect()
}

/// グループ（`view()` の形）に入る設備（names の中で。書いた設備＋決まりに当たる設備〈除く設備は外す〉）。
pub fn members_in(group: &Value, names: &[String]) -> Vec<String> {
    let test = Rules::new(&group["rules"]);
    let keys = |k: &str| list(&group[k]).iter().map(normalize_equipment_name).collect::<HashSet<_>>();
    let (mine, except) = (keys("equipment"), keys("except"));
    let inside = |n: &&String| {
        let k = norm(n);
        mine.contains(&k) || (!except.contains(&k) && test.hit(&k))
    };
    names.iter().filter(inside).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 共有のマスタに置く字なので、照合が終わらない形は保存の前に断る（§9.629）。
    #[test]
    fn a_nested_repeat_is_refused_before_saving() {
        let rule = |v: &str| clean_rules(&json!([{"op": "regex", "value": v}]));
        assert!(rule(r"(a+)+$").unwrap_err().contains("入れ子の繰り返し"));
        assert_eq!(rule(r"^L-\d+$").unwrap().len(), 1);
    }
}
