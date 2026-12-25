//! 測定記録（`[Web測定バックアップ]`）の書き手（§9.776・§9.811）。保存と削除の口も、行を書くのもここの1か所。
//! どのファイルへ書くかは [`crate::records_place`]。読む側は `records_read.rs`。
//!
//! 約束:
//!   * 同じ記録IDの行は消して入れ直す（**1つの取引**で挟む・途中で止まっても行が消えたままにならない）
//!   * **入力を始めた人・端末・日時は上書きしない**: 画面が送った値 → 前の行の値 → この端末の値、の順
//!   * 更新者・更新端末は**この端末**（画面が送る`pc_name`は「作った端末」なので混ぜない）
//!   * 消すのは**持っているファイルの、渡された記録IDだけ**（無関係な設備のファイルを書かない・§9.258）
//!   * **消し切れたと言えないときは「成功」と答えない**（503・`unsettled`・§9.846）。頼んだ端末が控えて、後で消し直す
//!   * 後から消し直すときは `notAfter`（消した時刻）より新しい行を残す（記録IDはロットから決まるので、測り直した物が同じIDを持つ）

use crate::master_http::{body_of, denied, user_id};
use crate::mirror_service::app_log;
use crate::mirror_state::Level;
use crate::pyish::{py_str, py_str_or_empty, py_strip, truthy};
use crate::records_place::Place;
use crate::table_def::Fail;
use crate::{Ask, Reply};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde_json::{json, Map, Value};
use std::path::Path;

pub(crate) const TABLE: &str = "Web測定バックアップ";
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
    crate::table_def::add_columns(c, TABLE, AUDIT)?;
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

/// 渡された記録IDの行を消す（`not_after` があれば、それより新しい行は残す）。戻り値は消した行の数。表が無ければ 0（作らない）。
pub fn delete(c: &Connection, ids: &[String], not_after: Option<&str>) -> Result<usize, Fail> {
    if !crate::master::has_table(c, TABLE)? {
        return Ok(0);
    }
    // 更新時刻の列を持たない古いファイルの行は、消した時より前の物
    let dated = crate::tables::column_names(c, TABLE).map_err(|f| Fail::Db(f.msg))?.iter().any(|n| n == "更新時刻ISO");
    let limit = not_after.filter(|_| dated);
    crate::master_http::tx(c, || {
        let mut n = 0;
        for id in ids {
            n += match limit {
                Some(at) => {
                    c.execute("DELETE FROM [Web測定バックアップ] WHERE [記録ID]=? AND COALESCE([更新時刻ISO],'')<=?", [id.as_str(), at])?
                }
                None => c.execute("DELETE FROM [Web測定バックアップ] WHERE [記録ID]=?", [id])?,
            };
        }
        Ok(n)
    })
}

fn open(path: &Path) -> Result<Connection, Fail> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| Fail::Db(e.to_string()))?;
    }
    ready(Connection::open(path)?)
}

/// 在るファイルを書くために開く（無ければ作らずに断る）。
fn open_existing(path: &Path) -> Result<Connection, Fail> {
    ready(Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?)
}

fn ready(c: Connection) -> Result<Connection, Fail> {
    c.busy_timeout(std::time::Duration::from_secs(10))?;
    crate::sqlfn::register(&c)?;
    Ok(c)
}

/// 書いたことを知らせる: 読みの覚えを捨て、閲覧用の複製の合図を立て、以後このファイルは写しでなく実物から読む（§9.268）。
fn wrote(path: &Path) {
    crate::records_read::forget(path);
    crate::records_export::mark_dirty();
    if crate::env::root().is_none_or(|r| crate::storage_layout::active(r).records != path) {
        crate::mirror_service::service().note_written(&path.to_string_lossy()); // 手元の1本はもともと写さない
    }
}

/// 持っているファイルから消す。戻り値は消した行の数。
fn delete_in(path: &Path, ids: &[String], not_after: Option<&str>) -> Result<usize, Fail> {
    let n = delete(&open_existing(path)?, ids, not_after)?;
    wrote(path);
    Ok(n)
}

/// 画面が送った値を字で（前後の空白を除く）。送っていない・`null` は `None`。
fn text_of(x: &Map<String, Value>, k: &str) -> Option<String> {
    x.get(k).filter(|v| !v.is_null()).map(|v| py_strip(&py_str(v)).to_string())
}

fn failed(e: impl std::fmt::Display) -> Reply {
    Reply::json(500, &json!({"error": e.to_string()}))
}

fn place() -> Result<Place, Reply> {
    Place::live().ok_or_else(|| crate::error_reply(503, "root_unset", "アプリの置き場が決まっていません。"))
}

/// 保存できない理由（必須の項目が無い）。
fn missing(x: &Map<String, Value>) -> Option<String> {
    let empty = |k: &str| match k {
        "payload" => !x.get(k).is_some_and(truthy),
        _ => text_of(x, k).is_none_or(|v| v.is_empty()),
    };
    let gone: Vec<&str> = ["id", "lotNo", "payload"].into_iter().filter(|k| empty(k)).collect();
    (!gone.is_empty()).then(|| format!("必須項目不足: {}", gone.join(",")))
}

