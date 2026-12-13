//! 予定の行（`作業予定`）を書く側（`backend/repositories/schedule_repo` の `plan_*` の書く関数・§9.732）。
//!
//! **この表を書くのはここの1か所**（読む側は Python・Rust のどちらでもよい）。呼ぶのは書込サイクルの中だけ
//! （サイクルを開く・閉じるのは呼び手の `with_write`・§9.727）。書く前に確かめる決まり（種別・未着手・開始済み・
//! 空の名称…）も、行の位置の決め（`表示順`のずらし・「この行の前」）もここが答える。
//! 設備停止マスタ・内訳・枠の整形（マスタを読んで決める所）は呼び手が済ませ、**決めた値**を渡す。

use crate::{error_reply, sqlfn, Ask, Reply};
use rusqlite::types::Value as Sql;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::path::Path;

const TABLE: &str = "作業予定";
const REORDERABLE: &str = "予定";
const ACTIVE: &str = "([有効] IS NULL OR [有効]<>0)";
const MOVABLE: &str = "([状態] IS NULL OR [状態]='' OR [状態]=?)";
const NOT_FOUND: &str = "指定の予定が見つかりません。";

/// 書けなかった理由。`Value` は利用者へ言える文（呼び手は `ValueError`）、`Stale` は並べ替えの食い違い。
#[derive(Debug, PartialEq)]
pub enum Fail {
    Value(String),
    Stale { order: Vec<i64>, uid: String, pc: String },
    Db(String),
}

impl From<rusqlite::Error> for Fail {
    fn from(e: rusqlite::Error) -> Self {
        Fail::Db(e.to_string())
    }
}

fn value<T>(text: &str) -> Result<T, Fail> {
    Err(Fail::Value(text.to_string()))
}

/// 更新者と端末（監査の列）。
#[derive(Debug, Clone)]
pub struct Who {
    pub uid: String,
    pub pc: String,
}

// ---- 表を整える ---------------------------------------------------------------------------------------

const CREATE: &str = "CREATE TABLE [作業予定] ([予定ID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [表示順] INTEGER, [種別] TEXT, [ロット番号] TEXT, [検査番号] TEXT, [鋳造番号] TEXT, [予定名称] TEXT, [明細JSON] TEXT, [固定開始日時] TEXT, [見積分] REAL, [状態] TEXT, [実績測定ID] TEXT, [備考] TEXT, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME, [親予定ID] INTEGER, [登録端末名] TEXT, [更新端末名] TEXT, [操作ID] TEXT)";
/// 後から足した列（無ければ足す）。
const ADDED: [(&str, &str); 8] = [
    ("親予定ID", "INTEGER"),
    ("登録端末名", "TEXT"),
    ("更新端末名", "TEXT"),
    ("実績JSON", "TEXT"),
    ("操作ID", "TEXT"),
    ("手入力実績JSON", "TEXT"),
    ("開始判定JSON", "TEXT"),
    ("停止見送りJSON", "TEXT"),
];

fn columns(c: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut st = c.prepare(&format!("SELECT name FROM pragma_table_info('{TABLE}')"))?;
    let rows = st.query_map([], |r| r.get::<_, String>(0))?;
    rows.collect()
}

/// 表が無ければ作り、後から足した列が無ければ足す。作ったら `true`。
pub fn ensure_table(c: &Connection) -> Result<bool, Fail> {
    let have = columns(c)?;
    if have.is_empty() {
        c.execute_batch(&format!("{CREATE}; CREATE INDEX [IX_作業予定_設備順] ON [作業予定] ([設備名],[表示順]);"))?;
        return Ok(true);
    }
    for (name, ty) in ADDED {
        if !have.iter().any(|h| h == name) {
            // 別の端末が今まさに足したときは「列が重複」で断られる。もう在るので続ける。
            if let Err(e) = c.execute(&format!("ALTER TABLE [{TABLE}] ADD COLUMN [{name}] {ty}"), []) {
                if !columns(c)?.iter().any(|h| h == name) {
                    return Err(e.into());
                }
            }
        }
    }
    Ok(false)
}

// ---- 小さな道具 ---------------------------------------------------------------------------------------

fn text_of(r: &rusqlite::Row, i: usize) -> rusqlite::Result<String> {
    Ok(match r.get_ref(i)? {
        rusqlite::types::ValueRef::Null => String::new(),
        rusqlite::types::ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
        rusqlite::types::ValueRef::Integer(n) => n.to_string(),
        rusqlite::types::ValueRef::Real(f) => f.to_string(),
        rusqlite::types::ValueRef::Blob(_) => String::new(),
    })
}

fn json_text(v: &Value) -> String {
    serde_json::to_string(v).unwrap_or_default()
}

fn sql_of(v: &Value) -> Result<Sql, Fail> {
    Ok(match v {
        Value::Null => Sql::Null,
        Value::Bool(b) => Sql::Integer(i64::from(*b)),
        Value::Number(n) => n.as_i64().map(Sql::Integer).unwrap_or_else(|| Sql::Real(n.as_f64().unwrap_or(0.0))),
        Value::String(s) => Sql::Text(s.clone()),
        _ => return value("書き込めない値です。"),
    })
}

fn chars_upto(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// `Value` を Python の `str()` に近い字へ（文字・数・空）。
fn str_of(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => (if *b { "True" } else { "False" }).to_string(),
        other => other.to_string(),
    }
}

fn stamp(c: &Connection, set: &str, mut params: Vec<Sql>, who: &Who, id: i64) -> Result<usize, Fail> {
    params.extend([Sql::Text(who.uid.clone()), Sql::Text(who.pc.clone()), Sql::Integer(id)]);
    Ok(c.execute(
        &format!("UPDATE [{TABLE}] SET {set}[更新者ID]=?,[更新端末名]=?,[更新日時]=Now() WHERE [予定ID]=?"),
        params_from_iter(params),
    )?)
}

