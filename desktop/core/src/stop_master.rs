//! 設備停止まわりの3表（設備停止マスタ＝停止内容・設備停止分類マスタ・設備停止サブカテゴリマスタ＝内訳）を書く側
//! （P4 の5つ目の群・§9.750）。
//!
//! **この3表を書くのはここの1か所**（読む側は Python・Rust のどちらでもよい）。Python の `schedule_repo` の
//! `stop_reason_*`・`stop_category_*`・`stop_sub_*`・`ensure_stop_*_table` と、`routes/schedule.py`・`routes/masters/stop_detail.py` の
//! 書く10の POST の写し。**4表（挿入条件＝[`crate::stop_rules`]を含む）は複製・削除・分類の自動登録で互いを書き合う**ので、
//! 1つの塊として移した。
//!
//! 約束（Python と同じ）:
//!   * 停止内容は (対象設備, 名称) が自然キー。対象設備は「A」「A,B」「*」の書式で、**重なる対象設備に同じ名称を作らない**
//!   * 分類は全設備共通。停止内容を登録すると**分類も自動で登録**する。表を**作るときだけ**既定の4分類と使用中の分類を入れる
//!   * 内訳は (停止理由ID, 親, 名称) が自然キー・**深さは2段まで**・親なしは`0`・既定の印は兄弟のうち1つだけ
//!   * 削除は論理削除（`[有効]=0`）。内訳は**子も一緒に**消す
//!   * 表は**ここだけが作る**（Python の読み手は表が無ければ空として読む）

use crate::master_http::{blank, body_of, int_of, reply, tx, user_id, write, write_in};
use crate::pyish::{py_str_or_empty, truthy};
use crate::table_def::Fail;
use crate::textnorm::normalize_equipment_name;
use crate::{Ask, Reply};
use rusqlite::types::Value as Sql;
use rusqlite::{params, Connection};
use serde_json::{json, Map, Value};

pub const REASON: &str = "設備停止マスタ";
pub const CATEGORY: &str = "設備停止分類マスタ";
pub const SUB: &str = "設備停止サブカテゴリマスタ";
/// 初回作成時に入れる分類。**Python の`STOP_CATEGORY_SEEDS`と同じ**（`tests/test_stopmaster.py`が見張る）。
const CATEGORY_SEEDS: [&str; 4] = ["保全", "段取り", "待ち", "突発"];
const ALL: &str = "*";
const SUB_INDEX: &str = "UX_設備停止サブカテゴリマスタ_名称";
const FAIL: &str = "";

fn bad<T>(m: impl Into<String>) -> Result<T, Fail> {
    Err(Fail::Value(m.into()))
}

fn trim(s: &str) -> &str {
    crate::pyish::py_strip(s)
}

/// SQLite の値を JSON へ（`NULL`は`null`）。
fn cell(r: &rusqlite::Row, i: usize) -> rusqlite::Result<Value> {
    Ok(crate::sqlfn::json_of(r.get_ref(i)?))
}

/// 画面から来た値を SQLite へ束ねる（Python が`execute`へそのまま渡す値と同じ）。
fn bind(v: &Value) -> Sql {
    match v {
        Value::Null => Sql::Null,
        Value::Bool(b) => Sql::Integer(*b as i64),
        Value::Number(n) => n.as_i64().map(Sql::Integer).unwrap_or_else(|| Sql::Real(n.as_f64().unwrap_or(0.0))),
        Value::String(s) => Sql::Text(s.clone()),
        other => Sql::Text(other.to_string()),
    }
}

/// `True if x is None else bool(x)`（有効の列）。
fn active(v: &Value) -> bool {
    v.is_null() || truthy(v)
}

fn text_of(v: &Value) -> String {
    trim(&py_str_or_empty(v)).to_string()
}

// ---- 対象設備（§9.81）。書式を知っているのはここだけ -----------------------------------------------------------------

/// 保存文字列を設備名の並びへ。`*`は`["*"]`。
pub fn equipment_list(stored: &str) -> Vec<String> {
    let s = trim(stored);
    if s.is_empty() {
        return Vec::new();
    }
    if s == ALL {
        return vec![ALL.to_string()];
    }
    s.replace('、', ",").split(',').map(|p| trim(p).to_string()).filter(|p| !p.is_empty()).collect()
}

/// 入力（文字列 or 設備名の並び）を保存用の1列へ。表記ゆれの重複を落とし、`*`が1つでもあれば`*`。
pub fn equipment_text(items: &[String]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for x in items {
        let name = trim(x);
        if name.is_empty() {
            continue;
        }
        if name == ALL {
            return ALL.to_string();
        }
        let key = normalize_equipment_name(&Value::String(name.to_string()));
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        out.push(name.to_string());
    }
    out.join(",")
}

fn names_set(v: &[String]) -> Vec<String> {
    let mut s: Vec<String> = v.iter().map(|x| normalize_equipment_name(&Value::String(x.clone()))).collect();
    s.sort();
    s.dedup();
    s
}

/// 2つの対象設備が1台でも重なるか（`*`はすべてと重なる）。
pub fn overlaps(a: &str, b: &str) -> bool {
    let (ia, ib) = (equipment_list(a), equipment_list(b));
    if ia.is_empty() || ib.is_empty() {
        return false;
    }
    if ia[0] == ALL || ib[0] == ALL {
        return true;
    }
    let sa = names_set(&ia);
    names_set(&ib).iter().any(|x| sa.contains(x))
}

/// 対象設備が同じ集合か（表記ゆれは吸収・並び順は問わない）。
pub fn same_set(a: &str, b: &str) -> bool {
    names_set(&equipment_list(a)) == names_set(&equipment_list(b))
}

/// 人が読む形（エラー文言用）。
pub fn equipment_label(stored: &str) -> String {
    let items = equipment_list(stored);
    if items.is_empty() {
        return "(未設定)".into();
    }
    if items[0] == ALL {
        return "すべての設備".into();
    }
    items.join(" / ")
}

/// 保存する連携機能の鍵（知らない鍵は空へ倒す）。
pub fn link_key(v: &Value) -> String {
    let s = text_of(v);
    if s == "bladeset" {
        s
    } else {
        String::new()
    }
}

