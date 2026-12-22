//! 一覧の Excel 出力（`POST /api/table/export-xlsx`・§9.660・計画 P3 手順B の3段目）。
//!
//! 1枚のシートだけの `.xlsx` を作る。**値は画面が見えている形で渡ってくる**（書式・読み替え・式の列は画面の答え）ので、
//! ここは「入れ物へ詰める」だけ: 数で来た値は数のセル、字は字のセル（文字の書式 `@`＝`007` を `7` にしない）。
//!
//! - 入れ物（zip）は自前で書く（`flate2` の deflate と `crc32fast` の検査値だけを借りる。書き込み時刻は固定の 1980-01-01）。
//! - シートの XML・書式・ファイル名の決め方は、消す前の Python（`backend/xlsx_io.py` の `write_sheet()`・
//!   `routes/tables.py`・werkzeug の `Content-Disposition`）と同じ答えにする。試験表 `xlsxexport`（凍結）が見張る。
//! - **壊れた本文**（JSON でない・オブジェクトでない・並びのはずが数）は、Python では 500 や HTML の 400 だった。
//!   Rust は 400 の `{error, kind}` で断る（画面は必ず正しい形で送るので、正しい本文の答えは変わらない）。
//! - 書込の関門（編集モードだけ）は通らない。読むだけ（渡された値を詰めて返すだけ）の操作なので、閲覧・スケジュール
//!   モードの端末でも出せる（Python は 403 で断っていた＝読み取りの操作を書込の関門へ掛けていた不具合）。

use crate::pyish::{is_py_space, py_float_repr, py_num_str, py_strip, truthy};
use crate::{error_reply, Ask, Reply};
use flate2::write::DeflateEncoder;
use flate2::Compression;
use serde_json::{json, Map, Value};
use std::io::Write;
use unicode_normalization::UnicodeNormalization;

const NS_MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const NS_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
/// Excel の上限。超えると Excel 自身が開けないので、書く前に断る。
pub const MAX_ROWS: usize = 1_048_576;
pub const MAX_COLS: usize = 16_384;
/// セルへ入れられる文字数（Excel の上限）。超えるとファイルごと開けないので切る（切ったことは字で残す）。
const MAX_CELL_CHARS: usize = 32_767;
const CLIP_MARK: &str = "…（長すぎるため以降を省略しました）";
const STYLE_TEXT: u8 = 1;
const STYLE_HEAD: u8 = 2;
const MIME: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
/// 画面が何も言わなかったときの名前（ファイル名・シート名）。
const DEFAULT_NAME: &str = "一覧";

fn styles_xml() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<styleSheet xmlns=\"{NS_MAIN}\">\
<fonts count=\"2\">\
<font><sz val=\"11\"/><name val=\"Calibri\"/></font>\
<font><b/><sz val=\"11\"/><name val=\"Calibri\"/></font>\
</fonts>\
<fills count=\"3\">\
<fill><patternFill patternType=\"none\"/></fill>\
<fill><patternFill patternType=\"gray125\"/></fill>\
<fill><patternFill patternType=\"solid\">\
<fgColor rgb=\"FFEDF2F7\"/><bgColor indexed=\"64\"/></patternFill></fill>\
</fills>\
<borders count=\"1\"><border/></borders>\
<cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>\
<cellXfs count=\"3\">\
<xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/>\
<xf numFmtId=\"49\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\"/>\
<xf numFmtId=\"0\" fontId=\"1\" fillId=\"2\" borderId=\"0\" xfId=\"0\" \
applyFont=\"1\" applyFill=\"1\"/>\
</cellXfs>\
<cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles>\
</styleSheet>"
    )
}

