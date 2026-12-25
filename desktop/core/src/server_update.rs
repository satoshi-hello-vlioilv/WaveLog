//! 動いているサーバーの WaveLog を、ブラウザから更新する（§9.843、利用者の指示「開発者とメンテナンス者からはサーバーで起動している
//! アプリのアップデートをブラウザ経由でかけられるように」）。
//!
//! 頼まれたサーバーは、自分の窓を開き直す。入れ替えは今までと同じ道——窓が起動のときに配る版へそろえる（`desktop/src/update.rs`）。
//! ここが決めるのは**いつ開き直してよいか**だけ。サーバー役の PC では人が測定しているので、
//!
//!   * 失う物（保存していない測定など）が1つでもあれば待ち、訳を頼んだ人へ見せる。何を失うかは画面が名乗る（`WL.closeGuard`）
//!   * 無ければ30秒の秒読みを窓に出す。その場の人は「いま更新」「今回は更新しない」を選べる。誰も居なければ、数え終わって開き直す
//!   * 秒読みの間に失う物ができたら、待ちへ戻る
//!   * 窓の画面が1枚も返事をしなければ、開き直さない（何を失うか分からない）
//!
//! ほかのサーバーへは、目印の合言葉（[`crate::equip_servers`]）で渡す。頼めるのは開発者・メンテナンス者だけ
//! （頼まれた側は、渡してきたサーバーが確かめた物として受け取る）。

use crate::app_update_http as up;
use crate::mirror_state::Level;
use crate::pyish::py_str_or_empty;
use crate::{equip_servers as servers, error_reply, lan, master_http, mirror_service, paths, peer, plan_live, presence_admin, Ask, Reply};
use serde_json::{json, Value};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

const PEER: &str = "/api/servers/update/peer";
/// 窓に秒読みを出す長さ。
const COUNT: Duration = Duration::from_secs(30);
/// 画面の返事を信じる長さ。隠れた窓の時計は1分に1回まで遅くなる。
const FRESH: Duration = Duration::from_secs(90);
/// 頼みを持っておく長さ。忘れた頃に開き直して驚かせない。
const KEEP: Duration = Duration::from_secs(30 * 60);
/// 開き直すと決めてから、このプロセスがまだ生きていたら「開き直せなかった」。
const GONE: Duration = Duration::from_secs(60);

/// 窓の画面1枚の返事。
struct Page {
    id: String,
    why: Vec<String>,
    at: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum End {
    Open,
    /// その場の人が「今回は更新しない」を選んだ。
    Held,
    Going(Instant),
}

/// 頼まれている更新。
struct Want {
    who: String,
    have: String,
    want: String,
    at: Instant,
    pages: Vec<Page>,
    until: Option<Instant>,
    end: End,
}

/// 画面が一緒に言う言葉。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Word {
    None,
    Now,
    Hold,
}

impl Want {
    fn busy(&self, now: Instant) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for w in self.pages.iter().filter(|p| now.duration_since(p.at) < FRESH).flat_map(|p| &p.why) {
            if !out.contains(w) {
                out.push(w.clone());
            }
        }
        out
    }

    fn live(&self, now: Instant) -> bool {
        self.end == End::Open && now.duration_since(self.at) < KEEP
    }

    /// 画面の返事を受ける。→ いま開き直してよいか（真を返すのは1回だけ＝1枚の画面だけが開き直す）。
    fn say(&mut self, page: &str, why: Vec<String>, word: Word, now: Instant) -> bool {
        if !self.live(now) {
            return false;
        }
        self.pages.retain(|p| p.id != page);
        self.pages.push(Page { id: page.into(), why, at: now });
        if word == Word::Hold {
            self.end = End::Held;
            return false;
        }
        if !self.busy(now).is_empty() {
            self.until = None;
            return false;
        }
        let until = *self.until.get_or_insert(now + COUNT);
        if word == Word::Now || now >= until {
            self.end = End::Going(now);
            return true;
        }
        false
    }

    /// 画面へ見せる形。`state`: asked（返事待ち）・silent（返事が無い）・busy・count・held・going・failed・late（30分たった）
    fn shown(&self, now: Instant) -> Value {
        let why = self.busy(now);
        let heard = self.pages.iter().any(|p| now.duration_since(p.at) < FRESH);
        let state = match self.end {
            End::Held => "held",
            End::Going(at) if now.duration_since(at) > GONE => "failed",
            End::Going(_) => "going",
            End::Open if !self.live(now) => "late",
            End::Open if !why.is_empty() => "busy",
            End::Open if self.until.is_some() && heard => "count",
            End::Open if now.duration_since(self.at) > FRESH => "silent",
            End::Open => "asked",
        };
        let left = self.until.filter(|_| state == "count").map(|u| u.saturating_duration_since(now).as_secs_f64().ceil());
        json!({"who": self.who, "have": self.have, "want": self.want, "state": state, "why": why, "left": left})
    }
}

