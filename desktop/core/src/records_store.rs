//! 測定記録（`[Web測定バックアップ]`）の書き手（P6・§9.776）。
//!
//! **この表の行を書くのはここの1か所**（読む側は Python・Rust のどちらでもよい）。Python の
//! `routes/measurement.py` の `backup`・`backup_delete` と `db_access.ensure_backup_table` の SQL の写し。
//!
//! **Flask の口は Python に残す**（検証・書く先のファイルの決め方・読みの控えを捨てる・閲覧用の複製の合図は同じプロセスの仕事）。
//! Python が決めた**書く先のファイル（`path`）**を口で受けて、そこへ書く。書く先の決め方を Rust へ移すのは設備フォルダの置き場の段（P6 の続き）。
//!
//! 約束（Python と同じ）:
//!   * 同じ記録IDの行は消して入れ直す（**1つの取引**で挟む・途中で止まっても行が消えたままにならない）
//!   * **入力を始めた人・端末・日時は上書きしない**: 画面が送った値 → 前の行の値 → この端末の値、の順
//!   * 更新者・更新端末は**この端末**（画面が送る`pc_name`は「作った端末」なので混ぜない）
//!   * 消すのは**渡されたファイルの、渡された記録IDだけ**（持っていないファイルを開かない判断は呼び手）

use crate::table_def::Fail;
use crate::{Ask, Reply};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::path::Path;

const TABLE: &str = "Web測定バックアップ";
/// 後から足した列（`db_access.BACKUP_AUDIT_COLUMNS`）。
const AUDIT: [(&str, &str); 6] = [
    ("登録者ID", "TEXT"),
    ("登録端末名", "TEXT"),
    ("更新者ID", "TEXT"),
    ("更新端末名", "TEXT"),
    ("登録日時", "DATETIME"),
    ("更新時刻ISO", "TEXT"),
];

/// 表を作る（無ければ）・足りない列を足す。列の作り方は Python の `ensure_backup_table` と同じ（作ったあとに監査列を足す）。
pub fn ensure(c: &Connection) -> Result<(), Fail> {
    if !crate::master::has_table(c, TABLE)? {
        c.execute(
            "CREATE TABLE [Web測定バックアップ] ([記録ID] TEXT, [設備] TEXT, [ロット番号] TEXT, [検査番号] TEXT, [鋳造番号] TEXT, \
             [状態] TEXT, [更新日時] DATETIME, [圧縮形式] TEXT, [ペイロード] TEXT)",
            [],
        )?;
    }
    let have = crate::master::columns(c, TABLE)?;
    for (name, ty) in AUDIT {
        if have.iter().any(|h| h == name) {
            continue;
        }
        match c.execute(&format!("ALTER TABLE [{TABLE}] ADD COLUMN [{name}] {ty}"), []) {
            Ok(_) => {}
            Err(e) if e.to_string().to_lowercase().contains("duplicate column name") => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// 保存の1件ぶん（Python の `x`）。
#[derive(Debug, Default, Clone)]
pub struct Save {
    pub id: String,
    pub equipment: String,
    pub lot_no: String,
    pub inspection_no: String,
    pub casting_no: String,
    pub status: String,
    pub codec: String,
    pub payload: String,
    /// 画面が送った「入力を始めた」情報（空なら前の行→この端末へ落とす）
    pub created_by: String,
    pub created_pc: String,
    pub created_at: String,
    /// レコード自身の`updatedAt`（40字まで）
    pub updated_at_iso: String,
    /// この端末の更新者・端末名
    pub user: String,
    pub pc: String,
}

fn opt_text(v: Option<Value>) -> String {
    match v {
        Some(Value::Null) | None => String::new(),
        Some(Value::String(s)) => s,
        Some(other) => crate::pyish::py_str_or_empty(&other),
    }
}

/// 保存する。戻り値は書いた行の数（1）。
pub fn save(c: &Connection, s: &Save) -> Result<usize, Fail> {
    ensure(c)?;
    crate::master_http::tx(c, || {
        let prev: Option<(Option<String>, Option<String>, Option<String>)> = c
            .query_row(
                "SELECT [登録者ID],[登録端末名],[登録日時] FROM [Web測定バックアップ] WHERE [記録ID]=?",
                [&s.id],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0).ok().flatten(),
                        r.get::<_, Option<String>>(1).ok().flatten(),
                        r.get::<_, Option<String>>(2).ok().flatten(),
                    ))
                },
            )
            .optional()?;
        let (p_by, p_pc, p_at) = prev.unwrap_or((None, None, None));
        let by = [s.created_by.trim().to_string(), p_by.unwrap_or_default().trim().to_string(), s.user.clone()]
            .into_iter()
            .find(|v| !v.is_empty())
            .unwrap_or_default();
        let pc = [s.created_pc.trim().to_string(), p_pc.unwrap_or_default().trim().to_string(), s.pc.clone()]
            .into_iter()
            .find(|v| !v.is_empty())
            .unwrap_or_default();
        // 登録日時: 画面の値 →（無ければ）前の行の値 → NULL
        let at: Option<String> =
            [s.created_at.trim().to_string()].into_iter().find(|v| !v.is_empty()).or_else(|| p_at.filter(|v| !v.is_empty()));
        c.execute("DELETE FROM [Web測定バックアップ] WHERE [記録ID]=?", [&s.id])?;
        let iso: String = s.updated_at_iso.trim().chars().take(40).collect();
        c.execute(
            "INSERT INTO [Web測定バックアップ] ([記録ID],[設備],[ロット番号],[検査番号],[鋳造番号],[状態],[更新日時],[圧縮形式],[ペイロード],\
             [登録者ID],[登録端末名],[更新者ID],[更新端末名],[登録日時],[更新時刻ISO]) VALUES (?,?,?,?,?,?,Now(),?,?,?,?,?,?,?,?)",
            params![s.id, s.equipment, s.lot_no, s.inspection_no, s.casting_no, s.status, s.codec, s.payload, by, pc, s.user, s.pc, at, iso],
        )?;
        Ok(1)
    })
}

