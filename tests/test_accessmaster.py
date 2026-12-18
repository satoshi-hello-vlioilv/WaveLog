# -*- coding: utf-8 -*-
"""アクセス権限マスタの「登録・更新・削除」と表の用意の書き手（Rust・§9.764）。

書く口は Rust の入口（`/__core/access/permission`・一時のファイルを`path`で渡す）を通す。固定するのは**凍結した Python 版
（`tests/lib/access_master_oracle.py`）と同じ操作を同じ「頼んだ端末」で流して、答え（状態コード・本文）も表の中身も同じになること**:

  1. 表の用意: 新しい表・古い表（基本の10列だけ）から、列の顔ぶれと「作ったか」が同じ
  2. 登録: 入力の断り（両方空）・新規・同じ組み合わせ（表記ゆれ）は更新に倒れる・区分の門（管理者が居ない最初の1人・一般は与えられない・マスタ編集の上限）
  3. 更新: IDが要る・同じ組み合わせは409・自分の区分は自分で変えない・普通の更新
  4. 削除: IDが要る・上位の区分は消せない・無効化（物理削除でない）・無い行のID
"""
import os, sys, json, tempfile, urllib.request, urllib.error
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
sys.path.insert(0, os.path.join(ROOT, 'tests', 'lib'))
from backend.db_access import connect                      # noqa: E402
import access_master_oracle as ao                          # noqa: E402

B = 'http://127.0.0.1:5029'
R = []
DEV, MNT, USR, OPE = '開発者', 'メンテナンス者', '一般ユーザー', '設備作業者'


def rec(n, ok, d=''):
    R.append(bool(ok)); print(('PASS' if ok else 'FAIL') + ': ' + n + (' -- ' + str(d)[:300] if d else ''))


def door(p, body):
    req = urllib.request.Request(B + '/__core/access/permission', data=json.dumps(dict(body, path=str(p)), ensure_ascii=False).encode(),
                                 headers={'Content-Type': 'application/json'})
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            return json.loads(r.read())
    except urllib.error.HTTPError as e:
        return json.loads(e.read() or b'{}')


def fresh(name):
    p = Path(tempfile.mkdtemp()) / name
    return p, connect(p, False, 'sqlite')


def cols(c):
    return sorted(r[1] for r in c.cursor().execute('PRAGMA table_info([アクセス権限マスタ])'))


def rows(c):
    cur = c.cursor()
    if not cur.execute("SELECT 1 FROM sqlite_master WHERE name='アクセス権限マスタ'").fetchall():
        return []
    cur.execute('SELECT * FROM [アクセス権限マスタ] ORDER BY [権限ID]')
    names = [d[0] for d in cur.description]
    return [{k: v for k, v in zip(names, r) if k not in ('登録日時', '更新日時')} for r in cur.fetchall()]


# ---- 1. 表の用意 ----
pp, pc = fresh('p.sqlite3')
rp, rc = fresh('r.sqlite3')
a = ao.ensure_access_permission_table(pc)
b = door(rp, {'op': 'ensure'})
rec('新しい表: 作ったかが同じ（True）', a is True and b.get('created') is True, f'{a} {b}')
rec('新しい表: 列の顔ぶれが同じ', cols(pc) == cols(rc), (cols(pc), cols(rc)))
rec('新しい表: 一意の索引がある',
    [r[0] for r in rc.cursor().execute("SELECT name FROM sqlite_master WHERE type='index' AND name='UX_アクセス権限マスタ'")] == ['UX_アクセス権限マスタ'])
b = door(rp, {'op': 'ensure'})
rec('2回目: 作ったかは False', b.get('created') is False, b)

old = []
for nm in ('po.sqlite3', 'ro.sqlite3'):
    p, c = fresh(nm)
    c.cursor().execute('CREATE TABLE [アクセス権限マスタ] ([権限ID] INTEGER PRIMARY KEY AUTOINCREMENT, [ログインID] TEXT, [PC名] TEXT, [編集可否] INTEGER, [表示順] INTEGER, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')
    c.commit()
    old.append((p, c))
a = ao.ensure_access_permission_table(old[0][1])
b = door(old[1][0], {'op': 'ensure'})
rec('古い表（基本の10列）: 作ったかは False・列を足して同じ顔ぶれになる',
    a is False and b.get('created') is False and cols(old[0][1]) == cols(old[1][1]) and '表示列編集' in cols(old[1][1]),
    (a, b, cols(old[0][1]), cols(old[1][1])))

# ---- 2〜4. 同じ操作を同じ頼んだ端末で流す ----
pp, pc = fresh('p2.sqlite3')
rp, rc = fresh('r2.sqlite3')
ORACLE = {'register': ao.register, 'update': ao.update, 'delete': ao.delete}


