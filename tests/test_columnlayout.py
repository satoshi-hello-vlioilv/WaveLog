# -*- coding: utf-8 -*-
"""列レイアウトマスタ・個人設定マスタの書き手（Rust・§9.770）。

書く口は Rust の入口が答える（Flask には無い）。固定するのは**凍結した Python 版（`tests/lib/column_layout_oracle.py`）と
同じ操作を流して、答え（状態コード・本文）も表の中身も同じになる**こと:
  1. 保存: 断り（対象・並び・幅・非表示・幅固定の型）・全項目・送った項目だけ書く（残りは今の値のまま）・`clear`・並びに載らない列
  2. 個人設定: 切り替え（共通を写す・個人の行は共通と別・共通へ戻しても残す・IDが無いと断る・scope の値の断り）
  3. 個人のまま保存するとき共通は1バイトも変わらない
実機の共有マスタは動かさず、動いている入口のマスタの**写し**に流して比べる。表の用意（古い表の移行）は Rust の単体の試験が見る。
"""
import os, sys, json, sqlite3, tempfile, urllib.request, urllib.error
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
sys.path.insert(0, os.path.join(ROOT, 'tests', 'lib'))
from backend.db_access import connect                      # noqa: E402
import column_layout_oracle as lo                          # noqa: E402

B = 'http://127.0.0.1:5029'
TAG = 'cl%d' % os.getpid()
R = []
LAYOUT, SCOPE = '列レイアウトマスタ', '列レイアウト個人設定マスタ'


def rec(n, ok, d=''):
    R.append(bool(ok)); print(('PASS' if ok else 'FAIL') + ': ' + n + (' -- ' + str(d)[:400] if d else ''))


def http(method, path, body=None):
    data = None if body is None else json.dumps(body, ensure_ascii=False).encode()
    req = urllib.request.Request(B + path, data=data, method=method, headers={'Content-Type': 'application/json'})
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            return r.getcode(), json.loads(r.read())
    except urllib.error.HTTPError as e:
        try:
            return e.code, json.loads(e.read() or b'{}')
        except Exception:
            return e.code, {}


def snap(path):
    out = Path(tempfile.mkdtemp()) / 'm.sqlite3'
    src = sqlite3.connect('file:%s?mode=ro' % path, uri=True)
    dst = sqlite3.connect(out)
    src.backup(dst); src.close(); dst.close()
    return out


def rows(c, t, key):
    cur = c.cursor()
    if not cur.execute("SELECT 1 FROM sqlite_master WHERE name=?", [t]).fetchall():
        return []
    cur.execute('SELECT * FROM [%s] WHERE [%s] LIKE ? ORDER BY [ID]' % (t, key) if t == LAYOUT else
                'SELECT * FROM [%s] WHERE [%s] LIKE ? ORDER BY [設定ID]' % (t, key), [TAG + '%'])
    names = [d[0] for d in cur.description]
    skip = ('登録日時', '更新日時', 'ID', '設定ID')
    return [{k: v for k, v in zip(names, r) if k not in skip} for r in cur.fetchall()]


def cols(c, t):
    return sorted(r[1] for r in c.cursor().execute('PRAGMA table_info([%s])' % t))


