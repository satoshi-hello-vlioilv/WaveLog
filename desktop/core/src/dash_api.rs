//! ダッシュボードの数える口と設備グループの口（§9.628・§9.797）: `/api/dashboard/query`・`/fields`・`/sources`・`/equip-tree`・
//! `/api/masters/equipgroups`（一覧・作る・`/update`・`/delete`）。
//!
//! 数えるだけの POST（query・fields）はどのモードの端末でも通り、錠も取らない（`access_calc::READ_ONLY_POST`）。
//! 設備グループは現場のマスタ（マスタ編集の段が掛かる）。組み・セットの口は `dash_store.rs`。

use crate::dash_answer::{answer_of, board_answer, equip_tree, equipment_seen, fields_answer, strs, text, Answer, Ctx};
use crate::dash_equip as equip;
use crate::dash_layout::{clean_panel, Obj, ROWS};
use crate::dash_sources::{self as sources, Fail as Why, Live, Sources};
use crate::dashboard_master::{self as dm, Stop};
use crate::master_http::{body_of, open_master, reply_with, tx, user_id, write, Out};
use crate::pyish::{py_int_str, truthy};
use crate::table_def::Fail;
use crate::{error_reply, Ask, Reply};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::HashSet;

/// 1枚のパネルの数。合わせた表は {groups, equipOrder, now}・稼働と ABC は設備ごとの答え・ほかは集計表と同じ形。
pub fn panel_answer(p: &Value, ctx: &Ctx) -> Answer {
    if p["visual"] == "board" {
        Ok(board_answer(p, ctx))
    } else {
        answer_of(p, ctx)
    }
}

fn group_rows() -> Result<Vec<Value>, Fail> {
    let (c, t) = (open_master()?, dm::equip_group());
    let rows = if t.exists(&c)? { dm::rows(&c, &t)? } else { Vec::new() };
    Ok(rows.into_iter().map(Value::Object).collect())
}

/// いま・設備グループの行を持って答える。
fn asked(f: impl FnOnce(&Ctx) -> Reply) -> Reply {
    match group_rows() {
        Ok(groups) => f(&Ctx { now: now(), groups, src: &Live }),
        Err(e) => error_reply(500, "read_failed", &format!("設備グループを読めません: {e}")),
    }
}

fn now() -> chrono::NaiveDateTime {
    use chrono::Timelike;
    let t = chrono::Local::now().naive_local();
    t.with_nanosecond(0).unwrap_or(t)
}

fn told(r: Result<Value, Why>) -> Reply {
    match r {
        Ok(v) => Reply::json(200, &v),
        Err(f) => Reply::json(f.status, &json!({"error": f.error, "kind": f.kind})),
    }
}

pub fn query_post(ask: &Ask) -> Reply {
    let x = body_of(ask).unwrap_or_default();
    let raw = x.get("panel").filter(|p| truthy(p)).cloned().unwrap_or(json!({}));
    match clean_panel(&raw, 0, ROWS.1) {
        Ok(p) => asked(|ctx| told(panel_answer(&p, ctx).map(Value::Object))),
        Err(m) => Reply::json(400, &json!({"error": m})),
    }
}

/// パネルを組む所の左のカラムの札（source・equips・calc）。
pub fn fields_post(ask: &Ask) -> Reply {
    let x = Value::Object(body_of(ask).unwrap_or_default());
    let calc = crate::formula::clean_calc(&x["calc"]).unwrap_or_default();
    told(fields_answer(&text(&x, "source"), &strs(&x, "equips"), &calc, &Live))
}

/// パネルに使える元の並び・設備グループのまとめ方・役割 → 元の鍵（組み込みの role: を名前で言うため）・自設備の印。
pub fn sources_get(_: &Ask) -> Reply {
    asked(|ctx| {
        let sets = equip::sets(&ctx.groups);
        Reply::json(200, &json!({"items": Live.items(), "egroupSets": sets, "roles": sources::roles(), "mine": sources::MINE}))
    })
}

fn seen_names(seen: &[Value]) -> Vec<String> {
    seen.iter().map(|x| text(x, "name")).collect()
}

/// スライサーの設備: 実際に出てくる設備と、設備グループのまとめ方ごとの入り方。
pub fn tree_get(_: &Ask) -> Reply {
    asked(|ctx| {
        let names = seen_names(&equipment_seen(ctx));
        Reply::json(200, &json!({"sets": equip_tree(&names, &ctx.groups), "names": names}))
    })
}