// ---- 表を作る ---------------------------------------------------------------------------------------------------------

fn add_column(c: &Connection, table: &str, name: &str, ty: &str) -> Result<(), Fail> {
    if crate::master::columns(c, table)?.iter().any(|h| h == name) {
        return Ok(());
    }
    match c.execute(&format!("ALTER TABLE [{table}] ADD COLUMN [{name}] {ty}"), []) {
        Ok(_) => Ok(()),
        // 別の端末が今まさに足したとき
        Err(e) if e.to_string().to_lowercase().contains("duplicate column name") => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// 設備停止マスタ（停止内容）。無ければ作り、在れば連携機能の列を足す。
pub fn ensure_reason(c: &Connection) -> Result<(), Fail> {
    if !crate::master::has_table(c, REASON)? {
        c.execute(
            "CREATE TABLE [設備停止マスタ] ([停止理由ID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [分類] TEXT, [名称] TEXT, \
             [標準所要分] REAL, [色キー] TEXT, [連携機能] TEXT, [表示順] INTEGER, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, \
             [登録日時] DATETIME, [更新日時] DATETIME)",
            [],
        )?;
        c.execute("CREATE UNIQUE INDEX [UX_設備停止マスタ_名称] ON [設備停止マスタ] ([設備名],[名称])", [])?;
        return Ok(());
    }
    add_column(c, REASON, "連携機能", "TEXT")
}

/// 設備停止分類マスタ。**作るときだけ**既定の分類と、既に停止内容で使われている分類を入れる。
pub fn ensure_category(c: &Connection) -> Result<(), Fail> {
    if crate::master::has_table(c, CATEGORY)? {
        return Ok(());
    }
    c.execute(
        "CREATE TABLE [設備停止分類マスタ] ([分類ID] INTEGER PRIMARY KEY AUTOINCREMENT, [名称] TEXT, [色キー] TEXT, [表示順] INTEGER, \
         [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)",
        [],
    )?;
    c.execute("CREATE UNIQUE INDEX [UX_設備停止分類マスタ_名称] ON [設備停止分類マスタ] ([名称])", [])?;
    let mut seen: Vec<String> = CATEGORY_SEEDS.iter().map(|s| s.to_string()).collect();
    // 使われている分類を取り込む（空で作ると、既存データの分類が選択肢から消える）。取れなくても続ける（分類は手で足せる）。
    if crate::master::has_table(c, REASON).unwrap_or(false) {
        if let Ok(mut st) = c.prepare("SELECT DISTINCT [分類] FROM [設備停止マスタ]") {
            if let Ok(rows) = st.query_map([], |r| cell(r, 0)) {
                for v in rows.flatten() {
                    let v = text_of(&v);
                    if !v.is_empty() && !seen.contains(&v) {
                        seen.push(v);
                    }
                }
            }
        }
    }
    for (i, name) in seen.iter().enumerate() {
        c.execute(
            "INSERT INTO [設備停止分類マスタ] ([名称],[色キー],[表示順],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) \
             VALUES (?,?,?,-1,?,?,Now(),Now())",
            params![name, "", (i as i64 + 1) * 10, "migrate:seed", "migrate:seed"],
        )?;
    }
    Ok(())
}

/// 設備停止サブカテゴリマスタ（内訳）。在る表には足した列を足し、NULL の親を0へ寄せ、古い索引を張り替える。
pub fn ensure_sub(c: &Connection) -> Result<(), Fail> {
    if !crate::master::has_table(c, SUB)? {
        c.execute(
            "CREATE TABLE [設備停止サブカテゴリマスタ] ([サブカテゴリID] INTEGER PRIMARY KEY AUTOINCREMENT, [停止理由ID] INTEGER, \
             [親サブカテゴリID] INTEGER, [名称] TEXT, [標準所要分] REAL, [表示順] INTEGER, [有効] INTEGER, [既定] INTEGER, \
             [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)",
            [],
        )?;
        c.execute(
            &format!("CREATE UNIQUE INDEX [{SUB_INDEX}] ON [設備停止サブカテゴリマスタ] ([停止理由ID],[親サブカテゴリID],[名称])"),
            [],
        )?;
        return Ok(());
    }
    add_column(c, SUB, "親サブカテゴリID", "INTEGER")?;
    add_column(c, SUB, "既定", "INTEGER")?;
    // 足した列の NULL は0（親なし）へ。NULL のままだと自然キーの照合も UNIQUE も効かない。
    c.execute("UPDATE [設備停止サブカテゴリマスタ] SET [親サブカテゴリID]=0 WHERE [親サブカテゴリID] IS NULL", [])?;
    // 古い索引（親を含まない）は張り替える（索引は導出物・行は触らない）。張り替えられなくても続ける（重複の見張りが緩むだけ）。
    let cols: Vec<String> = (|| -> rusqlite::Result<Vec<String>> {
        let mut st = c.prepare(&format!("PRAGMA index_info([{SUB_INDEX}])"))?;
        let v = st.query_map([], |r| r.get::<_, String>(2))?.collect::<Result<Vec<_>, _>>()?;
        Ok(v)
    })()
    .unwrap_or_default();
    if !cols.is_empty() && !cols.iter().any(|x| x == "親サブカテゴリID") {
        let _ = c.execute(&format!("DROP INDEX [{SUB_INDEX}]"), []);
        let _ = c.execute(
            &format!("CREATE UNIQUE INDEX [{SUB_INDEX}] ON [設備停止サブカテゴリマスタ] ([停止理由ID],[親サブカテゴリID],[名称])"),
            [],
        );
    }
    Ok(())
}

/// 3表を用意する（Python の`ensure_config_master_tables`のうち設備停止のぶん）。分類は停止内容の後（既存の分類を取り込むため）。
pub fn ensure_all(c: &Connection) -> Result<(), Fail> {
    ensure_reason(c)?;
    ensure_category(c)?;
    ensure_sub(c)
}

// ---- 分類 -----------------------------------------------------------------------------------------------------------

/// 登録・改名。名称が自然キー。`id`があればその行の改名。戻り値は（行ID・新しく作ったか）。
pub fn category_upsert(c: &Connection, name: &str, uid: &str, color_key: &str, id: Option<i64>) -> Result<(i64, bool), Fail> {
    ensure_category(c)?;
    let name = trim(name);
    if name.is_empty() {
        return bad("分類名を入力してください。");
    }
    let mut st = c.prepare("SELECT [分類ID],[名称] FROM [設備停止分類マスタ]")?;
    let rows: Vec<(i64, String)> = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, text_of(&cell(r, 1)?))))?.collect::<Result<_, _>>()?;
    drop(st);
    let same = rows.iter().find(|r| r.1 == name).map(|r| r.0);
    if let Some(id) = id {
        if same.is_some_and(|s| s != id) {
            return bad(format!("分類「{name}」は既に登録されています。"));
        }
        let n = c.execute(
            "UPDATE [設備停止分類マスタ] SET [名称]=?,[色キー]=?,[有効]=-1,[更新者ID]=?,[更新日時]=Now() WHERE [分類ID]=?",
            params![name, color_key, uid, id],
        )?;
        if n == 0 {
            return bad("指定の分類が見つかりません。");
        }
        return Ok((id, false));
    }
    if let Some(s) = same {
        // 既にある（無効化されていたものも）。有効へ戻すだけで新しい行は作らない。
        c.execute(
            "UPDATE [設備停止分類マスタ] SET [色キー]=?,[有効]=-1,[更新者ID]=?,[更新日時]=Now() WHERE [分類ID]=?",
            params![color_key, uid, s],
        )?;
        return Ok((s, false));
    }
    let order: i64 = c.query_row("SELECT Max([表示順]) FROM [設備停止分類マスタ]", [], |r| r.get::<_, Option<i64>>(0))?.unwrap_or(0) + 10;
    c.execute(
        "INSERT INTO [設備停止分類マスタ] ([名称],[色キー],[表示順],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,-1,?,?,Now(),Now())",
        params![name, color_key, order, uid, uid],
    )?;
    Ok((c.last_insert_rowid(), true))
}