/// 1 -> A, 27 -> AA。
fn col_letter(mut n: usize) -> String {
    let mut s = Vec::new();
    while n > 0 {
        let r = (n - 1) % 26;
        n = (n - 1) / 26;
        s.push(b'A' + r as u8);
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

/// `xml.sax.saxutils.escape`（`& < >` だけ）。
fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// 制御文字（`\t`・`\n`・`\r` 以外）を落とす（XML に書けない）。
fn clean(s: &str) -> String {
    s.chars().filter(|c| !matches!(*c, '\u{0}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}')).collect()
}

/// Excel の上限まで切る。切ったことが読めるように印を付ける。
fn clip(s: &str) -> String {
    let t = clean(s);
    if t.chars().count() <= MAX_CELL_CHARS {
        return t;
    }
    let keep = MAX_CELL_CHARS - CLIP_MARK.chars().count();
    t.chars().take(keep).collect::<String>() + CLIP_MARK
}

/// セルの値。`None` は空のセル・`Num` は数のセル・`Text` は字のセル。
enum Cell {
    Empty,
    Num(String),
    Text(String),
}

/// Python の `repr(字)`。
fn py_repr_str(s: &str) -> String {
    let q = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::from(q);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == q => {
                out.push('\\');
                out.push(c)
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push(q);
    out
}

fn py_repr(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::Number(n) => py_num_str(n),
        Value::String(s) => py_repr_str(s),
        Value::Array(a) => format!("[{}]", a.iter().map(py_repr).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => {
            format!("{{{}}}", o.iter().map(|(k, x)| format!("{}: {}", py_repr_str(k), py_repr(x))).collect::<Vec<_>>().join(", "))
        }
    }
}

/// `str(値)`（入れ子は Python の `repr`）。
fn py_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => py_repr(other),
    }
}

fn cell_of(v: &Value) -> Cell {
    match v {
        Value::Null => Cell::Empty,
        Value::String(s) if s.is_empty() => Cell::Empty,
        Value::Number(n) => Cell::Num(py_num_str(n)),
        other => Cell::Text(escape(&clip(&py_text(other)))),
    }
}

fn cell_xml(ci: usize, ri: usize, v: &Value, style: u8) -> String {
    let r = format!("{}{}", col_letter(ci), ri);
    match cell_of(v) {
        Cell::Empty => String::new(),
        Cell::Num(n) => format!("<c r=\"{r}\"><v>{n}</v></c>"),
        // 字のセルには「文字」の書式（`@`）を当てる: 当てないと、利用者が Excel で直した瞬間に `007` が `7` になる。
        Cell::Text(t) => format!("<c r=\"{r}\" s=\"{style}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{t}</t></is></c>"),
    }
}

/// シート名: Excel が許さない文字（`: \ / ? * [ ]`）は `_`・前後の空白を落とし・31 文字まで。空なら `Sheet1`。
fn sheet_name(name: &str) -> String {
    let n: String = clean(name).chars().map(|c| if matches!(c, ':' | '\\' | '/' | '?' | '*' | '[' | ']') { '_' } else { c }).collect();
    let n = py_strip(&n);
    let n = if n.is_empty() { "Sheet1" } else { n };
    n.chars().take(31).collect()
}

/// 書き出しの失敗（文面はそのまま画面に出す）。
#[derive(Debug, PartialEq)]
pub struct XlsxError(pub String);

/// 部品の名前と中身（zip へ詰める前）。
pub type Parts = Vec<(&'static str, String)>;

/// 1枚のシートの6つの部品（名前と中身）。**zip へ詰める前の字**＝試験表が見る形。
pub fn parts(header: &[Value], rows: &[Vec<Value>], widths: Option<&[Option<f64>]>, name: &str) -> Result<Parts, XlsxError> {
    let ncol = header.len().max(rows.iter().map(|r| r.len()).max().unwrap_or(0)).max(1);
    if ncol > MAX_COLS {
        return Err(XlsxError(format!("列が多すぎてExcelで開けません（{ncol}列）。")));
    }
    if rows.len() + 1 > MAX_ROWS {
        return Err(XlsxError(format!("行が多すぎてExcelで開けません（{}行）。", rows.len() + 1)));
    }
    let mut body = String::new();
    body.push_str("<row r=\"1\">");
    for (i, h) in header.iter().enumerate() {
        body.push_str(&cell_xml(i + 1, 1, h, STYLE_HEAD));
    }
    body.push_str("</row>");
    for (k, r) in rows.iter().enumerate() {
        let ri = k + 2;
        body.push_str(&format!("<row r=\"{ri}\">"));
        for (i, v) in r.iter().enumerate() {
            body.push_str(&cell_xml(i + 1, ri, v, STYLE_TEXT));
        }
        body.push_str("</row>");
    }
    // 渡された並びが空でなければ `<cols>` は出す（全部が空でも `<cols></cols>` が付く＝Python と同じ）。
    let cols = match widths {
        Some(ws) if !ws.is_empty() => {
            let inner: String = ws
                .iter()
                .enumerate()
                .filter_map(|(i, w)| {
                    w.filter(|w| *w != 0.0)
                        .map(|w| format!("<col min=\"{0}\" max=\"{0}\" width=\"{1}\" customWidth=\"1\"/>", i + 1, py_float_repr(w)))
                })
                .collect();
            format!("<cols>{inner}</cols>")
        }
        _ => String::new(),
    };
    let sheet = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<worksheet xmlns=\"{NS_MAIN}\">\
<sheetViews><sheetView workbookViewId=\"0\">\
<pane ySplit=\"1\" topLeftCell=\"A2\" activePane=\"bottomLeft\" state=\"frozen\"/>\
</sheetView></sheetViews>\
{cols}<sheetData>{body}</sheetData></worksheet>"
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
<Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>\
<Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>\
</Types>"
        .to_string();
    let root_rels = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"{NS_REL}/officeDocument\" Target=\"xl/workbook.xml\"/>\
</Relationships>"
    );
    let workbook = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<workbook xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_REL}\">\
<sheets><sheet name=\"{}\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>",
        escape(&sheet_name(name))
    );
    let wb_rels = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"{NS_REL}/worksheet\" Target=\"worksheets/sheet1.xml\"/>\
<Relationship Id=\"rId2\" Type=\"{NS_REL}/styles\" Target=\"styles.xml\"/>\
</Relationships>"
    );
    Ok(vec![
        ("[Content_Types].xml", content_types),
        ("_rels/.rels", root_rels),
        ("xl/workbook.xml", workbook),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/styles.xml", styles_xml()),
        ("xl/worksheets/sheet1.xml", sheet),
    ])
}

