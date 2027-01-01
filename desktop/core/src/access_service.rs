//! アクセスモード（編集可能・閲覧・スケジュール）を持ち、画面へ答える（`GET`／`POST /api/access-mode`・§9.717・§9.808）。
//!
//! **モードを持つのはここの1か所**（[`crate::access_state::ModeHolder`]）。まだ決めていなければ、この端末の権限
//! （アクセス権限マスタ）から決めてから答える——既定の「編集可」を先に答えると、閲覧だけの端末が起動の一瞬だけ書ける。

use crate::access_state::{self, ModeHolder};
use crate::{error_reply, plan_live, Ask, Reply};
use serde_json::{json, Value};
use std::sync::OnceLock;

fn holder() -> &'static ModeHolder {
    static H: OnceLock<ModeHolder> = OnceLock::new();
    H.get_or_init(ModeHolder::new)
}

/// モードの持ち主: ブラウザの相手ならその相手（§9.835）、そうでなければこのアプリ。
fn with_holder<R>(f: impl FnOnce(&ModeHolder) -> R) -> R {
    match crate::peer::now() {
        Some(p) => f(&p.mode),
        None => f(holder()),
    }
}

/// いまのモード（決めていなければ、権限から決める）。
pub fn mode() -> String {
    with_holder(|h| match h.get() {
        (m, true) => m,
        _ => h.start_once(&plan_live::live_flags()),
    })
}

/// 起動のときに1回: モードと、この端末の名乗りを決めて記録に残す。PC 名が取れない端末で、どの出どころが何を返したかがログだけで分かる。
pub fn start() {
    let info = plan_live::pc_info();
    let t = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let or = |v: String, d: &str| if v.is_empty() { d.to_string() } else { v };
    let tried: Vec<String> = info["tried"]
        .as_array()
        .map(|a| a.iter().map(|x| format!("{}={}", t(x, "source"), or(t(x, "value"), "空"))).collect())
        .unwrap_or_default();
    crate::mirror_service::app_log(
        crate::mirror_state::Level::Info,
        &format!(
            "この端末の名前: {} (出どころ: {} / 試した順: {})・モード: {}",
            or(t(&info, "name"), "（取得できませんでした）"),
            or(t(&info, "source"), "-"),
            tried.join(", "),
            mode()
        ),
    );
}

/// 画面へ、いまのモード・できること・名乗り・切断の指示を答える。
pub fn mode_get(_ask: &Ask) -> Reply {
    let (flags, info) = (plan_live::live_flags(), plan_live::pc_info());
    let login = crate::identity::current_login_id(&plan_live::login_values);
    let revoked = crate::master_guard::revocation();
    match access_state::payload(&mode(), &flags, &login, &info["name"], &info["source"], &revoked) {
        Ok(mut v) => {
            v["configError"] = json!(crate::storage_layout::problem().unwrap_or_default());
            v["masterError"] = json!(if crate::peer::now().is_none() { crate::startup::master_problem() } else { String::new() });
            Reply::json(200, &v)
        }
        Err(e) => error_reply(500, "permission", &e),
    }
}

/// モードを切り替える。切断されている端末は切り替えられない（理由を言う）。
pub fn mode_post(ask: &Ask) -> Reply {
    if let Some(d) = crate::master_guard::cut_off() {
        return crate::master_http::refusal(d);
    }
    let x = match crate::master_http::body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    match with_holder(|h| h.set(x.get("mode").unwrap_or(&Value::Null), &plan_live::live_flags())) {
        Ok(mode) => Reply::json(200, &json!({"ok": true, "mode": mode})),
        Err((status, error)) => Reply::json(status, &json!({"error": error})),
    }
}
