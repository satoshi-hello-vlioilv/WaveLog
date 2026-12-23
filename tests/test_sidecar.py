#!/usr/bin/env python3
"""test_sidecar.py: デスクトップ版の窓口（`program/sidecar.py`・§9.544・評価関数 E3／E4）。

============================================================
なぜ要るか
------------------------------------------------------------
デスクトップ版は画面のポートを開かず、窓（Tauri）が Python を子として起こして
**標準入出力の枠**で問い合わせる。移行で崩してはいけないのは2つ。

 E3 **答えが同じ**であること——ポートの版（Flask をそのまま呼ぶ）と1バイトも
    違わない。違えば、画面の JS は同じなのに片方だけで壊れる。本物の子プロセスへ
    パイプで送った答えを、同じアプリへ直接送った答えと突き合わせる
    （HTML・部品・連結した CSS・API・404・400 の理由・日本語の問い合わせ・
    約200KB の日本語の POST・40本同時）。
 E4 **窓を閉じたら片付けて終わる**こと——ブラウザ版はタブが0件になって8秒後に
    `watchdog.teardown()`（書込役・編集セッション・在席）を通って終わる。
    デスクトップ版は標準入力が閉じたのを見て**同じ片付けを通る**。片付けないと、
    他の端末が共有の目印の期限（既定90秒）まで待たされる（§9.301 ①）。

枠そのものの約束も固める: 壊れた行を捨てて続ける・print や子プロセスの出力が
枠に混ざらない（fd 1 を標準エラーへ向け直す）。

書込役・編集セッションの片付けは窓の Rust（`schedule_owner::leave()`・§9.792）で、`test_scowner`が見る。
============================================================
"""
import hashlib
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse

ROOT = pathlib.Path(__file__).resolve().parent.parent
# 窓口と同じ「この端末の作業場所」を使う（在席の手元の置き場・ログを同じ所で見る）。
# **backend を読む前に**決める（paths は最初の答えを覚える）。
LOCAL = pathlib.Path(tempfile.mkdtemp(prefix='wl-sidecar-'))
os.environ['LOCALAPPDATA'] = str(LOCAL)
sys.path.insert(0, str(ROOT))

import apppath  # noqa: F401,E402 `program/` を探索先へ（§9.404）


def _prepare_master():
    """このプロセスが app を読むより前に、別のプロセスでマスタ（`db/master.sqlite3`）を用意する。

    データソースの役割（仕掛・品質…）は読み込むときに決まり、初期の中身は最初の問い合わせで作られる。まっさらな取得（CI）では
    この試験の側も子プロセスも役割の無いまま起動し、答えが食い違う。以前は先に回る別の試験が偶然用意していた（§9.665）。"""
    code = ('import sys; sys.path.insert(0, %r); import apppath, app; c = app.app.test_client(); '
            'c.get("/api/access-mode"); c.post("/api/measurement/backup", json={})' % str(pathlib.Path(__file__).resolve().parent))
    subprocess.run([sys.executable, '-c', code], cwd=ROOT, capture_output=True, timeout=120)


_prepare_master()
import app as flask_app  # noqa: E402
import sidecar  # noqa: E402  program/sidecar.py（枠の読み書き・fd の向け直し）
from backend import presence  # noqa: E402
from backend.routes.measurement import _CHOICE_KEYS  # noqa: E402
from backend.access_mode import current_login_id, current_pc_name  # noqa: E402
from backend.watchdog import TEARDOWN_BUDGET_SEC  # noqa: E402

R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + detail) if detail else ''))


def note(text):
    print('INFO: ' + text)


