//! 操業データ項目マスタの「並び・群・記録配置」を書く側（P4・§9.762）。
//!
//! 書く口は3つ: 並び・群・列幅・置き場・必須・出す/出さない（`/layout`）・③「記録した値」の配置（`/record-layout`）・
//! 群のふるまい（`/group`）。Python の `operation_repo.item_layout_save`／`record_layout_save`／`group_flags_save`／`_override_write`／
//! `_override_map`／`_same_as_common` と、`routes/masters/operation.py` の書く POST 3本の写し。**書くのはここの1か所**。
//!
//! 約束（Python と同じ）: 渡された行だけを書く・並びは「席の入れ替え」（いま在る席を昇順に均し、新しい並びでその席へ座らせる）・
//! 設備を選んでいるときは共通の行でなく「設備別レイアウト」へ書き、**共通と同じ値になった鍵は落とす**・
//! 群の設定は渡した欄だけ書く（群幅・ダミーは渡したときだけ）・記録配置は`follow`なら`[記録順]`を空へ戻す。

use crate::master_http::{body_of, reply, tx, user_id, write};
use crate::operation_item::{def, normalize_group_span, normalize_place, normalize_span, ready, s, st, to_int, TABLE};
use crate::pyish::{py_dumps, py_strip, truthy};
use crate::table_def::Fail;
use crate::{Ask, Reply};
use rusqlite::Connection;
use serde_json::{json, Map, Value};

const KEYS: [&str; 8] = ["place", "group", "order", "span", "groupSpan", "fold", "showWhen", "dummy"];

/// 設備別レイアウトの保存値を読む。**壊れていたら「上書きなし」**。
fn override_map(raw: Option<&Value>) -> Map<String, Value> {
    let Some(Value::String(t)) = raw.filter(|v| truthy(v)) else { return Map::new() };
    let Ok(Value::Object(src)) = serde_json::from_str::<Value>(t) else { return Map::new() };
    let mut out = Map::new();
    for (eq, v) in src {
        let eq = py_strip(&eq).to_string();
        let Value::Object(v) = v else { continue };
        if eq.is_empty() {
            continue;
        }
        let one: Map<String, Value> = KEYS.iter().filter_map(|k| v.get(*k).map(|x| ((*k).to_string(), x.clone()))).collect();
        if !one.is_empty() {
            out.insert(eq, Value::Object(one));
        }
    }
    out
}

/// 上書きを書く形（空の設備は落とし、全部空なら NULL）。
fn override_json(m: &Map<String, Value>) -> Value {
    let kept: Map<String, Value> =
        m.iter().filter(|(_, v)| v.as_object().is_some_and(|o| !o.is_empty())).map(|(k, v)| (k.clone(), v.clone())).collect();
    if kept.is_empty() {
        Value::Null
    } else {
        json!(py_dumps(&Value::Object(kept)))
    }
}

/// 項目1行の「共通の側の値」（`item_rows()` の行のうち、ここが比べる・引く物だけ）。
struct Item {
    id: i64,
    equipment: String,
    name: String,
    enabled: bool,
    group: String,
    order: Value,
    span: i64,
    place: String,
    fold: bool,
    show_when: Vec<String>,
    group_span: i64,
    dummy: bool,
    overrides: Map<String, Value>,
}

fn item_of(d: &Map<String, Value>) -> Item {
    let g = |k: &str| d.get(k).cloned().unwrap_or(Value::Null);
    let b = |k: &str, null_as: bool| match d.get(k) {
        None | Some(Value::Null) => null_as,
        Some(v) => truthy(v),
    };
    let when = s(d.get("表示条件")).replace('、', ",");
    Item {
        id: g("項目ID").as_i64().unwrap_or(0),
        equipment: st(d.get("設備名")),
        name: st(d.get("項目名")),
        enabled: b("有効", true),
        group: st(d.get("群")),
        order: g("表示順"),
        span: normalize_span(d.get("列幅")),
        place: normalize_place(d.get("置き場")),
        fold: b("群折りたたみ", false),
        show_when: when.split(',').filter(|x| !py_strip(x).is_empty()).map(str::to_string).collect(),
        group_span: normalize_group_span(d.get("群幅")),
        dummy: b("ダミー", false),
        overrides: override_map(d.get("設備別レイアウト")),
    }
}

