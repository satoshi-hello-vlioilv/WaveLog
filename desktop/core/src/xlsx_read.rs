//! Excel（.xlsx）を読む（`backend/xlsx_io.py` の `read_sheet()` の写し・§9.747）。**追加のライブラリを使わない**
//! （zip は `flate2` の inflate・XML は自前の小さな読み手）。ロールマスタの取り込みが使う。
//!
//! 読み方の決めごと（Python と同じ）:
//!   * **Excel が吐く形をそのまま受ける**: 文字列は共有文字列（`t="s"`）・`inlineStr`・数式の結果（`str`）のどれでも来る
//!   * **空セルは要素ごと省かれる**ので、座標（`r="D4"`）から列位置を戻す（戻さないと値が1つ左へずれる）
//!   * 1枚目のシートは `sheet1.xml` と決め打ちしない（`workbook.xml` の並び → rels → 実体）
//!   * 値は**すべて文字列**（型を決めるのは呼ぶ側）。壊れたファイルは例外でなく**理由**で断る

use flate2::read::DeflateDecoder;
use std::collections::BTreeMap;
use std::io::Read;

/// 読めなかった理由（人に見せる字）。
#[derive(Debug, PartialEq, Eq)]
pub struct Error(pub String);

/// 読んだブック（1枚目のシートだけ）。
#[derive(Debug, PartialEq)]
pub struct Sheet {
    pub sheet: String,
    pub rows: Vec<Vec<String>>,
}

fn err<T>(m: &str) -> Result<T, Error> {
    Err(Error(m.to_string()))
}

// ---------------------------------------------------------------- zip

fn le16(b: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize)
}

fn le32(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize)
}

struct Entry {
    name: String,
    method: usize,
    size: usize,
    offset: usize,
}

/// 中央ディレクトリを読む。zip として読めなければ `None`。
fn entries(b: &[u8]) -> Option<Vec<Entry>> {
    // 末尾から終端レコード（PK\x05\x06）を探す（コメントがあっても 65535＋22 バイト以内）
    let from = b.len().saturating_sub(65_557);
    let eocd = (from..b.len().checked_sub(22)? + 1).rev().find(|&i| b[i..].starts_with(&[0x50, 0x4b, 0x05, 0x06]))?;
    let count = le16(b, eocd + 10)?;
    let mut at = le32(b, eocd + 16)?;
    let mut out = Vec::new();
    for _ in 0..count {
        if !b.get(at..)?.starts_with(&[0x50, 0x4b, 0x01, 0x02]) {
            return None;
        }
        let (method, size) = (le16(b, at + 10)?, le32(b, at + 20)?);
        let (n, x, c) = (le16(b, at + 28)?, le16(b, at + 30)?, le16(b, at + 32)?);
        let offset = le32(b, at + 42)?;
        let name = String::from_utf8_lossy(b.get(at + 46..at + 46 + n)?).to_string();
        out.push(Entry { name, method, size, offset });
        at += 46 + n + x + c;
    }
    Some(out)
}

fn read_entry(b: &[u8], e: &Entry) -> Option<Vec<u8>> {
    let at = e.offset;
    if !b.get(at..)?.starts_with(&[0x50, 0x4b, 0x03, 0x04]) {
        return None;
    }
    let start = at + 30 + le16(b, at + 26)? + le16(b, at + 28)?;
    let raw = b.get(start..start + e.size)?;
    match e.method {
        0 => Some(raw.to_vec()),
        8 => {
            let mut out = Vec::new();
            DeflateDecoder::new(raw).read_to_end(&mut out).ok()?;
            Some(out)
        }
        _ => None,
    }
}

// ---------------------------------------------------------------- XML（要素の木だけ・名前の前置きは捨てる）

#[derive(Debug, Default)]
struct El {
    name: String,
    attrs: Vec<(String, String)>,
    kids: Vec<El>,
    /// 最初の子の前の字（Python の `Element.text`）
    text: String,
}