class Side:
    """本物の子プロセス（`python program/sidecar.py`）と枠で話す係。"""

    def __init__(self):
        self.err_path = LOCAL / 'sidecar_stderr.log'
        self.err = open(self.err_path, 'wb')
        env = dict(os.environ, PYTHONIOENCODING='utf-8')
        self.p = subprocess.Popen([sys.executable, '-X', 'utf8', 'program/sidecar.py'], cwd=ROOT,
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=self.err, env=env)
        self.replies, self.notices = {}, []
        self.early_core = []            # 「準備できた」より前に届いた Rust への問い合わせ（あってはならない・§9.758）
        self.cv = threading.Condition()
        self.next = 1
        self.lingers = False
        self.wlock = threading.Lock()
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        while True:
            f = sidecar.read_frame(self.p.stdout)
            if f is None:
                break
            head, body = f
            if head.get('cid'):
                with self.cv:
                    if not any(n.get('event') == 'ready' for n in self.notices):
                        self.early_core.append(head.get('path'))
                # 窓の役: Python が Rust（写す係）を呼ぶ逆向きの呼び出しには答える（答えないと呼んだ糸が時間切れまで待つ・§9.664）
                self._answer_core(head, body)
                continue
            with self.cv:
                if head.get('id'):
                    self.replies[head['id']] = (head, body)
                else:
                    self.notices.append(head)
                self.cv.notify_all()
        with self.cv:
            self.notices.append({'event': 'eof'})
            self.cv.notify_all()

    def _answer_core(self, head, req=b''):
        """Rust の代役: 写す係は何も写していない・対象も無い、と答える。在席の口は届いた`dir`・端末から在席のファイルだけ置く
        （中身の書き方は Rust の試験が見る・ここが見るのは「ハートビートが口を呼び、置き場を渡すこと」）。"""
        wrote = False
        if head.get('path') == '/__core/presence/touch':
            q = json.loads(req.decode('utf-8') or '{}')
            d = pathlib.Path(q['dir'])
            d.mkdir(parents=True, exist_ok=True)
            (d / f"{q.get('pc')}@{q.get('login')}.json").write_text('{}', encoding='utf-8')
            wrote = True
        body = json.dumps({'ok': True, 'wrote': wrote, 'targets': [], 'items': {}, 'results': [], 'n': 0,
                           'created': 0, 'migrated': 0, 'choices': {k: [] for _, k in _CHOICE_KEYS}}).encode('utf-8')
        out = {'cid': head['cid'], 'status': 200, 'headers': [['Content-Type', 'application/json']], 'len': len(body)}
        self.raw(json.dumps(out).encode('utf-8') + b'\n' + body)

    def wait_event(self, names, timeout):
        end = time.monotonic() + timeout
        with self.cv:
            while True:
                hit = next((n for n in self.notices if n.get('event') in names), None)
                if hit or time.monotonic() > end:
                    return hit
                self.cv.wait(0.2)

    def raw(self, data):
        with self.wlock:
            self.p.stdin.write(data)
            self.p.stdin.flush()

    def ask(self, method, path, query='', body=b'', headers=None):
        with self.wlock:
            rid = self.next
            self.next += 1
        head = {'id': rid, 'method': method, 'path': path, 'query': query, 'headers': headers or {},
                'len': len(body)}
        self.raw(json.dumps(head, ensure_ascii=False).encode('utf-8') + b'\n' + body)
        return rid

    def reply(self, rid, timeout=60):
        end = time.monotonic() + timeout
        with self.cv:
            while rid not in self.replies and time.monotonic() < end:
                self.cv.wait(0.2)
            return self.replies.get(rid)

    def call(self, *a, **kw):
        return self.reply(self.ask(*a, **kw))

    def close(self, timeout=20):
        """入力を閉じる（窓を閉じたのと同じ）。→ 終わる命令が効くまでの秒数（効かなければ None）。
        効いたか＝終了コードが決まったか。Windows では、そのあと OS の後始末が済まずにプロセスだけ残ることがある
        （アプリの外の話・§9.793）ので、残ったかどうかは別に`self.lingers`で言う。"""
        t0 = time.monotonic()
        self.p.stdin.close()
        while time.monotonic() - t0 < timeout:
            if _exit_code(self.p) is not None:
                secs = time.monotonic() - t0
                try:
                    self.p.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    self.lingers = True
                return secs
            time.sleep(0.01)
        return None

    def kill(self):
        if self.p.poll() is None:
            self.p.kill()
            self.p.wait()
        self.err.close()


def digest(b):
    return hashlib.sha256(b or b'').hexdigest()[:12]


