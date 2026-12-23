# -*- coding: utf-8 -*-
"""測定記録（[Web測定バックアップ]）の書き手（Rust・§9.776・口も Rust は§9.811）。

固定するのは:
  1. 突き合わせ: 凍結した Python 版（`tests/lib/records_store_oracle.py`）と同じ操作を画面の口から流して、同じ行になる
     （最初の保存・入れ直しで「始めた人・端末・日時」を残す・画面が始めた人を送る・更新者は常にこの端末・40字で切る・消す・古い表へ列を足す）
  2. 必須が足りない・権限が無いときの断りと、大きな日本語の本文が欠けないこと
どのファイルへ書くか（設備ごと・付け替え・手元への落とし）は`test_recsplit`が見る。本物の置き場には触れない（`own_app`）。
"""
import json
import pathlib
import shutil
import sqlite3
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT), str(ROOT / 'tests' / 'lib')]
from own_app import App                        # noqa: E402
import records_store_oracle as ro              # noqa: E402
from backend.db_access import connect          # noqa: E402

R = []
USER, PC = 'rs_user', 'RS-PC'


def rec(n, ok, d=''):
    R.append(bool(ok)); print(('PASS' if ok else 'FAIL') + ': ' + n + (' -- ' + str(d)[:400] if d else ''))


def rows(path):
    c = sqlite3.connect(str(path))
    try:
        cur = c.execute('SELECT * FROM [Web測定バックアップ] ORDER BY [記録ID]')
        names = [d[0] for d in cur.description]
        return [{k: v for k, v in zip(names, r) if k != '更新日時'} for r in cur.fetchall()]
    finally:
        c.close()


def cols(path):
    c = sqlite3.connect(str(path))
    try:
        return sorted(r[1] for r in c.execute('PRAGMA table_info([Web測定バックアップ])'))
    finally:
        c.close()


def old_table(path):
    """監査の列がまだ無い表（前の版のアプリが作った形）に、1行だけ。"""
    path.parent.mkdir(parents=True, exist_ok=True)
    c = sqlite3.connect(str(path))
    c.execute('CREATE TABLE [Web測定バックアップ] ([記録ID] TEXT, [設備] TEXT, [ロット番号] TEXT, [検査番号] TEXT, [鋳造番号] TEXT, '
              '[状態] TEXT, [更新日時] DATETIME, [圧縮形式] TEXT, [ペイロード] TEXT)')
    c.execute("INSERT INTO [Web測定バックアップ] ([記録ID],[ペイロード]) VALUES ('old','z')")
    c.commit(); c.close()


tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl-recstore-'))
apps = []
try:
    a = App(tmp / 'pc', {'pc_name': PC})
    apps.append(a)
    a.mode('edit')
    mine, py = a.home / 'db' / 'records.sqlite3', tmp / 'py' / 'records.sqlite3'
    old_table(mine); old_table(py)
    pc = connect(py, False, 'sqlite')

    def both(name, x):
        """画面の口と Python 版へ同じ保存を流し、残った行が同じか。"""
        ro.save(pc, dict(x), USER, PC)
        code, j = a.call('/api/measurement/backup', dict(x, user_id=USER))
        same = code == 200 and rows(py) == rows(mine)
        rec(name, same, '' if same else f'{code} {j} Python={rows(py)} Rust={rows(mine)}')

    base = {'id': 'a', 'equipment': 'LS4', 'lotNo': 'L1', 'status': '編集中', 'codec': 'delimiter-v1', 'payload': 'p1'}
    both('古い表（監査の列が無い）へ書くと列を足し、残っていた行はそのまま。始めた人・端末・日時は画面の値',
         dict(base, created_by='starter', created_pc='PC-S', created_at='2026-01-01 00:00:00', updated_at_iso='2026-01-01T00:00:00Z'))
    rec('列は Python 版と同じ', cols(py) == cols(mine), (cols(py), cols(mine)))
    both('入れ直し: 始めた人を送らなくても前の行が残り、更新者はこの端末', dict(base, payload='p2', created_by='', created_pc='', created_at=''))
    both('入れ直し: 画面が別の始めた人を送ればそれが勝つ', dict(base, payload='p3', created_by='other', created_pc='PC-O', created_at='2026-02-02 00:00:00'))
    both('最初の保存: 始めた人を送らないとこの端末', dict(base, id='b', created_by='', created_pc='', created_at=''))
    both('検査番号・鋳造番号・状態・形式を送る', dict(base, id='c', inspectionNo='I1', castingNo='C1', status='完了', codec='x'))
    both('更新時刻ISOは40字で切る', dict(base, id='d', updated_at_iso='y' * 60))
    both('空白だけの始めた人は無いものとして扱う', dict(base, created_by='   ', created_pc='  ', payload='p4'))
    both('状態と形式を送らなければ既定（編集中・delimiter-v1）', {k: v for k, v in dict(base, id='e').items() if k not in ('status', 'codec')})
    both('大きな日本語の本文（約460KB）が欠けない', dict(base, id='f', payload='汚れ位置・発見設備' * 17000))

    n = ro.delete(pc, ['a', 'zz'])
    code, j = a.call('/api/measurement/backup/delete', {'ids': ['a', 'zz']})
    rec('削除: 渡した記録IDだけ消え、無いIDは数えない', code == 200 and j['deleted'] == n == 1 and rows(py) == rows(mine), (code, j, n))
    rec('削除: 1件だけ`id`でも消せる', a.call('/api/measurement/backup/delete', {'id': 'b'})[1].get('deleted') == 1)

    for miss, x in (('id,lotNo,payload', {}), ('payload', {'id': 'x', 'lotNo': 'L'}), ('id', {'id': '  ', 'lotNo': 'L', 'payload': 'p'})):
        code, j = a.call('/api/measurement/backup', x)
        rec(f'必須が足りないと400で名指しする（{miss}）', (code, j) == (400, {'error': '必須項目不足: ' + miss}), (code, j))

    was = json.dumps(rows(mine), ensure_ascii=False)
    a.mode('view')
    denied = [a.call('/api/measurement/backup', dict(base, id='v'))[0], a.call('/api/measurement/backup/delete', {'id': 'c'})[0]]
    rec('閲覧モードでは保存も削除も断る（何も変わらない）', denied == [403, 403] and json.dumps(rows(mine), ensure_ascii=False) == was, denied)
    a.mode('schedule')
    codes = [a.call('/api/measurement/backup', dict(base, id='v'))[0], a.call('/api/measurement/backup/delete', {'id': 'c'})[0]]
    rec('スケジュールモードでは保存は断り、削除はできる', codes == [403, 200], codes)
finally:
    for x in apps:
        x.close()
    shutil.rmtree(tmp, ignore_errors=True)

print('%d/%d' % (sum(R), len(R)))
sys.exit(0 if R and all(R) else 1)
