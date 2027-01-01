//! 測定記録（`[Web測定バックアップ]`）の書き手（§9.776・§9.811）。保存と削除の口も、行を書くのもここの1か所。
//! どのファイルへ書くかは [`crate::records_place`]。読む側は `records_read.rs`。
//!
//! 約束:
//!   * 同じ記録IDの行は消して入れ直す（**1つの取引**で挟む・途中で止まっても行が消えたままにならない）
//!   * **入力を始めた人・端末・日時は上書きしない**: 画面が送った値 → 前の行の値 → この端末の値、の順
//!   * 更新者・更新端末は**この端末**（画面が送る`pc_name`は「作った端末」なので混ぜない）
//!   * 消すのは**持っているファイルの、渡された記録IDだけ**（無関係な設備のファイルを書かない・§9.258）
//!   * **消し切れたと言えないときは「成功」と答えない**（503・`unsettled`・§9.846）。頼んだ端末が控えて、後で消し直す
//!   * **別の PC の、送った側が知らない版**と入れ替えるときは、その行を先に控え（[`KEPT`]）へ移す（§9.867）。保存は断らない
//!     ——PC どうしの時計がずれていれば、どちらが新しいかは言い切れず、断ると測った物が共有へ届かない
//!   * 控えから戻すときも、入れ替わる版を控えへ移す（書いた端末を問わない）。戻した控えは消す（§9.868）
//!   * **消した記録は、同じファイルの「削除」の表（[`DELETED`]）へ中身ごと移す**（§9.878）。跡が無いと、写しを持つほかの PC が
//!     「共有に届いていない」と読んで送り直し、消した記録が戻る。同じ記録を保存し直したら跡は消える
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
/// 入れ替えた、別の PC の版の控え（[`TABLE`]と同じファイル・同じ列＋いつ・誰と入れ替わったか）。記録・始めた時刻・書いた端末ごとに最新の1つ。
pub(crate) const KEPT: &str = "Web測定の控え";
/// 消した記録（[`TABLE`]と同じファイル・同じ列＋いつ・誰が消したか）。記録IDごとに最後の1つ。
pub(crate) const DELETED: &str = "Web測定の削除";
/// 記録の列（控えへ移すときも、この並びで写す）。
const COLUMNS: &str = "[記録ID],[設備],[ロット番号],[検査番号],[鋳造番号],[状態],[更新日時],[圧縮形式],[ペイロード],\
     [登録者ID],[登録端末名],[更新者ID],[更新端末名],[登録日時],[更新時刻ISO]";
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
    /// 画面が最後に知った共有の版の`updatedAt`（この版から続きを書いた）。知らない・前の版の画面は空
    pub base: String,
    /// 控えから戻した版（書いた端末・更新時刻）。ふつうの保存は `None`
    pub restored: Option<(String, String)>,
    /// この端末の更新者・端末名
    pub user: String,
    pub pc: String,
}

/// 控えた版（画面へ「誰の・いつの記録を控えたか」を言う材料）。
#[derive(Debug, Clone, PartialEq)]
pub struct Kept {
    pub by: String,
    pub pc: String,
    pub at: String,
    pub status: String,
}

/// 置き場に在る行の、見分けるための項目。
struct Held {
    born: String,
    kept: Kept,
    started_by: String,
    started_pc: String,
}

fn held(c: &Connection, id: &str) -> Result<Option<Held>, Fail> {
    let row = |r: &rusqlite::Row| {
        let t = |i: usize| r.get::<_, Option<String>>(i).ok().flatten().unwrap_or_default().trim().to_string();
        Ok(Held { started_by: t(0), started_pc: t(1), born: t(2), kept: Kept { by: t(3), pc: t(4), at: t(5), status: t(6) } })
    };
    let q = "SELECT [登録者ID],[登録端末名],[登録日時],[更新者ID],[更新端末名],[更新時刻ISO],[状態] FROM [Web測定バックアップ] WHERE [記録ID]=?";
    Ok(c.query_row(q, [id], row).optional()?)
}

