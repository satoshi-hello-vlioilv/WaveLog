//! 列レイアウトマスタと列レイアウト個人設定マスタを書く側（§9.770）。
//!
//! **この2表を書くのはここの1か所**（読む口は `list_read.rs`・§9.780）。Python の `routes/masters/columns.py` の
//! `POST /api/column-layout-master`・`POST /api/column-layout-master/scope` と `master_repo` の
//! `ensure_column_layout_table`・`ensure_column_layout_scope_table`・`column_layout_scope_set`・`set_column_layout`・
//! `_layout_column_maps` の写し。書く口は Rust が直に答える（Flask には無い）。
//!
//! 約束（Python と同じ）:
//!   * **送った項目だけ書く**（本文に鍵が在るかだけで決める。`hidden:[]`は「隠す列は無い」・鍵が無いのは「触っていない」）。
//!     `clear:true`は対象の設定を全部消す（全置換）。残す値は**同じ所有者の行**から取る
//!   * 所有者（空＝みんなのもの）の行だけを書き直す。誰の行かは`owner_of()`の1箇所（読む側と同じ答え）
//!   * 保存してよいかは端末の「表示列の編集」（`column_edit_check`）。切り替えは「自分の分」の操作
//!   * 共通→個人に切り替えるときは、いま見えている共通の設定を写してから切り替える。個人→共通へ戻しても個人の行は消さない
//!   * 表は**ここだけが作る**。読む側は表が無ければ空として読む

use crate::column_prefs::{column_format, column_width};
use crate::master_http::{body_of, reply_with, tx, user_id, write, Out};
use crate::pyish::{py_dumps_ordered, py_int_str, py_str, py_str_or_empty, py_strip, truthy};
use crate::table_def::{Fail, TableDef};
use crate::{Ask, Reply};
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

const LAYOUT: &str = "列レイアウトマスタ";
const SCOPE: &str = "列レイアウト個人設定マスタ";
const OWNER_INDEX: &str = "UX_列レイアウトマスタ_所有者";
const VALUE_ALIGNS: [&str; 4] = ["", "left", "center", "right"];
const HEAD_ALIGNS: [&str; 5] = ["", "follow", "left", "center", "right"];
const PLACE_UNITS: i64 = 96;
const PLACE_LINES: i64 = 4;
const PLACE_LEGACY_UNITS: i64 = 24;
/// 後から足した列（Python の `add_missing_columns` の並び）。
const EXTRA: [(&str, &str); 7] = [
    ("計算式", "TEXT"),
    ("幅固定", "INTEGER"),
    ("並べ替え", "TEXT"),
    ("値揃え", "TEXT"),
    ("見出し揃え", "TEXT"),
    ("配置", "TEXT"),
    ("所有者ID", "TEXT NOT NULL DEFAULT ''"),
];

fn layout_def() -> TableDef {
    TableDef::new(
        LAYOUT,
        "ID",
        &[
            ("対象", "TEXT"),
            ("列名", "TEXT"),
            ("表示名", "TEXT"),
            ("表示順", "INTEGER"),
            ("幅", "INTEGER"),
            ("表示", "INTEGER"),
            ("書式種別", "TEXT"),
            ("書式パターン", "TEXT"),
            ("小数桁", "INTEGER"),
            ("桁区切り", "INTEGER"),
            ("単位前", "TEXT"),
            ("単位後", "TEXT"),
            ("読み替えルール", "TEXT"),
        ],
        "[対象],[表示順],[ID]",
    )
    .expect("列レイアウトマスタの列")
}

fn scope_def() -> TableDef {
    TableDef::new(SCOPE, "設定ID", &[("利用者ID", "TEXT"), ("対象", "TEXT"), ("有効", "INTEGER")], "[利用者ID],[対象]")
        .expect("列レイアウト個人設定マスタの列")
}