static WANT: Mutex<Option<Want>> = Mutex::new(None);

fn want() -> MutexGuard<'static, Option<Want>> {
    WANT.lock().unwrap_or_else(|e| e.into_inner())
}

fn log(text: &str) {
    mirror_service::app_log(Level::Info, &format!("サーバーの更新: {text}"));
}

/// 画面の在席の合図に載せる、いま受けている頼み（窓にだけ見せる）。
pub fn beat() -> Value {
    let now = Instant::now();
    want().as_ref().filter(|w| w.live(now)).map_or(Value::Null, |w| w.shown(now))
}

/// `POST /api/app/update/say`（`{page, why, word}`）: 窓の画面の返事。`go` が真なら、その画面が開き直す。
pub fn say_post(ask: &Ask) -> Reply {
    let x = match master_http::body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let g = |k: &str| x.get(k).map(py_str_or_empty).unwrap_or_default();
    let why = x.get("why").and_then(Value::as_array).into_iter().flatten().map(py_str_or_empty).filter(|w| !w.is_empty()).collect();
    let word = match g("word").as_str() {
        "now" => Word::Now,
        "hold" => Word::Hold,
        _ => Word::None,
    };
    let now = Instant::now();
    let mut w = want();
    let Some(w) = w.as_mut() else { return Reply::json(200, &json!({"ok": true, "ask": null, "go": false})) };
    let was = w.end;
    let go = w.say(&g("page"), why, word, now);
    match w.end {
        End::Going(_) if go => log(&format!("{} の頼みで開き直します（{} → {}）", w.who, w.have, w.want)),
        End::Held if was == End::Open => log(&format!("{} の頼みを、この PC の人が「今回は更新しない」にしました", w.who)),
        _ => {}
    }
    Reply::json(200, &json!({"ok": true, "ask": w.shown(now), "go": go}))
}

// ---- 頼まれる側 ----------------------------------------------------------------------------------------

fn no(status: u16, why: &str) -> Reply {
    error_reply(status, "cannot_update", why)
}

fn mine() -> Value {
    let now = Instant::now();
    let ask = want().as_ref().map_or(Value::Null, |w| w.shown(now));
    json!({"ok": true, "version": presence_admin::running_version(), "ask": ask})
}

/// 頼みを受ける。もう受けていれば、その頼みのまま（秒読みを始めからやり直さない）。
fn take(who: &str) -> Reply {
    let rel = match up::ready_to_update() {
        Ok(v) => v,
        Err(why) => return no(409, &why),
    };
    let now = Instant::now();
    let mut w = want();
    if !w.as_ref().is_some_and(|w| w.live(now) || matches!(w.end, End::Going(at) if now.duration_since(at) < GONE)) {
        let have = presence_admin::running_version().to_string();
        log(&format!("{who} が更新を頼みました（{have} → {rel}）"));
        *w = Some(Want { who: who.into(), have, want: rel, at: now, pages: Vec::new(), until: None, end: End::Open });
    }
    drop(w);
    Reply::json(200, &mine())
}

