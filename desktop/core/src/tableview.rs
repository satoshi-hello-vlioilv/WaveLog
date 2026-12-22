//! 一覧の行を返す `GET /api/table`（`backend/routes/tables.py` の `api_table` の写し・§9.659）。
//!
//! 流れ: 引数 → 読む場所（写し）→ 絞り込み・件数 → そのページの行（列ごとの並べ替えは失敗しても一覧は出す）→ 色付け
//! → 列の絞り → 結合 → 内訳（`timing`）と元データの鮮度（`source`）。**読み取り専用**。
//!
//! 外の答え（読む場所・ロットの見分け方・元データの鮮度・表示ルール）は `View` が受ける。本番は `live()`、試験表は一時の DB を指す物。
//!
//! Python と変わる所（意図して）:
//!   - `DATETIME` と宣言された列は保存された字のまま返す（Python は HTTP の日付の字に直す・データソースの表には無い）
//!   - ロットの見分け方を20秒控えない（毎回マスタを読む）／ログは出さない
//!   - `timing` の数は実行ごとに違う（試験表は鍵と型だけ見る）

use crate::filter_sql::{self, qi, safe_filters};
use crate::lot_identity::{self, Conf};
use crate::pyish::{py_int_str, py_strip, truthy};
use crate::query_join::{self, Row, Sources};
use crate::tabledata::{self, cols_of, fail_reply, fetch_custom_sorted, fetch_plain, open_fn, table_order, today, RuleBook, MISSING_ARG};
use crate::tables::{Cf, Fail};
use crate::{query, sqlfn, Ask, Reply};
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

pub const PAGE_SIZE_MAX: i64 = 5000;
pub const PAGE_SIZE_DEFAULT: i64 = 1000;
const MARK_RULES_MAX: usize = 8;
const MARK_CONDS_MAX: usize = 6;

/// 外の答え。
pub struct View<'a> {
    pub src: &'a dyn Sources,
    pub identity: &'a dyn Fn() -> Conf,
    pub source_info: &'a dyn Fn(&str, &Path) -> Option<Value>,
    pub rules: &'a dyn Fn() -> Option<RuleBook>,
}

fn fail(msg: String) -> Fail {
    Fail { status: 500, copying: false, msg, hint: String::new() }
}

/// Python の `int(字)` の失敗の文（`'…'` で括る）。
pub(crate) fn int_arg(raw: Option<String>, dflt: i64) -> Result<i64, Fail> {
    let Some(s) = raw else { return Ok(dflt) };
    py_int_str(&s).ok_or_else(|| fail(format!("invalid literal for int() with base 10: {}", py_repr(&s))))
}

fn py_repr(s: &str) -> String {
    let q = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let body: String = s
        .chars()
        .flat_map(|c| match c {
            '\\' => "\\\\".chars().collect::<Vec<_>>(),
            '\n' => "\\n".chars().collect(),
            '\r' => "\\r".chars().collect(),
            '\t' => "\\t".chars().collect(),
            c if c == q => vec!['\\', c],
            c => vec![c],
        })
        .collect();
    format!("{q}{body}{q}")
}

fn count_of(c: &Connection, sql: &str, params: &[Value]) -> Result<i64, Fail> {
    Ok(c.query_row(sql, params_from_iter(params.iter().map(sqlfn::sql_of)), |r| r.get::<_, i64>(0))?)
}

/// (絞った件数, 絞る前の件数)。
fn table_counts(c: &Connection, t: &str, where_: &str, params: &[Value]) -> Result<(i64, i64), Fail> {
    let count = count_of(c, &format!("SELECT COUNT(*) FROM {}{where_}", qi(t)), params)?;
    if where_.is_empty() {
        return Ok((count, count));
    }
    Ok((count, count_of(c, &format!("SELECT COUNT(*) FROM {}", qi(t)), &[])?))
}

type MarkRule = Option<(String, Vec<Value>)>;

/// 色付けの決まり → (条件の WHERE の字, 値)。列が表に無い決まりは None。
fn mark_rules(text: &str, cs: &[String]) -> Vec<MarkRule> {
    let items: Value = if text.is_empty() { json!([]) } else { serde_json::from_str(text).unwrap_or(Value::Null) };
    let Some(items) = items.as_array() else { return vec![] };
    let mut out = Vec::new();
    for conds in items.iter().take(MARK_RULES_MAX) {
        let conds: Vec<Value> = conds.as_array().cloned().unwrap_or_default().into_iter().take(MARK_CONDS_MAX).collect();
        let ok = safe_filters(&json!(serde_json::to_string(&conds).unwrap_or_default()), cs, &[]);
        if ok.is_empty() || ok.len() != conds.len() {
            out.push(None);
            continue;
        }
        let (parts, params) = filter_sql::build_filter_where(&ok, today(), &BTreeMap::new());
        out.push(Some((format!("({})", parts.join(" AND ")), params)));
    }
    out
}

