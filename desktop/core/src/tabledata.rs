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
pub(crate) const MISSING_ARG: &str = "400 Bad Request: The browser (or proxy) sent a request that this server could not understand.";

pub(crate) fn fail_reply(f: &Fail) -> Reply {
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

// ---------------------------------------------------------------- 並び順と、列ごとの並べ替え（§9.657）
use crate::pyish::py_str_or_empty;
use crate::sort_order;
use std::collections::BTreeMap as Map2;

/// 表示ルールの読み口（名前 → 行）。読めなければ None。
pub type RuleBook = Map2<String, Vec<Value>>;

/// 並び順（`ORDER BY` の句, 列ごとの並べ替えの決まり）。`sorts`＝複数キーの JSON、無ければ従来の `sort`／`sort_dir`（1列）。
/// **実在する列だけ**を通す。
pub fn table_order(cs: &[String], sorts: &str, sort: &str, sort_dir: &str) -> (String, Vec<Value>) {
    let mut parts: Vec<(String, &str)> = Vec::new();
    let mut keys: Vec<Value> = Vec::new();
    let raw = py_strip(sorts);
    if !raw.is_empty() {
        let items = serde_json::from_str::<Value>(raw).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
        for it in items {
            let it = match it {
                Value::String(s) => json!({"column": s}),
                other => other,
            };
            let Some(o) = it.as_object() else { continue };
            let get = |k: &str| py_strip(&py_str_or_empty(o.get(k).unwrap_or(&Value::Null))).to_string();
            let col = get("column");
            if !cs.contains(&col) || parts.iter().any(|p| p.0 == col) {
                continue;
            }
            let desc = get("dir").to_lowercase() == "desc";
            parts.push((col.clone(), if desc { "DESC" } else { "ASC" }));
            keys.push(json!({
                "column": col,
                "dir": if desc { "desc" } else { "asc" },
                "spec": sort_order::normalize_spec(o.get("sort").unwrap_or(&Value::Null)).map(|s| s.to_value()),
                "fmt": o.get("fmt").filter(|f| f.is_object()).cloned(),
                "rule": get("rule"),
            }));
        }
    }
    if parts.is_empty() {
        let col = py_strip(sort).to_string();
        let dir = if py_strip(sort_dir).to_lowercase() == "desc" { "DESC" } else { "ASC" };
        if cs.contains(&col) {
            keys.push(json!({"column": col, "dir": dir.to_lowercase(), "spec": null, "fmt": null, "rule": ""}));
            parts.push((col, dir));
        }
    }
    let order = if parts.is_empty() {
        String::new()
    } else {
        format!(" ORDER BY {}", parts.iter().map(|(c, d)| format!("{} {d}", qi(c))).collect::<Vec<_>>().join(","))
    };
    (order, keys)
}

fn row_values(r: &rusqlite::Row<'_>, from: usize, n: usize) -> rusqlite::Result<Vec<Value>> {
    (from..from + n).map(|i| Ok(sqlfn::json_of(r.get_ref(i)?))).collect()
}

/// そのページの行を `SELECT *` と同じ列順で取る。
#[allow(clippy::too_many_arguments)]
pub fn fetch_plain(
    c: &Connection,
    t: &str,
    n_cols: usize,
    where_: &str,
    params: &[Value],
    order: &str,
    size: usize,
    start: usize,
) -> Result<Vec<Vec<Value>>, Fail> {
    let mut st = c.prepare(&format!("SELECT * FROM {}{where_}{order} LIMIT {size} OFFSET {start}", qi(t)))?;
    let rows = st.query_map(params_from_iter(params.iter().map(sqlfn::sql_of)), |r| row_values(r, 0, n_cols))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// 列ごとの並べ替え（§9.187）を当てて、そのページの行だけを返す。**2段で引く**: 1段目は並べ替えに要る列と ROWID だけ、
/// 並べてから2段目でそのページの ROWID を本体から引き直す。失敗は呼ぶ側の fail-open に任せる（文は Python と同じ）。
#[allow(clippy::too_many_arguments)]
pub fn fetch_custom_sorted(
    c: &Connection,
    t: &str,
    cs: &[String],
    where_: &str,
    params: &[Value],
    keys: &[Value],
    size: usize,
    start: usize,
    rules: &dyn Fn() -> Result<RuleBook, String>,
) -> Result<Vec<Vec<Value>>, Fail> {
    let fail = |m: String| Fail { status: 500, copying: false, msg: m, hint: String::new() };
    let mut need: Vec<String> = Vec::new();
    let mut keys: Vec<Value> = keys.to_vec();
    let mut book: Option<RuleBook> = None;
    for k in keys.iter_mut() {
        let col = k["column"].as_str().unwrap_or("").to_string();
        if cs.contains(&col) {
            need.push(col.clone());
        }
        if k["spec"]["on"] == json!("display") {
            let name = k["rule"].as_str().unwrap_or("").to_string();
            if !name.is_empty() && book.is_none() {
                book = Some(rules().map_err(|why| fail(format!("列「{col}」の表示ルールを読めません。{why}")))?);
            }
            let rr = book.as_ref().and_then(|b| b.get(&name).cloned()).unwrap_or_default();
            if sort_order::rules_need_formula(&rr) {
                return Err(fail(format!("列「{col}」の表示ルールが式を使っているので、表示の値では並べ替えられません")));
            }
            for r in &rr {
                let conds = r.get("conditions").and_then(Value::as_array).cloned().unwrap_or_default();
                for cd in sort_order::rule_leaves(&conds) {
                    for side in ["left", "right", "right2"] {
                        if let Some(s) = cd.get(side).filter(|s| s.is_object()) {
                            if s["kind"] == json!("column") {
                                let nm = py_strip(&py_str_or_empty(s.get("column").unwrap_or(&Value::Null))).to_string();
                                if cs.contains(&nm) {
                                    need.push(nm);
                                }
                            }
                        }
                    }
                }
            }
            k["ruleRows"] = json!(rr);
        }
    }
    let want: Vec<&String> = cs.iter().filter(|x| need.contains(x)).collect();
    if want.is_empty() {
        return Err(fail("並べ替えに使える列がありません".into()));
    }
    let sel = want.iter().map(|x| qi(x)).collect::<Vec<_>>().join(",");
    let mut st = c.prepare(&format!("SELECT ROWID,{sel} FROM {}{where_}", qi(t)))?;
    let mut rows: Vec<(i64, Map<String, Value>)> = st
        .query_map(params_from_iter(params.iter().map(sqlfn::sql_of)), |r| {
            let mut m = Map::new();
            for (i, w) in want.iter().enumerate() {
                m.insert((*w).clone(), sqlfn::json_of(r.get_ref(i + 1)?));
            }
            Ok((r.get::<_, i64>(0)?, m))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let value_of = |r: &(i64, Map<String, Value>), k: &Value| -> Value {
        let col = k["column"].as_str().unwrap_or("");
        let v = r.1.get(col).cloned().unwrap_or(Value::Null);
        if k["spec"]["on"] == json!("display") {
            let rr = k["ruleRows"].as_array().cloned().unwrap_or_default();
            return json!(sort_order::display_text(&v, &k["fmt"], &rr, &r.1, col));
        }
        v
    };
    rows = sort_order::order_rows(&rows, &keys, &value_of);
    let ids: Vec<i64> = rows.iter().skip(start).take(size).map(|r| r.0).collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let n = cs.len();
    let mut got: std::collections::HashMap<i64, Vec<Value>> = std::collections::HashMap::new();
    for chunk in ids.chunks(200) {
        let ph = vec!["?"; chunk.len()].join(",");
        let mut st = c.prepare(&format!("SELECT ROWID,* FROM {} WHERE ROWID IN ({ph})", qi(t)))?;
        let part = st.query_map(params_from_iter(chunk.iter()), |r| Ok((r.get::<_, i64>(0)?, row_values(r, 1, n)?)))?;
        for p in part {
            let (id, v) = p?;
            got.insert(id, v);
        }
    }
    Ok(ids.iter().filter_map(|i| got.remove(i)).collect())
}
