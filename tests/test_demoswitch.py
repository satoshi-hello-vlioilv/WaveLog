#!/usr/bin/env python3
"""test_demoswitch.py: デモモードの入切（`/api/demo`・§9.803）を、1台ぶんのアプリで通して見る。

`test_demomode.py` は中身（仮データ・写し）を作る道具を直に見る。ここは画面が押す口から、開き直した後までを見る:
 1. 入れない端末（一般ユーザー）は理由つきで断られ、印も置き場も作らない
 2. 実データの写しで入る: 手元の写し・マスタ・共有の予定がデモの置き場へ入り、**共有のファイルは1バイトも変わらない**
 3. 開き直すとデモで動き、写した予定が見え、書いても共有へ届かない。デモ中は取り込めない
 4. **どのモードからでも終われる**（前は編集モードだけ・§9.803）。開き直すと元の共有を読む

材料は自分で作る（`tests/lib/own_app.py`）。
"""
import hashlib
import pathlib
import sqlite3
import sys
import tempfile
import time
import urllib.parse

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / 'tests' / 'lib'))
from own_app import App  # noqa: E402

R = []
EQ = 'デモ切替試験設備'
EQ_Q = urllib.parse.quote(EQ)
tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl-demoswitch-'))
share = tmp / 'share'
share.mkdir()


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


def make(path, ddl, *rows):
    c = sqlite3.connect(str(path))
    c.execute(ddl)
    for r in rows:
        c.execute(*r)
    c.commit()
    c.close()


def digests():
    return {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in sorted(share.iterdir()) if p.is_file()}


def role(app, name):
    """この端末（PC-DEMO）の区分をマスタへ置く。"""
    c = sqlite3.connect(str(app.home / 'db' / 'master.sqlite3'))
    c.execute('CREATE TABLE IF NOT EXISTS [アクセス権限マスタ] ([権限ID] INTEGER PRIMARY KEY, [ログインID] TEXT, [PC名] TEXT, [編集可否] INTEGER, '
              '[スケジュール可否] INTEGER, [有効] INTEGER, [表示順] INTEGER, [権限区分] TEXT)')
    c.execute('DELETE FROM [アクセス権限マスタ]')
    c.execute("INSERT INTO [アクセス権限マスタ] ([ログインID],[PC名],[編集可否],[スケジュール可否],[有効],[表示順],[権限区分]) "
              "VALUES ('','PC-DEMO',-1,-1,-1,1,?)", (name,))
    c.commit()
    c.close()


def titles(app):
    code, j = app.call('/api/schedule/plan?equipment=' + EQ_Q)
    return [e.get('title') for e in j.get('entries', [])] if code == 200 else (code, j)


