//! 選択肢リンクマスタ（選択肢のまとまり同士の親子・1段だけ）を書く側（P4 の最初の群・§9.746）。
//!
//! **この表を書くのはここの1か所**（読む側は Python・Rust のどちらでもよい）。Python の `operation_repo.choice_link_upsert`・
//! `choice_link_delete`・`routes/masters/choice_link.py` の書く3つの POST の写しで、土台の3つ（[`crate::table_def`]・
//! [`crate::master_write`]・[`crate::master_guard`]・§9.742〜§9.745）を初めて使う。
//!
//! 約束（Python と同じ）:
//!   * リンクは**子で一意**（1つの子に親は1つ）
//!   * 親子は**1段だけ**（あるまとまりが親と子を兼ねられない）。断るときは**どのリンクを外せばよいか**まで言う
//!   * 親と子は**実在する選択肢のまとまり**（`操業データ選択肢マスタ`）。無ければ断る
//!   * リンクを外しても**値の`[親の値]`は消さない**
//!   * 表は**ここだけが作る**（Python の読み手は表が無ければ空として読む）。選択肢の表の初期値は Python が作る（読む画面を開けば作る）

use crate::table_def::Fail;
use crate::{error_reply, sqlfn, Ask, Reply};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};

const TABLE: &str = "選択肢リンクマスタ";
const CHOICES: &str = "操業データ選択肢マスタ";

/// 表を作る（無ければ）。列・索引は Python の `ensure_choice_link_table` と同じ。
pub fn ensure(c: &Connection) -> Result<(), Fail> {
    if crate::master::has_table(c, TABLE)? {
        return Ok(());
    }
    c.execute(
        "CREATE TABLE [選択肢リンクマスタ] ([リンクID] INTEGER PRIMARY KEY AUTOINCREMENT, \
         [親まとまり] TEXT, [子まとまり] TEXT, [説明] TEXT, [有効] INTEGER, \
         [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)",
        [],
    )?;
    // 子で一意——1つの子に親は1つ。
    c.execute("CREATE UNIQUE INDEX [UX_選択肢リンクマスタ_子] ON [選択肢リンクマスタ] ([子まとまり])", [])?;
    Ok(())
}

/// 親子の1本。
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub id: i64,
    pub parent: String,
    pub child: String,
}

/// 親子の一覧（親・子が空の行は無いものとして飛ばす。無効の行は `include_disabled` のときだけ）。表が無ければ空。
pub fn links(c: &Connection, include_disabled: bool) -> Result<Vec<Link>, Fail> {
    if !crate::master::has_table(c, TABLE)? {
        return Ok(Vec::new());
    }
    let mut st =
        c.prepare("SELECT [リンクID],[親まとまり],[子まとまり],[有効] FROM [選択肢リンクマスタ] ORDER BY [親まとまり],[子まとまり]")?;
    let rows = st.query_map([], |r| {
        let text = |i: usize| -> rusqlite::Result<String> {
            Ok(match r.get_ref(i)? {
                rusqlite::types::ValueRef::Text(t) => String::from_utf8_lossy(t).trim().to_string(),
                rusqlite::types::ValueRef::Null => String::new(),
                other => crate::sqlfn::json_of(other).to_string().trim_matches('"').trim().to_string(),
            })
        };
        let on: Option<i64> = r.get(3)?;
        Ok((r.get::<_, i64>(0)?, text(1)?, text(2)?, on.is_none_or(|n| n != 0)))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, parent, child, on) = row?;
        if (!on && !include_disabled) || parent.is_empty() || child.is_empty() {
            continue;
        }
        out.push(Link { id, parent, child });
    }
    Ok(out)
}

/// 選択肢のまとまりの名前（無効の行も数える・前後の空白を除く）。表が無ければ `None`（呼ぶ側が言う）。
pub fn names(c: &Connection) -> Result<Option<std::collections::BTreeSet<String>>, Fail> {
    if !crate::master::has_table(c, CHOICES)? {
        return Ok(None);
    }
    let mut st = c.prepare("SELECT [選択肢名] FROM [操業データ選択肢マスタ]")?;
    let rows = st.query_map([], |r| {
        Ok(match r.get_ref(0)? {
            rusqlite::types::ValueRef::Text(t) => String::from_utf8_lossy(t).trim().to_string(),
            _ => String::new(),
        })
    })?;
    let mut set = std::collections::BTreeSet::new();
    for n in rows {
        let n = n?;
        if !n.is_empty() {
            set.insert(n);
        }
    }
    Ok(Some(set))
}

fn refuse<T>(text: String) -> Result<T, Fail> {
    Err(Fail::Value(text))
}