/// `item_rows(c, True)`（有効でない行も含む・表示順→ID）。
fn item_rows(c: &Connection) -> Result<Vec<Item>, Fail> {
    Ok(def().fetch(c, "", &[], None)?.iter().map(item_of).collect())
}

fn join_when(v: &[String]) -> String {
    v.iter().map(|x| py_strip(x)).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(",")
}

/// その鍵の値が共通の行と同じか（形をそろえてから比べる）。
fn same_as_common(key: &str, value: &Value, common: &Item) -> bool {
    match key {
        "showWhen" => {
            let mine = s(Some(value)).split(',').map(|x| py_strip(x).to_string()).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(",");
            mine == join_when(&common.show_when)
        }
        "fold" => truthy(value) == common.fold,
        "dummy" => truthy(value) == common.dummy,
        "order" | "span" | "groupSpan" => {
            let cur = match key {
                "order" => to_int(&common.order).or(if common.order.is_null() { Some(0) } else { None }),
                "span" => Some(common.span),
                _ => Some(common.group_span),
            };
            matches!((to_int(value), cur), (Some(a), Some(b)) if a == b)
        }
        _ => {
            let cur = match key {
                "group" => common.group.clone(),
                _ => common.place.clone(),
            };
            st(Some(value)) == py_strip(&cur)
        }
    }
}

/// 1行の「設備ごとの上書き」を書く。触った鍵だけ重ね、共通と同じ値になった鍵は落とす。→ 書いた行数
fn override_write(
    c: &Connection,
    uid: &str,
    id: i64,
    eq: &str,
    patch: &[(&str, Option<Value>)],
    common: Option<&Item>,
) -> Result<usize, Fail> {
    let raw: Option<Value> = match c
        .query_row(&format!("SELECT [設備別レイアウト] FROM [{TABLE}] WHERE [項目ID]=?"), [id], |r| r.get::<_, Option<String>>(0))
    {
        Ok(v) => v.map(Value::String),
        Err(rusqlite::Error::QueryReturnedNoRows) => None,
        Err(e) => return Err(e.into()),
    };
    let mut m = override_map(raw.as_ref());
    let eq = py_strip(eq);
    if eq.is_empty() {
        return Ok(0);
    }
    let mut one = m.get(eq).and_then(Value::as_object).cloned().unwrap_or_default();
    for (k, v) in patch {
        match v {
            None => {
                one.remove(*k);
            }
            Some(v) if common.is_some_and(|cm| same_as_common(k, v, cm)) => {
                one.remove(*k);
            }
            Some(v) => {
                one.insert((*k).to_string(), v.clone());
            }
        }
    }
    if one.is_empty() {
        m.remove(eq);
    } else {
        m.insert(eq.to_string(), Value::Object(one));
    }
    let json = override_json(&m);
    let p: Vec<rusqlite::types::Value> =
        vec![crate::sqlfn::sql_of(&json), rusqlite::types::Value::Text(uid.to_string()), rusqlite::types::Value::Integer(id)];
    Ok(c.execute(
        &format!("UPDATE [{TABLE}] SET [設備別レイアウト]=?,[更新者ID]=?,[更新日時]=Now() WHERE [項目ID]=?"),
        rusqlite::params_from_iter(p),
    )?)
}

fn when_text(v: Option<&Value>) -> String {
    match v {
        Some(Value::Array(a)) => a.iter().map(|x| st(Some(x))).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(","),
        other => s(other),
    }
}

