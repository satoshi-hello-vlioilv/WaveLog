# -*- coding: utf-8 -*-
"""test_startup.py: 起動のときにマスタへ書くこと（Rust の`startup.rs`・§9.806）。

1台ぶんのアプリ（`tests/lib/own_app.py`）を実際に起こして、マスタのファイルに残った物で確かめる（単体の細かい決まりは
`startup.rs`の単体試験）。固定すること:
 1. まっさらな PC でも、**2回目の起動から**「仕掛」「品質」が決まっている（前の版は種に役割を書かず、2回目から決まらなかった）
 2. 旧い`config/local.json`の運用設定は一度だけ移す。画面で消した値を次の起動で戻さない
 3. 昔は共有の予定に在った設定系の行を一度だけ写す（次の起動で増えない）
 4. 実績の置き場と、その完了突合が1つずつ入る
 5. **共有のマスタ**に役割の無い前の版の種が在れば、共有の側へ届く形で直す（写しへ書くだけだと次の取り込みで消える）
 6. 共有の錠をほかの PC が持っていても起動は止まらず、共有は変えない
"""
import json
import pathlib
import shutil
import sqlite3
import sys
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT / 'tests' / 'lib')]
from own_app import App  # noqa: E402 パスを通してから読む

R = []
DS, PC = 'データソースマスタ', 'パス設定マスタ'


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + (f' -- {detail}' if detail else ''))


def rows(path, sql):
    """読むだけ。表がまだ無ければ空。"""
    c = sqlite3.connect(f'file:{path}?mode=ro', uri=True, timeout=10)
    try:
        return c.execute(sql).fetchall()
    except sqlite3.OperationalError:
        return []
    finally:
        c.close()


def until(fn, sec=20):
    """裏の糸の仕事が済むのを、結果そのもので待つ。"""
    end = time.monotonic() + sec
    while time.monotonic() < end:
        if fn():
            return True
        time.sleep(0.05)
    return False


def make(path, *sql):
    path.parent.mkdir(parents=True, exist_ok=True)
    c = sqlite3.connect(path)
    for s in sql:
        c.execute(s)
    c.commit()
    c.close()


def marks(path):
    return {k for k, in rows(path, f'SELECT [設定キー] FROM [{PC}]')}


def roles(path):
    return dict(rows(path, f'SELECT [キー],[役割] FROM [{DS}] ORDER BY [表示順]'))


def purposes(app):
    return {x['key']: x.get('purpose') for x in app.call('/api/data-source-master')[1].get('items') or []}


