//! 一覧の行を読む側の GET（`backend/routes/tables.py` の `api_table_slicer`・§9.655。`/api/table` は次の小段）。
//!
//! 読むのは**写し**（`tables::cfg()` が答える読む場所）。開くのは読み取り専用の1接続で、`sqlfn::register()` で
//! `CStr`・`NumOf`・`ToDate` などを登録する（一覧の絞り込みの SQL がこれらを呼ぶ）。条件の読み方と WHERE の組み立ては
//! `filter_sql` の1箇所（一覧・スライサー・色付け・ダッシュボードが同じ答えを読む）。

use crate::filter_sql::{qi, search_filter_where};
use crate::pyish::{py_strip, Date};
use crate::tables::{cfg, open_ro, Cf, Fail};
use crate::{query, sqlfn, Ask, Reply};
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};

/// スライサーが返す値の数の上限（越えたら `truncated`）。
pub const SLICER_MAX: usize = 200;

/// 鍵が無いときの Flask の答え（`request.args['db']` → `BadRequestKeyError`・状態 500）。
const MISSING_ARG: &str = "400 Bad Request: The browser (or proxy) sent a request that this server could not understand.";

fn fail_reply(f: &Fail) -> Reply {
    let mut m = Map::new();
    m.insert("error".into(), json!(f.msg));
    if f.copying {
        m.insert("kind".into(), json!("copying"));
    }
    Reply::json(f.status, &Value::Object(m))
}

/// 今日（端末の地方時の日付・Python の `date.today()`）。
pub fn today() -> Date {
    use chrono::Datelike;
    let n = chrono::Local::now();
    Date::new(i64::from(n.year()), i64::from(n.month()), i64::from(n.day())).expect("今日の日付")
}

/// 読み取り専用で開き、SQL 関数を登録した接続。
pub fn open_fn(cf: &Cf) -> Result<Connection, Fail> {
    let c = open_ro(&cf.path)?;
    sqlfn::register(&c)?;
    Ok(c)
}

/// 表の列名（`SELECT * … LIMIT 1` と同じ並び）。
pub fn cols_of(c: &Connection, t: &str) -> Result<Vec<String>, Fail> {
    let st = c.prepare(&format!("SELECT * FROM {} LIMIT 1", qi(t)))?;
    Ok(st.column_names().map(str::to_string).collect())
}

/// 一覧の絞り込み（検索の字・条件）→ (' WHERE …' か空, 束縛値)。一覧・スライサー・色付けの数が同じ答えを読む。
pub fn table_where(cs: &[String], q: &str, filters: &str) -> (String, Vec<Value>) {
    let (parts, params) = search_filter_where(cs, &json!(q), &json!(filters), today(), &BTreeMap::new());
    let w = if parts.is_empty() { String::new() } else { format!(" WHERE {}", parts.join(" AND ")) };
    (w, params)
}

/// スライサーの1列ぶん: その列の値ごとの件数。`count`＝ほかの絞り込みに当たる件数、`all`＝絞り込む前の件数。
pub fn slicer_with(query_text: &str, cf_of: &dyn Fn(&str) -> Result<Cf, Fail>) -> Reply {
    let arg = |k: &str| query::get(query_text, k);
    let (Some(k), Some(t)) = (arg("db"), arg("table")) else {
        return Reply::json(500, &json!({"error": MISSING_ARG}));
    };
    let col = py_strip(&arg("column").unwrap_or_default()).to_string();
    let q = py_strip(&arg("search").unwrap_or_default()).to_string();
    let vq = py_strip(&arg("q").unwrap_or_default()).to_string();
    let filters = py_strip(&arg("filters").unwrap_or_default()).to_string();
    match run_slicer(cf_of(&k), &t, &col, &q, &vq, &filters) {
        Ok(r) => r,
        Err(f) => fail_reply(&f),
    }
}

fn run_slicer(cf: Result<Cf, Fail>, t: &str, col: &str, q: &str, vq: &str, filters: &str) -> Result<Reply, Fail> {
    let c = open_fn(&cf?)?;
    let cs = cols_of(&c, t)?;
    if !cs.iter().any(|x| x == col) {
        return Ok(Reply::json(400, &json!({"error": format!("この表に「{col}」という列はありません。"), "values": []})));
    }
    let (where_, mut params) = table_where(&cs, q, filters);
    let cond = if where_.is_empty() { "1=1".to_string() } else { where_[" WHERE ".len()..].to_string() };
    let x = qi(col);
    let vwhere = if vq.is_empty() { "" } else { &format!(" WHERE CStr({x}) LIKE ?") };
    if !vq.is_empty() {
        params.push(json!(format!("%{vq}%")));
    }
    let sql = format!(
        "SELECT CStr({x}) v,SUM(CASE WHEN {cond} THEN 1 ELSE 0 END) n,COUNT(*) a FROM {}{vwhere} \
         GROUP BY 1 ORDER BY v IS NULL, NumOf(v) IS NULL, NumOf(v), v LIMIT {}",
        qi(t),
        SLICER_MAX * 2 + 2
    );
    let mut st = c.prepare(&sql)?;
    let rows = st
        .query_map(params_from_iter(params.iter().map(sqlfn::sql_of)), |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, Option<i64>>(2)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut got: HashMap<String, (i64, i64)> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for (v, n, a) in rows {
        let key = match v {
            Some(s) if !py_strip(&s).is_empty() => s,
            _ => String::new(),
        };
        let e = got.entry(key.clone()).or_insert_with(|| {
            order.push(key.clone());
            (0, 0)
        });
        e.0 += n.unwrap_or(0);
        e.1 += a.unwrap_or(0);
    }
    // 空欄は最後（数として読めない値の後ろ）。
    let has_blank = got.contains_key("");
    order.retain(|x| !x.is_empty());
    if has_blank {
        order.push(String::new());
    }
    let values: Vec<Value> = order.iter().take(SLICER_MAX).map(|v| json!({"value": v, "count": got[v].0, "all": got[v].1})).collect();
    Ok(Reply::json(200, &json!({"column": col, "values": values, "truncated": order.len() > SLICER_MAX})))
}

pub fn slicer_get(ask: &Ask) -> Reply {
    slicer_with(ask.query, &cfg)
}