/// 渡された記録IDの行を消す。戻り値は消した行の数。表が無ければ 0（作らない）。
pub fn delete(c: &Connection, ids: &[String]) -> Result<usize, Fail> {
    if !crate::master::has_table(c, TABLE)? {
        return Ok(0);
    }
    crate::master_http::tx(c, || {
        let mut n = 0;
        for id in ids {
            n += c.execute("DELETE FROM [Web測定バックアップ] WHERE [記録ID]=?", [id])?;
        }
        Ok(n)
    })
}

fn open(path: &Path) -> Result<Connection, Fail> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| Fail::Db(e.to_string()))?;
    }
    let c = Connection::open(path)?;
    c.busy_timeout(std::time::Duration::from_secs(10))?;
    crate::sqlfn::register(&c)?;
    Ok(c)
}

fn path_of(x: &Map<String, Value>) -> Result<std::path::PathBuf, Fail> {
    let p = opt_text(x.get("path").cloned());
    if p.trim().is_empty() {
        return Err(Fail::Value("書く先のファイル(path)がありません。".into()));
    }
    Ok(std::path::PathBuf::from(p))
}

fn answer(r: Result<Value, Fail>) -> Reply {
    match r {
        Ok(v) => Reply::json(200, &v),
        Err(Fail::Value(m)) => Reply::json(400, &json!({"ok": false, "error": m})),
        Err(e) => Reply::json(500, &json!({"ok": false, "error": e.to_string()})),
    }
}

/// 口 `POST /__core/records/save`。呼ぶのは Python の `POST /api/measurement/backup` だけ。
pub fn save_post(ask: &Ask) -> Reply {
    let x = match crate::master_http::body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let t = |k: &str| opt_text(x.get(k).cloned());
    let s = Save {
        id: t("id"),
        equipment: t("equipment"),
        lot_no: t("lotNo"),
        inspection_no: t("inspectionNo"),
        casting_no: t("castingNo"),
        status: t("status"),
        codec: t("codec"),
        payload: t("payload"),
        created_by: t("created_by"),
        created_pc: t("created_pc"),
        created_at: t("created_at"),
        updated_at_iso: t("updated_at_iso"),
        // 直した人は本文の名乗り → この端末の人、直した端末はいつもこの端末（本文の`pc_name`は「作った端末」の意味なので混ぜない・§9.180）
        user: Some(t("user")).filter(|u| !u.is_empty()).unwrap_or_else(|| crate::master_http::user_id(&x)),
        pc: Some(t("pc")).filter(|p| !p.is_empty()).unwrap_or_else(|| crate::plan_live::me().1),
    };
    answer(path_of(&x).and_then(|p| {
        if s.id.is_empty() {
            return Err(Fail::Value("記録ID(id)がありません。".into()));
        }
        let c = open(&p)?;
        let n = save(&c, &s)?;
        crate::records_read::forget(&p);
        crate::records_export::mark_dirty();
        Ok(json!({"ok": true, "saved": n}))
    }))
}