fn le16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn le32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// 部品を zip（deflate）へ詰める。書き込み時刻は固定（1980-01-01 00:00・同じ入力は同じバイト列）。
pub fn zip(entries: &[(&str, Vec<u8>)]) -> Result<Vec<u8>, XlsxError> {
    const DATE: u16 = (1 << 5) | 1; // 1980-01-01
    let too_big = || XlsxError("大きすぎて Excel のファイルにできません。絞り込んでから出してください。".into());
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    for (name, data) in entries {
        let crc = crc32fast::hash(data);
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(data).map_err(|_| too_big())?;
        let packed = enc.finish().map_err(|_| too_big())?;
        let (csize, usize_) = (u32::try_from(packed.len()).map_err(|_| too_big())?, u32::try_from(data.len()).map_err(|_| too_big())?);
        let offset = u32::try_from(out.len()).map_err(|_| too_big())?;
        let nb = name.as_bytes();
        // ローカルヘッダ
        le32(&mut out, 0x0403_4b50);
        le16(&mut out, 20);
        le16(&mut out, 0);
        le16(&mut out, 8);
        le16(&mut out, 0);
        le16(&mut out, DATE);
        le32(&mut out, crc);
        le32(&mut out, csize);
        le32(&mut out, usize_);
        le16(&mut out, nb.len() as u16);
        le16(&mut out, 0);
        out.extend_from_slice(nb);
        out.extend_from_slice(&packed);
        // 中央ディレクトリ
        le32(&mut central, 0x0201_4b50);
        le16(&mut central, 20);
        le16(&mut central, 20);
        le16(&mut central, 0);
        le16(&mut central, 8);
        le16(&mut central, 0);
        le16(&mut central, DATE);
        le32(&mut central, crc);
        le32(&mut central, csize);
        le32(&mut central, usize_);
        le16(&mut central, nb.len() as u16);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le32(&mut central, 0);
        le32(&mut central, offset);
        central.extend_from_slice(nb);
    }
    let cd_offset = u32::try_from(out.len()).map_err(|_| too_big())?;
    let cd_size = u32::try_from(central.len()).map_err(|_| too_big())?;
    out.extend_from_slice(&central);
    le32(&mut out, 0x0605_4b50);
    le16(&mut out, 0);
    le16(&mut out, 0);
    le16(&mut out, entries.len() as u16);
    le16(&mut out, entries.len() as u16);
    le32(&mut out, cd_size);
    le32(&mut out, cd_offset);
    le16(&mut out, 0);
    Ok(out)
}

