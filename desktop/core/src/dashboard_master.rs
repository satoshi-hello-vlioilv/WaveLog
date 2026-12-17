//! ダッシュボードの組み・セット・外した組み込み（`ダッシュボードマスタ`）と設備グループ（`設備グループマスタ`）を書く側（P4・§9.752）。
//!
//! **この2表を書くのはここの1か所**（読む側は Python・Rust のどちらでもよい）。Python の `repositories/dashboard_repo.py` の
//! 書く関数（`create`・`update`・`delete`・`ensure`）と、`dashboard/store.py` の書く所（名前の重なりの検め・★標準の付け替え・
//! 設備グループの名称の重なり・表示順の自動）の写し。
//!
//! 分担: **中身の決まり（`layout.py`・`equip_groups.py` の掃除）・書いてよいか（`Who.gate()`）・画面へ返す形は Python**。
//! ここは掃除済みの行を受けて、**版（`版`）の突き合わせ・重なりの検め・書く**だけをやる。Python の呼び口は
//! `repositories/dashboard_repo.py` の1箇所（書込サイクルの前後は Python の`before_request`が受け持つ）。
//!
//! 口 `POST /__core/dashboard/write`（本文は`{op, …}`）。答えは常に 200 の JSON:
//!   成功 `{ok:true, id?, deleted?}` ／ 失敗 `{ok:false, kind, error, current?}`
//!   （kind: `layout`＝決まりに合わない〈400〉・`conflict`＝ほかの PC が先に直した〈409・`current`が今の行〉・`notfound`〈404〉・`error`〈500〉）

use crate::master_http::{body_of, tx};
use crate::pyish::py_str_or_empty;
use crate::table_def::{Fail, TableDef};
use crate::textnorm::normalize_equipment_name as norm;
use crate::{Ask, Reply};
use rusqlite::Connection;
use serde_json::{json, Map, Value};

const SET_DEFAULT: &str = "グループ";
const LAYOUT_SOURCE: &str = "dash";
const SET_SOURCE: &str = "dashset";
/// `layout.SCOPES["me"]`（持ち主の ID を持つ範囲）。
const SCOPE_ME: &str = "ID";

pub fn dashboard() -> TableDef {
    TableDef::new(
        "ダッシュボードマスタ",
        "ダッシュボードID",
        &[
            ("名前", "TEXT"),
            ("元", "TEXT"),
            ("範囲", "TEXT"),
            ("ログインID", "TEXT"),
            ("標準", "TEXT"),
            ("中身", "TEXT"),
            ("備考", "TEXT"),
            ("版", "INTEGER"),
        ],
        "[ダッシュボードID]",
    )
    .expect("ダッシュボードマスタの列定義")
}

pub fn equip_group() -> TableDef {
    TableDef::new(
        "設備グループマスタ",
        "グループID",
        &[
            ("名称", "TEXT"),
            ("まとめ方", "TEXT"),
            ("設備", "TEXT"),
            ("ルール", "TEXT"),
            ("表示順", "INTEGER"),
            ("備考", "TEXT"),
            ("版", "INTEGER"),
        ],
        "[表示順],[グループID]",
    )
    .expect("設備グループマスタの列定義")
}

/// 書く失敗。`kind`は答えの種類（Python が HTTP の状態へ直す）。
#[derive(Debug)]
enum Stop {
    Layout(String),
    Conflict(Option<Value>),
    NotFound(String),
    Db(Fail),
}

impl From<Fail> for Stop {
    fn from(f: Fail) -> Self {
        Stop::Db(f)
    }
}

impl From<rusqlite::Error> for Stop {
    fn from(e: rusqlite::Error) -> Self {
        Stop::Db(e.into())
    }
}

type Row = Map<String, Value>;

fn text(m: &Row, k: &str) -> String {
    m.get(k).map(py_str_or_empty).unwrap_or_default()
}

