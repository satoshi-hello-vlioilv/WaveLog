//! ブラウザの申し込みと許可（§9.836）。どのブラウザが誰の物かを知っているのはここの1か所。
//!
//! 流れ: ブラウザが名前と端末の呼び名を申し込む（札＝乱数をクッキーで渡す）→ サーバー役の PC か、アクセス権限を直せる人が1回だけ許可する
//! → 次からは札で見分ける。できることは**アクセス権限マスタの1行**が決める（ブラウザのために別の権限を作らない）。
//!
//! 約束:
//!   * 札そのものは、渡した相手しか持たない。マスタに残すのは**指紋**（SHA-256）だけ
//!   * まだ許可していない申し込みは**マスタに書かない**（誰でもできることなので）。サーバーの中に数を限って持ち、開き直せば消える
//!   * 許可する側は、自分より上の区分の人の名乗りを許可できない（名乗るだけで管理者になれてしまう）

use crate::master_http::{self, Out};
use crate::pyish::{py_str_or_empty, py_strip};
use crate::roles::{normalize_role, permission_row, role_rank, USER};
use crate::table_def::{Fail, TableDef};
use crate::textnorm::normalize_equipment_name;
use crate::{edit_levels, error_reply, peer, plan_live, Ask, Reply};
use chrono::{DateTime, Local};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::net::IpAddr;
use std::sync::{Mutex, MutexGuard};

pub const COOKIE: &str = "wl_browser";
const TABLE: &str = "ブラウザ端末マスタ";
/// 待っている申し込みは、全部でこの数まで・1つの相手からはこの数まで。
const MAX_WAITING: usize = 60;
const MAX_FROM_ONE: usize = 5;
const NAME_MAX: usize = 40;

/// 許可するときに選ぶ「できること」（その名乗りの行がアクセス権限マスタにまだ無いときだけ使う）。
const LEVELS: [(&str, &str); 3] = [("look", "見るだけ"), ("plan", "予定の編集"), ("master", "予定とマスタの編集")];

fn def() -> TableDef {
    let cols = [("指紋", "TEXT"), ("名前", "TEXT"), ("端末名", "TEXT")];
    TableDef::new(TABLE, "端末ID", &cols, "[端末ID]").expect("ブラウザ端末マスタの列")
}

fn ensure(c: &Connection) -> Result<(), Fail> {
    def().ensure(c)?;
    c.execute("CREATE UNIQUE INDEX IF NOT EXISTS [UX_ブラウザ端末マスタ] ON [ブラウザ端末マスタ] ([指紋])", [])?;
    Ok(())
}

/// 待っている申し込み。
#[derive(Clone)]
struct Waiting {
    no: u64,
    finger: String,
    login: String,
    pc: String,
    /// 直したい物（`plan`／`master`）。許可する人が見て決める材料で、これだけでは何も許さない。
    want: &'static str,
    from: IpAddr,
    at: DateTime<Local>,
}

static WAITING: Mutex<(u64, Vec<Waiting>)> = Mutex::new((0, Vec::new()));

/// 断った相手の指紋（新しい順に60件）。「断られた」と「アプリを開き直した」を、申し込んだ人へ言い分けるためだけに持つ。
static REFUSED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn refused() -> MutexGuard<'static, Vec<String>> {
    REFUSED.lock().unwrap_or_else(|e| e.into_inner())
}

fn waiting() -> MutexGuard<'static, (u64, Vec<Waiting>)> {
    WAITING.lock().unwrap_or_else(|e| e.into_inner())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn finger_of(token: &str) -> String {
    hex(&Sha256::digest(token.as_bytes()))
}

pub(crate) fn new_token() -> Result<String, String> {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).map_err(|e| format!("乱数を作れません: {e}"))?;
    Ok(hex(&b))
}

/// クッキーの見出しから、札を取り出す（無ければ・形が違えば空）。
pub(crate) fn token_in(cookie: &str) -> String {
    let token = cookie.split(';').filter_map(|kv| kv.trim().split_once('=')).find(|(k, _)| *k == COOKIE).map_or("", |(_, v)| v);
    token.chars().filter(|_| token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit())).collect()
}

/// クッキーの見出しから、札の指紋を取り出す（無ければ・形が違えば空）。
pub fn finger_in(cookie: &str) -> String {
    Some(token_in(cookie)).filter(|t| !t.is_empty()).map(|t| finger_of(&t)).unwrap_or_default()
}

