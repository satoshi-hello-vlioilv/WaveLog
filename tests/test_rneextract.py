#!/usr/bin/env python3
"""test_rneextract.py: RNE 抽出を、口から押して出力ができるまで通す（§9.810）。

本物の Navigator（`SymNaviA.dll`）は Windows の現場の PC にしか無い。同じ名前の関数を持つ代役
（`desktop/core/examples/fake_navi.rs`）を本物と同じ置き場所に置き、製品の道——口 → 働き手（別のプロセス）→
部品を読む → 中間の CSV → SQLite3 → 公開——をそのまま走らせる。呼ぶ順番と渡す値は `core/tests/rne.rs` が見る。
"""
import json
import pathlib
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / 'tests' / 'lib'))
from own_app import SERVE, App  # noqa: E402

FAKE = SERVE.parent / 'examples' / 'libfake_navi.so'
R = []


def rec(n, ok, x=''):
    R.append((n, bool(ok)))
    print(('PASS' if ok else 'FAIL') + ': ' + n + (' -- ' + str(x) if x else ''))


def status(a):
    return a.call('/api/rne-extract/status')[1]


def wait_done(a, sec=30):
    end = time.monotonic() + sec
    while True:
        s = status(a)
        if (s.get('finishedAt') and not s['running']) or time.monotonic() > end:
            return s
        time.sleep(0.1)  # 待ち: 抽出が終わるまで（上限は sec）


def put(path, body):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(body)


def rows(path, table='仕掛'):
    c = sqlite3.connect(f'file:{path}?mode=ro', uri=True)
    try:
        return [tuple(r) for r in c.execute(f'SELECT * FROM [{table}]')]
    finally:
        c.close()


tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl-rne-'))
a = None
try:
    a = App(tmp / 'a')
    assets = a.home / 'config' / 'rne_extract'
    s = status(a)
    rec('資材が無いあいだは、足りない物を言う', s['canRun'] is False and s['assets']['rneMissing'] == ['SIKALOTNOW.RNE', 'SIKALOTDEF.RNE']
        and s['assets']['symnavimConf'] is False, s['assets'])
    code, j = a.call('/api/rne-extract/run', {})
    rec('資材が無いまま押したら、置く場所つきで断る', code == 400 and 'SIKALOTNOW.RNE' in j['error'] and str(assets / 'rne') in j['error'], j)

    put(assets / 'rne' / 'SIKALOTNOW.RNE', '2 2 700\nロット番号,板厚\r\nA1,0.5\r\nA2,①\r\n'.encode('cp932'))
    put(assets / 'rne' / 'SIKALOTDEF.RNE', '9 1\nロット番号\r\nA1\r\n'.encode('cp932'))  # 件数の合わない答え＝失敗
    code, j = a.call('/api/rne-extract/run', {})
    rec('接続の設定が無ければ、その場所を言って断る', code == 400 and str(assets / 'symnavim.conf') in j['error'], j)
    put(assets / 'symnavim.conf', b'[Default]\nSymNaviUSERID=u\nSymNaviPASSWD=p\nSymNaviServer=srv\n')
    code, j = a.call('/api/rne-extract/run', {})
    s = wait_done(a)
    rec('部品（SymNaviA.dll）が無ければ、失敗の理由にそう出る', code == 200 and all('SymNaviA.dllを読み込めません' in x['error'] for x in s['jobs']),
        [x['error'][:60] for x in s['jobs']])

    dll = assets / 'NAVIAP' / 'dllVC14x64' / 'SymNaviA.dll'
    dll.parent.mkdir(parents=True)
    shutil.copy2(FAKE, dll)
    code, j = a.call('/api/rne-extract/run', {})
    s = status(a)
    again = a.call('/api/rne-extract/run', {})
    rec('押すとすぐ返り、動いているあいだは件ごとの様子が見える', code == 200 and j['started'] is True and s['running'] is True and len(s['jobs']) == 2, s['jobs'])
    rec('動いているあいだにもう一度押したら断る（重ねない）', again[0] == 409 and '実行中' in again[1]['error'], again)
    s = wait_done(a)
    by = {x['name']: x for x in s['jobs']}
    now, bad = by['SIKALOTNOW'], by['SIKALOTDEF']
    rec('できた物は行数・列数・かかった時間が出る', now['ok'] is True and (now['rows'], now['columns']) == (2, 2) and now['elapsed'] > 0.6, now)
    rec('件数の合わない答えは失敗にする', bad['ok'] is False and 'expected=9x1 actual=1x1' in bad['error'], bad)
    out = {o['name']: o for o in s['outputs']}
    rec('出力ができ、中身が読める（機種依存の字も）', out['SIKALOTNOW']['exists'] and rows(out['SIKALOTNOW']['path']) == [('A1', '0.5'), ('A2', '①')], out['SIKALOTNOW'])
    rec('失敗したほうの出力は作らない', out['SIKALOTDEF']['exists'] is False, out['SIKALOTDEF'])
    left = [p for p in (a.home / 'local').rglob('rne_extract/*') if p.parent.parent.name == 'work']
    rec('作業のファイルを残さない', left == [], left)
    log = ''.join(p.read_text(encoding='utf-8') for p in (a.home / 'local').rglob('app.log'))
    rec('成否がログに残る', 'RNE抽出成功: SIKALOTNOW (2行 2列' in log and 'RNE抽出失敗: SIKALOTDEF' in log)

    # 定期の周回: 設定を「回す」にして開き直すと、押さなくても1回動く
    put(assets / 'rne' / 'SIKALOTNOW.RNE', '1 1\nロット番号\r\nB1\r\n'.encode('cp932'))
    a.conf(rne_extract_enabled='on', rne_extract_interval_sec='5')
    a.restart()
    s = wait_done(a)
    rec('「回す」なら開いたときに自分で動く', s['trigger'] == 'schedule' and s['enabled'] is True and rows(out['SIKALOTNOW']['path']) == [('B1',)], s['trigger'])
    rec('間隔は60秒より短くしない', s['intervalSec'] == 60, s['intervalSec'])
    kept = list((a.home / 'local').rglob('backup/rne_extract/sikalotnow/*'))
    rec('置き換える前の出力を控える', len(kept) == 1 and rows(kept[0]) == [('A1', '0.5'), ('A2', '①')], kept)

    # 働き手: Navigator が返事をしないまま止まっても、時間で自分から終わる
    slow = assets / 'rne' / 'SLOW.RNE'
    put(slow, b'1 1 60000\na\r\n1\r\n')
    order, result = tmp / 'o.json', tmp / 'r.json'
    order.write_text(json.dumps({'name': 'SLOW', 'rne': str(slow), 'rne_name': 'SLOW.RNE', 'table': '仕掛', 'output': str(tmp / 'slow.sqlite3'),
                                 'conf': str(assets / 'symnavim.conf'), 'backup': str(tmp / 'b'), 'base': str(a.home), 'work': str(tmp / 'w'),
                                 'timeout_sec': 1}), encoding='utf-8')
    t = time.monotonic()
    p = subprocess.run([str(SERVE), '--rne-worker', str(order), str(result)], timeout=30, capture_output=True)
    j = json.loads(result.read_text(encoding='utf-8'))
    rec('返事が来ないときは、時間で自分から終わり、理由を残す', p.returncode == 3 and '時間切れ' in j['error'] and time.monotonic() - t < 10, (p.returncode, j))
finally:
    if a:
        a.close()
    shutil.rmtree(tmp, ignore_errors=True)

ng = [x for x in R if not x[1]]
print(f'\n== {len(R)-len(ng)}/{len(R)} PASS ==')
sys.exit(1 if ng else 0)
