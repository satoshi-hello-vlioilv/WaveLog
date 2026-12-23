//! 設定系マスタのうち、稼働カレンダー・換算係数の上書き（`負荷率上書きマスタ`）・勤務体系（体系・区分・設備割当）を書く側
//! （P4 の6つ目の群・§9.751）。**あわせて、設定系マスタの表を用意する口と、共有からの一度きりの引き継ぎもここが持つ**。
//!
//! **これらの表を書くのはここの1か所**（読む口は `stop_read.rs`・§9.781）。Python の `schedule_repo` の
//! `calendar_sync`・`load_factor_override_*`・`shift_*`・`ensure_*`・`migrate_shift_patterns` と、`routes/schedule.py` の書く4つの POST の写し。
//!
//! 約束（Python と同じ）:
//!   * 稼働カレンダーは**設備ごとに全置換**（その設備の行を消して渡された行を入れ直す・空の設備名＝全設備の既定）
//!   * 換算係数の上書きは (設備, 因子, 水準) が自然キー。因子`BASE`の水準は空。係数を送らなければ解除（論理削除）
//!   * 勤務体系は親、勤務区分は子（体系ごとに**全置換**）。割当の設備が0件＝全設備の既定。日を跨がない区分に日付補正を持たせない
//!   * 表は**ここだけが作る**（Python の読み手は表が無ければ空として読む）。作る口は [`prepare_post`]（Python が1回だけ頼む）

use crate::master_http::{body_of, int_of, reply, tx, user_id, write_in};
use crate::pyish::{py_str_or_empty, py_strip, truthy};
use crate::stop_master::bind;
use crate::table_def::Fail;
use crate::{Ask, Reply};
use rusqlite::types::Value as Sql;
use rusqlite::{params, Connection};
use serde_json::{json, Map, Value};

pub(crate) const CALENDAR: &str = "稼働カレンダーマスタ";
const OVERRIDE: &str = "負荷率上書きマスタ";
pub(crate) const PATTERN: &str = "勤務体系マスタ";
pub(crate) const SEGMENT: &str = "勤務区分マスタ";
pub(crate) const ASSIGN: &str = "勤務体系設備マスタ";
/// 旧いフラットな勤務形態マスタ（移行元として読むだけ・作らない）。
const FLAT: &str = "勤務形態マスタ";
const DAYOFF_LIMIT: i64 = 7;
const FAIL: &str = "";

fn bad<T>(m: impl Into<String>) -> Result<T, Fail> {
    Err(Fail::Value(m.into()))
}

fn trim(s: &str) -> &str {
    py_strip(s)
}

fn text(v: Option<&Value>) -> String {
    v.map(|v| trim(&py_str_or_empty(v)).to_string()).unwrap_or_default()
}

/// `body(spec)`の str: 前後の空白を落とす（無い・null は空）。
fn text_body(x: &Map<String, Value>, k: &str) -> String {
    x.get(k).filter(|v| !v.is_null()).map(|v| trim(&crate::pyish::py_str(v)).to_string()).unwrap_or_default()
}

fn active(v: &Value) -> bool {
    v.is_null() || truthy(v)
}

// ---- 表を作る ---------------------------------------------------------------------------------------------------------

fn create(c: &Connection, table: &str, ddl: &str, index: &str) -> Result<(), Fail> {
    if !crate::master::has_table(c, table)? {
        c.execute(ddl, [])?;
        c.execute(index, [])?;
    }
    Ok(())
}

pub fn ensure_calendar(c: &Connection) -> Result<(), Fail> {
    create(
        c,
        CALENDAR,
        "CREATE TABLE [稼働カレンダーマスタ] ([カレンダーID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [区分] TEXT, [曜日] INTEGER, \
         [日付] TEXT, [稼働] INTEGER, [開始時刻] TEXT, [終了時刻] TEXT, [表示順] INTEGER, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, \
         [登録日時] DATETIME, [更新日時] DATETIME)",
        "CREATE INDEX [IX_稼働カレンダーマスタ_設備] ON [稼働カレンダーマスタ] ([設備名])",
    )
}

pub fn ensure_override(c: &Connection) -> Result<(), Fail> {
    create(
        c,
        OVERRIDE,
        "CREATE TABLE [負荷率上書きマスタ] ([上書きID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [因子] TEXT, [水準] TEXT, [係数] REAL, \
         [理由] TEXT, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)",
        "CREATE UNIQUE INDEX [UX_負荷率上書き] ON [負荷率上書きマスタ] ([設備名],[因子],[水準])",
    )
}

