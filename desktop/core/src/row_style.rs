//! 行表示マスタ（タイムラインの行の見せ方＝配色・アイコン・題名の見せ方）を書く側（P4 の3つ目の群・§9.748）。
//!
//! **この表を書くのはここの1か所**（読む口は `stop_read.rs`・§9.781）。Python の `schedule_repo.row_style_upsert`・
//! `row_style_delete`・`ensure_row_style_table` と `routes/schedule.py` の書く3つの POST の写し。
//!
//! 約束（Python と同じ）:
//!   * **区分キーが自然キー**（`cat:<区分>`／`stopcat:<分類名>`）。**既定へ戻すのは行を消すこと**（空を保存しない）
//!   * **送られてこなかった題名の3項目は今の値を残す**（`null`・無い鍵が「触っていない」・§9.212 ②）
//!   * 色キーは英小文字・数字・`-` の名前だけ（最初は英小文字・32字まで・空は既定）
//!   * 表は**ここだけが作る**（Python の読み手は表が無ければ空として読む）。題名の4列は後から足した列なので、在る表へも足す

use crate::master_http::{blank, body_of, int_of, reply, tx, user_id, write_in};
use crate::table_def::Fail;
use crate::{Ask, Reply};
use rusqlite::{params, Connection};
use serde_json::{json, Map, Value};