/// 並び・群・列幅・置き場・必須・出す/出さないをまとめて書く（`item_layout_save`）。→ 書いた行数
pub fn layout_save(c: &Connection, uid: &str, rows: &[Value], equipment: &str) -> Result<i64, Fail> {
    let t = def();
    ready(c, &t)?;
    let todo: Vec<(i64, &Value)> = rows.iter().filter_map(|r| r.get("id").and_then(to_int).map(|id| (id, r))).collect();
    if todo.is_empty() {
        return Ok(0);
    }
    let mut slots: Vec<i64> = Vec::new();
    for (id, _) in &todo {
        let v: Option<Value> = match c
            .query_row(&format!("SELECT [表示順] FROM [{TABLE}] WHERE [項目ID]=?"), [id], |r| r.get::<_, rusqlite::types::Value>(0))
        {
            Ok(v) => Some(crate::sqlfn::json_of(rusqlite::types::ValueRef::from(&v))),
            Err(rusqlite::Error::QueryReturnedNoRows) => None,
            Err(e) => return Err(e.into()),
        };
        slots.push(v.as_ref().and_then(to_int).unwrap_or(0));
    }
    slots.sort_unstable();
    for i in 1..slots.len() {
        if slots[i] <= slots[i - 1] {
            slots[i] = slots[i - 1] + 1;
        }
    }
    let eq = py_strip(equipment);
    let mut n: i64 = 0;
    if !eq.is_empty() {
        let base = item_rows(c)?;
        for (i, (id, r)) in todo.iter().enumerate() {
            let patch: [(&str, Option<Value>); 6] = [
                ("group", Some(json!(st(r.get("group"))))),
                ("order", Some(json!(slots[i]))),
                ("span", Some(json!(normalize_span(r.get("span"))))),
                ("place", Some(json!(normalize_place(r.get("place"))))),
                ("fold", Some(json!(r.get("fold").is_some_and(truthy)))),
                ("showWhen", Some(json!(when_text(r.get("showWhen"))))),
            ];
            n += override_write(c, uid, *id, eq, &patch, base.iter().find(|x| x.id == *id))? as i64;
        }
        return Ok(n);
    }
    for (i, (id, r)) in todo.iter().enumerate() {
        let p: Vec<rusqlite::types::Value> = vec![
            rusqlite::types::Value::Text(st(r.get("group"))),
            rusqlite::types::Value::Integer(slots[i]),
            rusqlite::types::Value::Integer(normalize_span(r.get("span"))),
            rusqlite::types::Value::Text(normalize_place(r.get("place"))),
            rusqlite::types::Value::Integer(if r.get("required").is_some_and(truthy) { -1 } else { 0 }),
            rusqlite::types::Value::Integer(if r.get("enabled") == Some(&Value::Bool(false)) { 0 } else { -1 }),
            rusqlite::types::Value::Integer(if r.get("fold").is_some_and(truthy) { -1 } else { 0 }),
            rusqlite::types::Value::Text(when_text(r.get("showWhen"))),
            rusqlite::types::Value::Text(uid.to_string()),
            rusqlite::types::Value::Integer(*id),
        ];
        n += c.execute(
            &format!(
                "UPDATE [{TABLE}] SET [群]=?,[表示順]=?,[列幅]=?,[置き場]=?,[必須]=?,[有効]=?,[群折りたたみ]=?,[表示条件]=?,[更新者ID]=?,[更新日時]=Now() WHERE [項目ID]=?"
            ),
            rusqlite::params_from_iter(p),
        )? as i64;
    }
    Ok(n)
}

