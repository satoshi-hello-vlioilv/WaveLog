#!/usr/bin/env python3
"""test_scwatch.py: 共有スケジュールの見張り（§9.188・§9.791）

読むたびに共有ファイル全体を写すと、共有越しでは1回が数百msかかり、そのあいだ共有を掴むので他の端末の書込と
ぶつかる。改訂番号だけを見て、変わったときだけ写す。見張りは Rust の1か所（`schedule_watcher`・`plan_prep`）。

**もう1台ぶんのアプリ**（本物の入口・自分のマスタと作業場所）を立て、共有のファイルを「ほかの PC」として直に書き換えて、
画面が読む口だけで見る。崩れると**古い予定を見せ続ける**か**共有を掴み続ける**ことになる次の点を固定する。
 1. 間隔の内側なら共有へ触らない（写しをそのまま使う）
 2. **共有ファイルの見かけが変わったら、間隔の内側でも写し直す**（改訂番号を上げない差し替えも）
 3. 写した直後は休む。ただし書込役が「ここまで書いた」と答えた番号へ届くまでは休まない（§9.613）
 4. 見張らない設定では読むたびに写す
 5. 共有が読めないときは**写しを使い続け**、理由を言う。読めるようになったら理由は消える
 6. 誰も開いていなくても、裏の周回が変化に気づく
"""
import pathlib
import shutil
import sqlite3
import sys
import tempfile
import time
import urllib.parse

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent / 'lib'))
from own_app import App  # noqa: E402 パスを通してから読む

EQ = '見張り試験設備'
R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS: ' if ok else 'FAIL: ') + name + ((' -- ' + str(detail)) if detail else ''))


tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl-scwatch-'))
shared = tmp / 'share' / 'schedule.sqlite3'
apps = []


def other(title, bump=True):
    """ほかの PC が予定を1行足す（`bump=False`は改訂番号を上げない差し替え）。"""
    time.sleep(0.02)  # 待ち: ファイルの更新時刻が前と違う値になるまで
    c = sqlite3.connect(str(shared))
    c.execute('CREATE TABLE IF NOT EXISTS [スケジュールメタ] ([改訂番号] INTEGER, [最終更新者ID] TEXT, [最終更新日時] DATETIME)')
    c.execute('CREATE TABLE IF NOT EXISTS [作業予定] ([予定ID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [表示順] INTEGER, '
              '[種別] TEXT, [予定名称] TEXT, [状態] TEXT, [有効] INTEGER, [ロット番号] TEXT, [検査番号] TEXT, [鋳造番号] TEXT, '
              '[明細JSON] TEXT, [固定開始日時] TEXT, [見積分] REAL, [実績測定ID] TEXT, [備考] TEXT, [登録者ID] TEXT, [更新者ID] TEXT, '
              '[登録日時] DATETIME, [更新日時] DATETIME)')
    if not c.execute('SELECT count(*) FROM [スケジュールメタ]').fetchone()[0]:
        c.execute("INSERT INTO [スケジュールメタ] VALUES (0,'','')")
    n = c.execute('SELECT count(*) FROM [作業予定]').fetchone()[0]
    c.execute("INSERT INTO [作業予定] ([設備名],[表示順],[種別],[予定名称],[状態],[有効]) VALUES (?,?,'コメント',?,'予定',1)", (EQ, n + 1, title))
    if bump:
        c.execute('UPDATE [スケジュールメタ] SET [改訂番号]=[改訂番号]+1')
    c.commit()
    rev = c.execute('SELECT [改訂番号] FROM [スケジュールメタ]').fetchone()[0]
    c.close()
    return rev