/// 口 `POST /__core/records/delete`。呼ぶのは Python の削除と、設備を移した記録の置き去りの掃除。
pub fn delete_post(ask: &Ask) -> Reply {
    let x = match crate::master_http::body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let ids: Vec<String> =
        x.get("ids").and_then(Value::as_array).map(|a| a.iter().map(crate::pyish::py_str_or_empty).collect()).unwrap_or_default();
    answer(path_of(&x).and_then(|p| {
        let c = open(&p)?;
        // Python の削除は表が無ければ作ってから消した（`ensure_backup_table`）。同じにする
        ensure(&c)?;
        let n = delete(&c, &ids)?;
        crate::records_read::forget(&p);
        crate::records_export::mark_dirty();
        Ok(json!({"ok": true, "deleted": n}))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::sqlfn::register(&c).unwrap();
        c
    }
    fn one(id: &str, by: &str, pc: &str) -> Save {
        Save {
            id: id.into(),
            equipment: "LS4".into(),
            lot_no: "L1".into(),
            status: "編集中".into(),
            codec: "delimiter-v1".into(),
            payload: "p".into(),
            created_by: by.into(),
            created_pc: pc.into(),
            user: "u2".into(),
            pc: "PC2".into(),
            ..Save::default()
        }
    }
    fn row(c: &Connection, id: &str) -> (String, String, String, String) {
        c.query_row(
            "SELECT [登録者ID],[登録端末名],[更新者ID],[更新端末名] FROM [Web測定バックアップ] WHERE [記録ID]=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap()
    }

    #[test]
    fn first_save_uses_screen_values_then_keeps_the_starter_and_updates_the_updater() {
        let c = mem();
        save(&c, &one("a", "starter", "PC1")).unwrap();
        assert_eq!(row(&c, "a"), ("starter".into(), "PC1".into(), "u2".into(), "PC2".into()));
        // 画面が始めた人を送らなくても、前の行の値が残る
        let mut s = one("a", "", "");
        s.user = "u3".into();
        s.pc = "PC3".into();
        save(&c, &s).unwrap();
        assert_eq!(row(&c, "a"), ("starter".into(), "PC1".into(), "u3".into(), "PC3".into()));
        let n: i64 = c.query_row("SELECT COUNT(*) FROM [Web測定バックアップ]", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1, "同じ記録IDは1行");
    }

    #[test]
    fn first_save_without_starter_falls_back_to_this_terminal() {
        let c = mem();
        save(&c, &one("b", "", "")).unwrap();
        assert_eq!(row(&c, "b"), ("u2".into(), "PC2".into(), "u2".into(), "PC2".into()));
    }

    #[test]
    fn delete_removes_only_the_given_ids_and_no_table_is_zero() {
        let c = mem();
        assert_eq!(delete(&c, &["x".into()]).unwrap(), 0);
        save(&c, &one("a", "s", "P")).unwrap();
        save(&c, &one("b", "s", "P")).unwrap();
        assert_eq!(delete(&c, &["a".into(), "zz".into()]).unwrap(), 1);
        let n: i64 = c.query_row("SELECT COUNT(*) FROM [Web測定バックアップ]", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn updated_at_iso_is_cut_at_40_chars() {
        let c = mem();
        let mut s = one("a", "s", "P");
        s.updated_at_iso = "x".repeat(60);
        save(&c, &s).unwrap();
        let v: String = c.query_row("SELECT [更新時刻ISO] FROM [Web測定バックアップ]", [], |r| r.get(0)).unwrap();
        assert_eq!(v.len(), 40);
    }
}