/// ③「記録した値」の配置をまとめて書く（`record_layout_save`）。→ 数えた行数（無い行も1と数える）
pub fn record_layout_save(c: &Connection, uid: &str, rows: &[Value]) -> Result<i64, Fail> {
    let t = def();
    ready(c, &t)?;
    let mut n = 0;
    for (i, r) in rows.iter().enumerate() {
        let Some(id) = r.get("id").and_then(to_int) else { continue };
        let show = if r.get("show") == Some(&Value::Bool(false)) { 0 } else { -1 };
        let order = if r.get("follow").is_some_and(truthy) { Value::Null } else { json!((i as i64 + 1) * 10) };
        let p: Vec<rusqlite::types::Value> = vec![
            rusqlite::types::Value::Integer(show),
            rusqlite::types::Value::Text(st(r.get("group"))),
            crate::sqlfn::sql_of(&order),
            rusqlite::types::Value::Text(uid.to_string()),
            rusqlite::types::Value::Integer(id),
        ];
        let k = c.execute(
            &format!("UPDATE [{TABLE}] SET [記録表示]=?,[記録群]=?,[記録順]=?,[更新者ID]=?,[更新日時]=Now() WHERE [項目ID]=?"),
            rusqlite::params_from_iter(p),
        )?;
        n += if k > 0 { k as i64 } else { 1 };
    }
    Ok(n)
}

/// 群のふるまいを、その群の全部の行へ書く（`group_flags_save`）。→ 書いた行数
#[allow(clippy::too_many_arguments)]
pub fn group_flags_save(
    c: &Connection,
    uid: &str,
    place: Option<&Value>,
    group: Option<&Value>,
    fold: bool,
    show_when: Option<&Value>,
    group_span: Option<&Value>,
    dummy: Option<&Value>,
    equipment: &str,
) -> Result<i64, Fail> {
    let t = def();
    ready(c, &t)?;
    let when = when_text(show_when);
    let eq = py_strip(equipment);
    if !eq.is_empty() {
        let want_g = s(group);
        let want_p = normalize_place(place);
        let base = item_rows(c)?;
        // 効いている群で引く（その設備の上書きを重ねたあと）
        let ids =
            items_for_equipment(&base, eq).into_iter().filter(|x| x.group == want_g && x.place == want_p).map(|x| x.id).collect::<Vec<_>>();
        let mut patch: Vec<(&str, Option<Value>)> = vec![("fold", Some(json!(fold))), ("showWhen", Some(json!(when)))];
        if let Some(g) = group_span.filter(|v| !v.is_null()) {
            patch.push(("groupSpan", Some(json!(normalize_group_span(Some(g))))));
        }
        if let Some(d) = dummy.filter(|v| !v.is_null()) {
            patch.push(("dummy", Some(json!(truthy(d)))));
        }
        let mut n = 0;
        for id in ids {
            n += override_write(c, uid, id, eq, &patch, base.iter().find(|x| x.id == id))? as i64;
        }
        return Ok(n);
    }
    let mut sets = "[群折りたたみ]=?,[表示条件]=?".to_string();
    let mut args: Vec<rusqlite::types::Value> =
        vec![rusqlite::types::Value::Integer(if fold { -1 } else { 0 }), rusqlite::types::Value::Text(when)];
    if let Some(g) = group_span.filter(|v| !v.is_null()) {
        sets.push_str(",[群幅]=?");
        args.push(rusqlite::types::Value::Integer(normalize_group_span(Some(g))));
    }
    if let Some(d) = dummy.filter(|v| !v.is_null()) {
        sets.push_str(",[ダミー]=?");
        args.push(rusqlite::types::Value::Integer(if truthy(d) { -1 } else { 0 }));
    }
    args.push(rusqlite::types::Value::Text(uid.to_string()));
    args.push(rusqlite::types::Value::Text(s(group)));
    args.push(rusqlite::types::Value::Text("準備".to_string()));
    args.push(rusqlite::types::Value::Text(normalize_place(place)));
    let sql = format!(
        "UPDATE [{TABLE}] SET {sets},[更新者ID]=?,[更新日時]=Now() WHERE COALESCE([群],'')=? AND COALESCE(NULLIF([置き場],''),?)=?"
    );
    Ok(c.execute(&sql, rusqlite::params_from_iter(args))? as i64)
}