try:
    shared.parent.mkdir()
    other('A')
    a = App(tmp / 'pc', {'schedule_share_path': shared, 'schedule_watch_interval_sec': '60', 'schedule_watch_pause_sec': '0'})
    apps.append(a)

    def titles():
        code, j = a.call('/api/schedule/plan?equipment=' + urllib.parse.quote(EQ))
        return [e.get('title') for e in j.get('entries') or []] if code == 200 else (code, j)

    def status():
        return a.call('/api/schedule/sync-status')[1]

    def now():
        return a.call('/api/schedule/sync-now', {})[1]

    # ---- 1) 間隔の内側では写さない ----
    first = titles()
    st = status()
    rec('最初の読みは共有から写す', first == ['A'] and st['fetches'] == 1 and st['revision'] == 1, (first, st))
    for _ in range(5):
        titles()
    rec('間隔の内側では写さない', status()['fetches'] == 1, status()['fetches'])
    end = time.monotonic() + 10
    while status()['checks'] < 1 and time.monotonic() < end:
        time.sleep(0.05)  # 待ち: 起動の後の1周目が済むまで（次は60秒後なので、この後に増えたら起こされた分）
    time.sleep(0.3)  # 待ち: 「写した時刻」と「確かめた時刻」が別の値になるまで
    r = now()
    rec('変わっていなければ「いま取り込む」も写さず、確かめた時刻だけ新しくなる', r['result'] == 'same' and r['fetches'] == 1
        and r['verifiedAgeSec'] < r['snapshotAgeSec'], r)
    end = time.monotonic() + 10
    while status()['checks'] < r['checks'] + 1 and time.monotonic() < end:
        time.sleep(0.05)  # 待ち: 起こした周回が1回確かめるまで
    rec('「いま取り込む」は裏の周回も起こす', status()['checks'] >= r['checks'] + 1, (r['checks'], status()['checks']))
    rec('確かめた時刻・設定・見張りの有無を答える', st['enabled'] and st['running'] and st['configured'] and st['intervalSec'] == 60
        and st['pauseSec'] == 0 and st['verifiedAgeSec'] is not None and st['lastChangeAgeSec'] is None, st)

    # ---- 2) 見かけが変わったら写し直す ----
    other('B')
    rec('ほかの PC の変更は、間隔の内側の読みでも出る', titles() == ['A', 'B'] and status()['revision'] == 2, status())
    other('C', bump=False)
    r = now()
    rec('改訂番号が同じでも、中身が差し替わったら取り込む', r['result'] == 'fetched' and r['lastChangeAgeSec'] is not None and titles() == ['A', 'B', 'C'], r)

    # ---- 3) 写した直後は休む・書込役の答えた番号までは休まない ----
    a.conf(schedule_watch_pause_sec='30')
    other('D')
    r = now()
    rec('取り込んだら休みに入る（設定は開き直さずに効く）', r['result'] == 'fetched' and 25 < (r['pausedForSec'] or 0) <= 30, r)
    rec('休みのあいだは確かめに行かない', now()['result'] == 'paused')
    rev = other('E')
    r = a.call('/__core/schedule/caught', {'rev': rev})[1]
    rec('書込役が書いた番号へ届くまでは、休みを当てにしない', r['result'] == 'fetched' and r['revision'] == rev and titles()[-1] == 'E', r)
    a.conf(schedule_watch_pause_sec='0')

    # ---- 4) 見張らない設定 ----
    a.conf(schedule_watch_enabled='off')
    n = status()['fetches']
    titles()
    titles()
    rec('見張らない設定では読むたびに写す', status()['fetches'] == n + 2, (n, status()['fetches']))
    r = now()
    rec('見張らない設定は「見張っていない」と答える', r['result'] == 'off' and r['enabled'] is False, r)
    a.conf(schedule_watch_enabled=None)

    # ---- 5) 共有が読めない ----
    good = shared.read_bytes()
    shared.write_bytes(b'not a database: this file is being synced ...................................')
    r = now()
    rec('共有が読めないときの「いま取り込む」は「分からない」と理由を答える', r['result'] == 'unknown' and r['lastError'] != '', r)
    shared.write_bytes(b'')
    rec('共有が0バイト（同期の途中）でも、予定が消えて見えない', now()['result'] == 'unknown' and titles() == ['A', 'B', 'C', 'D', 'E'], titles())
    # 途中まで届いたファイル（版の番号は読めるが、中の表が壊れている）
    shared.write_bytes(good[:-4096] + b'\xff' * 4096)
    r = now()
    rec('中身が壊れて届いた共有は、写したことにしない', r['result'] == 'unknown' and '壊れて' in r['lastError'], r)
    seen = titles()
    st = status()
    rec('共有が読めなくても前の写しで出す', seen == ['A', 'B', 'C', 'D', 'E'], seen)
    rec('読めない理由を答える', st['lastError'] != '', st['lastError'])
    shared.write_bytes(good)
    other('F')
    rec('読めるようになったら新しい中身が出て、理由は消える', titles()[-1] == 'F' and status()['lastError'] == '', status())

    # ---- 6) 裏の周回 ----
    a.conf(schedule_watch_interval_sec='1')
    rec('短すぎる間隔は5秒へ丸める', status()['intervalSec'] == 5, status()['intervalSec'])
    b = App(tmp / 'pc2', {'schedule_share_path': shared, 'schedule_watch_interval_sec': '5', 'schedule_watch_pause_sec': '0'})
    apps.append(b)
    end = time.monotonic() + 30
    while b.call('/api/schedule/sync-status')[1].get('fetches', 0) < 1 and time.monotonic() < end:
        time.sleep(0.1)  # 待ち: 周回が最初に写すまで
    rev = other('G')
    while b.call('/api/schedule/sync-status')[1].get('revision') != rev and time.monotonic() < end:
        time.sleep(0.1)  # 待ち: 次の周回（5秒ごと）が変化に気づくまで
    st = b.call('/api/schedule/sync-status')[1]
    rec('誰も開いていなくても、裏の周回が変化を取り込む', st['revision'] == rev and st['running'], st)

    # ---- 置き場が未設定・書込の錠 ----
    c = App(tmp / 'alone')
    apps.append(c)
    st = c.call('/api/schedule/sync-status')[1]
    rec('置き場が未設定なら、見張っていないと答える', st['configured'] is False and st['running'] is False, st)
    rec('置き場が未設定の「いま取り込む」は何もしない', c.call('/api/schedule/sync-now', {})[1]['result'] == 'off')
    rec('置き場が未設定の錠は「未設定」', c.call('/api/schedule/lock-status') == (200, {'ok': True, 'configured': False}))
    rec('錠が無ければ空き', a.call('/api/schedule/lock-status') == (200, {'ok': True, 'configured': True, 'locked': False}))
    lock = shared.with_name('schedule.lock.json')
    lock.write_text('{"token":"t","holder_login":"u","holder_pc":"OTHER","expires_at":"2099-01-01T00:00:00"}', encoding='utf-8')
    j = a.call('/api/schedule/lock-status')[1]
    rec('ほかの PC が書いている最中なら、誰かを答える', (j['locked'], j['holderLogin'], j['holderPc']) == (True, 'u', 'OTHER'), j)
    lock.write_text('{"holder_pc":"OTHER","expires_at":"2020-01-01T00:00:00"}', encoding='utf-8')
    rec('期限の切れた錠は空き', a.call('/api/schedule/lock-status')[1]['locked'] is False)
finally:
    for x in apps:
        x.close()
    shutil.rmtree(tmp, ignore_errors=True)

print(f'\n=== SUMMARY ===\n{sum(R)}/{len(R)} passed')
sys.exit(0 if all(R) else 1)
