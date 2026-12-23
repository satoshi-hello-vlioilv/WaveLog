#!/usr/bin/env python3
"""test_workdate.py: 現場歴の日付補正（§9.195）。

============================================================
なぜ要るか
------------------------------------------------------------
「日付＋勤務」でまとめると、**日を跨ぐ勤務が2つに割れていた**。3直
23:00〜翌7:00 は1回の勤務なのに、23:30の行は「8/18 3直」・翌2:00の行は
「8/19 3直」となり、同じ勤務帯が別々の塊になる（利用者の指摘）。

現場の数え方（現場歴）では、跨いだ後の時間帯も**跨ぐ前の日**として数える。
**日付の演算をコードへ埋め込まないこと**が利用者の指示なので、
勤務形態マスタの1列（[日付補正]）で決め、勤務区分ごとに直せるようにした。

ここで固定するのは、
 1. 日付補正の既定（跨ぐ区分は-1／跨がない区分は0）と、明示した値が勝つこと
 2. 跨いだ後の時間帯にだけ当たること（跨ぐ前は補正しない）
 3. 保存・読み出しで残ること／跨がない区分には保存しないこと
 4. 時刻が HH:MM へそろうこと（1桁で保存されていると編集画面が空欄になり、
    そのまま保存すると400で断られていた。移行分が実際にそうなっていた）
============================================================
"""
import pathlib
import sys
from datetime import datetime

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT), str(ROOT / 'tests' / 'lib')]

import cfg_tables  # noqa: E402 パスを通してから読む
from core_ask import ask  # noqa: E402 パスを通してから読む
from plan_lab import Lab  # noqa: E402 パスを通してから読む

R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


def offset(start, end, raw):
    return ask('schedule_repo', 'segment_day_offset', start, end, raw)


# ---- 1) 既定の決め方 ----
rec('日を跨ぐ区分の既定は -1（跨いだ部分は前の日として数える）', offset('23:00', '07:00', None) == -1, offset('23:00', '07:00', None))
rec('日を跨がない区分は必ず 0（当てる時間帯が無い）', offset('08:15', '17:05', None) == 0 and offset('08:15', '17:05', -1) == 0)
rec('明示した 0 は「暦どおり」として効く（解除できる）', offset('23:00', '07:00', 0) == 0)
rec('とんでもない値は丸める（±7日）', offset('23:00', '07:00', -99) == -7 and offset('23:00', '07:00', 99) == 7)
rec('壊れた値は既定へ落とす（例外にしない）', offset('23:00', '07:00', 'あ') == -1)

# ---- 2) 当たる時間帯 ----
SHIFTS = [('1直', '07:00', '15:00'), ('2直', '15:00', '23:00'), ('3直', '23:00', '07:00')]
rows = [[i, '', n, a, b, i * 10, -1, offset(a, b, None)] for i, (n, a, b) in enumerate(SHIFTS, start=1)]


def shift_at(t):
    return ask('schedule_calendar', 'resolve_shift_info', [], rows, t.isoformat())


BEFORE, AFTER, DAY = datetime(2026, 8, 18, 23, 30), datetime(2026, 8, 19, 2, 0), datetime(2026, 8, 19, 9, 0)
rec('跨ぐ前（23:30）は補正しない', shift_at(BEFORE) == ['3直', 0], shift_at(BEFORE))
rec('跨いだ後（翌2:00）に補正が当たる', shift_at(AFTER) == ['3直', -1], shift_at(AFTER))
rec('跨がない勤務は補正0', shift_at(DAY) == ['1直', 0], shift_at(DAY))

# ---- 3) 予定の行の現場歴の日付（まとめの鍵）まで通して見る ----
# 保存・読み出し（時刻の HH:MM・既定の -1・跨がなければ補正なし）は`test_cfgmaster.py`が HTTP で見張る。
EQ = '現場歴試験設備'
with Lab(EQ, datetime(2026, 8, 18, 12, 0)) as lab:
    cfg_tables.shift_set(lab.master, '三交替', [{'name': n, 'start': a, 'end': b, 'dayOffset': None} for n, a, b in SHIFTS], [EQ])
    lots = [(k, '作業', k, 20, {'固定開始日時': t.strftime('%Y-%m-%d %H:%M:%S')}) for k, t in (('L1', BEFORE), ('L2', AFTER), ('L3', DAY))]
    by = lab.plan('days', lots).expand()[1]
    got = [(by[k]['workDate'], by[k]['shift']) for k in ('L1', 'L2', 'L3')]
    rec('日を跨いでも同じ日付・同じ勤務になる（まとめが割れない）', got[0] == got[1] == ('2026-08-18', '3直'), got)
    rec('次の勤務からは暦どおり', got[2] == ('2026-08-19', '1直'), got)

print(f'\n== {sum(R)}/{len(R)} PASS ==')
sys.exit(0 if all(R) else 1)
