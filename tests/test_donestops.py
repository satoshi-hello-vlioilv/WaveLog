"""test_donestops.py: ロットが完了へ移ったら、上の設備停止へ時刻を入れる（§9.605）

============================================================
利用者の指示
------------------------------------------------------------
「作業スケジュールのロットを完了へ移行することができますが、その時にそのスケジュールより以前にあった
 設備停止項目もそのスケジューリングされた時間(前後のロットに挟まれた時刻の範囲)に設備停止として自動登録
 するようにしたいです。正しく使用している場合、ロットの実績が入って完了に移行したときにそのロットの開始
 時間がその前にある設備停止の終了時間ということで処理が可能。」

物差し（**直す前にも同じ材料で測った**・前の値は §9.605 の決定記録）:
 M4. 完了したロットより上の設備停止のうち、時刻が入った数（前 0/2）
 M5. その時刻の合計が「前のロットの終わり〜このロットの開始」に一致するか（前 0分／あるべき 90分）
ほかに固定すること:
 1. 分け方は厳密モードの開始と同じ（見積の比・最後はちょうど開始で終わる・つなぎ目に隙間なし）
 2. 出どころは「完了で自動」・設備停止は完了・時刻の登録を促さない
 3. 前のロットがまだ終わっていない・終わりの時刻が分からないなら**入れない**（推測で埋めない）
 4. 前にロットが無ければ開始から見積ぶん遡る（出どころ「見積」）
 5. 人が入れた時刻のある設備停止は動かさない（その終わりから後ろを分ける）
 6. 完了突合（実績データ）の作業時間で完了したロットでも同じ
 7. 残す材料（控え）を持つ・残したあとは控えが出ず、同じ時刻のまま（残すのは Rust の見回り・`test_keepactual`が見る・§9.793）

**材料は自分で作る**（一時フォルダの共有DB・設定DB）。サーバーは要らない（1段目・純粋な網）。
============================================================
"""
import pathlib
import sys
from datetime import datetime, timedelta

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT), str(ROOT / 'tests' / 'lib')]

from plan_lab import Lab  # noqa: E402 パスを通してから読む

R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


