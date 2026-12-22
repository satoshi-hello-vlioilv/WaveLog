#!/usr/bin/env python3
"""test_recshare.py: 完了した測定データはどの PC のどのモードの一覧にも届く（§9.616・§9.790）。

============================================================
利用者の報告
------------------------------------------------------------
「測定完了済みのデータに関して、全PCで見られるようにしてください。自動的に同期されておらず、
 測定したそのPCでしか閲覧できないような状態になっている」。

物差し（評価関数）: 一時の置き場に**もう1台ぶんのアプリ**（本物の入口 wavelog-serve・自分のマスタと作業場所）を立て、
共有の置き場（設備ごとのフォルダ）へ**別の PC が書いた完了**を置く。各モードの一覧の口がそれを返すかを数える。返さない口の数が 0 が正。
 S1. 編集モードの一覧の見出し（中身は運ばない）と、開くときの1件（中身つき）
 S2. 閲覧・スケジュールモードの一覧（中身つき）と、実績のある設備
 S3. 一覧は「他の PC の分も入っているか」を答える（`shared`）——置き場が未設定なら、この端末の分だけなのに共有と名乗らない
 S4. 別の PC があとから書いた分も、次に開いたときに出る（共有は直接読まず手元の写しから・§9.618）
 S5. 「写し直す」がファイルごとの読み方を返す（§9.619）
============================================================
"""
import json
import os
import pathlib
import shutil
import socket
import sqlite3
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
SERVE = ROOT / 'desktop' / 'target' / 'debug' / 'wavelog-serve'
RID = 'LS4|L1|K1|C1'
R = []


def rec(n, ok, x=''):
    R.append((n, ok, x))
    print(('PASS' if ok else 'FAIL') + ': ' + n + (' -- ' + str(x) if x else ''))


def seed(path, rid, eq, status):
    path.parent.mkdir(parents=True, exist_ok=True)
    c = sqlite3.connect(str(path))
    c.execute('CREATE TABLE IF NOT EXISTS [Web測定バックアップ] '
              '([記録ID] TEXT,[設備] TEXT,[ロット番号] TEXT,[検査番号] TEXT,'
              '[鋳造番号] TEXT,[状態] TEXT,[更新日時] DATETIME,[圧縮形式] TEXT,[ペイロード] TEXT)')
    payload = json.dumps({'id': rid, 'status': status, 'basic': {'lotNo': 'L1'}, 'measurements': {}})
    c.execute('INSERT INTO [Web測定バックアップ] VALUES (?,?,?,?,?,?,?,?,?)',
              (rid, eq, 'L1', 'K1', 'C1', status, '2026-10-21 09:00:00', 'json-full-v32', payload))
    c.commit()
    c.close()


