# -*- coding: utf-8 -*-
"""刃組の記録の3表（条設計・刃組履歴・台車）の書き手（Rust・§9.755）。書く口はぜんぶ HTTP（Rust の入口）を通す。

固定すること:
 1. 条の設計: 記録できる・同じ（設備,ロット）は上書き（行は増えない）・渡していない数は今の値のまま・
    設備なし／すべての設備／ロットなし／空の設計は400・消せる（IDなしは400）
 2. 刃組履歴: 記録できる・明細が辞書でなければ空・台車が空は400・1設備20件まで（古いものから捨てる）・消せる
 3. 台車の初期セット（口）: A台車・B台車が入り、2度押しても増えない・設備ごと
 4. 表の用意の口: 何度呼んでも同じ・知らない表は400（部材の5表も同じ口が用意する・§9.756）
"""
import os, sys, json, sqlite3, urllib.request, urllib.error

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
B = 'http://127.0.0.1:5029'
R = []


def rec(n, ok, d=''):
    R.append(bool(ok)); print(('PASS' if ok else 'FAIL') + ': ' + n + (' -- ' + str(d) if d else ''))


def get(path):
    with urllib.request.urlopen(B + path, timeout=30) as r:
        return json.loads(r.read())


def post(path, body):
    req = urllib.request.Request(B + path, data=json.dumps(body, ensure_ascii=False).encode(), headers={'Content-Type': 'application/json'})
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            return r.getcode(), json.loads(r.read())
    except urllib.error.HTTPError as e:
        try:
            return e.code, json.loads(e.read())
        except Exception:
            return e.code, {}