def header(h, name):
    for k, v in (h.get('headers') or []):
        if k.lower() == name.lower():
            return v
    return ''


def direct(method, path, query='', body=b'', headers=None):
    """同じアプリへ直接（ポートの版と同じ Flask の処理）。→ (状態, 種類, 本文, Cache-Control)"""
    r = flask_app.app.test_client().open(path, method=method, query_string=query, data=body,
                                         headers=headers or {})
    return r.status_code, r.headers.get('Content-Type', ''), r.get_data(), r.headers.get('Cache-Control', '')


def big_body():
    """本文の大きい POST（無い記録を消す＝何も書かない・答えは受け取った件数。途中で欠ければ JSON として読めない）。"""
    return json.dumps({'ids': [f'試験{i:05d}・日本語の設備・ｶﾅ・①' for i in range(4000)]}, ensure_ascii=False).encode('utf-8')


CASES = [
    # (名前, method, path, query, body, headers)
    ('部品（版付きの JS・長く使い回す）', 'GET', '/static/js/core/base.js', 't=1', b'', None),
    ('いまのモード', 'GET', '/api/access-mode', '', b'', None),
    ('無いところ（404）', 'GET', '/api/no-such-route', '', b'', None),
    ('400 の理由（日本語）', 'POST', '/api/measurement/backup', '', b'{}', {'Content-Type': 'application/json'}),
    ('約200KBの日本語の POST', 'POST', '/api/measurement/backup/delete', '', big_body(),
     {'Content-Type': 'application/json'}),
]


def check_answers(side):
    """E3: 同じ問い合わせへの答えが、直接呼んだときと1バイトも違わないか。"""
    same = 0
    for name, method, path, query, body, headers in CASES:
        got = side.call(method, path, query, body, headers)
        want = direct(method, path, query, body, headers)
        if got is None:
            rec(f'E3 {name}: 答えが返る', False, '60秒たっても答えない')
            continue
        h, b = got
        ok = (h['status'], header(h, 'Content-Type'), digest(b)) == (want[0], want[1], digest(want[2]))
        if path.startswith(('/static/', '/css/')):
            ok = ok and header(h, 'Cache-Control') == want[3]
        same += ok
        if not ok:
            print('   [診断] 窓口の答え', b[:300], '/ 直接', want[2][:300])
        rec(f'E3 {name}: 直接呼んだときと同じ答え', ok,
            f'{h["status"]} {len(b)}B {digest(b)} / 直接 {want[0]} {len(want[2])}B {digest(want[2])}')
    rec(f'E3 一致した割合 {same}/{len(CASES)}', same == len(CASES))
    # 問い合わせ文字: 日本語が化けずに届く（測定画面の材料は、受け取った設備名をそのまま答えに書く）
    eq = '無い設備・日本語＆％'
    h, b = side.call('GET', '/api/measurement/context', urllib.parse.urlencode({'equipment': eq})) or ({}, b'{}')
    got = ((json.loads(b).get('diagnostics') or {}).get('matches') or {}).get('設備マスタ_区分') or {}
    rec('E3 日本語の問い合わせ文字が化けずに届く', h.get('status') == 200 and got.get('equipment') == eq, f"{h.get('status')} {got}")
    # 40本同時（長い問い合わせが短いものを待たせない・番号で持ち主へ返る）
    want = direct('GET', '/api/access-mode')[2]
    ids = [side.ask('GET', '/api/access-mode', f'n={i}') for i in range(40)]
    got = [side.reply(i) for i in ids]
    ok = sum(1 for g in got if g and g[0]['status'] == 200 and g[1] == want)
    rec('E3 40本同時に送っても全部が番号どおりに同じ答え', ok == 40, f'{ok}/40')


