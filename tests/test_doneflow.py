"""test_doneflow.py: 完了ロットは実績の時刻順に処理する・終了で次の設備停止が始まる・始まった停止の終わり（§9.611）

============================================================
利用者の指示
------------------------------------------------------------
「作業スケジュールの完了ロットは開始終了時刻順に並べて完了側に並べてその続きで予定スケジュールを並べる…
 完了ロットの時刻順に処理し、そのタイミングで入っている、そのロットより前のスケジュールに組まれている停止項目は
 そのロットの開始時刻を設備停止の終了時間として…開始したことに」
「このアプリで作業ロットを開始して終了まで時間登録した場合、次の項目が設備停止の時は、設備停止が開始された
 ことに…自動的に設定された時間が経過して終了…途中でその開始されている設備停止を終了時間を打つか、次のロットの
 開始をする、または次の設備停止の開始を行うと設備停止実績が入るように」
（停止の時刻の分け方は §9.605 のまま——利用者の答え「現状そのルールが適用されているのであれば問題ない」）

物差し（**直す前にも同じ材料で測った**・前の値は §9.611 の決定記録）:
 D1. 表示順と違う順に終えたとき（表示順 S1・A・S2・B、終えた順 B→A）、上の設備停止に時刻が入った数（あるべき 2/2）
 D2. 作業中のロットを「終了」すると、ロットに終わりの時刻が入り、次の設備停止が「始まった」になる
 D3. 始まった設備停止は、予定の時間が過ぎたら自動で終わる（終わり＝始まり＋見積）
 D4. 予定の時間の前に次のロットが始まったら、その始まりで終わる
 D5. 予定の時間の前に次の設備停止が始まったら、その始まりで終わる
 D6. 始まった設備停止に「終了」を打つと、その時刻で終わる（次が設備停止なら、それが始まる）
 D7. 予定の時間の途中で何も起きていなければ「作業中」のまま（時刻は始まりだけ）
 D8. 測定画面でロットを終えたら、次の設備停止は終えた時刻から始まる（開始判定は書込役が残す・開始の口は数えない）
 D9. 並びと違う順に流したとき、まだ予定のロットの前に組んだ設備停止が予定のまま残る数（§9.643・あるべき 全部。
     直す前は 4本目を先に流すと 0/2・3本目を先に始めると 0/1）。終わった停止には時刻の候補（すぐ後ろのロットの開始）

**材料は自分で作る**（一時フォルダの共有DB・設定DB）。サーバーは要らない（1段目・純粋な網）。
============================================================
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


EQ = '完了の流れ試験設備'
NOW = datetime.now().replace(second=0, microsecond=0)


def act(e):
    return e.get('actual') or {}


T0 = NOW - timedelta(hours=6)
with Lab(EQ, NOW) as lab:
    # ---- D1: 表示順と違う順に終えた（表示順 S1・A・S2・B／終えた順 B→A） ----
    c1 = lab.plan('d1', [('S1', '設備停止', '', 20), ('A', '作業', 'LA', 60), ('S2', '設備停止', '', 40),
                                    ('B', '作業', 'LB', 60)])
    c1.times('B', T0, 60)
    c1.times('A', T0 + timedelta(minutes=120), 60)
    _o1, b1 = c1.expand()
    got = [k for k in ('S1', 'S2') if act(b1[k]).get('startAt')]
    rec(f'D1: 表示順と違う順に終えても、上の設備停止に時刻が入る 2/2——今は {len(got)}/2', len(got) == 2, got)
    s2 = act(b1['S2'])
    rec('D1: 先に終えたロット B の上の停止 S2 は B の開始で終わる（時刻の順に処理）',
        s2.get('endAt') == T0.isoformat(timespec='minutes'), s2)

    # ---- D2: 作業中のロットを「終了」すると、次の設備停止が始まる ----
    c2 = lab.plan('d2', [('A', '作業', 'LA', 60), ('S', '設備停止', '', 30), ('B', '作業', 'LB', 60)])
    c2.started('A', NOW - timedelta(minutes=50))
    p = c2.progress('A', 'end', NOW - timedelta(minutes=10))
    _o2, b2 = c2.expand()
    a2, s2b = act(b2['A']), b2['S']
    rec('D2: 「終了」でロットに終わりの時刻（押した時刻）が入り完了になる',
        not p.get('error') and b2['A']['state'] == '完了' and a2.get('endAt') == (NOW - timedelta(minutes=10)).isoformat(timespec='minutes'),
        (p.get('error'), b2['A']['state'], a2))
    rec('D2: 次の項目が設備停止なら「始まった」（作業中・始まりはロットの終わり）',
        s2b['state'] == '着手' and act(s2b).get('startAt') == (NOW - timedelta(minutes=10)).isoformat(timespec='minutes'),
        (s2b['state'], act(s2b)))

    # ---- D3: 予定の時間が過ぎたら自動で終わる ----
    _o3, b3 = c2.expand(NOW + timedelta(minutes=30))
    s3 = b3['S']
    rec('D3: 始まった停止は予定の時間（30分）が過ぎたら終わる（終わり＝始まり＋見積）',
        s3['state'] == '完了' and act(s3).get('endAt') == (NOW + timedelta(minutes=20)).isoformat(timespec='minutes')
        and act(s3).get('minutes') == 30, (s3['state'], act(s3)))
    rec('D3: 自動で終えた時刻は書込役が残す（stopTimesToSave）', bool(s3.get('stopTimesToSave')), s3.get('stopTimesToSave'))

    # ---- D7: 予定の時間の途中で何も起きていなければ作業中のまま ----
    s7 = b2['S']
    rec('D7: 予定の時間の途中は作業中（終わりは入れない）', s7['state'] == '着手' and not act(s7).get('endAt'), act(s7))

    # ---- D4: 予定の時間の前に次のロットが始まった ----
    c4 = lab.plan('d4', [('A', '作業', 'LA', 60), ('S', '設備停止', '', 30), ('B', '作業', 'LB', 60)])
    c4.times('A', NOW - timedelta(minutes=70), 60)
    c4.started('S', NOW - timedelta(minutes=10))
    c4.started('B', NOW - timedelta(minutes=2))
    _o4, b4 = c4.expand()
    s4 = b4['S']
    rec('D4: 次のロットが始まったら、その始まりで終わる（8分）',
        s4['state'] == '完了' and act(s4).get('endAt') == (NOW - timedelta(minutes=2)).isoformat(timespec='minutes')
        and act(s4).get('minutes') == 8, (s4['state'], act(s4)))

    # ---- D5: 予定の時間の前に次の設備停止が始まった ----
    c5 = lab.plan('d5', [('A', '作業', 'LA', 60), ('S1', '設備停止', '', 30), ('S2', '設備停止', '', 20),
                                    ('B', '作業', 'LB', 60)])
    c5.times('A', NOW - timedelta(minutes=70), 60)
    c5.started('S1', NOW - timedelta(minutes=10))
    p5 = c5.progress('S2', 'start', NOW - timedelta(minutes=4))
    _o5, b5 = c5.expand()
    rec('D5: 次の設備停止を「開始」したら、前の停止はその始まりで終わる（6分）・次の停止は作業中',
        not p5.get('error') and b5['S1']['state'] == '完了' and act(b5['S1']).get('minutes') == 6
        and b5['S2']['state'] == '着手', (p5.get('error'), b5['S1']['state'], act(b5['S1']), b5['S2']['state']))

    # ---- D6: 始まった停止に「終了」を打つ ----
    p6 = c5.progress('S2', 'end', NOW - timedelta(minutes=1))
    _o6, b6 = c5.expand()
    rec('D6: 始まった停止に「終了」を打つとその時刻で終わる（3分・出どころは手入力）',
        not p6.get('error') and b6['S2']['state'] == '完了' and act(b6['S2']).get('minutes') == 3
        and act(b6['S2']).get('source') == '手入力', (p6.get('error'), b6['S2']['state'], act(b6['S2'])))

    # ---- D8: 測定画面でロットを終えた ----
    c8 = lab.plan('d8', [('A', '作業', 'LA', 60), ('S', '設備停止', '', 30), ('B', '作業', 'LB', 60)])
    a_end = NOW - timedelta(minutes=12)
    done = [record('ra', 'LA', a_end - timedelta(minutes=60), a_end, equipment=EQ)]
    s8 = c8.expand(records=done)[1]['S']
    rec('D8: 測定画面でロットを終えたら、次の設備停止は終えた時刻から作業中',
        s8['state'] == '着手' and act(s8).get('startAt') == a_end.isoformat(timespec='minutes'), (s8['state'], act(s8)))
    flag = s8.get('startFlagToSave')
    rec('D8: その開始判定を残す材料（控え）を持つ（残すのは Rust の見回り・`schedule_keep.rs`）',
        flag and flag.get('at') == a_end.isoformat(timespec='minutes'), flag)
    c8.set_flag('S', flag)
    p8 = c8.progress('S', 'end', NOW)
    rec('D8: 残したあとは開始・終了の口も同じ答え（作業中なので「終了」を打てる）', not p8.get('error') and p8.get('manual'), p8)

    # ---- D9: 並びと違う順に流しても、まだ予定のロットの前に組んだ設備停止は予定のまま（§9.643） ----
    # 表示順 L1・S1・L2・S2・L3・S3・L4。終わったと読むのは**すぐ後ろのロットが始まった**停止だけ。
    def nine(name):
        return lab.plan(name, [('L1', '作業', 'L1', 60), ('S1', '設備停止', '', 20), ('L2', '作業', 'L2', 60),
                              ('S2', '設備停止', '', 20), ('L3', '作業', 'L3', 60), ('S3', '設備停止', '', 20),
                              ('L4', '作業', 'L4', 60)])

    def states(by):
        return {k: by[k]['state'] for k in ('S1', 'S2', 'S3')}
    c9 = nine('d9a')
    c9.times('L4', T0, 60)                      # 4本目だけ先に流した
    _o9, b9 = c9.expand()
    rec('D9: 4本目を先に流しても、予定のロットの前の停止 2/2 は予定のまま・4本目の前の停止だけ完了',
        states(b9) == {'S1': '予定', 'S2': '予定', 'S3': '完了'}, states(b9))
    h9 = b9['S3'].get('timesHint') or {}
    rec('D9: 前のロットが予定のままなので時刻は入れず、候補を出す（終わり＝4本目の開始・始まり＝見積ぶん前）',
        b9['S3'].get('timesNeeded') and h9.get('end') == T0.isoformat(timespec='minutes')
        and h9.get('start') == (T0 - timedelta(minutes=20)).isoformat(timespec='minutes'), h9)
    c9b = nine('d9b')
    c9b.started('L3', NOW - timedelta(minutes=20))   # 3本目を先に始めた
    _o9b, b9b = c9b.expand()
    rec('D9: 3本目を先に始めても、1本目・2本目のあいだの停止は予定のまま',
        states(b9b) == {'S1': '予定', 'S2': '完了', 'S3': '予定'}, states(b9b))
    # 実績が後から届く（停止を入れた時刻より前に始まっていたロット）: すぐ前の停止は完了し、あいだの時刻が入る
    c9c = nine('d9c')
    c9c.db.execute('UPDATE [作業予定] SET [登録日時]=?', [(NOW - timedelta(minutes=5)).isoformat(sep=' ', timespec='seconds')])
    c9c.db.commit()
    c9c.times('L1', T0, 60)
    c9c.times('L2', T0 + timedelta(minutes=90), 60)
    _o9c, b9c = c9c.expand()
    rec('D9: 入れた時刻より前に始まっていたロットの前の停止も完了し、あいだの時刻（60〜90分）が入る',
        b9c['S1']['state'] == '完了' and act(b9c['S1']).get('endAt') == (T0 + timedelta(minutes=90)).isoformat(timespec='minutes')
        and b9c['S2']['state'] == '予定', (b9c['S1']['state'], act(b9c['S1']), b9c['S2']['state']))

ok = sum(R)
print(f'\n== {ok}/{len(R)} PASS ==')
sys.exit(0 if ok == len(R) else 1)