/// この札が、許可したブラウザの物か（読めなければ、許可していない側に倒す）。
pub(crate) fn known_token(token: &str) -> bool {
    matches!(known(&finger_in(&format!("{COOKIE}={token}"))), Ok(Some(_)))
}

/// 秘密の字どうしが同じか（指紋で比べるので、何文字目まで合っていたかが答えの速さに出ない）。空どうしは同じと言わない。
pub(crate) fn same_secret(a: &str, b: &str) -> bool {
    !a.is_empty() && finger_of(a) == finger_of(b)
}

/// 札を渡す見出し。
pub(crate) fn set_cookie(token: &str) -> String {
    format!("{COOKIE}={token}; Path=/; Max-Age=34560000; HttpOnly; SameSite=Strict")
}

/// 許可してあるブラウザの名乗り（名前・端末名）。許可していなければ `None`。
pub fn known(finger: &str) -> Result<Option<(String, String)>, Fail> {
    if finger.is_empty() {
        return Ok(None);
    }
    let c = master_http::open_master()?;
    let row = def().fetch(&c, "[指紋]=?", &[json!(finger)], None)?.into_iter().next();
    Ok(row.map(|r| (py_str_or_empty(&r["名前"]), py_str_or_empty(&r["端末名"]))))
}

fn same(a: &str, b: &str) -> bool {
    normalize_equipment_name(&json!(a)) == normalize_equipment_name(&json!(b))
}

// ---- 許可してよいか ----------------------------------------------------------------------------------------------

/// 許可・取り消しをしてよい人か（サーバー役の PC の人か、アクセス権限マスタを直せるブラウザの人）。よければ、その人の権限。
pub(crate) fn judge() -> Result<Value, String> {
    let me = plan_live::live_flags();
    let Some(p) = peer::now() else { return Ok(me) };
    let (bp, ep) = (json!("masters"), json!("masters.access_permission_master_update"));
    match edit_levels::master_write_check(&me["role"], &me["masterEditStored"], &bp, &ep) {
        (true, _) if p.allowed => Ok(me),
        _ => Err("ブラウザの許可は、サーバー役の PC か、アクセス権限を変更できる人が行います。".into()),
    }
}

/// その名乗り（権限マスタの行）を、`me` が許可してよいか。
fn above_me(me: &Value, role: &Value) -> Option<String> {
    let (mine, theirs) = (role_rank(&me["role"]), role_rank(role));
    (theirs > role_rank(&json!(USER)) && theirs > mine).then(|| {
        let (r, m) = (normalize_role(role), normalize_role(&me["role"]));
        format!("この名乗りの区分は「{r}」です。いまの区分（{m}）では許可できません。{r}以上の人に許可してもらってください。")
    })
}

/// 選んだ「できること」→ アクセス権限マスタの1行。`me` が持っていない力は与えられない。
fn new_row(me: &Value, level: &str, login: &str, pc: &str) -> Result<Map<String, Value>, String> {
    let mine = edit_levels::master_edit_effective(&me["role"], &me["masterEditStored"]);
    let give = edit_levels::MASTER_PARTIAL;
    if level == "master" && edit_levels::master_edit_rank(&json!(mine)) < edit_levels::master_edit_rank(&json!(give)) {
        return Err(format!("この PC のマスタ編集は「{mine}」なので、マスタの編集は許可できません。"));
    }
    let word = |on: bool, yes: &str, no: &str| json!(if on { yes } else { no });
    let mut m = Map::new();
    m.insert("loginId".into(), json!(login));
    m.insert("pcName".into(), json!(pc));
    m.insert("canEdit".into(), word(level == "master", "編集可", "閲覧のみ"));
    m.insert("canSchedule".into(), word(level != "look", "可", "不可"));
    m.insert("canFieldReorder".into(), json!("不可"));
    m.insert("role".into(), json!(USER));
    m.insert("masterEdit".into(), json!(if level == "master" { give } else { edit_levels::MASTER_VIEW }));
    m.insert("columnEdit".into(), json!(if level == "look" { edit_levels::COLUMN_SELF } else { edit_levels::COLUMN_FULL }));
    Ok(m)
}

/// 行の権限を、許可する人が読む1行ぶんへ。
fn can_of(flags: &Value) -> Value {
    let on = |k: &str| flags[k] == true;
    let edit = edit_levels::master_edit_effective(&flags["role"], &flags["masterEditStored"]);
    let master =
        on("canEdit") && edit_levels::master_edit_rank(&json!(edit)) >= edit_levels::master_edit_rank(&json!(edit_levels::MASTER_PARTIAL));
    json!({"role": flags["role"], "plan": on("canSchedule"), "master": master})
}