def check_frames(side):
    """枠の約束: 壊れた行は捨てて続ける・print や子プロセスの出力が枠に混ざらない。"""
    side.raw(b'this is not json\n')
    side.raw(b'["not", "an", "object"]\n')
    r = side.call('GET', '/api/access-mode')
    rec('壊れた行（JSON でない・オブジェクトでない）を捨てて、次の問い合わせに答える',
        bool(r) and r[0]['status'] == 200)
    code = ('import sys, subprocess; sys.path.insert(0, {prog!r}); import sidecar; '
            'rin, out = sidecar.protocol_streams(); print("noise-print"); '
            'subprocess.run([sys.executable, "-c", "print(\\"child-noise\\")"]); '
            'sidecar.Writer(out).send({{"id": 0, "event": "probe"}})').format(prog=str(ROOT / 'program'))
    p = subprocess.run([sys.executable, '-c', code], cwd=ROOT, capture_output=True, timeout=60,
                       env=dict(os.environ, PYTHONIOENCODING='utf-8'))
    lines = p.stdout.splitlines()
    ok = len(lines) == 1 and json.loads(lines[0]).get('event') == 'probe'
    rec('print と子プロセスの出力は標準エラーへ行き、標準出力は枠だけ', ok and b'noise-print' in p.stderr
        and b'child-noise' in p.stderr, f'標準出力 {p.stdout[:80]!r}')


def _err_tail(side, n=6000):
    """終わらなかったとき、子の標準エラーの末尾を見せる（原因を次の実行で読めるように）。"""
    try:
        side.err.flush()
        return side.err_path.read_bytes()[-n:].decode('utf-8', 'replace')
    except OSError as e:
        return f'読めません: {e}'


def _exit_code(p):
    """終了コード（まだ決まっていなければ None）。Windows は、終わりかけのプロセスも決まった番号を答える（259＝STILL_ACTIVE）。"""
    if sys.platform != 'win32':
        return p.poll()
    import _winapi
    code = _winapi.GetExitCodeProcess(int(p._handle))
    return None if code == 259 else code


def _why_alive(p):
    """終わらない子は「終わる命令に届いていない」のか「命令は出たが OS の後始末が済まない」のか。残っている OS の糸も言う。"""
    if sys.platform != 'win32':
        return f'pid {p.pid}'
    code = _exit_code(p)
    ps = f'(Get-Process -Id {p.pid}).Threads | ForEach-Object {{ "$($_.Id) $($_.ThreadState) $($_.WaitReason)" }}'
    try:
        r = subprocess.run(['powershell', '-NoProfile', '-Command', ps], capture_output=True, text=True, timeout=20)
        threads = ' / '.join((r.stdout or r.stderr).split('\n'))[:900]
    except (OSError, subprocess.TimeoutExpired) as e:
        threads = f'糸を読めません: {e}'
    return f'終了コード {code}（None＝命令に届いていない）・糸: {threads}'


def check_core_gate():
    """§9.758: **準備できたを窓へ書くまでは、Rust への問い合わせの枠を1本も書かない**。窓は最初の知らせが
    「準備できた」か「起動できない」でなければ起動失敗と読む（`error`が無いと「理由不明」）。共有マスタのある PC では、
    起動の裏の糸（最初の取り込み）が準備できたより先に枠を書き、版を上げた直後に起動できなくなった。"""
    import io
    from backend.core_call import CoreUnavailable
    buf = io.BytesIO()
    calls = sidecar.CoreCalls(sidecar.Writer(buf))
    try:
        calls.call('POST', '/__core/master/startup', timeout=0.2)
        refused = False
    except CoreUnavailable:
        refused = True
    rec('準備できたの前は Rust へ問い合わせない（枠を1本も書かず、届かない扱いにする）', refused and buf.getvalue() == b'', repr(buf.getvalue()[:80]))
    calls.opened = True
    try:
        calls.call('POST', '/__core/master/startup', timeout=0.2)
    except CoreUnavailable:
        pass                            # 答える相手が居ないので時間切れになる。ここで見るのは枠が書かれたことだけ
    rec('準備できたのあとは枠を書く', b'/__core/master/startup' in buf.getvalue())


