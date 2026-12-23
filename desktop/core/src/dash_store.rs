//! ダッシュボードの組み・セット・外した組み込みの置き場（§9.628・§9.795）: `/api/dashboards`・`/api/dashboard-sets`・`/api/dashboards-hidden`。
//!
//! 1行＝`ダッシュボードマスタ`の1行。元は dash（組み）・dashset（セット＝組みの束）・dashoff（外した組み込み）。
//! 範囲は 共通デフォルト（開発者だけが書く）・共通（マスタを書ける端末）・ID（本人だけが見て・書く）。
//! ★標準は置き場ごとに1つで、開くのは「自分の★ → 共通の★ → 共通デフォルトの★ → 組み込みの既定」の順。
//! 組み込み（`dash_builtins.json`）は書き換えない。同じ名前で置けば入れ替え（`replaces`）、外すのは dashoff の行。
//!
//! 中身の決まりは `dash_layout.rs`、行を書くのは `dashboard_master.rs`（名前の重なり・版・★の付け替え）。

use crate::dash_layout::{at, body_object, builtin_list, builtins, clean_layout, empty_layout, full, grid, is_builtin, list, trimmed, Obj};
use crate::dashboard_master::{self as dm, Row, Stop};
use crate::master_http::{body_of, open_master, reply_with, tx, write, Out};
use crate::pyish::{py_dumps, py_dumps_ordered, py_int_str, py_str, py_str_or_empty, py_strip, take_chars, truthy};
use crate::table_def::Fail;
use crate::{error_reply, Ask, Reply};
use fancy_regex::Regex;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::sync::LazyLock;

const LAYOUT: &str = dm::LAYOUT_SOURCE;
const SET: &str = dm::SET_SOURCE;
const HIDE: &str = "dashoff";
const HIDE_NAME: &str = "外した組み込み";
/// 画面の言葉 → マスタの値（並びは一覧に出す順）。
const SCOPES: [(&str, &str); 3] = [("me", dm::SCOPE_ME), ("all", "共通"), ("default", "共通デフォルト")];
const MAX_SET_ITEMS: usize = 12;
static SET_ITEM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:\d{1,9}|b:[A-Za-z0-9_-]{1,32})$").expect("決まった式"));

/// この問い合わせの人: ログインID・共通を書けるか・共通デフォルトを書けるか（開発者）。
pub struct Who {
    pub login: String,
    pub common: bool,
    pub default: bool,
}

impl Who {
    fn now() -> Who {
        let flags = crate::plan_live::live_flags();
        let caps = crate::edit_levels::master_edit_capabilities(&flags["role"], &flags["masterEditStored"]);
        Who {
            login: py_str_or_empty(&crate::identity::current_login_id(&crate::plan_live::login_values)),
            common: truthy(&caps["canEditFieldMaster"]),
            default: crate::roles::normalize_role(&flags["role"]) == "開発者",
        }
    }

    fn mine(&self, row: &Row) -> bool {
        !self.login.is_empty() && dm::text(row, "ログインID") == self.login
    }

    fn sees(&self, row: &Row) -> bool {
        match dm::text(row, "範囲").as_str() {
            "共通" | "共通デフォルト" => true,
            dm::SCOPE_ME => self.mine(row),
            _ => false,
        }
    }

    fn can_edit(&self, row: &Row) -> bool {
        match scope_of(row) {
            "default" => self.default,
            "all" => self.common,
            _ => self.mine(row),
        }
    }

    fn gate(&self, row: &Row, what: &str) -> Result<(), Stop> {
        if self.can_edit(row) {
            return Ok(());
        }
        Err(Stop::Forbidden(match scope_of(row) {
            "default" => format!("全員の既定の{what}を書き換えられるのは、開発者だけです。全員（共通）か自分だけに保存してください。"),
            "all" => format!(
                "全員（共通）の{what}を書き換えられるのは、マスタを書ける端末（マスタ編集が「部分的編集可」以上）だけです。自分だけに保存してください。"
            ),
            _ => format!("ほかの ID の{what}は書き換えられません。"),
        }))
    }
}