pub(crate) const TABLE: &str = "行表示マスタ";
/// 題名の4項目の列。**並びは「見せ方・位置・揃え・時間」**（Python の `row_style_rows` と同じ）。
const TITLE_COLUMNS: [&str; 4] = ["題名の見せ方", "題名の位置", "題名の揃え", "題名に時間"];
/// 題名の選べる値の語彙（綴り・呼び名・説明。空＝既定＝今の見え方）。
pub(crate) type Choice = (&'static str, &'static str, &'static str);
pub(crate) const LOOKS: [Choice; 3] = [
    ("", "文字だけ", "いまの見え方。色は行の地に出ます（既定）"),
    ("バッジ", "バッジ", "名前を札にして、色を札に乗せます。行の地は塗りません"),
    ("帯", "帯", "束ねたマスぜんぶを色の面にします。いちばん目立ちます"),
];
pub(crate) const PLACES: [Choice; 2] = [
    ("", "内容の列", "日付・時刻・区分はそのまま残ります（既定）"),
    ("全幅", "行いっぱい", "操作の列を除いて、行の左端から端まで使います"),
];
pub(crate) const ALIGNS: [Choice; 3] = [("", "左", "既定"), ("中央", "中央", "紙で目立たせたいとき"), ("右", "右", "")];
pub(crate) const TIMES: [Choice; 2] =
    [("", "出す", "所要時間を（ ）で名前の横に添えます（既定）"), ("なし", "出さない", "名前だけにします")];
const FAIL: &str = "";

/// 表を作る（無ければ）・題名の4列を足す（在る表にも）。列・索引は Python の `ensure_row_style_table` と同じ。
pub fn ensure(c: &Connection) -> Result<(), Fail> {
    if !crate::master::has_table(c, TABLE)? {
        c.execute(
            "CREATE TABLE [行表示マスタ] ([行表示ID] INTEGER PRIMARY KEY AUTOINCREMENT, [区分キー] TEXT, [色キー] TEXT, \
             [アイコン] TEXT, [アイコン表示] INTEGER, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, \
             [登録日時] DATETIME, [更新日時] DATETIME)",
            [],
        )?;
        c.execute("CREATE UNIQUE INDEX [UX_行表示マスタ_区分キー] ON [行表示マスタ] ([区分キー])", [])?;
    }
    let have = crate::master::columns(c, TABLE)?;
    for name in TITLE_COLUMNS {
        if have.iter().any(|h| h == name) {
            continue;
        }
        match c.execute(&format!("ALTER TABLE [{TABLE}] ADD COLUMN [{name}] TEXT"), []) {
            Ok(_) => {}
            // 別の端末が今まさに足したとき
            Err(e) if e.to_string().to_lowercase().contains("duplicate column name") => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// 選べる値だけ通す（外れた値・空は既定の空）。Python の `_norm_choice`。
pub(crate) fn norm(v: &Value, allowed: &[Choice]) -> String {
    let s = crate::pyish::py_str_or_empty(v);
    let s = s.trim();
    if allowed.iter().any(|a| a.0 == s) {
        s.to_string()
    } else {
        String::new()
    }
}

/// 色キーの形（`(?:[a-z][a-z0-9-]{0,31})?` の全体一致）。
fn color_key_ok(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    let mut it = s.chars();
    let first = it.next().unwrap_or(' ');
    first.is_ascii_lowercase() && s.chars().count() <= 32 && it.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// 1件の登録・更新で渡す値。題名の4項目は `None`＝触っていない。
#[derive(Default)]
pub struct Entry<'a> {
    pub key: &'a str,
    pub color_key: &'a str,
    pub icon: &'a str,
    pub show_icon: bool,
    pub id: Option<i64>,
    pub look: Option<&'a Value>,
    pub place: Option<&'a Value>,
    pub align: Option<&'a Value>,
    pub time: Option<&'a Value>,
}

/// 1行ぶん（行ID・区分キー・題名の4項目）。
type Row = (i64, String, [String; 4]);

fn text_at(r: &rusqlite::Row, i: usize) -> rusqlite::Result<String> {
    Ok(match r.get_ref(i)? {
        rusqlite::types::ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
        rusqlite::types::ValueRef::Null => String::new(),
        other => crate::sqlfn::json_of(other).to_string(),
    })
}

fn all_rows(c: &Connection) -> Result<Vec<Row>, Fail> {
    let mut st = c.prepare("SELECT [行表示ID],[区分キー],[題名の見せ方],[題名の位置],[題名の揃え],[題名に時間] FROM [行表示マスタ]")?;
    let rows =
        st.query_map([], |r| Ok((r.get::<_, i64>(0)?, text_at(r, 1)?, [text_at(r, 2)?, text_at(r, 3)?, text_at(r, 4)?, text_at(r, 5)?])))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// 登録・更新。戻り値は（行ID・新しく作ったか）。
pub fn upsert(c: &Connection, e: &Entry, uid: &str) -> Result<(i64, bool), Fail> {
    ensure(c)?;
    let key = e.key.trim();
    if key.is_empty() {
        return Err(Fail::Value("どの区分の見せ方かを指定してください。".into()));
    }
    if !color_key_ok(e.color_key) {
        return Err(Fail::Value("色の指定が読めません（英小文字・数字・- の色の名前で指定してください）。".into()));
    }
    let flag: i64 = if e.show_icon { -1 } else { 0 };
    // 同じ区分キーの行（前後の空白を落として比べる・最初の1件）。Python と同じく全行から探す。
    let rows = all_rows(c)?;
    let same = rows.iter().find(|r| r.1.trim() == key).cloned();
    // **送られてこなかった項目は今の値を残す**（§9.212 ②）。
    let titles = |cur: Option<&[String; 4]>| -> [String; 4] {
        let given = [(e.look, &LOOKS[..]), (e.place, &PLACES[..]), (e.align, &ALIGNS[..]), (e.time, &TIMES[..])];
        let mut out: [String; 4] = Default::default();
        for (i, (g, allowed)) in given.iter().enumerate() {
            out[i] = match g {
                Some(v) => norm(v, allowed),
                None => cur.map(|t| norm(&Value::String(t[i].clone()), allowed)).unwrap_or_default(),
            };
        }
        out
    };
    if let Some(id) = e.id {
        if let Some(s) = &same {
            if s.0 != id {
                return Err(Fail::Value(format!("区分「{key}」の設定は既にあります。")));
            }
        }
        let cur = rows.iter().find(|r| r.0 == id);
        let t = titles(cur.map(|r| &r.2));
        let n = c.execute(
            "UPDATE [行表示マスタ] SET [区分キー]=?,[色キー]=?,[アイコン]=?,[アイコン表示]=?,\
             [題名の見せ方]=?,[題名の位置]=?,[題名の揃え]=?,[題名に時間]=?,\
             [有効]=-1,[更新者ID]=?,[更新日時]=Now() WHERE [行表示ID]=?",
            params![key, e.color_key, e.icon, flag, t[0], t[1], t[2], t[3], uid, id],
        )?;
        if n == 0 {
            return Err(Fail::Value("指定の設定が見つかりません。".into()));
        }
        return Ok((id, false));
    }
    if let Some(s) = same {
        let t = titles(Some(&s.2));
        c.execute(
            "UPDATE [行表示マスタ] SET [色キー]=?,[アイコン]=?,[アイコン表示]=?,\
             [題名の見せ方]=?,[題名の位置]=?,[題名の揃え]=?,[題名に時間]=?,\
             [有効]=-1,[更新者ID]=?,[更新日時]=Now() WHERE [行表示ID]=?",
            params![e.color_key, e.icon, flag, t[0], t[1], t[2], t[3], uid, s.0],
        )?;
        return Ok((s.0, false));
    }
    let t = titles(None);
    c.execute(
        "INSERT INTO [行表示マスタ] ([区分キー],[色キー],[アイコン],[アイコン表示],\
         [題名の見せ方],[題名の位置],[題名の揃え],[題名に時間],\
         [有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,?,?,?,?,-1,?,?,Now(),Now())",
        params![key, e.color_key, e.icon, flag, t[0], t[1], t[2], t[3], uid, uid],
    )?;
    Ok((c.last_insert_rowid(), true))
}

/// 既定へ戻す（**行ごと消す**）。消せたか。
pub fn delete(c: &Connection, id: i64) -> Result<bool, Fail> {
    ensure(c)?;
    Ok(c.execute("DELETE FROM [行表示マスタ] WHERE [行表示ID]=?", params![id])? > 0)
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
    // 画面から来る本文の読み方は Python の `body(spec)` と同じ（str は前後の空白を落とす・any はそのまま・null は無いのと同じ）。
    let given = |k: &str| x.get(k).filter(|v| !v.is_null());
    // `str(x.get(k) or '')`（空白は落とさない）
    let raw = |k: &str| given(k).map(crate::pyish::py_str_or_empty).unwrap_or_default();
    let key = given("key").map(|v| crate::pyish::py_str(v).trim().to_string()).unwrap_or_default();
    let color = raw("colorKey");
    let icon = raw("icon");
    let show_icon = !matches!(given("showIcon"), Some(Value::Bool(false)));
    let id_v = given("id").filter(|v| !blank(Some(v))).cloned();
    let r = write_in("schedule", endpoint, &uid, |c| {
        // `int(rid)` の失敗は Python でも書く関数の中（400）
        let id = match &id_v {
            Some(v) => Some(int_of(v).map_err(Fail::Value)?),
            None => None,
        };
        let e = Entry {
            key: &key,
            color_key: &color,
            icon: &icon,
            show_icon,
            id,
            look: given("titleLook"),
            place: given("titlePlace"),
            align: given("titleAlign"),
            time: given("titleTime"),
        };
        tx(c, || upsert(c, &e, &uid)).map(|(id, created)| json!({"ok": true, "id": id, "created": created}))
    });
    reply(r, FAIL)
}

/// `POST /api/schedule/row-style-master`（登録）。
pub fn register_post(ask: &Ask) -> Reply {
    save(ask, "schedule.row_style_register", false)
}

/// `POST /api/schedule/row-style-master/update`（更新対象の ID が要る）。
pub fn update_post(ask: &Ask) -> Reply {
    save(ask, "schedule.row_style_update", true)
}

/// `POST /api/schedule/row-style-master/delete`。
pub fn delete_post(ask: &Ask) -> Reply {
    let x: Map<String, Value> = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let Some(idv) = x.get("id").filter(|v| !v.is_null()) else {
        return Reply::json(400, &json!({"error": "削除対象IDがありません。"}));
    };
    let uid = user_id(&x);
    let r = write_in("schedule", "schedule.row_style_delete_route", &uid, |c| {
        let id = int_of(idv).map_err(Fail::Value)?;
        let gone = tx(c, || delete(c, id))?;
        if !gone {
            return Err(Fail::Value("指定の設定が見つかりません。".into()));
        }
        Ok(json!({"ok": true, "deleted": 1}))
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

    fn entry<'a>(key: &'a str) -> Entry<'a> {
        Entry { key, show_icon: true, ..Default::default() }
    }

    #[test]
    fn ensure_makes_table_and_adds_title_columns_to_old_table() {
        let c = db();
        ensure(&c).unwrap();
        assert!(crate::master::columns(&c, TABLE).unwrap().contains(&"題名に時間".to_string()));
        // 題名の列が無い古い表にも足す
        let o = db();
        o.execute("CREATE TABLE [行表示マスタ] ([行表示ID] INTEGER PRIMARY KEY AUTOINCREMENT, [区分キー] TEXT, [色キー] TEXT, [アイコン] TEXT, [アイコン表示] INTEGER, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)", []).unwrap();
        ensure(&o).unwrap();
        assert_eq!(crate::master::columns(&o, TABLE).unwrap().len(), 14);
    }

    #[test]
    fn upsert_creates_then_updates_by_key_and_keeps_untouched_titles() {
        let c = db();
        let look = json!("バッジ");
        let (id, created) = upsert(&c, &Entry { color_key: "red", look: Some(&look), ..entry("cat:done") }, "u").unwrap();
        assert!(created);
        // 題名を送らない更新は今の値を残す
        let (id2, created2) = upsert(&c, &Entry { color_key: "blue", ..entry("cat:done") }, "u").unwrap();
        assert_eq!((id2, created2), (id, false));
        let rows = all_rows(&c).unwrap();
        assert_eq!(rows[0].2[0], "バッジ");
        // 空で送れば既定へ（外れた値も空）
        let bad = json!("へんな値");
        upsert(&c, &Entry { look: Some(&bad), ..entry("cat:done") }, "u").unwrap();
        assert_eq!(all_rows(&c).unwrap()[0].2[0], "");
    }

    #[test]
    fn upsert_refuses_blank_key_bad_color_and_duplicate_key_by_id() {
        let c = db();
        assert_eq!(upsert(&c, &entry("  "), "u").unwrap_err(), Fail::Value("どの区分の見せ方かを指定してください。".into()));
        assert!(matches!(upsert(&c, &Entry { color_key: "Red", ..entry("a") }, "u"), Err(Fail::Value(_))));
        let (a, _) = upsert(&c, &entry("a"), "u").unwrap();
        upsert(&c, &entry("b"), "u").unwrap();
        let e = upsert(&c, &Entry { id: Some(a), ..entry("b") }, "u").unwrap_err();
        assert_eq!(e, Fail::Value("区分「b」の設定は既にあります。".into()));
        let e = upsert(&c, &Entry { id: Some(999), ..entry("zz") }, "u").unwrap_err();
        assert_eq!(e, Fail::Value("指定の設定が見つかりません。".into()));
    }

    #[test]
    fn color_key_shape_matches_python_regex() {
        assert!(color_key_ok(""));
        assert!(color_key_ok("a"));
        assert!(color_key_ok("a-1"));
        assert!(color_key_ok(&format!("a{}", "b".repeat(31))));
        assert!(!color_key_ok(&format!("a{}", "b".repeat(32))));
        assert!(!color_key_ok("1a"));
        assert!(!color_key_ok("a_b"));
        assert!(!color_key_ok("あ"));
    }

    #[test]
    fn delete_removes_the_row_and_says_when_none() {
        let c = db();
        let (id, _) = upsert(&c, &entry("a"), "u").unwrap();
        assert!(delete(&c, id).unwrap());
        assert!(!delete(&c, id).unwrap());
        // 消した区分はまた同じ名前で作れる（一意制約とぶつからない）
        assert!(upsert(&c, &entry("a"), "u").unwrap().1);
    }
}
