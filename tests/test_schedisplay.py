# -*- coding: utf-8 -*-
"""スケジュール列表示・内容表示の2表の書き手（Rust・§9.769）。

書く口は Rust の入口が答える（Flask には無い）。固定するのは**凍結した Python 版（`tests/lib/schedule_display_oracle.py`）と
同じ操作を流して、答え（状態コード・本文）も表の中身も同じになる**こと:
  1. 断り（設備名が空・一覧が並びでない）・保存・同じ設備（全角・小文字）の入れ直し・空の名前を飛ばす・空の一覧で未設定へ戻る
  2. 別の設備の行は触らない・内容表示の表も同じ
  3. 読む側（Flask の GET）が書いた順で返す
実機の共有マスタは動かさず、動いている入口のマスタの**写し**に流して比べる。
"""
import os, sys, json, sqlite3, tempfile, urllib.request, urllib.error
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
sys.path.insert(0, os.path.join(ROOT, 'tests', 'lib'))
from backend.db_access import connect                      # noqa: E402
import schedule_display_oracle as so                       # noqa: E402

B = 'http://127.0.0.1:5029'
TAG = 'sd%d' % os.getpid()
R = []
COL, CON = 'スケジュール列表示マスタ', 'スケジュール内容表示マスタ'
URL = {'column': '/api/schedule-column-master', 'content': '/api/schedule-content-master'}


def rec(n, ok, d=''):
    R.append(bool(ok)); print(('PASS' if ok else 'FAIL') + ': ' + n + (' -- ' + str(d)[:300] if d else ''))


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


def rows(c, t, skip=('登録日時', '更新日時')):
    cur = c.cursor()
    if not cur.execute("SELECT 1 FROM sqlite_master WHERE name=?", [t]).fetchall():
        return []
    cur.execute('SELECT * FROM [%s] WHERE [設備名] LIKE ? ORDER BY [ID]' % t, [TAG + '%'])
    names = [d[0] for d in cur.description]
    return [{k: v for k, v in zip(names, r) if k not in skip and k != 'ID'} for r in cur.fetchall()]


def cols(c, t):
    return [r[1] for r in c.cursor().execute('PRAGMA table_info([%s])' % t)]


try:
    http('POST', '/api/access-mode', {'mode': 'edit'})
    code, j = http('GET', '/api/filter-presets')
    master = j.get('master_path')
    rec('入口のマスタの置き場が分かる', bool(master) and os.path.exists(master), j)
    work = snap(master)
    oc = connect(work, False, 'sqlite')

    def both(name, kind, x):
        ps, pb = so.save(oc, kind, dict(x))
        rs, rb = http('POST', URL[kind], x)
        now = connect(snap(master), True, 'sqlite')
        t = COL if kind == 'column' else CON
        same = (ps, pb) == (rs, rb) and rows(oc, t) == rows(now, t)
        rec(name, same, f'Python={ps} {pb} Rust={rs} {rb}' if not same else f'{ps}')
        return rs, rb

    U = TAG + 'u'; E1, E2 = TAG + 'ＳＬ１', TAG + 'SL2'
    for kind, key in (('column', 'columns'), ('content', 'items')):
        k = '列表示' if kind == 'column' else '内容表示'
        both(f'{k}: 設備名が空は400', kind, {'user_id': U, 'equipment': ' ', key: ['a']})
        both(f'{k}: 設備名が無いと400', kind, {'user_id': U, key: ['a']})
        both(f'{k}: 一覧が並びでないと400', kind, {'user_id': U, 'equipment': E1, key: 'a'})
        both(f'{k}: 一覧が無いと400', kind, {'user_id': U, 'equipment': E1})
        both(f'{k}: 保存（空の名前は飛ばす・前後の空白は除く・順に1から）', kind, {'user_id': U, 'equipment': E1, key: ['a', ' ', ' b ', '', None, 3]})
        both(f'{k}: 別の設備は別の行', kind, {'user_id': U, 'equipment': E2, key: ['z']})
        both(f'{k}: 同じ設備（小文字・全角でも）は入れ直す', kind, {'user_id': U, 'equipment': (TAG + 'sl1'), key: ['c', 'd']})
        both(f'{k}: 更新者を指定しなくても通る', kind, {'equipment': E2, key: ['y']})
        both(f'{k}: 空の一覧で未設定へ戻る', kind, {'user_id': U, 'equipment': E2, key: []})

    # ---- 読む側 ----
    code, j = http('POST', URL['column'], {'user_id': U, 'equipment': E1, 'columns': ['q', 'r']})
    code, j = http('GET', URL['column'] + '?equipment=' + urllib.request.quote(E1))
    rec('読む: 列表示を書いた順で返す', code == 200 and j.get('columns') == ['q', 'r'], j)
    code, j = http('POST', URL['content'], {'user_id': U, 'equipment': E1, 'items': ['ロット番号', '材質']})
    code, j = http('GET', URL['content'] + '?equipment=' + urllib.request.quote(E1))
    rec('読む: 内容表示を書いた順で返す', code == 200 and j.get('items') == ['ロット番号', '材質'], j)

    # ---- 表の顔ぶれ ----
    now = connect(snap(master), True, 'sqlite')
    for t in (COL, CON):
        rec(f'{t}: 列の顔ぶれが写しと同じ', sorted(cols(oc, t)) == sorted(cols(now, t)), (cols(oc, t), cols(now, t)))

    # ---- Flask に実体が無い ----
    from backend.access_mode import _SERVED_BY_RUST
    rec('Flask の書く口は無く、Rust が答える印がある',
        all('masters.' + n in _SERVED_BY_RUST for n in ('schedule_column_master_save', 'schedule_content_master_save')))
    src = open(os.path.join(ROOT, 'backend', 'routes', 'masters', 'columns.py'), encoding='utf-8').read()
    rec('columns.py にスケジュール列・内容の書く POST が残っていない',
        "@bp.post('/api/schedule-column-master" not in src and "@bp.post('/api/schedule-content-master" not in src)
finally:
    for kind, key in (('column', 'columns'), ('content', 'items')):
        for e in (TAG + 'ＳＬ１', TAG + 'SL2'):
            try:
                http('POST', URL[kind], {'equipment': e, key: []})
            except Exception as _e:
                print('後片付けできない', _e)

print('合計: %d/%d PASS' % (sum(R), len(R)))
sys.exit(0 if all(R) else 1)