try:
    http('POST', '/api/access-mode', {'mode': 'edit'})
    code, j = http('GET', '/api/filter-presets')
    master = j.get('master_path')
    rec('入口のマスタの置き場が分かる', bool(master) and os.path.exists(master), j)
    work = snap(master)
    oc = connect(work, False, 'sqlite')
    ORACLE = {'/api/column-layout-master': lo.save, '/api/column-layout-master/scope': lo.scope}

    def both(name, url, x):
        ps, pb = ORACLE[url](oc, dict(x))
        rs, rb = http('POST', url, x)
        now = connect(snap(master), True, 'sqlite')
        same = (ps, pb) == (rs, rb) and rows(oc, LAYOUT, '対象') == rows(now, LAYOUT, '対象') \
            and rows(oc, SCOPE, '対象') == rows(now, SCOPE, '対象')
        rec(name, same, f'Python={ps} {pb} Rust={rs} {rb}' if not same else f'{ps}')
        return rs, rb

    U = TAG + 'u'; V = TAG + 'v'
    T1, T2, TR = 'list:' + TAG + ':a', 'list:' + TAG + ':b', 'report:' + TAG
    P = '/api/column-layout-master'; S = P + '/scope'
    rich = {'order': ['b', ' a ', 'b', '', 'c', 7], 'widths': {'a': 5000, 'b': 'x', 'c': '120.9', 'd': 3, 'e': None, 'f': True, 'z': 80},
            'hidden': ['z', 'y', 'z', ' '], 'names': {'a': ' 名前 ', 'b': '', 'q': 'Q'}, 'rules': {'a': 'r1', 'b': ' '},
            'formulas': {'a': '=1+1', 'b': '', 'x': '=2'}, 'locks': ['a', 'k', ' '],
            'formats': {'a': {'kind': 'number', 'decimals': '2', 'thousands': 1, 'prefix': '¥¥¥¥¥¥¥¥¥¥', 'pattern': 'p'}, 'b': {'kind': 'bogus'}, 'c': {'decimals': 9}, 'd': 'x'},
            'sorts': {'a': {'buckets': ['num', 'text'], 'on': 'display', 'natural': True}, 'b': {}, 'c': 'x', 'q': {'on': 'raw'}},
            'aligns': {'a': {'data': 'RIGHT', 'head': 'follow'}, 'b': {'data': 'bogus'}, 'c': 'x', 'w': {'head': 'center'}},
            'places': {'a': {'line': 1, 'col': 0, 'span': 5}, 'b': {'line': 9, 'col': 0, 'span': 5}, 'c': {'line': 2, 'col': 10, 'span': 20, 'u': 96},
                       'd': {'line': 1, 'col': 0, 'span': 1, 'u': 7}, 'e': '{"line":1,"col":1,"span":2}', 'f': 'x'}}
    both('保存: 対象が空は400', P, {'user_id': U, 'target': ' ', 'order': ['a']})
    both('保存: 並びが並びでないと400', P, {'user_id': U, 'target': T1, 'order': 'a'})
    both('保存: 幅が辞書でないと400', P, {'user_id': U, 'target': T1, 'widths': [1]})
    both('保存: 非表示が並びでないと400', P, {'user_id': U, 'target': T1, 'hidden': 'a'})
    both('保存: 幅固定が並びでないと400', P, {'user_id': U, 'target': T1, 'locks': {'a': 1}})
    both('保存: 全項目（知らない値は整える・並びに載らない列も残す）', P, dict(rich, user_id=U, target=T1))
    both('保存: 並びだけ送ると他の項目は今の値のまま', P, {'user_id': U, 'target': T1, 'order': ['c', 'a']})
    both('保存: 幅だけ送ると並びは今のまま', P, {'user_id': U, 'target': T1, 'widths': {'c': 300}})
    both('保存: 空の非表示を送ると隠す列が無くなる', P, {'user_id': U, 'target': T1, 'hidden': []})
    both('保存: 鍵が null は「送った」と数える（空へ置き換える）', P, {'user_id': U, 'target': T1, 'names': None})
    both('保存: 並びが null でも通る', P, {'user_id': U, 'target': T1, 'order': None, 'locks': ['c']})
    both('保存: 更新者を送らなくても通る', P, {'target': T1, 'order': ['x', 'y']})
    both('保存: 別の対象は別の行', P, {'user_id': U, 'target': T2, 'order': ['a'], 'widths': {'a': 120}})
    both('保存: 帳票の紙（report:）も書ける', P, {'user_id': U, 'target': TR, 'order': ['a']})
    both('保存: clear は対象の設定を全部消す', P, {'user_id': U, 'target': T2, 'clear': True})
    both('保存: clear:"yes" も同じ', P, {'user_id': U, 'target': T1, 'clear': 'yes', 'order': ['ignored']})

    both('個人: 対象が空は400', S, {'user_id': U, 'target': ' ', 'scope': 'personal'})
    both('個人: scope が違うと400', S, {'user_id': U, 'target': T1, 'scope': 'x'})
    both('保存（共通へ・個人の前の見え方）', P, dict(rich, user_id=U, target=T1))
    both('個人: 切り替えると共通を写す', S, {'user_id': U, 'target': T1, 'scope': 'personal'})
    both('個人: 個人のまま保存しても共通は変わらない', P, {'user_id': U, 'target': T1, 'order': ['q'], 'widths': {'q': 99}})
    both('個人: 別の人は共通のまま', P, {'user_id': V, 'target': T1, 'order': ['v1', 'v2']})
    both('個人: 共通へ戻しても個人の行は消さない', S, {'user_id': U, 'target': T1, 'scope': 'common'})
    both('個人: もう一度個人へ（個人の行があるので写さない）', S, {'user_id': U, 'target': T1, 'scope': 'personal'})
    both('個人: 大文字の scope も読む', S, {'user_id': U, 'target': T1, 'scope': ' COMMON '})
    both('個人: 帳票の紙も切り替えられる', S, {'user_id': U, 'target': TR, 'scope': 'personal'})
    both('個人: 持っている一覧の数が増える（別の対象）', S, {'user_id': U, 'target': T2, 'scope': 'personal'})

    # ---- Flask に実体が無い ----
    from backend.access_mode import _SERVED_BY_RUST
    rec('Flask の書く口は無く、Rust が答える印がある',
        all('masters.' + n in _SERVED_BY_RUST for n in ('column_layout_master_save', 'column_layout_master_scope')))
    src = open(os.path.join(ROOT, 'backend', 'routes', 'masters', 'columns.py'), encoding='utf-8').read()
    rec('columns.py に列レイアウトの書く POST が残っていない',
        "@bp.post('/api/column-layout-master" not in src)
    now = connect(snap(master), True, 'sqlite')
    for t in (LAYOUT, SCOPE):
        rec(f'{t}: 列の顔ぶれが写しと同じ', cols(oc, t) == cols(now, t), (cols(oc, t), cols(now, t)))
finally:
    try:
        for t in ('list:' + TAG + ':a', 'list:' + TAG + ':b', 'report:' + TAG):
            for u in (TAG + 'u', TAG + 'v', ''):
                http('POST', '/api/column-layout-master', {'user_id': TAG + 'u', 'target': t, 'clear': True})
        mc = connect(Path(master), False, 'sqlite')
        cur = mc.cursor()
        if cur.execute("SELECT 1 FROM sqlite_master WHERE name=?", [LAYOUT]).fetchall():
            cur.execute('DELETE FROM [列レイアウトマスタ] WHERE [対象] LIKE ?', [('list:%s%%' % TAG)])
            cur.execute('DELETE FROM [列レイアウトマスタ] WHERE [対象] LIKE ?', [('report:%s%%' % TAG)])
        if cur.execute("SELECT 1 FROM sqlite_master WHERE name=?", [SCOPE]).fetchall():
            cur.execute('DELETE FROM [列レイアウト個人設定マスタ] WHERE [対象] LIKE ? OR [対象] LIKE ?', ['list:%s%%' % TAG, 'report:%s%%' % TAG])
        mc.commit()
    except Exception as e:
        print('片付けに失敗', e)

print('合計: %d/%d PASS' % (sum(R), len(R)))
sys.exit(0 if all(R) else 1)
