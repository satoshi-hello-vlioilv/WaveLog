//! 共有の予定の写しを「取り直すか」の純粋な決め（§9.725）。`backend/schedule_snapshot.py` と同じ答えを試験表で確かめる。
//!
//! ファイル・時計・見張りの状態を読まない（読んだ値は引数）。**まだ誰も呼ばない**。取得そのもの（共有から手元へ写す）と見張りの状態は次の小段。

/// 手元の写しをそのまま使ってよいか（`snapshot_fresh`）。見かけが変わっていたら間隔の内側でも使わない。
#[allow(clippy::too_many_arguments)]
pub fn snapshot_fresh(
    enabled: bool,
    verified_at: f64,
    behind: bool,
    sig_now: Option<(i64, i64)>,
    sig_known: Option<(i64, i64)>,
    now: f64,
    interval_sec: f64,
    cache_exists: bool,
) -> bool {
    if !enabled || verified_at == 0.0 || behind {
        return false;
    }
    if let (Some(a), Some(b)) = (sig_now, sig_known) {
        if a != b {
            return false;
        }
    }
    if now - verified_at > interval_sec {
        return false;
    }
    cache_exists
}

/// 見張り1回ぶんの決め（`check_plan`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    Off,
    Paused,
    Unknown,
    Same,
    Fetch,
}

impl Check {
    pub fn word(self) -> &'static str {
        match self {
            Check::Off => "off",
            Check::Paused => "paused",
            Check::Unknown => "unknown",
            Check::Same => "same",
            Check::Fetch => "fetch",
        }
    }
}

/// `sig` は読む前に取った共有の見かけ・`shared_rev` は共有の改訂番号（読めなければ `None`）・`mine_rev` は手元の写しの改訂番号。
#[allow(clippy::too_many_arguments)]
pub fn check_plan(
    enabled: bool,
    configured: bool,
    paused: bool,
    behind: bool,
    shared_rev: Option<i64>,
    sig: Option<(i64, i64)>,
    sig_known: Option<(i64, i64)>,
    mine_rev: Option<i64>,
) -> Check {
    if !enabled || !configured {
        return Check::Off;
    }
    if paused && !behind {
        return Check::Paused;
    }
    let Some(rev) = shared_rev else { return Check::Unknown };
    let changed = matches!((sig, sig_known), (Some(a), Some(b)) if a != b);
    if !changed && mine_rev == Some(rev) && !behind {
        return Check::Same;
    }
    Check::Fetch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_snapshot_is_used_only_while_nothing_has_changed() {
        let f = |e, v, b, sn, sk, now, c| snapshot_fresh(e, v, b, sn, sk, now, 30.0, c);
        let s = Some((1, 2));
        assert!(f(true, 100.0, false, s, s, 110.0, true));
        assert!(!f(false, 100.0, false, s, s, 110.0, true), "見張らない");
        assert!(!f(true, 0.0, false, s, s, 110.0, true), "確かめたことが無い");
        assert!(!f(true, 100.0, true, s, s, 110.0, true), "書込役の番号に届いていない");
        assert!(!f(true, 100.0, false, Some((9, 9)), s, 110.0, true), "見かけが変わった");
        assert!(f(true, 100.0, false, None, s, 110.0, true), "見かけが確かめられないときは時間の窓で");
        assert!(!f(true, 100.0, false, s, s, 131.0, true), "間隔を過ぎた");
        assert!(!f(true, 100.0, false, s, s, 110.0, false), "写しが無い");
    }

    #[test]
    fn a_check_fetches_unless_the_numbers_and_the_look_agree() {
        let s = Some((1, 2));
        let c = |p, b, rev, sig, mine| check_plan(true, true, p, b, rev, sig, s, mine);
        assert_eq!(c(false, false, Some(5), s, Some(5)), Check::Same);
        assert_eq!(c(false, false, Some(5), Some((3, 3)), Some(5)), Check::Fetch, "番号が同じでも見かけが変われば取り直す");
        assert_eq!(c(false, false, Some(5), s, Some(4)), Check::Fetch);
        assert_eq!(c(false, false, Some(5), s, None), Check::Fetch);
        assert_eq!(c(false, true, Some(5), s, Some(5)), Check::Fetch, "書込役の番号に届くまで");
        assert_eq!(c(false, false, None, s, Some(5)), Check::Unknown);
        assert_eq!(c(true, false, Some(5), s, Some(5)), Check::Paused);
        assert_eq!(c(true, true, Some(5), s, Some(5)), Check::Fetch, "休み中でも届いていなければ確かめる");
        assert_eq!(check_plan(false, true, false, false, Some(5), s, s, Some(5)), Check::Off);
        assert_eq!(check_plan(true, false, false, false, Some(5), s, s, Some(5)), Check::Off);
    }
}
