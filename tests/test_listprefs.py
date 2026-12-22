# -*- coding: utf-8 -*-
"""ソートプリセット3口・一覧表示設定の保存の書き手（Rust・§9.766）。

書く口は Rust の入口が答える（Flask には無い）。固定するのは**凍結した Python 版（`tests/lib/list_prefs_oracle.py`）と
同じ操作を流して、答え（状態コード・本文）も表の中身も同じになる**こと:
  1. （表の用意と古い表の移し替えは、読む口の試験表（`list_read`・§9.780）が見る）
  2. ソートの登録・使用回数・削除: 断り・新規・同じ名前（表記ゆれ）は更新に倒れる・並びの整え方・モード違い
  3. 行間の保存: 断り・丸め・新規と更新（一意）・読めない値は既定・`inf`は500
  4. 書く口は Python の Flask に実体が無く、Rust の入口だけが答える
実機の共有マスタ（`db/master.sqlite3`）は動かさず、動いている入口のマスタの**写し**に流して比べる。
"""
import os, sys, json, sqlite3, tempfile, urllib.request, urllib.error
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
sys.path.insert(0, os.path.join(ROOT, 'tests', 'lib'))
from backend.db_access import connect                      # noqa: E402
import list_prefs_oracle as lo                             # noqa: E402

B = 'http://127.0.0.1:5029'
TAG = 'lp%d' % os.getpid()
R = []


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


def cols(c, t):
    return sorted(r[1] for r in c.cursor().execute('PRAGMA table_info([%s])' % t))


def snap(path):
    """動いている入口のマスタの写し（読むだけ）。"""
    out = Path(tempfile.mkdtemp()) / 'm.sqlite3'
    src = sqlite3.connect('file:%s?mode=ro' % path, uri=True)
    dst = sqlite3.connect(out)
    src.backup(dst); src.close(); dst.close()
    return out


def rows(c, t, skip=('登録日時', '更新日時', '最終使用日時')):
    cur = c.cursor()
    if not cur.execute("SELECT 1 FROM sqlite_master WHERE name=?", [t]).fetchall():
        return []
    cur.execute('SELECT * FROM [%s] ORDER BY 1' % t)
    names = [d[0] for d in cur.description]
    return [{k: v for k, v in zip(names, r) if k not in skip} for r in cur.fetchall()]


def fresh(name):
    p = Path(tempfile.mkdtemp()) / name
    return p, connect(p, False, 'sqlite')


