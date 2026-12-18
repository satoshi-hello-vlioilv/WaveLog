//! 刃組の記録の3表（条設計マスタ・刃組履歴マスタ・台車マスタ）を書く側（P4・§9.755）。
//!
//! **この3表を書くのはここの1か所**（読む側は Python・Rust のどちらでもよい）。Python の `repositories/bladeset_repo.py` の
//! `design_upsert`／`design_delete`／`history_add`／`history_delete`／`carriage_upsert`／`seed_carriages`／表の用意（`_ensure`）と、
//! `routes/masters/bladeset.py` の書く POST 4本の写し。部材（刃・スペーサー・ゴムリング・フィンガー）・基準値・判定表は次の群（まだ Python）。
//!
//! 「掃除」（保存する値の整え方）もここが持つ: 設備は必須で「すべての設備」は断る・親ロット番号は必須・条の設計は空にできない・
//! 数は空欄を未設定のままにする（0にしない）・渡していない設定は今の値のまま・履歴は1設備20件まで（古いものから捨てる）。

use crate::master_http::{blank, body_of, int_of, reply, tx, user_id, write};
use crate::pyish::{py_float, py_str_or_none_empty, py_strip};
use crate::table_def::{Fail, TableDef};
use crate::textnorm::normalize_equipment_name;
use crate::{Ask, Reply};
use rusqlite::Connection;
use serde_json::{json, Map, Value};

const DESIGN: &str = "条設計マスタ";
const HISTORY: &str = "刃組履歴マスタ";
const CARRIAGE: &str = "台車マスタ";
const ALL_EQUIPMENTS: &str = "*";
/// 1設備あたり残す履歴の件数（古いものから捨てる）。
const HISTORY_KEEP: usize = 20;
/// 初期セットで入れる台車（呼び名はここ1箇所）。
const CARRIAGE_SEED: [&str; 2] = ["A台車", "B台車"];

fn def(table: &str) -> TableDef {
    match table {
        DESIGN => TableDef::new(
            DESIGN,
            "条設計ID",
            &[
                ("設備名", "TEXT"),
                ("親ロット番号", "TEXT"),
                ("条数", "INTEGER"),
                ("元コイル幅", "REAL"),
                ("板厚", "REAL"),
                ("明細JSON", "TEXT"),
                ("摘要", "TEXT"),
                ("記録日時", "TEXT"),
                ("有効", "INTEGER"),
            ],
            "[設備名],[親ロット番号],[条設計ID] DESC",
        ),
        HISTORY => TableDef::new(
            HISTORY,
            "刃組履歴ID",
            &[("設備名", "TEXT"), ("台車", "TEXT"), ("記録日時", "TEXT"), ("摘要", "TEXT"), ("明細JSON", "TEXT"), ("有効", "INTEGER")],
            "[設備名],[記録日時] DESC,[刃組履歴ID] DESC",
        ),
        _ => TableDef::new(
            CARRIAGE,
            "台車ID",
            &[("設備名", "TEXT"), ("台車名", "TEXT"), ("備考", "TEXT"), ("表示順", "INTEGER"), ("有効", "INTEGER")],
            "[設備名],[表示順],[台車ID]",
        ),
    }
    .expect("刃組の記録の列定義")
}

// ---- 整え方（掃除） ------------------------------------------------------------------------------------------------

pub(crate) fn txt(v: Option<&Value>) -> String {
    py_strip(&py_str_or_none_empty(v.unwrap_or(&Value::Null))).to_string()
}

/// 空欄は None のまま（0にしない）。数として読めない値も None。
pub(crate) fn num(v: Option<&Value>) -> Option<f64> {
    let v = v?;
    match v {
        Value::Null => None,
        Value::String(s) if s.is_empty() => None,
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n.as_f64().filter(|f| !f.is_nan()),
        Value::String(s) => py_float(s).filter(|f| !f.is_nan()),
        _ => None,
    }
}

pub(crate) fn int(v: Option<&Value>) -> Option<i64> {
    num(v).filter(|f| f.is_finite()).map(|f| f as i64)
}

pub(crate) fn same_eq(a: &str, b: &str) -> bool {
    let na = normalize_equipment_name(&json!(a));
    !na.is_empty() && na == normalize_equipment_name(&json!(b))
}

pub(crate) fn alive(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => true,
        Some(v) => crate::pyish::truthy(v),
    }
}

pub(crate) fn check_equipment(v: Option<&Value>) -> Result<String, Fail> {
    let eq = txt(v);
    if eq.is_empty() {
        return Err(Fail::Value("設備を選んでください。".into()));
    }
    if eq == ALL_EQUIPMENTS {
        return Err(Fail::Value(
            "刃組の部材は設備ごとに実物が違うため、「すべての設備」では登録できません。設備を1つ選んでください。".into(),
        ));
    }
    Ok(eq)
}

