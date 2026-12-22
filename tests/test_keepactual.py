"""test_keepactual.py: 当たった実績を予定の [実績JSON] へ残す（書き手は Rust の `schedule_keep`・§9.730）

物差し（**移す前も同じ物差し**・Python の `plan_set_actual_json` の約束と同じ答えか）:
 K1. 書込役が当たった行を残すと、共有の予定の [実績JSON] に残す形（値・完了/開始の時刻・定義・条件）が入る
 K2. 残した行は応答の中でも「保存済み」に直る（同じ画面が「未保存」と言い続けない）
 K3. 既に入っている行は**上書きしない**（実績は次の抽出で消える。読み直して空へ戻さない）
 K4. 残した分だけ共有の改訂番号が進む（書込サイクルを通っている）／残すものが無ければ進まない
 K5. 存在しない予定IDを混ぜても、ほかの行は残る（その行は数えない）

材料は一時フォルダの共有ファイルと手元の写し。入口（Rust の口）は網の土台が立てる（サーバー側の層）。
"""
import json
import os as _os
import pathlib
import shutil
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
_os.environ.setdefault('WAVELOG_CORE_URL', 'http://127.0.0.1:5029')
from backend import actual_keep, schedule_sync as ss  # noqa: E402 パスを通してから読む
from backend.repositories import schedule_repo as sr  # noqa: E402 パスを通してから読む
from backend.sqlite_io import connect  # noqa: E402 パスを通してから読む

R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


EQ = '実績保持試験設備'
tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl_keepactual_'))
shared = tmp / 'share' / 'schedule.sqlite3'
cache = tmp / 'cache' / 'schedule.sqlite3'
ss.SCHEDULE_SHARE_PATH = shared
ss.SCHEDULE_CACHE_PATH = cache
ss._lock_verify_delay_sec = lambda: 0.0
real_writable = actual_keep.writable
actual_keep.writable = lambda: ''


def stored():
    c = connect(shared, True)
    try:
        return {r[0]: c.execute('SELECT [実績JSON] FROM [作業予定] WHERE [予定ID]=?', [r[0]]).fetchone()[0] for r in sr.plan_rows(c, EQ)}
    finally:
        c.close()


def revision():
    """手元の写しの改訂番号。"""
    c = connect(cache, True)
    try:
        return c.execute('SELECT [改訂番号] FROM [スケジュールメタ]').fetchone()[0]
    finally:
        c.close()


def entry(pid, tag):
    return {'id': pid, 'actualSource': {'tag': tag}, 'finishedAt': '2026-01-02T03:04', 'startedAt': '2026-01-02T01:00',
            'finishedBy': '定義A', 'finishWhen': '全部当たる'}


try:
    ids = []
    ss.with_write('t', 'PC-A', 'test', lambda c: ids.extend(sr.plan_add(c, EQ, 'コメント', 'test', position='end', title=n) for n in 'ABC'))
    a, b, c_ = ids[:3]
    rev0 = revision()

    r = {'entries': [entry(a, 'x'), entry(b, 'y')]}
    note = actual_keep.persist(r, 'auto:test', 'PC-T')
    got = stored()
    pay = json.loads(got[a] or '{}')
    rec('K1 残す形（値・時刻・定義・条件）が共有に入る', note == '' and pay.get('values') == {'tag': 'x'} and pay.get('finishedAt') == '2026-01-02T03:04'
        and pay.get('startedAt') == '2026-01-02T01:00' and pay.get('joinName') == '定義A' and pay.get('finishWhen') == '全部当たる', (note, got))
    rec('K1 渡さなかった行は空のまま', not got[c_], got)
    rec('K2 応答の中も保存済みに直る', all(e.get('actualSourceSaved') for e in r['entries']))
    rev1 = revision()
    rec('K4 残した分だけ改訂番号が進む', rev1 == rev0 + 1, (rev0, rev1))

    r2 = {'entries': [entry(a, 'CHANGED'), entry(c_, 'z')]}
    actual_keep.persist(r2, 'auto:test', 'PC-T')
    got2 = stored()
    rec('K3 入っている行は上書きしない', json.loads(got2[a])['values'] == {'tag': 'x'}, got2[a])
    rec('K3 空の行には入る', json.loads(got2[c_])['values'] == {'tag': 'z'}, got2[c_])

    rev2 = revision()
    actual_keep.persist({'entries': [entry(a, 'again')]}, 'auto:test', 'PC-T')
    rec('K4 残すものが無くても書込サイクルは通る（番号は進んでよい）が、値は変わらない', json.loads(stored()[a])['values'] == {'tag': 'x'}, (rev2, revision()))

    r3 = {'entries': [entry(99999, 'ghost')]}
    n = actual_keep.persist(r3, 'auto:test', 'PC-T')
    rec('K5 無い予定IDは数えず・失敗にもしない', n == '', n)
    # K6 画面から起こす（§9.734）: 初回は起こし、直近なら起こさず、間隔を過ぎればまた起こす
    actual_keep._last_wake[0] = float('-inf')
    actual_keep._wake.clear()
    w1 = actual_keep.wake_soon(1000.0)
    set1 = actual_keep._wake.is_set()
    actual_keep._wake.clear()
    w2 = actual_keep.wake_soon(1000.0 + actual_keep.KEEP_WAKE_GAP_SEC - 1)
    set2 = actual_keep._wake.is_set()
    w3 = actual_keep.wake_soon(1000.0 + actual_keep.KEEP_WAKE_GAP_SEC)
    rec('K6 初回は起こす', w1 is True and set1, (w1, set1))
    rec('K6 間隔内は起こさない', w2 is False and not set2, (w2, set2))
    rec('K6 間隔を過ぎれば起こす', w3 is True and actual_keep._wake.is_set(), w3)
    actual_keep._wake.clear()
finally:
    actual_keep.writable = real_writable
    shutil.rmtree(tmp, ignore_errors=True)

print(f'\n{sum(R)}/{len(R)} PASS')
sys.exit(0 if all(R) else 1)
