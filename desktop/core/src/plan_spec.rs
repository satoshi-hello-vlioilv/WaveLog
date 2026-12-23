//! 予定へ入れる値を決める（`schedule_repo.plan_add`・`plan_set_frame`・`plan_set_stop_sub` のマスタを引く側・§9.792）。
//!
//! 画面から来るのは「この停止理由・この内訳・この日付」。ここがマスタを引いて**名称の写しと明細**を決め、
//! 確かめて書くのは [`crate::schedule_plan_write`]（書き手は1か所のまま）。書込サイクルの中で呼ぶ。

use crate::pyish::{py_str_or_empty, py_strip, truthy};
use crate::schedule_plan_write::{self as spw, Fail, Who};
use crate::schedule_repo::{is_active, rows_of, stop_equipment_matches};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Map, Value};

/// マスタを開く道（要るときだけ開く）。
pub type Master<'a> = &'a dyn Fn() -> Result<Connection, Fail>;

fn value<T>(t: impl Into<String>) -> Result<T, Fail> {
    Err(Fail::Value(t.into()))
}

/// 本文の1つの値を、前後の空白を落とした字で。
pub fn text(x: &Map<String, Value>, k: &str) -> String {
    x.get(k).map(|v| py_strip(&py_str_or_empty(v)).to_string()).unwrap_or_default()
}

fn blank(v: Option<&Value>) -> bool {
    v.is_none_or(|v| v.is_null() || v.as_str() == Some(""))
}

fn int(v: &Value) -> i64 {
    v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)).or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())).unwrap_or(0)
}

fn int_of(v: &Value) -> Result<i64, Fail> {
    crate::master_http::int_of(v).map_err(Fail::Value)
}

fn upto(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

// ---- 枠 ---------------------------------------------------------------------------------------------

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10 && b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() })
}

/// 枠の中身を保存する形へそろえる（知らない鍵は落とす・日付の形でなければ空）。
pub fn frame_of(detail: &Value) -> Value {
    let empty = Map::new();
    let d = detail.as_object().unwrap_or(&empty);
    let get = |a: &str, b: &str| Some(text(d, a)).filter(|t| !t.is_empty()).unwrap_or_else(|| text(d, b));
    let date = Some(get("frameDate", "date")).filter(|t| is_date(t)).unwrap_or_default();
    let shift = upto(&get("frameShift", "shift"), 60);
    let note = upto(&get("frameNote", "note"), 120);
    json!({"frameDate": date, "frameShift": shift, "frameNote": note, "frame": true, "date": date, "shift": shift})
}

/// `[予定名称]` へ入れる控えの字（明細を開かない一覧・帳票のため）。
pub fn frame_label(frame: &Value) -> String {
    let (d, s) = (py_str_or_empty(&frame["frameDate"]), py_str_or_empty(&frame["frameShift"]));
    match (d.is_empty(), s.is_empty()) {
        (true, _) => "枠".into(),
        (_, true) => d,
        _ => format!("{d} {s}"),
    }
}

// ---- 設備停止の内訳 -----------------------------------------------------------------------------------

struct Sub {
    id: i64,
    reason: i64,
    name: String,
    active: bool,
    parent: i64,
}

/// 内訳の1件。**消した内訳も返す**（消えた理由を言い分けるため）。
fn sub_of(c: &Connection, id: i64) -> Result<Option<Sub>, Fail> {
    if !crate::master::has_table(c, "設備停止サブカテゴリマスタ")? {
        return Ok(None); // 内訳を1件も作っていないマスタ
    }
    let sql =
        "SELECT [サブカテゴリID],[停止理由ID],[名称],[有効],[親サブカテゴリID] FROM [設備停止サブカテゴリマスタ] WHERE [サブカテゴリID]=?";
    Ok(rows_of(c, sql, &[&id], 5)?.into_iter().next().map(|r| Sub {
        id: int(&r[0]),
        reason: int(&r[1]),
        name: py_strip(&py_str_or_empty(&r[2])).to_string(),
        active: is_active(&r[3]),
        parent: int(&r[4]),
    }))
}

/// 画面が選んだ内訳。無ければ、番号と次の一手まで言って断る（画面の一覧が古いだけのことが多い）。
fn chosen(c: &Connection, id: &Value) -> Result<Sub, Fail> {
    let n = int_of(id)?;
    sub_of(c, n)?.ok_or_else(|| {
        Fail::Value(format!(
            "指定のサブカテゴリ（ID {n}）が設備停止マスタに見つかりません。マスタが変わった可能性があります。一覧を読み直したので、内訳を選び直してください。"
        ))
    })
}