/// 勤務体系・区分・設備割当の3表（日付補正の列も足す）。**旧い値の移し替え**（適用設備の列・フラットな勤務形態マスタ）は [`shift_legacy`]。
pub fn ensure_shift(c: &Connection) -> Result<(), Fail> {
    create(
        c,
        PATTERN,
        "CREATE TABLE [勤務体系マスタ] ([勤務体系ID] INTEGER PRIMARY KEY AUTOINCREMENT, [適用設備] TEXT, [名称] TEXT, [表示順] INTEGER, [有効] INTEGER, \
         [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)",
        "CREATE INDEX [IX_勤務体系マスタ_設備] ON [勤務体系マスタ] ([適用設備])",
    )?;
    create(
        c,
        SEGMENT,
        "CREATE TABLE [勤務区分マスタ] ([勤務区分ID] INTEGER PRIMARY KEY AUTOINCREMENT, [勤務体系ID] INTEGER, [名称] TEXT, [開始時刻] TEXT, [終了時刻] TEXT, \
         [表示順] INTEGER, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)",
        "CREATE INDEX [IX_勤務区分マスタ_体系] ON [勤務区分マスタ] ([勤務体系ID])",
    )?;
    create(
        c,
        ASSIGN,
        "CREATE TABLE [勤務体系設備マスタ] ([ID] INTEGER PRIMARY KEY AUTOINCREMENT, [勤務体系ID] INTEGER, [設備名] TEXT, [登録者ID] TEXT, [更新者ID] TEXT, \
         [登録日時] DATETIME, [更新日時] DATETIME)",
        "CREATE UNIQUE INDEX [UX_勤務体系設備マスタ] ON [勤務体系設備マスタ] ([勤務体系ID],[設備名])",
    )?;
    crate::stop_master::add_column(c, SEGMENT, "日付補正", "INTEGER")
}

/// 旧い値の移し替え（何度呼んでも同じ）。①勤務体系の単一の`適用設備`を設備割当の表へ ②旧フラットな勤務形態マスタを体系・区分へ（体系が1つも無いときだけ）。
/// ②が失敗しても①までは残し、理由を1行残して続ける（Python は警告を残して続けた）。
pub fn shift_legacy(c: &Connection) -> Result<(), Fail> {
    let pending: Vec<(Sql, String)> = {
        let mut st = c.prepare("SELECT [勤務体系ID],[適用設備] FROM [勤務体系マスタ]")?;
        let rows = st
            .query_map([], |r| Ok((r.get::<_, Sql>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default())))?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(|(i, e)| (i, trim(&e).to_string())).filter(|(_, e)| !e.is_empty()).collect()
    };
    for (pid, eq) in pending {
        let n: i64 = c.query_row("SELECT COUNT(*) FROM [勤務体系設備マスタ] WHERE [勤務体系ID]=?", [&pid], |r| r.get(0))?;
        if n > 0 {
            continue;
        }
        c.execute(
            "INSERT INTO [勤務体系設備マスタ] ([勤務体系ID],[設備名],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,Now(),Now())",
            params![pid, eq, "migrate:shift-equipment", "migrate:shift-equipment"],
        )?;
        c.execute("UPDATE [勤務体系マスタ] SET [適用設備]='' WHERE [勤務体系ID]=?", [&pid])?;
    }
    if let Err(e) = flat_to_hierarchy(c) {
        eprintln!("[config_master] 勤務形態マスタの階層移行に失敗しました（そのまま続けます）: {e}");
    }
    Ok(())
}