// ---- 口（HTTP） ----------------------------------------------------------------------------------------------------

fn word(x: &Map<String, Value>, k: &str) -> String {
    let t = x.get(k).map(py_str_or_empty).unwrap_or_default();
    py_strip(&t).chars().filter(|c| !c.is_control()).take(NAME_MAX).collect()
}

/// `GET /api/browsers/me`: いま開いている物が何か（`window`＝サーバー役の PC・`none`＝申し込む前・`waiting`・`allowed`）。
pub fn me_get(_ask: &Ask) -> Reply {
    Reply::json(200, &me())
}

fn me() -> Value {
    let Some(p) = peer::now() else { return json!({"ok": true, "state": "window", "server": plan_live::pc_info()["name"]}) };
    let asked = waiting().1.iter().find(|w| !p.finger.is_empty() && w.finger == p.finger).cloned();
    let (state, login, pc) = match (p.allowed, &asked) {
        (true, _) => ("allowed", p.login.clone(), p.pc.clone()),
        (_, Some(w)) => ("waiting", w.login.clone(), w.pc.clone()),
        _ if !p.finger.is_empty() && refused().contains(&p.finger) => ("refused", String::new(), String::new()),
        _ => ("none", String::new(), String::new()),
    };
    json!({"ok": true, "state": state, "name": login, "pc": pc, "server": peer::server_name()})
}

/// 在席の合図（15秒ごと）に載せる: ブラウザには「いま許可されているか」、決めてよい人には「待っている申し込み」。専用の周期を足さない。
/// 待っている申し込みが無いあいだは、マスタを読まない。
pub fn beat() -> Value {
    let mut v = me();
    let some = !waiting().1.is_empty();
    v["asks"] = if some && judge().is_ok() { master_http::open_master().map(|c| asks(&c)).unwrap_or_default().into() } else { json!([]) };
    v
}

/// この名乗りが、いまの権限マスタで何をできるか（行が無ければ `None`）。
fn seen(access: &[Vec<Value>], login: &str, pc: &str) -> Option<Value> {
    permission_row(access, &json!(login), &json!(pc)).map(|r| can_of(&crate::roles::flags_of_row(r)))
}

/// 待っている申し込み。
fn asks(c: &Connection) -> Vec<Value> {
    let access = crate::access_repo::permission_rows(c);
    let one = |w: &Waiting| {
        json!({"no": w.no, "name": w.login, "pc": w.pc, "want": w.want, "from": w.from.to_string(), "at": w.at.format("%Y-%m-%dT%H:%M:%S").to_string(),
               "can": seen(&access, &w.login, &w.pc)})
    };
    waiting().1.iter().map(one).collect()
}

/// `POST /api/browsers/ask`: 申し込む（`name`・`pc`）。もう一度押せば、待っている申し込みの名前が変わるだけ。
pub fn ask_post(ask: &Ask) -> Reply {
    let Some(p) = peer::now() else {
        return error_reply(400, "bad_request", "申し込みは、ほかの PC のブラウザから行います。");
    };
    if p.allowed {
        return error_reply(400, "bad_request", "このブラウザはもう許可されています。");
    }
    let x = match master_http::body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let (login, pc) = (word(&x, "name"), word(&x, "pc"));
    if login.is_empty() || pc.is_empty() {
        return error_reply(400, "bad_request", "名前と、この PC の呼び名の両方を入れてください。");
    }
    // サーバー役の PC と同じ名前にすると、書いた記録も在席もその PC と見分けがつかない
    if same(&pc, &peer::server_name()) {
        return error_reply(400, "bad_request", "その呼び名はサーバー役の PC の名前です。別の呼び名を入れてください。");
    }
    let want = if word(&x, "want") == "master" { "master" } else { "plan" };
    let mut w = waiting();
    let mut cookie = None;
    let finger = if w.1.iter().any(|q| !p.finger.is_empty() && q.finger == p.finger) {
        p.finger.clone()
    } else {
        let mine = w.1.iter().filter(|q| q.from == p.from).count();
        if mine >= MAX_FROM_ONE || w.1.len() >= MAX_WAITING {
            return error_reply(
                429,
                "busy",
                "許可を待っている申し込みが多すぎます。サーバー役の PC で、待っている申し込みを片付けてもらってください。",
            );
        }
        let token = match new_token() {
            Ok(t) => t,
            Err(e) => return error_reply(500, "random", &e),
        };
        cookie = Some(set_cookie(&token));
        finger_of(&token)
    };
    w.0 += 1;
    let no = w.0;
    w.1.retain(|q| q.finger != finger);
    refused().retain(|q| *q != finger);
    w.1.push(Waiting { no, finger, login: login.clone(), pc: pc.clone(), want, from: p.from, at: Local::now() });
    let mut r = Reply::json(200, &json!({"ok": true, "state": "waiting", "name": login, "pc": pc}));
    r.headers.extend(cookie.map(|c| ("Set-Cookie".into(), c)));
    r
}