// ---------------------------------------------------------------- 設備グループ（現場のマスタ）
/// 一覧（グループごとに、いま当てはまる設備 matched）と、選べる設備（実際に出てくる設備＋グループに書いてある名前）。
pub fn listing(rows: &[Value], mut seen: Vec<Value>) -> Obj {
    let mut items = equip::views(rows);
    let mut have: HashSet<String> = seen_names(&seen).iter().map(|n| equip::norm(n)).collect();
    for n in items.iter().flat_map(|x| strs(x, "equipment")) {
        if have.insert(equip::norm(&n)) {
            seen.push(json!({"name": n, "from": [], "n": 0}));
        }
    }
    let names = seen_names(&seen);
    let mark = |g: &mut Value| g["matched"] = json!(equip::members_in(g, &names));
    items.iter_mut().for_each(mark);
    let mut sets = equip::sets(rows);
    sets.iter_mut().filter_map(|s| s["groups"].as_array_mut()).flatten().for_each(mark);
    let out = json!({"items": items, "sets": sets, "equipments": names, "seen": seen});
    out.as_object().cloned().unwrap_or_default()
}

/// 設備を数えるために別の接続を開くので、書込の接続の外で作る。
fn listed(status: u16, extra: Option<(&str, Value)>) -> Reply {
    asked(|ctx| {
        let mut out = listing(&ctx.groups, equipment_seen(ctx));
        out.extend(extra.map(|(k, v)| (k.to_string(), v)));
        Reply::json(status, &Value::Object(out))
    })
}

pub fn groups_get(_: &Ask) -> Reply {
    listed(200, None)
}

/// 書いて、確定したあとの一覧を答える。
fn change(ask: &Ask, endpoint: &str, status: u16, f: impl FnOnce(&Connection, &Obj, &str) -> Result<Value, Stop>) -> Reply {
    let x = match body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let mut wrote = None;
    let done = write(endpoint, &uid, |c| {
        let mut stopped = None;
        let out = tx(c, || {
            f(c, &x, &uid).map_err(|s| {
                stopped = Some(s);
                Fail::Value(String::new()) // 取引を戻すためだけの印（答えは`stopped`から作る）
            })
        });
        match (out, stopped) {
            (Ok(v), _) => {
                wrote = Some(v);
                Ok(Out { status, body: Value::Null })
            }
            (Err(_), Some(s)) => s.out(),
            (Err(e), None) => Err(e),
        }
    });
    let mut out = reply_with(done, "設備グループを保存できませんでした");
    if let Some(id) = wrote {
        let list = listed(status, (status == 201).then_some(("created", id)));
        (out.status, out.body) = (list.status, list.body);
    }
    out
}

fn id_of(x: &Obj) -> Result<Value, Stop> {
    let id = x.get("id").and_then(|v| crate::master_http::int_of(v).ok());
    id.map(|i| json!(i)).ok_or_else(|| Stop::Layout("直す・消す設備グループ（id）がありません。".into()))
}

/// 画面が持っている版（読めなければ突き合わせない）。
fn base_rev(x: &Obj) -> Option<i64> {
    match x.get("base_rev")? {
        Value::String(s) => py_int_str(s),
        v => v.as_i64(),
    }
}

pub fn groups_post(ask: &Ask) -> Reply {
    change(ask, "masters.equipgroups_create", 201, |c, x, uid| {
        dm::group_write(c, None, &equip::clean_row(x, false).map_err(Stop::Layout)?, uid, None)
    })
}

/// マスタ管理の約束（§9.82: 直すのは /update・id は本文）。
pub fn groups_update(ask: &Ask) -> Reply {
    change(ask, "masters.equipgroups_update", 200, |c, x, uid| {
        dm::group_write(c, Some(&id_of(x)?), &equip::clean_row(x, true).map_err(Stop::Layout)?, uid, base_rev(x))
    })
}

pub fn groups_delete(ask: &Ask) -> Reply {
    change(ask, "masters.equipgroups_delete", 200, |c, x, _| {
        dm::delete(c, &dm::equip_group(), &id_of(x)?, base_rev(x)).map(|gone| json!(gone))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listing_adds_written_names_and_marks_members() {
        let rows = [
            json!({"id": 1, "名称": "東", "まとめ方": "地域", "設備": "CR,無い", "ルール": "{\"rules\":[{\"op\":\"prefix\",\"value\":\"L-\"}]}", "表示順": "1", "rev": 2}),
        ];
        let seen = vec![json!({"name": "ＣＲ", "from": ["設備マスタ"], "n": 3}), json!({"name": "L-1", "from": [], "n": 0})];
        let out = Value::Object(listing(&rows, seen));
        assert_eq!(out["equipments"], json!(["ＣＲ", "L-1", "無い"]));
        assert_eq!(out["items"][0]["matched"], out["equipments"]);
        assert_eq!(out["sets"][0]["groups"][0]["matched"], out["equipments"]);
        assert_eq!(out["seen"][2], json!({"name": "無い", "from": [], "n": 0}));
    }
}
