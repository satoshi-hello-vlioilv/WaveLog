//! 接続状況の画面が叩く5本（§9.788）: 一覧・配る版と違う端末の数・切断・切断の取り消し・記録を消す。
//!
//! 部品は前からあり、ここは**つなぐだけ**: 在席と記録を読む（[`crate::presence_files`]）→ 区分をマスタから引く（[`crate::roles`]）→
//! 版の配布の答え（[`crate::presence_calc`]）→ 指示を書く（[`crate::presence_write`]）。
//!
//! 約束:
//!   * **区分はマスタが正**。在席ファイルに書かれた区分は端末の自己申告なので、切断してよいかの判定に使わない
//!   * **権限が無いことを先に言う**（相手が居るかより先に決まる話を後ろに置くと、打つ手の違う理由が返る）
//!   * **モードと切断では塞がない**（区分は編集可否と別の軸・ここにしか状態が出ない）ので `master_guard` は呼ばない
//!   * **読めなかったことを「誰も居ない」と言わない**（`readable`・`historyReadable`）

use crate::master_http::body_of;
use crate::presence_calc::{behind_release, fleet_summary, terminal_key};
use crate::presence_files::{entries, history_entries, revocation, HISTORY_DIR, REVOKE_COOLDOWN_SEC, TTL_SEC};
use crate::presence_write::{self as pw, Clock};
use crate::roles::{registered_role, role_can, role_capabilities, DEFAULT, ROLES};
use crate::{Ask, Reply};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// 権限の表（行・表が在るか）。マスタを読めなかったら `None`。
pub type RoleRows = Option<(Vec<Vec<Value>>, bool)>;

/// 答えの材料（この端末・置き場・権限の表・版）。
pub struct Ctx {
    pub dir: PathBuf,
    /// 置き場がどこから決まったか（`master`・`schedule`・`local`）。
    pub source: &'static str,
    pub clk: Clock,
    pub login: Value,
    pub pc: Value,
    pub role: String,
    pub mode: String,
    pub roles: RoleRows,
    /// この端末で動いている版と、配ってある窓（exe）の短いコミット。
    pub version: String,
    pub placed: String,
}

impl Ctx {
    fn key(&self) -> String {
        terminal_key(&self.login, &self.pc)
    }

    fn me(&self) -> Value {
        json!({"login": self.login, "pc": self.pc, "key": self.key(), "role": self.role, "mode": self.mode})
    }

    fn can(&self, action: &str, target: &str) -> bool {
        role_can(&json!(self.role), action, &json!(target))
    }

    /// 端末ごとの**登録上の**区分（key→区分）。マスタを読めなければ `None`。
    fn registered(&self, items: &[Value]) -> Option<Map<String, Value>> {
        let (rows, exists) = self.roles.as_ref()?;
        let of = |t: &Value| json!(registered_role(rows, *exists, &t["login"], &t["pc"]));
        Some(items.iter().filter_map(|t| t["key"].as_str().filter(|k| !k.is_empty()).map(|k| (k.to_string(), of(t)))).collect())
    }

    fn role_of(&self, t: &Value) -> String {
        let got = self.registered(std::slice::from_ref(t)).unwrap_or_default();
        t["key"].as_str().and_then(|k| got.get(k)).and_then(Value::as_str).unwrap_or(DEFAULT).to_string()
    }

    fn online(&self) -> Vec<Value> {
        entries(&self.dir, self.clk.local)
    }
}

/// 置き場を読めるか。まだ誰も書いていない（フォルダが無いだけ）なら読めたことにし、親ごと見えない・開けないなら読めていない。
fn readable(dir: &Path) -> bool {
    match std::fs::read_dir(dir) {
        Ok(_) => true,
        Err(e) => e.kind() == std::io::ErrorKind::NotFound && dir.parent().is_some_and(Path::is_dir),
    }
}

fn no(status: u16, error: String) -> Reply {
    Reply::json(status, &json!({"error": error}))
}

fn cannot_view(c: &Ctx) -> String {
    format!("この端末の権限区分（{}）では接続状況を見られません。", c.role)
}