/// 論理削除。消した行数。
pub fn category_delete(c: &Connection, id: &Value, uid: &str) -> Result<usize, Fail> {
    ensure_category(c)?;
    Ok(c.execute("UPDATE [設備停止分類マスタ] SET [有効]=0,[更新者ID]=?,[更新日時]=Now() WHERE [分類ID]=?", params![uid, bind(id)])?)
}

/// この分類を使っている停止内容の行数（削除前の確認用）。分類が無ければ`None`。
pub fn category_usage(c: &Connection, id: &Value) -> Result<Option<(String, i64)>, Fail> {
    ensure_category(c)?;
    let name: Option<Value> =
        c.query_row("SELECT [名称] FROM [設備停止分類マスタ] WHERE [分類ID]=?", params![bind(id)], |r| cell(r, 0)).ok();
    let Some(name) = name else { return Ok(None) };
    let name = text_of(&name);
    if !crate::master::has_table(c, REASON)? {
        return Ok(Some((name, 0)));
    }
    let mut st = c.prepare("SELECT [分類],[有効] FROM [設備停止マスタ]")?;
    let rows = st.query_map([], |r| Ok((cell(r, 0)?, cell(r, 1)?)))?;
    let mut n = 0;
    for r in rows {
        let (cat, act) = r?;
        if active(&act) && text_of(&cat) == name {
            n += 1;
        }
    }
    Ok(Some((name, n)))
}

// ---- 停止内容 -------------------------------------------------------------------------------------------------------

/// 停止内容の登録・更新。戻り値は（行ID・新しく作ったか）。`equipment`は文字列でも並びでもよい。
#[allow(clippy::too_many_arguments)]
pub fn reason_upsert(
    c: &Connection,
    equipment: &Value,
    name: &str,
    uid: &str,
    category: &str,
    minutes: &Value,
    color_key: &str,
    id: Option<i64>,
    link: Option<&Value>,
) -> Result<(i64, bool), Fail> {
    ensure_reason(c)?;
    let items: Vec<String> = match equipment {
        Value::Array(a) => a.iter().map(py_str_or_empty).collect(),
        other => equipment_list(&py_str_or_empty(other)),
    };
    let equipment = equipment_text(&items);
    let name = trim(name);
    if equipment.is_empty() {
        return bad("対象設備を選んでください。");
    }
    if name.is_empty() {
        return bad("名称を入力してください。");
    }
    // 分類は設備停止分類マスタへ自動で登録する（空欄は登録しない）。
    let category = trim(category).to_string();
    if !trim(&category).is_empty() {
        category_upsert(c, &category, uid, "", None)?;
    }
    let mut st = c.prepare("SELECT [停止理由ID],[設備名],[名称],[有効] FROM [設備停止マスタ]")?;
    let rows: Vec<(i64, String, String, Value)> = st
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, text_of(&cell(r, 1)?), text_of(&cell(r, 2)?), cell(r, 3)?)))?
        .collect::<Result<_, _>>()?;
    drop(st);
    if let Some(t) = id {
        if !rows.iter().any(|r| r.0 == t) {
            return bad("指定の設備停止理由が見つかりません。");
        }
    }
    let same_name: Vec<&(i64, String, String, Value)> = rows.iter().filter(|r| r.2 == name).collect();
    let mut target = id;
    if target.is_none() {
        // 自然キーの照合は無効化済みの行も対象（削除は論理削除で、同じ（対象設備,名称）の登録し直しは元の行を戻す）
        target = same_name.iter().find(|r| same_set(&r.1, &equipment)).map(|r| r.0);
    }
    if let Some(r) = same_name.iter().find(|r| Some(r.0) != target && active(&r.3) && overlaps(&r.1, &equipment)) {
        return bad(format!("「{name}」は {} に登録済みです。対象設備が重ならないようにしてください。", equipment_label(&r.1)));
    }
    // 連携機能は渡されたときだけ書く（§9.212 ②）
    let link = link.map(link_key);
    if let Some(t) = target {
        let mut sets = String::from("[設備名]=?,[分類]=?,[名称]=?,[標準所要分]=?,[色キー]=?");
        let mut args: Vec<Sql> = vec![
            Sql::Text(equipment.clone()),
            Sql::Text(category.clone()),
            Sql::Text(name.to_string()),
            bind(minutes),
            Sql::Text(color_key.to_string()),
        ];
        if let Some(l) = &link {
            sets.push_str(",[連携機能]=?");
            args.push(Sql::Text(l.clone()));
        }
        args.push(Sql::Text(uid.to_string()));
        args.push(Sql::Integer(t));
        c.execute(
            &format!("UPDATE [設備停止マスタ] SET {sets},[有効]=-1,[更新者ID]=?,[更新日時]=Now() WHERE [停止理由ID]=?"),
            rusqlite::params_from_iter(args),
        )?;
        return Ok((t, false));
    }
    let order: i64 = c.query_row("SELECT Max([表示順]) FROM [設備停止マスタ]", [], |r| r.get::<_, Option<i64>>(0))?.unwrap_or(0) + 10;
    c.execute(
        "INSERT INTO [設備停止マスタ] ([設備名],[分類],[名称],[標準所要分],[色キー],[連携機能],[表示順],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) \
         VALUES (?,?,?,?,?,?,?,-1,?,?,Now(),Now())",
        params![equipment, category, name, bind(minutes), color_key, link.unwrap_or_default(), order, uid, uid],
    )?;
    Ok((c.last_insert_rowid(), true))
}