impl El {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
    /// `r:id` のように前置きが付く属性（前置きは何でもよい）。
    fn prefixed(&self, local: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k.split_once(':').is_some_and(|(_, l)| l == local)).map(|(_, v)| v.as_str())
    }
    fn child(&self, name: &str) -> Option<&El> {
        self.kids.iter().find(|k| k.name == name)
    }
    /// 子孫から `name` を文書の順に集める（`Element.iter()`）。
    fn iter<'a>(&'a self, name: &str, out: &mut Vec<&'a El>) {
        for k in &self.kids {
            if k.name == name {
                out.push(k);
            }
            k.iter(name, out);
        }
    }
    /// `''.join(t.text or '' for t in el.iter('t'))`
    fn texts(&self) -> String {
        let mut ts = Vec::new();
        self.iter("t", &mut ts);
        ts.iter().map(|t| t.text.as_str()).collect()
    }
}

fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, l)| l)
}

fn unescape(s: &str) -> Option<String> {
    if !s.contains('&') {
        return Some(s.to_string());
    }
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        let end = tail.find(';')?;
        let ent = &tail[..end];
        match ent {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ => {
                let n = ent
                    .strip_prefix("#x")
                    .or_else(|| ent.strip_prefix("#X"))
                    .map(|h| u32::from_str_radix(h, 16))
                    .or_else(|| ent.strip_prefix('#').map(|d| d.parse::<u32>()))?;
                out.push(char::from_u32(n.ok()?)?);
            }
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

fn attrs_of(s: &str) -> Option<Vec<(String, String)>> {
    let mut out = Vec::new();
    let mut rest = s.trim();
    while !rest.is_empty() {
        let eq = rest.find('=')?;
        let key = rest[..eq].trim().to_string();
        let after = rest[eq + 1..].trim_start();
        let q = after.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let body = &after[1..];
        let close = body.find(q)?;
        out.push((key, unescape(&body[..close])?));
        rest = body[close + 1..].trim_start();
    }
    Some(out)
}

/// 文書を木にする。壊れていれば `None`。
fn parse(xml: &str) -> Option<El> {
    let mut stack: Vec<El> = vec![El::default()];
    let mut i = 0;
    let b = xml.as_bytes();
    while i < b.len() {
        if b[i] != b'<' {
            let end = xml[i..].find('<').map_or(b.len(), |n| i + n);
            let text = unescape(&xml[i..end])?;
            let top = stack.last_mut()?;
            if top.kids.is_empty() {
                top.text.push_str(&text);
            }
            i = end;
            continue;
        }
        let rest = &xml[i..];
        if rest.starts_with("<?") {
            i += rest.find("?>")? + 2;
        } else if rest.starts_with("<!--") {
            i += rest.find("-->")? + 3;
        } else if rest.starts_with("<![CDATA[") {
            let end = rest.find("]]>")?;
            let top = stack.last_mut()?;
            if top.kids.is_empty() {
                top.text.push_str(&rest[9..end]);
            }
            i += end + 3;
        } else if rest.starts_with("<!") {
            i += rest.find('>')? + 1;
        } else if let Some(r) = rest.strip_prefix("</") {
            let end = r.find('>')?;
            let done = stack.pop()?;
            if stack.is_empty() || done.name != local(r[..end].trim()) {
                return None;
            }
            stack.last_mut()?.kids.push(done);
            i += end + 3;
        } else {
            let end = rest.find('>')?;
            let inner = &rest[1..end];
            let (inner, empty) = inner.strip_suffix('/').map_or((inner, false), |s| (s, true));
            let (name, attrs) = inner.split_once(|c: char| c.is_whitespace()).map_or((inner, ""), |(n, a)| (n, a));
            let el = El { name: local(name).to_string(), attrs: attrs_of(attrs)?, ..El::default() };
            if empty {
                stack.last_mut()?.kids.push(el);
            } else {
                stack.push(el);
            }
            i += end + 1;
        }
    }
    if stack.len() != 1 {
        return None;
    }
    stack.pop()?.kids.into_iter().next()
}

// ---------------------------------------------------------------- シート

/// `'C5'` → 3（座標が読めなければ `None`）。
fn col_index(r: &str) -> Option<usize> {
    let letters: String = r.chars().take_while(char::is_ascii_alphabetic).collect();
    if letters.is_empty() {
        return None;
    }
    Some(letters.to_ascii_uppercase().bytes().fold(0, |n, c| n * 26 + (c - b'@') as usize))
}

const BAD_ZIP: &str =
    "Excelのファイル（.xlsx）として読めません。古い形式（.xls）やCSVは、Excelで「.xlsx」として保存し直してから取り込んでください。";
const BAD_BOOK: &str = "Excelのファイルとして読めません（中身が壊れています）。";

/// 1枚目のシートの実体パスと名前。`sheet1.xml` と決め打ちしない。
fn first_sheet(z: &BTreeMap<String, Vec<u8>>, wb: &El) -> Option<(String, String)> {
    let first = wb.child("sheets")?.kids.first()?;
    let rid = first.prefixed("id");
    let title = first.attr("name").unwrap_or("").to_string();
    let mut target = None;
    if let Some(rels) = z.get("xl/_rels/workbook.xml.rels") {
        let rels = parse(&String::from_utf8_lossy(rels))?;
        target = rels
            .kids
            .iter()
            .find(|r| r.attr("Id") == rid && rid.is_some())
            .and_then(|r| r.attr("Target"))
            .filter(|t| !t.is_empty())
            .map(str::to_string);
    }
    let target = target.unwrap_or_else(|| "worksheets/sheet1.xml".to_string());
    let part = if target.starts_with('/') {
        target.trim_start_matches('/').to_string()
    } else {
        format!("xl/{}", target.trim_start_matches(['.', '/']))
    };
    z.contains_key(&part).then_some((part, title))
}

/// 1枚目のシートを読む（行は最大 `max_rows`・Python の 20000 と同じ）。
pub fn read_sheet(data: &[u8], max_rows: usize) -> Result<Sheet, Error> {
    if data.is_empty() {
        return err("ファイルが空です。");
    }
    let Some(list) = entries(data) else { return err(BAD_ZIP) };
    // 要る部品だけ読み出す（壊れた部品は後で理由にする）
    let mut z: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for e in &list {
        if e.name == "xl/workbook.xml"
            || e.name == "xl/_rels/workbook.xml.rels"
            || e.name == "xl/sharedStrings.xml"
            || e.name.starts_with("xl/worksheets/")
        {
            if let Some(bytes) = read_entry(data, e) {
                z.insert(e.name.clone(), bytes);
            }
        }
    }
    let Some(wb) = z.get("xl/workbook.xml") else { return err("シートが1枚も見つかりません。") };
    let Some(wb) = parse(&String::from_utf8_lossy(wb)) else { return err(BAD_BOOK) };
    if wb.child("sheets").is_none_or(|s| s.kids.is_empty()) {
        return err("シートが1枚も見つかりません。");
    }
    let Some(hit) = first_sheet(&z, &wb) else { return err("シートが1枚も見つかりません。") };
    let (part, title) = hit;
    // 共有文字列が壊れていても数値は読める（空にして続ける）
    let mut shared: Vec<String> = Vec::new();
    if let Some(ss) = z.get("xl/sharedStrings.xml").and_then(|b| parse(&String::from_utf8_lossy(b))) {
        shared = ss.kids.iter().map(El::texts).collect();
    }
    let Some(sh) = z.get(&part).and_then(|b| parse(&String::from_utf8_lossy(b))) else {
        return err("シートの中身が読めません（ファイルが壊れています）。");
    };
    let mut rows = Vec::new();
    let mut found = Vec::new();
    sh.iter("row", &mut found);
    for row in found {
        let mut cells: BTreeMap<usize, String> = BTreeMap::new();
        for c in row.kids.iter().filter(|k| k.name == "c") {
            // 座標が無いブックは出てきた順に詰める（座標つきの行と混ざらない）
            let ci = c.attr("r").and_then(col_index).unwrap_or(cells.len() + 1);
            let v = c.child("v").map(|v| v.text.as_str());
            let val = match c.attr("t") {
                Some("s") => v
                    .and_then(|t| t.parse::<i64>().ok())
                    .filter(|i| *i >= 0)
                    .and_then(|i| shared.get(i as usize).cloned())
                    .unwrap_or_default(),
                Some("inlineStr") => c.child("is").map(El::texts).unwrap_or_default(),
                _ => v.unwrap_or("").to_string(),
            };
            cells.insert(ci, val);
        }
        let Some(width) = cells.keys().next_back().copied() else { continue };
        rows.push((1..=width).map(|i| cells.get(&i).cloned().unwrap_or_default()).collect());
        if rows.len() >= max_rows {
            break;
        }
    }
    Ok(Sheet { sheet: title, rows })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xlsx::zip;

    fn book(sheet_part: &str, sheet_xml: &str, shared: Option<&str>) -> Vec<u8> {
        let wb = "<workbook xmlns=\"x\" xmlns:r=\"y\"><sheets><sheet name=\"シートＸ\" sheetId=\"7\" r:id=\"rId9\"/></sheets></workbook>";
        let rels = format!(
            "<Relationships><Relationship Id=\"rId9\" Type=\"t\" Target=\"{}\"/></Relationships>",
            sheet_part.trim_start_matches("xl/")
        );
        let mut e: Vec<(&str, Vec<u8>)> = vec![
            ("xl/workbook.xml", wb.as_bytes().to_vec()),
            ("xl/_rels/workbook.xml.rels", rels.into_bytes()),
            (sheet_part, sheet_xml.as_bytes().to_vec()),
        ];
        if let Some(s) = shared {
            e.push(("xl/sharedStrings.xml", s.as_bytes().to_vec()));
        }
        zip(&e).unwrap()
    }

    #[test]
    fn excel_の形を読む_共有文字列_空セル省略_行番号の飛び() {
        let sheet = "<worksheet xmlns=\"x\"><sheetData>\
            <row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"C1\" t=\"s\"><v>1</v></c></row>\
            <row r=\"4\"><c r=\"B4\"><v>300.5</v></c><c r=\"D4\" t=\"inlineStr\"><is><t>007</t></is></c></row>\
            <row r=\"9\"></row></sheetData></worksheet>";
        let ss = "<sst><si><t>設備名</t></si><si><r><t>ロール</t></r><r><t>名</t></r></si></sst>";
        let got = read_sheet(&book("xl/worksheets/mySheet.xml", sheet, Some(ss)), 20000).unwrap();
        assert_eq!(got.sheet, "シートＸ");
        assert_eq!(got.rows, vec![vec!["設備名", "", "ロール名"], vec!["", "300.5", "", "007"]]);
    }

    #[test]
    fn 自分の書いたファイルも読める() {
        let header = [serde_json::json!("設備名"), serde_json::json!("本数")];
        let rows = vec![vec![serde_json::json!("A"), serde_json::json!(3)], vec![serde_json::json!("007"), serde_json::json!("")]];
        let bytes = crate::xlsx::write_sheet(&header, &rows, None, "ロール").unwrap();
        let got = read_sheet(&bytes, 20000).unwrap();
        assert_eq!(got.rows, vec![vec!["設備名", "本数"], vec!["A", "3"], vec!["007"]]);
        // 末尾の空セルは書かない（Python と同じ・幅は最後の値まで）
    }

    #[test]
    fn 壊れたファイルは理由で断る() {
        assert_eq!(read_sheet(b"", 10).unwrap_err().0, "ファイルが空です。");
        assert!(read_sheet(b"not a zip at all", 10).unwrap_err().0.contains("として読めません"));
        let broken = book("xl/worksheets/sheet1.xml", "<worksheet><sheetData>", None);
        assert!(read_sheet(&broken, 10).unwrap_err().0.contains("読めません"));
        let none = zip(&[("hello.txt", b"x".to_vec())]).unwrap();
        assert_eq!(read_sheet(&none, 10).unwrap_err().0, "シートが1枚も見つかりません。");
    }

    #[test]
    fn 字の逃がしと上限() {
        let sheet = "<worksheet><sheetData><row><c r=\"A1\" t=\"inlineStr\"><is><t>a&amp;b&lt;&#x3042;</t></is></c></row><row><c r=\"A2\"><v>1</v></c></row><row><c r=\"A3\"><v>2</v></c></row></sheetData></worksheet>";
        let got = read_sheet(&book("xl/worksheets/sheet1.xml", sheet, None), 2).unwrap();
        assert_eq!(got.rows, vec![vec!["a&b<あ"], vec!["1"]]);
    }
}