impl Save {
    /// 入れ替える行 `h` は、送った側が知らない版か。**この端末が書いた行**と、**続きを書いた元の版**は知っている。
    /// 元の版を言わない画面（前の版）では、入力を始めた時刻が違う＝別々に測った物だけを数える。
    /// 控えから戻すときは、入れ替わる版をいつも控える（戻し直せるように）。
    fn unaware_of(&self, h: &Held) -> bool {
        if self.restored.is_some() {
            return true;
        }
        let base = self.base.trim();
        if h.kept.pc == self.pc || (!base.is_empty() && base == h.kept.at) {
            return false;
        }
        let born = self.created_at.trim();
        !base.is_empty() || (!born.is_empty() && !h.born.is_empty() && born != h.born)
    }
}

/// 控えに後から足した列（v2.756.0 の表には無い）。人が見比べて「どちらを残すか」を決めた印（§9.868）。
pub(crate) const KEPT_LATER: [(&str, &str); 2] = [("確かめた日時", "DATETIME"), ("確かめた者ID", "TEXT")];

/// 控えの表（無ければ作る）。行き違いが起きたファイルにだけ出来る。
fn ensure_kept(c: &Connection) -> Result<(), Fail> {
    c.execute_batch(&format!(
        "CREATE TABLE IF NOT EXISTS [{KEPT}] ([記録ID] TEXT, [設備] TEXT, [ロット番号] TEXT, [検査番号] TEXT, [鋳造番号] TEXT, [状態] TEXT, \
         [更新日時] DATETIME, [圧縮形式] TEXT, [ペイロード] TEXT, [登録者ID] TEXT, [登録端末名] TEXT, [更新者ID] TEXT, [更新端末名] TEXT, \
         [登録日時] DATETIME, [更新時刻ISO] TEXT, [控えた日時] DATETIME, [取って代わった者ID] TEXT, [取って代わった端末] TEXT)"
    ))?;
    crate::table_def::add_columns(c, KEPT, KEPT_LATER)?;
    Ok(())
}

/// `from` の表（`main` か、つないだ別のファイル）の行を控えへ写す。同じ記録・始めた時刻・書いた端末の前の控えとは入れ替わる。
fn keep(c: &Connection, from: &str, s: &Save) -> Result<(), Fail> {
    ensure_kept(c)?;
    c.execute(
        &format!(
            "DELETE FROM main.[{KEPT}] WHERE [記録ID]=?1 AND EXISTS (SELECT 1 FROM {from}.[{TABLE}] t WHERE t.[記録ID]=?1 \
             AND t.[登録日時] IS main.[{KEPT}].[登録日時] AND t.[更新端末名] IS main.[{KEPT}].[更新端末名])"
        ),
        [&s.id],
    )?;
    c.execute(
        &format!(
            "INSERT INTO main.[{KEPT}] ({COLUMNS},[控えた日時],[取って代わった者ID],[取って代わった端末],[確かめた日時],[確かめた者ID]) \
             SELECT {COLUMNS},Now(),?2,?3,CASE WHEN ?4 THEN Now() END,CASE WHEN ?4 THEN ?2 END FROM {from}.[{TABLE}] WHERE [記録ID]=?1"
        ),
        // 控えと入れ替えたのは、見比べて決めた人（決めた印を付けておく）
        params![s.id, s.user, s.pc, s.restored.is_some()],
    )?;
    Ok(())
}

/// 控えの1件を引く条件（記録ID・書いた端末・更新時刻の順に渡す）。
const ONE_KEPT: &str = "[記録ID]=? AND COALESCE([更新端末名],'')=? AND COALESCE([更新時刻ISO],'')=?";

/// 画面が控えの1件を名指しする形（書いた端末・更新時刻）。
fn version_of(k: &serde_json::Map<String, Value>) -> (String, String) {
    let of = |n: &str| text_of(k, n).unwrap_or_default();
    (of("pc"), of("at"))
}

