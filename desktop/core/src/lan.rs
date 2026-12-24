//! ほかの PC のブラウザへ開く受け口（§9.836）。来た依頼が誰からか・その口に答えてよいかを決めて、同じ [`crate::answer`] へ渡す。
//!
//! 断る順（どれも理由を言う）:
//!   1. 名乗った行き先（Host）がこの PC でない／よそのページから書かせている（Origin）… 外のサイトを開いたブラウザを使って社内を読む・書く手口を断つ
//!   2. ルートの表に無い道
//!   3. ブラウザに見せない口（`Lan::No`）
//!   4. 許可していない相手には、見るだけの口（`Lan::Anyone`）まで
//!
//! そこから先（予定を書けるか・マスタを直せるか）は、窓の人と同じ門が、相手の権限とモードで決める（§9.835）。
//!
//! 受け口は**既定で閉じている**。開くのは、その PC の設定（`config/local.json` の `browser_port`）に番号があるときだけ。デモ中は開かない。

use crate::access_state::ModeHolder;
use crate::http_door::{self, Door, Request};
use crate::mirror_state::Level;
use crate::peer::{self, Peer};
use crate::routes::{self, Lan};
use crate::{browsers, env, error_reply, mirror_service, paths, statics, Ask, Reply};
use std::collections::HashMap;
use std::net::{IpAddr, TcpListener};
use std::sync::{Arc, Mutex, OnceLock};

/// 受け口の番号を決める設定の名前（この PC だけの物）。
pub const KEY: &str = "browser_port";

fn log(level: Level, text: &str) {
    mirror_service::app_log(level, text);
}

/// 行き先の名前がこの PC を指しているか。IP の番地・区切りの無い名前（社内の PC 名）・この PC の名前で始まる名前だけ。
/// よその名前（例: evil.example）をこの PC の番地へ向ける手口（DNS の付け替え）では、ここが外の名前になる。
fn host_ok(host: &str, mine: &str) -> bool {
    let name = match host.strip_prefix('[').and_then(|h| h.split_once(']')) {
        Some((v6, _)) => return v6.parse::<IpAddr>().is_ok(),
        None => host.rsplit_once(':').map_or(host, |(n, _)| n),
    };
    let first = name.split('.').next().unwrap_or("");
    !name.is_empty() && (name.parse::<IpAddr>().is_ok() || !name.contains('.') || first.eq_ignore_ascii_case(mine))
}

/// よそのページが書かせていないか。ブラウザは書く依頼に必ず、開いているページの出どころ（Origin）を付ける。
fn origin_ok(method: &str, origin: &str, host: &str) -> bool {
    matches!(method, "GET" | "HEAD") || origin.is_empty() || origin.strip_prefix("http://").is_some_and(|o| o.eq_ignore_ascii_case(host))
}

/// 許可してあるブラウザ。モードを相手ごとに覚えておくため、同じ相手には同じ1つを使い回す。
fn known_peers() -> &'static Mutex<HashMap<String, Arc<Peer>>> {
    static P: OnceLock<Mutex<HashMap<String, Arc<Peer>>>> = OnceLock::new();
    P.get_or_init(Mutex::default)
}

/// 依頼の相手。許可は毎回マスタを見るので、取り消せば次の1回から効く。
fn who(r: &Request) -> Result<Arc<Peer>, String> {
    let finger = browsers::finger_in(r.header("Cookie"));
    let found = browsers::known(&finger).map_err(|e| e.to_string())?;
    let mut all = known_peers().lock().unwrap_or_else(|e| e.into_inner());
    let Some((login, pc)) = found else {
        all.remove(&finger);
        let pc = format!("ブラウザ {}", r.from);
        return Ok(Arc::new(Peer { login: String::new(), pc, allowed: false, finger, from: r.from, mode: ModeHolder::new() }));
    };
    if let Some(p) = all.get(&finger).filter(|p| p.login == login && p.pc == pc) {
        return Ok(p.clone());
    }
    let p = Arc::new(Peer { login, pc, allowed: true, finger: finger.clone(), from: r.from, mode: ModeHolder::new() });
    all.insert(finger, p.clone());
    Ok(p)
}