def check_hard_exit():
    """§9.683: 最後の1手（`_terminate_now`）が返らなくても、見張りが外から終わらせる（終了が止まったままにならない）。"""
    code = ('import os, time, sys; sys.path.insert(0, %r); import backend.watchdog as w; '
            'w.TEARDOWN_BUDGET_SEC = 0.2; w.HARD_EXIT_GRACE_SEC = 0.3; '
            'w._terminate_now = lambda c: time.sleep(60); w._exit("hard-exit-test", 3)') % str(ROOT)
    t0 = time.monotonic()
    try:
        p = subprocess.run([sys.executable, '-c', code], cwd=ROOT, capture_output=True, timeout=30,
                           env=dict(os.environ, PYTHONIOENCODING='utf-8'))
        rc, secs = p.returncode, time.monotonic() - t0
    except subprocess.TimeoutExpired:
        rc, secs = None, 30.0
    rec('終わる処理が止まっても、見張りが数秒で外から終わらせる', rc is not None and secs < 15, f'終了コード {rc}・{secs:.1f}秒')


def check_frozen_exit():
    """Python の実行権を握ったまま固まっても（Python の見張りは動けない）、C の見張りが止まった場所を書いて終わらせる。"""
    code = ('import ctypes, sys; sys.path.insert(0, %r); import backend.watchdog as w; w._arm_hard_exit(0, delay=0.3); '
            "win = sys.platform == 'win32'; "
            "ctypes.PyDLL('kernel32').Sleep(60000) if win else ctypes.PyDLL(None).sleep(60)") % str(ROOT)
    t0 = time.monotonic()
    try:
        r = subprocess.run([sys.executable, '-c', code], cwd=ROOT, capture_output=True, timeout=30,
                           env=dict(os.environ, PYTHONIOENCODING='utf-8'))
        rc, err = r.returncode, r.stderr.decode('utf-8', 'replace')
    except subprocess.TimeoutExpired:
        rc, err = None, ''
    rec('Python の糸が1つも動けなくても、C の見張りが止まった場所を書いて終わらせる', rc == 1 and 'most recent call first' in err,
        f'終了コード {rc}・{time.monotonic() - t0:.1f}秒・{err[:120]!r}')


def check_terminate_now():
    """最後の1手（§9.768・§9.785）。呼び先は偽の kernel32 で見る。**効いているか**は Windows で本物の子を終わらせて見る
    ——偽だけだと、ハンドルの型が無くて黙って失敗していたことを見逃した（終了は`os._exit`へ落ちていた）。"""
    from types import SimpleNamespace
    import backend.watchdog as w

    class Fn:
        def __init__(self, f):
            self.f, self.restype, self.argtypes = f, None, None

        def __call__(self, *a):
            return self.f(*a)
    calls, exits = [], []
    k = SimpleNamespace(GetCurrentProcess=Fn(lambda: 'self'), TerminateProcess=Fn(lambda h, c: calls.append((h, c))))
    saved = (w.ctypes, w.sys, w.os)
    w.ctypes = SimpleNamespace(WinDLL=lambda name: k, c_void_p='ptr', c_uint='uint')
    w.sys = SimpleNamespace(platform='win32')
    w.os = SimpleNamespace(_exit=lambda c: exits.append(c), kill=lambda pid, n: exits.append(('kill', n)), getpid=lambda: 1)
    try:
        w._terminate_now(7)
        win, exits[:] = list(exits), []
        w.sys = SimpleNamespace(platform='linux')
        w._terminate_now(8)
    finally:
        w.ctypes, w.sys, w.os = saved
    rec('Windows は TerminateProcess を型つきのハンドルで直接呼び、返ってきたら os.kill へ倒す',
        calls == [('self', 7)] and k.GetCurrentProcess.restype == 'ptr' and k.TerminateProcess.argtypes == ('ptr', 'uint')
        and win[:1] == [('kill', 9)] and exits == [8], f'TerminateProcess={calls} 倒し先={win} ほか={exits}')
    if sys.platform != 'win32':
        note('TerminateProcess が本当に効くかは Windows（CI）でだけ測る')
        return
    code = ('import os, time, sys; sys.path.insert(0, %r); import backend.watchdog as w; '
            'os._exit = os.kill = lambda *a: time.sleep(60); w._terminate_now(3)') % str(ROOT)
    t0 = time.monotonic()
    try:
        rc = subprocess.run([sys.executable, '-c', code], cwd=ROOT, capture_output=True, timeout=30,
                            env=dict(os.environ, PYTHONIOENCODING='utf-8')).returncode
    except subprocess.TimeoutExpired:
        rc = None
    rec('Windows: TerminateProcess だけで本物の子が終わる（終了コードは渡した番号）', rc == 3, f'終了コード {rc}・{time.monotonic() - t0:.1f}秒')