fn rows(c: &Connection) -> Result<Vec<Map<String, Value>>, Fail> {
    def().fetch(c, "", &[], None)
}

/// `GET /api/browsers`: 待っている申し込みと、許可してあるブラウザ。
pub fn list_get(_ask: &Ask) -> Reply {
    let run = || -> Result<Value, Fail> {
        let c = master_http::open_master()?;
        let access = crate::access_repo::permission_rows(&c);
        let wait = asks(&c);
        let have: Vec<Value> = rows(&c)?
            .iter()
            .map(|r| {
                let (login, pc) = (py_str_or_empty(&r["名前"]), py_str_or_empty(&r["端末名"]));
                json!({"id": r["端末ID"], "can": seen(&access, &login, &pc), "name": login, "pc": pc, "at": r["登録日時"], "by": r["登録者ID"]})
            })
            .collect();
        let levels: Vec<Value> = LEVELS.iter().map(|(k, l)| json!({"key": k, "label": l})).collect();
        Ok(json!({"ok": true, "waiting": wait, "allowed": have, "levels": levels, "canJudge": judge().is_ok()}))
    };
    match run() {
        Ok(v) => Reply::json(200, &v),
        Err(e) => error_reply(500, "browsers", &format!("ブラウザの一覧を読めません: {e}")),
    }
}

/// 許可を書く。`x` の `level` は、その名乗りの行がまだ無いときだけ使う。
fn allow(c: &Connection, me: &Value, w: &Waiting, level: &str, uid: &str) -> Result<Out, Fail> {
    let no = |status: u16, why: String| Ok(Out { status, body: json!({"error": why}) });
    let access = crate::access_repo::permission_rows(c);
    match permission_row(&access, &json!(w.login), &json!(w.pc)) {
        Some(r) => {
            if let Some(why) = above_me(me, r.get(11).unwrap_or(&Value::Null)) {
                return no(403, why);
            }
        }
        None if !LEVELS.iter().any(|(k, _)| *k == level) => {
            return no(400, "この名乗りの権限はまだ決まっていません。できることを選んでください。".into());
        }
        None => {
            let row = match new_row(me, level, &w.login, &w.pc) {
                Ok(m) => m,
                Err(why) => return no(403, why),
            };
            let (login, pc) = plan_live::me();
            let actor = crate::access_master::Actor { login: json!(login), pc: json!(pc) };
            let (status, body) = crate::access_master::change(c, "register", &actor, &row, uid)?;
            if status != 200 {
                return Ok(Out { status, body });
            }
        }
    }
    ensure(c)?;
    // 札を失くして申し込み直した人の前の許可は、新しい札へ置き換える（同じ名乗りが2つ並ばない）
    for old in rows(c)?.iter().filter(|r| same(&py_str_or_empty(&r["名前"]), &w.login) && same(&py_str_or_empty(&r["端末名"]), &w.pc))
    {
        def().delete(c, &old["端末ID"])?;
    }
    let vals = json!({"指紋": w.finger, "名前": w.login, "端末名": w.pc});
    let id = def().insert(c, vals.as_object().expect("辞書"), uid)?;
    Ok(Out { status: 200, body: json!({"ok": true, "id": id, "name": w.login, "pc": w.pc}) })
}

/// 許可・断る・取り消すの共通の頭: 門 → 決めてよい人か → 本文。
fn judged(ask: &Ask, endpoint: &str) -> Result<(Value, Map<String, Value>), Reply> {
    if let Some(r) = master_http::denied("browsers", endpoint) {
        return Err(r);
    }
    let me = judge().map_err(|why| error_reply(403, "not_judge", &why))?;
    Ok((me, master_http::body_of(ask)?))
}

fn waiting_of(x: &Map<String, Value>) -> Result<Waiting, Reply> {
    let no = x.get("no").and_then(Value::as_u64).unwrap_or(0);
    let found = waiting().1.iter().find(|w| w.no == no).cloned();
    found.ok_or_else(|| {
        error_reply(404, "gone", "その申し込みはもうありません（申し込み直したか、ほかの人が片付けました）。一覧を開き直してください。")
    })
}

