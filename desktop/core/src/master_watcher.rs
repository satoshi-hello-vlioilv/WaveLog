//! 共有のマスタの見張り（§9.930）: ほかの PC が直したマスタを、開いたままの PC にも届ける。
//!
//! 前は、受け口を開けた PC（§9.838）のほかは「起動したとき」と「自分が書いたとき」しか共有を取り込まず、何日も開いたままの PC には
//! 担当者・設備・紙の配置の変更が届かなかった。30秒ごとにファイルの見かけ（時刻と大きさ）だけを見て、変わったときだけ改訂番号を見比べて
//! 取り込む（[`crate::master_write::catch_up`]）。マスタを共有に置いていなければ何もしない。

use crate::mirror_service::app_log;
use crate::mirror_state::Level;
use crate::plan_prep::sig_of;
use crate::schedule_watch::Sig;
use serde_json::{json, Value};
use std::sync::{Mutex, Once};
use std::time::Duration;

const EVERY: Duration = Duration::from_secs(30);

/// 前に確かめ終えたときの共有の見かけと、確かめられない理由（同じ理由を30秒ごとに記録しない）。
#[derive(Default)]
struct Seen {
    sig: Option<Sig>,
    why: String,
}

static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

/// 1回見る。取り込んだら true。確かめられなければ覚えず、次の周回でまた確かめる。
pub fn look() -> bool {
    let mut g = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let seen = g.get_or_insert_with(Seen::default);
    let Some(share) = crate::master_service::current_share() else { return false };
    let sig = sig_of(&share.src); // **読む前に**取る（読んでいるあいだの変更を見落とさない）
    if sig.is_some() && sig == seen.sig {
        return false;
    }
    match crate::master_write::catch_up() {
        Ok(pulled) => {
            if !std::mem::take(&mut seen.why).is_empty() {
                app_log(Level::Info, "共有のマスタ: また確かめられるようになりました");
            }
            if pulled {
                app_log(Level::Info, "共有のマスタ: ほかの PC が直した内容を取り込みました");
            }
            seen.sig = sig;
            pulled
        }
        Err(e) => {
            let why = e.to_string();
            if seen.why != why {
                app_log(Level::Warning, &format!("共有のマスタを確かめられません（手元の写しで続け、30秒ごとに確かめ直します）: {why}"));
                seen.why = why;
            }
            false
        }
    }
}

/// `GET /api/masters/fresh`: 共有のマスタを**いま**取り込む。マスタの行を直す画面が、保存の直前に頼む（§9.932）。
/// 30秒ごとの見張りを待つと、そのあいだにほかの PC が直した欄を古い値で上書きする。確かめられなければ 503（古い行のまま書かせない）。
pub fn fresh_get(_: &crate::Ask) -> crate::Reply {
    match crate::master_write::catch_up() {
        Ok(pulled) => crate::Reply::json(200, &json!({"ok": true, "pulled": pulled})),
        Err(e) => crate::Reply::json(503, &json!({"error": format!("共有のマスタの最新を確かめられません: {e}")})),
    }
}

/// 見張りを始める（起動のときに1回）。
pub fn start() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(|| loop {
            std::thread::sleep(EVERY);
            look();
        });
    });
}

/// いま開いているマスタの見かけ。画面は「生きている」の答えで受け取り、変わっていたら覚えた設定を読み直す。
pub fn beat() -> Value {
    crate::datasource::dbs().and_then(|d| sig_of(&d.master_path)).map_or(Value::Null, |(t, n)| json!(format!("{t}-{n}")))
}
