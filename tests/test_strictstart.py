"""test_strictstart.py: 厳密モードのロットの開始（§9.588）——一番上からだけ・上の設備停止を残さない

============================================================
利用者の指示
------------------------------------------------------------
「ロットの開始を作業スケジュール一覧の一番上のロットからしかできないようにするモード」
「スタートしたロットより上の設備停止は前のロットの終了時間とスタートしたロットの開始時刻の間の時間で
 実時間を登録を自動的にできるので、設備停止が残留してしまうということを避けられます」
「作業スケジュールの中で開始判定フラグを設け、管理する」

物差し（**直す前にも同じ物差しで測った**・前の値は §9.588 の決定記録）:
 M1. 一番上以外で開始できるロットの数（前 1/2・仕掛からは予定外も開始できた）
 M2. 開始したロットより上で、実際の時刻が無い設備停止の数（前 2/2・どちらも人が入れる）
 M3. 開始の記録が予定に残るか（前 なし）
ほかに固定すること:
 4. 設備停止の時刻は「前のロットの終わり〜開始」を見積の比で分け、最後はちょうど開始で終わる
 5. 前の終わりが分からなければ開始から見積ぶん遡る（出どころ「見積」）
 6. 作業中のロット（計画内・計画外）があれば、一番上でも開始できない（理由に名前）
 7. 既に開始・完了した行は「already」（書き直さない）。開始判定は2回目で上書きしない
 8. 開始判定のある行は、測定の開始時刻が無くても着手で、予定の応答に一番上のロットと運用モードが載る
 9. 通常モードの設備は一番上のロットを答えない（`strictTop` は None）
 10. 運用モードの読み替え（鍵・呼び名・空＝通常）

**材料は自分で作る**（一時フォルダの共有DB・設定DB）。サーバーは要らない（1段目・純粋な網）。
画面の口（開始・開始／終了・運用モードの切り替え）を通した確かめは`test_planwrite`（§9.792）。
============================================================
"""
import pathlib
import sys
from datetime import datetime, timedelta

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT), str(ROOT / 'tests' / 'lib')]

from plan_lab import BY, Lab, minute, record  # noqa: E402 パスを通してから読む

R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