/// 論理削除。消した行数。
pub fn reason_delete(c: &Connection, id: &Value, uid: &str) -> Result<usize, Fail> {
    ensure_reason(c)?;
    Ok(c.execute("UPDATE [設備停止マスタ] SET [有効]=0,[更新者ID]=?,[更新日時]=Now() WHERE [停止理由ID]=?", params![uid, bind(id)])?)
}

/// 複製先の名前（`名称（写し）`・埋まっていれば`名称（写し2）`…）。使われているかは無効化済みの行も数える。
pub fn reason_copy_name(c: &Connection, equipment: &str, name: &str) -> Result<String, Fail> {
    ensure_reason(c)?;
    let base = trim(name);
    let mut st = c.prepare("SELECT [設備名],[名称] FROM [設備停止マスタ]")?;
    let used: Vec<String> = st
        .query_map([], |r| Ok((text_of(&cell(r, 0)?), text_of(&cell(r, 1)?))))?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|(eq, _)| overlaps(eq, equipment))
        .map(|(_, nm)| nm)
        .collect();
    for i in 1..100 {
        let cand = if i == 1 { format!("{base}（写し）") } else { format!("{base}（写し{i}）") };
        if !used.contains(&cand) {
            return Ok(cand);
        }
    }
    bad(format!("「{base}」の写しが多すぎます。使っていない写しを消してください。"))
}

/// 内訳の1行（読む）。
struct SubRow {
    id: i64,
    name: String,
    minutes: Value,
    parent: i64,
    default: bool,
}

fn sub_rows(c: &Connection, reason: Option<i64>) -> Result<Vec<SubRow>, Fail> {
    ensure_sub(c)?;
    let mut st = c.prepare(
        "SELECT [サブカテゴリID],[停止理由ID],[名称],[標準所要分],[有効],[親サブカテゴリID],[既定] FROM [設備停止サブカテゴリマスタ] ORDER BY [停止理由ID],[表示順],[名称]",
    )?;
    let raw = st
        .query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, cell(r, 1)?, text_of(&cell(r, 2)?), cell(r, 3)?, cell(r, 4)?, cell(r, 5)?, cell(r, 6)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let num = |v: &Value| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)).unwrap_or(0);
    let rows: Vec<SubRow> = raw
        .into_iter()
        .filter(|r| active(&r.4) && reason.is_none_or(|t| num(&r.1) == t))
        .map(|r| SubRow { id: r.0, name: r.2, minutes: r.3, parent: num(&r.5), default: truthy(&r.6) })
        .collect();
    // 親を先に、その直後へ子を並べる。親を失った子も落とさない（見えないと消せない）
    let mut out: Vec<SubRow> = Vec::new();
    let (top, kids): (Vec<_>, Vec<_>) = rows.into_iter().partition(|r| r.parent == 0);
    let mut kids: Vec<Option<SubRow>> = kids.into_iter().map(Some).collect();
    for t in top {
        let tid = t.id;
        out.push(t);
        for k in kids.iter_mut() {
            if k.as_ref().is_some_and(|k| k.parent == tid) {
                out.extend(k.take());
            }
        }
    }
    out.extend(kids.into_iter().flatten());
    Ok(out)
}

/// 複製元の1行（停止理由ID・対象設備・分類・名称・標準所要分・色キー・連携機能・有効）。
type Src = (i64, String, String, String, Value, String, Value, Value);

/// 停止内容を1件まるごと写す（分類・標準所要分・色キー・連携機能＋内訳の木＋挿入条件）。対象設備は写さない。
pub fn reason_duplicate(c: &Connection, id: &Value, uid: &str, name: Option<&str>) -> Result<Value, Fail> {
    ensure_reason(c)?;
    let src: Option<Src> = c
        .query_row(
            "SELECT [停止理由ID],[設備名],[分類],[名称],[標準所要分],[色キー],[連携機能],[有効] FROM [設備停止マスタ] WHERE [停止理由ID]=?",
            params![bind(id)],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    text_of(&cell(r, 1)?),
                    text_of(&cell(r, 2)?),
                    text_of(&cell(r, 3)?),
                    cell(r, 4)?,
                    text_of(&cell(r, 5)?),
                    cell(r, 6)?,
                    cell(r, 7)?,
                ))
            },
        )
        .ok();
    let Some(src) = src else { return bad("複製元の設備停止が見つかりません。") };
    if !active(&src.7) {
        return bad("消された設備停止は複製できません。");
    }
    let want = match name {
        Some(n) if !n.is_empty() => n.to_string(),
        _ => reason_copy_name(c, &src.1, &src.3)?,
    };
    let (new_id, created) = reason_upsert(c, &Value::String(src.1.clone()), &want, uid, &src.2, &src.4, &src.5, None, Some(&src.6))?;
    if !created {
        // 既にある行を書き換えてしまった＝名前が重なっている。黙って上書きしない
        return bad(format!("「{want}」は既に登録されています。別の名前を指定してください。"));
    }
    // 内訳の木を写す。1段目を先に作り、その新しい ID を親にして2段目を作る
    let mut idmap: Vec<(i64, i64)> = Vec::new();
    let mut subs = 0;
    for r in sub_rows(c, Some(src.0))? {
        if r.parent != 0 && !idmap.iter().any(|m| m.0 == r.parent) {
            continue; // 親を写せていない子は置いていく
        }
        let parent = if r.parent != 0 { idmap.iter().find(|m| m.0 == r.parent).map(|m| m.1).unwrap_or(0) } else { 0 };
        let (gid, _) =
            sub_upsert(c, &json!(new_id), &Value::String(r.name.clone()), uid, &r.minutes, None, &json!(parent), Some(r.default))?;
        if r.parent == 0 {
            idmap.push((r.id, gid));
        }
        subs += 1;
    }
    // 挿入の条件も「持っているもの全部」のうち
    crate::stop_rules::copy(c, src.0, new_id, uid)?;
    Ok(json!({"id": new_id, "name": want, "subs": subs}))
}