try:
    http('POST', '/api/access-mode', {'mode': 'edit'})

    # ---- 2・3. 同じ操作を写しと入口へ流す ----
    code, j = http('GET', '/api/sort-presets')
    master = j.get('master_path')
    rec('入口のマスタの置き場が分かる', bool(master) and os.path.exists(master), j)
    work = snap(master)
    oc = connect(work, False, 'sqlite')
    SORT, VIEW = 'ソートプリセットマスタ', '一覧表示設定マスタ'

    def both(name, fn, url, x):
        ps, pb = fn(oc, dict(x))
        rs, rb = http('POST', url, x)
        now = connect(snap(master), True, 'sqlite')
        ok = (ps, pb) == (rs, rb) and rows(oc, SORT) == rows(now, SORT) and rows(oc, VIEW) == rows(now, VIEW)
        rec(name, ok, f'Python={ps} {pb} Rust={rs} {rb}' if not ok else f'{ps}')
        return rs, rb

    n1, n2 = TAG + '並び', TAG + 'B'
    s2 = [{'column': 'ロット番号', 'dir': 'desc'}, 'b', {'column': ' b '}, {'column': ''}, 5, {'column': 'c', 'dir': 'DESC'}]
    U = {'user_id': 'tester'}
    both('登録: 名前が空は断る', lo.sort_register, '/api/sort-presets', dict(U, name='  ', sorts=s2))
    both('登録: 並びが空は断る', lo.sort_register, '/api/sort-presets', dict(U, name=n1, sorts=[]))
    both('登録: 並びが無い（null）も断る', lo.sort_register, '/api/sort-presets', dict(U, name=n1))
    rs, rb = both('登録: 新規（並びを整える）', lo.sort_register, '/api/sort-presets', dict(U, name=n1, sorts=s2, db='D', table='T'))
    pid = rb.get('id')
    both('登録: 同じ名前・対象は更新に倒れる', lo.sort_register, '/api/sort-presets', dict(U, name=' ' + n1 + ' ', sorts=[{'column': 'x'}], db='D', table='T'))
    both('登録: モードが違えば別の行', lo.sort_register, '/api/sort-presets', dict(U, name=n1, sorts=['x'], db='D', table='T', mode='schedule'))
    both('登録: 知らないモードは共通へ寄せる', lo.sort_register, '/api/sort-presets', dict(U, name=n2, sorts=['x'], mode='other'))
    both('登録: 並びが字だけ（1字ずつ読む）', lo.sort_register, '/api/sort-presets', dict(U, name=n2 + '1', sorts='ab'))
    both('登録: 並びが数なら失敗（500）', lo.sort_register, '/api/sort-presets', dict(U, name=n2 + '2', sorts=3))
    both('使用回数: IDが無ければ何もしない', lo.sort_use, '/api/sort-presets/use', dict(U))
    both('使用回数: 足す', lo.sort_use, '/api/sort-presets/use', dict(U, id=pid))
    both('使用回数: もう1回', lo.sort_use, '/api/sort-presets/use', dict(U, id=str(pid)))
    both('使用回数: 無いIDでも成功（何も更新しない）', lo.sort_use, '/api/sort-presets/use', dict(U, id=99999999))
    both('削除: IDが無ければ断る', lo.sort_delete, '/api/sort-presets/delete', dict(U))
    both('削除: 無効にする（物理削除でない）', lo.sort_delete, '/api/sort-presets/delete', dict(U, id=pid))
    both('登録: 無効にした行へ同じ名前で登録すると戻る', lo.sort_register, '/api/sort-presets', dict(U, name=n1, sorts=['z'], db='D', table='T'))

    T = TAG + 'view'
    both('行間: 対象が空は断る', lo.view_save, '/api/list-view-master', dict(U, target='  ', rowGap=2))
    both('行間: 新規', lo.view_save, '/api/list-view-master', dict(U, target=T, rowGap=2))
    both('行間: 同じ対象は更新', lo.view_save, '/api/list-view-master', dict(U, target=T, rowGap=4))
    for v in (9, -3, '5', '1.9', 'x', None, True, 2.7, ' 3 '):
        both(f'行間: 丸め {v!r}', lo.view_save, '/api/list-view-master', dict(U, target=T + 'r', rowGap=v))
    both('行間: rowGap を送らない', lo.view_save, '/api/list-view-master', dict(U, target=T + 'n'))
    both('行間: inf は失敗（500）', lo.view_save, '/api/list-view-master', dict(U, target=T + 'i', rowGap='inf'))

    # 読む側: 入口の一覧が書いた行を返す
    code, j = http('GET', '/api/sort-presets')
    mine = [x for x in j.get('items', []) if x['name'].startswith(TAG)]
    rec('読む: 書いた並びが一覧に出る（無効にした行は出ない／戻した行は出る）',
        any(x['name'] == n1 and x['sorts'] == [{'column': 'z', 'dir': 'asc'}] for x in mine), mine)
    code, j = http('GET', '/api/list-view-master?target=' + urllib.request.quote(T))
    rec('読む: 行間が返る', code == 200 and j.get('rowGap') == 4, j)

    # ---- 4. Flask に実体が無い ----
    from backend.access_mode import _SERVED_BY_RUST
    names = ('masters.sort_preset_register', 'masters.sort_preset_use', 'masters.sort_preset_delete', 'masters.list_view_master_save')
    rec('Flask の書く口は無く、Rust が答える印がある', all(n in _SERVED_BY_RUST for n in names))
finally:
    try:
        # 後片付け: 作った並びは無効にする（読む一覧に出ないように）
        code, j = http('GET', '/api/sort-presets')
        for x in j.get('items', []):
            if x['name'].startswith(TAG):
                http('POST', '/api/sort-presets/delete', {'id': x['id'], 'user_id': 'tester'})
        http('GET', '/api/health')
    except Exception as e:
        print('片付けに失敗', e)

print('合計: %d/%d PASS' % (sum(R), len(R)))
sys.exit(0 if all(R) else 1)