EQ = '厳密試験設備'
NOW = datetime.now().replace(second=0, microsecond=0)
A_END = NOW - timedelta(minutes=80)
A_DONE = [record('a', 'LA', NOW - timedelta(minutes=160), A_END, equipment=EQ)]
# 仕掛の在席は「仕掛にある」に固定する（`Lab` の既定）。この網が見るのは開始の判定で、仕掛の突き合わせではない。
with Lab(EQ, NOW, 'strict') as lab:
    lab.add_equipment('通常試験設備')
    c = lab.plan('main', [('A', '作業', 'LA'), ('S1', '設備停止', '', 30), ('S2', '設備停止', '', 10), ('B', '作業', 'LB'), ('C', '作業', 'LC')])

    # ---- M1: 開始できるのは一番上のロットだけ ----
    top = c.expand(records=A_DONE)[0]['strictTop']
    rec('一番上のロットは、完了したAの次の予定のロット（B）', top and top['id'] == c.ids['B'] and top['startable'], top)
    plans = {k: c.start(records=A_DONE, id=c.ids[k]) for k in ('B', 'C')}
    plan_b, plan_c = plans['B'], plans['C']
    m1 = sum(1 for k, p in plans.items() if p['ok'] and k != 'B')
    rec(f'M1: 一番上以外で開始できるロット 0（前 1/2）——今は {m1}', m1 == 0)
    rec('一番上でないロットは理由と一番上のロットの名前を言って断る',
        not plan_c['ok'] and plan_c['code'] == 'notTop' and 'LB' in plan_c['error'] and '並べ替え' in plan_c['error'], plan_c['error'])
    plan_none = c.start(records=A_DONE, lotNo='LZ', castingNo='CLZ', mfgMaterial='A5052')
    rec('予定に無いロットは見つからず、「予定に入れて一番上へ」と言って断る',
        plan_none['id'] is None and not plan_none['ok'] and plan_none['code'] == 'notPlanned', plan_none['error'])
    rec('ロット番号＋鋳造番号＋製造材質で予定の行を見つける（全角・空白のゆれも同じ）',
        c.start(records=A_DONE, lotNo=' ＬＢ ', castingNo='CLB', mfgMaterial='A5052')['id'] == c.ids['B'])

    # ---- 4: 設備停止の時刻は前の終わり〜開始を見積の比で分ける ----
    stops = plan_b['stops']
    gap = (NOW - A_END).total_seconds() / 60
    rec('開始で書く設備停止は、Aとのあいだの2本（並びの順）', [s['id'] for s in stops] == [c.ids['S1'], c.ids['S2']], stops)
    rec('1本目はAの終わりから、最後はちょうど開始で終わる（出どころ「前のロットの終わり〜開始」）',
        stops and stops[0]['startAt'] == minute(A_END) and stops[-1]['endAt'] == minute(NOW)
        and all(s['endFrom'] == '前のロットの終わり〜開始' for s in stops), stops)
    rec('見積の比（30:10）で分ける（80分 → 60分＋20分）', [s['minutes'] for s in stops] == [round(gap * 3 / 4), round(gap / 4)],
        [s['minutes'] for s in stops])
    rec('つなぎ目に隙間も重なりも無い', all(stops[i]['endAt'] == stops[i + 1]['startAt'] for i in range(len(stops) - 1)))
    rec('前のロットの終わりの時刻を返す（画面が「〜から」と言う）', (plan_b['prev'] or {}).get('endAt') == minute(A_END))

    # ---- 書く（口と同じ段取り）→ M2・M3 ----
    c.set_flag('B', {'at': plan_b['start'], **BY})
    for key, st in zip(('S1', 'S2'), stops):
        c.set_times(key, {**{k: st[k] for k in ('startAt', 'endAt', 'endFrom', 'minutes')}, 'source': '開始で自動', **BY})
    out, by = c.expand(records=A_DONE)
    left = [k for k in ('S1', 'S2') if not ((by[k].get('actual') or {}).get('startAt'))]
    rec(f'M2: 開始したロットより上で実際の時刻が無い設備停止 0（前 2/2）——今は {len(left)}', not left, left)
    rec('設備停止は完了・時刻の出どころは「開始で自動」・登録を促さない',
        all(by[k]['state'] == '完了' and (by[k].get('actual') or {}).get('source') == '開始で自動' and not by[k].get('timesNeeded')
            for k in ('S1', 'S2')), [(by[k]['state'], by[k].get('actual')) for k in ('S1', 'S2')])
    b = by['B']
    rec('M3: 開始判定が予定に残る（誰が・いつ）', (b.get('startFlag') or {}).get('at') == plan_b['start'] and b['startFlag']['by'] == BY['by'],
        b.get('startFlag'))
    rec('測定の開始時刻が無くても、開始判定のある行は着手（開始は押した時刻）',
        b['state'] == '着手' and (b.get('actual') or {}).get('startAt') == plan_b['start']
        and (b.get('actual') or {}).get('startFrom') == '開始判定', (b['state'], b.get('actual')))
    rec('予定の応答は運用モードと一番上のロットを持つ（Bは作業中なので開始できない）',
        out['runMode'] == 'strict' and out['strictTop']['id'] == c.ids['B'] and not out['strictTop']['startable']
        and '作業中' in out['strictTop']['reason'], out['strictTop'])

    # ---- 6・7: 作業中は次を始めない・2回目は書き直さない ----
    again = c.start(records=A_DONE, id=c.ids['B'])
    rec('開始済みの行をもう一度開始しても「already」（何も書かない）', again['ok'] and again['already'] and not again['stops'])
    c_plan = c.start(records=A_DONE, id=c.ids['C'])
    rec('作業中のロットがあるあいだは次のロットも始めない——理由は「作業中」（並べ替えに行かせない）',
        not c_plan['ok'] and c_plan['code'] == 'busy' and 'LB が作業中' in c_plan['error'] and '並べ替え' not in c_plan['error'], c_plan['error'])
    b_done = A_DONE + [record('b', 'LB', NOW, NOW + timedelta(minutes=1), equipment=EQ)]
    top3 = c.expand(records=b_done)[0]['strictTop']
    rec('Bを測定で完了すると、一番上はCになり開始できる', top3['id'] == c.ids['C'] and top3['startable'], top3)
    extra = b_done + [record('x', 'LX', NOW - timedelta(minutes=5), None, '編集中', EQ)]
    top4 = c.expand(records=extra)[0]['strictTop']
    rec('予定に無いロットが作業中なら、一番上でも開始できない（理由にそのロット）',
        top4['id'] == c.ids['C'] and not top4['startable'] and 'LX' in top4['reason'] and '予定に無い' in top4['reason'], top4)

    # ---- 5: 前の終わりが分からなければ見積ぶん遡る ----
    c2 = lab.plan('first', [('S', '設備停止', '', 15), ('F', '作業', 'LF')])
    p5 = c2.start(lotNo='LF', castingNo='CLF', mfgMaterial='A5052')
    rec('前のロットが無いときは、開始から見積（15分）ぶん遡って入れる（出どころ「見積」）',
        p5['ok'] and len(p5['stops']) == 1 and p5['stops'][0]['minutes'] == 15
        and p5['stops'][0]['endFrom'] == '見積' and p5['stops'][0]['endAt'] == minute(NOW), p5['stops'])

    # ---- 9・10: 通常モード・読み替え ----
    cn = lab.plan('normal', [('N', '作業', 'LN', 60, {'設備名': '通常試験設備'})])
    outn = cn.expand(equipment='通常試験設備')[0]
    rec('通常モードの設備は一番上のロットを答えない（今までどおり、どのロットからでも開始できる）',
        outn['runMode'] == 'normal' and outn['strictTop'] is None, (outn['runMode'], outn['strictTop']))
    words = ('strict', '厳密', '通常', 'x')
    for w in words:
        lab.add_equipment('設備' + w, w)
    modes = [cn.expand(equipment='設備' + w)[0]['runMode'] for w in words]
    rec('運用モードの読み替え: 鍵・呼び名を受け、空・知らない字は通常', modes == ['strict', 'strict', 'normal', 'normal'], modes)
    rec('設備マスタに登録の無い設備は通常', cn.expand(equipment='知らない設備')[0]['runMode'] == 'normal')

ok = sum(R)
print(f'\n== {ok}/{len(R)} PASS ==')
sys.exit(0 if ok == len(R) else 1)
