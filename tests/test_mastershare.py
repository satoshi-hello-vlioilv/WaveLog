#!/usr/bin/env python3
"""test_mastershare.py: マスタを共有に置くための書込サイクル（§9.263→§9.807）。

============================================================
何を見るか
------------------------------------------------------------
書込サイクルの1手ずつ（錠・取り込み・送り直し・押し出し・控え）は凍結した場面の表（`tests/fixtures/parity/master_cycle.json`）が
見張る。ここで固定するのは、**本物のアプリを起こして、画面が使う口からマスタを書いたとき**の約束:
 1. 共有に置いていなければ何も変わらない（写しも錠も作らない）
 2. 共有に置くと、開くのは手元の写し（起動のときに取り込む）
 3. 書くと共有へ押し出し、改訂番号を1つ上げ、錠を返す。当てる前に取り直す（ほかの PC の変更を消さない）
 4. ほかの人の錠があれば待たせず理由を返す（誰が・あと何秒）・自分の錠は引き継ぐ（§9.384）
 5. 断った書込・何も書かない書込は共有のファイルに触らない
 6. 共有が消えても読みは続く
 7. マスタを書くのは Rust だけ（Python は読み取り専用で開く）
 8. 書き出せなかった変更を次の取り直しで消さない（§9.576）。画面へは応答の頭（`X-WL-Master-Notice`）で言う
 9. 共有へ届かないまま起動しても、書き出せていない変更を消さない
============================================================
"""
import getpass
import json
import os
import pathlib
import re
import shutil
import sqlite3
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT / 'tests' / 'lib')]
from own_app import App  # noqa: E402 パスを通してから読む

R = []
KEY, WRITE = 'rne_extract_interval_sec', '/api/path-config-master'


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + (f' -- {detail}' if detail else ''))


def sql(path, text, args=(), write=False):
    c = sqlite3.connect(path, timeout=10)
    try:
        got = c.execute(text, args).fetchall()
        if write:
            c.commit()
        return got
    finally:
        c.close()


def value(path, key=KEY):
    r = sql(path, 'SELECT [設定値] FROM [パス設定マスタ] WHERE [設定キー]=?', [key])
    return r[0][0] if r else None


def rev(path):
    try:
        r = sql(path, "SELECT [値] FROM [共有メタ] WHERE [キー]='master_revision'")
    except sqlite3.OperationalError:
        return 0
    return int(r[0][0]) if r else 0


def other_pc_writes(path, key, val):
    """別の端末が共有へ書いた、の代わり（中身と改訂番号を進める）。"""
    n = rev(path)
    sql(path, 'DELETE FROM [パス設定マスタ] WHERE [設定キー]=?', [key], write=True)
    sql(path, 'INSERT INTO [パス設定マスタ] ([設定キー],[設定値]) VALUES (?,?)', [key, val], write=True)
    sql(path, 'CREATE TABLE IF NOT EXISTS [共有メタ] ([キー] TEXT PRIMARY KEY,[値] TEXT)', write=True)
    sql(path, "INSERT OR REPLACE INTO [共有メタ] VALUES ('master_revision',?)", [str(n + 1)], write=True)


def write(app, val, key=KEY):
    """画面が使う口で1つ書く。→ (状態コード, 答え, 画面へ知らせる字)"""
    req = urllib.request.Request(f'http://127.0.0.1:{app.port}{WRITE}', headers={'Content-Type': 'application/json'},
                                 data=json.dumps({key: val, 'user_id': 'tester'}).encode())
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            code, head, raw = r.status, r.headers, r.read()
    except urllib.error.HTTPError as e:
        code, head, raw = e.code, e.headers, e.read()
    return code, json.loads(raw), urllib.parse.unquote(head.get('X-WL-Master-Notice') or '')


def write_unpushed(app, share, mirror, val):
    """当てたあと・押し出す前に共有が書けなくなる、を作る。写しの書込を待たせておき、錠を取って取り直しも済んだところで共有を
    壊してから、書かせる（始める前から壊れていれば、取り直せないので書込そのものを断る＝別の約束）。"""
    lock, keep, got = share.parent / 'master.lock.json', share.with_name('broken.keep'), []
    hold = sqlite3.connect(mirror, timeout=10, isolation_level=None)
    hold.execute('BEGIN IMMEDIATE')
    t = threading.Thread(target=lambda: got.append(write(app, val)))
    try:
        t.start()
        until(lock.exists)
        time.sleep(1.5)  # 待ち: 錠の確かめ（0.3秒）と取り直しが済み、写しへ書くところで止まるまで（外からは見えない）
        shutil.move(str(share), str(keep))
        share.mkdir()                          # 置き換えられない形
    finally:
        hold.execute('ROLLBACK')
        hold.close()
        t.join(60)
        share.rmdir()
        shutil.move(str(keep), str(share))
    return got[0]


