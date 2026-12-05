//! 接続へ登録する SQL 関数（`backend/sqlite_io.py` の `connect()` の写し・§9.655）。
//!
//! 一覧・スライサー・色付け・ダッシュボードの SQL は Access 方言（`Now`・`Nz`・`CStr`・`Val`）と、条件の読み方の関数
//! （`NumOf`・`ToDate`・`ToDateTime`・`SortKey`）を呼ぶ。答えは1箇所（`sort_order::num_of`・`datetext`）で、ここは
//! SQLite の値 ⇄ JSON の値の橋渡しだけ。
//!
//!   Now()       … 'YYYY-MM-DD HH:MM:SS[.ffffff]'（`datetime.now().isoformat(sep=' ')`）
//!   Nz(a, b)    … a が NULL なら b
//!   CStr(x)     … NULL は ''、ほかは `str(x)`
//!   Val(x)      … 先頭の数字だけ（読めなければ 0.0）
//!   NumOf(x)    … 数として読める値は REAL、読めなければ NULL
//!   ToDate(x)／ToDateTime(x)／SortKey(x) … `datetext`

use crate::datetext::{self, SortKey};
use crate::pyish::{py_float, py_str};
use crate::sort_order::num_of;
use regex::Regex;
use rusqlite::functions::{Context, FunctionFlags};
use rusqlite::types::{Value as Sql, ValueRef};
use rusqlite::{Connection, Result};
use serde_json::{json, Value};
use std::sync::LazyLock;

/// SQLite の値 → Python が関数へ渡す値と同じ形の JSON（BLOB は `bytes` の字面）。
pub fn json_of(v: ValueRef<'_>) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => json!(i),
        ValueRef::Real(f) => json!(f),
        ValueRef::Text(t) => Value::String(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => Value::String(format!("b'{}'", String::from_utf8_lossy(b))),
    }
}

fn owned(v: ValueRef<'_>) -> Sql {
    match v {
        ValueRef::Null => Sql::Null,
        ValueRef::Integer(i) => Sql::Integer(i),
        ValueRef::Real(f) => Sql::Real(f),
        ValueRef::Text(t) => Sql::Text(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => Sql::Blob(b.to_vec()),
    }
}

/// 値の並び（`filter_sql` が返す束縛値）→ SQLite の値。字・整数・小数・NULL・真偽（1／0）。
pub fn sql_of(v: &Value) -> Sql {
    match v {
        Value::Null => Sql::Null,
        Value::Bool(b) => Sql::Integer(i64::from(*b)),
        Value::Number(n) => n.as_i64().map(Sql::Integer).unwrap_or_else(|| Sql::Real(n.as_f64().unwrap_or(0.0))),
        Value::String(s) => Sql::Text(s.clone()),
        other => Sql::Text(other.to_string()),
    }
}

static VAL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*([+-]?\d+(?:\.\d+)?)").expect("Val の型"));

fn val_of(v: &Value) -> f64 {
    let t = if crate::pyish::truthy(v) { py_str(v) } else { String::new() };
    VAL_RE.captures(&t).and_then(|c| py_float(&c[1])).unwrap_or(0.0)
}

fn now_text() -> String {
    let n = chrono::Local::now();
    let micro = n.timestamp_subsec_micros() % 1_000_000;
    let base = n.format("%Y-%m-%d %H:%M:%S").to_string();
    if micro == 0 {
        base
    } else {
        format!("{base}.{micro:06}")
    }
}

fn arg(ctx: &Context<'_>, i: usize) -> Value {
    json_of(ctx.get_raw(i))
}

fn opt_text(o: Option<String>) -> Sql {
    o.map(Sql::Text).unwrap_or(Sql::Null)
}

/// 接続へ全部登録する。
pub fn register(c: &Connection) -> Result<()> {
    let plain = FunctionFlags::SQLITE_UTF8;
    let det = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
    c.create_scalar_function("Now", 0, plain, |_| Ok(now_text()))?;
    c.create_scalar_function("Nz", 2, plain, |ctx| {
        let a = ctx.get_raw(0);
        Ok(owned(if matches!(a, ValueRef::Null) { ctx.get_raw(1) } else { a }))
    })?;
    c.create_scalar_function("CStr", 1, plain, |ctx| {
        Ok(match arg(ctx, 0) {
            Value::Null => String::new(),
            v => py_str(&v),
        })
    })?;
    c.create_scalar_function("Val", 1, plain, |ctx| Ok(val_of(&arg(ctx, 0))))?;
    c.create_scalar_function("NumOf", 1, det, |ctx| Ok(num_of(&arg(ctx, 0)).map(Sql::Real).unwrap_or(Sql::Null)))?;
    c.create_scalar_function("ToDate", 1, det, |ctx| Ok(opt_text(datetext::to_date(&arg(ctx, 0)))))?;
    c.create_scalar_function("ToDateTime", 1, det, |ctx| Ok(opt_text(datetext::to_datetime(&arg(ctx, 0), &Value::Null))))?;
    c.create_scalar_function("SortKey", 1, det, |ctx| {
        Ok(match datetext::sort_key(&arg(ctx, 0)) {
            SortKey::Empty => Sql::Null,
            SortKey::Num(f) => Sql::Real(f),
            SortKey::Same(v) => sql_of(&v),
            SortKey::Text(s) => Sql::Text(s),
        })
    })?;
    Ok(())
}