app = None
try:
    make(share / 'now.sqlite3', 'CREATE TABLE 仕掛([ロット番号] text)', ("INSERT INTO 仕掛 VALUES ('R001')",))
    make(share / 'def.sqlite3', 'CREATE TABLE 仕掛([ロット番号] text)')
    app = App(tmp / 'pc', {'sikalotnow_path': share / 'now.sqlite3', 'sikalotdef_path': share / 'def.sqlite3',
                           'schedule_share_path': share / 'schedule.sqlite3', 'pc_name': 'PC-DEMO', 'schedule_owner_enabled': 'off'})
    demo, flag = app.home / 'local' / 'WaveLog' / 'demo', app.home / 'local' / 'WaveLog' / 'runtime' / 'demo.json'

    # 1. 入れない端末
    role(app, '一般ユーザー')
    app.mode('edit')
    code, j = app.call('/api/demo')
    rec('1: 状態は通常・この端末は入れない', code == 200 and j['active'] is False and j['pending'] is False and j['canUse'] is False
        and j['role'] == '一般ユーザー' and j['kind'] is None, j)
    code, j = app.call('/api/demo', {'on': True})
    rec('1: 入ろうとすると理由つきで断る', code == 403 and '一般ユーザー' in j.get('error', ''), (code, j))
    rec('1: 断ったら印も置き場も作らない', not flag.exists() and not demo.exists())
    code, j = app.call('/api/demo', {'on': True, 'soruce': 'real'})
    rec('1: 知らない鍵は断る', code == 400, (code, j))

    # 2. 実データの写しで入る
    role(app, '開発者')
    app.mode('schedule')
    code, j = app.call('/api/schedule/plan/add', {'equipment': EQ, 'kind': 'コメント', 'title': '実運用の申し送り'})
    rec('材料: 共有の予定に1行', code == 200 and titles(app) == ['実運用の申し送り'], (code, j))
    before = digests()
    code, j = app.call('/api/demo', {'on': True, 'source': 'real'})
    rec('2: 開発者は入れる（スケジュールモードからでも）', code == 200 and j.get('restartNeeded') and j.get('seeded') and j.get('pending')
        and j.get('active') is False and j.get('kind') == 'real', (code, j))
    rec('2: 仕掛・品質・予定を全部写せた', (j.get('imported') or {}).get('skipped') == [] and j['imported']['schedule'] == 'ok', j.get('imported'))
    rec('2: 共有のファイルは1バイトも変わらない', digests() == before)

    # 3. 開き直すとデモ
    app.restart()
    code, j = app.call('/api/demo')
    rec('3: 開き直すとデモで動く', j.get('active') is True and j.get('pending') is False and j.get('canUse') is True, j)
    app.mode('schedule')
    rec('3: 写した予定が見える', titles(app) == ['実運用の申し送り'], titles(app))
    end, lots = time.monotonic() + 20, None
    while time.monotonic() < end and not lots:   # 待ち: 写す係がデモの元データを写し終えるまで（上限は左の20秒）
        code, t = app.call('/api/table?db=SIKALOTNOW&table=' + urllib.parse.quote('仕掛'))
        lots = t.get('rows') if code == 200 else None
        time.sleep(0.1)
    rec('3: 仕掛も写しで読める', bool(lots) and 'R001' in str(lots), (code, lots))
    code, _ = app.call('/api/schedule/plan/add', {'equipment': EQ, 'kind': 'コメント', 'title': 'デモの中で書いた'})
    rec('3: デモで書いた予定は共有へ届かない', code == 200 and len(titles(app)) == 2 and digests() == before, (code, titles(app)))
    code, j = app.call('/api/demo', {'on': True, 'source': 'real'})
    rec('3: デモ中は取り込めない（実データではないので）', code == 409 and 'デモを終わって' in j.get('error', ''), (code, j))

    app.mode('edit')
    local = app.home / 'config' / 'local.json'
    was = local.read_text(encoding='utf-8') if local.exists() else None
    code, j = app.call('/api/storage-layout/local-config', {'db_dir': str(demo / 'db')})
    now = local.read_text(encoding='utf-8') if local.exists() else None
    rec('3: デモ中はこの PC の置き場を変えられない（終わったあともデモの置き場を開き続ける事故を防ぐ・§9.805）',
        code == 400 and 'デモを終わって' in j.get('error', '') and now == was, (code, j))

    # 4. どのモードからでも終われる
    app.mode('view')
    code, j = app.call('/api/demo', {'on': False})
    rec('4: 閲覧モードからでも終われる', code == 200 and j.get('pending') and j.get('restartNeeded'), (code, j))
    app.restart()
    code, j = app.call('/api/demo')
    rec('4: 開き直すと通常へ戻り、共有の予定がそのまま見える', j.get('active') is False and titles(app) == ['実運用の申し送り'], (j, titles(app)))
    code, j = app.call('/api/build')
    rec('4: 版の答え: Python が名乗っていなければ「分からない」（開き直し不要と言わない）', code == 200 and j['restartNeeded'] is None
        and j['shell'] == '' and j['shellStale'] is None, j)
finally:
    if app:
        app.close()

print(f'\n== {sum(R)}/{len(R)} PASS ==')
sys.exit(0 if all(R) else 1)