/// 1枚のシートの `.xlsx`（バイト列）。
pub fn write_sheet(header: &[Value], rows: &[Vec<Value>], widths: Option<&[Option<f64>]>, name: &str) -> Result<Vec<u8>, XlsxError> {
    let entries: Vec<(&str, Vec<u8>)> = parts(header, rows, widths, name)?.into_iter().map(|(n, t)| (n, t.into_bytes())).collect();
    zip(&entries)
}

// ---------------------------------------------------------------- ファイル名（werkzeug の Content-Disposition）
/// 見出しの値に書いてよい字（RFC 7230 の token）。
fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c)
}

/// `quote_header_value`: token だけならそのまま・でなければ `"` で囲み `\` と `"` を逃がす。空は `""`。
fn quote_header_value(v: &str) -> String {
    if v.is_empty() {
        return "\"\"".into();
    }
    if v.chars().all(is_token_char) {
        return v.into();
    }
    format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""))
}

/// `urllib.parse.quote(字, safe="!#$&+-.^_`|~")`: 英数と `_.-~` と safe 以外を UTF-8 の `%XX`（大文字）へ。
fn percent_quote(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"_.-~!#$&+^`|".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// 保存名の見出し（Flask の `send_file(as_attachment=True, download_name=…)` と同じ）。
pub fn content_disposition(download_name: &str) -> String {
    if download_name.is_ascii() {
        return format!("attachment; filename={}", quote_header_value(download_name));
    }
    let simple: String = download_name.nfkd().filter(char::is_ascii).collect();
    format!("attachment; filename={}; filename*=UTF-8''{}", quote_header_value(&simple), percent_quote(download_name))
}

// ---------------------------------------------------------------- 入口
fn bad(kind: &str, message: &str) -> Reply {
    error_reply(400, kind, message)
}

/// 並びとして読む入口の値: 偽（なし・空・0・false・空の並び・空のまとまり）は空の並び。
/// 並びはそのまま・字は1字ずつ・まとまりは鍵（Python の `for x in 値` と同じ）。数・true は読めない。
fn items_of(v: Option<&Value>) -> Result<Vec<Value>, ()> {
    match v {
        None => Ok(vec![]),
        Some(x) if !truthy(x) => Ok(vec![]),
        Some(Value::Array(a)) => Ok(a.clone()),
        Some(Value::String(s)) => Ok(s.chars().map(|c| Value::String(c.to_string())).collect()),
        Some(Value::Object(o)) => Ok(o.keys().map(|k| Value::String(k.clone())).collect()),
        Some(_) => Err(()),
    }
}

/// 本文の字（`body()` の `str` 型: `str(値).strip()`）。送っていない・`null` は `None`。
fn text_of(m: &Map<String, Value>, key: &str) -> Option<String> {
    match m.get(key) {
        None | Some(Value::Null) => None,
        Some(v) => Some(py_strip(&py_text(v)).to_string()),
    }
}

/// 保存名の幹（`\ / : * ? " < > |` は `_`・前後の空白を落とし・空なら「一覧」）。
fn stem_of(name: Option<String>) -> String {
    let n = name.filter(|n| !n.is_empty()).unwrap_or_else(|| DEFAULT_NAME.to_string());
    let s: String = n.chars().map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let s = s.trim_matches(is_py_space);
    if s.is_empty() {
        DEFAULT_NAME.into()
    } else {
        s.into()
    }
}

/// 答え（印は `stamp`＝`%Y%m%d-%H%M`。試験表は固定の字を渡す）。
pub fn export_with(body: &[u8], stamp: &str) -> Reply {
    let raw: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(_) => return bad("bad_json", "本文が JSON として読めません。"),
    };
    let m: Map<String, Value> = match raw {
        Value::Object(m) => m,
        other if !truthy(&other) => Map::new(),
        _ => return bad("bad_body", "本文は JSON のオブジェクトで送ってください。"),
    };
    let Ok(header) = items_of(m.get("header")) else { return bad("bad_header", "header は並びで指定してください。") };
    let Ok(rows) = items_of(m.get("rows")) else { return bad("bad_rows", "rows は並びで指定してください。") };
    let Ok(widths_raw) = items_of(m.get("widths")) else { return bad("bad_widths", "widths は並びで指定してください。") };
    let header: Vec<Value> = header.iter().map(|h| Value::String(py_text(h))).collect();
    let rows: Vec<Vec<Value>> = rows.into_iter().filter_map(|r| if let Value::Array(a) = r { Some(a) } else { None }).collect();
    // 数（真偽も数のうち）だけを幅にする。数でない物は「幅なし」。
    let widths: Option<Vec<Option<f64>>> = if widths_raw.is_empty() {
        None
    } else {
        Some(
            widths_raw
                .iter()
                .map(|w| match w {
                    Value::Number(n) => n.as_f64(),
                    Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
                    _ => None,
                })
                .collect(),
        )
    };
    let sheet = text_of(&m, "sheet").filter(|s| !s.is_empty()).unwrap_or_else(|| DEFAULT_NAME.to_string());
    let data = match write_sheet(&header, &rows, widths.as_deref(), &sheet) {
        Ok(d) => d,
        Err(XlsxError(msg)) => return Reply::json(400, &json!({"error": msg})),
    };
    let download = format!("{}_{stamp}.xlsx", stem_of(text_of(&m, "name")));
    self::download(&download, data)
}

