# -*- coding: utf-8 -*-
"""選択履歴マスタの書き手（Rust・§9.771）。

書く口（POST /api/measurement/choice-usage）は Rust の入口が答える（Flask には無い）。固定するのは**凍結した Python 版
（`tests/lib/choice_usage_oracle.py`）と同じ操作を流して、答え（状態コード・本文）も表の中身も同じになる**こと:
  1. 断り（設備名が空・picks が辞書でない）
  2. 数える（新しい値は1・同じ値をもう一度で2・`-`と空は数えない）
  3. 設備名の全角/半角・大文字小文字のゆれは同じ設備
  4. 別の設備は別の行
  5. 数えたあと、読む側（測定の文脈 `choice_usage`）にも出る
実機の共有マスタは動かさず、動いている入口のマスタの**写し**に流して比べる。表の用意・同じ設備名の吸収は Rust の単体の試験も見る。
"""
import os, sys, json, sqlite3, tempfile, urllib.request, urllib.error
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
sys.path.insert(0, os.path.join(ROOT, 'tests', 'lib'))
from backend.db_access import connect                      # noqa: E402
import choice_usage_oracle as co                           # noqa: E402

B = 'http://127.0.0.1:5029'
TAG = 'cu%d' % os.getpid()
R = []
TABLE = '選択履歴マスタ'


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


def rows(c):
    cur = c.cursor()
    if not cur.execute("SELECT 1 FROM sqlite_master WHERE name=?", [TABLE]).fetchall():
        return []
    cur.execute('SELECT * FROM [%s] WHERE [設備名] LIKE ? ORDER BY [ID]' % TABLE, ['%' + TAG + '%'])
    names = [d[0] for d in cur.description]
    skip = ('登録日時', '更新日時', '最終使用日時', 'ID')
    return [{k: v for k, v in zip(names, r) if k not in skip} for r in cur.fetchall()]


def cols(c):
    return sorted(r[1] for r in c.cursor().execute('PRAGMA table_info([%s])' % TABLE))


def purge(master):
    with connect(Path(master), False, 'sqlite') as c:
        if c.cursor().execute("SELECT 1 FROM sqlite_master WHERE name=?", [TABLE]).fetchall():
            c.cursor().execute('DELETE FROM [%s] WHERE [設備名] LIKE ?' % TABLE, ['%' + TAG + '%'])
            c.commit()


master = None
try:
    http('POST', '/api/access-mode', {'mode': 'edit'})
    code, j = http('GET', '/api/filter-presets')
    master = j.get('master_path')
    rec('入口のマスタの置き場が分かる', bool(master) and os.path.exists(master), j)
    work = snap(master)
    oc = connect(work, False, 'sqlite')
    P = '/api/measurement/choice-usage'
    EQ = TAG + 'ＡＢｃ'

    def both(name, x):
        ps, pb = co.post(oc, dict(x))
        rs, rb = http('POST', P, x)
        now = connect(snap(master), True, 'sqlite')
        same = (ps, pb) == (rs, rb) and rows(oc) == rows(now)
        rec(name, same, f'Python={ps} {pb} Rust={rs} {rb}' if not same else f'{ps} {pb}')
        return rs, rb

    both('断り: 設備名が空は400', {'equipment': ' ', 'picks': {'operator': 'a'}})
    both('断り: picks が辞書でないと400', {'equipment': EQ, 'picks': ['a']})
    both('断り: 設備名が無くても400', {'picks': {'operator': 'a'}})
    both('数える: 新しい値は1', {'equipment': EQ, 'picks': {'operator': '山田', 'inspector': '佐藤'}, 'user_id': 'u1'})
    both('数える: 同じ値をもう一度で2', {'equipment': EQ, 'picks': {'operator': '山田'}, 'user_id': 'u2'})
    both('数えない: ハイフンと空', {'equipment': EQ, 'picks': {'operator': '-', 'inspector': '', 'packer': '  ', ' ': 'x'}})
    both('数える: picks が無くても通る（0件）', {'equipment': EQ})
    both('ゆれ: 設備名の大文字小文字・全角半角は同じ設備', {'equipment': TAG + 'abc', 'picks': {'operator': '山田'}})
    both('別の設備は別の行', {'equipment': TAG + 'XYZ', 'picks': {'operator': '山田'}})
    both('値の前後の空白は取る', {'equipment': EQ, 'picks': {' operator ': ' 山田 '}})
    both('数の値も字として数える', {'equipment': EQ, 'picks': {'lot': 12}})

    now = connect(snap(master), True, 'sqlite')
    rec('表の列は Python 版と同じ', cols(oc) == cols(now), (cols(oc), cols(now)))
    code, ctx = http('GET', '/api/measurement/context?equipment=' + urllib.request.quote(EQ))
    cu = (ctx or {}).get('choice_usage') or {}
    rec('読む側（測定の文脈）にも出る', (cu.get('operator') or {}).get('山田') == 4, cu)
finally:
    try:
        if master:
            purge(master)
    except Exception as e:
        print("後片付けに失敗:", repr(e))

print('%d/%d' % (sum(R), len(R)))
sys.exit(0 if R and all(R) else 1)