/// 親子を1本張る（`link_id` があればその行を直す・無ければ子で探す）。戻り値は行の ID。
/// `note`・`enabled` は渡したときだけ書く（`note` が `None` なら説明は今のまま）。
pub fn upsert(
    c: &Connection,
    parent: &str,
    child: &str,
    uid: &str,
    note: Option<&str>,
    enabled: Option<bool>,
    link_id: Option<i64>,
) -> Result<i64, Fail> {
    ensure(c)?;
    let (p, ch) = (parent.trim(), child.trim());
    if p.is_empty() || ch.is_empty() {
        return refuse("親と子のまとまりを両方選んでください。".into());
    }
    if p == ch {
        return refuse("同じまとまりを親と子にはできません（自分で自分を絞ることになります）。".into());
    }
    let Some(names) = names(c)? else {
        return refuse("選択肢のまとまりがまだありません（マスタ管理 > 測定と記録 > 選択肢の値 を一度開いてください）。".into());
    };
    for n in [p, ch] {
        if !names.contains(n) {
            return refuse(format!("「{n}」という選択肢のまとまりがありません（マスタ管理 > 測定と記録 > 選択肢の値 で作ってください）。"));
        }
    }
    // 1段だけ（利用者の指示）。理由は名指しで書く——「できません」だけではどのリンクを外せばよいのか分からない。
    for link in links(c, true)? {
        if Some(link.id) == link_id {
            continue;
        }
        if link.child == p {
            return refuse(format!(
                "「{p}」はすでに「{}」の子です。親子は1段だけなので、親にはできません（先に「{} → {p}」を外してください）。",
                link.parent, link.parent
            ));
        }
        if link.parent == ch {
            return refuse(format!(
                "「{ch}」はすでに「{}」の親です。親子は1段だけなので、子にはできません（先に「{ch} → {}」を外してください）。",
                link.child, link.child
            ));
        }
    }
    let hit: Option<i64> = match link_id {
        Some(id) => c.query_row("SELECT [リンクID] FROM [選択肢リンクマスタ] WHERE [リンクID]=?", [id], |r| r.get(0)).optional()?,
        None => c.query_row("SELECT [リンクID] FROM [選択肢リンクマスタ] WHERE [子まとまり]=?", [ch], |r| r.get(0)).optional()?,
    };
    let on: i64 = if enabled == Some(false) { 0 } else { -1 };
    if let Some(id) = hit {
        match note {
            Some(n) => c.execute(
                "UPDATE [選択肢リンクマスタ] SET [親まとまり]=?,[子まとまり]=?,[説明]=?,[有効]=?,[更新者ID]=?,[更新日時]=Now() WHERE [リンクID]=?",
                params![p, ch, n, on, uid, id],
            )?,
            None => c.execute(
                "UPDATE [選択肢リンクマスタ] SET [親まとまり]=?,[子まとまり]=?,[有効]=?,[更新者ID]=?,[更新日時]=Now() WHERE [リンクID]=?",
                params![p, ch, on, uid, id],
            )?,
        };
        return Ok(id);
    }
    c.execute(
        "INSERT INTO [選択肢リンクマスタ] ([親まとまり],[子まとまり],[説明],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) \
         VALUES (?,?,?,?,?,?,Now(),Now())",
        params![p, ch, note.unwrap_or(""), on, uid, uid],
    )?;
    Ok(c.query_row("SELECT [リンクID] FROM [選択肢リンクマスタ] WHERE [子まとまり]=?", [ch], |r| r.get(0))?)
}

/// リンクを外す。**値の`[親の値]`は消さない**（また繋げば続きから使える）。
pub fn delete(c: &Connection, link_id: i64) -> Result<(), Fail> {
    ensure(c)?;
    c.execute("DELETE FROM [選択肢リンクマスタ] WHERE [リンクID]=?", [link_id])?;
    Ok(())
}

// ---- HTTP の口（Python の `routes/masters/choice_link.py` の書く3つ） ------------------------------

const SAVE_FAIL: &str = "選択肢リンクマスタの保存に失敗しました";
const DELETE_FAIL: &str = "選択肢リンクマスタの削除に失敗しました";

fn body_of(ask: &Ask) -> Result<Map<String, Value>, Reply> {
    match serde_json::from_slice::<Value>(ask.body) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(Value::Null) => Ok(Map::new()),
        _ => Err(error_reply(400, "bad_request", "本文が JSON の辞書ではありません。")),
    }
}

/// 更新者（本文の指定 → この端末のログイン ID・Python の `request_user_id`）。
fn user_id(x: &Map<String, Value>) -> String {
    for k in ["user_id", "userId", "updated_by", "更新者ID"] {
        let v = x.get(k).map(crate::pyish::py_str_or_empty).unwrap_or_default();
        let v = v.trim();
        if !v.is_empty() {
            return v.chars().take(50).collect();
        }
    }
    let login = crate::identity::current_login_id(None, &crate::plan_live::login_values);
    crate::pyish::py_str_or_empty(&login).chars().take(50).collect()
}