/// 列レイアウトの表を用意する（無ければ作り、在れば足りない列と所有者入りの鍵を足す）。作ったときだけ true。
pub fn ensure_layout(c: &Connection) -> Result<bool, Fail> {
    let d = layout_def();
    let created = if d.exists(c)? {
        d.add_missing(c)?;
        false
    } else {
        d.create(c)?;
        true
    };
    let have = crate::master::columns(c, LAYOUT)?;
    for (name, ty) in EXTRA {
        if have.iter().any(|h| h == name) {
            continue;
        }
        match c.execute(&format!("ALTER TABLE [{LAYOUT}] ADD COLUMN [{name}] {ty}"), []) {
            Ok(_) => {}
            Err(e) if e.to_string().to_lowercase().contains("duplicate column name") => {}
            Err(e) => return Err(e.into()),
        }
    }
    // 鍵は(対象,列名)から(対象,列名,所有者ID)へ張り直す（所有者を足した以上、古い鍵では同じ列の個人設定を作れない）
    let mut st = c.prepare(&format!("PRAGMA index_list([{LAYOUT}])"))?;
    let idx = st.query_map([], |r| r.get::<_, String>(1))?.collect::<rusqlite::Result<Vec<_>>>()?;
    drop(st);
    if !idx.iter().any(|n| n == OWNER_INDEX) {
        c.execute(&format!("UPDATE [{LAYOUT}] SET [所有者ID]='' WHERE [所有者ID] IS NULL"), [])?;
        if idx.iter().any(|n| n == "UX_列レイアウトマスタ") {
            c.execute_batch("DROP INDEX [UX_列レイアウトマスタ]")?;
        }
        c.execute_batch(&format!("CREATE UNIQUE INDEX [{OWNER_INDEX}] ON [{LAYOUT}] ([対象],[列名],[所有者ID])"))?;
    }
    Ok(created)
}

/// 個人設定の表を用意する。作ったときだけ true。
pub fn ensure_scope(c: &Connection) -> Result<bool, Fail> {
    let d = scope_def();
    if d.exists(c)? {
        d.add_missing(c)?;
        return Ok(false);
    }
    d.create(c)?;
    c.execute_batch("CREATE UNIQUE INDEX [UX_列レイアウト個人設定マスタ] ON [列レイアウト個人設定マスタ] ([利用者ID],[対象])")?;
    Ok(true)
}

fn has_table(c: &Connection, name: &str) -> Result<bool, Fail> {
    let n: i64 = c.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?", [name], |r| r.get(0))?;
    Ok(n > 0)
}

fn s(v: &Value) -> String {
    py_strip(&py_str_or_empty(v)).to_string()
}

/// `int(値)`（読めなければ None）。
fn py_int(v: &Value) -> Option<i64> {
    match v {
        Value::Bool(b) => Some(i64::from(*b)),
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f.trunc() as i64)),
        Value::String(t) => py_int_str(t),
        _ => None,
    }
}

fn align_of(v: &Value, head: bool) -> String {
    let t = s(v).to_lowercase();
    let ok = if head { HEAD_ALIGNS.contains(&t.as_str()) } else { VALUE_ALIGNS.contains(&t.as_str()) };
    if ok {
        t
    } else {
        String::new()
    }
}

/// 保存できる配置へ整える。読めない・盤からはみ出す値は None（はみ出しを縮めて救わない）。
fn place_of(v: &Value) -> Option<Value> {
    let parsed;
    let v = if let Value::String(t) = v {
        if py_strip(t).is_empty() {
            return None;
        }
        parsed = serde_json::from_str::<Value>(t).ok()?;
        &parsed
    } else {
        v
    };
    let o = v.as_object()?;
    let get = |k: &str| o.get(k).cloned().unwrap_or(Value::Null);
    let (line, col, span) = (py_int(&get("line"))?, py_int(&get("col"))?, py_int(&get("span"))?);
    let u = get("u");
    let units = if truthy(&u) { py_int(&u)? } else { PLACE_LEGACY_UNITS };
    if units <= 0 || PLACE_UNITS % units != 0 {
        return None;
    }
    let k = PLACE_UNITS / units;
    let (col, span) = (col * k, span * k);
    if !((1..=PLACE_LINES).contains(&line) && (0..PLACE_UNITS).contains(&col) && (1..=PLACE_UNITS - col).contains(&span)) {
        return None;
    }
    Some(json!({"line": line, "col": col, "span": span, "u": PLACE_UNITS}))
}

fn cell(r: &rusqlite::Row, i: usize) -> Result<Value, Fail> {
    Ok(crate::sqlfn::json_of(r.get_ref(i)?))
}

fn empty_layout() -> Map<String, Value> {
    let mut m = Map::new();
    for k in ["order", "hidden", "locks"] {
        m.insert(k.into(), json!([]));
    }
    for k in ["widths", "names", "formats", "rules", "formulas", "sorts", "aligns", "places"] {
        m.insert(k.into(), json!({}));
    }
    m
}