fn judge(r: &Request) -> Reply {
    let (path, query) = r.url.split_once('?').unwrap_or((&r.url, ""));
    let host = r.header("Host");
    if !host_ok(host, &peer::server_name()) || !origin_ok(&r.method, r.header("Origin"), host) {
        return error_reply(403, "wrong_place", "この依頼は、WaveLog の画面から来た物ではないので受け取りません。");
    }
    let method = if r.method == "HEAD" { "GET" } else { r.method.as_str() };
    if let (true, Some(rest)) = (method == "GET", path.strip_prefix("/static/")) {
        let Some(root) = env::root() else { return error_reply(503, "unavailable", "まだ始まっていません。") };
        return statics::static_file(&root.join("static"), rest, query);
    }
    let ask = Ask { method, path, query, headers: r.headers.clone(), body: &r.body };
    let Some(route) = routes::find(routes::ROUTES, method, path) else { return routes::not_found(&ask) };
    if route.lan == Lan::No {
        return error_reply(403, "server_only", "これは、サーバー役の PC の画面で行う操作です。");
    }
    let p = match who(r) {
        Ok(p) => p,
        Err(e) => return error_reply(503, "unavailable", &format!("ブラウザの許可を確かめられません: {e}")),
    };
    if route.lan == Lan::Allowed && !p.allowed {
        return error_reply(403, "not_allowed", "このブラウザはまだ許可されていないので、見るだけです。");
    }
    peer::answer_for(&p, &ask)
}

/// 1つの依頼に答える。
pub fn answer(r: Request) -> Reply {
    let mut reply = judge(&r);
    reply.headers.push(("X-Content-Type-Options".into(), "nosniff".into()));
    reply.headers.push(("X-Frame-Options".into(), "SAMEORIGIN".into())); // よそのページの枠の中で押させない
    reply
}

static OPEN: Mutex<Option<Door>> = Mutex::new(None);

/// いま開いている番号（閉じていれば `None`）。
pub fn port() -> Option<u16> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(Door::port)
}

/// 設定の番号（決めていなければ `None`・読めない字は理由つきで断る）。
fn wanted() -> Result<Option<u16>, String> {
    let Some(root) = env::root().filter(|_| !paths::demo_active()) else { return Ok(None) };
    let raw = paths::setting(root, KEY).0.unwrap_or_default();
    match raw.trim() {
        "" => Ok(None),
        t => t
            .parse::<u16>()
            .ok()
            .filter(|n| *n >= 1024)
            .map(Some)
            .ok_or_else(|| format!("{KEY} は 1024〜65535 の番号で書きます（いま: {t}）")),
    }
}

/// 設定に合わせて開く・閉じる。開けなくてもアプリは動かし、理由を記録に残す。
pub fn fit() -> Result<Option<u16>, String> {
    let want = wanted()?;
    let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    if open.as_ref().map(Door::port) == want {
        return Ok(want);
    }
    *open = None;
    let Some(n) = want else { return Ok(None) };
    let sock = TcpListener::bind(("0.0.0.0", n)).map_err(|e| format!("ブラウザの受け口（{n}番）を開けません: {e}"))?;
    *open = Some(http_door::open(sock, http_door::LAN, Arc::new(answer)).map_err(|e| e.to_string())?);
    Ok(want)
}

/// 起動のときに1回。
pub fn start() {
    match fit() {
        Ok(Some(n)) => log(Level::Info, &format!("ブラウザの受け口を開きました（{n}番）")),
        Ok(None) => {}
        Err(e) => log(Level::Warning, &e),
    }
}

/// 終わるとき。
pub fn stop() {
    *OPEN.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 行き先と出どころの確かめ() {
        for h in ["PC-A:5029", "pc-a", "PC-A.corp.local:5029", "192.168.1.5:5029", "[fe80::1]:5029", "localhost:5029", "other-name"] {
            assert!(host_ok(h, "PC-A"), "{h}");
        }
        for h in ["", "evil.example:5029", "evil.example", "192.168.1.5.evil.example", "[x]:1", ":5029"] {
            assert!(!host_ok(h, "PC-A"), "{h}");
        }
        assert!(origin_ok("GET", "http://evil.example", "PC-A:5029"), "読むだけなら、答えはよそのページからは読めない");
        assert!(origin_ok("POST", "http://pc-a:5029", "PC-A:5029") && origin_ok("POST", "", "PC-A:5029"));
        for o in ["http://evil.example", "null", "https://PC-A:5029", "http://PC-A:80", "http://PC-A:5029.evil.example"] {
            assert!(!origin_ok("POST", o, "PC-A:5029"), "{o}");
        }
    }
}