fn row_kind(c: &Connection, id: i64) -> Result<String, Fail> {
    let k: Option<String> = c.query_row(&format!("SELECT [種別] FROM [{TABLE}] WHERE [予定ID]=?"), [id], |r| text_of(r, 0)).optional()?;
    k.ok_or_else(|| Fail::Value(NOT_FOUND.to_string()))
}

// ---- 1行の更新 ----------------------------------------------------------------------------------------

/// 手で入れた実際の時刻を書き、完了にする。`keep` は自動で入れるとき（時刻がある行・取り消した行は書かない）。
pub fn set_manual_times(c: &Connection, id: i64, who: &Who, payload: &Value, keep: bool) -> Result<usize, Fail> {
    ensure_table(c)?;
    let row: Option<(String, String, String)> = c
        .query_row(&format!("SELECT [種別],[手入力実績JSON],[状態] FROM [{TABLE}] WHERE [予定ID]=?"), [id], |r| {
            Ok((text_of(r, 0)?, text_of(r, 1)?, text_of(r, 2)?))
        })
        .optional()?;
    let Some((kind, times, state)) = row else { return value(NOT_FOUND) };
    if keep && (!times.trim().is_empty() || state == "取消") {
        return Ok(0);
    }
    if kind != "作業" && kind != "設備停止" {
        return value("実際の時刻を入れられるのは作業と設備停止だけです。");
    }
    stamp(c, "[手入力実績JSON]=?,[状態]=?,", vec![Sql::Text(json_text(payload)), Sql::Text("完了".into())], who, id)
}

/// 開始判定を書く。親の作業と設備停止だけ・既に開始した行は書き直さない。
pub fn set_start_flag(c: &Connection, id: i64, who: &Who, payload: &Value) -> Result<usize, Fail> {
    ensure_table(c)?;
    let row: Option<(String, Option<i64>, String)> = c
        .query_row(&format!("SELECT [種別],[親予定ID],[開始判定JSON] FROM [{TABLE}] WHERE [予定ID]=?"), [id], |r| {
            Ok((text_of(r, 0)?, r.get(1)?, text_of(r, 2)?))
        })
        .optional()?;
    let Some((kind, parent, flag)) = row else { return value(NOT_FOUND) };
    if (kind != "作業" && kind != "設備停止") || parent.is_some() {
        return value("開始できるのは作業ロット（親の行）と設備停止だけです。");
    }
    if !flag.trim().is_empty() {
        return Ok(0);
    }
    stamp(c, "[開始判定JSON]=?,", vec![Sql::Text(json_text(payload))], who, id)
}

/// 「今回は入れない」を丸ごと書き替える（空なら消す）。作業の親の行だけ。
pub fn set_stop_skips(c: &Connection, id: i64, who: &Who, skips: &Value) -> Result<usize, Fail> {
    ensure_table(c)?;
    let row: Option<(String, Option<i64>)> = c
        .query_row(&format!("SELECT [種別],[親予定ID] FROM [{TABLE}] WHERE [予定ID]=?"), [id], |r| Ok((text_of(r, 0)?, r.get(1)?)))
        .optional()?;
    let Some((kind, parent)) = row else { return value(NOT_FOUND) };
    if kind != "作業" || parent.is_some() {
        return value("見送りを持てるのは作業ロット（親の行）だけです。");
    }
    let empty = match skips {
        Value::Null => true,
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        Value::String(s) => s.is_empty(),
        _ => false,
    };
    let v = if empty { Sql::Null } else { Sql::Text(json_text(skips)) };
    stamp(c, "[停止見送りJSON]=?,", vec![v], who, id)
}

/// 枠の行き先（日付・直）を入れ替える。`[予定名称]`と`[明細JSON]`は必ず一緒に書く。`frame` は整形済み（呼び手）。
pub fn set_frame(c: &Connection, id: i64, who: &Who, label: &str, frame: &Value) -> Result<usize, Fail> {
    ensure_table(c)?;
    if row_kind(c, id)? != "枠" {
        return value("日付・直を書き換えられるのは枠の行だけです。");
    }
    if frame.get("frameDate").map(str_of).unwrap_or_default().is_empty() {
        return value("枠には日付を指定してください。");
    }
    stamp(c, "[予定名称]=?,[明細JSON]=?,", vec![Sql::Text(label.to_string()), Sql::Text(json_text(frame))], who, id)
}

/// `[明細JSON]`へ指定した鍵だけを重ねる（全置換にしない）。作業の行だけ。戻り値は（行数, 壊れた明細の知らせ）。
pub fn merge_detail(c: &Connection, id: i64, who: &Who, changes: &Value) -> Result<(usize, Option<String>), Fail> {
    ensure_table(c)?;
    let Some(changes) = changes.as_object().filter(|m| !m.is_empty()) else { return Ok((0, None)) };
    let row: Option<(String, String)> = c
        .query_row(&format!("SELECT [種別],[明細JSON] FROM [{TABLE}] WHERE [予定ID]=?"), [id], |r| {
            Ok((text_of(r, 0)?, text_of(r, 1)?))
        })
        .optional()?;
    let Some((kind, raw)) = row else { return value(NOT_FOUND) };
    if kind != "作業" {
        return value("元データの取り込みができるのは作業の行だけです。");
    }
    let (mut detail, warn): (Map<String, Value>, Option<String>) =
        match serde_json::from_str::<Value>(if raw.trim().is_empty() { "{}" } else { &raw }) {
            Ok(Value::Object(m)) => (m, None),
            Ok(_) => (Map::new(), None),
            Err(e) => (Map::new(), Some(e.to_string())),
        };
    for (k, v) in changes {
        let key = k.trim();
        if key.is_empty() {
            continue;
        }
        detail.insert(key.to_string(), Value::String(chars_upto(&str_of(v), 200)));
    }
    let n = stamp(c, "[明細JSON]=?,", vec![Sql::Text(json_text(&Value::Object(detail)))], who, id)?;
    Ok((n, warn))
}