fn flat_to_hierarchy(c: &Connection) -> Result<(), Fail> {
    if !crate::master::has_table(c, FLAT)? {
        return Ok(());
    }
    let have: i64 = c.query_row("SELECT COUNT(*) FROM [勤務体系マスタ]", [], |r| r.get(0))?;
    if have > 0 {
        return Ok(());
    }
    type Flat = (String, Value, Value, Value);
    let old: Vec<Flat> = {
        let mut st = c.prepare("SELECT [設備名],[名称],[開始時刻],[終了時刻],[有効] FROM [勤務形態マスタ] ORDER BY [設備名],[表示順]")?;
        let rows = st
            .query_map([], |r| {
                Ok((
                    trim(&r.get::<_, Option<String>>(0)?.unwrap_or_default()).to_string(),
                    crate::stop_master::cell(r, 1)?,
                    crate::stop_master::cell(r, 2)?,
                    crate::stop_master::cell(r, 3)?,
                    crate::stop_master::cell(r, 4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().filter(|r| active(&r.4)).map(|r| (r.0, r.1, r.2, r.3)).collect()
    };
    let mut groups: Vec<(String, Vec<Flat>)> = Vec::new();
    for r in old {
        match groups.iter_mut().find(|g| g.0 == r.0) {
            Some(g) => g.1.push(r),
            None => groups.push((r.0.clone(), vec![r])),
        }
    }
    c.execute_batch("SAVEPOINT flat_shift")?;
    let run = || -> Result<(), Fail> {
        for (eq, rows) in &groups {
            let label = if eq.is_empty() { "既定の勤務".to_string() } else { format!("{eq}の勤務") };
            let names = if eq.is_empty() { vec![] } else { vec![eq.clone()] };
            let (pid, _) = pattern_upsert(c, &Value::Null, &names, &label, "migrate:勤務形態マスタ")?;
            let segs: Vec<Value> = rows.iter().map(|r| json!({"name": r.1, "start": r.2, "end": r.3})).collect();
            segment_sync(c, &pid, &segs, "migrate:勤務形態マスタ")?;
        }
        Ok(())
    };
    match run() {
        Ok(()) => {
            c.execute_batch("RELEASE flat_shift")?;
            Ok(())
        }
        Err(e) => {
            let _ = c.execute_batch("ROLLBACK TO flat_shift; RELEASE flat_shift");
            Err(e)
        }
    }
}

/// 設定系マスタの表をぜんぶ用意する（無ければ作る・旧い値も移す）。設備停止の3表も同じ口。
pub fn ensure_all(c: &Connection) -> Result<(), Fail> {
    ensure_calendar(c)?;
    crate::stop_master::ensure_all(c)?;
    ensure_override(c)?;
    ensure_shift(c)?;
    shift_legacy(c)
}

/// 足りない表・後から足した列があるときだけ [`ensure_all`] を通す（画面が読む前に呼ぶ・そろっていれば錠を取らない）。通したら true。
pub(crate) fn prepare_missing(c: &Connection) -> Result<bool, Fail> {
    use crate::stop_master as stop;
    let need: [(&str, &[&str]); 8] = [
        (CALENDAR, &[]),
        (OVERRIDE, &[]),
        (PATTERN, &[]),
        (SEGMENT, &["日付補正"]),
        (ASSIGN, &[]),
        (stop::REASON, &["連携機能"]),
        (stop::CATEGORY, &[]),
        (stop::SUB, &["親サブカテゴリID", "既定"]),
    ];
    for (table, cols) in need {
        let have = crate::master::columns(c, table).unwrap_or_default();
        if have.is_empty() || cols.iter().any(|n| !have.iter().any(|h| h == n)) {
            tx(c, || ensure_all(c))?;
            return Ok(true);
        }
    }
    Ok(false)
}

// ---- 共有 DB からの一度きりの引き継ぎ（Python の目印つき一度きりの移行が頼む）--------------------------------------------

/// 引き継ぐ表（Python の`CONFIG_MASTER_TABLES`と同じ並び）。
const MIGRATED: [&str; 8] = [CALENDAR, "設備停止マスタ", "設備停止分類マスタ", OVERRIDE, FLAT, PATTERN, SEGMENT, ASSIGN];
/// 主キーは移さず master 側で振り直す（体系・区分の ID は子が指すので移す）。
const SKIP_COLUMNS: [&str; 4] = ["カレンダーID", "停止理由ID", "上書きID", "勤務ID"];

/// 表を用意し、共有の写し（`snapshot`）にだけ残っている行を master へ複製する（master 側に既に行がある表は触らない）。
/// 戻り値は表ごとの複製した行数。
pub fn migrate(master: &Connection, snapshot: &std::path::Path) -> Result<Map<String, Value>, Fail> {
    ensure_all(master)?;
    let src = Connection::open_with_flags(snapshot, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut moved = Map::new();
    for table in MIGRATED {
        if !crate::master::has_table(&src, table)? || !crate::master::has_table(master, table)? {
            continue;
        }
        let have: i64 = master.query_row(&format!("SELECT COUNT(*) FROM [{table}]"), [], |r| r.get(0))?;
        if have > 0 {
            continue; // 既に中身がある（移行済みか手入力済み）
        }
        let master_cols = crate::master::columns(master, table)?;
        let src_cols = crate::master::columns(&src, table)?;
        let usable: Vec<&String> = src_cols.iter().filter(|c| master_cols.contains(c) && !SKIP_COLUMNS.contains(&c.as_str())).collect();
        if usable.is_empty() {
            continue;
        }
        let list = usable.iter().map(|c| format!("[{c}]")).collect::<Vec<_>>().join(",");
        let ph = vec!["?"; usable.len()].join(",");
        let mut st = src.prepare(&format!("SELECT {list} FROM [{table}]"))?;
        let rows: Vec<Vec<Sql>> = st
            .query_map([], |r| (0..usable.len()).map(|i| r.get::<_, Sql>(i)).collect::<rusqlite::Result<Vec<_>>>())?
            .collect::<Result<_, _>>()?;
        if rows.is_empty() {
            continue;
        }
        for row in &rows {
            master.execute(&format!("INSERT INTO [{table}] ({list}) VALUES ({ph})"), rusqlite::params_from_iter(row.iter()))?;
        }
        moved.insert(table.to_string(), json!(rows.len()));
    }
    // 写した体系に旧い単一の適用設備が在れば割当の表へ
    shift_legacy(master)?;
    Ok(moved)
}

/// 口 `POST /__core/config/prepare`（`{migrate}`・偽なら表の用意だけ）。答え: `{ok:true, migrated, moved:{表: 行数}}`。
/// `migrated` は共有の予定の写しを見て引き継ぎを終えたか。共有が未設定・まだ届かないあいだは偽（表の用意だけ済む）。
/// 呼ぶのは Python の移行（起動の裏の糸・`services._masters()`）だけ（書込サイクルの外・Python が直に master へ書いていたのと同じ）。
pub fn prepare_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let snapshot = x.get("migrate").is_some_and(truthy).then(shared_copy).flatten();
    let Some(path) = crate::datasource::dbs().map(|d| d.master_path.clone()) else {
        return crate::error_reply(503, "unavailable", "マスタの置き場がまだ決まっていません。");
    };
    let run = || -> Result<Map<String, Value>, Fail> {
        let c = Connection::open(&path)?;
        c.busy_timeout(std::time::Duration::from_secs(10))?;
        crate::sqlfn::register(&c)?;
        tx(&c, || match &snapshot {
            Some(p) => migrate(&c, p),
            None => ensure_all(&c).map(|_| Map::new()),
        })
    };
    match run() {
        Ok(moved) => Reply::json(200, &json!({"ok": true, "migrated": snapshot.is_some(), "moved": moved})),
        Err(e) => Reply::json(500, &json!({"error": e.to_string()})),
    }
}

/// 共有の予定の手元の写し（確かめて、要れば取り直したもの）。共有が未設定・届かず写しも無ければ None。
fn shared_copy() -> Option<std::path::PathBuf> {
    use crate::plan_prep::{live_config, place, prepare_live, Prep};
    match prepare_live(&live_config()) {
        Prep::Ready { .. } => place().map(|p| p.cache),
        _ => None,
    }
}

// ---- 稼働カレンダー ---------------------------------------------------------------------------------------------------

/// その設備の行を全置換する。`entries`の各行は`{kind: 曜日|特異日, weekday, date, active, start, end}`。
pub fn calendar_sync(c: &Connection, equipment: &str, entries: &Value, uid: &str) -> Result<(), Fail> {
    ensure_calendar(c)?;
    c.execute("DELETE FROM [稼働カレンダーマスタ] WHERE [設備名]=?", [equipment])?;
    let empty = Vec::new();
    let list = match entries {
        Value::Array(a) => a,
        _ => &empty,
    };
    for (i, e) in list.iter().enumerate() {
        let kind = text(e.get("kind"));
        if kind != "曜日" && kind != "特異日" {
            return bad("区分は曜日または特異日を指定してください。");
        }
        let weekday = if kind == "曜日" { bind(e.get("weekday").unwrap_or(&Value::Null)) } else { Sql::Null };
        let date = if kind == "特異日" { Sql::Text(text(e.get("date"))) } else { Sql::Null };
        let on = e.get("active").map(truthy).unwrap_or(true);
        c.execute(
            "INSERT INTO [稼働カレンダーマスタ] ([設備名],[区分],[曜日],[日付],[稼働],[開始時刻],[終了時刻],[表示順],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) \
             VALUES (?,?,?,?,?,?,?,?,-1,?,?,Now(),Now())",
            params![equipment, kind, weekday, date, on as i64, text(e.get("start")), text(e.get("end")), (i as i64 + 1) * 10, uid, uid],
        )?;
    }
    Ok(())
}

/// `POST /api/schedule/calendar`（`{equipment, entries}`）。
pub fn calendar_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let equipment = text_body(&x, "equipment");
    let entries = x.get("entries").cloned().unwrap_or(Value::Null);
    let uid = user_id(&x);
    let r = write_in("schedule", "schedule.calendar_save", &uid, |c| {
        tx(c, || calendar_sync(c, &equipment, &entries, &uid))?;
        Ok(json!({"ok": true, "equipment": equipment, "saved": null}))
    });
    reply(r, FAIL)
}

// ---- 換算係数の上書き -------------------------------------------------------------------------------------------------

/// (設備, 因子, 水準) の行を作る・直す。戻り値は (ID, 新しく作ったか)。
pub fn override_upsert(
    c: &Connection,
    equipment: &str,
    factor: &str,
    level: &str,
    uid: &str,
    coefficient: f64,
    reason: &str,
) -> Result<(i64, bool), Fail> {
    ensure_override(c)?;
    let level = if factor == "BASE" { "" } else { level };
    if factor.is_empty() {
        return bad("因子を指定してください。");
    }
    let existing: Option<i64> = match c.query_row(
        "SELECT [上書きID] FROM [負荷率上書きマスタ] WHERE [設備名]=? AND [因子]=? AND [水準]=?",
        params![equipment, factor, level],
        |r| r.get(0),
    ) {
        Ok(v) => Some(v),
        Err(rusqlite::Error::QueryReturnedNoRows) => None,
        Err(e) => return Err(e.into()),
    };
    if let Some(id) = existing {
        c.execute(
            "UPDATE [負荷率上書きマスタ] SET [係数]=?,[理由]=?,[有効]=-1,[更新者ID]=?,[更新日時]=Now() WHERE [上書きID]=?",
            params![coefficient, reason, uid, id],
        )?;
        return Ok((id, false));
    }
    c.execute(
        "INSERT INTO [負荷率上書きマスタ] ([設備名],[因子],[水準],[係数],[理由],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,?,-1,?,?,Now(),Now())",
        params![equipment, factor, level, coefficient, reason, uid, uid],
    )?;
    Ok((c.last_insert_rowid(), true))
}

/// 解除（論理削除）。解除する行が無ければ断る。
pub fn override_clear(c: &Connection, equipment: &str, factor: &str, level: &str, uid: &str) -> Result<(), Fail> {
    ensure_override(c)?;
    let mut st = c.prepare("SELECT [上書きID],[設備名],[因子],[水準],[有効] FROM [負荷率上書きマスタ]")?;
    let rows = st
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                crate::stop_master::cell(r, 1)?,
                crate::stop_master::cell(r, 2)?,
                crate::stop_master::cell(r, 3)?,
                crate::stop_master::cell(r, 4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let target = rows
        .into_iter()
        .find(|r| active(&r.4) && text(Some(&r.1)) == equipment && py_str_or_empty(&r.2) == factor && py_str_or_empty(&r.3) == level);
    let Some(t) = target else {
        return bad("解除対象の上書きが見つかりません。");
    };
    c.execute("UPDATE [負荷率上書きマスタ] SET [有効]=0,[更新者ID]=?,[更新日時]=Now() WHERE [上書きID]=?", params![uid, t.0])?;
    Ok(())
}

/// Python の`float(x)`。
fn py_float(v: &Value) -> Result<f64, Fail> {
    match v {
        Value::Number(n) => Ok(n.as_f64().unwrap_or(0.0)),
        Value::Bool(b) => Ok(*b as i64 as f64),
        Value::String(s) => trim(s).parse::<f64>().map_err(|_| Fail::Value(format!("could not convert string to float: '{s}'"))),
        other => Err(Fail::Value(format!("float() argument must be a string or a real number, not '{}'", py_str_or_empty(other)))),
    }
}

/// `POST /api/schedule/load-factors/override`（`{equipment, factor, level, coefficient, reason}`・係数が無ければ解除）。
pub fn override_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let equipment = text_body(&x, "equipment");
    let factor = text_body(&x, "factor");
    let level = if factor == "BASE" { String::new() } else { text_body(&x, "level") };
    let coefficient = x.get("coefficient").cloned().unwrap_or(Value::Null);
    // `str(x.get('reason') or '')`
    let reason = x.get("reason").filter(|v| truthy(v)).map(crate::pyish::py_str).unwrap_or_default();
    let uid = user_id(&x);
    let r = write_in("schedule", "schedule.load_factor_override_save", &uid, |c| {
        if factor.is_empty() {
            return bad("因子を指定してください。");
        }
        tx(c, || {
            if coefficient.is_null() {
                override_clear(c, &equipment, &factor, &level, &uid)?;
                return Ok(json!({"ok": true, "equipment": equipment, "factor": factor, "level": level, "cleared": true}));
            }
            let (id, created) = override_upsert(c, &equipment, &factor, &level, &uid, py_float(&coefficient)?, &reason)?;
            Ok(json!({"ok": true, "id": id, "created": created}))
        })
    });
    reply(r, FAIL)
}

// ---- 勤務体系・勤務区分 -----------------------------------------------------------------------------------------------

/// 日を跨ぐ区分か（終了<=開始）。
fn crosses_midnight(start: &str, end: &str) -> bool {
    let hm = |v: &str| -> Option<i64> {
        let t: Vec<&str> = trim(v).split(':').collect();
        let h = crate::pyish::py_int(t.first()?)?;
        let m = crate::pyish::py_int(t.get(1)?)?;
        Some(h * 60 + m)
    };
    match (hm(start), hm(end)) {
        (Some(a), Some(b)) => b <= a,
        _ => false,
    }
}

/// `^([01]?\d|2[0-3]):[0-5]\d$`
fn valid_hm(v: &str) -> bool {
    let s = trim(v);
    let Some((h, m)) = s.split_once(':') else {
        return false;
    };
    let hc: Vec<char> = h.chars().collect();
    let hour_ok = match hc.as_slice() {
        [a] => crate::pyish::is_digit(*a),
        [a, b] => (matches!(a, '0' | '1') && crate::pyish::is_digit(*b)) || (*a == '2' && matches!(b, '0'..='3')),
        _ => false,
    };
    let mc: Vec<char> = m.chars().collect();
    let min_ok = matches!(mc.as_slice(), [a, b] if matches!(a, '0'..='5') && crate::pyish::is_digit(*b));
    hour_ok && min_ok
}

/// `8:15` → `08:15`
pub(crate) fn pad_hm(v: &str) -> String {
    let s = trim(v);
    let t: Vec<&str> = s.split(':').collect();
    match (t.first().and_then(|a| crate::pyish::py_int(a)), t.get(1).and_then(|b| crate::pyish::py_int(b))) {
        (Some(h), Some(m)) => format!("{h:02}:{m:02}"),
        _ => s.to_string(),
    }
}

fn set_assign(c: &Connection, pid: &Value, names: &[String], uid: &str) -> Result<(), Fail> {
    let mut wanted: Vec<String> = names.iter().map(|n| trim(n).to_string()).filter(|n| !n.is_empty()).collect();
    wanted.sort();
    wanted.dedup();
    let existing: Vec<(String, i64)> = {
        let mut st = c.prepare("SELECT [ID],[設備名] FROM [勤務体系設備マスタ] WHERE [勤務体系ID]=?")?;
        let rows = st
            .query_map([bind(pid)], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default())))?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(|(i, n)| (trim(&n).to_string(), i)).collect()
    };
    for (nm, id) in &existing {
        if !wanted.contains(nm) {
            c.execute("DELETE FROM [勤務体系設備マスタ] WHERE [ID]=?", [id])?;
        }
    }
    for nm in &wanted {
        if !existing.iter().any(|(e, _)| e == nm) {
            c.execute(
                "INSERT INTO [勤務体系設備マスタ] ([勤務体系ID],[設備名],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,Now(),Now())",
                params![bind(pid), nm, uid, uid],
            )?;
        }
    }
    Ok(())
}

/// 体系を作る・直す（`pattern_id`が空なら作る）。戻り値は (ID・渡されたまま or 新しい ID, 新しく作ったか)。
pub fn pattern_upsert(c: &Connection, pattern_id: &Value, equipment: &[String], name: &str, uid: &str) -> Result<(Value, bool), Fail> {
    ensure_shift(c)?;
    let name = trim(name);
    if name.is_empty() {
        return bad("勤務体系の名称を入力してください。");
    }
    if truthy(pattern_id) {
        let n = c.execute(
            "UPDATE [勤務体系マスタ] SET [適用設備]='',[名称]=?,[有効]=-1,[更新者ID]=?,[更新日時]=Now() WHERE [勤務体系ID]=?",
            params![name, uid, bind(pattern_id)],
        )?;
        if n == 0 {
            return bad("指定の勤務体系が見つかりません。");
        }
        set_assign(c, pattern_id, equipment, uid)?;
        return Ok((pattern_id.clone(), false));
    }
    let max: Option<i64> = c.query_row("SELECT Max([表示順]) FROM [勤務体系マスタ]", [], |r| r.get(0))?;
    c.execute(
        "INSERT INTO [勤務体系マスタ] ([適用設備],[名称],[表示順],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES ('',?,?,-1,?,?,Now(),Now())",
        params![name, max.unwrap_or(0) + 10, uid, uid],
    )?;
    let id = c.last_insert_rowid();
    set_assign(c, &json!(id), equipment, uid)?;
    Ok((json!(id), true))
}

/// 体系を消す（論理削除・割当は残さない）。戻り値は無効にした行数。
pub fn pattern_delete(c: &Connection, id: &Value, uid: &str) -> Result<usize, Fail> {
    ensure_shift(c)?;
    let n = c.execute("UPDATE [勤務体系マスタ] SET [有効]=0,[更新者ID]=?,[更新日時]=Now() WHERE [勤務体系ID]=?", params![uid, bind(id)])?;
    c.execute("DELETE FROM [勤務体系設備マスタ] WHERE [勤務体系ID]=?", [bind(id)])?;
    Ok(n)
}

/// 体系の下の区分を全置換する。戻り値は入れた件数。
pub fn segment_sync(c: &Connection, pattern_id: &Value, segments: &[Value], uid: &str) -> Result<usize, Fail> {
    ensure_shift(c)?;
    if !truthy(pattern_id) {
        return bad("勤務体系を指定してください。");
    }
    let mut cleaned: Vec<(String, String, String, Option<i64>)> = Vec::new();
    for seg in segments {
        let name = text(seg.get("name"));
        let start = text(seg.get("start"));
        let end = text(seg.get("end"));
        if name.is_empty() {
            return bad("勤務区分の名称を入力してください。");
        }
        if !valid_hm(&start) || !valid_hm(&end) {
            return bad(format!("「{name}」の時刻はHH:MM(00:00〜23:59)で指定してください。"));
        }
        if start == end {
            return bad(format!("「{name}」の開始時刻と終了時刻が同じです。"));
        }
        let raw = seg.get("dayOffset").cloned().unwrap_or(Value::Null);
        let off = if blank_raw(&raw) || !crosses_midnight(&start, &end) {
            None
        } else {
            match int_of(&raw) {
                Ok(n) => Some(n.clamp(-DAYOFF_LIMIT, DAYOFF_LIMIT)),
                Err(_) => return bad(format!("「{name}」の日付補正は整数（日数）で指定してください。")),
            }
        };
        cleaned.push((name, pad_hm(&start), pad_hm(&end), off));
    }
    c.execute("DELETE FROM [勤務区分マスタ] WHERE [勤務体系ID]=?", [bind(pattern_id)])?;
    for (i, (name, start, end, off)) in cleaned.iter().enumerate() {
        c.execute(
            "INSERT INTO [勤務区分マスタ] ([勤務体系ID],[名称],[開始時刻],[終了時刻],[表示順],[有効],[日付補正],[登録者ID],[更新者ID],[登録日時],[更新日時]) \
             VALUES (?,?,?,?,?,-1,?,?,?,Now(),Now())",
            params![bind(pattern_id), name, start, end, (i as i64 + 1) * 10, off, uid, uid],
        )?;
    }
    Ok(cleaned.len())
}

fn blank_raw(v: &Value) -> bool {
    v.is_null() || v.as_str() == Some("")
}

/// `POST /api/schedule/shift-pattern-master`（`{id, name, equipment, segments}`・体系と区分を1回で保存する）。
pub fn pattern_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let pid = x.get("id").cloned().unwrap_or(Value::Null);
    let equipment: Vec<String> = match x.get("equipment") {
        Some(Value::Array(a)) => a.iter().map(|v| text(Some(v))).filter(|v| !v.is_empty()).collect(),
        other => {
            let s = if other.is_some_and(truthy) { text(other) } else { String::new() };
            if s.is_empty() {
                vec![]
            } else {
                vec![s]
            }
        }
    };
    let name = text_body(&x, "name");
    let segments = x.get("segments").cloned().unwrap_or(Value::Null);
    let uid = user_id(&x);
    let r = write_in("schedule", "schedule.shift_pattern_save", &uid, |c| {
        if !segments.is_null() && !segments.is_array() {
            return bad("勤務区分の指定が不正です。");
        }
        tx(c, || {
            let (id, created) = pattern_upsert(c, &pid, &equipment, &name, &uid)?;
            let saved = match &segments {
                Value::Array(a) => json!(segment_sync(c, &id, a, &uid)?),
                _ => Value::Null,
            };
            Ok(json!({"ok": true, "id": id, "created": created, "savedSegments": saved}))
        })
    });
    reply(r, FAIL)
}

/// `POST /api/schedule/shift-pattern-master/delete`（`{id}`）。
pub fn pattern_delete_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let Some(id) = x.get("id").filter(|v| !v.is_null()).cloned() else {
        return Reply::json(400, &json!({"error": "削除対象IDがありません。"}));
    };
    let uid = user_id(&x);
    let r = write_in("schedule", "schedule.shift_pattern_delete_route", &uid, |c| {
        tx(c, || {
            if pattern_delete(c, &id, &uid)? == 0 {
                return bad("指定の勤務体系が見つかりません。");
            }
            Ok(json!({"ok": true, "id": id}))
        })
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
        ensure_all(&c).unwrap();
        c
    }

    fn count(c: &Connection, sql: &str) -> i64 {
        c.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn calendar_replaces_per_equipment_and_refuses_bad_kind() {
        let c = db();
        let e = json!([{"kind": "曜日", "weekday": 0, "active": true, "start": "08:00", "end": "17:00"}, {"kind": "特異日", "date": " 2026-08-15 ", "active": false}]);
        calendar_sync(&c, "A", &e, "u").unwrap();
        calendar_sync(&c, "B", &json!([{"kind": "曜日", "weekday": 1}]), "u").unwrap();
        assert_eq!(count(&c, "SELECT COUNT(*) FROM [稼働カレンダーマスタ] WHERE [設備名]='A'"), 2);
        assert_eq!(count(&c, "SELECT [稼働] FROM [稼働カレンダーマスタ] WHERE [区分]='特異日'"), 0);
        assert_eq!(count(&c, "SELECT [稼働] FROM [稼働カレンダーマスタ] WHERE [設備名]='B'"), 1, "active の鍵が無ければ稼働");
        calendar_sync(&c, "A", &json!([]), "u").unwrap();
        assert_eq!(count(&c, "SELECT COUNT(*) FROM [稼働カレンダーマスタ] WHERE [設備名]='A'"), 0);
        assert_eq!(count(&c, "SELECT COUNT(*) FROM [稼働カレンダーマスタ] WHERE [設備名]='B'"), 1, "ほかの設備は触らない");
        assert!(matches!(calendar_sync(&c, "A", &json!([{"kind": "週"}]), "u"), Err(Fail::Value(m)) if m.contains("曜日または特異日")));
    }

    #[test]
    fn override_upsert_clear_and_base_level() {
        let c = db();
        let (id, created) = override_upsert(&c, "A", "thickness", "厚い", "u", 1.25, "試し").unwrap();
        assert!(created);
        assert_eq!(override_upsert(&c, "A", "thickness", "厚い", "u", 1.5, "").unwrap(), (id, false));
        let (_, _) = override_upsert(&c, "A", "BASE", "無視", "u", 30.0, "").unwrap();
        assert_eq!(count(&c, "SELECT COUNT(*) FROM [負荷率上書きマスタ] WHERE [因子]='BASE' AND [水準]=''"), 1);
        override_clear(&c, "A", "thickness", "厚い", "u").unwrap();
        assert!(matches!(override_clear(&c, "A", "thickness", "厚い", "u"), Err(Fail::Value(m)) if m.contains("見つかりません")));
        assert!(override_upsert(&c, "A", "", "", "u", 1.0, "").is_err());
    }

    #[test]
    fn time_forms_and_midnight() {
        for ok in ["0:00", "07:30", "23:59", "9:05"] {
            assert!(valid_hm(ok), "{ok}");
        }
        for ng in ["24:00", "7:5", "7:60", "7", "07:300", ":30", "a:10"] {
            assert!(!valid_hm(ng), "{ng}");
        }
        assert_eq!(pad_hm("8:15"), "08:15");
        assert!(crosses_midnight("23:00", "07:00"));
        assert!(!crosses_midnight("07:00", "15:00"));
    }

    #[test]
    fn pattern_segments_offset_and_assignment() {
        let c = db();
        let (pid, created) = pattern_upsert(&c, &Value::Null, &["A".into(), "B".into()], "3交代", "u").unwrap();
        assert!(created);
        let segs = vec![
            json!({"name": "1直", "start": "7:00", "end": "15:00", "dayOffset": 3}),
            json!({"name": "3直", "start": "23:00", "end": "07:00", "dayOffset": 99}),
            json!({"name": "4直", "start": "22:00", "end": "06:00"}),
        ];
        assert_eq!(segment_sync(&c, &pid, &segs, "u").unwrap(), 3);
        let offs: Vec<Option<i64>> = {
            let mut st = c.prepare("SELECT [日付補正] FROM [勤務区分マスタ] ORDER BY [表示順]").unwrap();
            st.query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
        };
        assert_eq!(offs, vec![None, Some(7), None], "跨がなければ持たない・±7 で止める・送らなければ空");
        assert_eq!(count(&c, "SELECT COUNT(*) FROM [勤務体系設備マスタ]"), 2);
        pattern_upsert(&c, &pid, &["B".into()], "3交代改", "u").unwrap();
        assert_eq!(count(&c, "SELECT COUNT(*) FROM [勤務体系設備マスタ]"), 1, "割当は完全同期");
        assert!(
            matches!(segment_sync(&c, &pid, &[json!({"name": "a", "start": "08:00", "end": "08:00"})], "u"), Err(Fail::Value(m)) if m.contains("同じ"))
        );
        assert!(matches!(pattern_upsert(&c, &json!(999), &[], "x", "u"), Err(Fail::Value(m)) if m.contains("見つかりません")));
        assert_eq!(pattern_delete(&c, &pid, "u").unwrap(), 1);
        assert_eq!(count(&c, "SELECT COUNT(*) FROM [勤務体系設備マスタ]"), 0, "割当も消える");
    }

    #[test]
    fn legacy_single_equipment_and_flat_table_move_once() {
        let c = db();
        c.execute("INSERT INTO [勤務体系マスタ] ([適用設備],[名称],[有効]) VALUES ('旧設備','旧',-1)", []).unwrap();
        shift_legacy(&c).unwrap();
        assert_eq!(count(&c, "SELECT COUNT(*) FROM [勤務体系設備マスタ] WHERE [設備名]='旧設備'"), 1);
        assert_eq!(count(&c, "SELECT COUNT(*) FROM [勤務体系マスタ] WHERE [適用設備]<>''"), 0);
        shift_legacy(&c).unwrap();
        assert_eq!(count(&c, "SELECT COUNT(*) FROM [勤務体系設備マスタ]"), 1, "何度呼んでも同じ");
        // 旧フラット表は体系が1つも無いときだけ
        let d = Connection::open_in_memory().unwrap();
        sqlfn::register(&d).unwrap();
        d.execute(
            "CREATE TABLE [勤務形態マスタ] ([設備名] TEXT,[名称] TEXT,[開始時刻] TEXT,[終了時刻] TEXT,[表示順] INTEGER,[有効] INTEGER)",
            [],
        )
        .unwrap();
        d.execute("INSERT INTO [勤務形態マスタ] VALUES ('A','日勤','8:15','17:05',10,-1)", []).unwrap();
        ensure_all(&d).unwrap();
        assert_eq!(count(&d, "SELECT COUNT(*) FROM [勤務体系マスタ] WHERE [名称]='Aの勤務'"), 1);
        assert_eq!(count(&d, "SELECT COUNT(*) FROM [勤務区分マスタ] WHERE [開始時刻]='08:15'"), 1);
    }

    #[test]
    fn migrate_copies_only_into_empty_tables_and_keeps_pattern_ids() {
        let dir = std::env::temp_dir().join(format!("wl-cfgmig-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let snap = dir.join("s.sqlite3");
        let _ = std::fs::remove_file(&snap);
        {
            let s = Connection::open(&snap).unwrap();
            sqlfn::register(&s).unwrap();
            ensure_shift(&s).unwrap();
            ensure_calendar(&s).unwrap();
            crate::stop_master::ensure_reason(&s).unwrap();
            s.execute("INSERT INTO [勤務体系マスタ] ([勤務体系ID],[名称],[有効]) VALUES (7,'共有の体系',-1)", []).unwrap();
            s.execute(
                "INSERT INTO [勤務区分マスタ] ([勤務体系ID],[名称],[開始時刻],[終了時刻],[有効]) VALUES (7,'1直','07:00','15:00',-1)",
                [],
            )
            .unwrap();
            s.execute("INSERT INTO [稼働カレンダーマスタ] ([カレンダーID],[設備名],[区分],[曜日],[有効]) VALUES (50,'A','曜日',0,-1)", [])
                .unwrap();
            s.execute(
                "INSERT INTO [設備停止マスタ] ([停止理由ID],[設備名],[名称],[分類],[有効]) VALUES (77,'A','共有の停止','待ち',-1)",
                [],
            )
            .unwrap();
        }
        let m = db();
        let moved = migrate(&m, &snap).unwrap();
        assert_eq!(moved.get("勤務体系マスタ"), Some(&json!(1)));
        assert_eq!(moved.get("設備停止マスタ"), Some(&json!(1)));
        assert_eq!(count(&m, "SELECT [勤務体系ID] FROM [勤務体系マスタ] WHERE [名称]='共有の体系'"), 7, "体系のIDは子が指すので移す");
        assert_eq!(count(&m, "SELECT [勤務体系ID] FROM [勤務区分マスタ]"), 7);
        assert_ne!(count(&m, "SELECT [カレンダーID] FROM [稼働カレンダーマスタ]"), 50, "カレンダーのIDは振り直す");
        assert_ne!(count(&m, "SELECT [停止理由ID] FROM [設備停止マスタ] WHERE [名称]='共有の停止'"), 77);
        assert!(migrate(&m, &snap).unwrap().is_empty(), "2回目は中身がある表を触らない");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
