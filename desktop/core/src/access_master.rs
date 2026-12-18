//! アクセス権限マスタを書く側（登録・更新・削除と表の用意・§9.764）。
//!
//! **この表を書くのはここの1か所**（読む側は Python・Rust のどちらでもよい）。Python の `routes/masters/access.py` の書く3つの POST
//! （`_permission_grant_error` の門まで）と `master_repo.ensure_access_permission_table` の写し。
//!
//! Flask のルートは**入口として残す**——書込ガード（切断・モード・マスタ編集の段）と、持ち主 PC へ中継されてきたときの
//! 「頼んだ端末」の名乗り（`current_login_id()`）は Python が決めるので、**頼んだ端末のログインID・PC名を口へ渡す**。
//! 約束（Python と同じ）:
//!   * ログインID・PC名はどちらか一方だけでもよい（両方空は断る）。同じ組み合わせ（表記ゆれは吸収）は登録で更新に倒れ、更新では 409
//!   * 区分を変えるときの門（自分の区分は自分で変えない・同格以上は与えない）とマスタ編集の上限は**登録・更新・削除で同じ判定**
//!   * 削除は物理削除でなく無効化（有効=0）・更新と登録は有効を戻す（-1）
//!   * 区分とマスタ編集の保存値は知らない綴りを既定へ寄せる

use crate::pyish::{py_str, py_str_or_empty, py_strip, truthy};
use crate::table_def::{Fail, TableDef};
use crate::textnorm::normalize_equipment_name;
use crate::{Ask, Reply};
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Map, Value};

const TABLE: &str = "アクセス権限マスタ";

fn def() -> TableDef {
    TableDef::new(
        TABLE,
        "権限ID",
        &[
            ("ログインID", "TEXT"),
            ("PC名", "TEXT"),
            ("編集可否", "INTEGER"),
            ("表示順", "INTEGER"),
            ("有効", "INTEGER"),
            ("スケジュール可否", "INTEGER"),
            ("現場段取り可否", "INTEGER"),
            ("現場段取り対象設備", "TEXT"),
            ("権限区分", "TEXT"),
            ("マスタ編集", "TEXT"),
            ("表示列編集", "TEXT"),
        ],
        "[表示順],[ログインID],[PC名]",
    )
    .expect("アクセス権限マスタの列")
}

/// 表を用意する（無ければ作り、在れば足りない列を足す）。作ったときだけ true。一意の索引は新しい表にだけ付く（Python と同じ）。
pub fn ensure(c: &Connection) -> Result<bool, Fail> {
    let d = def();
    if d.exists(c)? {
        d.add_missing(c)?;
        return Ok(false);
    }
    d.create(c)?;
    c.execute("CREATE UNIQUE INDEX [UX_アクセス権限マスタ] ON [アクセス権限マスタ] ([ログインID],[PC名])", [])?;
    Ok(true)
}

fn text(x: &Map<String, Value>, k: &str) -> String {
    match x.get(k) {
        None | Some(Value::Null) => String::new(),
        Some(v) => py_strip(&py_str(v)).to_string(),
    }
}

fn is(x: &Map<String, Value>, k: &str, word: &str) -> bool {
    let v = x.get(k).cloned().unwrap_or(Value::Null);
    let s = if truthy(&v) { py_str(&v) } else { String::new() };
    py_strip(&s) == word
}

/// 受けた1件ぶん（保存形）。
struct Fields {
    login: String,
    pc: String,
    can_edit: i64,
    can_schedule: i64,
    can_reorder: i64,
    reorder_equip: String,
    role: String,
    master_edit: String,
    column_edit: String,
}

fn fields(x: &Map<String, Value>) -> Fields {
    let v = |k: &str| x.get(k).cloned().unwrap_or(Value::Null);
    Fields {
        login: text(x, "loginId"),
        pc: text(x, "pcName"),
        can_edit: i64::from(is(x, "canEdit", "編集可")),
        can_schedule: i64::from(is(x, "canSchedule", "可")),
        can_reorder: i64::from(is(x, "canFieldReorder", "可")),
        reorder_equip: text(x, "fieldReorderEquipment"),
        role: crate::roles::normalize_role(&v("role")).to_string(),
        master_edit: crate::edit_levels::normalize_master_edit(&v("masterEdit")).to_string(),
        column_edit: crate::edit_levels::normalize_column_edit(&v("columnEdit")).to_string(),
    }
}

