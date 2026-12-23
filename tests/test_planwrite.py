#!/usr/bin/env python3
"""test_planwrite.py: 予定を書く口（`POST /api/schedule/plan/*` の7本）と運用モードの切り替え（§9.792）

**本物のアプリを1台**、一時の置き場で立てて、画面が使う口だけで確かめる（Python は起こさない）。固定すること:

 1. 追加・更新・削除・並べ替えが、書いた直後の読みに出る。答えに書いたあとの改訂番号が付く
 2. 同じ操作（`opId`）は2回入れない。同時に書いても、全部通って並びが重ならない
 3. 断ったら1行も書かず、改訂番号も進めない。まとめ書込は1件の失敗をその1件に留める（途中まで書いた分も残さない）
 4. 並びの食い違いは 409（いまの並びつき）・ほかの PC の錠は 423（誰が・何秒後）
 5. 編集モードの端末が触れるのは、持っている設備の並べ替えと実際の時刻だけ
 6. 厳密モード: 開始できるのは一番上だけ・上の設備停止に時刻が入る・2回目は書き直さない。運用モードは語彙の外を断る
 7. 行の「開始」「終了」で、次の設備停止も始まる
"""
import concurrent.futures
import json
import pathlib
import shutil
import sys
import tempfile
import urllib.parse

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT), str(ROOT / 'tests' / 'lib')]
from own_app import App  # noqa: E402 パスを通してから読む

R = []
EQ, EQ2 = '予定書込設備', '予定書込の別設備'
P = '/api/schedule/plan/'


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS: ' if ok else 'FAIL: ') + name + ((' -- ' + str(detail)[:500]) if detail else ''))


def do(door, **body):
    return a.call(P + door, body)


def plan(eq=EQ):
    code, j = a.call('/api/schedule/plan?equipment=' + urllib.parse.quote(eq))
    return j if code == 200 else {'entries': [], 'error': (code, j)}


def rows(eq=EQ):
    return plan(eq)['entries']


def row(pid, eq=EQ):
    return next((e for e in rows(eq) if e['id'] == pid), {})


def lot(name, eq=EQ, **more):
    d = {'lotNo': name, 'castingNo': 'C' + name, 'mfgMaterial': 'A5052'}
    code, j = do('add', equipment=eq, kind='作業', lotNo=name, castingNo='C' + name, detail=d, estimateMinutes=30, **more)
    return j.get('id') or (code, j)


def revision():
    return a.call('/api/schedule/sync-status')[1]['revision']


def times(e):
    x = e.get('actual') or {}
    return bool(x.get('startAt')), bool(x.get('endAt'))


tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl-planwrite-'))
share = tmp / 'share'
a = None
try:
    share.mkdir()
    a = App(tmp / 'a', {'schedule_share_path': share / 'schedule.sqlite3', 'pc_name': 'PC-A', 'schedule_owner_enabled': 'off',
                        'schedule_lock_verify_delay_ms': 0, 'schedule_watch_pause_sec': 0})
    a.mode('edit')
    login = a.call('/api/schedule/sessions')[1]['me']['loginId']
    for eq in (EQ, EQ2):
        a.call('/api/equipment-master', {'name': eq})
    code, stop = a.call('/api/schedule/stop-reason-master', {'equipment': EQ, 'category': '段取り', 'name': '刃組待ち', 'standardMinutes': 20})
    stop_id = stop.get('id') or stop.get('stopReasonId')
    rec('下ごしらえ: 設備と停止内容を登録できる', code == 200 and stop_id, (code, stop))
    a.mode('schedule')

    # ---- 1) ----
    code, j = do('add', equipment=EQ, kind='作業', lotNo='L1', castingNo='CL1', detail={'lotNo': 'L1', 'castingNo': 'CL1', 'mfgMaterial': 'A5052'},
                 estimateMinutes=30, opId='op-1', children=[{'lotNo': 'L1-1'}, {'lotNo': ''}, {'lotNo': 'L1-2'}], user_id='u1')
    l1 = j.get('id')
    rec('追加が、書いた直後の読みに出る（答えに改訂番号）', code == 200 and row(l1).get('lotNo') == 'L1' and j['revision'] == revision() == 1, (code, j))
    kids = [e['lotNo'] for e in rows() if e.get('parentId') == l1]
    rec('子ロットはロット番号のある物だけ、親にぶら下がる', kids == ['L1-1', 'L1-2'], kids)
    code, j = do('add', equipment=EQ, kind='設備停止', stopReasonId=stop_id, estimateMinutes='')
    s1 = j.get('id')
    rec('設備停止は名称の写しを持つ（見積の空欄は標準の分）', code == 200 and row(s1).get('title') == '刃組待ち', (code, j, row(s1).get('title')))
    l2, l3 = lot('L2'), lot('L3')
    code, j = do('update', id=l3, estimateMinutes=45, remark='急ぎ', detail={'出荷日': '2026-12-25'})
    e = row(l3)
    rec('更新: 見積・備考と、明細へ重ねた値', code == 200 and e['estimateMinutes'] == 45 and e['remark'] == '急ぎ' and e['detail']['出荷日'] == '2026-12-25'
        and e['detail']['lotNo'] == 'L3', (code, j, e.get('detail')))
    code, j = do('reorder', equipment=EQ, orderedIds=[l3, l1, s1, l2], baseOrderedIds=[l1, s1, l2, l3])
    got = [e['id'] for e in rows() if not e.get('parentId')]
    rec('並べ替えが出る', code == 200 and j['reordered'] == 4 and got == [l3, l1, s1, l2], (code, j, got))
    code, j = do('delete', id=l3)
    rec('外せる', code == 200 and not row(l3) and row(l2), (code, j))
    code, j = do('add', equipment=EQ, kind='枠', detail={'date': '2099-01-05', 'shift': '1直'}, position='end')
    f1 = j.get('id')
    code, j = do('update', id=f1, frame={'date': '2099-01-06'})
    rec('枠の行き先を直せる', code == 200 and row(f1)['detail']['frameDate'] == '2099-01-06', (code, j))
    do('delete', id=f1)

    # ---- 2) ----
    code, j = do('add', equipment=EQ, kind='作業', lotNo='L1', opId='op-1')
    rec('同じ操作を送り直しても増えず、同じ予定を答える', code == 200 and j['id'] == l1 and sum(e['lotNo'] == 'L1' for e in rows()) == 1, (code, j))
    with concurrent.futures.ThreadPoolExecutor(8) as ex:
        got = list(ex.map(lambda i: do('add', equipment=EQ2, kind='コメント', title=f'同時{i}'), range(8)))
    order = [e['order'] for e in rows(EQ2)]
    rec('同時に書いても、全部通って並びが重ならない', [c for c, _ in got] == [200] * 8 and len(set(order)) == 8, (got[:2], order))

    # ---- 3) ----
    rev, n = revision(), len(rows())
    bad = {
        '設備なし': do('add', kind='作業'), '種別ちがい': do('add', equipment=EQ, kind='何か'), '停止理由なし': do('add', equipment=EQ, kind='設備停止'),
        '無い予定の更新': do('update', id=99999, remark='x'), '中身の無い更新': do('update', id=l1), '予定でない番号': do('delete', id='unplanned:1'),
        '無い内訳': do('update', id=s1, stopSubId=777), '作業に内訳': do('update', id=l1, stopSubId=''), '空のまとめ': do('batch', ops=[]),
        '多すぎるまとめ': do('batch', ops=[{'op': 'delete', 'id': 1}] * 201), '読めない時刻': do('update', id=l1, actualStart='きのう'),
        '数でない見積': do('add', equipment=EQ, kind='作業', estimateMinutes='30分'), '数でない見積へ更新': do('update', id=l1, estimateMinutes='x'),
    }
    rec('断りは全部 400 と理由', all(c == 400 and j.get('error') for c, j in bad.values()), {k: v for k, v in bad.items()})
    rec('断ったら1行も書かず、改訂番号も進めない', (revision(), len(rows())) == (rev, n), (rev, revision(), n, len(rows())))
    code, j = do('batch', ops=[{'op': 'update', 'id': l2, 'remark': '一'}, {'op': 'update', 'id': l1, 'remark': '残らない', 'stopSubId': ''}, {'op': 'なに'},
                               {'op': 'add', 'equipment': EQ, 'kind': 'コメント', 'title': '申し送り'}])
    memo = j['results'][3].get('id')
    rec('まとめ書込は、1件の失敗をその1件に留める（送った順の答え）', code == 200 and [r['ok'] for r in j['results']] == [True, False, False, True]
        and row(l2)['remark'] == '一' and row(memo)['title'] == '申し送り' and revision() == rev + 1, (code, j))
    rec('失敗した1件が途中まで書いた分も残さない', (row(l1).get('remark') or '') == '', row(l1).get('remark'))
    do('delete', id=memo)

    # ---- 4) ----
    now_ids = [e['id'] for e in rows() if not e.get('parentId')]
    code, j = do('reorder', equipment=EQ, orderedIds=now_ids[::-1], baseOrderedIds=[now_ids[1], now_ids[0], *now_ids[2:]])
    rec('ほかの端末が先に並べ替えていたら 409（いまの並びつき）', code == 409 and j['code'] == 'reorderStale' and j['currentIds'] == now_ids and 'ほかの端末が先に' in j['error'], (code, j))
    lockfile = share / 'schedule.lock.json'
    lockfile.write_text(json.dumps({'token': 't', 'holder_login': '別の人', 'holder_pc': 'PC-Z', 'acquired_at': '2026-01-01T00:00:00', 'expires_at': '2099-01-01T00:00:00'}), encoding='utf-8')
    code, j = do('add', equipment=EQ, kind='コメント', title='錠')
    rec('ほかの PC が書いている最中は 423（誰が・何秒後にもう一度）', code == 423 and j['lockedBy'] == {'loginId': '別の人', 'pcName': 'PC-Z'} and j['retryAfterSec'] > 0
        and lockfile.exists(), (code, j))
    lockfile.unlink()

    # ---- 5) ----
    a.mode('edit')
    ids = [e['id'] for e in rows() if not e.get('parentId')]
    code, j = do('reorder', equipment=EQ, orderedIds=ids)
    rec('編集モード: 現場段取りの無い端末は並べ替えられない', code == 403 and '現場段取り' in j['error'], (code, j))
    rec('編集モード: 追加・削除・まとめ書込は断る', [do('add', equipment=EQ, kind='コメント')[0], do('delete', id=l1)[0], do('batch', ops=[{'op': 'delete', 'id': l1}])[0]] == [403] * 3)
    code, j = do('update', id=l1, actualStart='2026-12-01T08:00')
    rec('編集モード: 権限の無い端末は実際の時刻も入れられない（理由つき）', code == 403 and '現場段取り' in j['error'], (code, j))
    a.call('/api/access-permission-master', {'loginId': login, 'pcName': 'PC-A', 'canEdit': '編集可', 'canSchedule': '不可', 'canFieldReorder': '可', 'fieldReorderEquipment': EQ})
    a.call('/__core/access/set', {'mode': 'edit', 'flags': {'canEdit': True, 'canSchedule': False, 'canFieldReorder': True, 'fieldReorderEquipment': EQ}})
    code, j = do('reorder', equipment=EQ, orderedIds=ids[::-1])
    rec('編集モード: 現場段取りを持つ設備は並べ替えられる', code == 200 and [e['id'] for e in rows() if not e.get('parentId')] == ids[::-1], (code, j))
    do('reorder', equipment=EQ, orderedIds=ids)
    code, j = do('reorder', equipment=EQ2, orderedIds=[1])
    rec('編集モード: 持っていない設備は断る', code == 403 and 'この設備の現場段取り' in j['error'], (code, j))
    code, j = do('update', id=l1, remark='x', actualStart='2026-12-01T08:00')
    rec('編集モード: 時刻と一緒でも、予定そのものは直せない', code == 403 and '実際の時刻だけ' in j['error'], (code, j))

    # ---- 6) 運用モードと厳密モードの開始 ----
    code, j = a.call('/api/schedule/run-mode', {'equipment': EQ2, 'mode': 'strict'})
    rec('運用モード: 並べ替えられない設備は切り替えられない（理由つき）', code == 403 and '運用モードを切り替えられません' in j['error'], (code, j))
    a.mode('schedule')
    said = [a.call('/api/schedule/run-mode', x) for x in ({'mode': 'strict'}, {'equipment': EQ, 'mode': '厳しい'}, {'equipment': '無い設備', 'mode': 'strict'})]
    rec('運用モード: 設備なし・語彙の外・知らない設備は 400', [c for c, _ in said] == [400] * 3, said)
    s2 = do('add', equipment=EQ, kind='設備停止', stopReasonId=stop_id, position=f'before:{l2}')[1].get('id')
    a.mode('edit')
    code, j = do('start', equipment=EQ, lotNo='L2', castingNo='CL2', mfgMaterial='A5052')
    rec('通常モードの設備では、開始の口は何も書かない', (code, j) == (200, {'ok': True, 'strict': False}), (code, j))
    code, j = a.call('/api/schedule/run-mode', {'equipment': EQ, 'mode': 'strict'})
    rec('運用モード: 持っている設備は編集モードからも切り替えられ、予定の応答に出る', code == 200 and j['runMode'] == 'strict' and j['updated'] == 1 and plan()['runMode'] == 'strict', (code, j))
    rev = revision()
    code, j = do('start', equipment=EQ, lotNo='L2', castingNo='CL2', mfgMaterial='A5052')
    rec('一番上でないロットは 409（理由の種類と一番上のロット）', code == 409 and j['code'] == 'notTop' and j['top']['id'] == l1 and j['strict'] is True, (code, j))
    code, j = do('start', equipment=EQ, lotNo='無いロット', castingNo='C', mfgMaterial='A')
    rec('予定に無いロットは 409（予定へ入れてから）', code == 409 and j['code'] == 'notPlanned' and revision() == rev, (code, j))
    code, j = do('start', equipment=EQ, lotNo=' Ｌ１ ', castingNo='CL1', mfgMaterial='A5052')
    rec('一番上のロットは開始でき、印が残る（全角・空白のゆれも同じロット）', code == 200 and j['id'] == l1 and row(l1)['startFlag']['at'] == j['startAt']
        and row(l1)['startFlag']['pc'] == 'PC-A', (code, j))
    rev = revision()
    code, j = do('start', equipment=EQ, id=l1)
    rec('もう一度開始しても書き直さない', code == 200 and j['already'] is True and revision() == rev, (code, j))
    code, j = do('start', equipment=EQ, id=l2)
    rec('作業中のロットがあるあいだは、次を始めない（理由は「作業中」）', code == 409 and j['code'] == 'busy', (code, j))

    # ---- 7) 行の「開始」「終了」 ----
    code, j = do('progress', equipment=EQ, id=l1, action='end')
    rec('終了を押すと実際の時刻が入り、次の設備停止が始まる', code == 200 and (j.get('next') or {}).get('id') == s1 and times(row(l1)) == (True, True)
        and row(s1).get('startFlag'), (code, j))
    code, j = do('progress', equipment=EQ, id=l1, action='end')
    rec('済んだ行の終了は断る（理由つき）', code == 400 and j['error'], (code, j))
    code, j = do('start', equipment=EQ, id=l2)
    rec('次のロットを開始すると、上の設備停止に時刻が入る（残らない）', code == 200 and [s['id'] for s in j['stops']] == [s2]
        and times(row(s1)) == times(row(s2)) == (True, True), (code, j))
    code, j = do('progress', equipment=EQ2, id=l2, action='end')
    rec('持っていない設備の行は、開始も終了も押せない', code == 403, (code, j))
    a.mode('schedule')
    code, j = do('update', id=l1, actualStart='2026-12-01T08:00', actualEnd='2026-12-01T07:00')
    rec('終わりが始まりより前の時刻は断る', code == 400 and j['error'], (code, j))
    code, j = do('update', id=l1, actualStart='2026-12-01T08:00', actualEnd='2026-12-01T09:30')
    m = (row(l1).get('actual') or {})
    rec('実際の時刻を人が直せる', code == 200 and m.get('startAt', '')[:16] == '2026-12-01T08:00' and m.get('endAt', '')[:16] == '2026-12-01T09:30', (code, m))
    a.mode('view')
    rec('閲覧モードでは何も書けない', {do(x, equipment=EQ, id=l1)[0] for x in ('add', 'update', 'delete', 'reorder', 'batch', 'start', 'progress')} == {403})

    # ---- 共有が無い・読めない ----
    a.close()
    a = App(tmp / 'alone', {'pc_name': 'PC-A'})
    a.mode('schedule')
    code, j = do('add', equipment=EQ, kind='コメント', title='x')
    rec('共有が未設定なら 400（設定の名前を言う）', code == 400 and 'schedule_share_path' in j['error'], (code, j))
finally:
    if a:
        a.close()
    shutil.rmtree(tmp, ignore_errors=True)

print(f'\n{sum(R)}/{len(R)} PASS')
sys.exit(0 if all(R) else 1)