SFX = str(os.getpid())
EQ = 'ZB設備' + SFX
EQ2 = 'ZB別' + SFX
master = get('/api/equipment-master')['master_path']
try:
    post('/api/access-mode', {'mode': 'edit'})
    from urllib.parse import quote
    q = '?equipment=' + quote(EQ)
    # ---- 1 条の設計 ----
    G = [{'lot': 'C1', 'count': 2, 'width': 65.0}, {'lot': 'C2', 'count': 3, 'width': 50.0}]
    code, a = post('/api/bladeset/strip-design', {'equipment': EQ, 'lot': 'P1', 'strips': '5', 'coilWidth': 1200, 'thickness': 1.6, 'groups': G, 'note': '初回'})
    got = get('/api/bladeset/strip-design' + q + '&lot=P1').get('item') or {}
    rec('条の設計を記録できる', code == 200 and a.get('created') is True and got.get('strips') == 5 and got.get('coilWidth') == 1200
        and [g['lot'] for g in got.get('groups', [])] == ['C1', 'C2'] and got.get('note') == '初回', (code, a, got))
    code, b = post('/api/bladeset/strip-design', {'equipment': EQ, 'lot': 'P1', 'groups': [{'lot': 'C1', 'count': 5, 'width': 65.0}]})
    got2 = get('/api/bladeset/strip-design' + q + '&lot=P1').get('item') or {}
    items = get('/api/bladeset/strip-design' + q).get('items', [])
    rec('同じロットは上書き（行は増えない）・渡していない数と摘要は今の値のまま',
        code == 200 and b.get('created') is False and b.get('id') == a.get('id') and len(items) == 1
        and got2.get('strips') == 5 and got2.get('note') == '初回' and [g['count'] for g in got2['groups']] == [5], (code, b, got2))
    for label, body in (('設備なし', {'lot': 'P2', 'groups': G}), ('すべての設備', {'equipment': '*', 'lot': 'P2', 'groups': G}),
                        ('ロットなし', {'equipment': EQ, 'lot': ' ', 'groups': G}), ('空の設計', {'equipment': EQ, 'lot': 'P2', 'groups': []})):
        code, e = post('/api/bladeset/strip-design', body)
        rec(f'条の設計: {label}は400', code == 400 and e.get('error'), (code, e))
    code, e = post('/api/bladeset/strip-design/delete', {})
    rec('条の設計の削除: IDなしは400', code == 400 and e.get('error') == '削除対象IDがありません。', (code, e))
    code, d = post('/api/bladeset/strip-design/delete', {'id': a['id']})
    rec('条の設計を消せる', code == 200 and (get('/api/bladeset/strip-design' + q + '&lot=P1').get('item') is None), (code, d))
    # ---- 2 刃組履歴 ----
    code, h = post('/api/bladeset/history', {'equipment': EQ, 'carriage': 'A台車', 'at': '2026-01-01 10:00', 'note': '1', 'detail': {'set': 'A'}})
    rows = get('/api/bladeset/history' + q).get('items', [])
    rec('刃組履歴を記録できる（明細はそのまま戻る）', code == 200 and len(rows) == 1 and rows[0]['detail'] == {'set': 'A'} and rows[0]['carriage'] == 'A台車', (code, rows))
    post('/api/bladeset/history', {'equipment': EQ, 'carriage': 'B台車', 'at': '2026-01-02 10:00', 'detail': [1, 2]})
    rows = get('/api/bladeset/history' + q).get('items', [])
    rec('明細が辞書でなければ空・新しい順', rows[0]['carriage'] == 'B台車' and rows[0]['detail'] == {}, rows)
    code, e = post('/api/bladeset/history', {'equipment': EQ, 'carriage': ''})
    rec('台車が空は400', code == 400 and e.get('error') == '台車を選んでください。', (code, e))
    for i in range(22):
        post('/api/bladeset/history', {'equipment': EQ, 'carriage': 'A台車', 'at': f'2026-02-{i + 1:02d} 10:00'})
    rows = get('/api/bladeset/history' + q).get('items', [])
    post('/api/bladeset/history', {'equipment': EQ2, 'carriage': 'A台車', 'at': '2026-03-01'})
    rec('1設備20件まで（古いものから捨てる）・別の設備は別', len(rows) == 20 and rows[-1]['at'] >= '2026-02-03'
        and len(get('/api/bladeset/history?equipment=' + quote(EQ2)).get('items', [])) == 1, (len(rows), rows[-1]['at']))
    code, d = post('/api/bladeset/history/delete', {'id': rows[0]['id']})
    rec('刃組履歴を消せる', code == 200 and len(get('/api/bladeset/history' + q).get('items', [])) == 19, (code, d))
    # ---- 3 台車の初期セット ----
    code, s = post('/__core/bladeset/op', {'op': 'carriage_seed', 'equipment': EQ, 'uid': 't'})
    names = [x['name'] for x in get('/api/bladeset/context' + q).get('carriages', [])]
    rec('台車の初期セット: A台車・B台車が入る', code == 200 and s.get('made') == 2 and names == ['A台車', 'B台車'], (code, s, names))
    code, s = post('/__core/bladeset/op', {'op': 'carriage_seed', 'equipment': EQ, 'uid': 't'})
    rec('2度押しても増えない・別の設備には入らない', s.get('made') == 0 and not get('/api/bladeset/context?equipment=' + quote(EQ2)).get('carriages'), (s,))
    # ---- 4 表の用意 ----
    code, r1 = post('/__core/bladeset/op', {'op': 'ensure', 'table': '台車マスタ'})
    code2, r2 = post('/__core/bladeset/op', {'op': 'ensure', 'table': '台車マスタ'})
    rec('表の用意は何度呼んでも同じ', code == 200 and code2 == 200 and r1.get('created') is False and r2.get('created') is False, (r1, r2))
    code, e = post('/__core/bladeset/op', {'op': 'ensure', 'table': '知らない表'})
    rec('知らない表は400', code == 400, (code, e))
finally:
    try:
        with sqlite3.connect(master) as c:
            for t in ('条設計マスタ', '刃組履歴マスタ', '台車マスタ'):
                c.execute(f'DELETE FROM [{t}] WHERE [設備名] LIKE ?', ['ZB%' + SFX])
    except Exception as e:
        print('後片付けに失敗: ' + repr(e))

bad = [i for i, ok in enumerate(R) if not ok]
print(f'\n合計 {len(R)} 件 / 失敗 {len(bad)} 件')
sys.exit(1 if bad else 0)