class App:
    """もう1台ぶんのアプリ。根・マスタ・作業場所は全部 `home` の下（この端末の物に触れない）。"""

    def __init__(self, home, share):
        (home / 'static').mkdir(parents=True)
        (home / 'db').mkdir()
        c = sqlite3.connect(str(home / 'db' / 'master.sqlite3'))
        c.execute('CREATE TABLE [パス設定マスタ] ([設定キー] TEXT, [設定値] TEXT)')
        if share:
            c.execute("INSERT INTO [パス設定マスタ] VALUES ('records_share_dir',?)", (str(share),))
        c.commit()
        c.close()
        with socket.socket() as s:
            s.bind(('127.0.0.1', 0))
            self.port = s.getsockname()[1]
        env = {k: v for k, v in os.environ.items() if not k.startswith('WAVELOG_')}
        env.update(LOCALAPPDATA=str(home / 'local'), HOME=str(home))
        self.p = subprocess.Popen([str(SERVE), '--port', str(self.port), '--inner', '1', '--static', str(home / 'static')],
                                  env=env, cwd=str(home), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        end = time.monotonic() + 20
        while self.call('/__rust/status')[0] != 200:
            if time.monotonic() > end or self.p.poll() is not None:
                raise RuntimeError('もう1台ぶんのアプリが立ち上がらない')
            time.sleep(0.05)  # 待ち: 入口が開くまで（上限は上の20秒）

    def call(self, path, body=None):
        req = urllib.request.Request(f'http://127.0.0.1:{self.port}{path}', headers={'Content-Type': 'application/json'},
                                     data=None if body is None else json.dumps(body).encode())
        try:
            with urllib.request.urlopen(req, timeout=60) as r:
                return r.status, json.loads(r.read())
        except urllib.error.HTTPError as e:
            return e.code, json.loads(e.read())
        except OSError:
            return 0, {}

    def close(self):
        self.p.kill()
        self.p.wait()


def ids(j):
    return sorted(x.get('id') for x in j.get('items') or [])


tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl-recshare-'))
apps = []
try:
    share = tmp / 'share'
    # 別の PC（設備 LS4）が共有へ書いた完了。この端末の手元にあるのは自分の1件だけ。
    seed(share / 'LS4' / 'records.sqlite3', RID, 'LS4', '完了')
    a = App(tmp / 'pc', share)
    apps.append(a)
    seed(tmp / 'pc' / 'db' / 'records.sqlite3', 'MINE', 'LS5', '編集中')

    code, s1 = a.call('/api/measurement/backup/summary')
    rec('S1. 編集モードの一覧の見出しに別の PC の完了が届く（中身は運ばない）',
        code == 200 and ids(s1) == sorted([RID, 'MINE']) and not any('payload' in x for x in s1['items']), (code, ids(s1)))
    code, one = a.call('/api/measurement/backup/get?' + urllib.parse.urlencode({'id': RID}))
    rec('S1. 開くときの1件は中身つき', code == 200 and '"status": "完了"' in json.dumps(
        json.loads((one.get('item') or {}).get('payload') or '{}'), ensure_ascii=False), (code, one))
    rec('S1. 記録IDが無い問い合わせは断る', a.call('/api/measurement/backup/get?id=%20') == (400, {'error': '記録IDがありません。'}))

    code, s2 = a.call('/api/measurement/backup/list-view')
    hit = [x for x in s2.get('items') or [] if x.get('id') == RID]
    rec('S2. 閲覧・スケジュールモードの一覧にも別の PC の完了が届く（中身つき）',
        bool(hit) and hit[0].get('status') == '完了' and bool(hit[0].get('payload')), {k: s2.get(k) for k in ('configured', 'count', 'error')})
    code, eq = a.call('/api/measurement/actuals/equipments')
    rec('S2. 実績のある設備に別の PC の設備も並ぶ', eq.get('items') == [{'name': 'LS4', 'count': 1}, {'name': 'LS5', 'count': 1}], eq)
    rec('S3. 置き場があれば一覧は「他の PC の分も入っている」と答える',
        s1.get('shared') is True and s2.get('shared') is True, {'summary': s1.get('shared'), 'listView': s2.get('shared')})

    seed(share / 'LS4' / 'records.sqlite3', 'LS4|L2|K1|C1', 'LS4', '完了')
    code, s4 = a.call('/api/measurement/backup/summary')
    rec('S4. 別の PC があとから書いた完了が、次に開いたときに出る', 'LS4|L2|K1|C1' in ids(s4), ids(s4))

    code, s5 = a.call('/api/measurement/records/recopy', {})
    files = s5.get('files') or []
    rec('S5. 「写し直す」がファイルごとの読み方を返す',
        code == 200 and [(f['equipment'], f['state'], f['why']) for f in files] == [('LS4', 'copied', None)], (code, s5))
    rec('S5. 共通設定が聞く口も同じ答え', a.call('/__core/records/copy-report')[1].get('files') == files)

    # 置き場が未設定 → この端末の分だけ。名乗りもそう言う。
    apps.append(App(tmp / 'alone', None))
    seed(tmp / 'alone' / 'db' / 'records.sqlite3', 'MINE', 'LS5', '編集中')
    s1b, s2b = (apps[1].call('/api/measurement/backup/' + k)[1] for k in ('summary', 'list-view'))
    rec('S3. 置き場が未設定なら一覧は「この端末の分だけ」と答える（共有と名乗らない）',
        ids(s1b) == ids(s2b) == ['MINE'] and s1b.get('shared') is False and s2b.get('shared') is False and s2b.get('configured') is False,
        {'summary': s1b.get('shared'), 'listView': s2b.get('shared'), 'configured': s2b.get('configured')})
    rec('S5. 置き場が未設定なら、読み方の一覧は空', apps[1].call('/api/measurement/records/recopy', {})[1].get('files') == [])
finally:
    for x in apps:
        x.close()
    shutil.rmtree(tmp, ignore_errors=True)

fails = [r for r in R if not r[1]]
print(f'=== SUMMARY === {len(R) - len(fails)}/{len(R)} PASS')
sys.exit(1 if fails else 0)
