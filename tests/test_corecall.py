#!/usr/bin/env python3
"""test_corecall.py: Python から Rust を呼ぶ口 `backend/core_call.py`（§9.661）。

窓は標準入出力の枠（`sidecar.CoreCalls`）、網は HTTP（`WAVELOG_CORE_URL`）で、同じ口へ届く。ここで見るのは:
 1. HTTP の道: 動いている Rust の入口（5029）の `/__core/ping` に届き、`by: rust` と答える
 2. 道が無ければ黙らず`CoreUnavailable`（空の答えにしない）／届かない先も同じ
 3. 枠の道: 呼んだ糸が答えを待ち、`serve()` が読んだ cid つきの枠を持ち主へ渡す（問い合わせとして Flask へ回さない）
 4. 時間切れ・待っていない番号の答えは捨てる（詰まらない）
"""
import io
import json
import os
import pathlib
import sys
import threading

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
import apppath  # noqa: F401,E402  `program/` を探索先へ（§9.404）
import sidecar  # noqa: E402
from backend import core_call  # noqa: E402

R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


def raises(fn):
    try:
        fn()
    except core_call.CoreUnavailable as e:
        return str(e)
    return None


# 1) HTTP の道
os.environ[core_call.ENV_URL] = 'http://127.0.0.1:5029'
st, doc = core_call.get_json('/__core/ping')
rec('1: HTTP で Rust の /__core/ping に届く', st == 200 and doc == {'ok': True, 'by': 'rust'}, f'{st} {doc}')

# 2) 道が無い・届かない
del os.environ[core_call.ENV_URL]
why = raises(lambda: core_call.call('GET', '/__core/ping'))
rec('2: 道が無ければ CoreUnavailable（理由に環境変数の名前）', why and core_call.ENV_URL in why, why)
os.environ[core_call.ENV_URL] = 'http://127.0.0.1:9'
why = raises(lambda: core_call.call('GET', '/__core/ping', timeout=3))
rec('2: 届かない先も CoreUnavailable', bool(why), why)
del os.environ[core_call.ENV_URL]


# 3) 枠の道（Rust の役を別の糸が演じる）
class FakeWriter:
    def __init__(self):
        self.sent = []
        self.cv = threading.Condition()

    def send(self, head, body=b''):
        with self.cv:
            self.sent.append((head, body))
            self.cv.notify_all()


w = FakeWriter()
calls = sidecar.CoreCalls(w)
calls.opened = True        # 窓へ「準備できた」を書いたあとの状態（その前は問い合わせない・§9.758。試験は test_sidecar）
core_call.set_transport(calls.call)
got = {}


def caller():
    got['r'] = core_call.call('POST', '/x', 'a=1', b'BODY', {'X-T': '1'}, timeout=10)


t = threading.Thread(target=caller)
t.start()
with w.cv:
    w.cv.wait_for(lambda: w.sent, 10)
head, body = w.sent[0]
rec('3: 呼び出しは cid つきの枠で出る（method/path/query/headers/本文）',
    head.get('cid') == 1 and head['method'] == 'POST' and head['path'] == '/x' and head['query'] == 'a=1'
    and head['headers'] == {'X-T': '1'} and body == b'BODY', json.dumps(head))
# Rust の答えを、serve() が読む入力へ流す（Flask へ回してはいけない）
reply = json.dumps({'cid': head['cid'], 'status': 201, 'headers': [['Content-Type', 'text/plain']], 'len': 2}).encode() + b'\nok'


class NoApp:
    def __call__(self, *a, **k):
        raise AssertionError('cid つきの枠が問い合わせとして Flask へ回った')


sidecar.serve(NoApp(), io.BytesIO(reply), FakeWriter(), calls=calls)
t.join(10)
st, hd, bd = got.get('r', (None, None, None))
rec('3: 答えは呼んだ糸へ返る（状態・見出し・本文）', st == 201 and hd.get('Content-Type') == 'text/plain' and bd == b'ok', str(got))

# 4) 時間切れ・待っていない番号
why = raises(lambda: core_call.call('GET', '/slow', timeout=0.3))
rec('4: 答えが来なければ時間切れで CoreUnavailable', bool(why) and '/slow' in why, why)
rec('4: 待っていない番号の答えは捨てる（詰まらない）', calls.deliver({'cid': 999, 'status': 200, 'headers': []}, b'') is False)
rec('4: 時間切れの後に溜まった待ちが残らない', not calls.pending, str(calls.pending))
core_call.set_transport(None)

print(f'== {sum(R)}/{len(R)} PASS ==')
sys.exit(0 if all(R) else 1)