fn scope_of(row: &Row) -> &'static str {
    let v = dm::text(row, "範囲");
    SCOPES.iter().find(|s| s.1 == v).map_or("me", |s| s.0)
}

fn source_is(row: &Row, source: &str) -> bool {
    dm::text(row, "元") == source
}

fn layout_err(m: String) -> Stop {
    Stop::Layout(m)
}

// ---------------------------------------------------------------- 画面から来た値 → マスタの行
/// 名前・置き場・中身・★標準・備考。`partial` は直すとき（来た物だけ・置き場は変えない）。
fn row_of(d: &Obj, login: &str, source: &str, partial: bool, body: impl Fn(&Value) -> Result<String, String>) -> Result<Row, String> {
    let has = |k: &str| !partial || d.contains_key(k);
    let mut row = Row::new();
    let mut put = |k: &str, v: String| row.insert(k.into(), json!(v));
    if has("name") {
        let name = trimmed(d, "name", usize::MAX);
        if name.is_empty() {
            return Err("名前を入れてください。".into());
        }
        if name.chars().count() > 40 {
            return Err("名前は 40 字までです。".into());
        }
        put("名前", name);
    }
    if !partial {
        let scope = at(d, "scope").as_str().and_then(|s| SCOPES.iter().find(|x| x.0 == s));
        let Some((key, stored)) = scope else { return Err("置き場（all か me）が違います。".into()) };
        if *key == "me" && login.is_empty() {
            return Err("ログイン ID が分からないので、ID ごとには保存できません。".into());
        }
        put("元", source.into());
        put("範囲", (*stored).into());
        put("ログインID", if *key == "me" { login.into() } else { String::new() });
    }
    if has("body") {
        put("中身", body(at(d, "body"))?);
    }
    if has("standard") {
        put("標準", if truthy(at(d, "standard")) { "1" } else { "" }.into());
    }
    if has("note") {
        put("備考", take_chars(&py_str_or_empty(at(d, "note")), 200));
    }
    Ok(row)
}

fn layout_text(v: &Value) -> Result<String, String> {
    clean_layout(v).map(|b| py_dumps(&b))
}

/// セットの中身: {items: [組みの id（数の字）か組み込みの "b:鍵"]}（並びがタブの順）。
pub fn clean_set(v: &Value) -> Result<Value, String> {
    let b = match v {
        Value::String(s) => serde_json::from_str(s).map_err(|_| "セットの中身の形が違います。")?,
        v => v.clone(),
    };
    let b = b.as_object().cloned().unwrap_or_default(); // 辞書でなければ「1つも入っていない」
    let mut items: Vec<String> = Vec::new();
    for x in list(&b, "items").iter().map(py_str) {
        if full(&SET_ITEM, &x) && !items.contains(&x) {
            items.push(x);
        }
    }
    if items.is_empty() {
        return Err("セットに入れるダッシュボードを 1 つ以上選んでください。".into());
    }
    if items.len() > MAX_SET_ITEMS {
        return Err(format!("セットに入れられるダッシュボードは {MAX_SET_ITEMS} までです。"));
    }
    Ok(json!({"items": items}))
}

fn set_text(v: &Value) -> Result<String, String> {
    clean_set(v).map(|b| py_dumps_ordered(&b))
}