/// 一覧。設備作業者には出さない（入口が消えているだけで読める、を作らない）。
pub fn list(c: &Ctx) -> Reply {
    let me = c.me();
    let can = role_capabilities(&json!(c.role));
    if !c.can("presence:view", "") {
        return Reply::json(403, &json!({"error": cannot_view(c), "me": me, "can": can}));
    }
    let seen = readable(&c.dir);
    // 置き場が読めれば記録も読めている。その下の `history` は、まだ1台も記録していなければ無い。
    let hist_seen = seen && (readable(&c.dir.join(HISTORY_DIR)) || !c.dir.exists());
    let (rows, hist) = (c.online(), history_entries(&c.dir));
    // 区分は在席・記録・自分の分をまとめて1回で引く（最新版の判定から開発者を除くのにも使う）
    let all: Vec<Value> = rows.iter().chain(&hist).cloned().chain([me.clone()]).collect();
    let roles = c.registered(&all).unwrap_or_default();
    let my_key = c.key();
    let mut items: Vec<Value> = rows;
    for x in &mut items {
        let key = x["key"].as_str().unwrap_or("").to_string();
        let role = roles.get(&key).and_then(Value::as_str).unwrap_or(DEFAULT).to_string();
        x["isMe"] = json!(key == my_key);
        x["canDisconnect"] = json!(key != my_key && c.can("presence:disconnect", &role));
        x["role"] = json!(role);
    }
    let fleet = fleet_summary(&items, &hist, &c.version, &roles, &my_key, &c.placed);
    for x in &mut items {
        let t = fleet["terminals"].as_array().and_then(|ts| ts.iter().find(|t| t["key"] == x["key"]));
        let on = |k: &str| t.is_some_and(|t| t[k] == json!(true));
        let (outdated, shell) = (on("outdated"), on("shellOutdated"));
        x["counted"] = json!(t.is_none_or(|t| t["counted"] == json!(true)));
        x["outdated"] = json!(outdated);
        x["shellOutdated"] = json!(shell);
    }
    Reply::json(
        200,
        &json!({"ok": true, "items": items, "fleet": fleet, "historyReadable": hist_seen, "readable": seen,
                "shared": c.source != "local", "source": c.source, "dir": c.dir.to_string_lossy(), "me": me, "can": can, "roles": ROLES,
                "ttlSec": TTL_SEC as i64, "cooldownSec": REVOKE_COOLDOWN_SEC as i64, "revoked": revocation(&c.dir, &my_key, c.clk.local)}),
    )
}

/// 配る版（`want`）と違う版で動いている端末の数（版の管理の③）。読めなければ `null`＝画面は台数を出さない。
pub fn spread(c: &Ctx, want: &str) -> Reply {
    if !c.can("presence:view", "") {
        return no(403, cannot_view(c));
    }
    let want: String = want.chars().take(40).collect();
    if want.is_empty() || !readable(&c.dir) {
        return Reply::json(200, &json!({"spread": null}));
    }
    let (on, hist) = (c.online(), history_entries(&c.dir));
    let all: Vec<Value> = on.iter().chain(&hist).cloned().collect();
    let roles = c.registered(&all).unwrap_or_default();
    Reply::json(200, &json!({"spread": behind_release(&json!(want), &on, &hist, &roles)}))
}

/// 本文の端末の鍵。鍵はそのままファイル名になるので、区切りの入った物は受け取らない（`terminal_key` は区切りを残さない）。
fn key_of(x: &Map<String, Value>, empty: &str) -> Result<String, Reply> {
    let key = x.get("key").map(crate::pyish::py_str_or_empty).unwrap_or_default().trim().to_string();
    if key.is_empty() || key.contains(['/', '\\', ':']) {
        return Err(no(400, empty.to_string()));
    }
    Ok(key)
}

/// 他の端末を切断する。
pub fn disconnect(c: &Ctx, x: &Map<String, Value>) -> Reply {
    let key = match key_of(x, "切断する端末を選んでください。") {
        Ok(k) => k,
        Err(r) => return r,
    };
    if key == c.key() {
        return no(400, "自分自身は切断できません。".into());
    }
    if !c.can("presence:disconnect", "") {
        return no(403, format!("接続の管理は開発者・メンテナンス者だけができます（この端末は「{}」です）。", c.role));
    }
    let Some(target) = c.online().into_iter().find(|r| r["key"] == json!(key)) else {
        return no(409, "その端末はもう接続していません（一覧を読み直してください）。".into());
    };
    let role = c.role_of(&target);
    if !c.can("presence:disconnect", &role) {
        // ここまで来たら「区分そのものは切断できるが、相手が上位」の場合だけ。
        return no(403, format!("「{role}」の端末は切断できません（この端末は「{}」です）。", c.role));
    }
    let s = crate::pyish::py_str_or_empty;
    let reason = x.get("reason").map(s).unwrap_or_default();
    if !pw::disconnect(&c.dir, &key, &s(&c.login), &s(&c.pc), reason.trim(), &c.clk) {
        return no(503, "切断の指示を書けませんでした（共有の置き場を確認してください）。".into());
    }
    Reply::json(200, &json!({"ok": true, "key": key, "cooldownSec": REVOKE_COOLDOWN_SEC as i64}))
}

/// 切断を取り消す。**同じ権限で判定する**——切れる相手は戻せる。
pub fn allow(c: &Ctx, x: &Map<String, Value>) -> Reply {
    let key = match key_of(x, "対象の端末を選んでください。") {
        Ok(k) => k,
        Err(r) => return r,
    };
    let role = c.online().iter().find(|r| r["key"] == json!(key)).map_or(DEFAULT.to_string(), |t| c.role_of(t));
    if !c.can("presence:disconnect", &role) {
        return no(403, "この端末には接続の管理の権限がありません。".into());
    }
    pw::clear_revocation(&c.dir, &key);
    Reply::json(200, &json!({"ok": true, "key": key}))
}

