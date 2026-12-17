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
sys.path.insert(0, str(ROOT))

from backend import schedule_calc                           # noqa: E402
from backend.repositories import schedule_repo as sr        # noqa: E402

R = []


def rec(name, ok, detail=''):
    R.append((name, ok, detail))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + detail) if detail else ''))


def rows_for(segments):
    """resolve_shift_info へ渡す形（勤務ID,設備名,名称,開始,終了,表示順,有効,日付補正）。"""
    return [(i, '', s[0], s[1], s[2], i * 10, -1,
             sr.segment_day_offset(s[1], s[2], s[3] if len(s) > 3 else None))
            for i, s in enumerate(segments, start=1)]


try:
    # ---- 1) 既定の決め方 ----
    rec('日を跨ぐ区分の既定は -1（跨いだ部分は前の日として数える）',
        sr.segment_day_offset('23:00', '07:00', None) == -1,
        str(sr.segment_day_offset('23:00', '07:00', None)))
    rec('日を跨がない区分は必ず 0（当てる時間帯が無い）',
        sr.segment_day_offset('08:15', '17:05', None) == 0
        and sr.segment_day_offset('08:15', '17:05', -1) == 0,
        f"{sr.segment_day_offset('08:15','17:05',None)}/{sr.segment_day_offset('08:15','17:05',-1)}")
    rec('明示した 0 は「暦どおり」として効く（解除できる）',
        sr.segment_day_offset('23:00', '07:00', 0) == 0)
    rec('とんでもない値は丸める（±7日）',
        sr.segment_day_offset('23:00', '07:00', -99) == -7
        and sr.segment_day_offset('23:00', '07:00', 99) == 7)
    rec('壊れた値は既定へ落とす（例外にしない）',
        sr.segment_day_offset('23:00', '07:00', 'あ') == -1)
    rec('日跨ぎの判定は1箇所（crosses_midnight）',
        sr.crosses_midnight('23:00', '07:00') and not sr.crosses_midnight('08:15', '17:05'),
        '')

    # ---- 2) 当たる時間帯 ----
    rows = rows_for([('1直', '07:00', '15:00'), ('2直', '15:00', '23:00'),
                     ('3直', '23:00', '07:00')])
    before = schedule_calc.resolve_shift_info([], rows, datetime(2026, 8, 18, 23, 30))
    after = schedule_calc.resolve_shift_info([], rows, datetime(2026, 8, 19, 2, 0))
    day = schedule_calc.resolve_shift_info([], rows, datetime(2026, 8, 19, 9, 0))
    rec('跨ぐ前（23:30）は補正しない', before == ('3直', 0), str(before))
    rec('跨いだ後（翌2:00）に補正が当たる', after == ('3直', -1), str(after))
    rec('跨がない勤務は補正0', day == ('1直', 0), str(day))
    # 現場歴の日付: 23:30 も 翌2:00 も同じ日になる（＝まとめが割れない）。
    d1 = (datetime(2026, 8, 18, 23, 30)).date()
    d2 = (datetime(2026, 8, 19, 2, 0)).date().toordinal() + after[1]
    rec('日を跨いでも同じ日付になる（まとめが割れない）',
        d1.toordinal() == d2, f'{d1} / {d1.fromordinal(d2)}')
    rec('名称だけ返す従来の関数も同じ判定を通る',
        schedule_calc.resolve_shift_label([], rows, datetime(2026, 8, 19, 2, 0)) == '3直')

    # ---- 3) 保存・読み出しは Rust が書く（§9.751）ので`test_cfgmaster.py`が HTTP で見張る（時刻の HH:MM・既定の -1・跨がなければ補正なし）----
finally:
    pass

print('\n=== SUMMARY ===')
ng = [x for x in R if not x[1]]
print('%d/%d passed' % (len(R) - len(ng), len(R)))
raise SystemExit(1 if ng else 0)
