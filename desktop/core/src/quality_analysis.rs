//! 品質データ分析 `GET /api/quality/analysis`（前は `backend/routes/quality.py`・§9.785）。
//!
//! 役割「品質」のデータソースの表を読み、選んだ列ごとの件数・合計（棒）・期間ごとの件数・合計・対象の行を返す。
//! 読むのは**写し**（`tables::cfg()`・共有は直接読まない・§9.582）。書かない。
//!
//! 値の読み方は緩い: 重さは字の中の最初の数（`12.5kg`→12.5・全角も読む）、日時は5つの書式のどれか（読めなければ「日付不明」）。
//! Python と変わる所: `DATETIME` の列に日時でない字が入っていても、字のまま出す（Python は分析ぜんたいが失敗した）。
//! 写し待ちは 503（`kind: copying`）で返す（Python は 500）。

use crate::finish_columns::strptime;
use crate::presence_files::parse_naive;
use crate::pyish::{ascii_digits, casefold, is_digit, py_num_str, py_strip, take_chars};
use crate::tables::{self, Cf, Fail};
use crate::tableview::int_arg;
use crate::{datasource, query, sqlfn, Ask, Reply};
use chrono::{NaiveDateTime, Timelike};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

const NO_SOURCE: &str = "役割が「品質」のデータソースが登録されていません。マスタ管理 > データソースで役割を選んでください。";
const NOT_SET: &str = "未設定";
const NO_DATE: &str = "日付不明";
const OTHER: &str = "その他";
/// 凡例に名前で出す系列の数（越えたぶんは「その他」へまとめる。画面の色が8色のため）。
const STACK_MAX: usize = 8;
const ITEMS_MAX: usize = 200;
const LIST_MAX: usize = 1500;
/// 列が選ばれていない・この表に無いときに、先に当たった物を使う。
const GROUP_COLS: [&str; 3] = ["発生設備", "異常内容", "登録日時"];
const VALUE_COLS: [&str; 4] = ["廃棄重量", "廃却重量", "ｽｸﾗｯﾌﾟ重量", "スクラップ重量"];
const DATE_COLS: [&str; 4] = ["登録日時", "発生日", "発生日時", "保留設定日"];
const LIST_COLS: [&str; 8] = ["登録日時", "発生設備", "異常内容", "廃棄重量", "コメント", "最終処置", "保留設定日", "保留解除"];

/// 読める日時の書式と、字の頭から読む長さ（後ろの小数の秒などは落とす）。
const DATE_FORMATS: [(&str, usize); 5] =
    [("%Y-%m-%d %H:%M:%S", 19), ("%Y-%m-%d %H:%M", 16), ("%Y-%m-%d", 10), ("%Y%m%d%H%M%S", 14), ("%Y%m%d", 8)];

/// 字の中の最初の数（`[-+]?\d+(\.\d+)?`・桁区切りは外す）。無ければ `None`。
fn number_in(text: &str) -> Option<f64> {
    let s: Vec<char> = text
        .chars()
        .filter_map(|c| match c {
            ',' | '，' => None,
            '．' => Some('.'),
            '－' => Some('-'),
            '＋' => Some('+'),
            c => Some(c),
        })
        .collect();
    let first = s.iter().position(|c| is_digit(*c))?;
    let digits = |from: usize| s[from..].iter().take_while(|c| is_digit(**c)).count();
    let from = if first > 0 && matches!(s[first - 1], '-' | '+') { first - 1 } else { first };
    let mut end = first + digits(first);
    if s.get(end) == Some(&'.') && digits(end + 1) > 0 {
        end += 1 + digits(end + 1);
    }
    ascii_digits(&s[from..end].iter().collect::<String>()).parse().ok()
}

/// 日時として読む。読めなければ `None`。
fn date_in(text: &str) -> Option<NaiveDateTime> {
    let s: String = py_strip(text)
        .chars()
        .map(|c| match c {
            'T' => ' ',
            '/' => '-',
            '：' => ':',
            '－' => '-',
            '／' => '/',
            '０'..='９' => char::from(b'0' + (u32::from(c) - u32::from('０')) as u8),
            c => c,
        })
        .collect();
    if s.is_empty() {
        return None;
    }
    DATE_FORMATS.iter().find_map(|(fmt, n)| strptime(&take_chars(&s, *n), fmt))
}