/// 画面へ返す・残す値を引く形（Python の `column_layout_for`）。未設定なら空。
pub fn layout_for(c: &Connection, target: &str, owner: &str) -> Result<Map<String, Value>, Fail> {
    let target = target.trim();
    if target.is_empty() || !has_table(c, LAYOUT)? {
        return Ok(empty_layout());
    }
    let have = crate::master::columns(c, LAYOUT)?;
    let col = |n: &str| if have.iter().any(|h| h == n) { format!("[{n}]") } else { "NULL".to_string() };
    let sql = format!(
        "SELECT [列名],[表示順],[幅],{},{},{},{},{},{},{},{},{},{},{},{},{},{},{} FROM [{LAYOUT}] WHERE [対象]=? AND {} ORDER BY [表示順],[ID]",
        col("表示"), col("表示名"), col("書式種別"), col("書式パターン"), col("小数桁"), col("桁区切り"), col("単位前"), col("単位後"),
        col("読み替えルール"), col("計算式"), col("幅固定"), col("並べ替え"), col("値揃え"), col("見出し揃え"), col("配置"),
        if have.iter().any(|h| h == "所有者ID") { "[所有者ID]=?" } else { "?=?" }
    );
    let args: Vec<Value> =
        if have.iter().any(|h| h == "所有者ID") { vec![json!(target), json!(owner)] } else { vec![json!(target), json!(""), json!("")] };
    let mut st = c.prepare(&sql)?;
    let mut rows = st.query(params_from_iter(args.iter().map(crate::sqlfn::sql_of)))?;
    let (mut order, mut hidden, mut locks) = (Vec::new(), Vec::new(), Vec::new());
    let (mut widths, mut names, mut formats, mut rules, mut formulas, mut sorts, mut aligns, mut places) =
        (Map::new(), Map::new(), Map::new(), Map::new(), Map::new(), Map::new(), Map::new(), Map::new());
    while let Some(r) = rows.next()? {
        let name = s(&cell(r, 0)?);
        if name.is_empty() {
            continue;
        }
        order.push(json!(name));
        let w = cell(r, 2)?;
        if !matches!(w, Value::Null) && w != json!("") {
            if let Some(n) = py_int(&w) {
                widths.insert(name.clone(), json!(n));
            }
        }
        let shown = cell(r, 3)?;
        if !shown.is_null() && !truthy(&shown) {
            hidden.push(json!(name));
        }
        let label = s(&cell(r, 4)?);
        if !label.is_empty() {
            names.insert(name.clone(), json!(label));
        }
        let raw = json!({"kind": cell(r, 5)?, "pattern": cell(r, 6)?, "decimals": cell(r, 7)?, "thousands": cell(r, 8)?,
                         "prefix": cell(r, 9)?, "suffix": cell(r, 10)?});
        if let Some(f) = column_format(&raw) {
            formats.insert(name.clone(), f);
        }
        let rule = s(&cell(r, 11)?);
        if !rule.is_empty() {
            rules.insert(name.clone(), json!(rule));
        }
        let formula = cell(r, 12)?;
        if !formula.is_null() {
            formulas.insert(name.clone(), json!(s(&formula)));
        }
        let lock = cell(r, 13)?;
        if !lock.is_null() && truthy(&lock) {
            locks.push(json!(name));
        }
        if let Some(spec) = crate::sort_order::normalize_spec(&cell(r, 14)?) {
            sorts.insert(name.clone(), spec.to_value());
        }
        let (va, ha) = (align_of(&cell(r, 15)?, false), align_of(&cell(r, 16)?, true));
        if !va.is_empty() || !ha.is_empty() {
            aligns.insert(name.clone(), json!({"data": va, "head": ha}));
        }
        if let Some(p) = place_of(&cell(r, 17)?) {
            places.insert(name.clone(), p);
        }
    }
    let mut m = Map::new();
    for (k, v) in [
        ("order", Value::Array(order)),
        ("widths", Value::Object(widths)),
        ("hidden", Value::Array(hidden)),
        ("names", Value::Object(names)),
        ("formats", Value::Object(formats)),
        ("rules", Value::Object(rules)),
        ("formulas", Value::Object(formulas)),
        ("locks", Value::Array(locks)),
        ("sorts", Value::Object(sorts)),
        ("aligns", Value::Object(aligns)),
        ("places", Value::Object(places)),
    ] {
        m.insert(k.into(), v);
    }
    Ok(m)
}

/// その人がその一覧で個人の設定を使っているか。利用者IDが空なら必ず共通。
fn is_personal(c: &Connection, target: &str, uid: &str) -> Result<bool, Fail> {
    let (uid, target) = (uid.trim(), target.trim());
    if uid.is_empty() || target.is_empty() || !has_table(c, SCOPE)? {
        return Ok(false);
    }
    let mut st = c.prepare(&format!("SELECT [有効] FROM [{SCOPE}] WHERE [利用者ID]=? AND [対象]=?"))?;
    let mut rows = st.query([uid, target])?;
    Ok(match rows.next()? {
        Some(r) => truthy(&cell(r, 0)?),
        None => false,
    })
}