/// そのページの行のうち、決まりごとに当たる行の番号。判定は SQL の1本（一覧の絞り込みと同じ字の条件）。
fn mark_hits(c: &Connection, cs: &[String], rows: &[Vec<Value>], rules: &[MarkRule]) -> Result<Vec<Vec<i64>>, Fail> {
    let mut out: Vec<Vec<i64>> = vec![vec![]; rules.len()];
    if rows.is_empty() || rules.iter().all(Option::is_none) {
        return Ok(out);
    }
    let names = std::iter::once("__i".to_string()).chain(cs.iter().map(|x| qi(x))).collect::<Vec<_>>().join(",");
    let step = (30000 / (cs.len() + 1)).clamp(1, 400);
    for (n, part) in rows.chunks(step).enumerate() {
        let at = n * step;
        let one = format!("({})", vec!["?"; cs.len() + 1].join(","));
        let vals = vec![one; part.len()].join(",");
        let base: Vec<Value> = part.iter().enumerate().flat_map(|(k, r)| std::iter::once(json!(at + k)).chain(r.iter().cloned())).collect();
        for (i, r) in rules.iter().enumerate() {
            let Some((w, p)) = r else { continue };
            let mut st = c.prepare(&format!("WITH v({names}) AS (VALUES {vals}) SELECT __i FROM v WHERE {w}"))?;
            let ps: Vec<Value> = base.iter().chain(p.iter()).cloned().collect();
            let got = st.query_map(params_from_iter(ps.iter().map(sqlfn::sql_of)), |r| r.get::<_, i64>(0))?;
            for x in got {
                out[i].push(x?);
            }
        }
    }
    Ok(out)
}

/// 絞り込んだ全件のうち、決まりごとに当たる件数（凡例の数）。
fn mark_counts(c: &Connection, t: &str, where_: &str, params: &[Value], rules: &[MarkRule]) -> Result<Vec<Value>, Fail> {
    let mut out = vec![Value::Null; rules.len()];
    let live: Vec<(usize, &(String, Vec<Value>))> = rules.iter().enumerate().filter_map(|(i, r)| r.as_ref().map(|r| (i, r))).collect();
    if live.is_empty() {
        return Ok(out);
    }
    let sel = live.iter().map(|(_, (w, _))| format!("SUM(CASE WHEN {w} THEN 1 ELSE 0 END)")).collect::<Vec<_>>().join(",");
    let ps: Vec<Value> = live.iter().flat_map(|(_, (_, p))| p.iter().cloned()).chain(params.iter().cloned()).collect();
    let mut st = c.prepare(&format!("SELECT {sel} FROM {}{where_}", qi(t)))?;
    let got = st.query_row(params_from_iter(ps.iter().map(sqlfn::sql_of)), |r| {
        (0..live.len()).map(|i| r.get::<_, Option<i64>>(i)).collect::<rusqlite::Result<Vec<_>>>()
    })?;
    for ((i, _), n) in live.iter().zip(got) {
        out[*i] = json!(n.unwrap_or(0));
    }
    Ok(out)
}

fn ms(since: Instant) -> Value {
    json!((since.elapsed().as_secs_f64() * 1000.0).round() as i64)
}

