# -*- coding: utf-8 -*-
"""列プリセット3口・表示ルール2口・2表の用意の書き手（Rust・§9.768）。

書く口は Rust の入口が答える（Flask には無い）。固定するのは**凍結した Python 版（`tests/lib/column_prefs_oracle.py`）と
同じ操作を流して、答え（状態コード・本文）も表の中身も同じになる**こと:
  1. 表の用意: 新しい表・古い表（列の値が無い／監査列が無い）から、列の顔ぶれ・「作ったか」・索引が同じ
  2. 列プリセット: 保存（断り・新規・同じ名前は更新）・更新（名前の付け替え・内容は渡さなければ残す・無いIDは404）・削除
  3. 表示ルール: 保存（断り・全置換・空の行は捨てる・式・色・見る列の値）・削除（使っている列を返す）
実機の共有マスタは動かさず、動いている入口のマスタの**写し**に流して比べる。
"""
import os, sys, json, sqlite3, tempfile, urllib.request, urllib.error
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
sys.path.insert(0, os.path.join(ROOT, 'tests', 'lib'))
from backend.db_access import connect                      # noqa: E402
import column_prefs_oracle as co                           # noqa: E402

B = 'http://127.0.0.1:5029'
TAG = 'cp%d' % os.getpid()
R = []
PRESET, RULE = '列プリセットマスタ', '表示ルールマスタ'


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
    code, j = http('POST', '/__core/column-prefs/ensure', {'op': op, 'path': str(p)})
    return j


def cols(c, t):
    return sorted(r[1] for r in c.cursor().execute('PRAGMA table_info([%s])' % t))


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
    cur.execute('SELECT * FROM [%s] ORDER BY 1' % t)
    names = [d[0] for d in cur.description]
    return [{k: v for k, v in zip(names, r) if k not in skip} for r in cur.fetchall()]


def strip(o):
    """時刻（いつ書いたか）だけは比べない。"""
    if isinstance(o, dict):
        return {k: strip(v) for k, v in o.items() if k != 'updatedAt'}
    if isinstance(o, list):
        return [strip(v) for v in o]
    return o


def fresh(name):
    p = Path(tempfile.mkdtemp()) / name
    return p, connect(p, False, 'sqlite')


OLD_RULE = ('CREATE TABLE [表示ルールマスタ] ([ID] INTEGER PRIMARY KEY AUTOINCREMENT, [ルール名] TEXT, [表示順] INTEGER, [条件JSON] TEXT, '
            '[表示値] TEXT, [色] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')
OLD_PRESET = ('CREATE TABLE [列プリセットマスタ] ([プリセットID] INTEGER PRIMARY KEY AUTOINCREMENT, [対象] TEXT, [名称] TEXT, [説明] TEXT, '
              '[内容JSON] TEXT, [表示順] INTEGER, [有効] INTEGER, [登録日時] DATETIME, [更新日時] DATETIME)')

