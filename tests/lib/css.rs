//! CSS を「規則の並び」として読む（見張り `test_csslint` のための小さな読み手）。

use crate::kit::Src;

/// 宣言1つ（`prop: value`）。値の空白は1つにそろえる。
pub struct Decl {
    pub prop: String,
    pub value: String,
}

/// 規則1つ（`sel{…}`）。`within` は外側から並べた `@layer`・`@media` など。
pub struct Rule {
    pub within: Vec<String>,
    pub sel: String,
    pub decls: Vec<Decl>,
}

impl Rule {
    pub fn is_in(&self, at: &str) -> bool {
        self.within.iter().any(|w| w.starts_with(at))
    }

    /// 居るレイヤ（いちばん内側）。レイヤの外なら空。
    pub fn layer(&self) -> &str {
        self.within.iter().rev().find_map(|w| w.strip_prefix("@layer")).map_or("", str::trim)
    }

    /// 報告に載せる名前（セレクタの終わりの40字）。
    pub fn tail(&self) -> String {
        let n = self.sel.chars().count();
        self.sel.chars().skip(n.saturating_sub(40)).collect()
    }
}

/// 1枚の CSS。
pub struct Sheet {
    pub name: String,
    pub raw: String,
    /// コメントを空白へ落とした字（行番号は変わらない）
    pub bare: String,
    pub rules: Vec<Rule>,
    /// いちばん外側に書いてある物の頭（`@layer base`・`.x`・`@import …`）
    pub top: Vec<String>,
}

/// コメントを空白へ。改行は残す。
fn without_comments(raw: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(raw.len()), raw);
    while let Some(a) = rest.find("/*") {
        let end = rest[a + 2..].find("*/").map_or(rest.len(), |b| a + 2 + b + 2);
        out += &rest[..a];
        out.extend(rest[a..end].chars().map(|c| if c == '\n' { c } else { ' ' }));
        rest = &rest[end..];
    }
    out + rest
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Sheet {
    pub fn new(src: &Src) -> Sheet {
        let bare = without_comments(&src.text);
        let mut sheet = Sheet { name: src.name().into(), raw: src.text.clone(), bare: String::new(), rules: vec![], top: vec![] };
        let mut open: Vec<Rule> = vec![];
        let (mut buf, mut quote, mut deep) = (String::new(), None, 0);
        for c in bare.chars() {
            let inside = quote.is_some() || deep > 0;
            match c {
                '"' | '\'' if quote == Some(c) => quote = None,
                '"' | '\'' if quote.is_none() => quote = Some(c),
                '(' if quote.is_none() => deep += 1,
                ')' if quote.is_none() => deep -= 1,
                _ => {}
            }
            match c {
                '{' if !inside => {
                    let sel = one_line(&std::mem::take(&mut buf));
                    if open.is_empty() {
                        sheet.top.push(sel.clone());
                    }
                    let within = open.last().map_or(vec![], |o| [&o.within[..], std::slice::from_ref(&o.sel)].concat());
                    open.push(Rule { within, sel, decls: vec![] });
                }
                ';' | '}' if !inside => {
                    let text = one_line(&std::mem::take(&mut buf));
                    match (open.last_mut(), text.split_once(':')) {
                        (Some(o), Some((p, v))) => o.decls.push(Decl { prop: p.trim().into(), value: v.trim().into() }),
                        (None, _) if !text.is_empty() => sheet.top.push(text),
                        _ => {}
                    }
                    if c == '}' {
                        sheet.rules.extend(open.pop());
                    }
                }
                _ => buf.push(c),
            }
        }
        sheet.bare = bare;
        sheet
    }

    /// 欠陥を注いで確かめるための1枚（ファイルに書かない・§9.504）。
    pub fn probe(text: &str) -> Sheet {
        Sheet::new(&Src::probe(text))
    }

    /// 宣言を規則つきで。
    pub fn decls(&self) -> impl Iterator<Item = (&Rule, &Decl)> {
        self.rules.iter().flat_map(|r| r.decls.iter().map(move |d| (r, d)))
    }

    /// 条件に当たる行（`字` は生の行か、コメントを外した行）。
    pub fn lines(&self, text: &str, bad: impl Fn(&str) -> bool) -> Vec<String> {
        let hit = text.split('\n').enumerate().filter(|(_, l)| bad(l));
        hit.map(|(i, _)| format!("{}:{} {}", self.name, i + 1, crate::kit::head(self.raw.split('\n').nth(i).unwrap_or("").trim(), 70)))
            .collect()
    }
}
