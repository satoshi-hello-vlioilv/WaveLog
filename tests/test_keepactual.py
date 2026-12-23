"""test_keepactual.py: 当たった実績を裏の見回りが予定へ残す（Rust の `schedule_keep.rs`・§9.730・§9.793）

本物のアプリを一時の置き場に立て（`tests/lib/own_app.py`）、画面と同じ口だけで端から端まで見る。

 K1. 完了突合で当たった行の値・時刻・定義・条件が、共有の予定の [実績JSON] に残る（誰も「保存」を押さない）
 K2. 残す前の応答は`keepPending`で数を言い、残したあとは 0・行は「保存済み」
 K3. 実績のデータから消えても、完了のまま同じ値を返す（残した意味）／残した行は上書きしない
 K4. 残した回だけ共有の改訂番号が進む（書込サイクルを通っている・残す物が無い回は進まない）
 K5. 閲覧モードの端末は残さない（起こす口は通る）
 K6. 完了突合の定義が無ければ何もしない
決まりの細部（空白・無い行・起こす間隔・回る設備の選び方）は Rust の単体試験が見る。
"""
import json
import pathlib
import shutil
import sqlite3
import sys
import tempfile
import time
import urllib.parse

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT), str(ROOT / 'tests' / 'lib')]
from backend.repositories import master_repo as mr  # noqa: E402 パスを通してから読む
from backend.sqlite_io import connect  # noqa: E402 パスを通してから読む
from own_app import App  # noqa: E402 パスを通してから読む

R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


EQ = '実績保持試験設備'
tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl_keepactual_'))
shared = tmp / 'share' / 'schedule.sqlite3'
shared.parent.mkdir()
WIP, ACT = tmp / 'wip.sqlite3', tmp / 'act.sqlite3'
apps = []


def source(path, cols, rows):
    """仕掛・実績のファイルを、その中身だけにする（抽出が丸ごと作り直すのと同じ）。"""
    c = sqlite3.connect(path)
    try:
        c.execute('DROP TABLE IF EXISTS [仕掛]')
        c.execute('CREATE TABLE [仕掛] (' + ','.join(f'[{x}] TEXT' for x in cols) + ')')
        c.executemany('INSERT INTO [仕掛] VALUES (' + ','.join('?' * len(cols)) + ')', rows)
        c.commit()
    finally:
        c.close()


def actuals(*lots):
    source(ACT, ['ロット番号', '開始', '終了', '重量'], [(x, '2026-10-01 08:00', '2026-10-01 09:30', w) for x, w in lots])


def terminal(name, mode, joined=True):
    app = App(tmp / name, {'schedule_share_path': shared, 'pc_name': name, 'schedule_owner_enabled': 'off', 'schedule_lock_verify_delay_ms': 0,
                           'sikalotnow_path': WIP, 'sikalotdef_path': ACT, 'schedule_watch_interval_sec': 1})
    apps.append(app)
    if joined:
        c = connect(app.home / 'db' / 'master.sqlite3')
        try:
            mr.query_join_save(c, {'name': '実績の突合', 'left': 'SIKALOTNOW', 'right': 'SIKALOTDEF', 'purpose': '完了突合',
                                   'keys': [{'left': 'ロット番号', 'right': 'ロット番号'}], 'columns': [], 'startColumn': '開始',
                                   'finishColumn': '終了', 'finishWhen': 'hit', 'take': 'all'}, 'test')
        finally:
            c.close()
    app.mode(mode)
    return app


def plan(app):
    return app.call('/api/schedule/plan?equipment=' + urllib.parse.quote(EQ))[1]


def of(j, lot):
    return next((e for e in j.get('entries') or [] if e.get('lotNo') == lot), {})


def share(sql):
    c = sqlite3.connect(f'file:{shared}?mode=ro', uri=True)
    try:
        return c.execute(sql).fetchall()
    finally:
        c.close()


def kept():
    return {lot: raw or '' for lot, raw in share('SELECT [ロット番号],[実績JSON] FROM [作業予定]')}


def revision():
    return share('SELECT [改訂番号] FROM [スケジュールメタ]')[0][0]


def until(fn, sec):
    """`fn()`が真になるまで待つ → 最後の値。"""
    end = time.monotonic() + sec
    while True:
        v = fn()
        if v or time.monotonic() > end:
            return v
        time.sleep(0.2)  # 待ち: 裏の見回りが書き終えるまで（上限は呼び手が決める）