// ---- 表を用意する --------------------------------------------------------------------------------------------------

fn table_of(name: &str) -> Result<TableDef, Fail> {
    match name {
        DESIGN | HISTORY | CARRIAGE => Ok(def(name)),
        other => crate::bladeset_parts::def(other)
            .or_else(|| crate::bladeset_rules::def(other))
            .ok_or_else(|| Fail::Value(format!("知らない表です: {other}"))),
    }
}

/// 用意済みか（読み出しのたびに聞かれるので、錠を取らずに答える）。
pub fn is_ready(c: &Connection, table: &str) -> Result<bool, Fail> {
    let t = table_of(table)?;
    if !t.exists(c)? {
        return Ok(false);
    }
    let have = crate::master::columns(c, table)?;
    Ok(t.all_names().iter().all(|n| have.contains(n)))
}

/// 表が無ければ作り、在れば足りない列を足す。作ったときだけ true。
pub fn ensure(c: &Connection, table: &str) -> Result<bool, Fail> {
    let t = table_of(table)?;
    if t.exists(c)? {
        t.add_missing(c)?;
        Ok(false)
    } else {
        t.create(c)?;
        Ok(true)
    }
}

// ---- 書く ----------------------------------------------------------------------------------------------------------

fn rows_of(c: &Connection, t: &TableDef, equipment: &str, with_disabled: bool) -> Result<Vec<Map<String, Value>>, Fail> {
    Ok(t.fetch(c, "", &[], None)?
        .into_iter()
        .filter(|r| (with_disabled || alive(r.get("有効"))) && same_eq(&txt(r.get("設備名")), equipment))
        .collect())
}

fn delete_row(c: &Connection, t: &TableDef, id: i64) -> Result<usize, Fail> {
    Ok(c.execute(&format!("DELETE FROM [{}] WHERE [{}]=?", t.table, t.key), [id])?)
}

/// 条の設計を書く。**1設備1ロット1行**（同じロットは上書き）。戻りは（行のID・新しく作ったか）。
pub fn design_upsert(c: &Connection, uid: &str, x: &Map<String, Value>) -> Result<(i64, bool), Fail> {
    let eq = check_equipment(x.get("equipment"))?;
    let lot = txt(x.get("lot"));
    if lot.is_empty() {
        return Err(Fail::Value("親ロット番号を渡してください。".into()));
    }
    let groups = x.get("groups").filter(|g| g.as_array().is_some_and(|a| !a.is_empty()));
    let Some(groups) = groups else {
        return Err(Fail::Value("条の設計が空です。条を1本以上決めてください。".into()));
    };
    ensure(c, DESIGN)?;
    let t = def(DESIGN);
    let hit = rows_of(c, &t, &eq, false)?.into_iter().find(|r| txt(r.get("親ロット番号")) == lot);
    // `None` の項目は「渡していない」として落とす（今の値のまま）
    let mut vals = Map::new();
    vals.insert("設備名".into(), json!(eq));
    vals.insert("親ロット番号".into(), json!(lot));
    if let Some(n) = int(x.get("strips")) {
        vals.insert("条数".into(), json!(n));
    }
    if let Some(n) = num(x.get("coilWidth")) {
        vals.insert("元コイル幅".into(), json!(n));
    }
    if let Some(n) = num(x.get("thickness")) {
        vals.insert("板厚".into(), json!(n));
    }
    vals.insert("明細JSON".into(), json!(serde_json::to_string(groups).unwrap_or_default()));
    for (key, col) in [("note", "摘要"), ("at", "記録日時")] {
        let s = txt(x.get(key));
        if !s.is_empty() {
            vals.insert(col.into(), json!(s));
        }
    }
    vals.insert("有効".into(), json!(-1));
    match hit {
        Some(h) => {
            let id = h.get("条設計ID").and_then(Value::as_i64).unwrap_or(0);
            t.update(c, &json!(id), &vals, uid)?;
            Ok((id, false))
        }
        None => Ok((t.insert(c, &vals, uid)?, true)),
    }
}

/// 刃組を終えた記録を1件足す。古いものは捨てる。
pub fn history_add(c: &Connection, uid: &str, x: &Map<String, Value>) -> Result<i64, Fail> {
    let eq = check_equipment(x.get("equipment"))?;
    let car = txt(x.get("carriage"));
    if car.is_empty() {
        return Err(Fail::Value("台車を選んでください。".into()));
    }
    ensure(c, HISTORY)?;
    let t = def(HISTORY);
    let detail = match x.get("detail") {
        Some(d) if d.is_object() => d.clone(),
        _ => json!({}),
    };
    let mut vals = Map::new();
    vals.insert("設備名".into(), json!(eq));
    vals.insert("台車".into(), json!(car));
    vals.insert("記録日時".into(), json!(txt(x.get("at"))));
    vals.insert("摘要".into(), json!(txt(x.get("note"))));
    vals.insert("明細JSON".into(), json!(serde_json::to_string(&detail).unwrap_or_default()));
    vals.insert("有効".into(), json!(-1));
    let id = t.insert(c, &vals, uid)?;
    for old in rows_of(c, &t, &eq, false)?.into_iter().skip(HISTORY_KEEP) {
        if let Some(i) = old.get("刃組履歴ID").and_then(Value::as_i64) {
            delete_row(c, &t, i)?;
        }
    }
    Ok(id)
}