fn bucket_label(t: Option<NaiveDateTime>, bucket: &str) -> String {
    let Some(t) = t else { return NO_DATE.into() };
    let fmt = match bucket {
        "year" => "%Y",
        "month" => "%Y-%m",
        _ => "%Y-%m-%d",
    };
    t.format(fmt).to_string()
}

/// セルの字。日時の列（`DATETIME`・`TIMESTAMP`）は「日付 時刻」にそろえる。
fn cell_text(v: &Value, is_time: bool) -> String {
    match v {
        Value::Null => String::new(),
        Value::Number(n) => py_num_str(n),
        Value::String(s) if is_time => match parse_naive(s) {
            Some(t) if t.nanosecond() == 0 => t.format("%Y-%m-%d %H:%M:%S").to_string(),
            Some(t) => t.format("%Y-%m-%d %H:%M:%S%.6f").to_string(),
            None => s.clone(),
        },
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// 名前ごとの件数と合計（並びは最初に出てきた順）。
#[derive(Default)]
struct Tally {
    rows: Vec<(String, i64, f64)>,
    at: HashMap<String, usize>,
}

impl Tally {
    fn add(&mut self, label: &str, num: Option<f64>) {
        let i = *self.at.entry(label.to_string()).or_insert_with(|| {
            self.rows.push((label.to_string(), 0, 0.0));
            self.rows.len() - 1
        });
        self.rows[i].1 += 1;
        self.rows[i].2 += num.unwrap_or(0.0);
    }
    /// 名前の順。
    fn by_label(&mut self) {
        self.rows.sort_by(|a, b| a.0.cmp(&b.0));
    }
    /// 大きい順（同じなら出てきた順のまま）。
    fn by_size(&mut self, sum: bool) {
        self.rows.sort_by(|a, b| if sum { b.2.total_cmp(&a.2) } else { b.1.cmp(&a.1) });
    }
}

fn cell(count: i64, sum: f64) -> Value {
    json!({"count": count, "sum": sum})
}

/// 1本の棒の中の系列。凡例に出さない物は「その他」へまとめる。
fn stacks_of(inner: Option<&Tally>, keys: &mut Vec<String>) -> Value {
    let (mut out, mut rest) = (Map::new(), (0, 0.0));
    for (k, n, s) in inner.map(|t| t.rows.as_slice()).unwrap_or_default() {
        if keys.contains(k) {
            out.insert(k.clone(), cell(*n, *s));
        } else {
            rest = (rest.0 + n, rest.1 + s);
        }
    }
    if rest.0 != 0 {
        out.insert(OTHER.into(), cell(rest.0, rest.1));
        if !keys.iter().any(|k| k == OTHER) {
            keys.push(OTHER.into());
        }
    }
    Value::Object(out)
}

/// 画面が選んだ条件。
struct Wish {
    table: String,
    group: String,
    value: String,
    stack: String,
    date: String,
    sum: bool,
    start: Option<NaiveDateTime>,
    end: Option<NaiveDateTime>,
    search: String,
    bucket: String,
    dimension: String,
    max_rows: i64,
}

fn wish_of(q: &str) -> Result<Wish, Fail> {
    let arg = |k: &str| query::get(q, k).map(|s| py_strip(&s).to_string()).unwrap_or_default();
    let or = |k: &str, dflt: &str| Some(arg(k)).filter(|s| !s.is_empty()).unwrap_or_else(|| dflt.to_string());
    Ok(Wish {
        table: arg("table"),
        group: arg("group_col"),
        value: arg("value_col"),
        stack: arg("stack_col"),
        date: arg("date_col"),
        sum: arg("metric") == "sum",
        start: date_in(&arg("start")),
        end: date_in(&arg("end")),
        search: casefold(&arg("search")),
        bucket: or("bucket", "day"),
        dimension: or("dimension", "category"),
        max_rows: int_arg(query::get(q, "max_rows"), 10000)?.clamp(100, 30000),
    })
}

/// 読んだ表（値は字に直してある）。
struct Sheet {
    table: String,
    cols: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl Sheet {
    fn index(&self, name: &str) -> Option<usize> {
        self.cols.iter().position(|c| c == name)
    }
    /// 選んだ列（この表に無ければ `names` の先に当たった物・それも無ければ `last`）。
    fn pick(&self, asked: &str, names: &[&str], last: &str) -> (String, Option<usize>) {
        let name = std::iter::once(asked).chain(names.iter().copied()).find(|n| self.index(n).is_some()).unwrap_or(last);
        (name.to_string(), self.index(name))
    }
}

/// 表を読む。表が1つも無ければ `None`。
fn read_sheet(cf: &Cf, asked: &str, max_rows: i64) -> Result<Option<Sheet>, Fail> {
    let c = tables::open_ro(&cf.path)?;
    let names = tables::table_names(&c)?;
    let has = |n: &str| names.iter().any(|x| x == n);
    let table = [asked, cf.preferred.as_str()].into_iter().find(|n| has(n)).or(names.first().map(String::as_str));
    let Some(table) = table else { return Ok(None) };
    let (mut cols, mut times): (Vec<String>, Vec<bool>) = (Vec::new(), Vec::new());
    let mut info = c.prepare("SELECT [name], UPPER([type]) FROM pragma_table_info(?)")?;
    for r in info.query_map([table], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (name, kind) = r?;
        cols.push(name);
        times.push(["DATETIME", "TIMESTAMP"].contains(&kind.as_str()));
    }
    let mut st = c.prepare(&format!("SELECT * FROM {} LIMIT {max_rows}", tables::qi(table)))?;
    let rows = st
        .query_map([], |r| times.iter().enumerate().map(|(i, t)| Ok(cell_text(&sqlfn::json_of(r.get_ref(i)?), *t))).collect())?
        .collect::<Result<Vec<Vec<String>>, _>>()?;
    Ok(Some(Sheet { table: table.to_string(), cols, rows }))
}

fn or_not_set(row: &[String], col: Option<usize>) -> String {
    let s = col.map(|i| py_strip(&row[i])).unwrap_or("");
    if s.is_empty() { NOT_SET } else { s }.to_string()
}

fn analyse(w: &Wish, sheet: &Sheet) -> Value {
    let (group, gi) = sheet.pick(&w.group, &GROUP_COLS, sheet.cols.first().map(String::as_str).unwrap_or(""));
    let (value, vi) = sheet.pick(&w.value, &VALUE_COLS, "");
    let (date, di) = sheet.pick(&w.date, &DATE_COLS, "");
    let (stack, si) = sheet.pick(&w.stack, &[], "");
    let by_time = w.dimension == "time";
    let (mut items, mut series, mut totals) = (Tally::default(), Tally::default(), Tally::default());
    let mut inner: HashMap<String, Tally> = HashMap::new();
    let mut kept: Vec<&Vec<String>> = Vec::new();
    for row in &sheet.rows {
        if !w.search.is_empty() && !row.iter().map(|x| casefold(x)).collect::<Vec<_>>().join(" ").contains(&w.search) {
            continue;
        }
        let at = di.and_then(|i| date_in(&row[i]));
        if di.is_some() && (w.start.is_some_and(|s| at.is_none_or(|t| t < s)) || w.end.is_some_and(|e| at.is_none_or(|t| t > e))) {
            continue;
        }
        kept.push(row);
        let when = bucket_label(at, &w.bucket);
        let main = if by_time { when.clone() } else { or_not_set(row, gi) };
        let num = vi.and_then(|i| number_in(&row[i]));
        items.add(&main, num);
        if di.is_some() {
            series.add(&when, num);
        }
        if si.is_some() {
            let s = or_not_set(row, si);
            totals.add(&s, num);
            inner.entry(main).or_default().add(&s, num);
        }
    }
    if by_time {
        items.by_label();
    } else {
        items.by_size(w.sum);
    }
    series.by_label();
    totals.by_size(w.sum);
    let mut keys: Vec<String> = totals.rows.iter().take(STACK_MAX).map(|r| r.0.clone()).collect();
    let row_of = |(label, n, s): &(String, i64, f64)| json!({"label": label, "count": n, "sum": s});
    let mut bars: Vec<Value> = Vec::new();
    for r in &items.rows {
        let mut b = row_of(r);
        if si.is_some() {
            b["stacks"] = stacks_of(inner.get(&r.0), &mut keys);
        }
        bars.push(b);
    }
    bars.truncate(ITEMS_MAX);
    let known: HashSet<&str> = sheet.cols.iter().map(String::as_str).collect();
    let mut list: Vec<&str> = LIST_COLS.into_iter().filter(|c| known.contains(c)).collect();
    if list.is_empty() {
        list = sheet.cols.iter().take(8).map(String::as_str).collect();
    }
    let at: Vec<(&str, usize)> = list.iter().filter_map(|c| sheet.index(c).map(|i| (*c, i))).collect();
    let rows: Vec<Value> =
        kept.iter().take(LIST_MAX).map(|r| Value::Object(at.iter().map(|(c, i)| (c.to_string(), json!(r[*i]))).collect())).collect();
    json!({
        "ok": true, "table": sheet.table, "columns": sheet.cols, "group_col": group, "value_col": value, "stack_col": stack,
        "date_col": date, "metric": if w.sum { "sum" } else { "count" }, "total": kept.len(), "items": bars,
        "series": series.rows.iter().take(ITEMS_MAX).map(row_of).collect::<Vec<_>>(), "stack_keys": keys,
        "list_columns": list, "rows": rows, "source_rows": sheet.rows.len(), "max_rows": w.max_rows,
        "bucket": w.bucket, "dimension": w.dimension,
    })
}

/// 答えを作る。`cf` は役割「品質」のデータソースの読む場所（登録が無ければ `None`）。
pub fn analysis_with(q: &str, cf: Option<Result<Cf, Fail>>) -> Reply {
    let Some(cf) = cf else { return Reply::json(400, &json!({"error": NO_SOURCE})) };
    let run = || -> Result<Reply, Fail> {
        let (cf, w) = (cf?, wish_of(q)?);
        Ok(match read_sheet(&cf, &w.table, w.max_rows)? {
            Some(sheet) => Reply::json(200, &analyse(&w, &sheet)),
            None => Reply::json(404, &json!({"error": "品質データのテーブルがありません。"})),
        })
    };
    run().unwrap_or_else(|f| crate::tabledata::fail_reply(&Fail { msg: format!("品質データ分析失敗: {}", f.msg), ..f }))
}

/// 本番の `GET /api/quality/analysis`。
pub fn analysis_get(ask: &Ask) -> Reply {
    let key = datasource::dbs().and_then(|d| d.purpose_key(datasource::PURPOSE_QUALITY));
    analysis_with(ask.query, key.map(tables::cfg))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_the_first_number_in_the_text() {
        for (s, want) in [
            ("12.5kg", Some(12.5)),
            ("１，２３４．５", Some(1234.5)),
            ("約-3", Some(-3.0)),
            ("--4", Some(-4.0)),
            (".5", Some(5.0)),
            ("5.", Some(5.0)),
            ("無し", None),
            ("", None),
        ] {
            assert_eq!(number_in(s), want, "{s}");
        }
    }

    #[test]
    fn dates_are_read_in_five_shapes() {
        let day = |s: &str| date_in(s).map(|t| t.to_string());
        assert_eq!(day("2026/9/3 7:08").as_deref(), Some("2026-09-03 07:08:00"));
        assert_eq!(day("20260904120530").as_deref(), Some("2026-09-04 12:05:30"));
        assert_eq!(day("2026-09-03T10:00:00.25").as_deref(), Some("2026-09-03 10:00:00"));
        assert_eq!(day("2026-13-01"), None);
        assert_eq!(day(""), None);
    }
}