/// 頼んだ端末（中継なら依頼元・Python の `current_login_id()`／`current_pc_name()`）。
struct Actor {
    login: Value,
    pc: Value,
}

fn row_role(c: &Connection, id: &Value) -> Result<String, Fail> {
    if id.is_null() {
        return Ok(crate::roles::DEFAULT.to_string());
    }
    let mut st = c.prepare("SELECT [権限区分] FROM [アクセス権限マスタ] WHERE [権限ID]=?")?;
    let mut rows = st.query([crate::sqlfn::sql_of(id)])?;
    let stored: Value = match rows.next()? {
        Some(r) => crate::sqlfn::json_of(r.get_ref(0)?),
        None => Value::Null,
    };
    Ok(crate::roles::normalize_role(&stored).to_string())
}

/// 区分・マスタ編集を書き換えてよいか。断るなら理由、通るなら空（Python の `_permission_grant_error`）。
fn grant_error(
    c: &Connection,
    actor: &Actor,
    existing_role: &str,
    role: &str,
    master_edit: Option<&str>,
    row: (&Value, &str, &str),
) -> Result<String, Fail> {
    let (old, new) = (crate::roles::normalize_role(&json!(existing_role)), crate::roles::normalize_role(&json!(role)));
    if old != new {
        let me = crate::access_repo::permission_flags(c, &actor.login, &actor.pc);
        let (row_id, row_login, row_pc) = row;
        let (ok, why) = crate::roles::role_change_decide(
            &me,
            || crate::roles::has_admin_in_rows(&crate::access_repo::permission_rows(c)),
            (&actor.login, &actor.pc),
            &json!(old),
            &json!(new),
            (row_id, &json!(row_login), &json!(row_pc)),
        );
        if !ok {
            return Ok(why);
        }
    }
    if let Some(level) = master_edit {
        let (ok, why) = crate::edit_levels::master_edit_check(&json!(role), &json!(level));
        if !ok {
            return Ok(why);
        }
    }
    Ok(String::new())
}