/// 台車の初期セット（A台車・B台車）。同じ名前が在れば足さない（2度押しても増えない）。作った台数。
pub fn carriage_seed(c: &Connection, uid: &str, equipment: &str) -> Result<usize, Fail> {
    let eq = py_strip(equipment).to_string();
    if eq.is_empty() {
        return Ok(0);
    }
    ensure(c, CARRIAGE)?;
    let t = def(CARRIAGE);
    let have: Vec<String> = rows_of(c, &t, &eq, true)?.iter().map(|r| txt(r.get("台車名"))).collect();
    let mut made = 0;
    for (i, nm) in CARRIAGE_SEED.iter().enumerate() {
        if have.iter().any(|h| h == nm) {
            continue;
        }
        // 表示順は設備の中の最大+10ではなく、初期セットの並び（10・20）
        let mut vals = Map::new();
        vals.insert("設備名".into(), json!(eq));
        vals.insert("台車名".into(), json!(nm));
        vals.insert("備考".into(), json!(""));
        vals.insert("表示順".into(), json!((i as i64 + 1) * 10));
        vals.insert("有効".into(), json!(-1));
        t.insert(c, &vals, uid)?;
        made += 1;
    }
    Ok(made)
}

// ---- 口（HTTP） ----------------------------------------------------------------------------------------------------

fn id_body(ask: &Ask) -> Result<Map<String, Value>, Reply> {
    let x = body_of(ask)?;
    if blank(x.get("id")) {
        return Err(Reply::json(400, &json!({"error": "削除対象IDがありません。"})));
    }
    Ok(x)
}

/// `POST /api/bladeset/strip-design`（条の設計を記録する）。
pub fn design_save_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let r = write("masters.bladeset_design_save", &uid, |c| {
        tx(c, || design_upsert(c, &uid, &x)).map(|(id, made)| {
            json!({"ok": true, "id": id, "created": made, "message": if made { "条の設計を記録しました。" } else { "条の設計を上書きしました。" }})
        })
    });
    reply(r, "条の設計の保存に失敗しました")
}

/// `POST /api/bladeset/strip-design/delete`。
pub fn design_delete_post(ask: &Ask) -> Reply {
    delete_post(ask, "masters.bladeset_design_delete", DESIGN, "条の設計を消しました。", "条の設計の削除に失敗しました")
}

/// `POST /api/bladeset/history`（刃組を終えた記録を残す）。
pub fn history_add_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let r = write("masters.bladeset_history_add", &uid, |c| {
        tx(c, || history_add(c, &uid, &x)).map(|id| json!({"ok": true, "id": id, "message": "刃組の記録を残しました。"}))
    });
    reply(r, "刃組履歴の保存に失敗しました")
}

/// `POST /api/bladeset/history/delete`。
pub fn history_delete_post(ask: &Ask) -> Reply {
    delete_post(ask, "masters.bladeset_history_delete", HISTORY, "刃組の記録を消しました。", "刃組履歴の削除に失敗しました")
}

