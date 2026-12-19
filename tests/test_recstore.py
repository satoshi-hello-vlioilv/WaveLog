# -*- coding: utf-8 -*-
"""測定記録（[Web測定バックアップ]）の書き手（Rust・§9.776）。

書く口（`/__core/records/save`・`/delete`）は Rust の入口が答える。Flask の`/api/measurement/backup`・`/backup/delete`は
書く先を決めて口を呼ぶだけ。固定するのは:
  1. 口の突き合わせ: 凍結した Python 版（`tests/lib/records_store_oracle.py`）と同じ操作を流して、同じ行になる
     （最初の保存・入れ直しで「始めた人・端末・日時」を残す・画面が始めた人を送る・更新者は常にこの端末・40字で切る・消す・無い表・古い表へ列を足す）
  2. 端から端: Flask の口で保存→読む口で取れる→設備を付け替えると前のファイルから消える→削除で消える（実績の読みの控えも古くならない）
実機の記録は動かさない。口の突き合わせは一時のファイル、端から端は網専用の記録IDを作って必ず消す。
"""
import os, sys, json, sqlite3, tempfile, urllib.request, urllib.error
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
sys.path.insert(0, os.path.join(ROOT, 'tests', 'lib'))
from backend.db_access import connect                      # noqa: E402
import records_store_oracle as ro                          # noqa: E402

B = 'http://127.0.0.1:5029'
TAG = 'rs%d' % os.getpid()
R = []
TIME_COLS = ('更新日時',)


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


def rows(path):
    if not Path(path).exists():
        return None
    c = sqlite3.connect(path)
    try:
        if not c.execute("SELECT 1 FROM sqlite_master WHERE name='Web測定バックアップ'").fetchall():
            return []
        cur = c.execute('SELECT * FROM [Web測定バックアップ] ORDER BY [記録ID]')
        names = [d[0] for d in cur.description]
        return [{k: v for k, v in zip(names, r) if k not in TIME_COLS} for r in cur.fetchall()]
    finally:
        c.close()


def cols(path):
    c = sqlite3.connect(path)
    try:
        return sorted(r[1] for r in c.execute('PRAGMA table_info([Web測定バックアップ])'))
    finally:
        c.close()