/// その読み書きが**どの所有者の行**に当たるか（''＝みんなのもの）。読む側・書く側・切り替える側がすべてここを通る。
pub(crate) fn owner_of(c: &Connection, target: &str, uid: &str) -> Result<String, Fail> {
    Ok(if is_personal(c, target, uid)? { uid.trim().to_string() } else { String::new() })
}

/// 保存されている対象の並び（名前順・みんなのものだけ＝持ち出し用。誰かの好みを配らない）。
pub fn targets(c: &Connection) -> Result<Vec<String>, Fail> {
    if !has_table(c, LAYOUT)? {
        return Ok(Vec::new());
    }
    let owned = crate::master::columns(c, LAYOUT)?.iter().any(|h| h == "所有者ID");
    let filter = if owned { "WHERE [所有者ID]=''" } else { "" };
    let mut st = c.prepare(&format!("SELECT DISTINCT [対象] FROM [{LAYOUT}] {filter} ORDER BY [対象]"))?;
    let mut rows = st.query([])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let t = s(&cell(r, 0)?);
        if !t.is_empty() {
            out.push(t);
        }
    }
    Ok(out)
}

fn personal_targets(c: &Connection, uid: &str) -> Result<Vec<Value>, Fail> {
    let uid = uid.trim();
    if uid.is_empty() || !has_table(c, SCOPE)? {
        return Ok(Vec::new());
    }
    let mut st = c.prepare(&format!("SELECT [対象] FROM [{SCOPE}] WHERE [利用者ID]=? AND [有効]<>0 ORDER BY [対象]"))?;
    let mut rows = st.query([uid])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let t = s(&cell(r, 0)?);
        if !t.is_empty() {
            out.push(json!(t));
        }
    }
    Ok(out)
}

fn clip50(t: &str) -> String {
    t.chars().take(50).collect()
}

/// 共通⇄個人を切り替える。戻り値は切り替えた後が個人かどうか。個人にするときは共通を写してから（個人の行がまだ無いとき）。
fn scope_set(c: &Connection, target: &str, uid: &str, personal: bool, updated_by: &str) -> Result<bool, Fail> {
    let (uid, target) = (uid.trim(), target.trim());
    if uid.is_empty() || target.is_empty() {
        return Ok(false);
    }
    ensure_scope(c)?;
    let by = clip50(if updated_by.is_empty() { uid } else { updated_by });
    if personal {
        ensure_layout(c)?;
        let n: i64 =
            c.query_row(&format!("SELECT COUNT(*) FROM [{LAYOUT}] WHERE [対象]=? AND [所有者ID]=?"), [target, uid], |r| r.get(0))?;
        if n == 0 {
            let have = crate::master::columns(c, LAYOUT)?;
            let copy: Vec<String> = have
                .into_iter()
                .filter(|n| !["ID", "所有者ID", "登録者ID", "更新者ID", "登録日時", "更新日時"].contains(&n.as_str()))
                .collect();
            if !copy.is_empty() {
                let cols = copy.iter().map(|n| format!("[{n}]")).collect::<Vec<_>>().join(",");
                c.execute(
                    &format!(
                        "INSERT INTO [{LAYOUT}] ({cols},[所有者ID],[登録者ID],[更新者ID],[登録日時],[更新日時]) \
                         SELECT {cols},?,?,?,Now(),Now() FROM [{LAYOUT}] WHERE [対象]=? AND [所有者ID]=?"
                    ),
                    rusqlite::params![uid, by, by, target, ""],
                )?;
            }
        }
    }
    let flag: i64 = if personal { -1 } else { 0 };
    let id: Option<i64> =
        c.query_row(&format!("SELECT [設定ID] FROM [{SCOPE}] WHERE [利用者ID]=? AND [対象]=?"), [uid, target], |r| r.get(0)).ok();
    match id {
        Some(id) => {
            c.execute(
                &format!("UPDATE [{SCOPE}] SET [有効]=?,[更新者ID]=?,[更新日時]=Now() WHERE [設定ID]=?"),
                rusqlite::params![flag, by, id],
            )?;
        }
        None => {
            c.execute(
                &format!("INSERT INTO [{SCOPE}] ([利用者ID],[対象],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,?,Now(),Now())"),
                rusqlite::params![uid, target, flag, by, by],
            )?;
        }
    }
    Ok(personal)
}