def wake(app, sec=40):
    """見回りを起こす（直前に起こしていれば30秒は早まらないので、起きるまで頼む）。"""
    return until(lambda: app.call('/api/schedule/keep/wake', {})[1].get('woke'), sec)


try:
    source(WIP, ['ロット番号'], [('L1',), ('L2',), ('L3',)])
    actuals(('L1', '500'))
    a = terminal('PC-A', 'schedule')
    for lot in ('L1', 'L2', 'L3'):
        code, j = a.call('/api/schedule/plan/add', {'equipment': EQ, 'kind': '作業', 'lotNo': lot, 'position': 'end', 'detail': {'lotNo': lot}})
        assert code == 200, (lot, code, j)
    first = until(lambda: (lambda j: j if of(j, 'L1').get('actualSource') else None)(plan(a)), 30) or plan(a)
    rec('材料: L1 が実績に当たって完了・L2 は予定', of(first, 'L1').get('state') == '完了' and of(first, 'L2').get('state') == '予定',
        [(e.get('lotNo'), e.get('state')) for e in first.get('entries') or []])
    rec('K2 残す前の応答は「まだ残していない」数を言う', first.get('keepPending') == 1 and not of(first, 'L1').get('actualSourceSaved'), first.get('keepPending'))

    # ---- K5: 閲覧モードの端末が見回っても残さない ----
    v = terminal('PC-V', 'view')
    until(lambda: of(plan(v), 'L1').get('actualSource'), 30)
    rev0 = revision()
    woke = wake(v)
    time.sleep(3)  # 待ち: 「書かない」ことを見る（見回り1回は1秒かからない。すぐ下で書く端末が書けることも見る）
    rec('K5 閲覧モードの端末は残さない（起こす口は通る）', woke and not kept()['L1'] and revision() == rev0, (woke, kept(), revision()))

    # ---- K6: 定義が無い端末 ----
    n = terminal('PC-N', 'schedule', joined=False)
    plan(n)
    woke = wake(n)
    time.sleep(3)  # 待ち: 同上
    rec('K6 完了突合の定義が無ければ何もしない', woke and not kept()['L1'] and revision() == rev0, (woke, revision()))

    # ---- K1・K2・K4: 書く端末 ----
    rec('材料: 見回りを起こせる', wake(a))
    until(lambda: kept()['L1'], 20)
    pay = json.loads(kept()['L1'] or '{}')
    rec('K1 値・時刻・定義・条件が共有に残る', pay.get('values', {}).get('重量') == '500' and str(pay.get('startedAt')).startswith('2026-10-01T08:00')
        and str(pay.get('finishedAt')).startswith('2026-10-01T09:30') and pay.get('joinName') == '実績の突合' and pay.get('finishWhen') == 'hit'
        and pay.get('savedAt'), pay)
    rec('K1 当たっていない行は空のまま', not kept()['L2'] and not kept()['L3'], kept())
    rec('K4 残した回は改訂番号が1つ進む', revision() == rev0 + 1, (rev0, revision()))
    j = until(lambda: (lambda j: j if of(j, 'L1').get('actualSourceSaved') else None)(plan(a)), 20) or plan(a)
    rec('K2 残したあとの応答は 0・行は保存済み', j.get('keepPending') == 0 and of(j, 'L1').get('actualSourceSaved'), j.get('keepPending'))

    # ---- K3: 実績から L1 が消え、L2 が増える ----
    saved = kept()['L1']
    actuals(('L2', '700'))
    until(lambda: of(plan(a), 'L2').get('actualSource'), 60)
    wake(a)
    until(lambda: kept()['L2'], 20)
    j = plan(a)
    rec('K3 消えたロットは完了のまま・同じ値', of(j, 'L1').get('state') == '完了' and (of(j, 'L1').get('actualSource') or {}).get('重量') == '500', of(j, 'L1').get('state'))
    rec('K3 残してある行は書き直さない・新しく当たった行は残る', kept()['L1'] == saved and '700' in kept()['L2'], kept()['L2'][:80])
finally:
    for app in apps:
        app.close()
    shutil.rmtree(tmp, ignore_errors=True)

print(f'\n{sum(R)}/{len(R)} PASS')
sys.exit(0 if all(R) else 1)