/// その設備で使う項目に、設備ごとの上書きを重ねたもの（`items_for_equipment(c, eq, True)`）。
fn items_for_equipment(rows: &[Item], eq: &str) -> Vec<Item> {
    let eqv = json!(eq);
    let mut out: Vec<&Item> = Vec::new();
    for it in rows {
        if it.equipment.is_empty() || it.equipment == "*" || crate::schedule_repo::stop_equipment_matches(&json!(it.equipment), &eqv) {
            out.push(it);
        }
    }
    // 同じ名前を2つ並べない。名指しの行が勝つ。
    let named: std::collections::HashSet<&str> =
        out.iter().filter(|x| !x.equipment.is_empty() && x.equipment != "*").map(|x| x.name.as_str()).collect();
    let mut seen = std::collections::HashSet::new();
    let mut uniq = Vec::new();
    for x in out {
        if seen.contains(x.name.as_str()) {
            continue;
        }
        if named.contains(x.name.as_str()) && (x.equipment.is_empty() || x.equipment == "*") {
            continue;
        }
        seen.insert(x.name.as_str());
        uniq.push(x);
    }
    uniq.into_iter().map(|x| apply_override(x, eq)).collect()
}

fn apply_override(x: &Item, eq: &str) -> Item {
    let mut y = Item {
        id: x.id,
        equipment: x.equipment.clone(),
        name: x.name.clone(),
        enabled: x.enabled,
        group: x.group.clone(),
        order: x.order.clone(),
        span: x.span,
        place: x.place.clone(),
        fold: x.fold,
        show_when: x.show_when.clone(),
        group_span: x.group_span,
        dummy: x.dummy,
        overrides: Map::new(),
    };
    let Some(ov) = x.overrides.get(eq).and_then(Value::as_object) else { return y };
    if let Some(v) = ov.get("place") {
        y.place = normalize_place(Some(v));
    }
    if let Some(v) = ov.get("group") {
        y.group = st(Some(v));
    }
    if let Some(v) = ov.get("groupSpan") {
        y.group_span = normalize_group_span(Some(v));
    }
    y
}

// ---- 口（POST） -----------------------------------------------------------------------------------------------------

pub fn layout_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let Some(rows) = x.get("items").and_then(Value::as_array).cloned() else {
        return Reply::json(400, &json!({"error": "items（並び）がありません。"}));
    };
    let eq = st(x.get("equipment"));
    let uid = user_id(&x);
    let r = write("masters.operation_item_layout", &uid, |c| {
        tx(c, || layout_save(c, &uid, &rows, &eq)).map(|n| {
            let label = if eq.is_empty() { "共通（すべての設備）".to_string() } else { eq.clone() };
            json!({"ok": true, "saved": n, "equipment": eq, "message": format!("操業データの並びを保存しました（{label}）。")})
        })
    });
    reply(r, "操業データの並びの保存に失敗しました")
}

pub fn record_layout_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let Some(rows) = x.get("items").and_then(Value::as_array).cloned() else {
        return Reply::json(400, &json!({"error": "items（配置）がありません。"}));
    };
    let uid = user_id(&x);
    let r = write("masters.operation_item_record_layout", &uid, |c| {
        tx(c, || record_layout_save(c, &uid, &rows))
            .map(|n| json!({"ok": true, "saved": n, "message": format!("「記録した値」の配置を保存しました（{n}件）。")}))
    });
    reply(r, "「記録した値」の配置の保存に失敗しました")
}

pub fn group_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let g = st(x.get("group"));
    if g.is_empty() {
        return Reply::json(400, &json!({"error": "群がありません。"}));
    }
    let eq = st(x.get("equipment"));
    let uid = user_id(&x);
    let r = write("masters.operation_item_group", &uid, |c| {
        tx(c, || {
            group_flags_save(
                c,
                &uid,
                x.get("place"),
                x.get("group"),
                x.get("fold").is_some_and(truthy),
                x.get("showWhen"),
                x.get("groupSpan"),
                x.get("dummy"),
                &eq,
            )
        })
        .map(|n| json!({"ok": true, "saved": n, "message": "群の設定を保存しました。"}))
    });
    reply(r, "群の設定の保存に失敗しました")
}