/// 戻した版を控えから外す（同じ中身を、いまの記録と控えの2か所に置かない）。戻り値は外した行の数。
fn drop_restored(c: &Connection, s: &Save) -> Result<usize, Fail> {
    let Some((pc, at)) = &s.restored else { return Ok(0) };
    if !crate::master::has_table(c, KEPT)? {
        return Ok(0);
    }
    Ok(c.execute(&format!("DELETE FROM [{KEPT}] WHERE {ONE_KEPT}"), params![s.id, pc, at])?)
}

/// 続きを書いた元の版が控えに在れば外す（§9.871）。いまの記録がその続きなので、残すと自分の前の版を「入れ替わり」と知らせる。
/// 始めた時刻も同じ版だけ（測り直しは続きではない）。控えから戻すときは外さない（見比べていた物を動かさない）。
fn drop_continued(c: &Connection, s: &Save) -> Result<(), Fail> {
    let (base, born) = (s.base.trim(), s.created_at.trim());
    if s.restored.is_none() && !base.is_empty() && !born.is_empty() {
        c.execute(&format!("DELETE FROM [{KEPT}] WHERE [記録ID]=? AND [更新時刻ISO]=? AND [登録日時]=?"), [&s.id, base, born])?;
    }
    Ok(())
}

/// 送られた版を `table`（いまの記録・控え）へ1行足す。
fn insert(c: &Connection, table: &str, s: &Save, by: &str, pc: &str, born: Option<&str>) -> Result<(), Fail> {
    let iso: String = s.updated_at_iso.trim().chars().take(40).collect();
    c.execute(
        &format!("INSERT INTO [{table}] ({COLUMNS}) VALUES (?,?,?,?,?,?,Now(),?,?,?,?,?,?,?,?)"),
        params![s.id, s.equipment, s.lot_no, s.inspection_no, s.casting_no, s.status, s.codec, s.payload, by, pc, s.user, s.pc, born, iso],
    )?;
    Ok(())
}

/// 送られた版を、**いまの記録を動かさずに**控えへ入れる（§9.874）。別の PC の新しい版を取り込む前に、この PC がまだ送れていなかった入力を残す。
/// 取って代わったのは、いまの記録を書いた人と端末。戻り値の`false`は、いまの記録が無い（控える相手が居ない）。
fn set_aside(c: &Connection, s: &Save) -> Result<bool, Fail> {
    crate::master_http::tx(c, || {
        let Some(h) = held(c, &s.id)? else { return Ok(false) };
        ensure_kept(c)?;
        let or = |sent: &str, mine: &str| if sent.trim().is_empty() { mine.to_string() } else { sent.trim().to_string() };
        let (by, pc, born) = (or(&s.created_by, &s.user), or(&s.created_pc, &s.pc), or(&s.created_at, &h.born));
        // 同じ端末の前の控えとは入れ替わる（`keep()`と同じ決まり）
        c.execute(&format!("DELETE FROM [{KEPT}] WHERE [記録ID]=? AND [登録日時] IS ? AND [更新端末名] IS ?"), [&s.id, &born, &s.pc])?;
        insert(c, KEPT, s, &by, &pc, Some(&born))?;
        c.execute(
            &format!("UPDATE [{KEPT}] SET [控えた日時]=Now(),[取って代わった者ID]=?,[取って代わった端末]=? WHERE [記録ID]=? AND [登録日時] IS ? AND [更新端末名] IS ?"),
            [&h.kept.by, &h.kept.pc, &s.id, &born, &s.pc],
        )?;
        Ok(true)
    })
}

/// 控えへ入れるだけの依頼（`aside`）に答える。入れる先は、いまの記録を持っているファイル。
fn aside_reply(place: &Place, s: &Save) -> Reply {
    let holding = place.holding(std::slice::from_ref(&s.id));
    for (path, _) in holding.files.iter().filter(|(p, _)| place.export.as_deref() != Some(p.as_path())) {
        match open_existing(path).and_then(|c| ensure(&c).and_then(|()| set_aside(&c, s))) {
            Ok(true) => {
                wrote(path);
                return Reply::json(200, &json!({"ok": true, "aside": true}));
            }
            Ok(false) => {}
            Err(e) => return failed(e),
        }
    }
    let why = holding.unsure.first().cloned().unwrap_or_else(|| "共有に、いまの記録がありません。".into());
    Reply::json(503, &json!({"error": why}))
}

