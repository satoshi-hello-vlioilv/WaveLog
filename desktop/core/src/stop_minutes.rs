//! 設備停止時間マスタ（設備停止の時間の選択肢＝分）を書く側（P4 の4つ目の群・§9.749）。
//!
//! **この表を書くのはここの1か所**（読む口は `stop_read.rs`・§9.781）。Python の `schedule_repo.stop_minutes_upsert`・
//! `stop_minutes_delete`・`ensure_stop_minutes_table` と `routes/masters/stop_detail.py` の書く3つの POST の写し。
//!
//! 約束（Python と同じ）:
//!   * 分は **0より大きい数**だけ（0分・負・数でないものは断る）。0.1分まで持つ（四捨五入）
//!   * **0.05分未満の差は同じ時間**（同じ分を入れても増えない・別の行を同じ分へ直すのは断る）
//!   * 消すのは**論理削除**（`[有効]=0`）。同じ分をまた入れると元の行が戻る
//!   * 表は**ここだけが作る**。**作るときだけ**種（`SEEDS`）を入れる（全部消しても二度とは戻らない）。
//!     Python の読み手は表が無ければ種の値を読み取り専用で返す（作らない）

use crate::master_http::{blank, body_of, int_of, reply, tx, user_id, write};
use crate::table_def::Fail;
use crate::{Ask, Reply};
use rusqlite::{params, Connection};
use serde_json::{json, Value};

pub(crate) const TABLE: &str = "設備停止時間マスタ";
/// 初回作成時に入れる分。**Python の`STOP_MINUTES_SEEDS`と同じ値**（`tests/test_stopmin.py`が見張る）。
pub(crate) const SEEDS: [i64; 10] = [10, 15, 20, 30, 45, 60, 90, 120, 180, 240];
const FAIL: &str = "";

/// 表を作る（無ければ・種つき）。列・索引は Python の `ensure_stop_minutes_table` と同じ。
pub fn ensure(c: &Connection) -> Result<(), Fail> {
    if crate::master::has_table(c, TABLE)? {
        return Ok(());
    }
    c.execute(
        "CREATE TABLE [設備停止時間マスタ] ([時間ID] INTEGER PRIMARY KEY AUTOINCREMENT, [分] REAL, [表示順] INTEGER, \
         [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)",
        [],
    )?;
    c.execute("CREATE UNIQUE INDEX [UX_設備停止時間マスタ_分] ON [設備停止時間マスタ] ([分])", [])?;
    for (i, m) in SEEDS.iter().enumerate() {
        c.execute(
            "INSERT INTO [設備停止時間マスタ] ([分],[表示順],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) \
             VALUES (?,?,-1,?,?,Now(),Now())",
            params![*m as f64, (i as i64 + 1) * 10, "migrate:seed", "migrate:seed"],
        )?;
    }
    Ok(())
}

/// 保存する分。0以下・数でないものは断る。0.1分まで持つ。
pub fn normalize(v: &Value) -> Result<f64, Fail> {
    let m = match v {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::String(s) => crate::pyish::py_float(s),
        _ => None,
    };
    let Some(m) = m else {
        return Err(Fail::Value("時間は数値で入力してください。".into()));
    };
    if m.is_nan() || m <= 0.0 {
        return Err(Fail::Value("時間は0より大きい値を入力してください。".into()));
    }
    // Python の `round(m, 1)`（2進の値を正しく丸める）に合わせ、`{:.1}`（同じく正しい丸め）を通す
    Ok(format!("{m:.1}").parse::<f64>().unwrap_or(m))
}

/// 登録・更新。戻り値は（行ID・新しく作ったか）。
pub fn upsert(c: &Connection, minutes: &Value, uid: &str, id: Option<i64>) -> Result<(i64, bool), Fail> {
    ensure(c)?;
    let m = normalize(minutes)?;
    let mut st = c.prepare("SELECT [時間ID],[分] FROM [設備停止時間マスタ]")?;
    let rows: Vec<(i64, f64)> =
        st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<f64>>(1)?.unwrap_or(0.0))))?.collect::<Result<_, _>>()?;
    drop(st);
    if let Some(t) = id {
        if !rows.iter().any(|r| r.0 == t) {
            return Err(Fail::Value("指定の時間が見つかりません。".into()));
        }
    }
    let same = rows.iter().find(|r| (r.1 - m).abs() < 0.05).map(|r| r.0);
    let target = id.or(same);
    if let (Some(t), Some(s)) = (target, same) {
        if s != t {
            return Err(Fail::Value("その時間は既に登録されています。".into()));
        }
    }
    if let Some(t) = target {
        c.execute("UPDATE [設備停止時間マスタ] SET [分]=?,[有効]=-1,[更新者ID]=?,[更新日時]=Now() WHERE [時間ID]=?", params![m, uid, t])?;
        return Ok((t, false));
    }
    let order: i64 = c.query_row("SELECT Max([表示順]) FROM [設備停止時間マスタ]", [], |r| r.get::<_, Option<i64>>(0))?.unwrap_or(0) + 10;
    c.execute(
        "INSERT INTO [設備停止時間マスタ] ([分],[表示順],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,-1,?,?,Now(),Now())",
        params![m, order, uid, uid],
    )?;
    Ok((c.last_insert_rowid(), true))
}