WANT = {'SIKALOTNOW': '仕掛', 'SIKALOTDEF': '品質', 'BOXACT': '実績'}
JOINS = '__box_actual_join_registered__'       # 裏の糸の最後の仕事の目印
tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl-startup-'))
apps = []
try:
    # ---- 1〜4. 自分でマスタを持つまっさらな PC ------------------------------
    make(tmp / 'share' / 'schedule.sqlite3', 'CREATE TABLE [作業予定] ([予定ID] INTEGER PRIMARY KEY)',
         'CREATE TABLE [稼働カレンダーマスタ] ([カレンダーID] INTEGER PRIMARY KEY,[設備名] TEXT,[区分] TEXT,[曜日] INTEGER,[稼働] INTEGER)',
         "INSERT INTO [稼働カレンダーマスタ] ([設備名],[区分],[曜日],[稼働]) VALUES ('昔の設備','曜日',1,-1)")
    home = tmp / 'pc'
    (home / 'config').mkdir(parents=True)
    (home / 'config' / 'local.json').write_text(json.dumps(
        {'schedule_share_path': str(tmp / 'share' / 'schedule.sqlite3'), 'rne_extract_interval_sec': 600, 'master_share_mode': 'off'}), encoding='utf-8')
    app = App(home)
    apps.append(app)
    m = home / 'db' / 'master.sqlite3'
    rec('1: まっさらな PC で種がそろう（役割つき）', roles(m) == WANT, roles(m))
    rec('4: 裏の仕事が最後まで進む', until(lambda: JOINS in marks(m)), sorted(marks(m)))
    old = dict(rows(m, f'SELECT [設定キー],[設定値] FROM [{PC}]'))
    rec('2: 旧い local.json の運用設定を移す（マスタの守り方のような この PC の設定は移さない）',
        old.get('rne_extract_interval_sec') == '600' and old.get('schedule_share_path', '').endswith('schedule.sqlite3') and 'master_share_mode' not in old, old)

    def calendar():
        return rows(m, "SELECT [設備名],[曜日] FROM [稼働カレンダーマスタ]")

    def joins():
        return rows(m, 'SELECT [結合名] FROM [クエリ結合マスタ]')
    rec('3: 共有の予定に在った設定系の行を写す', calendar() == [('昔の設備', 1)], calendar())
    rec('4: 実績の完了突合が1つ入る', joins() == [('BOX実績突合',)], joins())
    app.mode('edit')
    app.call('/api/path-config-master', {'rne_extract_interval_sec': '', 'user_id': 't'})
    app.restart()
    rec('1: 2回目の起動でも、仕掛と品質が決まっている', {k: v for k, v in purposes(app).items() if k in WANT} == WANT, purposes(app))
    db = {x['key']: x.get('purpose') for x in (app.call('/api/catalog')[1].get('databases') or [])}
    rec('1: 一覧の行き先（カタログ）にも役割が出る', db.get('SIKALOTNOW') == '仕掛' and db.get('SIKALOTDEF') == '品質', db)
    rec('2: 画面で消した値は、次の起動で戻らない', 'rne_extract_interval_sec' not in marks(m))
    rec('3・4: 2回目の起動で増えない', calendar() == [('昔の設備', 1)] and len(joins()) == 1, (calendar(), joins()))

    # ---- 5・6. マスタを共有に置いた PC ---------------------------------------
    def shared_master(name):
        """前の版が作った共有のマスタ（種に役割が無い）。"""
        p = tmp / name / 'master.sqlite3'
        p.parent.mkdir()
        shutil.copy(m, p)
        c = sqlite3.connect(p)
        c.execute(f"UPDATE [{DS}] SET [役割]=NULL WHERE [更新者ID]='seed'")
        c.commit()
        c.close()
        return p

    def pc_on(share, name):
        h = tmp / name
        (h / 'config').mkdir(parents=True)
        (h / 'config' / 'local.json').write_text(json.dumps({'master_db_path': str(share), 'master_share_mode': 'on'}), encoding='utf-8')
        a = App(h)
        apps.append(a)
        return a

    one = shared_master('share1')
    rec('前提: 共有のマスタの種に役割が無い', roles(one) == {**WANT, 'SIKALOTNOW': None, 'SIKALOTDEF': None}, roles(one))
    pc_on(one, 'pc-a')
    rec('5: 共有のマスタの側に役割が入る', until(lambda: roles(one) == WANT), roles(one))
    rec('5: 錠は返してある', until(lambda: not (one.parent / 'master.lock.json').exists()))

    two = shared_master('share2')
    now = time.time()
    stamp = '%Y-%m-%dT%H:%M:%S'
    (two.parent / 'master.lock.json').write_text(json.dumps(
        {'token': 'x', 'holder_login': 'other', 'holder_pc': 'PC-OTHER', 'acquired_at': time.strftime(stamp, time.localtime(now)),
         'expires_at': time.strftime(stamp, time.localtime(now + 600))}), encoding='utf-8')
    was = two.read_bytes()
    b = pc_on(two, 'pc-b')
    log = b.home / 'local'
    said = until(lambda: any('共有マスタの用意を見送りました' in p.read_text(encoding='utf-8', errors='replace') for p in log.rglob('app.log')))
    rec('6: ほかの PC が錠を持っていれば見送り、理由を記録に残す', said)
    rec('6: 起動は止まらず、共有は1バイトも変えない', b.call('/__core/ping')[0] == 200 and two.read_bytes() == was)
except Exception as e:
    rec('例外で止まらない', False, repr(e))
finally:
    for a in apps:
        a.close()
    shutil.rmtree(tmp, ignore_errors=True)

print(f'\n== {sum(R)}/{len(R)} PASS ==')
sys.exit(0 if all(R) else 1)