/// 予定の `[明細JSON]` へ入れる内訳の写し。1段目は `stopSub` のまま（集計の軸）、2段目は `stopSub2`。
fn sub_detail(c: &Connection, sub: &Sub, reason: i64) -> Result<String, Fail> {
    if sub.reason != reason {
        return value("そのサブカテゴリは別の設備停止のものです。");
    }
    let up = if sub.parent == 0 { None } else { sub_of(c, sub.parent)? };
    let v = match up {
        Some(up) => json!({"stopSubId": sub.id, "stopSub": up.name, "stopSub2": sub.name, "stopSubTopId": up.id}),
        None => json!({"stopSubId": sub.id, "stopSub": sub.name}),
    };
    Ok(v.to_string())
}

/// 予定の行の（設備・名称）から停止理由を引く（行は名称の写しだけを持つ）。
fn reason_of(c: &Connection, equipment: &Value, name: &str) -> Result<Option<i64>, Fail> {
    Ok(rows_of(c, "SELECT [停止理由ID],[設備名],[名称],[有効] FROM [設備停止マスタ]", &[], 4)?
        .into_iter()
        .find(|r| is_active(&r[3]) && py_strip(&py_str_or_empty(&r[2])) == name && stop_equipment_matches(&r[1], equipment))
        .map(|r| int(&r[0])))
}

/// 入れた設備停止の内訳を直す（`sub` が空なら内訳なしへ戻す）。名称は動かさない。
pub fn set_stop_sub(c: &Connection, master: Master, who: &Who, id: i64, sub: &Value) -> Result<usize, Fail> {
    spw::ensure_table(c)?;
    let mut payload = String::new();
    if !blank(Some(sub)) {
        let row = rows_of(c, "SELECT [種別],[設備名],[予定名称] FROM [作業予定] WHERE [予定ID]=?", &[&id], 3)?.into_iter().next();
        // 行が無い・設備停止でないときは、書く側が理由を言う
        if let Some(r) = row.filter(|r| r[0] == "設備停止") {
            let m = master()?;
            let sub = chosen(&m, sub)?;
            let Some(reason) = reason_of(&m, &r[1], py_strip(&py_str_or_empty(&r[2])))? else {
                return value("この行の設備停止が設備停止マスタに見つかりません。");
            };
            payload = sub_detail(&m, &sub, reason)?;
        }
    }
    spw::set_detail_text(c, id, who, "設備停止", "サブカテゴリを持てるのは設備停止の行だけです。", &payload)
}

/// 枠の行き先を入れ替える。
pub fn set_frame(c: &Connection, who: &Who, id: i64, detail: &Value) -> Result<usize, Fail> {
    let f = frame_of(detail);
    spw::set_frame(c, id, who, &frame_label(&f), &f)
}

// ---- 予定へ足す ---------------------------------------------------------------------------------------

/// その操作で既に入れた予定。**有効・無効は見ない**（消した予定も適用済み。再送で作り直すと、外した行が戻る）。
fn done_by(c: &Connection, op_id: &str) -> Result<Option<i64>, Fail> {
    if op_id.is_empty() {
        return Ok(None);
    }
    Ok(c.query_row("SELECT [予定ID] FROM [作業予定] WHERE [操作ID]=?", [op_id], |r| r.get(0)).optional()?)
}

