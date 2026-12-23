//! 書込ガード: Rust の書き手が受けるマスタの書込を通してよいか（P4 の土台の3つ目・§9.745）。
//!
//! 書込のたびに ①切断 ②モード ③マスタ編集の段 を見て断る。Rust の書き手は**書く前に1回**呼び、
//! まだ Python が書く口（測定の記録の保存・削除）は、Python へ回す前に [`crate::routes::gate`] が呼ぶ（§9.808）。判定の骨格は [`crate::access_calc::write_decision`]・
//! マスタ編集の段は [`crate::edit_levels::master_write_check`]（どちらも試験表で Python と突き合わせてある）。ここは材料を集めて渡すだけ。
//!
//! 約束:
//!   * 読むだけの GET は通す（材料を読みに行かない）
//!   * 材料は**必要になるまで読まない**（権限はマスタ DB を開くので、切断・モードで断る書込のために開かない）
//!   * 切断の指示が読めないときは断らない（Python と同じ fail-open）
//!   * 書込役へ頼まれた予定の書込だけは [`relayed`]（頼んだ端末の切断だけを見る）。マスタの書込は常にこの端末の判定

use crate::access_calc::{write_decision, FIELD_REORDER};
use crate::edit_levels::{master_write_check, MASTER_WRITE_BLUEPRINTS};
use serde_json::Value;

/// 断った答え。`revoked` は切断で断ったときだけ（画面が理由を出す）。
#[derive(Debug, PartialEq)]
pub struct Denied {
    pub status: u16,
    pub error: String,
    pub revoked: Value,
}

/// 判定の材料（呼ぶまで読まない）。
pub struct Sources<'a> {
    pub mode: &'a dyn Fn() -> String,
    /// 効いている切断の指示（無ければ `null`）。
    pub revoked: &'a dyn Fn() -> Value,
    /// この端末の権限（`role`・`masterEditStored`・`canFieldReorder`…）。
    pub flags: &'a dyn Fn() -> Value,
}

/// 通すなら `None`、断るなら理由。`endpoint` は `<Blueprint>.<関数名>`（Python の `request.endpoint` と同じ綴り）。
pub fn check(src: &Sources, method: &str, blueprint: &str, endpoint: &str) -> Option<Denied> {
    if method == "GET" {
        return None; // 読むだけは材料を読みに行かない
    }
    let revoked = (src.revoked)();
    let mode = (src.mode)();
    // 編集モードから並べ替えられるのは現場段取りの端末だけ（ほかの口では権限を読まない）
    let field =
        mode == "edit" && FIELD_REORDER.contains(&endpoint) && (src.flags)().get("canFieldReorder").is_some_and(crate::pyish::truthy);
    let decide = |reason: Option<&str>| write_decision(method, Some(endpoint), Some(blueprint), &mode, &revoked, false, reason, field);
    // まず「マスタ編集の段」なしで見る。ほかの門（切断・モード）で断るなら権限を読まずに済む（権限はマスタ DB を開くので）。
    let (status, error, rev) = decide(None);
    if status != 0 {
        return Some(Denied { status, error, revoked: rev });
    }
    if !MASTER_WRITE_BLUEPRINTS.contains(&blueprint) {
        return None;
    }
    let flags = (src.flags)();
    let get = |k: &str| flags.get(k).cloned().unwrap_or(Value::Null);
    let (ok, why) = master_write_check(&get("role"), &get("masterEditStored"), &Value::from(blueprint), &Value::from(endpoint));
    if ok {
        return None;
    }
    // 理由を渡して、`write_decision` の順（モードの門より後）で断る。モードが許す書込にだけ段の理由が付く。
    let (status, error, rev) = decide(Some(&why));
    (status != 0).then_some(Denied { status, error, revoked: rev })
}

/// 書込役が頼まれた書込: 頼んだ端末が切断されていれば断る。モードの門は頼んだ端末が自分で通っている
/// （書込役のモードで見直すと、書込役は編集モードのことが多いので予定の書込が全部断られる）。
pub fn relayed(blueprint: &str, endpoint: &str, login: &str, pc: &str) -> Option<Denied> {
    let revoked = revocation_of(&Value::from(login), &Value::from(pc));
    let (status, error, revoked) = write_decision("POST", Some(endpoint), Some(blueprint), "", &revoked, true, None, false);
    (status != 0).then_some(Denied { status, error, revoked })
}

