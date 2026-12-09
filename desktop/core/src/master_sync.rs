//! 共有マスタの取り込み・押し出し（`backend/master_share.py` の `_read_revision`・`_pull`・`_settle_pending`・`_mark_pending`・
//! `_keep_aside`・`_bump_revision`）の**純粋な判定**（§9.671）。ファイルの有無・改訂番号・印の中身を引数で受け、
//! 「何をするか」と書く字だけ返す。
//!
//! 答えの正は Python で、試験表（`master_sync`・`tests/lib/parity_cases.py`）で突き合わせる。**まだ誰も呼ばない**。
//! 実際に写す・置き換える・SQLite を開く・錠を取る側は Python のまま。
//! 改訂番号は SQLite の TEXT 列の字（Python の `int()` が読む形のうち、符号・数字・桁区切りの `_` だけ）。

use crate::master_lock::isoformat;
use chrono::NaiveDateTime;
use serde_json::{json, Map, Value};

/// 送り直せたときに画面へ知らせる字。
pub const RESENT_NOTE: &str = "前に書き出せなかったマスタの変更を、共有へ送り直しました。";

/// 改訂番号の字（空・無しは0）。読めない字は None（Python は例外 → 緩い読みは0・厳密な読みは「届かない」）。
pub fn parse_revision(text: Option<&str>) -> Option<i64> {
    let t = text.unwrap_or("").trim();
    if t.is_empty() {
        return Some(0);
    }
    let (neg, digits) = match t.as_bytes()[0] {
        b'-' => (true, &t[1..]),
        b'+' => (false, &t[1..]),
        _ => (false, t),
    };
    let ok = !digits.is_empty()
        && !digits.starts_with('_')
        && !digits.ends_with('_')
        && !digits.contains("__")
        && digits.bytes().all(|c| c.is_ascii_digit() || c == b'_');
    if !ok {
        return None;
    }
    let n: i64 = digits.replace('_', "").parse().ok()?;
    Some(if neg { -n } else { n })
}

/// 取り込みの手順（Python の `_pull`）。
#[derive(Debug, PartialEq, Eq)]
pub enum Pull {
    /// 何もしない（番号が同じ・共有に無い初回）。
    Skip,
    /// 共有の存在を確かめられなかった（取り込まない・投げる）。
    Unavailable,
    /// 共有から写しへ取り込む。
    Copy,
}

pub fn pull_plan(force: bool, shared_rev: i64, mirror_rev: i64, found: Option<bool>) -> Pull {
    if !force && shared_rev == mirror_rev {
        return Pull::Skip;
    }
    match found {
        Some(false) => Pull::Skip,
        None => Pull::Unavailable,
        Some(true) => Pull::Copy,
    }
}

/// 書き出せていない変更の片付け方（Python の `_settle_pending`）。
#[derive(Debug, PartialEq, Eq)]
pub enum Settle {
    /// 印が無い（いつもどおり取り直す）。
    Nothing,
    /// 共有へ送り直す（共有が動いていない・共有にまだ無い）。
    Push,
    /// 共有が先に進んでいた（写しを控えへ逃がして取り直す）。
    Aside,
}

/// 共有へ届かない（存在を確かめられない・番号を読めない）。
#[derive(Debug, PartialEq, Eq)]
pub struct Unreachable;

/// `Err(Unreachable)` は共有へ届かない（存在を確かめられない・番号を読めない）。`shared_rev` は存在するとき読んだ番号（読めなければ None）。
pub fn settle_plan(pending: Option<&Map<String, Value>>, found: Option<bool>, shared_rev: Option<i64>) -> Result<Settle, Unreachable> {
    let Some(p) = pending.filter(|p| !p.is_empty()) else { return Ok(Settle::Nothing) };
    match found {
        None => Err(Unreachable),
        Some(false) => Ok(Settle::Push),
        Some(true) => {
            let rev = shared_rev.ok_or(Unreachable)?;
            Ok(if p.get("base").and_then(Value::as_i64) == Some(rev) { Settle::Push } else { Settle::Aside })
        }
    }
}

/// 控えへ逃がしたときに知らせる字。
pub fn aside_note(aside: &str) -> String {
    format!(
        "前に書き出せなかったマスタの変更は、そのあいだに他の端末が共有のマスタを書き換えていたため送り直せませんでした。\
         共有の内容を取り込み、この端末の変更は控えのファイルに残しました: {aside}"
    )
}

/// 控えのファイルの名前（Python の `_keep_aside`）。
pub fn aside_name(now: NaiveDateTime) -> String {
    format!("master.unpushed.{}.sqlite3", now.format("%Y%m%d-%H%M%S"))
}

/// 書き出せていない印の中身（Python の `_mark_pending`）。積み重ねても土台は最初の1回のまま・理由は300字まで。
pub fn pending_mark(old: Option<&Map<String, Value>>, base: i64, now: NaiveDateTime, error: &str) -> Value {
    let base = old.filter(|o| !o.is_empty()).map_or(json!(base), |o| o.get("base").cloned().unwrap_or(json!(base)));
    json!({"base": base, "at": isoformat(now), "error": error.chars().take(300).collect::<String>()})
}

/// 改訂番号を進めたときに書く値（番号・更新者〈50字まで〉・更新時刻。Python の `_bump_revision`）。
pub fn bump(prev: i64, uid: &str, now: NaiveDateTime) -> (i64, String, String) {
    (prev + 1, uid.chars().take(50).collect(), isoformat(now))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revision_text() {
        assert_eq!(parse_revision(None), Some(0));
        assert_eq!(parse_revision(Some(" 12 ")), Some(12));
        assert_eq!(parse_revision(Some("1_0")), Some(10));
        assert_eq!(parse_revision(Some("1.5")), None);
        assert_eq!(parse_revision(Some("-3")), Some(-3));
    }

    #[test]
    fn plans() {
        assert_eq!(pull_plan(false, 3, 3, None), Pull::Skip);
        assert_eq!(pull_plan(true, 3, 3, None), Pull::Unavailable);
        assert_eq!(pull_plan(true, 0, 9, Some(false)), Pull::Skip);
        assert_eq!(pull_plan(false, 4, 3, Some(true)), Pull::Copy);
        let p = json!({"base": 5}).as_object().cloned();
        assert_eq!(settle_plan(p.as_ref(), Some(true), Some(5)), Ok(Settle::Push));
        assert_eq!(settle_plan(p.as_ref(), Some(true), Some(6)), Ok(Settle::Aside));
        assert_eq!(settle_plan(p.as_ref(), Some(true), None), Err(Unreachable));
        assert_eq!(settle_plan(p.as_ref(), None, None), Err(Unreachable));
        assert_eq!(settle_plan(None, None, None), Ok(Settle::Nothing));
    }
}