/// `[明細JSON]`を（呼び手が決めた）文字で置き換える。種別が合う行だけ（設備停止の内訳に使う）。
pub fn set_detail_text(c: &Connection, id: i64, who: &Who, kind_must: &str, kind_error: &str, payload: &str) -> Result<usize, Fail> {
    ensure_table(c)?;
    if row_kind(c, id)? != kind_must {
        return value(kind_error);
    }
    stamp(c, "[明細JSON]=?,", vec![Sql::Text(payload.to_string())], who, id)
}

/// 見積・固定開始・備考・状態・名称（申し送りと設備停止だけ）を書く。
pub fn update(c: &Connection, id: i64, who: &Who, fields: &Map<String, Value>) -> Result<usize, Fail> {
    ensure_table(c)?;
    let kind = row_kind(c, id)?;
    let mut fields = fields.clone();
    if let Some(t) = fields.get("title").cloned() {
        if kind != "コメント" && kind != "設備停止" {
            return value("名称を書き換えられるのは申し送りと設備停止だけです。");
        }
        let title = chars_upto(&str_of(&t), 200);
        if kind == "設備停止" && title.trim().is_empty() {
            return value("設備停止の名称を入力してください。");
        }
        fields.insert("title".into(), Value::String(title));
    }
    let (mut sets, mut params) = (String::new(), Vec::new());
    for (key, col) in
        [("estimateMinutes", "見積分"), ("fixedStart", "固定開始日時"), ("remark", "備考"), ("state", "状態"), ("title", "予定名称")]
    {
        if let Some(v) = fields.get(key) {
            sets.push_str(&format!("[{col}]=?,"));
            params.push(sql_of(v)?);
        }
    }
    if sets.is_empty() {
        return Ok(0);
    }
    stamp(c, &sets, params, who, id)
}

/// 予定を外す（有効を0へ）。子ロットも一緒に。戻り値は親の行数。
pub fn delete(c: &Connection, id: i64, who: &Who) -> Result<usize, Fail> {
    ensure_table(c)?;
    let n = stamp(c, "[有効]=0,", vec![], who, id)?;
    c.execute(
        &format!("UPDATE [{TABLE}] SET [有効]=0,[更新者ID]=?,[更新端末名]=?,[更新日時]=Now() WHERE [親予定ID]=? AND {ACTIVE}"),
        params![who.uid, who.pc, id],
    )?;
    Ok(n)
}

// ---- 並べ替え -----------------------------------------------------------------------------------------