/// `POST /api/browsers/allow`: `{no, level}`。
pub fn allow_post(ask: &Ask) -> Reply {
    let run = || -> Result<Reply, Reply> {
        let (me, x) = judged(ask, "browsers.allow")?;
        let (w, uid) = (waiting_of(&x)?, master_http::user_id(&x));
        let done = master_http::write_in("browsers", "browsers.allow", &uid, |c| {
            master_http::tx(c, || allow(c, &me, &w, &word(&x, "level"), &uid))
        });
        let r = master_http::reply_with(done, "ブラウザを許可できませんでした");
        if r.status == 200 {
            waiting().1.retain(|q| q.finger != w.finger);
        }
        Ok(r)
    };
    run().unwrap_or_else(|r| r)
}

/// `POST /api/browsers/refuse`: 申し込みを片付ける（`{no}`）。
pub fn refuse_post(ask: &Ask) -> Reply {
    let run = || -> Result<Reply, Reply> {
        let (_, x) = judged(ask, "browsers.refuse")?;
        let w = waiting_of(&x)?;
        waiting().1.retain(|q| q.no != w.no);
        let mut r = refused();
        r.insert(0, w.finger);
        r.truncate(60);
        Ok(Reply::json(200, &json!({"ok": true})))
    };
    run().unwrap_or_else(|r| r)
}

/// `POST /api/browsers/remove`: 許可を取り消す（`{id}`）。権限マスタの行は残す（同じ人のほかの PC も見ている）。
pub fn remove_post(ask: &Ask) -> Reply {
    let run = || -> Result<Reply, Reply> {
        let (me, x) = judged(ask, "browsers.remove")?;
        let (id, uid) = (x.get("id").cloned().unwrap_or(Value::Null), master_http::user_id(&x));
        let done = master_http::write_in("browsers", "browsers.remove", &uid, |c| {
            master_http::tx(c, || {
                let found = if def().exists(c)? { def().get(c, &id)? } else { None }; // 誰も許可していなければ、表もまだ無い
                let Some(row) = found else {
                    return Ok(Out { status: 404, body: json!({"error": "そのブラウザの許可はもうありません。"}) });
                };
                let flags = crate::access_repo::permission_flags(c, &row["名前"], &row["端末名"]);
                if let Some(why) = above_me(&me, &flags["role"]) {
                    return Ok(Out {
                        status: 403,
                        body: json!({"error": why.replace("許可できません", "取り消せません").replace("許可して", "取り消して")}),
                    });
                }
                def().delete(c, &id)?;
                Ok(Out { status: 200, body: json!({"ok": true, "id": id}) })
            })
        });
        Ok(master_http::reply_with(done, "ブラウザの許可を取り消せませんでした"))
    };
    run().unwrap_or_else(|r| r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 札はクッキーの中の決まった形だけを読む() {
        let t = new_token().unwrap();
        assert_ne!(t, new_token().unwrap());
        assert_eq!(finger_in(&format!("a=1; {COOKIE}={t}; b=2")), finger_of(&t));
        assert!(!finger_of(&t).contains(&t[..8]), "指紋から札は読めない");
        for odd in ["", "a=1", "wl_browser=", "wl_browser=zz", &format!("x{COOKIE}={t}"), &format!("{COOKIE}={}", &t[..63])] {
            assert_eq!(finger_in(odd), "", "{odd}");
        }
    }

    /// 区分ごとに「許可してよい名乗り」と「与えてよい力」を全部並べる。
    #[test]
    fn 自分より上の名乗りも持っていない力も許可できない() {
        use crate::roles::{DEVELOPER, MAINTAINER, OPERATOR, ROLES};
        let me = |role: &str| json!({"role": role, "masterEditStored": edit_levels::MASTER_FULL});
        let table = [
            (DEVELOPER, [true, true, true, true], true),
            (MAINTAINER, [false, true, true, true], true),
            (USER, [false, false, true, true], true),
            (OPERATOR, [false, false, true, true], false),
        ];
        for (role, names, master) in table {
            let got = ROLES.map(|r| above_me(&me(role), &json!(r)).is_none());
            assert_eq!(got, names, "{role} が許可できる区分（{ROLES:?}）");
            assert_eq!(new_row(&me(role), "master", "a", "b").is_ok(), master, "{role} がマスタの編集を許可できるか");
            assert!(new_row(&me(role), "plan", "a", "b").is_ok());
        }
    }
}
