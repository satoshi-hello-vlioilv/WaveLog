#!/usr/bin/env python3
"""test_sclock.py: ロック（固定開始）した予定は留まり、ほかは現在時刻に追随して流れる。

時間の経過を扱うので、ブラウザではなく製品の展開（Rust）へ「いま」を変えて3回聞く。材料は自分で作る。
"""
import pathlib
import sys
from datetime import datetime, timedelta

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT), str(ROOT / 'tests' / 'lib')]

from plan_lab import Lab, record  # noqa: E402 パスを通してから読む

R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


EQ = 'ロック試験設備'
T0 = datetime(2026, 9, 29, 10, 0)
HOURS = (0, 2, 6)
with Lab(EQ, T0) as lab:   # 稼働カレンダーの登録なし＝24時間稼働
    # RUN は60分の見積で1時間半前に始まり、まだ終わっていない（予定の終わりを過ぎている）。
    running = [record('r', 'RUN', T0 - timedelta(minutes=90), None, '編集中', EQ)]
    rows = [('RUN', '作業', 'RUN'), ('A', '作業', 'A'), ('B', '作業', 'B'), ('LOCK', '作業', 'LOCK'), ('C', '作業', 'C')]
    free = lab.plan('free', rows).expand(records=running)[1]
    lock_at = free['LOCK']['plannedStart']
    p = lab.plan('lock', [r if r[0] != 'LOCK' else (*r, 60, {'固定開始日時': lock_at.replace('T', ' ')}) for r in rows])
    snaps = [p.expand(T0 + timedelta(hours=h), running)[1] for h in HOURS]

    lk = [s['LOCK'] for s in snaps]
    rec('ロックした予定は時間が経っても同じ日時に留まる', [x['plannedStart'] for x in lk] == [lock_at] * 3, [x['plannedStart'] for x in lk])
    rec('ロック行は前工程が押した分をoverdueで知らせる', lk[0]['overdueMinutes'] == 0 < lk[1]['overdueMinutes'] < lk[2]['overdueMinutes'],
        [x['overdueMinutes'] for x in lk])
    rec('ロック行は並べ替え対象から外れない（状態は予定のまま）', all(x['state'] == '予定' for x in lk))

    starts = [datetime.fromisoformat(s['A']['plannedStart']) for s in snaps]
    rec('ロックしていない予定は、経過した時間ぶん後ろへずれる', [(t - starts[0]).total_seconds() / 3600 for t in starts] == list(HOURS), starts)
    for h, s in zip(HOURS, snaps):
        end = s['RUN']['plannedEnd']
        rec(f'now+{h}h: 作業中の予定終了が現在時刻', s['RUN']['ongoing'] and end == (T0 + timedelta(hours=h)).isoformat(), end)
        rec(f'now+{h}h: 直後の予定開始が作業中の終了と一致', s['A']['plannedStart'] == end, (end, s['A']['plannedStart']))

print(f'\n== {sum(R)}/{len(R)} PASS ==')
sys.exit(0 if all(R) else 1)