// ---- 内訳 -----------------------------------------------------------------------------------------------------------

fn set_default(c: &Connection, pid: i64, parent: i64, sub_id: i64, is_default: Option<bool>, uid: &str) -> Result<(), Fail> {
    let Some(flag) = is_default else { return Ok(()) };
    if flag {
        c.execute(
            "UPDATE [設備停止サブカテゴリマスタ] SET [既定]=0,[更新者ID]=?,[更新日時]=Now() WHERE [停止理由ID]=? AND [親サブカテゴリID]=? AND [サブカテゴリID]<>?",
            params![uid, pid, parent, sub_id],
        )?;
        c.execute(
            "UPDATE [設備停止サブカテゴリマスタ] SET [既定]=-1,[更新者ID]=?,[更新日時]=Now() WHERE [サブカテゴリID]=?",
            params![uid, sub_id],
        )?;
    } else {
        c.execute(
            "UPDATE [設備停止サブカテゴリマスタ] SET [既定]=0,[更新者ID]=?,[更新日時]=Now() WHERE [サブカテゴリID]=?",
            params![uid, sub_id],
        )?;
    }
    Ok(())
}

/// 内訳の登録・改名。照合は ①IDが来ていればその行 ②(停止理由ID,親,名称)の自然キー ③新規。`is_default`の`None`は触らない。
#[allow(clippy::too_many_arguments)]
pub fn sub_upsert(
    c: &Connection,
    reason_id: &Value,
    name: &Value,
    uid: &str,
    minutes: &Value,
    sub_id: Option<i64>,
    parent_sub_id: &Value,
    is_default: Option<bool>,
) -> Result<(i64, bool), Fail> {
    ensure_sub(c)?;
    ensure_reason(c)?;
    let name = text_of(name);
    if name.is_empty() {
        return bad("サブカテゴリ名を入力してください。");
    }
    let pid = if blank(Some(reason_id)) { None } else { Some(int_of(reason_id).map_err(Fail::Value)?) };
    let Some(pid) = pid else { return bad("どの設備停止の内訳かを選んでください。") };
    let exists: bool =
        c.query_row("SELECT COUNT(*) FROM [設備停止マスタ] WHERE [停止理由ID]=?", params![pid], |r| r.get::<_, i64>(0))? > 0;
    if !exists {
        return bad("指定の設備停止が見つかりません。");
    }
    let mut st = c.prepare("SELECT [サブカテゴリID],[停止理由ID],[名称],[親サブカテゴリID] FROM [設備停止サブカテゴリマスタ]")?;
    let num = |v: &Value| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)).unwrap_or(0);
    let rows: Vec<(i64, i64, String, i64)> = st
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, num(&cell(r, 1)?), text_of(&cell(r, 2)?), num(&cell(r, 3)?))))?
        .collect::<Result<_, _>>()?;
    drop(st);
    let mut target = sub_id;
    if let Some(t) = target {
        if !rows.iter().any(|r| r.0 == t) {
            return bad("指定のサブカテゴリが見つかりません。");
        }
    }
    let parent_given = !trim(&py_str_or_empty(parent_sub_id)).is_empty();
    let parent = if parent_given { int_of(parent_sub_id).map_err(Fail::Value)? } else { 0 };
    if parent != 0 {
        let Some(up) = rows.iter().find(|r| r.0 == parent) else { return bad("親の内訳が見つかりません。") };
        if up.1 != pid {
            return bad("親の内訳は別の設備停止のものです。");
        }
        if up.3 != 0 {
            return bad("内訳の階層は2段までです（内訳の内訳を、さらに分けることはできません）。");
        }
        if target == Some(parent) {
            return bad("自分自身を親にはできません。");
        }
    } else if target.is_some_and(|t| rows.iter().any(|r| r.3 == t)) && parent_given {
        // 子を持つ行は1段目のまま。子ごと動かす操作は用意していない
        return bad("内訳の内訳を持つ行は、ほかの内訳の下へ移せません。");
    }
    // 無効化済みの行も照合の対象（削除は論理削除なので、同じ名前を登録し直したら元の行が戻る）
    let same = rows.iter().find(|r| r.1 == pid && r.3 == parent && r.2 == name).map(|r| r.0);
    if target.is_none() {
        target = same;
    }
    if let (Some(t), Some(s)) = (target, same) {
        if s != t {
            return bad(format!("「{name}」はこの場所に既に登録されています。"));
        }
    }
    if let Some(t) = target {
        c.execute(
            "UPDATE [設備停止サブカテゴリマスタ] SET [停止理由ID]=?,[親サブカテゴリID]=?,[名称]=?,[標準所要分]=?,[有効]=-1,[更新者ID]=?,[更新日時]=Now() WHERE [サブカテゴリID]=?",
            params![pid, parent, name, bind(minutes), uid, t],
        )?;
        set_default(c, pid, parent, t, is_default, uid)?;
        return Ok((t, false));
    }
    // 表示順はその親の中での最大+10
    let order: i64 = c
        .query_row(
            "SELECT Max([表示順]) FROM [設備停止サブカテゴリマスタ] WHERE [停止理由ID]=? AND [親サブカテゴリID]=?",
            params![pid, parent],
            |r| r.get::<_, Option<i64>>(0),
        )?
        .unwrap_or(0)
        + 10;
    c.execute(
        "INSERT INTO [設備停止サブカテゴリマスタ] ([停止理由ID],[親サブカテゴリID],[名称],[標準所要分],[表示順],[有効],[既定],[登録者ID],[更新者ID],[登録日時],[更新日時]) \
         VALUES (?,?,?,?,?,-1,0,?,?,Now(),Now())",
        params![pid, parent, name, bind(minutes), order, uid, uid],
    )?;
    let new_id = c.last_insert_rowid();
    set_default(c, pid, parent, new_id, is_default, uid)?;
    Ok((new_id, true))
}