/// 使わなくなった端末の接続の記録を消す。**接続中の端末は消さない**（次の在席で作り直され、回数と時間だけが0に戻る）。
pub fn forget(c: &Ctx, x: &Map<String, Value>) -> Reply {
    if !c.can("presence:forget", "") {
        return no(403, format!("記録を消せるのは開発者・メンテナンス者だけです（この端末は{}）。", c.role));
    }
    let key = match key_of(x, "どの端末の記録かを指定してください。") {
        Ok(k) => k,
        Err(r) => return r,
    };
    if c.online().iter().any(|r| r["key"] == json!(key)) {
        return no(409, "いま接続している端末の記録は消せません（切断されてから消してください）。".into());
    }
    pw::forget_history(&c.dir, &key);
    Reply::json(200, &json!({"ok": true, "key": key}))
}

// ---- この端末の材料 ------------------------------------------------------------------------------------------------

/// 動いている版。置き換わったファイルを読み直さないよう、最初の1回を覚える（動いている物の版を答える）。
pub(crate) fn running_version() -> &'static str {
    static V: OnceLock<String> = OnceLock::new();
    V.get_or_init(|| {
        let text = crate::env::root().and_then(|r| std::fs::read_to_string(r.join("backend").join("changelog_data.py")).ok());
        text.and_then(|t| crate::changelog::app_version(&t)).unwrap_or_default()
    })
}

/// 配ってある窓（`program/WaveLog.build.json`）の短いコミット。名乗りが無ければ空＝比べない。
fn placed_shell() -> String {
    let path = crate::env::root().map(|r| r.join("program").join("WaveLog.build.json"));
    let info = path.and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let commit = info.map(|v| crate::pyish::py_str_or_empty(&v["commit"])).unwrap_or_default();
    commit.chars().take(7).collect()
}

fn role_rows() -> RoleRows {
    let c = crate::master_http::open_master().ok()?;
    let exists = crate::master::has_table(&c, crate::access_repo::PERMISSION_TABLE).ok()?;
    Some((crate::access_repo::permission_rows(&c), exists))
}

fn live() -> Result<Ctx, Reply> {
    let (dir, source) = crate::presence_service::place()
        .ok_or_else(|| no(503, "在席の置き場がまだ決まっていません。少し待って読み直してください。".into()))?;
    let flags = crate::plan_live::live_flags();
    let info = crate::plan_live::names().resolve(false, &crate::plan_live::pc_candidates);
    Ok(Ctx {
        dir,
        source,
        clk: crate::presence_service::now(),
        login: crate::identity::current_login_id(&crate::plan_live::login_values),
        pc: info.get("name").cloned().unwrap_or(Value::Null),
        role: flags["role"].as_str().filter(|s| !s.is_empty()).unwrap_or(DEFAULT).to_string(),
        mode: crate::plan_live::access_service_mode(&flags),
        roles: role_rows(),
        version: running_version().to_string(),
        placed: placed_shell(),
    })
}

fn answer(f: impl FnOnce(&Ctx) -> Reply) -> Reply {
    live().map_or_else(|r| r, |c| f(&c))
}

fn write(ask: &Ask, f: fn(&Ctx, &Map<String, Value>) -> Reply) -> Reply {
    body_of(ask).map_or_else(|r| r, |x| answer(|c| f(c, &x)))
}

/// `GET /api/presence`。
pub fn list_get(_ask: &Ask) -> Reply {
    answer(list)
}

/// `GET /api/presence/release-spread?version=…`。
pub fn spread_get(ask: &Ask) -> Reply {
    let want = crate::query::get(ask.query, "version").unwrap_or_default();
    answer(|c| spread(c, &want))
}

/// `POST /api/presence/disconnect`。
pub fn disconnect_post(ask: &Ask) -> Reply {
    write(ask, disconnect)
}

/// `POST /api/presence/allow`。
pub fn allow_post(ask: &Ask) -> Reply {
    write(ask, allow)
}

/// `POST /api/presence/forget`。
pub fn forget_post(ask: &Ask) -> Reply {
    write(ask, forget)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_place_is_empty_only_when_its_parent_is_there() {
        let d = std::env::temp_dir().join(format!("wl-presadmin-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert!(readable(&d) && readable(&d.join("presence")), "まだ誰も書いていないだけ");
        assert!(!readable(&d.join("gone").join("presence")), "親ごと見えない（共有に届かない）");
        std::fs::write(d.join("file"), "x").unwrap();
        assert!(!readable(&d.join("file")), "在るのに開けない");
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_key_with_a_separator_is_refused() {
        for k in ["", " ", "../x", "a\\b", "C:x"] {
            assert!(key_of(json!({ "key": k }).as_object().unwrap(), "x").is_err(), "{k}");
        }
        assert_eq!(key_of(json!({"key": " PC@u "}).as_object().unwrap(), "x").ok().as_deref(), Some("PC@u"));
    }
}
