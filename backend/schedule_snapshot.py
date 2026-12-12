"""schedule_snapshot.py: 共有の予定の写しを「取り直すか」の純粋な決め（§9.725）。

`schedule_sync`（共有ファイル・錠・見張りの状態）から**決めるところだけ**を切り出した。ファイル・時計・状態を読まない
（読んだ値は引数で受ける）ので、Rust の`schedule_snapshot.rs`と同じ答えを試験表で突き合わせられる。呼び手は`schedule_sync`。
"""


def snapshot_fresh(enabled, verified_at, behind, sig_now, sig_known, now, interval_sec, cache_exists):
    """手元の写しをそのまま使ってよいか（`_snapshot_is_fresh`）。見かけが変わっていたら間隔の内側でも使わない。"""
    if not enabled:
        return False
    if not verified_at:
        return False
    if behind:
        return False
    if sig_now is not None and sig_known is not None and sig_now != sig_known:
        return False
    if (now - verified_at) > interval_sec:
        return False
    return bool(cache_exists)


def check_plan(enabled, configured, paused, behind, shared_rev, sig, sig_known, mine_rev):
    """1回ぶんの見張りの決め（`watch_check`）: 'off'／'paused'／'unknown'（共有を読めない）／'same'／'fetch'（取り直す）。

    `sig`は読む前に取った共有の見かけ、`shared_rev`は共有の改訂番号（読めなければ None）、`mine_rev`は手元の写しの改訂番号。"""
    if not enabled:
        return 'off'
    if not configured:
        return 'off'
    if paused and not behind:
        return 'paused'
    if shared_rev is None:
        return 'unknown'
    changed = (sig is not None and sig_known is not None and sig != sig_known)
    if not changed and mine_rev is not None and mine_rev == shared_rev and not behind:
        return 'same'
    return 'fetch'