/// 全部の行の（ID・ログインID・PC名）。無効の行も数える（一意の索引が見るので）。
fn identities(c: &Connection) -> Result<Vec<(Value, String, String)>, Fail> {
    let mut st = c.prepare("SELECT [権限ID],[ログインID],[PC名] FROM [アクセス権限マスタ]")?;
    let rows = st.query_map([], |r| {
        Ok((
            crate::sqlfn::json_of(r.get_ref(0)?),
            normalize_equipment_name(&crate::sqlfn::json_of(r.get_ref(1)?)),
            normalize_equipment_name(&crate::sqlfn::json_of(r.get_ref(2)?)),
        ))
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// 口の答え（状態コードと本文）。
type Done = (u16, Value);

fn refuse(status: u16, msg: &str) -> Result<Done, Fail> {
    Ok((status, json!({ "error": msg })))
}

fn register(c: &Connection, actor: &Actor, x: &Map<String, Value>, uid: &str) -> Result<Done, Fail> {
    let f = fields(x);
    if f.login.is_empty() && f.pc.is_empty() {
        return refuse(400, "ログインIDまたはPC名の少なくとも一方を入力してください。");
    }
    ensure(c)?;
    let (tl, tp) = (normalize_equipment_name(&json!(f.login)), normalize_equipment_name(&json!(f.pc)));
    let existing = identities(c)?.into_iter().find(|r| r.1 == tl && r.2 == tp).map(|r| r.0);
    let existing_role = match &existing {
        Some(id) => row_role(c, id)?,
        None => crate::roles::DEFAULT.to_string(),
    };
    let none = Value::Null;
    let why = grant_error(c, actor, &existing_role, &f.role, Some(&f.master_edit), (existing.as_ref().unwrap_or(&none), &f.login, &f.pc))?;
    if !why.is_empty() {
        return refuse(403, &why);
    }
    let registered = existing.is_none();
    match &existing {
        Some(id) => {
            c.execute(
                "UPDATE [アクセス権限マスタ] SET [編集可否]=?,[スケジュール可否]=?,[現場段取り可否]=?,[現場段取り対象設備]=?,[権限区分]=?,[マスタ編集]=?,[表示列編集]=?,[有効]=-1,[更新者ID]=?,[更新日時]=Now() WHERE [権限ID]=?",
                params_from_iter([
                    Value::from(f.can_edit),
                    Value::from(f.can_schedule),
                    Value::from(f.can_reorder),
                    Value::from(f.reorder_equip.clone()),
                    Value::from(f.role.clone()),
                    Value::from(f.master_edit.clone()),
                    Value::from(f.column_edit.clone()),
                    Value::from(uid),
                    id.clone(),
                ]
                .iter()
                .map(crate::sqlfn::sql_of)),
            )?;
        }
        None => {
            let maximum: Option<i64> = c.query_row("SELECT Max([表示順]) FROM [アクセス権限マスタ]", [], |r| r.get(0))?;
            let order = maximum.unwrap_or(0) + 10;
            c.execute(
                "INSERT INTO [アクセス権限マスタ] ([ログインID],[PC名],[編集可否],[スケジュール可否],[現場段取り可否],[現場段取り対象設備],[権限区分],[マスタ編集],[表示列編集],[表示順],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,?,?,?,?,?,?,-1,?,?,Now(),Now())",
                params_from_iter([
                    Value::from(f.login.clone()),
                    Value::from(f.pc.clone()),
                    Value::from(f.can_edit),
                    Value::from(f.can_schedule),
                    Value::from(f.can_reorder),
                    Value::from(f.reorder_equip.clone()),
                    Value::from(f.role.clone()),
                    Value::from(f.master_edit.clone()),
                    Value::from(f.column_edit.clone()),
                    Value::from(order),
                    Value::from(uid),
                    Value::from(uid),
                ]
                .iter()
                .map(crate::sqlfn::sql_of)),
            )?;
        }
    }
    let message = if registered {
        "アクセス権限マスタへ新規登録しました。"
    } else {
        "登録済みの組み合わせを更新しました。"
    };
    Ok((200, json!({"ok": true, "loginId": f.login, "pcName": f.pc, "registered": registered, "updated_by": uid, "message": message})))
}

fn update(c: &Connection, actor: &Actor, x: &Map<String, Value>, uid: &str) -> Result<Done, Fail> {
    let f = fields(x);
    let aid = x.get("id").cloned().unwrap_or(Value::Null);
    if aid.is_null() {
        return refuse(400, "更新対象IDがありません。");
    }
    if f.login.is_empty() && f.pc.is_empty() {
        return refuse(400, "ログインIDまたはPC名の少なくとも一方を入力してください。");
    }
    ensure(c)?;
    let (tl, tp) = (normalize_equipment_name(&json!(f.login)), normalize_equipment_name(&json!(f.pc)));
    let same_id = |id: &Value| py_str(id) == py_str(&aid);
    if identities(c)?.iter().any(|r| r.1 == tl && r.2 == tp && !same_id(&r.0)) {
        return refuse(409, "同じログインID・PC名の組み合わせが既に存在するため変更できません。");
    }
    let existing_role = row_role(c, &aid)?;
    let why = grant_error(c, actor, &existing_role, &f.role, Some(&f.master_edit), (&aid, &f.login, &f.pc))?;
    if !why.is_empty() {
        return refuse(403, &why);
    }
    c.execute(
        "UPDATE [アクセス権限マスタ] SET [ログインID]=?,[PC名]=?,[編集可否]=?,[スケジュール可否]=?,[現場段取り可否]=?,[現場段取り対象設備]=?,[権限区分]=?,[マスタ編集]=?,[表示列編集]=?,[有効]=-1,[更新者ID]=?,[更新日時]=Now() WHERE [権限ID]=?",
        params_from_iter([
            Value::from(f.login.clone()),
            Value::from(f.pc.clone()),
            Value::from(f.can_edit),
            Value::from(f.can_schedule),
            Value::from(f.can_reorder),
            Value::from(f.reorder_equip.clone()),
            Value::from(f.role.clone()),
            Value::from(f.master_edit.clone()),
            Value::from(f.column_edit.clone()),
            Value::from(uid),
            aid.clone(),
        ]
        .iter()
        .map(crate::sqlfn::sql_of)),
    )?;
    Ok((
        200,
        json!({"ok": true, "id": aid, "loginId": f.login, "pcName": f.pc, "updated_by": uid, "message": "アクセス権限を更新しました。"}),
    ))
}

fn delete(c: &Connection, actor: &Actor, x: &Map<String, Value>, uid: &str) -> Result<Done, Fail> {
    let aid = x.get("id").cloned().unwrap_or(Value::Null);
    if aid.is_null() {
        return refuse(400, "削除対象IDがありません。");
    }
    ensure(c)?;
    // 消すことも区分の変更（行が消えれば、その端末は既定の区分へ戻る）——登録・更新と同じ門を通す。
    let existing_role = row_role(c, &aid)?;
    let why = grant_error(c, actor, &existing_role, crate::roles::DEFAULT, None, (&aid, "", ""))?;
    if !why.is_empty() {
        return refuse(403, &why);
    }
    c.execute(
        "UPDATE [アクセス権限マスタ] SET [有効]=0,[更新者ID]=?,[更新日時]=Now() WHERE [権限ID]=?",
        params_from_iter([Value::from(uid), aid.clone()].iter().map(crate::sqlfn::sql_of)),
    )?;
    Ok((200, json!({"ok": true, "id": aid, "updated_by": uid})))
}

/// Python が呼ぶ口（`/__core/access/permission`）。`op`＝`ensure`／`register`／`update`／`delete`。
/// 頼んだ端末は `actor_login`・`actor_pc`（中継なら依頼元・Python が決める）、書いた人は `uid`、受けた本文は `x`。
/// 戻りは `{"ok":true,"result":{"status":…,"body":…}}`（断りも口としては成功・状態コードは `status`）。
pub fn op_post(ask: &Ask) -> Reply {
    let x = match crate::master_http::body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let path = match x.get("path").filter(|v| truthy(v)) {
        Some(p) => std::path::PathBuf::from(py_str(p)),
        None => match crate::datasource::dbs().map(|d| d.master_path.clone()) {
            Some(p) => p,
            None => return crate::error_reply(503, "unavailable", "マスタの置き場がまだ決まっていません。"),
        },
    };
    let op = py_str_or_empty(x.get("op").unwrap_or(&Value::Null));
    let actor =
        Actor { login: x.get("actor_login").cloned().unwrap_or(Value::Null), pc: x.get("actor_pc").cloned().unwrap_or(Value::Null) };
    let uid = py_str_or_empty(x.get("uid").unwrap_or(&Value::Null));
    let empty = Map::new();
    let args = x.get("x").and_then(Value::as_object).unwrap_or(&empty);
    let run = || -> Result<Value, Fail> {
        let c = Connection::open(&path)?;
        c.busy_timeout(std::time::Duration::from_secs(10))?;
        crate::sqlfn::register(&c)?;
        crate::master_http::tx(&c, || match op.as_str() {
            "ensure" => ensure(&c).map(|made| json!({"ok": true, "created": made})),
            "register" | "update" | "delete" => {
                let done = match op.as_str() {
                    "register" => register(&c, &actor, args, &uid),
                    "update" => update(&c, &actor, args, &uid),
                    _ => delete(&c, &actor, args, &uid),
                }?;
                Ok(json!({"ok": true, "result": {"status": done.0, "body": done.1}}))
            }
            other => Err(Fail::Value(format!("操作が分かりません: {other}"))),
        })
    };
    match run() {
        Ok(v) => Reply::json(200, &v),
        Err(Fail::Value(m)) => Reply::json(400, &json!({"ok": false, "error": m})),
        Err(e) => Reply::json(500, &json!({"ok": false, "error": e.to_string()})),
    }
}