fn int_of(v: &Value) -> Result<i64, String> {
    match v {
        Value::Number(n) => n.as_i64().ok_or_else(|| format!("invalid literal for int() with base 10: '{n}'")),
        Value::String(s) => s.trim().parse::<i64>().map_err(|_| format!("invalid literal for int() with base 10: '{s}'")),
        other => Err(format!("int() argument must be a string or a number, not '{}'", crate::pyish::py_str_or_empty(other))),
    }
}

fn blank(v: Option<&Value>) -> bool {
    matches!(v, None | Some(Value::Null)) || v.is_some_and(|v| v.as_str() == Some(""))
}

/// 書込の結果。画面へ知らせる字（共有へ書き出せなかったとき）は`notice`で運ぶ。
struct Wrote<T> {
    value: Result<T, Fail>,
    notice: String,
}

/// ガード → 書込サイクル → マスタを開いて書く。断りは Python の `_guard_write` と同じ形（403）。
fn write<T>(endpoint: &str, uid: &str, f: impl FnOnce(&Connection) -> Result<T, Fail>) -> Result<Wrote<T>, Reply> {
    if let Some(d) = crate::master_guard::live("POST", "masters", endpoint) {
        let mut v = json!({"error": d.error});
        if !d.revoked.is_null() {
            v["revoked"] = d.revoked;
        }
        return Err(Reply::json(d.status, &v));
    }
    let login = crate::pyish::py_str_or_empty(&crate::identity::current_login_id(None, &crate::plan_live::login_values));
    let info = crate::plan_live::names().resolve(false, &crate::plan_live::pc_candidates);
    let pc = crate::pyish::py_str_or_empty(info.get("name").unwrap_or(&Value::Null));
    let Some(path) = crate::datasource::dbs().map(|d| d.master_path.clone()) else {
        return Err(error_reply(503, "unavailable", "マスタの置き場がまだ決まっていません。"));
    };
    let run = || -> Result<T, Fail> {
        let c = Connection::open(&path)?;
        c.busy_timeout(std::time::Duration::from_secs(10))?;
        sqlfn::register(&c)?;
        f(&c)
    };
    match crate::master_write::run(&login, &pc, uid, run) {
        Ok(done) => Ok(Wrote { value: done.value, notice: done.notice }),
        // 他の端末が更新中・共有を読めない（Python の `MasterLockHeld` は 409・`MasterShareUnavailable` は 503）
        Err(e @ crate::master_cycle::Fail::Held { .. }) => Err(Reply::json(409, &json!({"error": e.to_string()}))),
        Err(e) => Err(Reply::json(503, &json!({"error": e.to_string()}))),
    }
}

/// 書込の結果を Python と同じ形で答える（`ValueError` は 400・ほかは 500・成功は 200）。
fn reply(r: Result<Wrote<Value>, Reply>, fail: &str) -> Reply {
    let w = match r {
        Err(denied) => return denied,
        Ok(w) => w,
    };
    let mut out = match w.value {
        Ok(v) => Reply::json(200, &v),
        Err(Fail::Value(m)) => Reply::json(400, &json!({"error": m})),
        Err(e) => Reply::json(500, &json!({"error": format!("{fail}: {e}")})),
    };
    if !w.notice.is_empty() {
        out.headers.push(("X-WL-Master-Notice".into(), crate::statics::percent_quote(&w.notice)));
    }
    out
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
    let text = |k: &str| x.get(k).map(crate::pyish::py_str_or_empty).unwrap_or_default();
    let enabled = crate::flags::flag_of(&crate::flags::text_or(&x, "enabled"), crate::flags::OFF_WORDS);
    let note = match x.get("note") {
        None | Some(Value::Null) => None,
        Some(v) => Some(crate::pyish::py_str_or_empty(v)),
    };
    let id = if blank(x.get("id")) { Ok(None) } else { int_of(&x["id"]).map(Some) };
    let r = match id {
        Err(m) => return Reply::json(400, &json!({"error": m})),
        Ok(id) => write(endpoint, &uid, |c| {
            upsert(c, &text("parent"), &text("child"), &uid, note.as_deref(), enabled, id)
                .map(|id| json!({"ok": true, "id": id, "message": "親子を保存しました。"}))
        }),
    };
    reply(r, SAVE_FAIL)
}

/// `POST /api/choice-link-master`（登録）。
pub fn register_post(ask: &Ask) -> Reply {
    save(ask, "masters.choice_link_register", false)
}

/// `POST /api/choice-link-master/update`（更新対象の ID が要る）。
pub fn update_post(ask: &Ask) -> Reply {
    save(ask, "masters.choice_link_update", true)
}