def until(fn, sec=20):
    end = time.monotonic() + sec
    while time.monotonic() < end:
        if fn():
            return True
        time.sleep(0.05)  # 待ち: 裏の仕事の結果そのもの（上限つき）
    return False


def pc_on(home, share):
    """マスタを `share` に置いた1台（共有とみなすかは綴りでなく設定で決める）。"""
    (home / 'config').mkdir(parents=True)
    (home / 'config' / 'local.json').write_text(json.dumps({'master_db_path': str(share), 'master_share_mode': 'on'}), encoding='utf-8')
    app = App(home)
    apps.append(app)
    app.mode('edit')
    return app


tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl-mshare-'))
apps = []
try:
    # ---- 1. 共有に置いていない PC --------------------------------------------
    plain = App(tmp / 'plain', {'pc_name': 'PC1'})
    apps.append(plain)
    plain.mode('edit')
    m = plain.home / 'db' / 'master.sqlite3'
    until(lambda: value(m, '__box_actual_join_registered__'))      # 起動の裏の仕事が書き終わるまで
    got = write(plain, '601')
    rec('1: 共有でなければ、手元のマスタへそのまま書く', got[0] == 200 and value(m) == '601' and got[2] == '', got)
    rec('1: 写しも錠も作らない・改訂番号も付けない', not list(plain.home.rglob('master.local.sqlite3'))
        and not (m.parent / 'master.lock.json').exists() and rev(m) == 0)

    # ---- 2. 共有に置くと、開くのは手元の写し ------------------------------------
    share = tmp / 'share' / 'master.sqlite3'
    share.parent.mkdir()
    plain.close()
    shutil.copy(m, share)                      # 種も引き継ぎも済んだマスタ（起動のときに書く物が無い）
    lock = share.parent / 'master.lock.json'
    a = pc_on(tmp / 'pc-a', share)
    until(lambda: list(a.home.rglob('master.local.sqlite3')))      # 最初の取り込みは裏の糸
    found = list(a.home.rglob('master.local.sqlite3'))
    mirror = found[0] if found else tmp / '無い'
    rec('2: 起動のときに手元の写しができ、中身は共有と同じ', len(found) == 1 and value(mirror) == '601', found)
    rec('2: 済んだマスタなら、起動だけでは共有を変えない', rev(share) == 0 and not lock.exists())

    # ---- 3. 書込サイクル -----------------------------------------------------
    got = write(a, '602')
    rec('3: 書くと共有へ押し出す', got[0] == 200 and value(share) == '602', got)
    rec('3: 改訂番号が1つ上がる（共有も写しも）', (rev(share), rev(mirror)) == (1, 1), (rev(share), rev(mirror)))
    rec('3: 終わったら錠を返す', not lock.exists())
    b = pc_on(tmp / 'pc-b', share)
    got = write(b, 'B', 'rne_assets_dir')
    rec('3: もう1台が書いた物も共有に入る', got[0] == 200 and value(share, 'rne_assets_dir') == 'B', got)
    rec('3: 前提: 1台目の写しはまだ古い', value(mirror, 'rne_assets_dir') != 'B')
    got = write(a, '603')
    rec('3: 当てる前に取り直すので、ほかの PC の変更を消さない', got[0] == 200
        and (value(share), value(share, 'rne_assets_dir')) == ('603', 'B'), (value(share), value(share, 'rne_assets_dir')))

    # ---- 4. 錠 --------------------------------------------------------------
    login = sql(share, "SELECT [更新者ID] FROM [パス設定マスタ] WHERE [設定キー]='rne_assets_dir'")[0][0]
    rec('4: 前提: 本文の更新者を残す', login == 'tester', login)
    me = (getpass.getuser(), 'PC1')            # 端末の名前は写したマスタの`pc_name`

    def put_lock(name, pc, secs=20):
        t = '%Y-%m-%dT%H:%M:%S'
        lock.write_text(json.dumps({'token': 'x', 'holder_login': name, 'holder_pc': pc, 'acquired_at': time.strftime(t),
                                    'expires_at': time.strftime(t, time.localtime(time.time() + secs))}), encoding='utf-8')

    put_lock('other', 'PC2')
    was, t0 = share.read_bytes(), time.monotonic()
    got = write(a, '604')
    said = got[1].get('error', '')
    rec('4: ほかの人が更新中なら 409 で断る（誰が・あと何秒）', got[0] == 409 and 'other' in said and 'PC2' in said and re.search(r'約\d+秒', said), got)
    rec('4: 待たせない・共有も写しも変えない', time.monotonic() - t0 < 5 and share.read_bytes() == was and value(mirror) == '603')
    rec('4: 人の錠を消さない', lock.exists())
    put_lock('other', 'PC2', secs=-5)
    rec('4: 期限の切れた錠は引き取って書ける', write(a, '605')[0] == 200 and value(share) == '605' and not lock.exists())
    put_lock(*me)
    rec('4: 自分の錠が残っていても、自分は書ける（§9.384）', write(a, '606')[0] == 200 and value(share) == '606', me)
    put_lock(me[0], 'PC-OTHER')
    rec('4: 名前が同じでも端末が違えば断る', write(a, '607')[0] == 409)
    lock.unlink()

    # ---- 5. 書かなければ共有に触らない ------------------------------------------
    before, n = share.stat().st_mtime_ns, rev(share)
    got = write(a, 'へん', 'rne_extract_enabled')
    rec('5: 断った書込は共有のファイルに触らず、錠も残さない',
        got[0] == 400 and share.stat().st_mtime_ns == before and rev(share) == n and not lock.exists(), got)

    # ---- 6. 共有が消えても読みは続く ----------------------------------------------
    shutil.move(str(share), str(share) + '.gone')
    code, got = a.call(WRITE)
    rec('6: 共有が消えても読みは写しで続く', code == 200 and value(mirror) in json.dumps(got, ensure_ascii=False), code)
    shutil.move(str(share) + '.gone', str(share))

    # ---- 7. マスタを書くのは Rust だけ ---------------------------------------------
    opens = [(f.relative_to(ROOT).as_posix(), hit) for d in ('backend', 'program') for f in (ROOT / d).rglob('*.py')
             for hit in re.findall(r"\bconnect\((?:DBS\['MASTER'\]\['path'\]|_MASTER_PATH|master|master_path)\b[^)]*\)", f.read_text(encoding='utf-8'))]
    rec('7: Python はマスタを読み取り専用でだけ開く', opens and all(',True)' in h.replace(' ', '') for _f, h in opens), opens)

    # ---- 8. 書き出せなかった変更 ----------------------------------------------------
    got = write_unpushed(a, share, mirror, '801')
    rec('8: 書き出せなくても保存は通り、画面へ言う', got[0] == 200 and '書き出せません' in got[2], got)
    rec('8: 変更は写しに残り、錠は返す', value(mirror) == '801' and not lock.exists())
    got = write(a, 'C', 'rne_assets_dir')
    rec('8: 次の書込の頭で送り直し、両方が共有へ出る', (value(share), value(share, 'rne_assets_dir')) == ('801', 'C'), got)
    rec('8: 送り直したことを言う', '送り直しました' in got[2], got[2])
    write_unpushed(a, share, mirror, '802')
    other_pc_writes(share, KEY, '899')
    got = write(a, 'D', 'rne_assets_dir')
    aside = sorted(mirror.parent.glob('master.unpushed.*.sqlite3'))
    rec('8: 共有が先に進んでいたら、共有を取り込む（人の変更を踏み潰さない）', (value(share), value(mirror)) == ('899', '899'), got)
    rec('8: 自分の変更は控えのファイルに残し、場所まで言う', len(aside) == 1 and value(aside[0]) == '802' and str(aside[0]) in got[2], got[2])

    # ---- 9. 届かないまま起動 ----------------------------------------------------------
    keep = share.with_name('keep.sqlite3')
    write_unpushed(a, share, mirror, '901')
    shutil.move(str(share), str(keep))
    os.symlink(share.name, str(share))         # 共有の応答不良のかわり（確かめようとすると「分からない」）
    a.restart()
    a.mode('edit')
    until(lambda: '取り込めませんでした' in ''.join(p.read_text(encoding='utf-8', errors='replace') for p in (a.home / 'local').rglob('app.log')))
    rec('9: 届かないまま起動しても、写しの変更は消えない', value(mirror) == '901', value(mirror))
    got = write(a, '902')
    rec('9: 届かない間の書込は理由つきで断る（写しを上書きしない）', got[0] == 503 and '残っています' in got[1].get('error', '')
        and value(mirror) == '901', got)
    os.unlink(share)
    shutil.move(str(keep), str(share))
    a.restart()
    rec('9: 届くようになった起動で送り直す', until(lambda: value(share) == '901') and until(lambda: not lock.exists()), value(share))
except Exception as e:
    rec('例外で止まらない', False, repr(e))
finally:
    for x in apps:
        x.close()
    shutil.rmtree(tmp, ignore_errors=True)

print(f'\n=== SUMMARY ===\n{sum(R)}/{len(R)} passed')
sys.exit(0 if all(R) else 1)