tmp = Path(tempfile.mkdtemp())
USER, PC = 'rs_user', 'RS-PC'
made_ids = []
master = None
try:
    http('POST', '/api/access-mode', {'mode': 'edit'})
    py_file, rs_file = tmp / 'py' / 'records.sqlite3', tmp / 'rs' / 'records.sqlite3'
    py_file.parent.mkdir(); rs_file.parent.mkdir()
    pc = connect(py_file, False, 'sqlite')

    def both(name, x):
        ro.save(pc, dict(x), USER, PC)
        code, j = http('POST', '/__core/records/save', dict(x, path=str(rs_file), user=USER, pc=PC))
        same = code == 200 and rows(py_file) == rows(rs_file)
        rec(name, same, f'{code} {j} Python={rows(py_file)} Rust={rows(rs_file)}' if not same else '')

    base = {'id': TAG + 'a', 'equipment': 'LS4', 'lotNo': 'L1', 'status': '編集中', 'codec': 'delimiter-v1', 'payload': 'p1'}
    both('最初の保存: 画面が始めた人・端末・日時を送る', dict(base, created_by='starter', created_pc='PC-S', created_at='2026-01-01 00:00:00', updated_at_iso='2026-01-01T00:00:00Z'))
    both('入れ直し: 始めた人を送らなくても前の行が残り、更新者はこの端末', dict(base, payload='p2', created_by='', created_pc='', created_at=''))
    both('入れ直し: 画面が別の始めた人を送ればそれが勝つ', dict(base, payload='p3', created_by='other', created_pc='PC-O', created_at='2026-02-02 00:00:00'))
    both('最初の保存: 始めた人を送らないとこの端末', dict({**base, 'id': TAG + 'b'}, created_by='', created_pc='', created_at=''))
    both('検査番号・鋳造番号・状態・形式を送る', dict({**base, 'id': TAG + 'c'}, inspectionNo='I1', castingNo='C1', status='完了', codec='x'))
    both('更新時刻ISOは40字で切る', dict({**base, 'id': TAG + 'd'}, updated_at_iso='y' * 60))
    both('空白だけの始めた人は無いものとして扱う', dict({**base, 'id': TAG + 'a'}, created_by='   ', created_pc='  ', payload='p4'))
    rec('列は Python 版と同じ', cols(py_file) == cols(rs_file), (cols(py_file), cols(rs_file)))

    # 古い表（監査列が無い）へ書くと列を足す
    old_py, old_rs = tmp / 'py' / 'old.sqlite3', tmp / 'rs' / 'old.sqlite3'
    for f in (old_py, old_rs):
        c0 = sqlite3.connect(f)
        c0.execute('CREATE TABLE [Web測定バックアップ] ([記録ID] TEXT, [設備] TEXT, [ロット番号] TEXT, [検査番号] TEXT, [鋳造番号] TEXT, [状態] TEXT, [更新日時] DATETIME, [圧縮形式] TEXT, [ペイロード] TEXT)')
        c0.execute("INSERT INTO [Web測定バックアップ] ([記録ID],[ペイロード]) VALUES ('old','z')")
        c0.commit(); c0.close()
    ro.save(connect(old_py, False, 'sqlite'), dict(base, id=TAG + 'e'), USER, PC)
    code, j = http('POST', '/__core/records/save', dict(base, id=TAG + 'e', path=str(old_rs), user=USER, pc=PC))
    rec('古い表へ書くと監査列を足し、残っていた行はそのまま', code == 200 and cols(old_py) == cols(old_rs) and rows(old_py) == rows(old_rs), (code, j, rows(old_py), rows(old_rs)))

    # 削除
    n_py = ro.delete(pc, [TAG + 'a', TAG + 'zz'])
    code, j = http('POST', '/__core/records/delete', {'path': str(rs_file), 'ids': [TAG + 'a', TAG + 'zz']})
    rec('削除: 渡した記録IDだけ消え、無いIDは数えない', code == 200 and j.get('deleted') == n_py and rows(py_file) == rows(rs_file), (code, j, n_py))
    code, j = http('POST', '/__core/records/delete', {'path': str(tmp / 'rs' / 'none.sqlite3'), 'ids': ['x']})
    rec('削除: 表の無いファイルは作って0件', code == 200 and j.get('deleted') == 0, (code, j))
    code, j = http('POST', '/__core/records/save', {'id': 'x'})
    rec('口: 書く先が無いと400', code == 400, (code, j))
    code, j = http('POST', '/__core/records/save', {'path': str(rs_file)})
    rec('口: 記録IDが無いと400', code == 400, (code, j))

    # 端から端（Flask の口→Rust の口→読む口）
    EQ1, EQ2 = '網A' + TAG, '網B' + TAG
    rid = TAG + 'e2e'
    made_ids.append(rid)
    code, j = http('POST', '/api/measurement/backup', {'id': rid, 'lotNo': 'LOT-' + TAG, 'equipment': EQ1, 'payload': 'e2e1', 'status': '編集中'})
    rec('端から端: 保存できる', code == 200 and j.get('ok') and j.get('meas_path'), (code, j))
    target1 = j.get('meas_path')
    code, g = http('GET', '/api/measurement/backup/get?id=' + rid)
    rec('端から端: 読む口で取れる（読みの控えが古くない）', code == 200 and 'e2e1' in json.dumps(g, ensure_ascii=False), (code, str(g)[:200]))
    code, j = http('POST', '/api/measurement/backup', {'id': rid, 'lotNo': 'LOT-' + TAG, 'equipment': EQ2, 'payload': 'e2e2'})
    target2 = j.get('meas_path')
    left = [r for r in (rows(target1) or []) if r['記録ID'] == rid] if target1 and target1 != target2 else []
    rec('端から端: 設備を付け替えると前のファイルから消える', code == 200 and not left, (code, j, left, target1, target2))
    code, g = http('GET', '/api/measurement/backup/get?id=' + rid)
    rec('端から端: 付け替え後は新しい内容', code == 200 and 'e2e2' in json.dumps(g, ensure_ascii=False), (code, str(g)[:200]))
    code, j = http('POST', '/api/measurement/backup/delete', {'ids': [rid]})
    rec('端から端: 削除で消える', code == 200 and j.get('deleted') == 1, (code, j))
    code, g = http('GET', '/api/measurement/backup/get?id=' + rid)
    rec('端から端: 消したあとは読めない', 'e2e' not in json.dumps(g, ensure_ascii=False), (code, str(g)[:200]))
    code, j = http('POST', '/api/measurement/backup', {'id': '', 'lotNo': '', 'payload': ''})
    rec('端から端: 必須が足りないと400', code == 400, (code, j))
finally:
    for rid in made_ids:
        try:
            http('POST', '/api/measurement/backup/delete', {'ids': [rid]})
        except Exception as e:
            print('後片付けに失敗:', repr(e))

print('%d/%d' % (sum(R), len(R)))
sys.exit(0 if R and all(R) else 1)