/// 出来た .xlsx を添付として答える（一覧とロールの書き出しが通る1か所）。
pub fn download(file: &str, body: Vec<u8>) -> Reply {
    Reply {
        status: 200,
        headers: vec![("Content-Disposition".into(), content_disposition(file)), ("Content-Type".into(), MIME.into())],
        body,
    }
}

/// 本番の `POST /api/table/export-xlsx`。
pub fn export_post(ask: &Ask) -> Reply {
    export_with(ask.body, &chrono::Local::now().format("%Y%m%d-%H%M").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn col_letters() {
        assert_eq!((1..=3).map(col_letter).collect::<Vec<_>>(), ["A", "B", "C"]);
        assert_eq!([26, 27, 52, 53, 702, 703].map(col_letter), ["Z", "AA", "AZ", "BA", "ZZ", "AAA"]);
    }

    #[test]
    fn download_names() {
        assert_eq!(content_disposition("x_1.xlsx"), "attachment; filename=x_1.xlsx");
        assert_eq!(content_disposition("a b.xlsx"), "attachment; filename=\"a b.xlsx\"");
        assert_eq!(content_disposition("一覧_1.xlsx"), "attachment; filename=_1.xlsx; filename*=UTF-8''%E4%B8%80%E8%A6%A7_1.xlsx");
    }

    #[test]
    fn zip_has_the_six_parts_and_valid_checksums() {
        let d = write_sheet(&[json!("a")], &[vec![json!(1), json!("007")]], Some(&[Some(8.0)]), "s").unwrap();
        assert_eq!(&d[..4], b"PK\x03\x04");
        assert_eq!(&d[d.len() - 22..d.len() - 18], b"PK\x05\x06");
        // 中央ディレクトリの数は6つ
        assert_eq!(u16::from_le_bytes([d[d.len() - 14], d[d.len() - 13]]), 6);
    }
}