/// 画面から来る ID は数でも数字の文字でもよい（SQLite が列の型で比べるのと同じ読み方）。
fn id_of(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

fn ids_of(v: Option<&Value>) -> Option<Vec<i64>> {
    v.and_then(Value::as_array).map(|a| a.iter().filter_map(id_of).collect())
}

/// 未着手の予定の並べ替え。`given` は対象の全件と過不足なく一致すること。
pub fn reorder(
    c: &Connection,
    equipment: &str,
    given: &[i64],
    who: &Who,
    reorderable_ids: Option<&[i64]>,
    base_ids: Option<&[i64]>,
) -> Result<usize, Fail> {
    ensure_table(c)?;
    let equipment = equipment.trim();
    if equipment.is_empty() {
        return value("設備名を指定してください。");
    }
    let mut st = c.prepare(&format!("SELECT [予定ID],[表示順],[状態],[親予定ID] FROM [{TABLE}] WHERE [設備名]=? AND {ACTIVE}"))?;
    let rows: Vec<(i64, i64, String, Option<i64>)> = st
        .query_map([equipment], |r| Ok((r.get(0)?, r.get::<_, Option<i64>>(1)?.unwrap_or(0), text_of(r, 2)?, r.get(3)?)))?
        .collect::<Result<_, _>>()?;
    drop(st);
    let mut children_of: std::collections::HashMap<i64, Vec<i64>> = Default::default();
    for r in &rows {
        if let Some(p) = r.3 {
            children_of.entry(p).or_default().push(r.0);
        }
    }
    let parents: Vec<&(i64, i64, String, Option<i64>)> = rows.iter().filter(|r| r.3.is_none()).collect();
    let reorderable: std::collections::HashSet<i64> = match reorderable_ids {
        None => parents.iter().filter(|r| r.2.is_empty() || r.2 == REORDERABLE).map(|r| r.0).collect(),
        Some(ids) => ids.iter().copied().filter(|i| parents.iter().any(|p| p.0 == *i)).collect(),
    };
    let fixed_max = parents.iter().filter(|r| !reorderable.contains(&r.0)).map(|r| r.1).max().unwrap_or(0);
    let given_set: std::collections::HashSet<i64> = given.iter().copied().collect();
    if given_set.len() != given.len() {
        return value("並べ替え対象に重複があります。");
    }
    if given_set != reorderable {
        return value("並べ替え対象が現在の未着手予定と一致しません(追加・削除の直後は最新の一覧を取得し直してください)。");
    }
    if let Some(base_ids) = base_ids {
        let mut sorted: Vec<&&(i64, i64, String, Option<i64>)> = parents.iter().collect();
        sorted.sort_by_key(|r| (r.1, r.0));
        let now_order: Vec<i64> = sorted.iter().map(|r| r.0).filter(|i| reorderable.contains(i)).collect();
        let base: Vec<i64> = base_ids.iter().copied().filter(|i| reorderable.contains(i)).collect();
        if !base.is_empty() && base != now_order {
            let who_last: Option<(String, String)> = c
                .query_row(
                    &format!("SELECT [更新者ID],[更新端末名] FROM [{TABLE}] WHERE [設備名]=? AND {ACTIVE} ORDER BY [更新日時] DESC"),
                    [equipment],
                    |r| Ok((text_of(r, 0)?, text_of(r, 1)?)),
                )
                .optional()?;
            let (uid, pc) = who_last.unwrap_or_default();
            return Err(Fail::Stale { order: now_order, uid, pc });
        }
    }
    for (idx, pid) in given.iter().enumerate() {
        let order = fixed_max + idx as i64 + 1;
        c.execute(
            &format!("UPDATE [{TABLE}] SET [表示順]=?,[更新者ID]=?,[更新端末名]=?,[更新日時]=Now() WHERE [予定ID]=?"),
            params![order, who.uid, who.pc, pid],
        )?;
        if children_of.get(pid).is_some_and(|v| !v.is_empty()) {
            c.execute(
                &format!("UPDATE [{TABLE}] SET [表示順]=?,[更新者ID]=?,[更新端末名]=?,[更新日時]=Now() WHERE [親予定ID]=?"),
                params![order, who.uid, who.pc, pid],
            )?;
        }
    }
    Ok(given.len())
}

// ---- 行を足す -----------------------------------------------------------------------------------------

fn next_order(c: &Connection, equipment: &str) -> Result<i64, Fail> {
    let m: Option<i64> =
        c.query_row(&format!("SELECT Max([表示順]) FROM [{TABLE}] WHERE [設備名]=? AND {ACTIVE}"), [equipment], |r| r.get(0))?;
    Ok(m.unwrap_or(0) + 1)
}

/// 「この行の前へ」入れる表示順（無ければ `None`＝末尾）。狙った行が始まった・済んだなら、その次の未着手の予定の前。
fn insert_order_before(c: &Connection, equipment: &str, reference: i64) -> Result<Option<i64>, Fail> {
    let row: Option<(i64, String)> = c
        .query_row(
            &format!("SELECT [表示順],[状態] FROM [{TABLE}] WHERE [予定ID]=? AND [設備名]=? AND {ACTIVE}"),
            params![reference, equipment],
            |r| Ok((r.get::<_, Option<i64>>(0)?.unwrap_or(0), text_of(r, 1)?)),
        )
        .optional()?;
    let Some((order, state)) = row else { return Ok(None) };
    if state.is_empty() || state == REORDERABLE {
        return Ok(Some(order));
    }
    let n: Option<i64> = c.query_row(
        &format!("SELECT Min([表示順]) FROM [{TABLE}] WHERE [設備名]=? AND {ACTIVE} AND {MOVABLE} AND [表示順]>?"),
        params![equipment, REORDERABLE, order],
        |r| r.get(0),
    )?;
    Ok(n)
}

/// 子ロットの行を1件足す（見積は0・表示順は親と同じ）。
#[allow(clippy::too_many_arguments)]
pub fn add_child(
    c: &Connection,
    parent_id: i64,
    equipment: &str,
    who: &Who,
    lot: &str,
    insp: &str,
    casting: &str,
    detail: &Value,
    order: Option<i64>,
) -> Result<i64, Fail> {
    ensure_table(c)?;
    let (order, equipment) = match order {
        Some(o) => (o, equipment.to_string()),
        None => {
            let row: Option<(i64, String)> = c
                .query_row(&format!("SELECT [表示順],[設備名] FROM [{TABLE}] WHERE [予定ID]=?"), [parent_id], |r| {
                    Ok((r.get::<_, Option<i64>>(0)?.unwrap_or(0), text_of(r, 1)?))
                })
                .optional()?;
            let Some((o, e)) = row else { return value("親の予定が見つかりません。") };
            (o, if equipment.is_empty() { e } else { equipment.to_string() })
        }
    };
    let empty_obj = json!({});
    let detail = if detail.is_null() { &empty_obj } else { detail };
    c.execute(
        &format!("INSERT INTO [{TABLE}] ([設備名],[表示順],[種別],[ロット番号],[検査番号],[鋳造番号],[予定名称],[明細JSON],[見積分],[状態],[有効],[親予定ID],[登録者ID],[更新者ID],[登録端末名],[更新端末名],[登録日時],[更新日時]) VALUES (?,?,?,?,?,?,?,?,0,?,-1,?,?,?,?,?,Now(),Now())"),
        params![equipment, order, "作業", lot, insp, casting, lot, json_text(detail), REORDERABLE, parent_id, who.uid, who.uid, who.pc, who.pc],
    )?;
    Ok(c.last_insert_rowid())
}

/// 呼び手が決めた値で1行足す（子ロットも同じ取引で）。`position` は `end`・`start`・`before:<予定ID>`。
pub fn insert(c: &Connection, who: &Who, spec: &Value) -> Result<i64, Fail> {
    ensure_table(c)?;
    let s = |k: &str| spec.get(k).map(str_of).unwrap_or_default();
    let equipment = s("equipment").trim().to_string();
    if equipment.is_empty() {
        return value("設備名を指定してください。");
    }
    let kind = s("kind");
    if !["作業", "設備停止", "コメント", "枠"].contains(&kind.as_str()) {
        return value("種別は作業・設備停止・コメント・枠のいずれかを指定してください。");
    }
    let position = s("position");
    let order = if position == "start" {
        let fixed_max: Option<i64> = c.query_row(
            &format!("SELECT Max([表示順]) FROM [{TABLE}] WHERE [設備名]=? AND {ACTIVE} AND ([状態] IS NOT NULL AND [状態]<>?)"),
            params![equipment, REORDERABLE],
            |r| r.get(0),
        )?;
        let order = fixed_max.unwrap_or(0) + 1;
        c.execute(
            &format!("UPDATE [{TABLE}] SET [表示順]=[表示順]+1 WHERE [設備名]=? AND {ACTIVE} AND [表示順]>=?"),
            params![equipment, order],
        )?;
        order
    } else if let Some(rest) = position.strip_prefix("before:") {
        let reference = rest.trim();
        let found = if reference.is_empty() {
            None
        } else {
            reference.parse::<i64>().ok().map(|r| insert_order_before(c, &equipment, r)).transpose()?.flatten()
        };
        match found {
            Some(o) => {
                c.execute(
                    &format!("UPDATE [{TABLE}] SET [表示順]=[表示順]+1 WHERE [設備名]=? AND {ACTIVE} AND [表示順]>=?"),
                    params![equipment, o],
                )?;
                o
            }
            None => next_order(c, &equipment)?,
        }
    } else {
        next_order(c, &equipment)?
    };
    let has_op = columns(c)?.iter().any(|h| h == "操作ID");
    let op_id = s("opId").trim().to_string();
    let est = spec.get("estimateMinutes").map(sql_of).transpose()?.unwrap_or(Sql::Null);
    let fixed = spec.get("fixedStart").map(sql_of).transpose()?.unwrap_or(Sql::Null);
    let mut params: Vec<Sql> = vec![
        Sql::Text(equipment.clone()),
        Sql::Integer(order),
        Sql::Text(kind),
        Sql::Text(s("lotNo")),
        Sql::Text(s("inspectionNo")),
        Sql::Text(s("castingNo")),
        Sql::Text(s("title")),
        Sql::Text(s("detailJson")),
        fixed,
        est,
        Sql::Text(REORDERABLE.into()),
        Sql::Text(s("remark")),
        Sql::Text(who.uid.clone()),
        Sql::Text(who.uid.clone()),
        Sql::Text(who.pc.clone()),
        Sql::Text(who.pc.clone()),
    ];
    if has_op {
        params.push(Sql::Text(op_id));
    }
    c.execute(
        &format!(
            "INSERT INTO [{TABLE}] ([設備名],[表示順],[種別],[ロット番号],[検査番号],[鋳造番号],[予定名称],[明細JSON],[固定開始日時],[見積分],[状態],[備考],[有効],[登録者ID],[更新者ID],[登録端末名],[更新端末名]{},[登録日時],[更新日時]) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,-1,?,?,?,?{},Now(),Now())",
            if has_op { ",[操作ID]" } else { "" },
            if has_op { ",?" } else { "" }
        ),
        params_from_iter(params),
    )?;
    let id = c.last_insert_rowid();
    for child in spec.get("children").and_then(Value::as_array).into_iter().flatten() {
        let cs = |k: &str| child.get(k).map(str_of).unwrap_or_default();
        add_child(
            c,
            id,
            &equipment,
            who,
            &cs("lotNo"),
            &cs("inspectionNo"),
            &cs("castingNo"),
            child.get("detail").unwrap_or(&Value::Null),
            Some(order),
        )?;
    }
    Ok(id)
}

// ---- 口 ---------------------------------------------------------------------------------------------

fn run(c: &Connection, who: &Who, op: &Value) -> Result<Value, Fail> {
    let id = op.get("id").and_then(id_of).unwrap_or(0);
    let null = Value::Null;
    let n = |r: Result<usize, Fail>| r.map(|n| json!({"n": n}));
    match op.get("op").and_then(Value::as_str).unwrap_or("") {
        "ensure" => ensure_table(c).map(|created| json!({"created": created})),
        "manual_times" => {
            n(set_manual_times(c, id, who, op.get("payload").unwrap_or(&null), op.get("keep").and_then(Value::as_bool).unwrap_or(false)))
        }
        "start_flag" => n(set_start_flag(c, id, who, op.get("payload").unwrap_or(&null))),
        "stop_skips" => n(set_stop_skips(c, id, who, op.get("skips").unwrap_or(&null))),
        "frame" => n(set_frame(c, id, who, &op.get("label").map(str_of).unwrap_or_default(), op.get("frame").unwrap_or(&null))),
        "merge_detail" => merge_detail(c, id, who, op.get("changes").unwrap_or(&null)).map(|(n, warn)| json!({"n": n, "warn": warn})),
        "detail_text" => n(set_detail_text(
            c,
            id,
            who,
            &op.get("kind").map(str_of).unwrap_or_default(),
            &op.get("kindError").map(str_of).unwrap_or_default(),
            &op.get("payload").map(str_of).unwrap_or_default(),
        )),
        "update" => n(update(c, id, who, op.get("fields").and_then(Value::as_object).unwrap_or(&Map::new()))),
        "delete" => n(delete(c, id, who)),
        "reorder" => {
            let given = ids_of(op.get("orderedIds")).unwrap_or_default();
            let reorderable = ids_of(op.get("reorderableIds"));
            let base = ids_of(op.get("baseIds"));
            n(reorder(c, &op.get("equipment").map(str_of).unwrap_or_default(), &given, who, reorderable.as_deref(), base.as_deref()))
        }
        "insert" => insert(c, who, op).map(|id| json!({"id": id})),
        "add_child" => {
            let t = |k: &str| op.get(k).map(str_of).unwrap_or_default();
            add_child(
                c,
                id,
                &t("equipment"),
                who,
                &t("lotNo"),
                &t("inspectionNo"),
                &t("castingNo"),
                op.get("detail").unwrap_or(&null),
                op.get("order").and_then(Value::as_i64),
            )
            .map(|id| json!({"id": id}))
        }
        other => Err(Fail::Db(format!("知らない操作です: {other}"))),
    }
}

fn fail_json(e: &Fail) -> Value {
    match e {
        Fail::Value(t) => json!({"ok": false, "kind": "value", "text": t}),
        Fail::Stale { order, uid, pc } => json!({"ok": false, "kind": "stale", "order": order, "uid": uid, "pc": pc}),
        Fail::Db(t) => json!({"ok": false, "kind": "error", "text": t}),
    }
}

/// 1つの取引で開いて書く（失敗なら全部やめる）。
pub fn write_file(cache: &Path, who: &Who, op: &Value) -> Result<Value, Fail> {
    let mut c = Connection::open(cache)?;
    sqlfn::register(&c)?;
    let tx = c.transaction()?;
    let out = run(&tx, who, op)?;
    tx.commit()?;
    Ok(out)
}

/// `POST /__core/schedule/plan/write`（`{cache, uid, pc, op:{op:…}}`）→ `{ok, …}` か `{ok:false, kind, …}`。
pub fn write_post(ask: &Ask) -> Reply {
    let b: Value = serde_json::from_slice(ask.body).unwrap_or(Value::Null);
    let cache = b.get("cache").and_then(Value::as_str).unwrap_or("");
    if cache.is_empty() {
        return error_reply(400, "bad_request", "cache が要ります。");
    }
    let who = Who { uid: b.get("uid").map(str_of).unwrap_or_default(), pc: b.get("pc").map(str_of).unwrap_or_default() };
    match write_file(Path::new(cache), &who, b.get("op").unwrap_or(&Value::Null)) {
        Ok(mut out) => {
            if let Some(o) = out.as_object_mut() {
                o.insert("ok".into(), json!(true));
            }
            Reply::json(200, &out)
        }
        Err(e) => Reply::json(200, &fail_json(&e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who() -> Who {
        Who { uid: "u".into(), pc: "PC".into() }
    }
    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        sqlfn::register(&c).unwrap();
        assert!(ensure_table(&c).unwrap());
        c
    }
    fn add(c: &Connection, eq: &str, kind: &str, position: &str) -> i64 {
        insert(c, &who(), &json!({"equipment": eq, "kind": kind, "position": position, "title": kind, "lotNo": "L"})).unwrap()
    }
    fn get(c: &Connection, id: i64, col: &str) -> String {
        c.query_row(&format!("SELECT [{col}] FROM [{TABLE}] WHERE [予定ID]=?"), [id], |r| text_of(r, 0)).unwrap()
    }
    fn set(c: &Connection, id: i64, col: &str, v: &str) {
        c.execute(&format!("UPDATE [{TABLE}] SET [{col}]=? WHERE [予定ID]=?"), params![v, id]).unwrap();
    }
    fn err<T: std::fmt::Debug>(r: Result<T, Fail>) -> String {
        match r {
            Err(Fail::Value(t)) => t,
            other => panic!("利用者へ言える断りのはず: {other:?}"),
        }
    }

    #[test]
    fn ensure_creates_once_and_adds_missing_columns() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE [作業予定]([予定ID] INTEGER PRIMARY KEY, [設備名] TEXT)").unwrap();
        assert!(!ensure_table(&c).unwrap(), "在る表は作らない");
        let have = columns(&c).unwrap();
        for (name, _) in ADDED {
            assert!(have.iter().any(|h| h == name), "{name}を足す");
        }
        assert!(!ensure_table(&c).unwrap(), "2回目は何もしない");
    }

    #[test]
    fn insert_orders_end_start_and_before() {
        let c = db();
        let a = add(&c, "E", "作業", "end");
        let b = add(&c, "E", "作業", "end");
        assert_eq!((get(&c, a, "表示順"), get(&c, b, "表示順")), ("1".into(), "2".into()));
        let s = add(&c, "E", "作業", "start");
        assert_eq!(get(&c, s, "表示順"), "1");
        assert_eq!(get(&c, a, "表示順"), "2", "先頭へ入れると後ろがずれる");
        let m = add(&c, "E", "作業", &format!("before:{b}"));
        assert_eq!((get(&c, m, "表示順"), get(&c, b, "表示順")), ("3".into(), "4".into()));
        let bad = add(&c, "E", "作業", "before:9999");
        assert_eq!(get(&c, bad, "表示順"), "5", "狙いが無ければ末尾");
        assert_eq!(get(&c, a, "状態"), "予定");
        assert_eq!(get(&c, a, "有効"), "-1");
    }

    #[test]
    fn before_a_started_row_goes_before_the_next_unstarted_one() {
        let c = db();
        let a = add(&c, "E", "作業", "end");
        let b = add(&c, "E", "作業", "end");
        set(&c, a, "状態", "作業中");
        let n = add(&c, "E", "作業", &format!("before:{a}"));
        assert_eq!(get(&c, n, "表示順"), "2", "始まった行の前ではなく次の未着手の前");
        assert_eq!(get(&c, b, "表示順"), "3");
    }

    #[test]
    fn insert_refuses_empty_equipment_and_unknown_kind() {
        let c = db();
        assert_eq!(err(insert(&c, &who(), &json!({"equipment": " ", "kind": "作業"}))), "設備名を指定してください。");
        assert!(err(insert(&c, &who(), &json!({"equipment": "E", "kind": "x"}))).starts_with("種別は"));
    }

    #[test]
    fn insert_keeps_children_with_the_parents_order_and_zero_estimate() {
        let c = db();
        add(&c, "E", "作業", "end");
        let spec = json!({"equipment":"E","kind":"作業","lotNo":"P","children":[{"lotNo":"C1","detail":{"a":1}},{"lotNo":"C2"}]});
        let p = insert(&c, &who(), &spec).unwrap();
        let kids: i64 = c
            .query_row(&format!("SELECT Count(*) FROM [{TABLE}] WHERE [親予定ID]=? AND [表示順]=2 AND [見積分]=0"), [p], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(kids, 2);
        assert_eq!(get(&c, p + 1, "明細JSON"), "{\"a\":1}");
    }

    #[test]
    fn same_op_id_column_is_written_only_when_present() {
        let c = db();
        let id = insert(&c, &who(), &json!({"equipment":"E","kind":"作業","opId":" X1 "})).unwrap();
        assert_eq!(get(&c, id, "操作ID"), "X1");
    }

    #[test]
    fn update_checks_title_rules_by_kind() {
        let c = db();
        let w = add(&c, "E", "作業", "end");
        let k = add(&c, "E", "コメント", "end");
        let s = add(&c, "E", "設備停止", "end");
        let f = |v: Value| v.as_object().unwrap().clone();
        assert_eq!(err(update(&c, w, &who(), &f(json!({"title":"x"})))), "名称を書き換えられるのは申し送りと設備停止だけです。");
        assert_eq!(err(update(&c, s, &who(), &f(json!({"title":"  "})))), "設備停止の名称を入力してください。");
        assert_eq!(update(&c, k, &who(), &f(json!({"title":""}))).unwrap(), 1, "コメントは空を通す");
        let long = "あ".repeat(250);
        update(&c, s, &who(), &f(json!({"title": long, "remark":"r","estimateMinutes":5,"state":"完了"}))).unwrap();
        assert_eq!(get(&c, s, "予定名称").chars().count(), 200);
        assert_eq!((get(&c, s, "備考"), get(&c, s, "見積分"), get(&c, s, "状態")), ("r".into(), "5".into(), "完了".into()));
        assert_eq!(get(&c, s, "更新者ID"), "u");
        assert_eq!(update(&c, s, &who(), &f(json!({}))).unwrap(), 0);
        assert_eq!(err(update(&c, 999, &who(), &f(json!({"remark":"x"})))), NOT_FOUND);
    }

    #[test]
    fn manual_times_complete_the_row_and_keep_respects_existing() {
        let c = db();
        let w = add(&c, "E", "作業", "end");
        let k = add(&c, "E", "コメント", "end");
        assert_eq!(err(set_manual_times(&c, k, &who(), &json!({}), false)), "実際の時刻を入れられるのは作業と設備停止だけです。");
        assert_eq!(set_manual_times(&c, w, &who(), &json!({"s":1}), true).unwrap(), 1);
        assert_eq!((get(&c, w, "手入力実績JSON"), get(&c, w, "状態")), ("{\"s\":1}".into(), "完了".into()));
        assert_eq!(set_manual_times(&c, w, &who(), &json!({"s":2}), true).unwrap(), 0, "時刻がある行へ自動では書かない");
        assert_eq!(set_manual_times(&c, w, &who(), &json!({"s":2}), false).unwrap(), 1, "人の入力は上書きする");
        let t = add(&c, "E", "作業", "end");
        set(&c, t, "状態", "取消");
        assert_eq!(set_manual_times(&c, t, &who(), &json!({}), true).unwrap(), 0, "取消は書かない");
        assert_eq!(err(set_manual_times(&c, 999, &who(), &json!({}), true)), NOT_FOUND);
    }

    #[test]
    fn start_flag_only_for_parent_work_or_stop_and_only_once() {
        let c = db();
        let w = add(&c, "E", "作業", "end");
        let k = add(&c, "E", "コメント", "end");
        let child = add_child(&c, w, "E", &who(), "C", "", "", &Value::Null, None).unwrap();
        for bad in [k, child] {
            assert_eq!(err(set_start_flag(&c, bad, &who(), &json!({}))), "開始できるのは作業ロット（親の行）と設備停止だけです。");
        }
        assert_eq!(set_start_flag(&c, w, &who(), &json!({"at":1})).unwrap(), 1);
        assert_eq!(set_start_flag(&c, w, &who(), &json!({"at":2})).unwrap(), 0, "最初の開始が残る");
        assert_eq!(get(&c, w, "開始判定JSON"), "{\"at\":1}");
    }

    #[test]
    fn stop_skips_replace_whole_and_empty_clears() {
        let c = db();
        let w = add(&c, "E", "作業", "end");
        let s = add(&c, "E", "設備停止", "end");
        assert_eq!(err(set_stop_skips(&c, s, &who(), &json!([]))), "見送りを持てるのは作業ロット（親の行）だけです。");
        let child = add_child(&c, w, "E", &who(), "C", "", "", &Value::Null, None).unwrap();
        assert!(err(set_stop_skips(&c, child, &who(), &json!([1]))).starts_with("見送りを持てる"), "子ロットは持てない");
        set_stop_skips(&c, w, &who(), &json!([{"stopId":1,"prevId":2}])).unwrap();
        assert_eq!(
            get(&c, w, "停止見送りJSON"),
            "[{\"prevId\":2,\"stopId\":1}]".replace("\"prevId\":2,\"stopId\":1", "\"stopId\":1,\"prevId\":2")
        );
        set_stop_skips(&c, w, &who(), &json!([])).unwrap();
        let isnull: i64 =
            c.query_row(&format!("SELECT [停止見送りJSON] IS NULL FROM [{TABLE}] WHERE [予定ID]=?"), [w], |r| r.get(0)).unwrap();
        assert_eq!(isnull, 1);
    }

    #[test]
    fn frame_and_detail_text_check_kind() {
        let c = db();
        let f = add(&c, "E", "枠", "end");
        let w = add(&c, "E", "作業", "end");
        let frame = json!({"frameDate":"2026-01-01","frameShift":"A"});
        assert_eq!(err(set_frame(&c, w, &who(), "L", &frame)), "日付・直を書き換えられるのは枠の行だけです。");
        assert_eq!(err(set_frame(&c, f, &who(), "L", &json!({"frameDate":""}))), "枠には日付を指定してください。");
        set_frame(&c, f, &who(), "ラベル", &frame).unwrap();
        assert_eq!((get(&c, f, "予定名称"), get(&c, f, "明細JSON")), ("ラベル".into(), json_text(&frame)));
        assert_eq!(err(set_detail_text(&c, w, &who(), "設備停止", "停止だけ", "{}")), "停止だけ");
        let s = add(&c, "E", "設備停止", "end");
        set_detail_text(&c, s, &who(), "設備停止", "x", "{\"sub\":1}").unwrap();
        assert_eq!(get(&c, s, "明細JSON"), "{\"sub\":1}");
    }

    #[test]
    fn merge_detail_overlays_keys_only_on_work_rows_and_reports_broken_json() {
        let c = db();
        let w = add(&c, "E", "作業", "end");
        set(&c, w, "明細JSON", "{\"a\":\"1\",\"b\":\"2\"}");
        let (n, warn) = merge_detail(&c, w, &who(), &json!({"b":"x"," c ":5,"":"skip"})).unwrap();
        assert_eq!((n, warn), (1, None));
        assert_eq!(get(&c, w, "明細JSON"), "{\"a\":\"1\",\"b\":\"x\",\"c\":\"5\"}");
        set(&c, w, "明細JSON", "{oops");
        let (_, warn) = merge_detail(&c, w, &who(), &json!({"k":"v"})).unwrap();
        assert!(warn.is_some(), "壊れていたことは残す");
        assert_eq!(get(&c, w, "明細JSON"), "{\"k\":\"v\"}");
        assert_eq!(merge_detail(&c, w, &who(), &json!({})).unwrap(), (0, None));
        let k = add(&c, "E", "コメント", "end");
        assert_eq!(err(merge_detail(&c, k, &who(), &json!({"a":1}))), "元データの取り込みができるのは作業の行だけです。");
    }

    #[test]
    fn delete_deactivates_row_and_children() {
        let c = db();
        let p = insert(&c, &who(), &json!({"equipment":"E","kind":"作業","children":[{"lotNo":"C"}]})).unwrap();
        let other = add(&c, "E", "作業", "end");
        assert_eq!(delete(&c, p, &who()).unwrap(), 1);
        assert_eq!((get(&c, p, "有効"), get(&c, p + 1, "有効"), get(&c, other, "有効")), ("0".into(), "0".into(), "-1".into()));
        assert_eq!(delete(&c, 999, &who()).unwrap(), 0);
    }

    #[test]
    fn reorder_validates_the_set_moves_children_and_detects_stale() {
        let c = db();
        let a = add(&c, "E", "作業", "end");
        let b = add(&c, "E", "作業", "end");
        let d = add(&c, "E", "作業", "end");
        let kid = add_child(&c, b, "E", &who(), "K", "", "", &Value::Null, None).unwrap();
        set(&c, a, "状態", "作業中");
        assert_eq!(err(reorder(&c, " ", &[], &who(), None, None)), "設備名を指定してください。");
        assert!(err(reorder(&c, "E", &[b, b], &who(), None, None)).contains("重複"));
        assert!(err(reorder(&c, "E", &[b], &who(), None, None)).contains("一致しません"));
        assert!(matches!(reorder(&c, "E", &[d, b], &who(), None, Some(&[d, b])), Err(Fail::Stale { .. })), "掴む前の順と違えば断る");
        assert_eq!(reorder(&c, "E", &[d, b], &who(), None, Some(&[b, d])).unwrap(), 2, "同じ順を見ていたなら通る");
        assert_eq!(
            (get(&c, d, "表示順"), get(&c, b, "表示順"), get(&c, kid, "表示順"), get(&c, a, "表示順")),
            ("2".into(), "3".into(), "3".into(), "1".into())
        );
        match reorder(&c, "E", &[b, d], &who(), Some(&[b, d]), Some(&[b, d])) {
            Err(Fail::Stale { order, .. }) => assert_eq!(order, vec![d, b]),
            other => panic!("食い違い: {other:?}"),
        }
    }

    #[test]
    fn the_door_reports_ok_value_and_stale_and_rolls_back() {
        let dir = std::env::temp_dir().join(format!("wl-planwrite-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cache.sqlite3");
        let _ = std::fs::remove_file(&path);
        let w = who();
        assert_eq!(write_file(&path, &w, &json!({"op":"ensure"})).unwrap()["created"], json!(true));
        let id = write_file(&path, &w, &json!({"op":"insert","equipment":"E","kind":"作業"})).unwrap()["id"].as_i64().unwrap();
        assert!(id > 0);
        // 子ロットの途中で壊れたら親も残さない（1つの取引）
        let n =
            |p: &Path| -> i64 { Connection::open(p).unwrap().query_row("SELECT Count(*) FROM [作業予定]", [], |r| r.get(0)).unwrap() };
        let before = n(&path);
        let r = write_file(&path, &w, &json!({"op":"insert","equipment":"E","kind":"作業","estimateMinutes":[1]}));
        assert!(r.is_err());
        assert_eq!(n(&path), before);
        assert_eq!(fail_json(&Fail::Value("x".into()))["kind"], "value");
        assert_eq!(fail_json(&Fail::Stale { order: vec![1], uid: "u".into(), pc: "p".into() })["kind"], "stale");
        assert_eq!(fail_json(&Fail::Db("d".into()))["kind"], "error");
        let v = write_file(&path, &w, &json!({"op":"update","id":id.to_string(),"fields":{"remark":"r"}})).unwrap();
        assert_eq!(v["n"], 1, "数字の文字の ID も読む");
        assert!(matches!(write_file(&path, &w, &json!({"op":"nope"})), Err(Fail::Db(_))), "知らない操作は断る");
        let kid = write_file(&path, &w, &json!({"op":"add_child","id":id,"lotNo":"K"})).unwrap()["id"].as_i64().unwrap();
        let c = Connection::open(&path).unwrap();
        let parent: i64 = c.query_row("SELECT [親予定ID] FROM [作業予定] WHERE [予定ID]=?", [kid], |r| r.get(0)).unwrap();
        assert_eq!(parent, id);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