fn run(q: &str, v: &View, t0: Instant) -> Result<Reply, Fail> {
    let arg = |k: &str| query::get(q, k);
    let (Some(k), Some(t)) = (arg("db"), arg("table")) else {
        return Ok(Reply::json(500, &json!({"error": MISSING_ARG})));
    };
    let page = int_arg(arg("page"), 1)?.max(1);
    let size = int_arg(arg("page_size"), PAGE_SIZE_DEFAULT)?.clamp(1, PAGE_SIZE_MAX) as usize;
    let search = py_strip(&arg("search").unwrap_or_default()).to_string();
    let cf: Cf = v.src.cfg(&k)?;
    let filter_payload = py_strip(&arg("filters").unwrap_or_default()).to_string();
    let mut timing: Vec<(&str, Value)> = Vec::new();
    let t_open = Instant::now();
    let c = open_fn(&cf)?;
    timing.push(("open", ms(t_open)));
    let t_cols = Instant::now();
    let cs = cols_of(&c, &t)?;
    timing.push(("cols", ms(t_cols)));
    let (where_, params) = tabledata::table_where(&cs, &search, &filter_payload);
    let filters_n = safe_filters(&json!(filter_payload), &cs, &[]).len();
    let ignored = filter_sql::ignored_filter_columns(&json!(filter_payload), &cs, &[]);
    let (order, order_keys) =
        table_order(&cs, &arg("sorts").unwrap_or_default(), &arg("sort").unwrap_or_default(), &arg("sort_dir").unwrap_or_default());
    let t_count = Instant::now();
    let (count, count_all) = table_counts(&c, &t, &where_, &params)?;
    timing.push(("count", ms(t_count)));
    let t_fetch = Instant::now();
    let start = ((page - 1) as usize) * size;
    let mut sort_note = String::new();
    let rows = if order_keys.iter().any(|k| truthy(&k["spec"])) {
        // 並べ替えの決まりがある列は Python で並べてからページを切る。失敗しても一覧は出す（ふだんの並びへ）。
        match fetch_custom_sorted(&c, &t, &cs, &where_, &params, &order_keys, size, start, v.rules) {
            Ok(r) => r,
            Err(e) => {
                sort_note = format!("この列の並べ替えの設定を当てられなかったので、ふだんの並びで出しています（{}）", e.msg);
                fetch_plain(&c, &t, cs.len(), &where_, &params, &order, size, start)?
            }
        }
    } else {
        fetch_plain(&c, &t, cs.len(), &where_, &params, &order, size, start)?
    };
    timing.push(("fetch", ms(t_fetch)));
    let rules = mark_rules(py_strip(&arg("marks").unwrap_or_default()), &cs);
    let (marks, mark_n) = if rules.is_empty() {
        (vec![], vec![])
    } else {
        (mark_hits(&c, &cs, &rows, &rules)?, mark_counts(&c, &t, &where_, &params, &rules)?)
    };
    drop(c);
    let want: Vec<String> =
        arg("columns").unwrap_or_default().split(',').map(|x| py_strip(x).to_string()).filter(|x| !x.is_empty()).collect();
    let keep: Option<Vec<String>> = Some(want.into_iter().filter(|x| cs.contains(x)).collect()).filter(|w: &Vec<String>| !w.is_empty());
    let mut row_dicts: Vec<Row> = rows.iter().map(|r| cs.iter().cloned().zip(r.iter().cloned()).collect()).collect();
    if v.src.work_key().is_some_and(|w| !w.is_empty() && w == k) {
        lot_identity::attach(&mut row_dicts, &(v.identity)());
    }
    let mut visible =
        query_join::unique_columns(&cs.iter().filter(|x| keep.as_ref().is_none_or(|kp| kp.contains(x))).cloned().collect::<Vec<_>>());
    if let Some(kp) = &keep {
        for d in row_dicts.iter_mut() {
            d.retain(|col, _| col == lot_identity::ROW_KEY || kp.contains(col));
        }
    }
    // 頼まれたときだけ結合を当てる（一覧の本筋 `join=1`・既定の品質データ `join_quality=1`）。
    let (want_join, want_quality) = (
        arg("join").as_deref() == Some("1"),
        v.src.work_key().is_some_and(|w| !w.is_empty() && w == k) && arg("join_quality").as_deref() == Some("1"),
    );
    let (mut join_list, mut join_info) = (Vec::new(), Value::Null);
    if want_join || want_quality {
        let t_join = Instant::now();
        let defs: Vec<Value> = if want_join {
            query_join::definitions_for(v.src, &k, &t, want_quality, false)
        } else if query_join::builtin_enabled(v.src) {
            query_join::builtin_def(v.src).into_iter().collect()
        } else {
            vec![]
        };
        let (cols2, rows2, infos) = query_join::apply_joins(v.src, &k, &t, visible, row_dicts, &defs);
        visible = query_join::unique_columns(&cols2);
        row_dicts = rows2;
        if !infos.is_empty() {
            join_info = query_join::summarize(&infos);
        }
        join_list = infos;
        timing.push(("join", ms(t_join)));
    }
    timing.push(("server", ms(t0)));
    timing.push(("source", json!(v.src.source_kind(&k))));
    timing.push(("rows", json!(row_dicts.len())));
    timing.push(("columns", json!(visible.len())));
    let src_info = (v.source_info)(&k, &cf.path).unwrap_or(Value::Null);
    let header = timing.iter().filter(|(_, x)| x.is_i64() || x.is_u64()).map(|(n, x)| format!("{n};dur={x}")).collect::<Vec<_>>().join(",");
    let timing_obj: Map<String, Value> = timing.into_iter().map(|(n, x)| (n.to_string(), x)).collect();
    let body = json!({
        "columns": visible, "rows": row_dicts, "count": count, "countAll": count_all, "filters_applied": filters_n,
        "filtersIgnored": ignored, "joinQuality": join_info, "joins": join_list, "timing": timing_obj, "sortNote": sort_note,
        "source": src_info, "marks": marks, "markCounts": mark_n,
    });
    let mut r = Reply::json(200, &body);
    r.headers.push(("Server-Timing".into(), header));
    Ok(r)
}

/// `GET /api/table` の答え。
pub fn table_with(q: &str, v: &View) -> Reply {
    match run(q, v, Instant::now()) {
        Ok(r) => r,
        Err(f) => fail_reply(&f),
    }
}

/// 本番の `GET /api/table`。
pub fn table_get(ask: &Ask) -> Reply {
    let src = query_join::Live;
    let rules = || -> Option<RuleBook> {
        let c = crate::master::open(&crate::datasource::dbs()?.master_path).ok()?;
        crate::display_rules::read(&c).ok()
    };
    let v = View { src: &src, identity: &lot_identity::identity, source_info: &crate::mirror::live_source_info, rules: &rules };
    table_with(ask.query, &v)
}