/// 表の行 → 中身の決まりが読む形（`id`・`rev`・`updated_at`・`updated_by`。Python の`_view`）。
fn view(t: &TableDef, d: &Row) -> Row {
    let skip = [t.key.as_str(), "版", "登録者ID", "更新者ID", "登録日時", "更新日時"];
    let mut out = Row::new();
    for (k, v) in d {
        if !skip.contains(&k.as_str()) {
            out.insert(k.clone(), if v.is_null() { json!("") } else { v.clone() });
        }
    }
    let rev = d.get("版").and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64))).filter(|n| *n != 0).unwrap_or(1);
    out.insert("id".into(), d.get(&t.key).cloned().unwrap_or(Value::Null));
    out.insert("rev".into(), json!(rev));
    out.insert("updated_at".into(), json!(text(d, "更新日時")));
    let who = text(d, "更新者ID");
    out.insert("updated_by".into(), if who.is_empty() { json!({}) } else { json!({"id": who}) });
    for k in ["標準", "表示順"] {
        if let Some(v) = out.get(k).cloned() {
            let blank = v.is_null() || v.as_str() == Some("");
            out.insert(k.into(), json!(if blank { String::new() } else { py_str_or_empty(&v) }));
        }
    }
    out
}

fn rows(c: &Connection, t: &TableDef) -> Result<Vec<Row>, Fail> {
    Ok(t.fetch(c, "", &[], None)?.iter().map(|d| view(t, d)).collect())
}

fn find(c: &Connection, t: &TableDef, id: &Value) -> Result<Option<Row>, Fail> {
    Ok(t.get(c, id)?.map(|d| view(t, &d)))
}

fn rev_of(row: &Row) -> i64 {
    row.get("rev").and_then(Value::as_i64).unwrap_or(1)
}

fn check_rev(row: &Row, base: Option<i64>) -> Result<(), Stop> {
    match base {
        Some(b) if rev_of(row) != b => Err(Stop::Conflict(Some(Value::Object(row.clone())))),
        _ => Ok(()),
    }
}

/// 渡す値を表の列だけへ絞り、空は''・数でない字は字へ（Python の`_vals`）。表示順だけは数のまま通す。
fn vals(t: &TableDef, data: &Row) -> Row {
    data.iter()
        .filter(|(k, _)| t.columns.iter().any(|c| &c.0 == *k))
        .map(|(k, v)| {
            let keep_num = k == "表示順" && !(v.is_null() || v.as_str() == Some(""));
            (
                k.clone(),
                if keep_num {
                    v.clone()
                } else if v.is_null() {
                    json!("")
                } else {
                    json!(py_str_or_empty(v))
                },
            )
        })
        .collect()
}

fn create(c: &Connection, t: &TableDef, data: &Row, uid: &str) -> Result<i64, Stop> {
    t.ensure(c)?;
    let mut v = vals(t, data);
    v.insert("版".into(), json!(1));
    Ok(t.insert(c, &v, uid)?)
}

fn update(c: &Connection, t: &TableDef, id: &Value, data: &Row, uid: &str, base: Option<i64>) -> Result<(), Stop> {
    t.ensure(c)?;
    let Some(old) = find(c, t, id)? else {
        return Err(if base.is_some() {
            Stop::Conflict(None)
        } else {
            Stop::NotFound(format!("id={} が見つかりません（ほかの PC が消した可能性があります）。", py_str_or_empty(id)))
        });
    };
    check_rev(&old, base)?;
    let mut v = vals(t, data);
    v.insert("版".into(), json!(rev_of(&old) + 1));
    t.update(c, id, &v, uid)?;
    Ok(())
}

fn delete(c: &Connection, t: &TableDef, id: &Value, base: Option<i64>) -> Result<bool, Stop> {
    t.ensure(c)?;
    let Some(old) = find(c, t, id)? else { return Ok(false) };
    check_rev(&old, base)?;
    t.delete(c, id)?;
    Ok(true)
}

/// 名前・★標準を1つに決める組（元・範囲・持ち主。持ち主は範囲が「ID」のときだけ）。
fn group_of(r: &Row) -> (String, String, String) {
    let scope = text(r, "範囲");
    let owner = if scope == SCOPE_ME { text(r, "ログインID") } else { String::new() };
    (text(r, "元"), scope, owner)
}