/// 予定へ1件足す。同じ操作（`opId`）は2回適用しない。
pub fn add(c: &Connection, master: Master, who: &Who, x: &Map<String, Value>) -> Result<i64, Fail> {
    spw::ensure_table(c)?;
    let op_id = text(x, "opId");
    if let Some(id) = done_by(c, &op_id)? {
        return Ok(id);
    }
    let (equipment, kind) = (text(x, "equipment"), text(x, "kind"));
    let mut spec = json!({
        "equipment": equipment, "kind": kind, "position": Some(text(x, "position")).filter(|p| !p.is_empty()).unwrap_or_else(|| "end".into()),
        "lotNo": "", "inspectionNo": "", "castingNo": "", "title": text(x, "title"), "detailJson": "",
        "fixedStart": x.get("fixedStart"), "estimateMinutes": x.get("estimateMinutes"), "remark": text(x, "remark"), "opId": op_id,
        "children": x.get("children"),
    });
    // 設備が空・種別が違うときは、マスタを引かずに渡す（書く側が理由を言う）
    match kind.as_str() {
        _ if equipment.is_empty() => {}
        "作業" => {
            for k in ["lotNo", "inspectionNo", "castingNo"] {
                spec[k] = json!(text(x, k));
            }
            spec["detailJson"] = json!(x.get("detail").filter(|d| truthy(d)).unwrap_or(&json!({})).to_string());
        }
        "設備停止" => {
            let Some(reason) = x.get("stopReasonId").filter(|v| truthy(v)) else {
                return value("設備停止の予定には停止理由(stopReasonId)を指定してください。");
            };
            let reason = int_of(reason)?;
            let m = master()?;
            let row = rows_of(&m, "SELECT [設備名],[名称] FROM [設備停止マスタ] WHERE [停止理由ID]=?", &[&reason], 2)?.into_iter().next();
            let Some(row) = row else { return value("指定の設備停止理由が見つかりません。") };
            if !stop_equipment_matches(&row[0], &json!(equipment)) {
                return value("指定の停止理由は別の設備に登録されています。");
            }
            spec["title"] = json!(py_strip(&py_str_or_empty(&row[1])));
            // 見積は明示の上書きだけを持つ（標準の分は展開のたびにマスタから引く）
            if let Some(sub) = x.get("stopSubId").filter(|v| !blank(Some(v))) {
                let sub = chosen(&m, sub)?;
                let text = sub_detail(&m, &sub, reason)?;
                if !sub.active {
                    return value("そのサブカテゴリは削除されています。");
                }
                spec["detailJson"] = json!(text);
            }
        }
        "枠" => {
            let f = frame_of(x.get("detail").unwrap_or(&Value::Null));
            if f["frameDate"] == "" {
                return value("枠には日付を指定してください。");
            }
            let title = Some(text(x, "title")).filter(|t| !t.is_empty()).unwrap_or_else(|| frame_label(&f));
            spec["title"] = json!(upto(&title, 200));
            spec["detailJson"] = json!(f.to_string());
            (spec["estimateMinutes"], spec["fixedStart"]) = (json!(0), Value::Null);
            // 枠は時間を使わない
        }
        "コメント" => {
            spec["title"] = json!(upto(&text(x, "title"), 200));
            spec["estimateMinutes"] = json!(0);
        }
        _ => {}
    }
    spw::insert(c, who, &spec)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who() -> Who {
        Who { uid: "u".into(), pc: "PC".into() }
    }

    fn plan() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::sqlfn::register(&c).unwrap();
        spw::ensure_table(&c).unwrap();
        c
    }

    fn master() -> Result<Connection, Fail> {
        let c = Connection::open_in_memory()?;
        c.execute_batch(
            "CREATE TABLE [設備停止マスタ]([停止理由ID] INTEGER,[設備名] TEXT,[名称] TEXT,[有効] INTEGER);
             INSERT INTO [設備停止マスタ] VALUES (1,'E1','刃組待ち ',-1),(2,'E2','清掃',-1),(3,'*','点検',NULL);
             CREATE TABLE [設備停止サブカテゴリマスタ]([サブカテゴリID] INTEGER,[停止理由ID] INTEGER,[名称] TEXT,[有効] INTEGER,[親サブカテゴリID] INTEGER);
             INSERT INTO [設備停止サブカテゴリマスタ] VALUES (10,1,'ゴムリング',-1,0),(11,1,'交換',-1,10),(12,1,'古い',0,0),(20,2,'床',-1,0);",
        )?;
        Ok(c)
    }

    fn put(c: &Connection, v: Value) -> Result<i64, Fail> {
        add(c, &master, &who(), v.as_object().unwrap())
    }

    fn cell(c: &Connection, id: i64, col: &str) -> Value {
        rows_of(c, &format!("SELECT [{col}] FROM [作業予定] WHERE [予定ID]=?"), &[&id], 1).unwrap()[0][0].clone()
    }

    fn detail(c: &Connection, id: i64) -> Value {
        serde_json::from_str(cell(c, id, "明細JSON").as_str().unwrap()).unwrap_or(Value::Null)
    }

    fn why(r: Result<i64, Fail>) -> String {
        match r {
            Err(Fail::Value(t)) => t,
            o => panic!("断るはず: {o:?}"),
        }
    }

    #[test]
    fn 設備停止は名称を写し_内訳は2段まで持つ() {
        let c = plan();
        let stop = |sub: Value| json!({"equipment": "E1", "kind": "設備停止", "stopReasonId": "1", "stopSubId": sub, "lotNo": "X", "estimateMinutes": 5});
        let a = put(&c, stop(json!(""))).unwrap();
        assert_eq!(
            (cell(&c, a, "予定名称"), cell(&c, a, "明細JSON"), cell(&c, a, "ロット番号")),
            (json!("刃組待ち"), json!(""), json!(""))
        );
        assert_eq!(detail(&c, put(&c, stop(json!("10"))).unwrap()), json!({"stopSubId": 10, "stopSub": "ゴムリング"}));
        let two = json!({"stopSubId": 11, "stopSub": "ゴムリング", "stopSub2": "交換", "stopSubTopId": 10});
        assert_eq!(detail(&c, put(&c, stop(json!(11))).unwrap()), two);
        assert!(why(put(&c, stop(json!(99)))).contains("ID 99"));
        assert!(why(put(&c, stop(json!(20)))).contains("別の設備停止"));
        assert!(why(put(&c, stop(json!(12)))).contains("削除"));
        let bad = |r: Value| why(put(&c, json!({"equipment": "E1", "kind": "設備停止", "stopReasonId": r})));
        assert!(bad(json!(2)).contains("別の設備"));
        assert!(bad(json!(9)).contains("見つかりません"));
        assert!(bad(json!(null)).contains("stopReasonId"));
        assert!(put(&c, json!({"equipment": "E1", "kind": "設備停止", "stopReasonId": 3})).is_ok(), "全設備の停止はどの設備にも入る");
    }

    #[test]
    fn 後から内訳を直せるのは設備停止だけで_空なら外れる() {
        let c = plan();
        let a = put(&c, json!({"equipment": "E1", "kind": "設備停止", "stopReasonId": 1})).unwrap();
        assert_eq!(set_stop_sub(&c, &master, &who(), a, &json!(12)).unwrap(), 1, "直すときは消した内訳も選べる（前と同じ）");
        assert_eq!(set_stop_sub(&c, &master, &who(), a, &json!("")).unwrap(), 1);
        assert_eq!(cell(&c, a, "明細JSON"), json!(""));
        let w = put(&c, json!({"equipment": "E1", "kind": "作業"})).unwrap();
        assert!(why(set_stop_sub(&c, &master, &who(), w, &json!(10)).map(|n| n as i64)).contains("設備停止の行だけ"));
        c.execute("UPDATE [作業予定] SET [予定名称]='消えた停止' WHERE [予定ID]=?", [a]).unwrap();
        assert!(why(set_stop_sub(&c, &master, &who(), a, &json!(10)).map(|n| n as i64)).contains("この行の設備停止が"));
        assert!(why(set_stop_sub(&c, &master, &who(), a, &json!(99)).map(|n| n as i64)).contains("ID 99"));
    }

    #[test]
    fn 枠は日付だけを持ち時間を使わない() {
        let c = plan();
        let v = json!({"equipment": "E1", "kind": "枠", "detail": {"date": "2026-12-24", "shift": "1直", "x": 1}, "estimateMinutes": 30, "fixedStart": "2026-12-24T08:00"});
        let a = put(&c, v).unwrap();
        assert_eq!((cell(&c, a, "予定名称"), cell(&c, a, "固定開始日時")), (json!("2026-12-24 1直"), Value::Null));
        assert_eq!(cell(&c, a, "見積分").as_f64(), Some(0.0));
        assert!(detail(&c, a).get("x").is_none(), "知らない鍵は落とす");
        assert!(why(put(&c, json!({"equipment": "E1", "kind": "枠", "detail": {"date": "12/24"}}))).contains("日付"));
        set_frame(&c, &who(), a, &json!({"frameDate": "2026-12-25"})).unwrap();
        assert_eq!(cell(&c, a, "予定名称"), json!("2026-12-25"));
        assert_eq!(frame_label(&frame_of(&Value::Null)), "枠");
    }

    #[test]
    fn 同じ操作は2回入れず_消したあとも作り直さない() {
        let c = plan();
        let v = json!({"equipment": "E1", "kind": "作業", "lotNo": " L1 ", "opId": "op-1", "detail": {"a": 1}});
        let a = put(&c, v.clone()).unwrap();
        assert_eq!((cell(&c, a, "ロット番号"), detail(&c, a)), (json!("L1"), json!({"a": 1})));
        assert_eq!(put(&c, v.clone()).unwrap(), a);
        spw::delete(&c, a, &who()).unwrap();
        assert_eq!(put(&c, v).unwrap(), a);
        assert!(why(put(&c, json!({"equipment": "", "kind": "作業"}))).contains("設備名"));
        assert!(why(put(&c, json!({"equipment": "E1", "kind": "何か"}))).contains("種別"));
    }
}