/// 外した組み込みの鍵（知らない鍵・重なりは捨てる）。読めない中身は「外していない」。
fn hidden_keys(v: &[Value]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for k in v.iter().map(py_str) {
        if is_builtin(&k) && !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

/// 組み込みと同じ名前で、自分の ID か共通デフォルトに置く行なら、その組み込みの鍵。
/// 共通は組み込みより先に並ぶ別の段なので入れ替えない。
fn builtin_named(row: &Row) -> Option<&'static str> {
    if !matches!(scope_of(row), "default" | "me") || (scope_of(row) == "me" && dm::text(row, "範囲") != dm::SCOPE_ME) {
        return None;
    }
    let name = dm::text(row, "名前");
    builtin_list().find(|b| b.1 == py_strip(&name)).map(|b| b.0)
}

fn body_text(row: &Row) -> Value {
    json!(Some(dm::text(row, "中身")).filter(|s| !s.is_empty()).unwrap_or_else(|| "{}".into()))
}

/// 組み込みと同じ名前で置く物は、その組み込みの代わりにする（中身の`replaces`）。`old` は直すときの前の行
/// （名前だけ・★だけを直すときも、前の中身に入れて書く）。
fn with_replace(mut row: Row, old: Option<&Row>) -> Result<Row, String> {
    let mut whole = old.cloned().unwrap_or_default();
    whole.extend(row.clone());
    let Some(key) = builtin_named(&whole) else { return Ok(row) };
    let mut body = clean_layout(&body_text(&whole))?;
    if body["replaces"] != key {
        body["replaces"] = json!(key);
        row.insert("中身".into(), json!(layout_text(&body)?));
    }
    Ok(row)
}

// ---------------------------------------------------------------- マスタの行 → 画面の形
fn view(row: &Row, who: &Who, body: Value) -> Value {
    let get = |k: &str, d: Value| row.get(k).cloned().unwrap_or(d);
    json!({"id": get("id", Value::Null), "name": get("名前", json!("")), "source": get("元", json!("")), "scope": scope_of(row),
           "login": get("ログインID", json!("")), "standard": dm::text(row, "標準") == "1", "body": body, "note": get("備考", json!("")),
           "rev": get("rev", json!(1)), "updatedAt": get("updated_at", json!("")), "updatedBy": get("updated_by", json!({})),
           "canEdit": who.can_edit(row), "builtin": false})
}

fn layout_view(row: &Row, who: &Who) -> Value {
    view(row, who, clean_layout(&body_text(row)).unwrap_or_else(|_| empty_layout()))
}

fn set_view(row: &Row, who: &Who) -> Value {
    view(row, who, clean_set(&body_text(row)).unwrap_or_else(|_| json!({"items": []})))
}

/// この人・この元で開く★標準（自分 → 共通 → 共通デフォルト）。
fn standard_of(rows: &[Row]) -> Value {
    SCOPES
        .iter()
        .find_map(|s| rows.iter().find(|r| dm::text(r, "標準") == "1" && dm::text(r, "範囲") == s.1))
        .and_then(|r| r.get("id").cloned())
        .unwrap_or(Value::Null)
}

/// 見える行を、自分 → 共通 → 共通デフォルト（同じ中は名前の順）で画面の形に。
fn listed(rows: &[Row], f: impl Fn(&Row) -> Value) -> Vec<Value> {
    let mut items: Vec<Value> = rows.iter().map(f).collect();
    items.sort_by_key(|x| (SCOPES.iter().position(|s| x["scope"] == s.0), x["name"].as_str().unwrap_or("").to_string()));
    items
}

/// 一覧に出さない組み込み: （外した鍵と置き場・入れ替えた鍵）。
fn builtin_skip(rows: &[Row]) -> (Vec<(String, &'static str)>, Vec<String>) {
    let (mut off, mut swapped): (Vec<(String, &'static str)>, Vec<String>) = (vec![], vec![]);
    for r in rows.iter().filter(|r| source_is(r, HIDE)) {
        let body = body_object(&body_text(r), "").unwrap_or_default();
        for k in hidden_keys(list(&body, "keys")) {
            if !off.iter().any(|x| x.0 == k) {
                off.push((k, scope_of(r)));
            }
        }
    }
    for r in rows.iter().filter(|r| source_is(r, LAYOUT)) {
        let said = body_object(&body_text(r), "").ok().and_then(|b| at(&b, "replaces").as_str().map(String::from));
        // 前の版で、組み込みと同じ名前で置いた物（`replaces`が無い）も入れ替えた物として扱う
        swapped.extend(said.filter(|k| is_builtin(k)).or_else(|| builtin_named(r).map(String::from)));
    }
    (off, swapped)
}

/// 並び（自分 → 共通 → 共通デフォルト〈置いた物 → 組み込み〉）と、いま開く標準。`every` は表の全部の行。
pub fn layouts(every: &[Row], who: &Who) -> Value {
    let seen: Vec<Row> = every.iter().filter(|r| who.sees(r)).cloned().collect();
    let rows: Vec<Row> = seen.iter().filter(|r| source_is(r, LAYOUT)).cloned().collect();
    // 中身が読めない行は入れ替えを足せないだけ（一覧は出す）
    let mut items = listed(&rows, |r| layout_view(&with_replace(r.clone(), None).unwrap_or_else(|_| r.clone()), who));
    let (off, swapped) = builtin_skip(&seen);
    for (key, name, body) in builtin_list() {
        if !swapped.iter().any(|k| k == key) && !off.iter().any(|x| x.0 == key) {
            items.push(
                json!({"id": format!("b:{key}"), "name": name, "source": LAYOUT, "scope": "default", "login": "", "standard": false,
                "body": clean_layout(body).unwrap_or_else(|_| empty_layout()), "note": "", "rev": 0, "updatedAt": "", "updatedBy": {},
                "canEdit": false, "builtin": true}),
            );
        }
    }
    for x in &mut items {
        if let Some(k) = x["body"]["replaces"].as_str().map(|k| format!("b:{k}")) {
            x["replaces"] = json!(k);
        }
    }
    // ★標準が無ければ既定の組み込み（入れ替えた物ならその行）。それも外していれば並びの先頭
    let std = Some(standard_of(&rows)).filter(|v| !v.is_null()).unwrap_or_else(|| {
        let first = &builtins()["default"];
        items.iter().find(|x| x["id"] == *first || x["replaces"] == *first).or(items.first()).map_or(Value::Null, |x| x["id"].clone())
    });
    let word = |k: &str| builtin_list().find(|b| b.0 == k).map_or(k.to_string(), |b| b.1.to_string());
    let hidden: Vec<Value> = off.iter().map(|(k, s)| json!({"id": format!("b:{k}"), "name": word(k), "scope": s})).collect();
    let g = grid();
    json!({"items": items, "login": who.login, "canEditCommon": who.common, "canEditDefault": who.default, "standardId": std,
           "cols": g["cols"], "rowsRange": g["rowsRange"], "hidden": hidden})
}

pub fn sets(every: &[Row], who: &Who) -> Value {
    let rows: Vec<Row> = every.iter().filter(|r| source_is(r, SET) && who.sees(r)).cloned().collect();
    json!({"items": listed(&rows, |r| set_view(r, who)), "standardId": standard_of(&rows), "login": who.login, "canEditCommon": who.common,
           "canEditDefault": who.default, "max": MAX_SET_ITEMS})
}

// ---------------------------------------------------------------- 書く
/// 組みとセットで違う所。
struct Kind {
    source: &'static str,
    /// 見つからないときの呼び名と、断るときの呼び名
    word: &'static str,
    gate: &'static str,
    clean: fn(&Value) -> Result<String, String>,
    view: fn(&Row, &Who) -> Value,
}

const LAYOUTS: Kind =
    Kind { source: LAYOUT, word: "ダッシュボード", gate: "ダッシュボード", clean: layout_text, view: layout_view };
const SETS: Kind = Kind { source: SET, word: "セット", gate: "ダッシュボードのセット", clean: set_text, view: set_view };

impl Kind {
    fn replaced(&self, row: Row, old: Option<&Row>) -> Result<Row, Stop> {
        if self.source == LAYOUT {
            with_replace(row, old).map_err(layout_err)
        } else {
            Ok(row)
        }
    }

    fn put(&self, c: &Connection, who: &Who, id: Option<&Value>, row: &Row, base: Option<i64>) -> Result<Value, Stop> {
        let id = dm::dash_write(c, id, row, &who.login, base)?;
        let row = dm::find(c, &dm::dashboard(), &id)?.unwrap_or_default();
        Ok((self.view)(&row, who))
    }

    pub fn create(&self, c: &Connection, who: &Who, d: &Obj) -> Result<Value, Stop> {
        let row = self.replaced(row_of(d, &who.login, self.source, false, self.clean).map_err(layout_err)?, None)?;
        who.gate(&row, self.gate)?;
        self.put(c, who, None, &row, None)
    }

    pub fn update(&self, c: &Connection, who: &Who, id: i64, d: &Obj, base: Option<i64>) -> Result<Value, Stop> {
        dm::dashboard().ensure(c)?;
        let old = dm::find(c, &dm::dashboard(), &json!(id))?
            .filter(|r| source_is(r, self.source))
            .ok_or_else(|| Stop::NotFound(format!("{} id={id} が見つかりません（ほかの PC が消した可能性があります）。", self.word)))?;
        who.gate(&old, self.gate)?;
        let row = self.replaced(row_of(d, &who.login, self.source, true, self.clean).map_err(layout_err)?, Some(&old))?;
        self.put(c, who, Some(&json!(id)), &row, base)
    }

    /// もう無い行は消えたものとして通す。
    pub fn remove(&self, c: &Connection, who: &Who, id: i64, base: Option<i64>) -> Result<Value, Stop> {
        dm::dashboard().ensure(c)?;
        if let Some(row) = dm::find(c, &dm::dashboard(), &json!(id))?.filter(|r| source_is(r, self.source)) {
            who.gate(&row, self.word)?;
            dm::delete(c, &dm::dashboard(), &json!(id), base)?;
        }
        Ok(json!({"ok": true}))
    }
}

/// 組み込みを外す・戻す。`scope` は default（全員の一覧から・開発者）か me（自分の一覧から）。鍵が空なら全部戻す。
pub fn hide(c: &Connection, who: &Who, scope: &Value, keys: &[Value]) -> Result<Value, Stop> {
    let scope =
        scope.as_str().filter(|s| ["default", "me"].contains(s)).ok_or_else(|| layout_err("置き場（default か me）が違います。".into()))?;
    let keys = hidden_keys(keys);
    let body = json!({"keys": keys});
    let mut want = Row::new();
    for (k, v) in [
        ("名前", HIDE_NAME.to_string()),
        ("元", HIDE.to_string()),
        ("範囲", SCOPES.iter().find(|s| s.0 == scope).map_or("", |s| s.1).to_string()),
        ("ログインID", if scope == "me" { who.login.clone() } else { String::new() }),
        ("標準", String::new()),
        ("中身", py_dumps_ordered(&body)),
        ("備考", String::new()),
    ] {
        want.insert(k.into(), json!(v));
    }
    who.gate(&want, "組み込みのダッシュボード")?;
    let t = dm::dashboard();
    t.ensure(c)?;
    let old = dm::rows(c, &t)?.into_iter().find(|r| dm::group_of(r) == dm::group_of(&want)).and_then(|r| r.get("id").cloned());
    match (old, keys.is_empty()) {
        (Some(id), true) => _ = dm::delete(c, &t, &id, None)?,
        (None, true) => {}
        (Some(id), false) => {
            let only: Row = [("中身".to_string(), want["中身"].clone())].into_iter().collect();
            dm::update(c, &t, &id, &only, &who.login, None)?;
        }
        (None, false) => _ = dm::create(c, &t, &want, &who.login)?,
    }
    Ok(json!({"ok": true, "keys": keys}))
}

// ---------------------------------------------------------------- 口
fn read(f: impl FnOnce(&[Row], &Who) -> Value) -> Reply {
    let rows = || -> Result<Vec<Row>, Fail> {
        let c = open_master()?;
        let t = dm::dashboard();
        if t.exists(&c)? {
            dm::rows(&c, &t)
        } else {
            Ok(vec![])
        }
    };
    match rows() {
        Ok(r) => Reply::json(200, &f(&r, &Who::now())),
        Err(e) => error_reply(500, "read_failed", &format!("ダッシュボードの一覧を読めません: {e}")),
    }
}

/// 書く口の共通: 決まりに合わなければ 400・権限が無ければ 403・ほかの PC が先に直したら 409（今の行）・見つからなければ 404。
fn change(endpoint: &str, ok: u16, f: impl FnOnce(&Connection, &Who) -> Result<Value, Stop>) -> Reply {
    let who = Who::now();
    let done = write(endpoint, &who.login, |c| {
        let mut stopped: Option<Stop> = None;
        let out = tx(c, || {
            f(c, &who).map_err(|s| {
                stopped = Some(s);
                Fail::Value(String::new()) // 取引を戻すためだけの印（答えは`stopped`から作る）
            })
        });
        match (out, stopped) {
            (Ok(body), _) => Ok(Out { status: ok, body }),
            (Err(_), Some(s)) => s.out(),
            (Err(e), None) => Err(e),
        }
    });
    reply_with(done, "ダッシュボードを保存できませんでした")
}

/// 画面が持っている版（本文か問い合わせの`base_rev`。読めなければ突き合わせない）。
fn base_rev(ask: &Ask, x: &Map<String, Value>) -> Option<i64> {
    let v = Some(at(x, "base_rev").clone()).filter(|v| !v.is_null()).unwrap_or_else(|| json!(crate::query::get(ask.query, "base_rev")));
    match &v {
        Value::String(s) => py_int_str(s),
        v => v.as_i64(),
    }
}

/// 道の終わりの番号（`/api/dashboards/12`）。
fn id_of(ask: &Ask) -> Result<i64, Reply> {
    let s = ask.path.rsplit('/').next().unwrap_or("");
    s.parse().ok().filter(|n| *n >= 0).ok_or_else(|| error_reply(404, "not_found", "ダッシュボードの番号が違います。"))
}

fn with_body(ask: &Ask, f: impl FnOnce(Map<String, Value>) -> Reply) -> Reply {
    body_of(ask).map_or_else(|r| r, f)
}

fn create_at(ask: &Ask, endpoint: &str, kind: &Kind) -> Reply {
    with_body(ask, |x| change(endpoint, 201, |c, who| kind.create(c, who, &x)))
}

fn update_at(ask: &Ask, endpoint: &str, kind: &Kind) -> Reply {
    let id = match id_of(ask) {
        Ok(i) => i,
        Err(r) => return r,
    };
    with_body(ask, |x| change(endpoint, 200, |c, who| kind.update(c, who, id, &x, base_rev(ask, &x))))
}

fn delete_at(ask: &Ask, endpoint: &str, kind: &Kind) -> Reply {
    let x = body_of(ask).unwrap_or_default(); // 本文は無くてよい（版は問い合わせにも書ける）
    id_of(ask).map_or_else(|r| r, |id| change(endpoint, 200, |c, who| kind.remove(c, who, id, base_rev(ask, &x))))
}

pub fn layouts_get(_: &Ask) -> Reply {
    read(layouts)
}

pub fn layouts_post(ask: &Ask) -> Reply {
    create_at(ask, "masters.dashboards_create", &LAYOUTS)
}

pub fn layouts_put(ask: &Ask) -> Reply {
    update_at(ask, "masters.dashboards_update", &LAYOUTS)
}

pub fn layouts_delete(ask: &Ask) -> Reply {
    delete_at(ask, "masters.dashboards_delete", &LAYOUTS)
}

pub fn hidden_put(ask: &Ask) -> Reply {
    with_body(ask, |x| change("masters.dashboards_hidden", 200, |c, who| hide(c, who, at(&x, "scope"), list(&x, "keys"))))
}

pub fn sets_get(_: &Ask) -> Reply {
    read(sets)
}

pub fn sets_post(ask: &Ask) -> Reply {
    create_at(ask, "masters.dashboard_sets_create", &SETS)
}

pub fn sets_put(ask: &Ask) -> Reply {
    update_at(ask, "masters.dashboard_sets_update", &SETS)
}

pub fn sets_delete(ask: &Ask) -> Reply {
    delete_at(ask, "masters.dashboard_sets_delete", &SETS)
}

// ---------------------------------------------------------------- 試験表（`tests/parity.rs`）
/// 書く口を一時の DB の上で走らせる（取引・権限の入口は通らない）。答えは [状態, 本文]。
pub fn trial(c: &Connection, who: &Who, op: &str, id: i64, x: &Map<String, Value>, base: Option<i64>) -> Result<Value, Fail> {
    let r = match op {
        "create" => LAYOUTS.create(c, who, x),
        "update" => LAYOUTS.update(c, who, id, x, base),
        "remove" => LAYOUTS.remove(c, who, id, base),
        "set_create" => SETS.create(c, who, x),
        "set_update" => SETS.update(c, who, id, x, base),
        "set_remove" => SETS.remove(c, who, id, base),
        "hide" => hide(c, who, at(x, "scope"), list(x, "keys")),
        "layouts" => Ok(layouts(&dm::rows(c, &dm::dashboard())?, who)),
        "sets" => Ok(sets(&dm::rows(c, &dm::dashboard())?, who)),
        other => return Err(Fail::Value(format!("知らない操作です: {other}"))),
    };
    match r {
        Ok(v) => Ok(json!([200, v])),
        Err(s) => s.out().map(|o| json!([o.status, o.body])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who() -> Who {
        Who { login: "ef".into(), common: false, default: false }
    }

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::sqlfn::register(&c).unwrap();
        c
    }

    fn obj(v: Value) -> Obj {
        v.as_object().cloned().unwrap()
    }

    #[test]
    fn 組み込みと同じ名前の壊れた行が1つあっても_一覧は出る() {
        let row = obj(json!({"id": 1, "名前": "自設備", "元": "dash", "範囲": "共通デフォルト", "中身": "{"}));
        let v = layouts(&[row], &who());
        let ids: Vec<&Value> = v["items"].as_array().unwrap().iter().map(|x| &x["id"]).collect();
        assert_eq!(ids[0], &json!(1));
        assert!(!ids.contains(&&json!("b:mine")), "入れ替えた組み込みは出さない: {ids:?}");
    }

    #[test]
    fn 同じ鍵のパネルが何枚あっても_別の鍵になる() {
        let p = |x: i64| json!({"id": "p4", "x": x, "w": 2, "h": 1, "visual": "kpi", "source": "rec"});
        let v = clean_layout(&json!({"panels": [p(0), p(2), p(4), p(6)]})).unwrap();
        let ids: std::collections::HashSet<String> = v["panels"].as_array().unwrap().iter().map(|x| x["id"].to_string()).collect();
        assert_eq!(ids.len(), 4);
    }

    #[test]
    fn 大きすぎる組みは断る() {
        let long = "あ".repeat(20000);
        let p = |i: i64| json!({"id": format!("q{i}"), "x": i * 2, "w": 2, "h": 1, "visual": "kpi", "source": "rec", "filters": [{"column": "a", "op": "in", "value": long}]});
        assert_eq!(clean_layout(&json!({"panels": [p(0), p(1), p(2)]})).unwrap_err(), "ダッシュボードが大きすぎます。");
        assert!(clean_layout(&json!({"panels": [p(0), p(1)]})).is_ok());
    }

    #[test]
    fn 消すときも_画面が持つ版が古ければ断る() {
        let c = conn();
        let a = LAYOUTS.create(&c, &who(), &obj(json!({"name": "組み", "scope": "me", "body": {"panels": []}}))).unwrap();
        LAYOUTS.update(&c, &who(), 1, &obj(json!({"note": "直した"})), Some(1)).unwrap();
        assert_eq!(a["rev"], 1);
        assert!(matches!(LAYOUTS.remove(&c, &who(), 1, Some(1)), Err(Stop::Conflict(Some(_)))));
        assert!(LAYOUTS.remove(&c, &who(), 1, Some(2)).is_ok());
    }
}
