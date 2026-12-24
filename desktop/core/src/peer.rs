//! いま答えている相手（§9.835）。1つのアプリが、窓の人とブラウザの人たちへ同時に答えるための値。
//!
//! 窓からの問い合わせには相手が居ない（[`now`] が `None`）＝この PC の人。ブラウザからなら [`answer_for`] が、答える糸に
//! その相手を持たせる。**読み分けるのは名乗り・権限・モードを答える所だけ**（`plan_live` の `me`・`pc_info`・`login_values`・`live_flags` と
//! `access_service`）。それを使う側は、相手が誰かを知らなくてよい。
//!
//! 約束:
//!   * 相手は答える糸だけの値。**裏の糸へは運ばれない**ので、相手の名乗りが要る仕事を裏へ回すときは [`carry`] を通す
//!   * 相手の名乗りは**サーバーが決めた物**。本文が名乗った人・端末の名前は使わない（ほかの人になりすませない）
//!   * まだ許可していない相手は、権限マスタに何と書いてあっても**見るだけ**

use crate::access_state::ModeHolder;
use crate::{answer, Ask, Reply};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::net::IpAddr;
use std::sync::Arc;

/// 1つのブラウザ。モードは相手ごとに持つ（アプリのモードとは別）。
pub struct Peer {
    pub login: String,
    pub pc: String,
    /// 許可してあるか。
    pub allowed: bool,
    /// 札の指紋（札を持っていなければ空）。
    pub finger: String,
    /// どこから来たか。
    pub from: IpAddr,
    pub mode: ModeHolder,
}

thread_local! {
    static NOW: RefCell<Option<Arc<Peer>>> = const { RefCell::new(None) };
}

/// いま答えている相手（窓・裏の仕事なら `None`）。
pub fn now() -> Option<Arc<Peer>> {
    NOW.with(|n| n.borrow().clone())
}

/// 手を離すと、前の相手へ戻す。
struct Back(Option<Arc<Peer>>);

impl Drop for Back {
    fn drop(&mut self) {
        NOW.with(|n| *n.borrow_mut() = self.0.take());
    }
}

/// `peer` を相手として `f` を行う。途中で落ちても、次の相手へ名乗りを残さない。
fn with<R>(peer: Option<Arc<Peer>>, f: impl FnOnce() -> R) -> R {
    let _back = Back(NOW.with(|n| std::mem::replace(&mut *n.borrow_mut(), peer)));
    f()
}

/// ブラウザの問い合わせに答える。
pub fn answer_for(peer: &Arc<Peer>, ask: &Ask) -> Reply {
    with(Some(peer.clone()), || answer(ask))
}

/// 答えているアプリの側の PC 名（相手の PC 名ではない）。
pub fn server_name() -> String {
    with(None, || crate::pyish::py_str_or_empty(&crate::plan_live::pc_info()["name"]))
}

/// 裏の糸で行う仕事へ、いまの相手を持たせる。
pub fn carry<R>(f: impl FnOnce() -> R) -> impl FnOnce() -> R {
    let peer = now();
    move || with(peer, f)
}

/// 許可していない相手の権限（見るだけ）。`flags` は権限マスタから引いた形のまま、できることだけを落とす。
pub fn look_only(mut flags: Value) -> Value {
    for k in ["canEdit", "canSchedule", "canFieldReorder"] {
        flags[k] = json!(false);
    }
    flags["fieldReorderEquipment"] = json!("");
    flags["role"] = json!(crate::roles::DEFAULT);
    for k in ["masterEdit", "masterEditStored"] {
        flags[k] = json!(crate::edit_levels::MASTER_HIDDEN);
    }
    flags["columnEdit"] = json!(crate::edit_levels::COLUMN_NONE);
    flags
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{access_service, plan_live};

    fn peer(login: &str, allowed: bool) -> Arc<Peer> {
        Arc::new(Peer {
            login: login.into(),
            pc: format!("{login}-PC"),
            allowed,
            finger: String::new(),
            from: IpAddr::from([127, 0, 0, 1]),
            mode: ModeHolder::new(),
        })
    }

    /// 8人が同時に・それぞれのモードで聞いても、名乗りもモードも混ざらない。窓の人（この PC）の名乗りも変わらない。
    #[test]
    fn 同時に聞いても相手が混ざらない() {
        let mine = plan_live::me();
        let odd: Vec<String> = std::thread::scope(|s| {
            let all: Vec<_> = (0..8)
                .map(|i| {
                    s.spawn(move || {
                        let (name, want) = (format!("人{i}"), ["view", "schedule", "edit"][i % 3]);
                        let p = peer(&name, true);
                        p.mode.set(&json!(want), &json!({"canEdit": true, "canSchedule": true})).unwrap();
                        let ask = || with(Some(p.clone()), || (plan_live::me(), access_service::mode()));
                        let right = ((name.clone(), format!("{name}-PC")), want.to_string());
                        (0..200).map(|_| ask()).filter(|got| *got != right).map(|got| format!("{got:?}")).collect::<Vec<_>>()
                    })
                })
                .collect();
            all.into_iter().flat_map(|h| h.join().unwrap()).collect()
        });
        assert_eq!(odd, Vec::<String>::new());
        assert_eq!(plan_live::me(), mine);
    }

    #[test]
    fn 途中で落ちても次の人へ名乗りを残さず裏の糸へは頼んだときだけ運ぶ() {
        let p = peer("甲", true);
        let fell = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            with(Some(p.clone()), || panic!("途中で落ちる（この字は試験の一部）"))
        }));
        assert!(fell.is_err() && now().is_none());
        with(Some(p), || {
            let name = || now().map(|p| p.login.clone());
            assert_eq!(std::thread::spawn(name).join().unwrap(), None);
            assert_eq!(std::thread::spawn(carry(name)).join().unwrap(), Some("甲".into()));
        });
    }

    #[test]
    fn 許可していない相手は見るだけ() {
        let all = json!({"canEdit": true, "canSchedule": true, "canFieldReorder": true, "fieldReorderEquipment": "*", "role": "開発者",
                         "masterEdit": "編集可", "masterEditStored": "編集可", "columnEdit": "編集可", "matchedId": 3});
        let f = look_only(all);
        assert_eq!(crate::access_state::allowed_modes(&f).unwrap(), ["view"]);
        assert!(!crate::roles::role_can(&f["role"], "demo:use", &json!("")), "{f}");
    }

    /// 相手が本文で名乗った人の名前は使わない（窓からは今までどおり使う）。
    #[test]
    fn 本文の名乗りでなりすませない() {
        let x = json!({"user_id": "社長", "pc_name": "社長室"}).as_object().cloned().unwrap();
        use crate::master_http::{pc_name_or, user_id};
        assert_eq!((user_id(&x), pc_name_or(&x, "自分のPC")), ("社長".into(), "社長室".into()));
        with(Some(peer("乙", true)), || assert_eq!((user_id(&x), pc_name_or(&x, "乙-PC")), ("乙".into(), "乙-PC".into())));
    }
}