fn check_name(rows: &[Row], data: &Row, self_id: Option<&Value>) -> Result<(), Stop> {
    let g = group_of(data);
    let name = norm(data.get("名前").unwrap_or(&Value::Null));
    for r in rows {
        if self_id.is_some_and(|s| r.get("id") == Some(s)) {
            continue;
        }
        if group_of(r) == g && norm(r.get("名前").unwrap_or(&Value::Null)) == name {
            let what = match text(data, "元").as_str() {
                LAYOUT_SOURCE => "ダッシュボード",
                SET_SOURCE => "セット",
                _ => "組み",
            };
            return Err(Stop::Layout(format!(
                "{what}「{}」はもうあります。上書きするか、別の名前にしてください。",
                py_str_or_none(data.get("名前"))
            )));
        }
    }
    Ok(())
}

/// Python の f 文字列に入れたときの字（無い・null は`None`）。
fn py_str_or_none(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => "None".into(),
        Some(v) => py_str_or_empty(v),
    }
}

/// 組み・セットを作る／直す。★標準を立てたら、同じ置き場のほかの★を降ろす（1回の書き込みで）。→ 書いた行のID
fn dash_write(c: &Connection, id: Option<&Value>, data: &Row, uid: &str, base: Option<i64>) -> Result<Value, Stop> {
    let t = dashboard();
    t.ensure(c)?;
    let all = rows(c, &t)?;
    let item = match id {
        None => {
            check_name(&all, data, None)?;
            json!(create(c, &t, data, uid)?)
        }
        Some(i) => {
            if let Some(old) = find(c, &t, i)? {
                let mut merged = old;
                merged.extend(data.clone());
                check_name(&all, &merged, Some(i))?;
            }
            update(c, &t, i, data, uid, base)?;
            i.clone()
        }
    };
    let Some(row) = find(c, &t, &item)? else { return Ok(item) };
    if text(&row, "標準") == "1" {
        let g = group_of(&row);
        for r in rows(c, &t)? {
            if r.get("id") != Some(&item) && text(&r, "標準") == "1" && group_of(&r) == g {
                let mut off = Row::new();
                off.insert("標準".into(), json!(""));
                update(c, &t, r.get("id").unwrap_or(&Value::Null), &off, uid, None)?;
            }
        }
    }
    Ok(item)
}

/// 同じまとめ方の中で同じ名称を2つ持たない（Python の`equip_groups.check_unique`）。
fn check_group(rows: &[Row], data: &Row, self_id: Option<&Value>) -> Result<(), Stop> {
    let key = (norm(data.get("まとめ方").unwrap_or(&Value::Null)), norm(data.get("名称").unwrap_or(&Value::Null)));
    for r in rows {
        if self_id.is_some_and(|s| r.get("id") == Some(s)) {
            continue;
        }
        let set = match r.get("まとめ方") {
            Some(v) if !py_str_or_empty(v).is_empty() => v.clone(),
            _ => json!(SET_DEFAULT),
        };
        if (norm(&set), norm(r.get("名称").unwrap_or(&Value::Null))) == key {
            return Err(Stop::Layout(format!(
                "まとめ方「{}」には、グループ「{}」がもうあります。",
                py_str_or_none(data.get("まとめ方")),
                py_str_or_none(data.get("名称"))
            )));
        }
    }
    Ok(())
}

fn group_write(c: &Connection, id: Option<&Value>, data: &Row, uid: &str, base: Option<i64>) -> Result<Value, Stop> {
    let t = equip_group();
    t.ensure(c)?;
    let all = rows(c, &t)?;
    match id {
        None => {
            check_group(&all, data, None)?;
            let mut d = data.clone();
            if py_str_or_empty(d.get("表示順").unwrap_or(&Value::Null)).trim().is_empty() {
                let top = all
                    .iter()
                    .filter_map(|r| {
                        let s = text(r, "表示順");
                        s.trim_start_matches('-')
                            .chars()
                            .all(|ch| ch.is_ascii_digit())
                            .then(|| s.parse::<i64>().ok())
                            .flatten()
                            .filter(|_| !s.is_empty())
                    })
                    .max()
                    .unwrap_or(0);
                d.insert("表示順".into(), json!(top + 10));
            }
            Ok(json!(create(c, &t, &d, uid)?))
        }
        Some(i) => {
            if (data.contains_key("名称") || data.contains_key("まとめ方")) && find(c, &t, i)?.is_some() {
                let mut merged = find(c, &t, i)?.unwrap_or_default();
                merged.extend(data.clone());
                check_group(&all, &merged, Some(i))?;
            }
            update(c, &t, i, data, uid, base)?;
            Ok(i.clone())
        }
    }
}

