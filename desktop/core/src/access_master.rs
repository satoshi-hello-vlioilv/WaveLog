//! アクセス権限マスタの一覧・登録・更新・削除（§9.764・§9.787）。
//!
//! **この表を書くのも、画面へ答える一覧と「できること」もここの1か所**。
//! 約束（前の Python と同じ）:
//!   * ログインID・PC名はどちらか一方だけでもよい（両方空は断る）。同じ組み合わせ（表記ゆれは吸収）は登録で更新に倒れ、更新では 409
//!   * 区分を変えるときの門（自分の区分は自分で変えない・同格以上は与えない）とマスタ編集の上限は**登録・更新・削除で同じ判定**
//!   * 削除は物理削除でなく無効化（有効=0）・更新と登録は有効を戻す（-1）
//!   * 区分とマスタ編集の保存値は知らない綴りを既定へ寄せる（一覧も。選択欄の候補と一致しないと選択が復元されない）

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

/// 操作している端末（この表の書込は中継しないので、いつもこの端末）。
pub struct Actor {
    pub login: Value,
    pub pc: Value,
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

/// 書く操作1つ（`register`／`update`／`delete`）。断りも答えとして状態コードつきで返す。
pub fn change(c: &Connection, op: &str, actor: &Actor, x: &Map<String, Value>, uid: &str) -> Result<Done, Fail> {
    match op {
        "register" => register(c, actor, x, uid),
        "update" => update(c, actor, x, uid),
        _ => delete(c, actor, x, uid),
    }
}

// ---- 一覧と「できること」 --------------------------------------------------------------------------------------------

/// この端末ができること（§9.538）の並び（鍵・群・名前・短い名前）。**並びと群はここ1箇所**。
const CAPS: [(&str, &str, &str, &str); 11] = [
    ("master:open", "マスタ管理", "マスタ管理を開く", "マスタを開く"),
    ("master:field", "マスタ管理", "現場のマスタを保存する（測定・帳票・設備・予定）", "現場のマスタ保存"),
    ("master:admin", "マスタ管理", "管理のマスタを保存する（権限・共通設定・接続）", "管理のマスタ保存"),
    ("role:grant", "マスタ管理", "他の端末の権限区分を変える", "区分を変える"),
    ("presence:view", "接続状況", "接続状況を見る", "接続を見る"),
    ("presence:disconnect", "接続状況", "他の端末を切断する", "切断する"),
    ("measure:write", "作業", "測定の実績を登録する", "実績の登録"),
    ("schedule:write", "作業", "作業スケジュールを動かす", "予定を動かす"),
    ("field:reorder", "作業", "現場段取り（予定の並べ替え）", "現場段取り"),
    ("columns:own", "一覧の見せ方", "表示列を変える（自分の分）", "表示列（自分）"),
    ("columns:common", "一覧の見せ方", "表示列を変える（みんなの分）", "表示列（みんな）"),
];

/// 登録の1行（[`crate::access_repo::PERMISSION_COLUMNS`] の並び）から「できること」を答える。戻りは [`CAPS`] の順の `[{key,state,note}]`。
/// 判定は既存の窓口（`role_can`・`master_edit_can`・`column_edit_can`・`field_reorder_equipment_list`）を掛け合わせるだけで、ここで新しい決まりを作らない。
/// **マスタ・測定の書込は編集可能モードの端末だけ**なので、編集可否が「閲覧のみ」の端末はマスタ編集の段に関係なく書けない（現場段取りも同じ）。
fn capabilities(r: &[Value]) -> Value {
    use crate::edit_levels::{column_edit_can, master_edit_can, master_edit_effective, normalize_column_edit};
    use crate::roles::{role_can, DEVELOPER, OPERATOR, USER};
    let role = json!(crate::roles::normalize_role(&r[11]));
    let level = json!(master_edit_effective(&role, &r[12]));
    let columns = json!(normalize_column_edit(&r[13]));
    let (write, developer) = (truthy(&r[3]), role == json!(DEVELOPER));
    let can_write = |scope: &str| write && master_edit_can(&level, "write", &json!(scope));
    let places = crate::line_ops::field_reorder_equipment_list(&r[10]);
    let everywhere = places.first().is_some_and(|p| p == crate::line_ops::FIELD_REORDER_ALL);
    let state = |key: &str| -> (bool, &str) {
        match key {
            "master:open" => (master_edit_can(&level, "open", &json!("field")), ""),
            "master:field" => (can_write("field"), ""),
            "master:admin" => (can_write("admin"), ""),
            "role:grant" => {
                (can_write("admin") && role_can(&role, "role:grant", &json!(OPERATOR)), if developer { "" } else { "下位の区分だけ" })
            }
            "presence:view" => (role_can(&role, key, &json!("")), ""),
            "presence:disconnect" => {
                (role_can(&role, key, &json!(USER)), if role_can(&role, key, &json!(DEVELOPER)) { "" } else { "開発者は切断できない" })
            }
            "measure:write" => (write, ""),
            "schedule:write" => (truthy(&r[8]), ""),
            "field:reorder" => (write && truthy(&r[9]) && !places.is_empty(), if everywhere { "" } else { "対象設備だけ" }),
            "columns:own" => (column_edit_can(&columns, "own"), ""),
            _ => (column_edit_can(&columns, "common"), ""),
        }
    };
    let one = |(key, ..): &(&str, &str, &str, &str)| match state(key) {
        (false, _) => json!({"key": key, "state": "no", "note": ""}),
        (true, "") => json!({"key": key, "state": "yes", "note": ""}),
        (true, note) => json!({"key": key, "state": "limited", "note": note}),
    };
    CAPS.iter().map(one).collect()
}

/// 登録した端末の「できること」から、**できる端末の台数**を数える（見張りのタブ）。1台以下は締め出しの手前なので名指しする。
/// 登録の無い端末は数えない（どの端末が当たるかは表から分からない）。
fn watch(items: &[Value]) -> Value {
    let count = |i: usize| items.iter().filter(|it| it["caps"][i]["state"] != "no").count();
    let counts: Vec<(&str, usize)> = CAPS.iter().enumerate().map(|(i, k)| (k.0, count(i))).collect();
    let lone: Vec<&str> = counts.iter().filter(|(_, n)| *n <= 1).map(|(k, _)| *k).collect();
    json!({"counts": counts.iter().map(|(k, n)| (k.to_string(), json!(n))).collect::<Map<_, _>>(), "lone": lone})
}

/// 登録の1行 → 画面の形。可否は選択欄の字（`編集可`／`可`）で返す——真偽だと編集を開いたとき選択が復元されない。
fn item(r: &[Value]) -> Value {
    use crate::edit_levels::{master_edit_effective, normalize_column_edit, normalize_master_edit};
    let clean = |v: &Value| py_strip(&py_str_or_empty(v)).to_string();
    let word = |v: &Value, yes: &str, no: &str| if truthy(v) { yes.to_string() } else { no.to_string() };
    let role = crate::roles::normalize_role(&r[11]);
    json!({
        "id": r[0], "loginId": clean(&r[1]), "pcName": clean(&r[2]), "canEdit": word(&r[3], "編集可", "閲覧のみ"),
        "order": if truthy(&r[4]) { r[4].clone() } else { json!(0) }, "active": true,
        "updated_at": crate::list_read::iso(&r[6]), "updated_by": clean(&r[7]),
        "canSchedule": word(&r[8], "可", "不可"), "canFieldReorder": word(&r[9], "可", "不可"), "fieldReorderEquipment": clean(&r[10]),
        "role": role,
        // 保存値と効いている段の両方（区分の上限で頭打ちの行は、画面が理由を書く）
        "masterEdit": normalize_master_edit(&r[12]), "masterEditEffective": master_edit_effective(&json!(role), &r[12]),
        "columnEdit": normalize_column_edit(&r[13]), "caps": capabilities(r),
    })
}

/// 画面へ答える一覧と語彙。区分ごとに選べる段・できることの並びもここが答える（画面へ写さない）。
pub fn list(c: &Connection, created: bool) -> Value {
    use crate::edit_levels::{master_edit_options, COLUMN_LEVELS, MASTER_LEVELS};
    use crate::roles::{has_admin_in_rows, ROLES};
    let rows = crate::access_repo::permission_rows(c);
    let items: Vec<Value> = rows.iter().map(|r| item(r)).collect();
    let by_role: Map<String, Value> = ROLES.iter().map(|r| (r.to_string(), json!(master_edit_options(&json!(r))))).collect();
    let defs: Vec<Value> = CAPS.iter().map(|(k, g, l, s)| json!({"key": k, "group": g, "label": l, "short": s})).collect();
    json!({
        "ok": true, "table": TABLE, "created": created, "empty": items.is_empty(), "capWatch": watch(&items), "items": items,
        "roles": ROLES, "masterEditLevels": MASTER_LEVELS, "columnEditLevels": COLUMN_LEVELS, "masterEditByRole": by_role, "capDefs": defs,
        // まだ管理者（一般ユーザーより上位）が1人も居ないか（画面は「最初の1人はいま作れます」と書ける）
        "roleBootstrap": !has_admin_in_rows(&rows),
    })
}

// ---- 口（HTTP） ----------------------------------------------------------------------------------------------------

/// `GET /api/access-permission-master`。
pub fn list_get(_ask: &Ask) -> Reply {
    let run = || -> Result<Value, Fail> {
        let c = crate::master_http::open_master()?;
        let created = crate::master_http::ready(&c, &def(), ensure)?;
        Ok(list(&c, created))
    };
    let (status, mut body) = match run() {
        Ok(b) => (200, b),
        Err(e) => (500, json!({"error": format!("アクセス権限マスタ読込失敗: {e}")})),
    };
    body["master_path"] = json!(crate::datasource::dbs().map(|d| d.master_path.to_string_lossy().into_owned()));
    Reply::json(status, &body)
}

fn change_post(ask: &Ask, op: &str, endpoint: &str, fail: &str) -> Reply {
    let x = match crate::master_http::body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let uid = crate::master_http::user_id(&x);
    let info = crate::plan_live::names().resolve(false, &crate::plan_live::pc_candidates);
    let actor = Actor {
        login: crate::identity::current_login_id(None, &crate::plan_live::login_values),
        pc: info.get("name").cloned().unwrap_or(Value::Null),
    };
    let done = crate::master_http::write(endpoint, &uid, |c| {
        crate::master_http::tx(c, || change(c, op, &actor, &x, &uid)).map(|(status, body)| crate::master_http::Out { status, body })
    });
    crate::master_http::reply_with(done, fail)
}

/// `POST /api/access-permission-master`（登録）。
pub fn register_post(ask: &Ask) -> Reply {
    change_post(ask, "register", "masters.access_permission_master_register", "アクセス権限マスタ登録失敗")
}

/// `POST /api/access-permission-master/update`（更新）。
pub fn update_post(ask: &Ask) -> Reply {
    change_post(ask, "update", "masters.access_permission_master_update", "アクセス権限マスタ更新失敗")
}

/// `POST /api/access-permission-master/delete`（無効化）。
pub fn delete_post(ask: &Ask) -> Reply {
    change_post(ask, "delete", "masters.access_permission_master_delete", "アクセス権限マスタ削除失敗")
}