fn drop_it(who: &str) -> Reply {
    let mut w = want();
    if w.as_ref().is_some_and(|w| !matches!(w.end, End::Going(_))) {
        log(&format!("{who} が更新の頼みを取り消しました"));
        *w = None;
    }
    drop(w);
    Reply::json(200, &mine())
}

fn act(who: &str, cancel: bool) -> Reply {
    if cancel {
        drop_it(who)
    } else {
        take(who)
    }
}

/// `GET`・`POST /api/servers/update/peer`（`{who, cancel}`）: ほかのサーバーから。合言葉を知っている PC からだけ。
pub fn peer_any(ask: &Ask) -> Reply {
    if let Some(r) = servers::not_server(ask) {
        return r;
    }
    if ask.method == "GET" {
        return Reply::json(200, &mine());
    }
    match master_http::body_of(ask) {
        Ok(x) => act(&x.get("who").map(py_str_or_empty).unwrap_or_default(), x.get("cancel") == Some(&json!(true))),
        Err(r) => r,
    }
}

// ---- 頼む側 --------------------------------------------------------------------------------------------

/// 1つのサーバーの、いまの版と頼みの様子。`state`: ok・stopped・unreachable・old（この仕組みより前の版）
fn look(m: &Value) -> Value {
    let base = json!({"id": m["id"], "pc": m["pc"], "equipment": m["equipment"], "here": false});
    let (state, got) = if m["stopped"] == true {
        ("stopped", Value::Null)
    } else {
        match servers::tell(m, "GET", PEER, b"") {
            Ok((200, v)) => ("ok", v),
            Ok((404, _)) => ("old", Value::Null),
            _ => ("unreachable", Value::Null),
        }
    };
    let mut out = base;
    out["state"] = json!(state);
    out["version"] = got["version"].clone();
    out["ask"] = got["ask"].clone();
    out
}

/// `GET /api/servers/update`: サーバーごとの版と、更新の頼みの様子。
pub fn list_get(_ask: &Ask) -> Reply {
    let (all, why) = match servers::everyone() {
        Ok(v) => (v, String::new()),
        Err(e) => (Vec::new(), e),
    };
    let (own, others): (Vec<Value>, Vec<Value>) = all.into_iter().partition(servers::is_mine);
    // 1台が届かなくても、ほかの台を待たせない
    let mut out: Vec<Value> = std::thread::scope(|s| {
        let all: Vec<_> = others.iter().map(|m| s.spawn(move || look(m))).collect();
        all.into_iter().filter_map(|h| h.join().ok()).collect()
    });
    // この PC は、受け口を開けているときだけ（開けていない PC はサーバーではない）
    if lan::port().is_some() {
        let m = mine();
        let eq = own.first().map_or(Value::Null, |o| o["equipment"].clone());
        let me = json!({"id": servers::my_id(), "pc": peer::server_name(), "equipment": eq, "here": true, "state": "ok",
                        "version": m["version"], "ask": m["ask"]});
        out.insert(0, me);
    }
    Reply::json(200, &json!({"ok": true, "can": up::can_release(), "servers": out, "why": why}))
}

/// `POST /api/servers/update`（`{id, cancel}`）: このサーバーを、配る版へそろえてもらう・やめてもらう。
pub fn ask_post(ask: &Ask) -> Reply {
    if let Err(r) = up::gate("core.server_update_ask", "サーバーを更新できる") {
        return r;
    }
    let x = match master_http::body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let (id, cancel) = (x.get("id").map(py_str_or_empty).unwrap_or_default(), x.get("cancel") == Some(&json!(true)));
    let (login, pc) = plan_live::me();
    let who = if login.is_empty() { pc } else { login };
    if id == servers::my_id() && lan::port().is_some() {
        return act(&who, cancel);
    }
    let m = match servers::everyone() {
        Ok(all) => all.into_iter().find(|m| m["id"] == json!(id)),
        Err(e) => return error_reply(503, "unavailable", &e),
    };
    let Some(m) = m else {
        return no(404, "そのサーバーは見つかりません。画面を開き直して、もう一度選んでください。");
    };
    let pc = py_str_or_empty(&m["pc"]);
    if m["stopped"] == true {
        return no(409, &format!("{pc} の WaveLog は止まっています。次に開いたときに、配る版にそろいます。"));
    }
    match servers::tell(&m, "POST", PEER, json!({"who": who, "cancel": cancel}).to_string().as_bytes()) {
        Ok((404, _)) => no(409, &format!("{pc} の WaveLog は、ブラウザから更新できない古い版です。その PC で閉じて開き直してください。")),
        Ok((status, v)) => Reply::json(status, &v),
        Err(e) => no(502, &format!("{pc} に届きません: {e}")),
    }
}