/// `POST /api/measurement/backup`: 測定記録を1件保存する。**書く先はその行の設備が決める**（[`Place::target`]）。
pub fn backup_post(ask: &Ask) -> Reply {
    if let Some(r) = denied("measurement", "measurement.backup") {
        return r;
    }
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if let Some(why) = missing(&x) {
        return Reply::json(400, &json!({"error": why}));
    }
    let place = match place() {
        Ok(p) => p,
        Err(r) => return r,
    };
    let t = |k: &str| text_of(&x, k).unwrap_or_default();
    let s = Save {
        id: t("id"),
        equipment: t("equipment"),
        lot_no: t("lotNo"),
        inspection_no: t("inspectionNo"),
        casting_no: t("castingNo"),
        status: text_of(&x, "status").unwrap_or_else(|| "編集中".into()),
        codec: text_of(&x, "codec").unwrap_or_else(|| "delimiter-v1".into()),
        payload: x.get("payload").map(py_str).unwrap_or_default(),
        created_by: t("created_by"),
        created_pc: t("created_pc"),
        created_at: t("created_at"),
        // レコード自身の`updatedAt`（UTC の ISO）。[更新日時]はこの端末の現地時刻で物差しが違う（§9.208 ⑤）
        updated_at_iso: t("updated_at_iso"),
        // 直した人は本文の名乗り → この端末の人、直した端末はいつもこの端末（本文の`pc_name`は「作った端末」の意味なので混ぜない・§9.180）
        user: user_id(&x),
        pc: crate::plan_live::me().1,
    };
    let target = place.target(&s.equipment);
    if let Err(e) = open(&target).and_then(|c| save(&c, &s)) {
        return failed(e);
    }
    wrote(&target);
    // 設備を後から入れ直した記録は、前の設備のファイルに置き去りになる。移した先のほかに同じ記録IDがあれば片付ける
    // （読む側は新しいほうを採るので画面は正しい。消せなくても保存は成功）。
    let ids = [s.id];
    for (path, hit) in place.holding(&ids).files {
        if path == target {
            continue;
        }
        if let Err(e) = delete_in(&path, &hit, None) {
            app_log(Level::Warning, &format!("設備を移した測定データ({})の置き去りを消せませんでした: {e}", path.display()));
        }
    }
    Reply::json(200, &json!({"ok": true, "direction": "IndexedDB -> records.sqlite3", "meas_path": target.to_string_lossy()}))
}

/// `POST /api/measurement/backup/delete`: 端末内から消した記録を保存先からも消す（残すと、予定の実績の突き合わせが拾って
/// 「作業中」を出し続ける・§9.52）。**全部の置き場を確かめて**無い記録IDは成功（端末の側はもう消えていて、送り直しても変わらない）。
/// 消せる所からは全部消し、消し切れたと言えない記録（見つからず、確かめられない所が在る／在るのに消せない）が残れば 503。
pub fn delete_post(ask: &Ask) -> Reply {
    if let Some(r) = denied("measurement", "measurement.backup_delete") {
        return r;
    }
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let raw: Vec<&Value> = match x.get("ids").filter(|v| !v.is_null()) {
        Some(Value::Array(a)) => a.iter().collect(),
        Some(one) => vec![one],
        None => x.get("id").into_iter().collect(),
    };
    let ids: Vec<String> = raw.iter().map(|v| py_strip(&py_str_or_empty(v)).to_string()).filter(|v| !v.is_empty()).collect();
    if ids.is_empty() {
        return Reply::json(400, &json!({"error": "削除対象IDがありません。"}));
    }
    let place = match place() {
        Ok(p) => p,
        Err(r) => return r,
    };
    let not_after = text_of(&x, "notAfter").filter(|v| !v.is_empty());
    let held = place.holding(&ids);
    let (mut deleted, mut done, mut stuck, mut why) = (0, vec![], vec![], vec![]);
    for (path, hit) in held.files {
        match delete_in(&path, &hit, not_after.as_deref()) {
            Ok(n) => {
                deleted += n;
                done.extend(hit);
            }
            Err(e) => {
                why.push(format!("測定データ({})から消せませんでした: {e}", path.display()));
                stuck.extend(hit);
            }
        }
    }
    why.extend(held.unsure);
    let left = ids.iter().filter(|id| stuck.contains(id) || (!why.is_empty() && !done.contains(id))).count();
    if left > 0 {
        let text = format!("{left}件を、保存先から消し切れていないおそれがあります。{}", why.join(" / "));
        app_log(Level::Warning, &text);
        return Reply::json(503, &json!({"error": text, "kind": "unsettled", "deleted": deleted, "requested": ids.len()}));
    }
    Reply::json(200, &json!({"ok": true, "deleted": deleted, "requested": ids.len()}))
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
        assert_eq!(delete(&c, &["x".into()], None).unwrap(), 0);
        save(&c, &one("a", "s", "P")).unwrap();
        save(&c, &one("b", "s", "P")).unwrap();
        assert_eq!(delete(&c, &["a".into(), "zz".into()], None).unwrap(), 1);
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