/// この端末の実環境の材料で判定する。
pub fn live(method: &str, blueprint: &str, endpoint: &str) -> Option<Denied> {
    check(
        &Sources { mode: &crate::access_service::mode, revoked: &revocation, flags: &crate::plan_live::live_flags },
        method,
        blueprint,
        endpoint,
    )
}

/// この端末が切断されていれば断る（モードの切り替え＝Blueprint を持たない口のため）。
pub fn cut_off() -> Option<Denied> {
    let revoked = revocation();
    let (status, error, revoked) = write_decision("POST", None, None, "", &revoked, false, None, false);
    (status != 0).then_some(Denied { status, error, revoked })
}

/// この端末に効いている切断の指示（無ければ `null`・読めなければ止めない）。
pub fn revocation() -> Value {
    let info = crate::plan_live::pc_info();
    revocation_of(&crate::identity::current_login_id(&crate::plan_live::login_values), info.get("name").unwrap_or(&Value::Null))
}

/// 名乗り（ログイン ID・PC 名）の端末に効いている切断の指示（無ければ `null`）。
fn revocation_of(login: &Value, pc: &Value) -> Value {
    let Some((dir, _)) = crate::presence_service::place() else { return Value::Null };
    let key = crate::presence_calc::terminal_key(login, pc);
    crate::presence_files::revocation(&dir, &key, chrono::Local::now().naive_local()).unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::Cell;

    fn run(method: &str, bp: &str, ep: &str, mode: &str, revoked: Value, role: &str, level: &str) -> (Option<Denied>, usize) {
        let flags_calls = Cell::new(0usize);
        let m = || mode.to_string();
        let r = || revoked.clone();
        let f = || {
            flags_calls.set(flags_calls.get() + 1);
            json!({"role": role, "masterEditStored": level})
        };
        let d = check(&Sources { mode: &m, revoked: &r, flags: &f }, method, bp, ep);
        (d, flags_calls.get())
    }

    #[test]
    fn 読むだけは通し_材料を読まない() {
        let (d, n) = run("GET", "masters", "masters.x", "view", json!({"by": "a"}), "一般ユーザー", "非表示");
        assert_eq!((d, n), (None, 0));
    }

    #[test]
    fn 編集モードで編集可なら通る() {
        let (d, _) = run("POST", "masters", "masters.choice_link_register", "edit", Value::Null, "開発者", "編集可");
        assert_eq!(d, None);
    }

    #[test]
    fn 閲覧モードは断る() {
        let (d, _) = run("POST", "masters", "masters.choice_link_register", "view", Value::Null, "開発者", "編集可");
        let d = d.expect("断る");
        assert_eq!(d.status, 403);
        assert_eq!(d.error, "現在のモードでは、この操作は実行できません。");
    }

    #[test]
    fn マスタ編集の段が閲覧のみなら理由を言って断る() {
        let (d, _) = run("POST", "masters", "masters.choice_link_register", "edit", Value::Null, "開発者", "閲覧のみ");
        let d = d.expect("断る");
        assert_eq!(d.status, 403);
        assert!(d.error.contains("マスタ編集は「閲覧のみ」"), "{}", d.error);
    }

    #[test]
    fn 見せ方の保存は段が閲覧のみでも通る() {
        let (d, _) = run("POST", "masters", "masters.column_layout_master_save", "edit", Value::Null, "開発者", "閲覧のみ");
        assert_eq!(d, None);
    }

    #[test]
    fn 切断されていれば書込を断り_理由を渡す() {
        let rev = json!({"by": "管理者", "byPc": "P9", "reason": "試験", "remainingSec": 130});
        let (d, _) = run("POST", "masters", "masters.choice_link_register", "edit", rev.clone(), "開発者", "編集可");
        let d = d.expect("断る");
        assert_eq!(d.status, 403);
        assert!(
            d.error.contains("接続を解除されています") && d.error.contains("あと約3分") && d.error.contains("理由: 試験"),
            "{}",
            d.error
        );
        assert_eq!(d.revoked, rev);
    }

    #[test]
    fn モードで断る書込では権限を読みに行かない() {
        let (d, n) = run("POST", "masters", "masters.choice_link_register", "view", Value::Null, "開発者", "編集可");
        assert!(d.is_some());
        assert_eq!(n, 0);
    }

    #[test]
    fn マスタ以外の書込では権限を読みに行かない() {
        let (d, n) = run("POST", "schedule", "schedule.plan_add", "schedule", Value::Null, "一般ユーザー", "非表示");
        assert_eq!(d, None);
        assert_eq!(n, 0);
    }
}