/// 論理削除。消せたか（無い ID なら偽）。
pub fn delete(c: &Connection, id: i64, uid: &str) -> Result<bool, Fail> {
    ensure(c)?;
    Ok(c.execute("UPDATE [設備停止時間マスタ] SET [有効]=0,[更新者ID]=?,[更新日時]=Now() WHERE [時間ID]=?", params![uid, id])? > 0)
}

fn save(ask: &Ask, endpoint: &str, need_id: bool) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if need_id && blank(x.get("id")) {
        return Reply::json(400, &json!({"error": "更新対象IDがありません。"}));
    }
    let uid = user_id(&x);
    let minutes = x.get("minutes").cloned().unwrap_or(Value::Null);
    let id_v = x.get("id").filter(|v| !blank(Some(v))).cloned();
    let r = write(endpoint, &uid, |c| {
        let id = match &id_v {
            Some(v) => Some(int_of(v).map_err(Fail::Value)?),
            None => None,
        };
        tx(c, || upsert(c, &minutes, &uid, id)).map(|(id, created)| json!({"ok": true, "id": id, "created": created}))
    });
    reply(r, FAIL)
}

/// `POST /api/schedule/stop-minutes-master`（登録）。
pub fn register_post(ask: &Ask) -> Reply {
    save(ask, "masters.stop_minutes_register", false)
}

/// `POST /api/schedule/stop-minutes-master/update`（更新対象の ID が要る）。
pub fn update_post(ask: &Ask) -> Reply {
    save(ask, "masters.stop_minutes_update", true)
}

/// `POST /api/schedule/stop-minutes-master/delete`。
pub fn delete_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let Some(idv) = x.get("id").filter(|v| !v.is_null()).cloned() else {
        return Reply::json(400, &json!({"error": "削除対象IDがありません。"}));
    };
    let uid = user_id(&x);
    let r = write("masters.stop_minutes_delete_route", &uid, |c| {
        // 数として読めない ID は「無い」（Python は SQLite に渡すだけで、当たらない）
        let gone = match int_of(&idv) {
            Ok(id) => tx(c, || delete(c, id, &uid))?,
            Err(_) => false,
        };
        if !gone {
            return Err(Fail::Value("指定の時間が見つかりません。".into()));
        }
        Ok(json!({"ok": true, "id": idv}))
    });
    reply(r, FAIL)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sqlfn;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        sqlfn::register(&c).unwrap();
        c
    }

    fn active(c: &Connection) -> Vec<f64> {
        let mut st = c.prepare("SELECT [分] FROM [設備停止時間マスタ] WHERE [有効]=-1 ORDER BY [分]").unwrap();
        st.query_map([], |r| r.get::<_, f64>(0)).unwrap().map(|r| r.unwrap()).collect()
    }

    #[test]
    fn ensure_seeds_only_when_creating() {
        let c = db();
        ensure(&c).unwrap();
        assert_eq!(active(&c).len(), 10);
        c.execute("DELETE FROM [設備停止時間マスタ]", []).unwrap();
        ensure(&c).unwrap();
        assert!(active(&c).is_empty(), "全部消しても種は戻らない");
    }

    #[test]
    fn normalize_matches_python() {
        assert_eq!(normalize(&json!(30)).unwrap(), 30.0);
        assert_eq!(normalize(&json!("12.34")).unwrap(), 12.3);
        assert_eq!(normalize(&json!(0.25)).unwrap(), 0.2); // round(0.25,1)=0.2（半分は偶数側）
        assert_eq!(normalize(&json!(0)).unwrap_err(), Fail::Value("時間は0より大きい値を入力してください。".into()));
        assert_eq!(normalize(&json!(-5)).unwrap_err(), Fail::Value("時間は0より大きい値を入力してください。".into()));
        assert_eq!(normalize(&json!("あ")).unwrap_err(), Fail::Value("時間は数値で入力してください。".into()));
        assert_eq!(normalize(&Value::Null).unwrap_err(), Fail::Value("時間は数値で入力してください。".into()));
    }

    #[test]
    fn upsert_dedups_updates_and_refuses() {
        let c = db();
        let (id30, created) = upsert(&c, &json!(30), "u", None).unwrap();
        assert!(!created, "種の30は在る");
        let (id7, created) = upsert(&c, &json!(7), "u", None).unwrap();
        assert!(created);
        // 同じ分（0.05未満の差）は増えない
        assert_eq!(upsert(&c, &json!(7.04), "u", None).unwrap(), (id7, false));
        // 別の行を在る分へ直すのは断る
        assert_eq!(upsert(&c, &json!(30), "u", Some(id7)).unwrap_err(), Fail::Value("その時間は既に登録されています。".into()));
        // 無い ID
        assert_eq!(upsert(&c, &json!(8), "u", Some(9999)).unwrap_err(), Fail::Value("指定の時間が見つかりません。".into()));
        // 自分の行を直す
        assert_eq!(upsert(&c, &json!(8), "u", Some(id7)).unwrap(), (id7, false));
        assert!(active(&c).contains(&8.0) && !active(&c).contains(&7.0));
        let _ = id30;
    }

    #[test]
    fn delete_is_logical_and_reinsert_revives() {
        let c = db();
        let (id, _) = upsert(&c, &json!(7), "u", None).unwrap();
        assert!(delete(&c, id, "u").unwrap());
        assert!(!active(&c).contains(&7.0));
        assert_eq!(upsert(&c, &json!(7), "u", None).unwrap(), (id, false));
        assert!(!delete(&c, 99999, "u").unwrap());
    }
}