try:
    http('POST', '/api/access-mode', {'mode': 'edit'})

    # ---- 1. 表の用意 ----
    for op, tbl, fn in (('preset', PRESET, co.ensure_column_preset_table), ('rule', RULE, co.ensure_display_rule_table)):
        pp, pc = fresh('p.sqlite3'); rp, rc = fresh('r.sqlite3')
        a = fn(pc); b = door(rp, op)
        rec(f'{tbl}: 新しい表を作ったかが同じ（True）', a is True and b.get('created') is True, (a, b))
        rec(f'{tbl}: 列の顔ぶれが同じ', cols(pc, tbl) == cols(rc, tbl), (cols(pc, tbl), cols(rc, tbl)))
        order = lambda c: [r[1] for r in c.cursor().execute('PRAGMA table_info([%s])' % tbl)]
        rec(f'{tbl}: 列の並びが同じ', order(pc) == order(rc), (order(pc), order(rc)))
        idx = lambda c: sorted(r[0] for r in c.cursor().execute("SELECT name FROM sqlite_master WHERE type='index' AND tbl_name=? AND name LIKE 'IX_%'", [tbl]))
        rec(f'{tbl}: 索引が同じ', idx(pc) == idx(rc), (idx(pc), idx(rc)))
        rec(f'{tbl}: 2回目は作らない', door(rp, op).get('created') is False)
    for op, tbl, ddl, fn in (('preset', PRESET, OLD_PRESET, co.ensure_column_preset_table), ('rule', RULE, OLD_RULE, co.ensure_display_rule_table)):
        pairs = []
        for nm in ('po.sqlite3', 'ro.sqlite3'):
            p, c = fresh(nm); c.cursor().execute(ddl); c.commit(); pairs.append((p, c))
        a = fn(pairs[0][1]); b = door(pairs[1][0], op)
        rec(f'{tbl}: 古い表は作らず列を足す（同じ顔ぶれ）', a is False and b.get('created') is False and cols(pairs[0][1], tbl) == cols(pairs[1][1], tbl),
            (a, b, cols(pairs[0][1], tbl), cols(pairs[1][1], tbl)))

    # ---- 2〜3. 同じ操作を写しと入口へ流す ----
    code, j = http('GET', '/api/filter-presets')
    master = j.get('master_path')
    rec('入口のマスタの置き場が分かる', bool(master) and os.path.exists(master), j)
    work = snap(master)
    oc = connect(work, False, 'sqlite')
    ORACLE = {'/api/column-preset-master': co.preset_save, '/api/column-preset-master/update': co.preset_update,
              '/api/column-preset-master/delete': co.preset_delete, '/api/display-rule-master': co.rule_save,
              '/api/display-rule-master/delete': co.rule_delete}

    def both(name, url, x):
        ps, pb = ORACLE[url](oc, dict(x))
        rs, rb = http('POST', url, x)
        now = connect(snap(master), True, 'sqlite')
        same = (ps, strip(pb)) == (rs, strip(rb)) and rows(oc, PRESET) == rows(now, PRESET) and rows(oc, RULE) == rows(now, RULE)
        rec(name, same, f'Python={ps} {pb} Rust={rs} {rb}' if not same else f'{ps}')
        return rs, rb

    U = TAG + 'u'; T1, T2 = 'list:' + TAG + ':a', 'list:' + TAG + ':b'
    rich = {'order': ['b', ' a ', 'b', '', 'c'], 'widths': {'a': 5000, 'b': 'x', 'c': '120.9', 'd': 3, 'e': None, 'f': True},
            'hidden': ['z', 'y', 'z', ' '], 'names': {'a': ' 名前 ', 'b': ''}, 'rules': {'a': 'r1'}, 'formulas': {'a': '=1+1'},
            'formats': {'a': {'kind': 'number', 'decimals': '2', 'thousands': 1, 'prefix': '¥¥¥¥¥¥¥¥¥¥', 'pattern': 'p'}, 'b': {'kind': 'bogus'}, 'c': {'decimals': 9}},
            'extra': 'x'}
    both('列プリセット保存: 内容が辞書でないと断る', '/api/column-preset-master', {'user_id': U, 'target': T1, 'name': 'n', 'body': 'abc'})
    both('列プリセット保存: 内容が無いと断る', '/api/column-preset-master', {'user_id': U, 'target': T1, 'name': 'n'})
    both('列プリセット保存: 対象が空は400', '/api/column-preset-master', {'user_id': U, 'target': ' ', 'name': 'n', 'body': {}})
    both('列プリセット保存: 名前が空は400', '/api/column-preset-master', {'user_id': U, 'target': T1, 'name': ' ', 'body': {}})
    _, r1 = both('列プリセット保存: 新規（知らない鍵は捨て・幅は丸める）', '/api/column-preset-master', {'user_id': U, 'target': T1, 'name': TAG + 'A', 'note': 'メモ', 'body': rich})
    a_id = r1.get('id')
    both('列プリセット保存: 同じ名前は上書き（説明も替わる）', '/api/column-preset-master', {'user_id': U, 'target': T1, 'name': TAG + 'A', 'note': '更新', 'body': {'order': ['q']}})
    _, r2 = both('列プリセット保存: 別の対象は別の行', '/api/column-preset-master', {'user_id': U, 'target': T2, 'name': TAG + 'A', 'body': {'hidden': ['h']}})
    b_id = r2.get('id')
    both('列プリセット保存: 並びでない値でも落ちずに整える', '/api/column-preset-master', {'user_id': U, 'target': T2, 'name': TAG + 'B', 'body': {'order': 'ab', 'widths': {}, 'hidden': {'k': 1}}})
    both('列プリセット更新: IDが無いと400', '/api/column-preset-master/update', {'user_id': U, 'name': 'x'})
    both('列プリセット更新: 名前が空は400', '/api/column-preset-master/update', {'user_id': U, 'id': a_id, 'name': ' '})
    both('列プリセット更新: 無いIDは404', '/api/column-preset-master/update', {'user_id': U, 'id': 99999999, 'name': 'x'})
    both('列プリセット更新: 名前だけ付け替える（内容は残る）', '/api/column-preset-master/update', {'user_id': U, 'id': a_id, 'name': TAG + 'A改', 'note': '新しい説明'})
    both('列プリセット更新: 内容を差し替える', '/api/column-preset-master/update', {'user_id': U, 'id': a_id, 'name': TAG + 'A改', 'body': rich})
    both('列プリセット更新: IDを文字で渡しても引ける', '/api/column-preset-master/update', {'user_id': U, 'id': str(b_id), 'name': TAG + 'A2'})
    both('列プリセット削除: IDが無いと400', '/api/column-preset-master/delete', {'user_id': U, 'target': T1})
    both('列プリセット削除: 消す', '/api/column-preset-master/delete', {'user_id': U, 'id': a_id, 'target': T1})
    both('列プリセット削除: 無いIDは0件で成功', '/api/column-preset-master/delete', {'user_id': U, 'id': 99999999, 'target': T1})

    cond = lambda col, op, v: {'left': {'kind': 'column', 'column': col}, 'op': op, 'right': {'kind': 'value', 'value': v}}
    RN = TAG + 'R'
    both('表示ルール保存: 名前が空は400', '/api/display-rule-master', {'user_id': U, 'name': ' ', 'rows': []})
    both('表示ルール保存: 行が並びでないと400', '/api/display-rule-master', {'user_id': U, 'name': RN, 'rows': 'x'})
    both('表示ルール保存: 行が無くても通る（0行）', '/api/display-rule-master', {'user_id': U, 'name': RN + '0'})
    rows_in = [{'conditions': [cond('a', 'eq', '1'), {'join': 'or', 'left': {'kind': 'self'}, 'op': 'empty'}], 'text': '一', 'color': 'ok'},
               {'conditions': [], 'text': '', 'color': ''}, 'zz',
               {'conditions': [{'kind': 'group', 'conditions': [cond('b', 'gt', '3'), {'left': {'kind': 'calc', 'expr': '[a]*2'}, 'op': 'formula'}]}], 'text': '=[a]&"x"', 'color': 'bogus'},
               {'conditions': [{'op': 'nope'}], 'text': 'x' * 200}, {'conditions': [], 'text': 0}]
    both('表示ルール保存: 条件・式・色・長い字・空の行・見る列の値', '/api/display-rule-master', {'user_id': U, 'name': RN, 'rows': rows_in, 'self': 'shown'})
    both('表示ルール保存: 全置換（前の行は消える）・見る列の値は既定へ', '/api/display-rule-master', {'user_id': U, 'name': RN, 'rows': [{'text': '二'}], 'self': 'x'})
    both('表示ルール保存: 長い名前は60字で切る', '/api/display-rule-master', {'user_id': U, 'name': TAG + 'L' * 80, 'rows': [{'text': 'a'}]})
    # 使っている列
    for conn in (oc, connect(Path(master), False, 'sqlite')):
        cur = conn.cursor()
        cols_l = [r[1] for r in cur.execute('PRAGMA table_info([列レイアウトマスタ])')]
        if cols_l and '読み替えルール' in cols_l:
            cur.execute('INSERT INTO [列レイアウトマスタ] ([対象],[列名],[表示順],[読み替えルール]) VALUES (?,?,?,?)', ['list:' + TAG, '列X', 1, RN])
            conn.commit()
    both('表示ルール削除: 名前が空は400', '/api/display-rule-master/delete', {'user_id': U, 'name': ' '})
    both('表示ルール削除: 使っている列を返して消す', '/api/display-rule-master/delete', {'user_id': U, 'name': RN})
    both('表示ルール削除: 無い名前は0件で成功', '/api/display-rule-master/delete', {'user_id': U, 'name': TAG + '無し'})

    # ---- 読む側 ----
    LONG = (TAG + 'L' * 80)[:60]
    code, j = http('GET', '/api/column-preset-master?target=' + urllib.request.quote(T2))
    names = sorted(x['name'] for x in j.get('items', []))
    rec('読む: 書いた列プリセットが一覧に出る', code == 200 and names == sorted([TAG + 'A2', TAG + 'B']), names)
    code, j = http('GET', '/api/display-rule-master')
    rec('読む: 書いた表示ルールが出る（見る列の値つき）', code == 200 and RN + '0' not in j.get('rules', {}) and LONG in j.get('rules', {}) and j.get('options', {}).get(LONG) == {'self': 'raw'}, list(j.get('rules', {}))[:5])

    # ---- Flask に実体が無い ----
    from backend.access_mode import _SERVED_BY_RUST
    ns = ('column_preset_master_save', 'column_preset_master_update', 'column_preset_master_delete', 'display_rule_master_save', 'display_rule_master_delete')
    rec('Flask の書く口は無く、Rust が答える印がある', all('masters.' + n in _SERVED_BY_RUST for n in ns))
    src = open(os.path.join(ROOT, 'backend', 'routes', 'masters', 'columns.py'), encoding='utf-8').read()
    rec('columns.py に列プリセット・表示ルールの書く POST が残っていない',
        "@bp.post('/api/column-preset-master" not in src and "@bp.post('/api/display-rule-master" not in src)
finally:
    try:
        code, j = http('GET', '/api/column-preset-master')
        for x in j.get('items', []):
            if x['target'].startswith('list:' + TAG):
                http('POST', '/api/column-preset-master/delete', {'id': x['id'], 'target': x['target']})
        code, j = http('GET', '/api/display-rule-master')
        for n in list(j.get('rules', {})):
            if n.startswith(TAG):
                http('POST', '/api/display-rule-master/delete', {'name': n})
        mc = connect(Path(master), False, 'sqlite')
        if [1 for _ in mc.cursor().execute("SELECT 1 FROM sqlite_master WHERE name='列レイアウトマスタ'")]:
            mc.cursor().execute('DELETE FROM [列レイアウトマスタ] WHERE [対象]=?', ['list:' + TAG]); mc.commit()
    except Exception as e:
        print('片付けに失敗', e)

print('合計: %d/%d PASS' % (sum(R), len(R)))
sys.exit(0 if all(R) else 1)
