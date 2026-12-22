"""網のプロセスの外に居る本物のアプリ（ランナーが立てた入口）へ HTTP で聞く。

予定の口は Rust が答えるので、網の中で Flask を直に呼ぶ `test_client()` では届かない（§9.735・§9.792）。
使い方と答えの形（`status_code`・`get_json()`）はそれと同じ。
"""
import json
import os
import urllib.error
import urllib.parse
import urllib.request

BASE = os.environ.setdefault('WAVELOG_CORE_URL', 'http://127.0.0.1:5029')


class Reply:
    def __init__(self, status, raw):
        self.status_code, self._raw = status, raw

    def get_json(self):
        return json.loads(self._raw.decode('utf-8') or '{}')


def _ask(path, body=None):
    data = None if body is None else json.dumps(body).encode('utf-8')
    req = urllib.request.Request(BASE + urllib.parse.quote(path, safe='/?=&%'), data, {'Content-Type': 'application/json'})
    try:
        with urllib.request.urlopen(req, timeout=60) as f:
            return Reply(f.status, f.read())
    except urllib.error.HTTPError as e:
        return Reply(e.code, e.read())


def get(path):
    return _ask(path)


def post(path, json=None):
    return _ask(path, json or {})