/// 内訳を消す（子も一緒に・論理削除）。消した行数。
pub fn sub_delete(c: &Connection, id: &Value, uid: &str) -> Result<usize, Fail> {
    ensure_sub(c)?;
    let b = bind(id);
    Ok(c.execute(
        "UPDATE [設備停止サブカテゴリマスタ] SET [有効]=0,[更新者ID]=?,[更新日時]=Now() WHERE [サブカテゴリID]=? OR [親サブカテゴリID]=?",
        params![uid, b, b],
    )?)
}

// ---- 口（POST）-------------------------------------------------------------------------------------------------------

fn text_body(x: &Map<String, Value>, k: &str) -> String {
    // `body(spec)`の str: 前後の空白を落とす（無い・null は空）
    x.get(k).filter(|v| !v.is_null()).map(|v| trim(&crate::pyish::py_str(v)).to_string()).unwrap_or_default()
}

fn raw_text(x: &Map<String, Value>, k: &str) -> String {
    // `str(x.get(k) or '')`
    x.get(k).map(py_str_or_empty).unwrap_or_default()
}

fn opt_id(v: Option<&Value>) -> Result<Option<i64>, Fail> {
    match v {
        Some(v) if !blank(Some(v)) => Ok(Some(int_of(v).map_err(Fail::Value)?)),
        _ => Ok(None),
    }
}

fn category_save(ask: &Ask, endpoint: &str, need_id: bool) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if need_id && blank(x.get("id")) {
        return Reply::json(400, &json!({"error": "更新対象IDがありません。"}));
    }
    let uid = user_id(&x);
    let (name, color) = (text_body(&x, "name"), raw_text(&x, "colorKey"));
    let r = write_in("schedule", endpoint, &uid, |c| {
        let id = opt_id(x.get("id"))?;
        tx(c, || category_upsert(c, &name, &uid, &color, id)).map(|(id, created)| json!({"ok": true, "id": id, "created": created}))
    });
    reply(r, FAIL)
}

pub fn category_register_post(ask: &Ask) -> Reply {
    category_save(ask, "schedule.stop_category_register", false)
}

pub fn category_update_post(ask: &Ask) -> Reply {
    category_save(ask, "schedule.stop_category_update", true)
}

/// `POST /api/schedule/stop-category-master/delete`。使用中は件数を示して断り、`force`で再送されたときだけ消す。
pub fn category_delete_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let Some(cid) = x.get("id").filter(|v| !v.is_null()).cloned() else {
        return Reply::json(400, &json!({"error": "削除対象IDがありません。"}));
    };
    let force = x.get("force").map(|v| crate::flags::flag_of(v, crate::flags::OFF_WORDS).unwrap_or(false)).unwrap_or(false);
    let uid = user_id(&x);
    let r = write_in("schedule", "schedule.stop_category_delete", &uid, |c| {
        tx(c, || {
            let Some((name, used)) = category_usage(c, &cid)? else { return bad("指定の分類が見つかりません。") };
            // 使用中は件数を示して断る（何も書かない）。印は外で 409 へ直す
            if used > 0 && !force {
                return Ok(json!({"__inUse": true, "name": name, "stopReasonRows": used}));
            }
            if category_delete(c, &cid, &uid)? == 0 {
                return bad("指定の分類が見つかりません。");
            }
            Ok(json!({"ok": true, "id": cid, "name": name, "stopReasonRows": used}))
        })
    });
    if let Ok(w) = &r {
        if let Ok(v) = &w.value {
            if v.get("__inUse").is_some() {
                let (name, used) = (v["name"].as_str().unwrap_or(""), v["stopReasonRows"].as_i64().unwrap_or(0));
                return Reply::json(
                    409,
                    &json!({"error": format!("分類「{name}」は設備停止マスタの{used}件で使用中です。"), "code": "stop_category_in_use",
                            "references": {"name": name, "stopReasonRows": used}}),
                );
            }
        }
    }
    reply(r, FAIL)
}

fn reason_save(ask: &Ask, endpoint: &str, need_id: bool) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if need_id && (x.get("id").is_none_or(|v| v.is_null()) || trim(&crate::pyish::py_str(x.get("id").unwrap_or(&Value::Null))).is_empty()) {
        return Reply::json(400, &json!({"error": "更新対象IDがありません。"}));
    }
    let uid = user_id(&x);
    let equipment = match x.get("equipment") {
        Some(Value::Array(a)) => Value::Array(a.clone()),
        other => Value::String(trim(&other.map(py_str_or_empty).unwrap_or_default()).to_string()),
    };
    let name = text_body(&x, "name");
    let (category, color) = (raw_text(&x, "category"), raw_text(&x, "colorKey"));
    let minutes = x.get("standardMinutes").cloned().unwrap_or(Value::Null);
    let link = x.get("linkKey").filter(|v| !v.is_null()).cloned();
    let r = write_in("schedule", endpoint, &uid, |c| {
        let id = if need_id { opt_id(x.get("id"))? } else { None };
        tx(c, || reason_upsert(c, &equipment, &name, &uid, &category, &minutes, &color, id, link.as_ref()))
            .map(|(id, created)| json!({"ok": true, "id": id, "created": created}))
    });
    reply(r, FAIL)
}

pub fn reason_register_post(ask: &Ask) -> Reply {
    reason_save(ask, "schedule.stop_reason_register", false)
}

pub fn reason_update_post(ask: &Ask) -> Reply {
    reason_save(ask, "schedule.stop_reason_update", true)
}

