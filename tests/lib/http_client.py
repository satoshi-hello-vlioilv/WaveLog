"""網のプロセスの外に居る本物のアプリ（ランナーが立てた入口）へ HTTP で聞く。

答えは `status_code`・`get_json()`・`text` で読む。
"""
import json
import urllib.error
import urllib.parse
import urllib.request

BASE = 'http://127.0.0.1:5029'


class Reply:
    def __init__(self, status, raw):
        self.status_code, self._raw = status, raw

    def get_json(self):
        return json.loads(self._raw.decode('utf-8') or '{}')

    @property
    def text(self):
        return self._raw.decode('utf-8', 'replace')


def ask(method, path, body=None):
    data = None if body is None else json.dumps(body, ensure_ascii=False).encode('utf-8')
    req = urllib.request.Request(BASE + urllib.parse.quote(path, safe='/?=&%'), data, {'Content-Type': 'application/json'}, method=method)
    try:
        with urllib.request.urlopen(req, timeout=60) as f:
            return Reply(f.status, f.read())
    except urllib.error.HTTPError as e:
        return Reply(e.code, e.read())


def get(path):
    return ask('GET', path)


def post(path, json=None):
    return ask('POST', path, json or {})
