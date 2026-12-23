"""core_call.py: Python から Rust（`wavelog_core`）を呼ぶ口（§9.661）。**呼ぶ道はここの1箇所**。

業務を Rust へ移すと、Python の呼び手が Rust の答え（写しの読み口など）を使う場面が出る。道は2つあり、答えは同じ
（Rust が答えるルートの表＝`wavelog_core::routes::ROUTES`・Rust が答えない道は 404 `not_in_core`）:
  - デスクトップ版の窓: ポートが無いので、標準入出力の枠（`program/sidecar.py` の `CoreCalls`）で呼ぶ
  - 網・開発の入口: Rust の HTTP の入口（`WAVELOG_CORE_URL`・`tests/run_all.sh` が内側の Python へ渡す）で呼ぶ
どちらも無ければ`CoreUnavailable`（黙って空の答えにしない）。
"""
import json
import os
import time
import urllib.error
import urllib.request

ENV_URL = 'WAVELOG_CORE_URL'


class CoreUnavailable(RuntimeError):
    """Rust を呼べない（道が無い・届かない・時間切れ）。理由は文に入れる。"""


_transport = None


def set_transport(fn):
    """窓の枠など、HTTP 以外の道を名乗る（`fn(method, path, query, body, headers, timeout) -> (status, headers, body)`）。"""
    global _transport
    _transport = fn


def _http(method, path, query, body, headers, timeout):
    base = (os.environ.get(ENV_URL) or '').rstrip('/')
    if not base:
        raise CoreUnavailable(f'Rust を呼ぶ道がありません（窓の枠も {ENV_URL} も無い）')
    url = base + path + (('?' + query) if query else '')
    req = urllib.request.Request(url, data=body if body else None, method=method, headers=dict(headers or {}))
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))   # 社内のプロキシへ 127.0.0.1 宛てを送らない
    try:
        with opener.open(req, timeout=timeout) as r:
            return r.status, dict(r.headers), r.read()
    except urllib.error.HTTPError as e:                                      # 4xx/5xx も答え（呼び手が見る）
        return e.code, dict(e.headers), e.read()
    except (urllib.error.URLError, OSError) as e:
        raise CoreUnavailable(f'Rust へ届きません（{url}）: {e}') from e


def has_road():
    """Rust を呼ぶ道があるか（窓の枠か`WAVELOG_CORE_URL`）。無いのは、Rust の写す係がいない使い方（単発のスクリプト・Rust 抜きの開発・純粋な網）。"""
    return bool(_transport or os.environ.get(ENV_URL))


def call(method, path, query='', body=b'', headers=None, timeout=30.0):
    """Rust のルートを呼ぶ → (status, headers, body)。道が無い・届かない・時間切れは`CoreUnavailable`。"""
    fn = _transport or _http
    return fn(method.upper(), path, query or '', body or b'', headers or {}, timeout)


def get_json(path, query='', timeout=30.0):
    """GET して JSON として読む → (status, 値)。JSON でない答えは`CoreUnavailable`。"""
    status, _h, body = call('GET', path, query, timeout=timeout)
    try:
        return status, json.loads(body.decode('utf-8'))
    except ValueError as e:
        raise CoreUnavailable(f'Rust の答えが JSON ではありません（{path}・{status}）') from e


def wait_ready(sec=30.0):
    """Rust が答えるようになるまで待つ（起動の裏の糸だけが使う。網の入口では Python のほうが先に立つ）。答えたら True。"""
    end = time.monotonic() + sec
    while has_road():
        try:
            if get_json('/__core/ping', timeout=5.0)[0] == 200:
                return True
        except CoreUnavailable:
            pass   # まだ立っていない
        if time.monotonic() >= end:
            break
        time.sleep(0.5)
    return False


def core_op(path, body, timeout=60.0):
    """Rust の口（`POST /__core/…`・`{op, …}`）を呼んで答えを返す。断り・失敗はその文の`ValueError`。"""
    status, _h, raw = call('POST', path, body=json.dumps(body, ensure_ascii=False).encode('utf-8'),
                           headers={'Content-Type': 'application/json'}, timeout=timeout)
    try:
        out = json.loads(raw.decode('utf-8'))
    except ValueError as e:
        raise CoreUnavailable(f'Rust の答えが JSON ではありません（{path}・{status}）') from e
    if status == 200 and isinstance(out, dict) and out.get('ok'):
        return out
    raise ValueError(str((out.get('error') if isinstance(out, dict) else '') or f'Rust が {status} を返しました（{path}）'))