def check_teardown(side):
    """E4: 入力を閉じたら、同じ片付けを通って速やかに終わる。"""
    login, pc = current_login_id(), current_pc_name()
    entry = presence.presence_dir()[0] / f'{pc}@{login}.json'
    side.call('POST', '/api/heartbeat', '')
    end = time.monotonic() + 10
    while not entry.exists() and time.monotonic() < end:
        time.sleep(0.2)
    rec('ハートビートで在席が書かれる（窓口がパイプでも同じ）', entry.exists(), str(entry))
    secs = side.close()
    rec(f'入力を閉じたら終わる（片付けの持ち時間 {TEARDOWN_BUDGET_SEC}秒＋0.5秒以内）',
        secs is not None and secs <= TEARDOWN_BUDGET_SEC + 0.5,
        f'終わらない。{_why_alive(side.p)}。標準エラーの末尾: {_err_tail(side)}' if secs is None
        else f'{secs:.2f}秒（ブラウザ版はタブを閉じてから約8秒）' + (_err_tail(side) if secs > TEARDOWN_BUDGET_SEC + 0.5 else ''))
    if side.lingers:
        note(f'終わる命令は効いたが、OS の後始末が2秒で済まず、プロセスが残っている。{_why_alive(side.p)}。記録の末尾: {_err_tail(side, 700)}')
    # 窓が終わったあとは Rust の口に届かない（答えを読む糸も終わっている）。在席のファイルは、本物の窓なら窓の Rust が閉じ（§9.677）、この網の代役では TTL で一覧から消える（§9.676）。
    # 大事なのは、来ない答えを待って片付けの持ち時間を使い切らないこと（上の「終わる」と「片付けを通った記録」が見る）
    # 書込役と編集セッションの片付けは Rust（窓は`schedule_owner::leave()`・§9.792）。`test_scowner`が見る。
    log = (LOCAL / 'WaveLog' / 'logs' / 'launcher.log').read_text(encoding='utf-8', errors='replace')
    rec('終了理由が「窓を閉じた」と記録される', sidecar.EXIT_REASON in log)
    tail = log[log.rfind('終了理由'):]
    rec('同じ片付け（書込役・編集セッション・在席）を通った記録がある', '片付け' in tail and '在席=' in tail,
        next((ln for ln in tail.splitlines() if '片付け' in ln), '')[-80:])


def main():
    side = Side()
    try:
        ready = side.wait_event(('ready', 'fatal', 'eof'), 120)
        rec('窓口が「準備できた」と知らせる（ポートを開かずに）', bool(ready) and ready.get('event') == 'ready',
            json.dumps(ready, ensure_ascii=False)[:160] if ready else '120秒たっても知らせが無い')
        rec('知らせに枠の約束の版が入っている（窓が版のずれを言えるように）',
            bool(ready) and ready.get('protocol') == sidecar.PROTOCOL, str((ready or {}).get('protocol')))
        if not ready or ready.get('event') != 'ready':
            print(side.err_path.read_text(encoding='utf-8', errors='replace')[-2000:])
            return 1
        rec('準備できたより前に Rust への問い合わせが出ていない', not side.early_core, str(side.early_core))
        check_core_gate()
        check_answers(side)
        check_frames(side)
        check_teardown(side)
        check_hard_exit()
        check_frozen_exit()
        check_terminate_now()
        err = side.err_path.read_text(encoding='utf-8', errors='replace')
        rec('標準エラーに未処理の例外が出ていない', 'Traceback' not in err, err[-300:] if 'Traceback' in err else '')
    finally:
        side.kill()
        shutil.rmtree(LOCAL, ignore_errors=True)
    print(f'\n== {sum(R)}/{len(R)} PASS ==')
    return 0 if all(R) else 1


if __name__ == '__main__':
    sys.exit(main())