/// `POST /api/choice-link-master/delete`。
pub fn delete_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if blank(x.get("id")) {
        return Reply::json(400, &json!({"error": "削除対象IDがありません。"}));
    }
    let uid = user_id(&x);
    let id = match int_of(&x["id"]) {
        Ok(id) => id,
        Err(m) => return Reply::json(500, &json!({"error": format!("{DELETE_FAIL}: {m}")})),
    };
    let r = write("masters.choice_link_delete_route", &uid, |c| {
        delete(c, id).map(|_| json!({"ok": true, "message": "親子を外しました（値に入れた「親の値」は残しています）。"}))
    });
    reply(r, DELETE_FAIL)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        sqlfn::register(&c).unwrap();
        c.execute("CREATE TABLE [操業データ選択肢マスタ] ([選択肢ID] INTEGER PRIMARY KEY AUTOINCREMENT, [選択肢名] TEXT, [値] TEXT)", [])
            .unwrap();
        for n in ["親A", "子B", "孫C", " 余白 "] {
            c.execute("INSERT INTO [操業データ選択肢マスタ] ([選択肢名],[値]) VALUES (?,'v')", [n]).unwrap();
        }
        c
    }

    fn msg(r: Result<i64, Fail>) -> String {
        match r {
            Err(Fail::Value(m)) => m,
            other => panic!("断るはず: {other:?}"),
        }
    }

    #[test]
    fn 張る_直す_外す() {
        let c = conn();
        let id = upsert(&c, "親A", "子B", "u1", Some("説明"), None, None).unwrap();
        assert_eq!(links(&c, false).unwrap(), vec![Link { id, parent: "親A".into(), child: "子B".into() }]);
        // 同じ子へ張り直すと同じ行を直す（子で一意）
        assert_eq!(upsert(&c, "親A", "子B", "u2", None, Some(false), None).unwrap(), id);
        assert!(links(&c, false).unwrap().is_empty(), "無効は一覧に出ない");
        assert_eq!(links(&c, true).unwrap().len(), 1);
        let (note, by): (String, String) =
            c.query_row("SELECT [説明],[更新者ID] FROM [選択肢リンクマスタ]", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((note.as_str(), by.as_str()), ("説明", "u2"), "説明は渡さなければ今のまま");
        delete(&c, id).unwrap();
        assert!(links(&c, true).unwrap().is_empty());
    }

    #[test]
    fn 断る理由は名指しで言う() {
        let c = conn();
        assert!(msg(upsert(&c, "", "子B", "u", None, None, None)).contains("両方選んで"));
        assert!(msg(upsert(&c, "親A", "親A", "u", None, None, None)).contains("同じまとまり"));
        assert!(msg(upsert(&c, "親A", "ない", "u", None, None, None)).contains("「ない」という選択肢のまとまりがありません"));
        upsert(&c, "親A", "子B", "u", None, None, None).unwrap();
        // 子を親にはできない・親を子にはできない（1段だけ）
        assert!(msg(upsert(&c, "子B", "孫C", "u", None, None, None)).contains("「子B」はすでに「親A」の子です"));
        assert!(msg(upsert(&c, "孫C", "親A", "u", None, None, None)).contains("「親A」はすでに「子B」の親です"));
        assert!(msg(upsert(&c, "孫C", "親A", "u", None, None, None)).contains("先に「親A → 子B」を外してください"));
        // 空白つきの名前は前後を落として照合する
        upsert(&c, " 余白 ", "孫C", "u", None, None, None).unwrap();
    }

    #[test]
    fn 表が無いときは作る_選択肢の表が無ければ断る() {
        let c = Connection::open_in_memory().unwrap();
        sqlfn::register(&c).unwrap();
        assert!(links(&c, true).unwrap().is_empty(), "読むだけでは作らない");
        assert!(!crate::master::has_table(&c, TABLE).unwrap());
        assert!(msg(upsert(&c, "a", "b", "u", None, None, None)).contains("まだありません"));
        assert!(crate::master::has_table(&c, TABLE).unwrap(), "書くときは作る");
    }

    #[test]
    fn 作る文は_python_と同じ列と索引() {
        let c = Connection::open_in_memory().unwrap();
        ensure(&c).unwrap();
        let cols = crate::master::columns(&c, TABLE).unwrap();
        assert_eq!(cols, ["リンクID", "親まとまり", "子まとまり", "説明", "有効", "登録者ID", "更新者ID", "登録日時", "更新日時"]);
        let ix: String = c.query_row("SELECT sql FROM sqlite_master WHERE name='UX_選択肢リンクマスタ_子'", [], |r| r.get(0)).unwrap();
        assert!(ix.contains("UNIQUE") && ix.contains("[子まとまり]"));
    }
}