fn table_of(name: &str) -> Result<TableDef, Stop> {
    match name {
        "dash" => Ok(dashboard()),
        "group" => Ok(equip_group()),
        other => Err(Stop::Layout(format!("知らない表です: {other}"))),
    }
}

fn run(c: &Connection, x: &Row) -> Result<Value, Stop> {
    let uid = text(x, "uid");
    let id = x.get("id").filter(|v| !v.is_null());
    let base = x.get("baseRev").and_then(|v| crate::master_http::int_of(v).ok());
    let data = x.get("data").and_then(Value::as_object).cloned().unwrap_or_default();
    match text(x, "op").as_str() {
        "dash_write" => dash_write(c, id, &data, &uid, base).map(|i| json!({"id": i})),
        "group_write" => group_write(c, id, &data, &uid, base).map(|i| json!({"id": i})),
        "create" => Ok(json!({"id": create(c, &table_of(&text(x, "table"))?, &data, &uid)?})),
        "update" => {
            let i = id.ok_or_else(|| Stop::Layout("id がありません。".into()))?;
            update(c, &table_of(&text(x, "table"))?, i, &data, &uid, base)?;
            Ok(json!({"id": i}))
        }
        "delete" => {
            let i = id.ok_or_else(|| Stop::Layout("id がありません。".into()))?;
            Ok(json!({"deleted": delete(c, &table_of(&text(x, "table"))?, i, base)?}))
        }
        other => Err(Stop::Layout(format!("知らない操作です: {other}"))),
    }
}

fn fail_json(s: Stop) -> Value {
    match s {
        Stop::Layout(m) => json!({"ok": false, "kind": "layout", "error": m}),
        Stop::NotFound(m) => json!({"ok": false, "kind": "notfound", "error": m}),
        Stop::Conflict(cur) => {
            json!({"ok": false, "kind": "conflict", "error": "ほかの PC が先に直しました。読み直してから、もう一度直してください。", "current": cur})
        }
        Stop::Db(f) => json!({"ok": false, "kind": "error", "error": f.to_string()}),
    }
}

