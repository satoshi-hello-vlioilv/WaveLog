#!/usr/bin/env python3
"""test_scload.py: 予定の起点の5分刻みと、足りなくなったら伸びる稼働カレンダー（§9.198・§9.291・§9.522）。

ここで固定するのは、
 1. 予定の起点は5分刻みへ**切り上げ**、丸める前の時刻も返す（黙って動かさない）
 2. 置ける稼働帯が60日ぶんで足りなければ伸ばす。ただし上限（5年）で止まる
    （以前は60日を超える予定が「未定」になり、「それ以上のロットを受け付けてくれない」と見えた）
 3. 稼働帯が尽きたあとの行があっても展開は止まらず、置けない行は置けないと言う（以前は例外で設備の予定が開けなかった）

答えるのは製品の Rust（`schedule_calendar.rs`・`schedule_placer.rs`）。結合の相手を写しから読む・要る列だけ読む・見積のマスタ引きは
1回だけ（§9.198 の1・2・4）は `query_join.rs` の `Sources` と `plan_estimate.rs` の `Kit` の作りが持つ。
"""
import pathlib
import sys
from datetime import datetime, timedelta

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT), str(ROOT / 'tests' / 'lib')]

import cfg_tables  # noqa: E402 パスを通してから読む
from core_ask import ask  # noqa: E402 パスを通してから読む
from plan_lab import Lab  # noqa: E402 パスを通してから読む

R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


# ---- 1. 起点は5分刻みへ切り上げ ----
CASES = [('10:23:11', '10:25'), ('10:25:00', '10:25'), ('10:25:30', '10:30'), ('10:00:00', '10:00'), ('10:56:00', '11:00')]
got = [ask('schedule_calendar', 'round_up', f'2026-08-19T{src}', 5) for src, _ in CASES]
rec('起点は5分刻みへ切り上げる（切り下げない）', got == [f'2026-08-19T{want}:00' for _, want in CASES], got)
rec('刻みが0なら何もしない', ask('schedule_calendar', 'round_up', '2026-08-19T10:23:00', 0) == '2026-08-19T10:23:00')

EQ = '稼働帯切れ試験設備'
NOW = datetime(2026, 9, 29, 9, 0)
DAY = 1440
LOT = ('A1', '作業', 'A1', 30)


def week(active):
    """曜日ごとの 7:00〜23:00。`active` の曜日だけ稼働。"""
    return [{'kind': '曜日', 'weekday': w, 'start': '07:00', 'end': '23:00', 'active': w in active} for w in range(7)]


def minutes(a, b):
    return (datetime.fromisoformat(b) - datetime.fromisoformat(a)).total_seconds() / 60


with Lab(EQ, NOW) as lab:
    # **着手中の作業が無い状態で見る**——あるときは実績の開始をそのまま起点にする（丸めない）。
    out, _by = lab.plan('empty', []).expand(datetime(2026, 9, 29, 9, 23, 41))
    a = out.get('anchorRounded') or {}
    rec('展開まで通しても起点が5分刻みになる', out['anchor'] == '2026-09-29T09:25:00' and a.get('unitMinutes') == 5, (out['anchor'], a))
    rec('丸める前の時刻も返す（黙って動かさない）', a.get('from', '')[:19] == '2026-09-29T09:23:41', a)

    # ---- 2. 稼働カレンダーは足りなくなったら伸びる（登録が1件も無ければ24時間稼働） ----
    _o, by = lab.plan('long', [('L', '作業', 'L', 200 * DAY)]).expand()
    e = by['L']
    rec('60日を超える予定でも置ける（足りなければ伸ばす）', e['plannedStart'] and minutes(e['plannedStart'], e['plannedEnd']) == 200 * DAY,
        (e['plannedStart'], e['plannedEnd']))
    far = (NOW + timedelta(days=300)).strftime('%Y-%m-%d %H:%M:%S')
    _o, by = lab.plan('far', [('F', '作業', 'F', 30, {'固定開始日時': far})]).expand()
    rec('先の時刻を指しても稼働帯を見つける（探す側も伸びる）', by['F']['plannedStart'] == far.replace(' ', 'T'), by['F']['plannedStart'])
    end, _spans, cut, grown, days = ask('schedule_calendar', 'consume_minutes', [], [], '2026-01-01', 60, 1830, '2026-01-01T00:00:00', 5000 * DAY)
    rec('上限（5年）に達したら打ち切る（無限には伸ばさない）', cut and days == 1830 and grown >= 1, (end, cut, days, grown))
    out, by = lab.plan('cap', [('X', '作業', 'X', 5000 * DAY)]).expand()
    rec('上限を超える長さの予定は、展開まで通しても止まらず理由を言う', 'X' in by and out.get('warnings'), out.get('warnings'))

    # ---- 3. 稼働帯が尽きたあとの行でも展開は止まらない ----
    # 起きる形は2つ——固定開始の打ち間違い（2062年など）と、全曜日を休みにした稼働カレンダー。
    late = ('A2', '作業', 'A2', 30, {'固定開始日時': '2040-01-06 08:00:00'})
    frame = ('W', '枠', '', None, None, {'frameDate': '2026-10-01'})
    after = ('A3', '作業', 'A3', 30)
    for name, cal, rows in (('固定開始が上限より先 → 枠', week(range(5)), [LOT, late, frame]),
                            ('固定開始が上限より先 → 作業', week(range(5)), [LOT, late, after]),
                            ('全曜日が休み → 枠', week(()), [LOT, frame, after])):
        cfg_tables.calendar_set(lab.master, EQ, cal)
        out, by = lab.plan(f'cut{len(R)}', rows).expand()
        tail = out['entries'][1:]
        rec(f'稼働帯が尽きたあとも展開は止まらない（{name}）', len(by) == len(rows))
        rec(f'尽きたあとの行は置かず、理由を言う（{name}）',
            tail and all(e.get('plannedStart') is None for e in tail)
            and sum('置ける稼働帯がありません' in w for w in out.get('warnings', [])) >= len(tail),
            f"{len(tail)}行・" + ' / '.join(out.get('warnings', [])[:3]))

print(f'\n== {sum(R)}/{len(R)} PASS ==')
sys.exit(0 if all(R) else 1)