def both(name, op, actor, x, uid='tester'):
    ps, pb = ORACLE[op](pc, actor, dict(x), uid)
    out = door(rp, {'op': op, 'uid': uid, 'actor_login': actor[0], 'actor_pc': actor[1], 'x': x})
    res = out.get('result') or {}
    ok = (ps, pb) == (res.get('status'), res.get('body')) and rows(pc) == rows(rc)
    rec(name, ok, f'Python={ps} {pb} Rust={out}' if not ok else f'{ps}')
    return ps, pb


NOBODY = ('nobody', 'PC-X')
full = lambda **k: dict({'canEdit': '編集可', 'canSchedule': '可', 'canFieldReorder': '不可', 'fieldReorderEquipment': '',
                          'masterEdit': '編集可', 'columnEdit': '編集可'}, **k)
both('登録: ログインIDもPC名も空は断る', 'register', NOBODY, full(loginId='', pcName='  ', role=USR))
both('登録: 管理者が居ないうちは最初の開発者を作れる', 'register', NOBODY, full(loginId='boss', pcName='PC-BOSS', role=DEV))
BOSS = ('boss', 'PC-BOSS')
both('登録: 管理者がいれば他人は開発者を作れない', 'register', NOBODY, full(loginId='x1', pcName='PC-1', role=DEV))
both('登録: 開発者は一般ユーザーを登録できる', 'register', BOSS, full(loginId='gen', pcName='PC-GEN', role=USR))
both('登録: 全角・小文字の同じ組み合わせは更新に倒れる', 'register', BOSS,
     full(loginId='ＧＥＮ', pcName='pc-gen', role=USR, canSchedule='不可', fieldReorderEquipment=' A,B '))
both('登録: ログインIDだけ（PC名は問わない）', 'register', BOSS, full(loginId='only', pcName='', role=MNT))
both('登録: PC名だけ', 'register', BOSS, full(loginId='', pcName='PC-ONLY', role=USR))
both('登録: 設備作業者に編集可のマスタ編集は与えられない（上限）', 'register', BOSS, full(loginId='ope', pcName='PC-O', role=OPE))
both('登録: 知らない区分・段は既定へ寄せる', 'register', BOSS, full(loginId='odd', pcName='PC-ODD', role='???', masterEdit='???', columnEdit='???'))
GEN = ('gen', 'PC-GEN')
both('登録: 一般ユーザーは開発者を与えられない', 'register', GEN, full(loginId='g2', pcName='PC-G2', role=DEV))
both('登録: 一般ユーザーは同格を与えられない', 'register', GEN, full(loginId='g3', pcName='PC-G3', role=USR))
both('登録: 自分の行の区分は自分では変えられない（登録の道）', 'register', GEN, full(loginId='gen', pcName='PC-GEN', role=MNT))
both('登録: 区分が変わらない自分の行は更新できる', 'register', GEN, full(loginId='gen', pcName='PC-GEN', role=USR, canEdit='閲覧のみ'))

both('更新: IDが無いと断る', 'update', BOSS, full(loginId='gen', pcName='PC-GEN', role=USR))
both('更新: ログインIDもPC名も空は断る', 'update', BOSS, full(id=2, loginId='', pcName='', role=USR))
both('更新: ほかの行と同じ組み合わせは409', 'update', BOSS, full(id=2, loginId='boss', pcName='PC-BOSS', role=USR))
both('更新: 自分の行の区分は自分では変えられない', 'update', BOSS, full(id=1, loginId='boss', pcName='PC-BOSS', role=USR))
both('更新: 普通の更新（名前と設備）', 'update', BOSS, full(id=2, loginId='gen2', pcName='PC-GEN2', role=USR, fieldReorderEquipment='*', canFieldReorder='可'))
both('更新: 無いIDでも断らない', 'update', BOSS, full(id=999, loginId='ghost', pcName='PC-G', role=USR))
both('更新: 文字のIDも同じに読む', 'update', BOSS, full(id='3', loginId='only', pcName='', role=MNT, canEdit='閲覧のみ'))
both('更新: 一般ユーザーは保守を上げられない', 'update', ('gen2', 'PC-GEN2'), full(id=3, loginId='only', pcName='', role=DEV))

both('削除: IDが無いと断る', 'delete', BOSS, {})
both('削除: 一般ユーザーは開発者の行を消せない', 'delete', ('gen2', 'PC-GEN2'), {'id': 1})
both('削除: 自分の行は消せない（区分が戻るので）', 'delete', BOSS, {'id': 1})
both('削除: 開発者は保守の行を無効にできる', 'delete', BOSS, {'id': 3})
both('削除: 無い行のIDでも断らない', 'delete', BOSS, {'id': 999})
both('削除のあとの登録: 無効の行も同じ組み合わせとして更新に倒れ有効に戻る', 'register', BOSS, full(loginId='only', pcName='', role=MNT))

rec('行が空でない（比べた中身がある）', len(rows(rc)) >= 6, len(rows(rc)))

bad = R.count(False)
print(f'\n合計 {len(R)} / FAIL {bad}')
sys.exit(1 if bad else 0)