/// 更新できない訳の確かめで使う、デモ中の断り。
pub(crate) fn demo_refusal() -> Option<&'static str> {
    paths::demo_active().then_some("この PC はデモモードなので、更新できません。デモモードを抜けてからもう一度どうぞ。")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(now: Instant) -> Want {
        Want { who: "佐藤".into(), have: "1".into(), want: "2".into(), at: now, pages: Vec::new(), until: None, end: End::Open }
    }

    fn at(t: Instant, sec: u64) -> Instant {
        t + Duration::from_secs(sec)
    }

    fn state(w: &Want, now: Instant) -> String {
        w.shown(now)["state"].as_str().unwrap_or("").to_string()
    }

    #[test]
    fn 失う物があれば待ち無くなれば30秒数えて開き直すのは1枚だけ() {
        let t = Instant::now();
        let mut w = one(t);
        assert_eq!(state(&w, t), "asked");
        assert!(!w.say("a", vec!["保存していない測定".into()], Word::None, at(t, 1)));
        assert!(!w.say("b", vec![], Word::None, at(t, 1)), "ほかの窓が空いていても、1枚が待ちなら待つ");
        assert_eq!((state(&w, at(t, 1)), w.shown(at(t, 1))["why"][0].clone()), ("busy".into(), json!("保存していない測定")));
        assert!(!w.say("a", vec![], Word::None, at(t, 10)));
        assert_eq!((state(&w, at(t, 10)), w.shown(at(t, 10))["left"].clone()), ("count".into(), json!(30.0)));
        assert!(!w.say("b", vec![], Word::None, at(t, 39)));
        assert!(w.say("a", vec![], Word::None, at(t, 40)) && !w.say("b", vec![], Word::None, at(t, 40)));
        assert_eq!((state(&w, at(t, 41)), state(&w, at(t, 200))), ("going".into(), "failed".into()));
    }

    #[test]
    fn 秒読みの途中で失う物ができたら始めから数え直す() {
        let t = Instant::now();
        let mut w = one(t);
        w.say("a", vec![], Word::None, t);
        assert!(!w.say("a", vec!["測定中".into()], Word::Now, at(t, 29)), "失う物があれば「いま更新」でも開き直さない");
        assert!(!w.say("a", vec![], Word::None, at(t, 31)));
        assert_eq!(w.shown(at(t, 31))["left"], json!(30.0));
        assert!(w.say("a", vec![], Word::Now, at(t, 32)));
    }

    #[test]
    fn あとでと30分と返事の無い窓では開き直さない() {
        let t = Instant::now();
        let mut w = one(t);
        assert!(!w.say("a", vec![], Word::Hold, t) && !w.say("a", vec![], Word::Now, at(t, 1)));
        assert_eq!(state(&w, t), "held");
        let mut w = one(t);
        assert_eq!((state(&w, at(t, 89)), state(&w, at(t, 91)), state(&w, at(t, 1801))), ("asked".into(), "silent".into(), "late".into()));
        assert!(!w.say("a", vec![], Word::Now, at(t, 1801)));
    }

    #[test]
    fn 閉じた窓の返事はいつまでも効かない() {
        let t = Instant::now();
        let mut w = one(t);
        w.say("閉じた窓", vec!["書きかけ".into()], Word::None, t);
        assert!(!w.say("a", vec![], Word::None, at(t, 60)), "まだ信じる");
        assert!(!w.say("a", vec![], Word::None, at(t, 91)));
        assert_eq!(state(&w, at(t, 91)), "count");
    }
}