/// 保存する。戻り値は、入れ替える前に控えた版（別の PC の、送った側が知らない版だったときだけ）。
pub fn save(c: &Connection, s: &Save) -> Result<Option<Kept>, Fail> {
    ensure(c)?;
    crate::master_http::tx(c, || {
        let prev = held(c, &s.id)?;
        let kept = prev.as_ref().filter(|h| s.unaware_of(h)).map(|h| h.kept.clone());
        if kept.is_some() {
            keep(c, "main", s)?;
        }
        drop_restored(c, s)?;
        if kept.is_some() {
            drop_continued(c, s)?;
        }
        let (p_by, p_pc, p_at) = prev.map_or_else(Default::default, |h| (h.started_by, h.started_pc, h.born));
        // 画面の値 → 前の行の値 → この端末の値
        let first = |sent: &str, was: String, mine: &str| {
            [sent.trim().to_string(), was, mine.to_string()].into_iter().find(|v| !v.is_empty()).unwrap_or_default()
        };
        let (by, pc) = (first(&s.created_by, p_by, &s.user), first(&s.created_pc, p_pc, &s.pc));
        let at = Some(first(&s.created_at, p_at, "")).filter(|v| !v.is_empty());
        c.execute("DELETE FROM [Web測定バックアップ] WHERE [記録ID]=?", [&s.id])?;
        insert(c, TABLE, s, &by, &pc, at.as_deref())?;
        if crate::master::has_table(c, DELETED)? {
            c.execute(&format!("DELETE FROM [{DELETED}] WHERE [記録ID]=?"), [&s.id])?;
            // 測り直した・残っていた分を送った
        }
        Ok(kept)
    })
}

/// 別の設備のファイル `path` に残っている同じ記録を、消す前に `target` の控えへ移す（送った側が知らない版だったときだけ）。
fn keep_elsewhere(target: &Path, path: &Path, s: &Save) -> Result<Option<Kept>, Fail> {
    let other = open_existing(path)?;
    ensure(&other)?;
    let Some(h) = held(&other, &s.id)?.filter(|h| s.unaware_of(h)) else { return Ok(None) };
    drop(other);
    let c = open_existing(target)?;
    c.execute("ATTACH DATABASE ? AS other", [path.to_string_lossy()])?;
    crate::master_http::tx(&c, || keep(&c, "other", s))?;
    Ok(Some(h.kept))
}

/// 誰が消したか。`shared_only`＝共有からだけ外した（PC に在る写しは残す・データ引継ぎの「バックアップから消す」）。
struct Eraser {
    user: String,
    pc: String,
    shared_only: bool,
    /// 何も入っていないと画面が確かめた版（記録ID → その版の更新時刻・§9.881）。跡だけを残し、中身は残さない。
    blanks: Map<String, Value>,
}

/// これから消す行を「削除」の表へ写す（前に消した跡とは入れ替わる）。中身は最後の列（見出しだけを読むとき、中身のページを辿らせない）。
fn bury(c: &Connection, id: &str, limit: Option<&str>, by: &Eraser) -> Result<(), Fail> {
    c.execute_batch(&format!(
        "CREATE TABLE IF NOT EXISTS [{DELETED}] ([記録ID] TEXT, [設備] TEXT, [ロット番号] TEXT, [検査番号] TEXT, [鋳造番号] TEXT, [状態] TEXT, \
         [更新日時] DATETIME, [圧縮形式] TEXT, [登録者ID] TEXT, [登録端末名] TEXT, [更新者ID] TEXT, [更新端末名] TEXT, \
         [登録日時] DATETIME, [更新時刻ISO] TEXT, [消した日時] DATETIME, [消した者ID] TEXT, [消した端末] TEXT, [共有からだけ] INTEGER, [ペイロード] TEXT)"
    ))?;
    let hit = "[記録ID]=?1 AND (?2 IS NULL OR COALESCE([更新時刻ISO],'')<=?2)";
    c.execute(&format!("DELETE FROM [{DELETED}] WHERE [記録ID]=?1 AND EXISTS (SELECT 1 FROM [{TABLE}] WHERE {hit})"), params![id, limit])?;
    c.execute(
        &format!(
            "INSERT INTO [{DELETED}] ({COLUMNS},[消した日時],[消した者ID],[消した端末],[共有からだけ]) \
             SELECT {COLUMNS},Now(),?3,?4,?5 FROM [{TABLE}] WHERE {hit}"
        ),
        params![id, limit, by.user, by.pc, by.shared_only],
    )?;
    // 消すのが別の版（その後にほかの PC が書いた物）なら、当たらないので中身が残る
    if let Some(at) = by.blanks.get(id).and_then(Value::as_str) {
        c.execute(&format!("UPDATE [{DELETED}] SET [ペイロード]='' WHERE [記録ID]=? AND [更新時刻ISO]=?"), [id, at])?;
    }
    Ok(())
}