/// 書く項目（本文）。`fields`が None なら全部を引数の値にする（全置換）。
struct Given {
    order: Value,
    widths: Value,
    hidden: Value,
    names: Value,
    formats: Value,
    rules: Value,
    formulas: Value,
    locks: Value,
    sorts: Value,
    aligns: Value,
    places: Value,
}

fn dict(v: &Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

fn list(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

/// 対象の行を書き直す。渡された順がそのまま表示順。戻り値は並びに載せた列の数。
fn set_layout(c: &Connection, target: &str, g: Given, uid: &str, owner: &str, fields: Option<&BTreeSet<String>>) -> Result<i64, Fail> {
    ensure_layout(c)?;
    let target = target.trim();
    let mut g = g;
    if let Some(own) = fields {
        // 残す値は同じ所有者の行から取る（共通から取ると、個人設定を1項目だけ触った瞬間に残りが共通の値で塗り替わる）
        let keep = layout_for(c, target, owner)?;
        let k = |n: &str| keep.get(n).cloned().unwrap_or(Value::Null);
        for (name, slot) in [
            ("order", &mut g.order),
            ("widths", &mut g.widths),
            ("hidden", &mut g.hidden),
            ("names", &mut g.names),
            ("formats", &mut g.formats),
            ("rules", &mut g.rules),
            ("formulas", &mut g.formulas),
            ("locks", &mut g.locks),
            ("sorts", &mut g.sorts),
            ("aligns", &mut g.aligns),
            ("places", &mut g.places),
        ] {
            if !own.contains(name) {
                *slot = k(name);
            }
        }
    }
    let widths = dict(&g.widths);
    let hide: BTreeSet<String> = list(&g.hidden).iter().map(s).filter(|t| !t.is_empty()).collect();
    let label = dict(&g.names);
    let fmt = dict(&g.formats);
    let rule = dict(&g.rules);
    let formula = dict(&g.formulas);
    let lock: BTreeSet<String> = list(&g.locks).iter().map(s).filter(|t| !t.is_empty()).collect();
    // 並べ替え・揃え・配置は、どれも既定の行は持たない
    let mut sortspec = Map::new();
    for (k, v) in dict(&g.sorts) {
        let txt = crate::sort_order::spec_json(&v);
        if !txt.is_empty() {
            sortspec.insert(py_strip(&k).to_string(), json!(txt));
        }
    }
    let mut align = Map::new();
    for (k, v) in dict(&g.aligns) {
        let Some(o) = v.as_object() else { continue };
        let (va, ha) = (align_of(o.get("data").unwrap_or(&Value::Null), false), align_of(o.get("head").unwrap_or(&Value::Null), true));
        if !va.is_empty() || !ha.is_empty() {
            align.insert(py_strip(&k).to_string(), json!({"data": va, "head": ha}));
        }
    }
    let mut place = Map::new();
    for (k, v) in dict(&g.places) {
        if let Some(p) = place_of(&v) {
            if !py_strip(&k).is_empty() {
                place.insert(py_strip(&k).to_string(), p);
            }
        }
    }
    c.execute(&format!("DELETE FROM [{LAYOUT}] WHERE [対象]=? AND [所有者ID]=?"), [target, owner])?;

    let write_row = |name: &str, seq: i64| -> Result<(), Fail> {
        let f = fmt.get(name).and_then(column_format);
        let fget = |k: &str| f.as_ref().and_then(|f| f.get(k).cloned()).unwrap_or(Value::Null);
        let a = align.get(name).cloned().unwrap_or(Value::Null);
        let text_or_null = |v: Value| -> Value {
            if truthy(&v) {
                v
            } else {
                Value::Null
            }
        };
        let label_t = s(label.get(name).unwrap_or(&Value::Null));
        let rule_t = s(rule.get(name).unwrap_or(&Value::Null));
        let width = column_width(widths.get(name).unwrap_or(&Value::Null))?;
        let vals: Vec<Value> = vec![
            json!(target),
            json!(name),
            if label_t.is_empty() { Value::Null } else { json!(label_t) },
            json!(seq),
            width.map(Value::from).unwrap_or(Value::Null),
            json!(if hide.contains(name) { 0 } else { -1 }),
            text_or_null(fget("kind")),
            text_or_null(fget("pattern")),
            fget("decimals"),
            if f.is_some() { json!(if truthy(&fget("thousands")) { -1 } else { 0 }) } else { Value::Null },
            text_or_null(fget("prefix")),
            text_or_null(fget("suffix")),
            if rule_t.is_empty() { Value::Null } else { json!(rule_t) },
            // 空文字はそのまま空文字で書く（NULL にすると計算列でなくなる）
            if formula.contains_key(name) { json!(s(formula.get(name).unwrap_or(&Value::Null))) } else { Value::Null },
            json!(if lock.contains(name) { -1 } else { 0 }),
            text_or_null(sortspec.get(name).cloned().unwrap_or(Value::Null)),
            text_or_null(a.get("data").cloned().unwrap_or(Value::Null)),
            text_or_null(a.get("head").cloned().unwrap_or(Value::Null)),
            place.get(name).map(|p| json!(py_dumps_ordered(p))).unwrap_or(Value::Null),
            json!(owner),
            json!(uid),
            json!(uid),
        ];
        c.execute(
            &format!(
                "INSERT INTO [{LAYOUT}] ([対象],[列名],[表示名],[表示順],[幅],[表示],[書式種別],[書式パターン],[小数桁],[桁区切り],[単位前],[単位後],\
                 [読み替えルール],[計算式],[幅固定],[並べ替え],[値揃え],[見出し揃え],[配置],[所有者ID],[登録者ID],[更新者ID],[登録日時],[更新日時]) \
                 VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,Now(),Now())"
            ),
            params_from_iter(vals.iter().map(crate::sqlfn::sql_of)),
        )?;
        Ok(())
    };

    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut seq = 0;
    for v in list(&g.order) {
        let name = s(&v);
        if name.is_empty() || seen.contains(&name) {
            continue;
        }
        seq += 1;
        seen.insert(name.clone());
        write_row(&name, seq)?;
    }
    // 並びに載っていない列でも、幅・表示名・書式・非表示のどれかが指定されていれば残す（表示順は末尾扱いの0）
    let mut extra: Vec<String> = Vec::new();
    for m in [&widths, &label, &fmt, &rule, &formula, &sortspec, &align, &place] {
        extra.extend(m.keys().cloned());
    }
    extra.extend(hide.iter().cloned());
    extra.extend(lock.iter().cloned());
    for name in extra {
        let name = py_strip(&name).to_string();
        if name.is_empty() || seen.contains(&name) {
            continue;
        }
        seen.insert(name.clone());
        write_row(&name, 0)?;
    }
    Ok(seq)
}

fn text(x: &Map<String, Value>, key: &str) -> String {
    match x.get(key) {
        None | Some(Value::Null) => String::new(),
        Some(v) => py_strip(&py_str(v)).to_string(),
    }
}

fn bad(m: &str) -> Result<Out, Fail> {
    Ok(Out { status: 400, body: json!({"error": m}) })
}

fn denied(level: &Value, owner: &str, target: &str) -> Option<Out> {
    let (ok, why) = crate::edit_levels::column_edit_check(level, &json!(owner), &json!(target));
    (!ok).then(|| Out { status: 403, body: json!({"error": why, "code": "column-edit"}) })
}

/// `POST /api/column-layout-master`（送った項目だけ書く）。
pub fn save_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let target = text(&x, "target");
    let r = write("masters.column_layout_master_save", &uid, |c| {
        if target.is_empty() {
            return bad("対象(target)を指定してください。");
        }
        let get = |k: &str| x.get(k).cloned().unwrap_or(Value::Null);
        let (order, widths, hidden, locks) = (get("order"), get("widths"), get("hidden"), get("locks"));
        let clear = {
            let t = py_str_or_empty(&get("clear")).to_lowercase();
            ["1", "true", "yes"].contains(&t.as_str()) || get("clear") == json!(true)
        };
        let mut fields: BTreeSet<String> =
            ["order", "widths", "hidden", "names", "formats", "rules", "formulas", "locks", "sorts", "aligns", "places"]
                .iter()
                .filter(|k| x.contains_key(**k))
                .map(|k| k.to_string())
                .collect();
        if clear {
            fields.clear();
        }
        if !order.is_null() && !order.is_array() {
            return bad("並び(order)の指定が不正です。");
        }
        if !widths.is_null() && !widths.is_object() {
            return bad("列幅(widths)の指定が不正です。");
        }
        if !hidden.is_null() && !hidden.is_array() {
            return bad("非表示列(hidden)の指定が不正です。");
        }
        if !locks.is_null() && !locks.is_array() {
            return bad("幅を固定する列(locks)の指定が不正です。");
        }
        // 読むときと同じ1箇所で所有者を決める（別々に決めると「画面には個人の並びが出ているのに保存は共通へ行く」が作れる）
        let owner = owner_of(c, &target, &uid)?;
        if let Some(d) = denied(&crate::schedule_display::column_edit_level(c), &owner, &target) {
            return Ok(d);
        }
        let obj = |k: &str| if get(k).is_object() { get(k) } else { json!({}) };
        let g = Given {
            order: if order.is_array() { order } else { json!([]) },
            widths: if widths.is_object() { widths } else { json!({}) },
            hidden: if hidden.is_array() { hidden } else { json!([]) },
            names: obj("names"),
            formats: obj("formats"),
            rules: obj("rules"),
            formulas: obj("formulas"),
            locks: if locks.is_array() { locks } else { json!([]) },
            sorts: obj("sorts"),
            aligns: obj("aligns"),
            places: obj("places"),
        };
        let n = tx(c, || set_layout(c, &target, g, &uid, &owner, if clear { None } else { Some(&fields) }))?;
        let personal = !owner.is_empty();
        Ok(Out {
            status: 200,
            body: json!({"ok": true, "target": target, "columns": n, "updated_by": uid,
                         "scope": if personal { "personal" } else { "common" },
                         "message": if personal { "自分だけの表示の並びを保存しました。" } else { "表示の並びを保存しました。" }}),
        })
    });
    reply_with(r, "列レイアウト保存失敗")
}

/// `POST /api/column-layout-master/scope`（その一覧の列を「みんなと同じ／自分だけ」で切り替える）。
pub fn scope_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let target = text(&x, "target");
    let scope = text(&x, "scope").to_lowercase();
    let r = write("masters.column_layout_master_scope", &uid, |c| {
        if target.is_empty() {
            return bad("対象(target)を指定してください。");
        }
        if uid.is_empty() {
            // 押せるのに何も起きないボタンを残さない（画面はこの理由をそのまま出す）
            return bad("利用者IDが分からないため、自分だけの設定は持てません。この端末のログインIDを取得できていない可能性があります。");
        }
        if scope != "common" && scope != "personal" {
            return bad("scopeは'common'か'personal'を指定してください。");
        }
        // 切り替えは「自分の分」の操作（みんなの分は書かない）。変更不可の端末だけ断る
        let level = crate::schedule_display::column_edit_level(c);
        if let Some(d) = denied(&level, &uid, &target) {
            return Ok(d);
        }
        let (personal, layout, mine) = tx(c, || {
            let personal = scope_set(c, &target, &uid, scope == "personal", &uid)?;
            let layout = layout_for(c, &target, if personal { &uid } else { "" })?;
            Ok((personal, layout, personal_targets(c, &uid)?))
        })?;
        let mut body = Map::new();
        body.insert("ok".into(), json!(true));
        body.insert("target".into(), json!(target));
        body.insert("scope".into(), json!(if personal { "personal" } else { "common" }));
        body.insert("personalTargets".into(), Value::Array(mine));
        body.insert("canPersonalize".into(), json!(true));
        if let Some(e) = crate::edit_levels::column_edit_for_target(&level, &json!(target)).as_object() {
            body.extend(e.clone());
        }
        body.insert(
            "message".into(),
            json!(if personal {
                "この一覧の列は、これから自分だけの設定になります。（いまの見え方を写してあるので、続きから直せます）"
            } else {
                "この一覧の列は、みんなと同じ設定に戻りました。（自分だけの設定は消していないので、いつでも戻せます）"
            }),
        );
        body.extend(layout);
        Ok(Out { status: 200, body: Value::Object(body) })
    });
    reply_with(r, "列レイアウトの切り替えに失敗")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::sqlfn::register(&c).unwrap();
        c
    }

    fn given(order: Value) -> Given {
        Given {
            order,
            widths: json!({}),
            hidden: json!([]),
            names: json!({}),
            formats: json!({}),
            rules: json!({}),
            formulas: json!({}),
            locks: json!([]),
            sorts: json!({}),
            aligns: json!({}),
            places: json!({}),
        }
    }

    #[test]
    fn place_rules() {
        assert_eq!(place_of(&json!({"line": 1, "col": 0, "span": 5})).unwrap(), json!({"line": 1, "col": 0, "span": 20, "u": 96}));
        assert!(place_of(&json!({"line": 5, "col": 0, "span": 1, "u": 96})).is_none());
        assert!(place_of(&json!({"line": 1, "col": 90, "span": 10, "u": 96})).is_none());
        assert!(place_of(&json!("")).is_none());
        assert!(place_of(&json!({"line": 1, "col": 0, "span": 1, "u": 7})).is_none());
    }

    #[test]
    fn keeps_unsent_fields_of_same_owner() {
        let c = conn();
        let mut g = given(json!(["A", "B"]));
        g.widths = json!({"A": 100});
        assert_eq!(set_layout(&c, "list:X:T", g, "u", "", None).unwrap(), 2);
        // 並びだけ送る → 幅は残る
        let only: BTreeSet<String> = ["order".to_string()].into();
        set_layout(&c, "list:X:T", given(json!(["B", "A"])), "u", "", Some(&only)).unwrap();
        let l = layout_for(&c, "list:X:T", "").unwrap();
        assert_eq!(l["order"], json!(["B", "A"]));
        assert_eq!(l["widths"], json!({"A": 100}));
        // 個人の行は共通と別
        set_layout(&c, "list:X:T", given(json!(["Z"])), "u", "u", Some(&only)).unwrap();
        assert_eq!(layout_for(&c, "list:X:T", "").unwrap()["order"], json!(["B", "A"]));
        assert_eq!(layout_for(&c, "list:X:T", "u").unwrap()["order"], json!(["Z"]));
    }

    #[test]
    fn column_edit_levels_decide() {
        let code = |lv: &str, owner: &str, target: &str| denied(&json!(lv), owner, target).map(|d| d.status);
        // 変更不可は自分の分も断る・自分の分だけはみんなの分を断る・編集可は通す
        assert_eq!(code("変更不可", "u", "list:A:B"), Some(403));
        assert_eq!(code("変更不可", "", "list:A:B"), Some(403));
        assert_eq!(code("自分の分だけ", "", "list:A:B"), Some(403));
        assert_eq!(code("自分の分だけ", "u", "list:A:B"), None);
        assert_eq!(code("編集可", "", "list:A:B"), None);
        assert_eq!(code("", "", "list:A:B"), None);
        // 帳票の紙（report:）には段を掛けない（別のマスタの軸）
        assert_eq!(code("変更不可", "", "report:A"), None);
    }

    #[test]
    fn old_table_gets_owner_key_and_extra_columns() {
        let c = conn();
        c.execute_batch(
            "CREATE TABLE [列レイアウトマスタ] ([ID] INTEGER PRIMARY KEY AUTOINCREMENT, [対象] TEXT, [列名] TEXT, [表示順] INTEGER, [幅] INTEGER, \
             [登録日時] DATETIME, [更新日時] DATETIME); CREATE UNIQUE INDEX [UX_列レイアウトマスタ] ON [列レイアウトマスタ] ([対象],[列名]); \
             INSERT INTO [列レイアウトマスタ] ([対象],[列名],[表示順],[幅]) VALUES ('t','a',1,100);",
        )
        .unwrap();
        assert!(!ensure_layout(&c).unwrap());
        let have = crate::master::columns(&c, LAYOUT).unwrap();
        for n in ["表示", "計算式", "幅固定", "並べ替え", "値揃え", "見出し揃え", "配置", "所有者ID", "登録者ID", "更新者ID"]
        {
            assert!(have.iter().any(|h| h == n), "{n}");
        }
        let owner: String = c.query_row("SELECT [所有者ID] FROM [列レイアウトマスタ]", [], |r| r.get(0)).unwrap();
        assert_eq!(owner, "");
        let idx: Vec<String> = c
            .prepare("PRAGMA index_list([列レイアウトマスタ])")
            .unwrap()
            .query_map([], |r| r.get(1))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(idx.contains(&OWNER_INDEX.to_string()) && !idx.contains(&"UX_列レイアウトマスタ".to_string()));
        // 古い行もそのまま読める（共通の行として）
        assert_eq!(layout_for(&c, "t", "").unwrap()["widths"], json!({"a": 100}));
        assert!(!ensure_layout(&c).unwrap());
    }

    #[test]
    fn scope_copies_common_when_going_personal() {
        let c = conn();
        set_layout(&c, "list:X:T", given(json!(["A", "B"])), "admin", "", None).unwrap();
        assert!(scope_set(&c, "list:X:T", "me", true, "me").unwrap());
        assert!(is_personal(&c, "list:X:T", "me").unwrap());
        assert_eq!(layout_for(&c, "list:X:T", "me").unwrap()["order"], json!(["A", "B"]));
        assert!(!scope_set(&c, "list:X:T", "me", false, "me").unwrap());
        assert_eq!(owner_of(&c, "list:X:T", "me").unwrap(), "");
        // 個人の行は消さない
        assert_eq!(layout_for(&c, "list:X:T", "me").unwrap()["order"], json!(["A", "B"]));
        assert!(!scope_set(&c, "list:X:T", "", true, "").unwrap());
    }
}
