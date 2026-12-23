//! JS の字を「動く所」だけにする（静的な網の下ごしらえ）。

#[derive(Clone, Copy, PartialEq)]
enum At {
    Code,
    Line,
    Block,
    Str(char),
    Regex,
    /// 正規表現の `[ … ]`（中の `/` では終わらない）
    Class,
}

/// 文字列の中身を残すか。
#[derive(Clone, Copy, PartialEq)]
pub enum Strings {
    Blank,
    Keep,
}

/// コメント（と、`Blank` なら文字列・正規表現の中身）を空白へ落とす。行番号は変わらない。
///
/// **説明文が規則の綴りを引用しているだけで数えない**ため（§9.286 ⑦）。
/// **正規表現リテラルを見分ける**こと（§9.328）——`/'/` の1文字を見落とすと、そこから先が「文字列の中」になって
/// 残り全部を数えなくなる（網が緩む側に壊れる）。`/` の直前の意味のある文字で割り算と見分ける。
pub fn bare(src: &str, strings: Strings) -> String {
    let keep = strings == Strings::Keep;
    let blank = |c: char| if c == '\n' { '\n' } else { ' ' };
    let mut out = String::with_capacity(src.len());
    let (mut at, mut prev) = (At::Code, None::<char>);
    let mut it = src.chars().peekable();
    while let Some(c) = it.next() {
        let next = it.peek().copied();
        match at {
            At::Code if c == '/' && matches!(next, Some('*' | '/')) => {
                at = if it.next() == Some('*') { At::Block } else { At::Line };
                out.push_str("  ");
            }
            At::Code => {
                if c == '/' && prev.is_none_or(|p| "(,=:[!&|?{};+-*%~^<>".contains(p)) {
                    at = At::Regex;
                } else if matches!(c, '\'' | '"' | '`') {
                    at = At::Str(c);
                }
                out.push(c);
                if !c.is_whitespace() {
                    prev = Some(c);
                }
            }
            At::Block => {
                if c == '*' && next == Some('/') {
                    it.next();
                    at = At::Code;
                    out.push(' ');
                }
                out.push(blank(c));
            }
            At::Line => {
                if c == '\n' {
                    at = At::Code;
                }
                out.push(blank(c));
            }
            At::Str(_) | At::Regex | At::Class if c == '\\' => {
                out.push(if keep { c } else { ' ' });
                if let Some(e) = it.next() {
                    out.push(if keep { e } else { blank(e) });
                }
            }
            At::Str(q) if c == q => {
                (at, prev) = (At::Code, Some(c));
                out.push(c);
            }
            // 改行を跨ぐ正規表現は無い＝割り算だった
            At::Regex | At::Class if c == '\n' => {
                at = At::Code;
                out.push(c);
            }
            At::Regex if c == '/' => {
                (at, prev) = (At::Code, Some(c));
                out.push(c);
            }
            At::Str(_) | At::Regex | At::Class => {
                at = match (at, c) {
                    (At::Regex, '[') => At::Class,
                    (At::Class, ']') => At::Regex,
                    _ => at,
                };
                out.push(if keep { c } else { blank(c) });
            }
        }
    }
    out
}

/// `name(…)` の呼び出し1つずつの（行番号, 引数の字）。括弧の深さで終わりを決める。関数の定義・`x.name(` は除く。
pub fn calls<'a>(text: &'a str, name: &str) -> Vec<(usize, &'a str)> {
    let args = |from: usize| {
        let mut depth = 1;
        for (i, c) in text[from..].char_indices() {
            depth += match c {
                '(' => 1,
                ')' => -1,
                _ => 0,
            };
            if depth == 0 {
                return &text[from..from + i];
            }
        }
        &text[from..]
    };
    let alone = |at: usize| {
        let before = &text[..at];
        !before.ends_with("function ") && !before.ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '.')
    };
    let open = format!("{name}(");
    text.match_indices(&open).filter(|(at, _)| alone(*at)).map(|(at, _)| (crate::kit::line_at(text, at), args(at + open.len()))).collect()
}