pub fn reason_delete_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let Some(sid) = x.get("id").filter(|v| !v.is_null()).cloned() else {
        return Reply::json(400, &json!({"error": "削除対象IDがありません。"}));
    };
    let uid = user_id(&x);
    let r = write_in("schedule", "schedule.stop_reason_delete", &uid, |c| {
        if tx(c, || reason_delete(c, &sid, &uid))? == 0 {
            return bad("指定の設備停止理由が見つかりません。");
        }
        Ok(json!({"ok": true, "id": sid}))
    });
    reply(r, FAIL)
}

/// `POST /api/schedule/stop-reason-master/duplicate`（`masters`の口）。
pub fn reason_duplicate_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if blank(x.get("id")) {
        return Reply::json(400, &json!({"error": "複製元のIDがありません。"}));
    }
    let uid = user_id(&x);
    let id = x["id"].clone();
    let name = trim(&raw_text(&x, "name")).to_string();
    let r = write("masters.stop_reason_duplicate_route", &uid, |c| {
        tx(c, || {
            let mut out = reason_duplicate(c, &id, &uid, if name.is_empty() { None } else { Some(&name) })?;
            out["ok"] = json!(true);
            Ok(out)
        })
    });
    reply(r, FAIL)
}

fn sub_save(ask: &Ask, endpoint: &str, need_id: bool) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if need_id && blank(x.get("id")) {
        return Reply::json(400, &json!({"error": "更新対象IDがありません。"}));
    }
    let uid = user_id(&x);
    let g = |k: &str| x.get(k).cloned().unwrap_or(Value::Null);
    // 鍵が来ていないときは`None`＝触らない（§9.212 ②）。来ていれば呼び名・真偽・数を真偽へ
    let is_default = x.get("isDefault").map(|v| crate::flags::flag_of(v, crate::flags::OFF_WORDS)).unwrap_or(None);
    let r = write(endpoint, &uid, |c| {
        let id = if need_id { opt_id(x.get("id"))? } else { None };
        tx(c, || {
            sub_upsert(
                c,
                &g("stopReasonId"),
                &Value::String(text_body(&x, "name")),
                &uid,
                &g("standardMinutes"),
                id,
                &g("parentSubId"),
                is_default,
            )
        })
        .map(|(id, created)| json!({"ok": true, "id": id, "created": created}))
    });
    reply(r, FAIL)
}

pub fn sub_register_post(ask: &Ask) -> Reply {
    sub_save(ask, "masters.stop_sub_register", false)
}

pub fn sub_update_post(ask: &Ask) -> Reply {
    sub_save(ask, "masters.stop_sub_update", true)
}

pub fn sub_delete_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let Some(sid) = x.get("id").filter(|v| !v.is_null()).cloned() else {
        return Reply::json(400, &json!({"error": "削除対象IDがありません。"}));
    };
    let uid = user_id(&x);
    let r = write("masters.stop_sub_delete_route", &uid, |c| {
        if tx(c, || sub_delete(c, &sid, &uid))? == 0 {
            return bad("指定のサブカテゴリが見つかりません。");
        }
        Ok(json!({"ok": true, "id": sid}))
    });
    reply(r, FAIL)
}

// ---- 共有 DB からの一度きりの引き継ぎ（Python の`migrate_config_masters_from_shared`が呼ぶ）------------------------------------

/// 引き継ぐ表。**Python の`CONFIG_MASTER_TABLES`のうち、ここが持つ2つ**。主キーは移さず、master 側で振り直す。
const MIGRATED: [(&str, &str); 2] = [(REASON, "停止理由ID"), (CATEGORY, "分類ID")];