fn delete_post(ask: &Ask, endpoint: &str, table: &str, done: &str, fail: &str) -> Reply {
    let x = match id_body(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let r = write(endpoint, &uid, |c| {
        let id = int_of(&x["id"]).map_err(Fail::Db)?;
        tx(c, || {
            ensure(c, table)?;
            delete_row(c, &def(table), id)
        })
        .map(|_| json!({"ok": true, "message": done}))
    });
    reply(r, fail)
}

/// 口 `POST /__core/bladeset/op`（`{op: ensure|carriage_seed, …}`）。呼ぶのは Python の読む側（表の用意）と初期セットの台車だけ。
/// `path`（別のマスタの置き場）も受ける（試験の一時の表）。
pub fn op_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let op = txt(x.get("op"));
    let table = txt(x.get("table"));
    let path = match x.get("path").filter(|v| crate::pyish::truthy(v)) {
        Some(p) => std::path::PathBuf::from(crate::pyish::py_str(p)),
        None => match crate::datasource::dbs().map(|d| d.master_path.clone()) {
            Some(p) => p,
            None => return crate::error_reply(503, "unavailable", "マスタの置き場がまだ決まっていません。"),
        },
    };
    let run = || -> Result<Value, Fail> {
        let c = Connection::open(&path)?;
        c.busy_timeout(std::time::Duration::from_secs(10))?;
        crate::sqlfn::register(&c)?;
        if op == "ensure" && is_ready(&c, &table)? {
            return Ok(json!({"ok": true, "created": false}));
        }
        tx(&c, || match op.as_str() {
            "ensure" => ensure(&c, &table).map(|made| json!({"ok": true, "created": made})),
            "carriage_seed" => carriage_seed(&c, &txt(x.get("uid")), &txt(x.get("equipment"))).map(|n| json!({"ok": true, "made": n})),
            other => Err(Fail::Value(format!("知らない操作です: {other}"))),
        })
    };
    match run() {
        Ok(v) => Reply::json(200, &v),
        Err(Fail::Value(m)) => Reply::json(400, &json!({"ok": false, "error": m})),
        Err(e) => Reply::json(500, &json!({"ok": false, "error": e.to_string()})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::sqlfn::register(&c).unwrap();
        c
    }

    fn body(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn design_is_one_row_per_equipment_and_lot() {
        let c = db();
        let x = body(json!({"equipment": "LS4", "lot": "A1", "strips": "5", "coilWidth": "", "groups": [{"w": 50}], "note": "初回"}));
        let (id, made) = design_upsert(&c, "u", &x).unwrap();
        assert!(made);
        // 同じ（設備・ロット）は上書き・渡していない値（元コイル幅）は今のまま
        let y = body(json!({"equipment": "ｌｓ4", "lot": "A1", "strips": 6, "coilWidth": 1000.5, "groups": [{"w": 60}]}));
        let (id2, made2) = design_upsert(&c, "u", &y).unwrap();
        assert_eq!((id2, made2), (id, false));
        let z = body(json!({"equipment": "LS4", "lot": "A1", "groups": [{"w": 70}]}));
        design_upsert(&c, "u", &z).unwrap();
        let (n, strips, width, note): (i64, i64, f64, String) = c
            .query_row("SELECT COUNT(*),[条数],[元コイル幅],[摘要] FROM [条設計マスタ]", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .unwrap();
        assert_eq!((n, strips, width, note.as_str()), (1, 6, 1000.5, "初回"));
    }

    #[test]
    fn design_refuses_bad_input() {
        let c = db();
        assert!(design_upsert(&c, "u", &body(json!({"equipment": "*", "lot": "A", "groups": [1]}))).is_err());
        assert!(design_upsert(&c, "u", &body(json!({"equipment": "LS4", "lot": " ", "groups": [1]}))).is_err());
        assert!(design_upsert(&c, "u", &body(json!({"equipment": "LS4", "lot": "A", "groups": []}))).is_err());
        assert!(design_upsert(&c, "u", &body(json!({"lot": "A", "groups": [1]}))).is_err());
    }

    #[test]
    fn history_keeps_latest_twenty_per_equipment() {
        let c = db();
        for i in 0..23 {
            history_add(
                &c,
                "u",
                &body(json!({"equipment": "LS4", "carriage": "A台車", "at": format!("2026-01-{:02}", i + 1), "detail": [1]})),
            )
            .unwrap();
        }
        history_add(&c, "u", &body(json!({"equipment": "LS3", "carriage": "A台車"}))).unwrap();
        let n4: i64 = c.query_row("SELECT COUNT(*) FROM [刃組履歴マスタ] WHERE [設備名]='LS4'", [], |r| r.get(0)).unwrap();
        let n3: i64 = c.query_row("SELECT COUNT(*) FROM [刃組履歴マスタ] WHERE [設備名]='LS3'", [], |r| r.get(0)).unwrap();
        assert_eq!((n4, n3), (20, 1));
        // 古い3件が消え、明細が辞書でなければ空の辞書
        let oldest: String = c.query_row("SELECT MIN([記録日時]) FROM [刃組履歴マスタ] WHERE [設備名]='LS4'", [], |r| r.get(0)).unwrap();
        assert_eq!(oldest, "2026-01-04");
        let d: String = c.query_row("SELECT [明細JSON] FROM [刃組履歴マスタ] LIMIT 1", [], |r| r.get(0)).unwrap();
        assert_eq!(d, "{}");
        assert!(history_add(&c, "u", &body(json!({"equipment": "LS4"}))).is_err());
    }

    #[test]
    fn carriage_seed_is_idempotent() {
        let c = db();
        assert_eq!(carriage_seed(&c, "u", "LS4").unwrap(), 2);
        assert_eq!(carriage_seed(&c, "u", "ls4").unwrap(), 0);
        assert_eq!(carriage_seed(&c, "u", " ").unwrap(), 0);
        let orders: Vec<i64> = c
            .prepare("SELECT [表示順] FROM [台車マスタ] ORDER BY [表示順]")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(orders, vec![10, 20]);
    }
}