/// 口 `POST /__core/dashboard/write`。呼ぶのは Python の`dashboard_repo`だけ（書込サイクルの中・Python の呼び口が先に権限を見る）。
pub fn write_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let Some(path) = crate::datasource::dbs().map(|d| d.master_path.clone()) else {
        return crate::error_reply(503, "unavailable", "マスタの置き場がまだ決まっていません。");
    };
    let open = || -> Result<Connection, Fail> {
        let c = Connection::open(&path)?;
        c.busy_timeout(std::time::Duration::from_secs(10))?;
        crate::sqlfn::register(&c)?;
        Ok(c)
    };
    let c = match open() {
        Ok(c) => c,
        Err(e) => return Reply::json(200, &fail_json(Stop::Db(e))),
    };
    // 取引の中で失敗したら全部戻す（`tx`は`Fail`で返すので、`Stop`は外へ持ち出す）。
    let mut stopped: Option<Stop> = None;
    let out = tx(&c, || match run(&c, &x) {
        Ok(v) => Ok(v),
        Err(s) => {
            let msg = match &s {
                Stop::Layout(m) | Stop::NotFound(m) => m.clone(),
                Stop::Conflict(_) => String::new(),
                Stop::Db(f) => f.to_string(),
            };
            stopped = Some(s);
            Err(Fail::Value(msg))
        }
    });
    match (out, stopped) {
        (Ok(mut v), _) => {
            if let Some(m) = v.as_object_mut() {
                m.insert("ok".into(), json!(true));
            }
            Reply::json(200, &v)
        }
        (Err(_), Some(s)) => Reply::json(200, &fail_json(s)),
        (Err(e), None) => Reply::json(200, &fail_json(Stop::Db(e))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::sqlfn::register(&c).unwrap();
        c
    }

    fn row(v: Value) -> Row {
        v.as_object().cloned().unwrap()
    }

    fn lay(name: &str, scope: &str, login: &str, std: &str) -> Row {
        row(json!({"名前": name, "元": "dash", "範囲": scope, "ログインID": login, "標準": std, "中身": "{}", "備考": ""}))
    }

    #[test]
    fn name_is_unique_per_place_and_standard_moves() {
        let c = conn();
        let a = dash_write(&c, None, &lay("稼働", "共通", "", "1"), "u", None).unwrap();
        // 同じ置き場の同名は断る（全角半角・大文字小文字は同じ）
        let dup = dash_write(&c, None, &lay("稼働", "共通", "", ""), "u", None);
        assert!(matches!(dup, Err(Stop::Layout(m)) if m.contains("もうあります")));
        // 置き場が違えば同名でよい
        let b = dash_write(&c, None, &lay("稼働", "ID", "ab", "1"), "u", None).unwrap();
        // ★は置き場ごとに1つ: 共通のもう1枚へ立てると、先の★が降りる（IDの★は動かない）
        let d = dash_write(&c, None, &lay("別", "共通", "", "1"), "u", None).unwrap();
        let t = dashboard();
        let std_of = |id: &Value| text(&find(&c, &t, id).unwrap().unwrap(), "標準");
        assert_eq!((std_of(&a), std_of(&d), std_of(&b)), (String::new(), "1".into(), "1".into()));
    }

    #[test]
    fn revision_conflict_and_missing() {
        let c = conn();
        let a = dash_write(&c, None, &lay("x", "共通", "", ""), "u", None).unwrap();
        let mut ch = Row::new();
        ch.insert("備考".into(), json!("n"));
        dash_write(&c, Some(&a), &ch, "u", Some(1)).unwrap();
        // 版は 2 になったので、古い 1 で直すと衝突（今の行が付く）
        match dash_write(&c, Some(&a), &ch, "u", Some(1)) {
            Err(Stop::Conflict(Some(cur))) => assert_eq!(cur["rev"], json!(2)),
            _ => panic!("衝突になるはず"),
        }
        // 消えた行を版つきで直す → 衝突（今の行は無い）／版なし → 見つからない
        let gone = json!(999);
        assert!(matches!(update(&c, &dashboard(), &gone, &ch, "u", Some(1)), Err(Stop::Conflict(None))));
        assert!(matches!(update(&c, &dashboard(), &gone, &ch, "u", None), Err(Stop::NotFound(_))));
        // 消す: 古い版は断り、版が合えば消える・無い行は false
        assert!(matches!(delete(&c, &dashboard(), &a, Some(1)), Err(Stop::Conflict(Some(_)))));
        assert!(delete(&c, &dashboard(), &a, Some(2)).unwrap());
        assert!(!delete(&c, &dashboard(), &a, None).unwrap());
    }

    #[test]
    fn group_unique_and_auto_order() {
        let c = conn();
        let g = |n: &str, set: &str| row(json!({"名称": n, "まとめ方": set, "設備": "", "ルール": "{}", "備考": ""}));
        let a = group_write(&c, None, &g("東", "地域"), "u", None).unwrap();
        let b = group_write(&c, None, &g("西", "地域"), "u", None).unwrap();
        let t = equip_group();
        let order = |id: &Value| text(&find(&c, &t, id).unwrap().unwrap(), "表示順");
        assert_eq!((order(&a), order(&b)), ("10".to_string(), "20".to_string()));
        assert!(matches!(group_write(&c, None, &g("東", "地域"), "u", None), Err(Stop::Layout(m)) if m.contains("がもうあります")));
        // 別のまとめ方なら同名でよい。自分自身への直しは重ならない
        group_write(&c, None, &g("東", "拠点"), "u", None).unwrap();
        group_write(&c, Some(&a), &row(json!({"名称": "東"})), "u", Some(1)).unwrap();
        // 西を東へ直すと重なる
        assert!(matches!(group_write(&c, Some(&b), &row(json!({"名称": "東"})), "u", None), Err(Stop::Layout(_))));
    }
}