/// 3表を用意し、共有の写し（`snapshot`）にだけ残っている行を master へ複製する（master 側に既に行がある表は触らない）。
/// 戻り値は表ごとの複製した行数。
pub fn migrate(master: &Connection, snapshot: &std::path::Path) -> Result<Map<String, Value>, Fail> {
    ensure_all(master)?;
    let src = Connection::open_with_flags(snapshot, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut moved = Map::new();
    for (table, pk) in MIGRATED {
        if !crate::master::has_table(&src, table)? {
            continue;
        }
        let have: i64 = master.query_row(&format!("SELECT COUNT(*) FROM [{table}]"), [], |r| r.get(0))?;
        if have > 0 {
            continue; // 既に中身がある（移行済みか手入力済み）
        }
        let master_cols = crate::master::columns(master, table)?;
        let src_cols = crate::master::columns(&src, table)?;
        let usable: Vec<&String> = src_cols.iter().filter(|c| master_cols.contains(c) && c.as_str() != pk).collect();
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
    Ok(moved)
}

/// 口 `POST /__core/stop/migrate`（`{snapshot}`）。答え: `{ok:true, moved:{表: 行数}}`。
/// 呼ぶのは Python の移行だけ（書込サイクルの外・Python が直に master へ書いていたのと同じ）。
pub fn migrate_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let Some(snapshot) = x.get("snapshot").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
        return Reply::json(400, &json!({"error": "共有の写しの場所がありません。"}));
    };
    let Some(path) = crate::datasource::dbs().map(|d| d.master_path.clone()) else {
        return crate::error_reply(503, "unavailable", "マスタの置き場がまだ決まっていません。");
    };
    let run = || -> Result<Map<String, Value>, Fail> {
        let c = Connection::open(&path)?;
        c.busy_timeout(std::time::Duration::from_secs(10))?;
        crate::sqlfn::register(&c)?;
        tx(&c, || migrate(&c, std::path::Path::new(snapshot)))
    };
    match run() {
        Ok(moved) => Reply::json(200, &json!({"ok": true, "moved": moved})),
        Err(e) => Reply::json(500, &json!({"error": e.to_string()})),
    }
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

    fn reason(c: &Connection, eq: &str, name: &str) -> i64 {
        reason_upsert(c, &json!(eq), name, "u", "待ち", &json!(60), "", None, None).unwrap().0
    }

    fn sub(c: &Connection, rid: i64, name: &str, parent: i64) -> Result<(i64, bool), Fail> {
        sub_upsert(c, &json!(rid), &json!(name), "u", &Value::Null, None, &json!(parent), None)
    }

    #[test]
    fn category_seeds_only_when_creating_and_pick_up_used_names() {
        let c = db();
        ensure_reason(&c).unwrap();
        c.execute("INSERT INTO [設備停止マスタ] ([設備名],[名称],[分類],[有効]) VALUES ('A','x','特別',-1)", []).unwrap();
        ensure_category(&c).unwrap();
        let n: i64 = c.query_row("SELECT COUNT(*) FROM [設備停止分類マスタ]", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 5, "既定4つ＋使われている分類");
        c.execute("DELETE FROM [設備停止分類マスタ]", []).unwrap();
        ensure_category(&c).unwrap();
        let n: i64 = c.query_row("SELECT COUNT(*) FROM [設備停止分類マスタ]", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0, "全部消しても種は戻らない");
    }

    #[test]
    fn reason_registers_category_and_revives_after_delete() {
        let c = db();
        ensure_all(&c).unwrap();
        let (id, created) = reason_upsert(&c, &json!("A"), "刃組待ち", "u", "新分類", &json!(60), "", None, None).unwrap();
        assert!(created);
        let n: i64 = c.query_row("SELECT COUNT(*) FROM [設備停止分類マスタ] WHERE [名称]='新分類'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1, "分類を自動で足す");
        assert_eq!(reason_delete(&c, &json!(id), "u").unwrap(), 1);
        let (again, created) = reason_upsert(&c, &json!("A"), "刃組待ち", "u", "新分類", &json!(60), "", None, None).unwrap();
        assert_eq!((again, created), (id, false), "入れ直すと元の行が戻る");
    }

    #[test]
    fn sub_tree_rules() {
        let c = db();
        let a = reason(&c, "A", "刃組待ち");
        let b = reason(&c, "A", "段取り待ち");
        let (ring, _) = sub(&c, a, "ゴムリング", 0).unwrap();
        let (k, _) = sub(&c, a, "交換", ring).unwrap();
        assert_eq!(sub(&c, a, "交換", ring).unwrap(), (k, false), "同じ親・同じ名前は同じ行");
        assert!(matches!(sub(&c, a, "さらに", k), Err(Fail::Value(m)) if m.contains("2段")));
        assert!(matches!(sub(&c, b, "よそ", ring), Err(Fail::Value(m)) if m.contains("別の設備停止")));
        assert!(matches!(sub(&c, 999, "x", 0), Err(Fail::Value(m)) if m.contains("見つかりません")));
        assert!(matches!(sub(&c, a, " ", 0), Err(Fail::Value(m)) if m.contains("サブカテゴリ名")));
        // 親を消すと子も消える
        assert_eq!(sub_delete(&c, &json!(ring), "u").unwrap(), 2, "親と子の2行");
        let live: i64 = c.query_row("SELECT COUNT(*) FROM [設備停止サブカテゴリマスタ] WHERE [有効]<>0", [], |r| r.get(0)).unwrap();
        assert_eq!(live, 0);
    }

    #[test]
    fn default_mark_is_one_per_sibling_group() {
        let c = db();
        let a = reason(&c, "A", "刃組待ち");
        let (x, _) = sub(&c, a, "x", 0).unwrap();
        let (y, _) = sub(&c, a, "y", 0).unwrap();
        let on = |id: i64| -> i64 {
            c.query_row("SELECT COALESCE([既定],0) FROM [設備停止サブカテゴリマスタ] WHERE [サブカテゴリID]=?", [id], |r| r.get(0)).unwrap()
        };
        sub_upsert(&c, &json!(a), &json!("x"), "u", &Value::Null, Some(x), &json!(0), Some(true)).unwrap();
        sub_upsert(&c, &json!(a), &json!("y"), "u", &Value::Null, Some(y), &json!(0), Some(true)).unwrap();
        assert_eq!((on(x) != 0, on(y) != 0), (false, true), "立てると兄弟は降りる");
        // 送らない鍵（None）は触らない
        sub_upsert(&c, &json!(a), &json!("y2"), "u", &Value::Null, Some(y), &json!(0), None).unwrap();
        assert!(on(y) != 0);
    }

    #[test]
    fn duplicate_copies_sub_tree_with_new_name() {
        let c = db();
        let a = reason(&c, "A", "刃組待ち");
        let (ring, _) = sub(&c, a, "ゴムリング", 0).unwrap();
        sub(&c, a, "交換", ring).unwrap();
        let out = reason_duplicate(&c, &json!(a), "u", None).unwrap();
        let nid = out["id"].as_i64().unwrap();
        assert_ne!(nid, a);
        let rows = sub_rows(&c, Some(nid)).unwrap();
        assert_eq!(rows.len(), 2, "内訳の木も写す");
        assert!(reason_duplicate(&c, &json!(99999), "u", None).is_err());
    }

    #[test]
    fn category_in_use_is_counted_and_blank_name_refused() {
        let c = db();
        ensure_all(&c).unwrap();
        let (cid, _) = category_upsert(&c, "回帰", "u", "", None).unwrap();
        reason_upsert(&c, &json!("A"), "x", "u", "回帰", &Value::Null, "", None, None).unwrap();
        let (name, used) = category_usage(&c, &json!(cid)).unwrap().unwrap();
        assert_eq!((name.as_str(), used), ("回帰", 1));
        assert!(category_upsert(&c, "  ", "u", "", None).is_err());
    }

    #[test]
    fn migrate_copies_rows_only_into_empty_tables_and_renumbers() {
        let dir = std::env::temp_dir().join(format!("wl-stopmig-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let snap = dir.join("s.sqlite3");
        let _ = std::fs::remove_file(&snap);
        {
            let s = Connection::open(&snap).unwrap();
            ensure_reason(&s).unwrap();
            s.execute(
                "INSERT INTO [設備停止マスタ] ([停止理由ID],[設備名],[名称],[分類],[有効]) VALUES (77,'A','共有の停止','待ち',-1)",
                [],
            )
            .unwrap();
        }
        let m = db();
        let moved = migrate(&m, &snap).unwrap();
        assert_eq!(moved.get("設備停止マスタ"), Some(&json!(1)));
        let id: i64 = m.query_row("SELECT [停止理由ID] FROM [設備停止マスタ] WHERE [名称]='共有の停止'", [], |r| r.get(0)).unwrap();
        assert_ne!(id, 77, "主キーは振り直す");
        // 2回目は中身がある表を触らない
        assert!(migrate(&m, &snap).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
