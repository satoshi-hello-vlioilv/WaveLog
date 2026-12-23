"""oracle_who.py: 消す前の Python の「この操作をしたのは誰か」（`access_mode.request_user_id`・§9.808 で Rust へ）。

凍結した書き手の写し（`*_oracle.py`）だけが読む。製品の答えは Rust の`master_http::user_id()`。
"""
import getpass


def request_user_id(x):
    """本文の名乗り → この端末の人（50字まで）。"""
    for k in ('user_id', 'userId', 'updated_by', '更新者ID'):
        v = str((x or {}).get(k) or '').strip()
        if v:
            return v[:50]
    return getpass.getuser()[:50]