/// 渡された記録IDの行を消す（`not_after` があれば、それより新しい行は残す）。戻り値は消した行の数。表が無ければ 0（作らない）。
/// `by`＝人が消した（跡を残す）。`None` は置き去りの片付け（記録はほかのファイルに在るので、跡を残さない）。
fn delete(c: &Connection, ids: &[String], not_after: Option<&str>, by: Option<&Eraser>) -> Result<usize, Fail> {
    if !crate::master::has_table(c, TABLE)? {
        return Ok(0);
    }
    if by.is_some() {
        ensure(c)?; // 跡へ写す列をそろえる
    }
    // 更新時刻の列を持たない古いファイルの行は、消した時より前の物
    let dated = crate::tables::column_names(c, TABLE).map_err(|f| Fail::Db(f.msg))?.iter().any(|n| n == "更新時刻ISO");
    let limit = not_after.filter(|_| dated);
    crate::master_http::tx(c, || {
        let mut n = 0;
        for id in ids {
            if let Some(by) = by {
                bury(c, id, limit, by)?;
            }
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
fn delete_in(path: &Path, ids: &[String], not_after: Option<&str>, by: Option<&Eraser>) -> Result<usize, Fail> {
    let n = delete(&open_existing(path)?, ids, not_after, by)?;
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
        base: t("base_updated_at"),
        restored: x.get("restored").and_then(Value::as_object).map(version_of),
        // 直した人は本文の名乗り → この端末の人、直した端末はいつもこの端末（本文の`pc_name`は「作った端末」の意味なので混ぜない・§9.180）
        user: user_id(&x),
        pc: crate::plan_live::me().1,
    };
    if x.get("aside").is_some_and(crate::pyish::truthy) {
        return aside_reply(&place, &s);
    }
    let target = place.target(&s.equipment);
    let mut kept: Vec<Kept> = match open(&target).and_then(|c| save(&c, &s)) {
        Ok(k) => k.into_iter().collect(),
        Err(e) => return failed(e),
    };
    // 設備を後から入れ直した記録は、前の設備のファイルに置き去りになる。移した先のほかに同じ記録IDがあれば片付ける
    // （読む側は新しいほうを採るので画面は正しい。消せなくても保存は成功）。閲覧用の複製は写しなので、控えずに消す。
    for (path, hit) in place.holding(std::slice::from_ref(&s.id)).files {
        if path == target {
            continue;
        }
        let copy = place.export.as_deref() == Some(path.as_path());
        let done = if copy { Ok(None) } else { keep_elsewhere(&target, &path, &s) };
        // 控えられなかった記録は消さない（置き去りのほうが、失うより軽い）
        match done.and_then(|k| delete_in(&path, &hit, None, None).map(|_| k)) {
            Ok(k) => kept.extend(k),
            Err(e) => app_log(Level::Warning, &format!("設備を移した測定データ({})の置き去りを消せませんでした: {e}", path.display())),
        }
    }
    if s.restored.is_some() {
        // 控えが別の設備のファイルに在ることもある（設備を替えて測った記録の控えは、替えた先に在る）
        for path in place.files().0.into_iter().filter(|p| *p != target && p.exists()) {
            match open_existing(&path).and_then(|c| drop_restored(&c, &s)) {
                Ok(0) => {}
                Ok(_) => wrote(&path),
                Err(e) => app_log(Level::Warning, &format!("戻した控え({})を片付けられませんでした: {e}", path.display())),
            }
        }
    }
    wrote(&target);
    let mut out = json!({"ok": true, "direction": "IndexedDB -> records.sqlite3", "meas_path": target.to_string_lossy()});
    if !kept.is_empty() {
        let who = |k: &Kept| format!("{}（{}・{}）", k.pc, k.by, k.at);
        let list = kept.iter().map(who).collect::<Vec<_>>().join("、");
        app_log(
            Level::Warning,
            &format!("測定データ {} は、別の PC の記録と入れ替わりました。前の記録は控えに残しました: {list}", s.lot_no),
        );
        let one = |k: &Kept| json!({"by": k.by, "pc": k.pc, "at": k.at, "status": k.status});
        out["kept"] = kept.iter().map(one).collect();
    }
    Reply::json(200, &out)
}

/// `POST /api/measurement/backup/kept/settle`: 見比べて「いまの記録のまま」と決めた記録の控えに印を付ける（§9.868）。
/// 控えは消さない（後から見て、入れ替えられる）。印の無い控えだけを画面が知らせる。
/// 印を付けるのは**画面が見せた控え**（`seen`: 書いた端末・更新時刻）だけ——見比べているあいだに増えた控えは、まだ誰も見ていない（§9.869）。
pub fn settle_post(ask: &Ask) -> Reply {
    if let Some(r) = denied("measurement", "measurement.backup") {
        return r;
    }
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let id = text_of(&x, "id").unwrap_or_default();
    if id.is_empty() {
        return Reply::json(400, &json!({"error": "記録IDがありません。"}));
    }
    let Some(seen) = x.get("seen").and_then(Value::as_array) else {
        return Reply::json(400, &json!({"error": "どの控えを見比べたかがありません。"}));
    };
    let seen: Vec<(String, String)> = seen.iter().filter_map(Value::as_object).map(version_of).collect();
    let place = match place() {
        Ok(p) => p,
        Err(r) => return r,
    };
    let user = user_id(&x);
    let settle = |path: &Path| -> Result<usize, Fail> {
        let c = open_existing(path)?;
        if !crate::master::has_table(&c, KEPT)? {
            return Ok(0);
        }
        ensure_kept(&c)?;
        let sql = format!("UPDATE [{KEPT}] SET [確かめた日時]=Now(),[確かめた者ID]=? WHERE [確かめた日時] IS NULL AND {ONE_KEPT}");
        seen.iter().try_fold(0, |n, (pc, at)| Ok(n + c.execute(&sql, [&user, &id, pc, at])?))
    };
    let mut n = 0;
    for path in place.files().0.into_iter().filter(|p| p.exists()) {
        match settle(&path) {
            Ok(0) => {}
            Ok(k) => {
                n += k;
                wrote(&path);
            }
            Err(e) => return failed(e),
        }
    }
    Reply::json(200, &json!({"ok": true, "settled": n}))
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
    let by = Eraser {
        user: user_id(&x),
        pc: crate::plan_live::me().1,
        shared_only: x.get("sharedOnly").is_some_and(truthy),
        blanks: x.get("blanks").and_then(Value::as_object).cloned().unwrap_or_default(),
    };
    let held = place.holding(&ids);
    let (mut deleted, mut done, mut stuck, mut why) = (0, vec![], vec![], vec![]);
    for (path, hit) in held.files {
        match delete_in(&path, &hit, not_after.as_deref(), Some(&by)) {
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
        assert_eq!(delete(&c, &["x".into()], None, None).unwrap(), 0);
        save(&c, &one("a", "s", "P")).unwrap();
        save(&c, &one("b", "s", "P")).unwrap();
        assert_eq!(delete(&c, &["a".into(), "zz".into()], None, None).unwrap(), 1);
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
