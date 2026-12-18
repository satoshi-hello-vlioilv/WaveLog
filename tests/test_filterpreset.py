# -*- coding: utf-8 -*-
"""保存したフィルタ7口・その人の印・表の用意の書き手（Rust・§9.767）。

書く口は Rust の入口が答える（Flask には無い）。固定するのは**凍結した Python 版（`tests/lib/filter_preset_oracle.py`）と
同じ操作を流して、答え（状態コード・本文）も表の中身も同じになる**こと:
  1. 表の用意: 新しい表・古い表（グループの名札だけ）から、列の顔ぶれ・「作ったか」・旧グループの組み合わせへの移し替えが同じ
  2. 登録: 断り・新規・同じ名前（表記ゆれ・持ち主つき）は更新に倒れる・`onExists=error`は409・群とメンバーの扱い
  3. 更新・使用回数・削除・持ち主: 他人の個人フィルタは403・名前の重なりは409・無いIDは404
  4. 印: 両方外れたら行ごと消す・読めないIDは読み飛ばす
  5. 組み合わせ: 消えた・他人の・組み合わせ自身は落として数える・同じ名前は更新に倒れる
実機の共有マスタは動かさず、動いている入口のマスタの**写し**に流して比べる。
"""
import os, sys, json, sqlite3, tempfile, urllib.request, urllib.error
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
sys.path.insert(0, os.path.join(ROOT, 'tests', 'lib'))
from backend.db_access import connect                      # noqa: E402
import filter_preset_oracle as fo                          # noqa: E402

B = 'http://127.0.0.1:5029'
TAG = 'fp%d' % os.getpid()
R = []
PRESET, PERSONAL = 'フィルタプリセットマスタ', 'フィルタ個人設定マスタ'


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


def door(p, op):
    code, j = http('POST', '/__core/filter-preset/ensure', {'op': op, 'path': str(p)})
    return j


def cols(c, t):
    return sorted(r[1] for r in c.cursor().execute('PRAGMA table_info([%s])' % t))


def snap(path):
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


OLD_DDL = ('CREATE TABLE [フィルタプリセットマスタ] ([プリセットID] INTEGER PRIMARY KEY AUTOINCREMENT, [名称] TEXT, [対象DB] TEXT, [対象テーブル] TEXT, '
           '[条件JSON] TEXT, [使用回数] INTEGER, [最終使用日時] DATETIME, [表示順] INTEGER, [有効] INTEGER, [グループ] TEXT, '
           '[登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')

