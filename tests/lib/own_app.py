"""own_app.py: 網の中でもう1台ぶんのアプリを立てる（§9.790・§9.791）。

本物の入口 `wavelog-serve` を、一時の置き場に作った根・マスタ・作業場所で起こす。共有のフォルダを2台で指せば、
「ほかの PC が書いた物が届くか」「取り合いで片方だけが通るか」を、口だけで（本物と同じ道で）確かめられる。
Python は起こさない（`--inner 1`）ので、使えるのは Rust が答える口だけ。
"""
import json
import os
import pathlib
import socket
import sqlite3
import subprocess
import time
import urllib.error
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parents[2]
SERVE = ROOT / 'desktop' / 'target' / 'debug' / 'wavelog-serve'


class App:
    """1台。`home` の下だけを使う（この端末の物に触れない）。`conf` はパス設定マスタの行（`pc_name` で端末の名前を分ける）。"""

    def __init__(self, home, conf=None):
        self.home = pathlib.Path(home)
        (self.home / 'static').mkdir(parents=True)
        (self.home / 'db').mkdir()
        self.conf(**(conf or {}))
        with socket.socket() as s:
            s.bind(('127.0.0.1', 0))
            self.port = s.getsockname()[1]
        self.start()

    def start(self):
        env = {k: v for k, v in os.environ.items() if not k.startswith('WAVELOG_')}
        env.update(LOCALAPPDATA=str(self.home / 'local'), HOME=str(self.home))
        self.p = subprocess.Popen([str(SERVE), '--port', str(self.port), '--inner', '1', '--static', str(self.home / 'static')],
                                  env=env, cwd=str(self.home), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        end = time.monotonic() + 20
        while self.call('/__rust/status')[0] != 200:
            if time.monotonic() > end or self.p.poll() is not None:
                raise RuntimeError('もう1台ぶんのアプリが立ち上がらない')
            time.sleep(0.05)  # 待ち: 入口が開くまで（上限は上の20秒）

    def restart(self):
        """開き直す（起動のときに1回だけ決まる物を、決め直させる）。"""
        self.close()
        self.start()

    def conf(self, **values):
        """パス設定マスタの値を入れる（`None`なら消す）。呼ぶたびに読み直す設定は、その場で効く。"""
        c = sqlite3.connect(str(self.home / 'db' / 'master.sqlite3'))
        try:
            c.execute('CREATE TABLE IF NOT EXISTS [パス設定マスタ] ([設定キー] TEXT, [設定値] TEXT)')
            for k, v in values.items():
                c.execute('DELETE FROM [パス設定マスタ] WHERE [設定キー]=?', (k,))
                if v is not None:
                    c.execute('INSERT INTO [パス設定マスタ] ([設定キー],[設定値]) VALUES (?,?)', (k, str(v)))
            c.commit()
        finally:
            c.close()

    def me(self):
        """この端末の名乗り（ログインID, PC名）。"""
        j = self.call('/api/access-mode')[1]
        return j['loginId'], j['pcName']

    def row(self, **values):
        """アクセス権限マスタの、この端末の行を直す（無ければ作る）。画面と同じマスタへ直に書く（区分の門を通さず、前提を置くため）。"""
        login, pc = self.me()
        c = sqlite3.connect(self.call('/api/access-permission-master')[1]['master_path'])
        try:
            hit = c.execute('SELECT [権限ID] FROM [アクセス権限マスタ] WHERE [ログインID]=? AND [PC名]=? AND [有効]<>0', (login, pc)).fetchone()
            rid = hit[0] if hit else c.execute('INSERT INTO [アクセス権限マスタ] ([ログインID],[PC名],[編集可否],[表示順],[有効]) VALUES (?,?,1,9999,-1)',
                                               (login, pc)).lastrowid
            for k, v in values.items():
                c.execute(f'UPDATE [アクセス権限マスタ] SET [{k}]=? WHERE [権限ID]=?', (v, rid))
            c.commit()
            return rid
        finally:
            c.close()

    def mode(self, name):
        """アクセスモードを決める（edit・schedule・view）。画面と同じ口で切り替え、権限が無ければこの端末の行に足してからもう一度。"""
        code, j = self.call('/api/access-mode', {'mode': name})
        if code == 403 and 'revoked' not in j:
            self.row(**{'schedule': {'スケジュール可否': 1}, 'edit': {'編集可否': 1}}[name])
            code, j = self.call('/api/access-mode', {'mode': name})
        if code != 200 or j.get('mode') != name:
            raise RuntimeError(f'モードを決められない: {code} {j}')

    def call(self, path, body=None):
        """(状態コード, JSON)。`body` があれば POST。届かなければ (0, {})。"""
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