EQ = '完了停止試験設備'
NOW = datetime.now().replace(second=0, microsecond=0)
A0 = NOW - timedelta(hours=5)
A_END = A0 + timedelta(minutes=60)
B0 = A_END + timedelta(minutes=90)
with Lab(EQ, NOW) as lab:
    # ---- M4・M5・1・2: 前後のロットが終わったら、あいだの2本へ時刻 ----
    c = lab.plan('s1', [('A', '作業', 'LA', 60), ('S1', '設備停止', '', 20), ('S2', '設備停止', '', 40),
                                    ('B', '作業', 'LB', 60), ('C', '作業', 'LC', 60)])
    c.times('A', A0, 60)
    c.times('B', B0, 60)
    out, by = c.expand()
    s1, s2 = by['S1'], by['S2']
    got = [k for k in ('S1', 'S2') if (by[k].get('actual') or {}).get('startAt')]
    rec(f'M4: 完了したロットより上の設備停止に時刻が入る 2/2（前 0/2）——今は {len(got)}/2', len(got) == 2, got)
    total = sum(by[k]['actual']['minutes'] for k in got)
    rec(f'M5: 時刻の合計は前のロットの終わり〜このロットの開始の90分（前 0分）——今は {total}分', total == 90, total)
    rec('1: 1本目は前のロットの終わりから、最後はちょうどこのロットの開始で終わる・つなぎ目に隙間なし',
        s1['actual']['startAt'] == A_END.isoformat(timespec='minutes') and s2['actual']['endAt'] == B0.isoformat(timespec='minutes')
        and s1['actual']['endAt'] == s2['actual']['startAt'], (s1['actual'], s2['actual']))
    rec('1: 見積の比（20:40）で分ける（90分 → 30分＋60分）', [s1['actual']['minutes'], s2['actual']['minutes']] == [30, 60],
        [s1['actual']['minutes'], s2['actual']['minutes']])
    rec('2: 出どころは「完了で自動」・設備停止は完了・時刻の登録を促さない',
        all(e['state'] == '完了' and e['actual'].get('source') == '完了で自動' and not e.get('timesNeeded')
            and e['actual'].get('manual') for e in (s1, s2)), [(e['state'], e['actual'].get('source'), e.get('timesNeeded')) for e in (s1, s2)])

    # ---- 7: 残したあと（残すのは Rust の見回り・`schedule_keep.rs`・`test_keepactual`が端から端まで見る） ----
    keep = {k: by[k].get('stopTimesToSave') for k in ('S1', 'S2')}
    rec('7: 残す材料（控え）は2本とも「完了で自動」と名乗る', all(v and v.get('source') == '完了で自動' for v in keep.values()), keep)
    for k, v in keep.items():
        c.set_times(k, v)
    _out2, by2 = c.expand()
    rec('7: 残したあとは控えが出ない・同じ時刻のまま', not any('stopTimesToSave' in e for e in by2.values())
        and all(by2[k]['actual']['startAt'] == by[k]['actual']['startAt'] for k in ('S1', 'S2')))

    # ---- 3: 前のロットがまだ終わっていない ----
    c3 = lab.plan('s3', [('A', '作業', 'LA', 60), ('S1', '設備停止', '', 20), ('B', '作業', 'LB', 60)])
    c3.times('B', B0, 60)
    _o3, by3 = c3.expand()
    rec('3: 前のロットがまだ終わっていなければ入れない（分かったときに入れる）',
        not (by3['S1'].get('actual') or {}).get('startAt') and 'stopTimesToSave' not in by3['S1'], by3['S1'].get('actual'))
    c3.db.execute("UPDATE [作業予定] SET [状態]='完了' WHERE [予定ID]=?", (c3.ids['A'],))
    c3.db.commit()
    _o3b, by3b = c3.expand()
    rec('3: 前のロットが完了でも終わりの時刻が分からなければ入れない（時刻の登録を促すまま）',
        not (by3b['S1'].get('actual') or {}).get('startAt'), by3b['S1'].get('actual'))

    # ---- 4: 前にロットが無い ----
    c4 = lab.plan('s4', [('S1', '設備停止', '', 15), ('B', '作業', 'LB', 60)])
    c4.times('B', B0, 60)
    _o4, by4 = c4.expand()
    a4 = by4['S1'].get('actual') or {}
    rec('4: 前にロットが無ければ開始から見積（15分）ぶん遡る（出どころ「見積」）',
        a4.get('minutes') == 15 and a4.get('endAt') == B0.isoformat(timespec='minutes')
        and a4.get('endFrom') == '見積' and a4.get('source') == '完了で自動', a4)

    # ---- 5: 人が入れた時刻の設備停止は動かさない ----
    c5 = lab.plan('s5', [('A', '作業', 'LA', 60), ('S1', '設備停止', '', 20), ('S2', '設備停止', '', 40),
                                      ('B', '作業', 'LB', 60)])
    c5.times('A', A0, 60)
    c5.times('S1', A_END, 30, 20)
    c5.times('B', B0, 60)
    _o5, by5 = c5.expand()
    a51, a52 = by5['S1']['actual'], by5['S2'].get('actual') or {}
    rec('5: 人が入れた時刻はそのまま・残りはその終わりから開始まで',
        a51.get('source') == '手入力' and a52.get('startAt') == (A_END + timedelta(minutes=30)).isoformat(timespec='minutes')
        and a52.get('endAt') == B0.isoformat(timespec='minutes') and a52.get('minutes') == 60, (a51, a52))

    # ---- 6: 完了突合の作業時間で完了したロット ----
    c6 = lab.plan('s6', [('A', '作業', 'LA', 60), ('S1', '設備停止', '', 20), ('B', '作業', 'LB', 60)])
    c6.times('A', A0, 60)
    lab.hits['LB'] = {'missing': False, 'complete': True, 'actual': {}, 'startedAt': B0.isoformat(),
                  'finishedAt': (B0 + timedelta(minutes=50)).isoformat(), 'joinName': 'BOX実績突合', 'finishWhen': 'hit',
                  'code': 'hit', 'reason': ''}
    _o6, by6 = c6.expand()
    a6 = by6['S1'].get('actual') or {}
    rec('6: 完了突合（実績データ）の作業時間で完了したロットでも、上の設備停止へ入れる',
        by6['B']['state'] == '完了' and a6.get('startAt') == A_END.isoformat(timespec='minutes')
        and a6.get('endAt') == B0.isoformat(timespec='minutes'), (by6['B']['state'], a6))

ok = sum(R)
print(f'\n== {ok}/{len(R)} PASS ==')
sys.exit(0 if ok == len(R) else 1)