try:
    http('POST', '/api/access-mode', {'mode': 'edit'})

    # ---- 1. 表の用意 ----
    for op, tbl, fn, ix in (('preset', PRESET, fo.ensure_filter_preset_table, None),
                            ('personal', PERSONAL, fo.ensure_filter_personal_table, 'UX_フィルタ個人設定マスタ')):
        pp, pc = fresh('p.sqlite3'); rp, rc = fresh('r.sqlite3')
        a = fn(pc); b = door(rp, op)
        rec(f'{tbl}: 新しい表を作ったかが同じ（True）', a is True and b.get('created') is True, (a, b))
        rec(f'{tbl}: 列の顔ぶれが同じ', cols(pc, tbl) == cols(rc, tbl), (cols(pc, tbl), cols(rc, tbl)))
        if ix:
            rec(f'{tbl}: 一意の索引がある', [r[0] for r in rc.cursor().execute("SELECT name FROM sqlite_master WHERE name=?", [ix])] == [ix])
        rec(f'{tbl}: 2回目は作らない', door(rp, op).get('created') is False)
    # 古い表: 旧グループが組み合わせの行へ移る（A・Bは同じ場面の群G、Cは別の持ち主の群G、Dは無効、Eは群なし）
    seed = ["('a','G','d','t',-1,10)", "('b','G','d','t',-1,20)", "('c','G','d','t',-1,30)", "('e','',  'd','t',-1,40)", "('x','H','d','t',0,50)"]
    pairs = []
    for nm in ('po.sqlite3', 'ro.sqlite3'):
        p, c = fresh(nm)
        c.cursor().execute(OLD_DDL)
        c.cursor().execute('INSERT INTO [フィルタプリセットマスタ] ([名称],[グループ],[対象DB],[対象テーブル],[有効],[表示順]) VALUES ' + ','.join(seed))
        c.commit(); pairs.append((p, c))
    fo.ensure_filter_preset_table(pairs[0][1])
    b = door(pairs[1][0], 'preset')
    rec('古い表: 作ったかは False・同じ列・旧グループが組み合わせへ移る',
        b.get('created') is False and cols(pairs[0][1], PRESET) == cols(pairs[1][1], PRESET) and rows(pairs[0][1], PRESET) == rows(pairs[1][1], PRESET)
        and any(r['名称'] == 'G' and r['メンバーJSON'] == '[1, 2, 3]' for r in rows(pairs[1][1], PRESET)),
        (b, rows(pairs[0][1], PRESET)[-2:], rows(pairs[1][1], PRESET)[-2:]))
    door(pairs[1][0], 'preset')
    rec('古い表: 2回目は移し替えを繰り返さない', len(rows(pairs[1][1], PRESET)) == len(rows(pairs[0][1], PRESET)))

    # ---- 2〜5. 同じ操作を写しと入口へ流す ----
    code, j = http('GET', '/api/filter-presets')
    master = j.get('master_path')
    rec('入口のマスタの置き場が分かる', bool(master) and os.path.exists(master), j)
    work = snap(master)
    oc = connect(work, False, 'sqlite')
    ORACLE = {'': fo.register, '/update': fo.update, '/use': fo.use, '/delete': fo.delete, '/marks': fo.marks, '/owner': fo.owner, '/combo': fo.combo}

    def both(name, sub, x):
        ps, pb = ORACLE[sub](oc, dict(x))
        rs, rb = http('POST', '/api/filter-presets' + sub, x)
        now = connect(snap(master), True, 'sqlite')
        same = (ps, pb) == (rs, rb) and rows(oc, PRESET) == rows(now, PRESET) and rows(oc, PERSONAL) == rows(now, PERSONAL)
        rec(name, same, f'Python={ps} {pb} Rust={rs} {rb}' if not same else f'{ps}')
        return rs, rb

    ME, YOU = TAG + 'me', TAG + 'you'
    fl = lambda col, v='1': [{'column': col, 'op': 'eq', 'value': v}]
    both('登録: 名前が空は断る', '', {'user_id': ME, 'name': ' ', 'filters': fl('a')})
    both('登録: 条件もメンバーも無いと断る', '', {'user_id': ME, 'name': TAG + 'x'})
    both('登録: 条件が並びでないと断る', '', {'user_id': ME, 'name': TAG + 'x', 'filters': 'abc'})
    _, r1 = both('登録: 新規（自分のもの）', '', {'user_id': ME, 'name': TAG + 'A', 'filters': fl('a'), 'db': 'D', 'table': 'T', 'group': ' 群1 '})
    a_id = r1.get('id')
    both('登録: 同じ名前（表記ゆれ）は更新に倒れる・群は渡さなければ残す', '', {'user_id': ME, 'name': TAG + 'ａ'.replace('ａ', 'A'), 'filters': fl('b', 'x'), 'db': 'D', 'table': 'T'})
    both('登録: onExists=error は409', '', {'user_id': ME, 'name': TAG + 'A', 'filters': fl('c'), 'db': 'D', 'table': 'T', 'onExists': 'error'})
    _, r2 = both('登録: みんなのもの（shared）', '', {'user_id': ME, 'name': TAG + 'S', 'filters': fl('s'), 'db': 'D', 'table': 'T', 'shared': True})
    s_id = r2.get('id')
    _, r3 = both('登録: 別の人のもの（owner 指定・mode）', '', {'user_id': ME, 'name': TAG + 'Y', 'filters': fl('y'), 'db': 'D', 'table': 'T', 'owner': YOU, 'mode': 'schedule'})
    y_id = r3.get('id')
    both('登録: メンバーだけ（条件が空でも通る）', '', {'user_id': ME, 'name': TAG + 'M', 'filters': [], 'members': [a_id, '7', '-3', 'x', 2.5], 'db': 'D', 'table': 'T'})
    both('登録: メンバーの読めない字は失敗（500）', '', {'user_id': ME, 'name': TAG + 'M2', 'filters': [], 'members': ['--5']})
    both('登録: 鍵の順は入れた順のまま', '', {'user_id': ME, 'name': TAG + 'K', 'filters': [{'value': 'v', 'op': 'eq', 'column': 'k'}], 'db': 'D', 'table': 'T'})
    both('更新: IDが無いと断る', '/update', {'user_id': ME})
    both('更新: 名前が空は断る', '/update', {'user_id': ME, 'id': a_id, 'name': ' '})
    both('更新: 条件が空は断る', '/update', {'user_id': ME, 'id': a_id, 'filters': []})
    both('更新: 無いIDは404', '/update', {'user_id': ME, 'id': 99999999, 'name': 'x'})
    both('更新: 他人の個人フィルタは403', '/update', {'user_id': ME, 'id': y_id, 'name': TAG + 'y2'})
    both('更新: 同じ場面の同じ名前は409', '/update', {'user_id': ME, 'id': a_id, 'name': TAG + 'S'.replace('S', 'A')})
    both('更新: 名前と条件を直す（メンバーは空に）', '/update', {'user_id': ME, 'id': a_id, 'name': TAG + 'A2', 'filters': fl('z', '9')})
    both('更新: 何も送らなければ変えない', '/update', {'user_id': ME, 'id': a_id})
    both('使用回数: IDが無ければ何もしない', '/use', {'user_id': ME})
    both('使用回数: 足す', '/use', {'user_id': ME, 'id': a_id})
    both('使用回数: 文字のID', '/use', {'user_id': ME, 'id': str(a_id)})
    both('持ち主: IDが無いと断る', '/owner', {'user_id': ME})
    both('持ち主: 無いIDは404', '/owner', {'user_id': ME, 'id': 99999999})
    both('持ち主: 他人のものは403', '/owner', {'user_id': ME, 'id': y_id})
    both('持ち主: みんなのものにする', '/owner', {'user_id': ME, 'id': a_id, 'shared': True})
    both('持ち主: 自分のものへ戻す', '/owner', {'user_id': ME, 'id': a_id})
    both('持ち主: user で名乗りを変える', '/owner', {'user_id': ME, 'user': YOU, 'id': y_id, 'shared': True})
    both('印: IDが無いと断る', '/marks', {'user_id': ME})
    both('印: 1件（既定）', '/marks', {'user_id': ME, 'id': a_id, 'isDefault': True})
    both('印: 1件（鍵も）', '/marks', {'user_id': ME, 'id': a_id, 'isDefault': True, 'isLocked': 1})
    both('印: 両方外れたら行ごと消す', '/marks', {'user_id': ME, 'id': a_id, 'isDefault': False, 'isLocked': False})
    both('印: まとめて（読めないIDは読み飛ばす）', '/marks', {'user_id': ME, 'items': [{'id': a_id, 'isLocked': True}, {'id': 'x'}, {'id': None}, 5, {'id': str(s_id), 'isDefault': 'y'}, {'id': 2.9, 'isLocked': 1}]})
    both('組み合わせ: 名前が空は断る', '/combo', {'user_id': ME, 'name': ' ', 'members': [a_id]})
    both('組み合わせ: メンバーが無いと断る', '/combo', {'user_id': ME, 'name': TAG + 'C', 'members': []})
    both('組み合わせ: 全部落ちると断る（消えた・無いID）', '/combo', {'user_id': ME, 'name': TAG + 'C', 'members': [99999999]})
    _, r4 = both('組み合わせ: 新規（他人の・消えたものは落として数える）', '/combo', {'user_id': ME, 'name': TAG + 'C', 'members': [a_id, s_id, y_id, 99999999, a_id, 'x'], 'db': 'D', 'table': 'T'})
    c_id = r4.get('id')
    both('組み合わせ: 組み合わせ自身は入れない', '/combo', {'user_id': ME, 'name': TAG + 'C2', 'members': [a_id, c_id]})
    both('組み合わせ: 同じ名前は更新に倒れる', '/combo', {'user_id': ME, 'name': TAG + 'ｃ'.replace('ｃ', 'C'), 'members': [s_id], 'db': 'D', 'table': 'T'})
    both('組み合わせ: みんなのもの', '/combo', {'user_id': ME, 'name': TAG + 'CS', 'members': [s_id], 'shared': 1, 'mode': 'schedule'})
    both('組み合わせ: IDで名前だけ直す', '/combo', {'user_id': ME, 'id': c_id, 'name': TAG + 'C3'})
    both('組み合わせ: IDでメンバーだけ直す', '/combo', {'user_id': ME, 'id': c_id, 'members': [a_id]})
    both('組み合わせ: 変えるものが無いと断る', '/combo', {'user_id': ME, 'id': c_id})
    both('組み合わせ: 無いIDは404', '/combo', {'user_id': ME, 'id': 99999999, 'name': 'x'})
    both('組み合わせ: 他人のものは403', '/combo', {'user_id': ME, 'id': y_id, 'name': 'x', 'members': [s_id]})
    both('削除: IDが無いと断る', '/delete', {'user_id': ME})
    both('削除: 他人の個人フィルタは消せない（403）', '/delete', {'user_id': ME, 'id': y_id})
    both('削除: みんなのものは誰でも消せる', '/delete', {'user_id': YOU, 'id': s_id})
    both('削除: 無効にする', '/delete', {'user_id': ME, 'id': a_id})
    both('削除: 無いIDでも成功', '/delete', {'user_id': ME, 'id': 99999999})
    both('更新: 消したものは404', '/update', {'user_id': ME, 'id': a_id, 'name': 'x'})
    both('登録: 消した行へ同じ名前で登録すると戻る', '', {'user_id': ME, 'name': TAG + 'A2', 'filters': fl('q'), 'db': 'D', 'table': 'T', 'owner': ME})

    # 読む側: 入口の一覧が書いた行を返す
    code, j = http('GET', '/api/filter-presets?user_id=' + ME + '&db=D&table=T')
    names = sorted(x['name'] for x in j.get('items', []) if x['name'].startswith(TAG))
    rec('読む: 書いた保存したフィルタが一覧に出る（組み合わせは条件へ展開される）', code == 200 and TAG + 'A2' in names and any(x['name'] == TAG + 'C3' for x in j.get('items', [])), names)

    # ---- Flask に実体が無い ----
    from backend.access_mode import _SERVED_BY_RUST
    ns = ('register', 'update', 'use', 'delete', 'marks', 'owner', 'combo')
    rec('Flask の書く口は無く、Rust が答える印がある', all('masters.filter_preset_' + n in _SERVED_BY_RUST for n in ns))
    src = open(os.path.join(ROOT, 'backend', 'routes', 'masters', 'filters.py'), encoding='utf-8').read()
    rec('filters.py に保存したフィルタの書く POST が残っていない', "@bp.post('/api/filter-presets" not in src)
finally:
    try:
        code, j = http('GET', '/api/filter-presets?user_id=%s' % TAG)
        for x in j.get('items', []):
            if x['name'].startswith(TAG) and x.get('mine') is not False:
                http('POST', '/api/filter-presets/delete', {'id': x['id'], 'user_id': x.get('owner') or TAG + 'me'})
    except Exception as e:
        print('片付けに失敗', e)

print('合計: %d/%d PASS' % (sum(R), len(R)))
sys.exit(0 if all(R) else 1)
