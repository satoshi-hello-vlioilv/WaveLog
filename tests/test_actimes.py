#!/usr/bin/env python3
"""test_actimes.py: 測定実績の値の出どころ（利用者の指示・§9.631 ②・Rust の`actuals_read.rs`・§9.794）。

============================================================
利用者の指示
------------------------------------------------------------
「測定データの登録がなくても、作業開始時刻と作業終了時刻の欄は列に出せるようにしてください。現状、入力してあるはずの
 操業データや測定データで打ち込まれたなどがほとんど表示されておらず、すべてを対象にしたいです。」

本物のアプリを一時の置き場に立て（`tests/lib/own_app.py`）、画面と同じ口だけで見る。固定すること:
 1. 操業データの道（`settings.opData.<項目名>`）で記録の値が引ける（前は抜粋の置き場と食い違って必ず空だった）
 2. 記録に作業開始・作業終了が無ければ、その記録が当たった予定の行の実績で補い、出どころを言う（`timeFrom`）
 3. 記録に時刻があれば記録が正（予定の実績で上書きしない）
 4. 補った時刻で現場日を決める（期間で絞れる）
 5. ダッシュボードが数える測定データの写しは、測定実績と同じ行・候補の列（操業データ等）を持つ。
    「幅[mm]」のように`]`のある項目があっても作れる（前は写しごと失敗してダッシュボードの測定データが全部出なかった）
 6. 作業予定が未設定でも、測定実績は記録の時刻だけで出る。作業予定の写しは理由を返す
 7. 記録を足した・勤務体系を直したらすぐ作り直す・変わらなければ作り直さない
行の細部（壊れた記録・片方だけの時刻・期間の境）は凍結した試験表`actuals`が見る。
============================================================
"""
import json
import pathlib
import shutil
import sqlite3
import sys
import tempfile
import urllib.parse

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT), str(ROOT / 'tests' / 'lib')]
from own_app import App  # noqa: E402 パスを通してから読む
from plan_rows import set_flag, set_times  # noqa: E402 パスを通してから読む

R = []
EQ = '実績試験設備'
KEY = {'castingNo': 'C1', 'mfgMaterial': 'M1'}      # 記録と予定は ロット番号・鋳造番号・材質 の3つで当たる


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


def save(app, lot, op=None, work=None, status='完了'):
    """測定記録を1件、本物の書き手から入れる。"""
    payload = {'id': lot, 'status': status, 'basic': {'lotNo': lot, **KEY}, 'settings': {'registeredEquipment': EQ, 'opData': op or {}}, 'workTime': work or {}}
    code, j = app.call('/__core/records/save', {
        'path': str(app.home / 'db' / 'records.sqlite3'), 'id': lot, 'equipment': EQ, 'lotNo': lot, 'status': status, 'codec': 'json-full-v32', 'payload': json.dumps(payload, ensure_ascii=False)})
    assert code == 200, (code, j)


def actuals(app, **q):
    code, j = app.call('/api/measurement/actuals?' + urllib.parse.urlencode(q))
    assert code == 200, (code, j)
    return j


def material(app, kind):
    return app.call('/__core/dashboard/material', {'kind': kind})[1]


tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl-actimes-'))
apps = []
try:
    shared = tmp / 'share' / 'schedule.sqlite3'
    shared.parent.mkdir()
    a = App(tmp / 'pc', {'schedule_share_path': shared, 'pc_name': 'PC-A', 'schedule_owner_enabled': 'off', 'schedule_lock_verify_delay_ms': 0})
    apps.append(a)
    a.mode('edit')
    code, j = a.call('/api/equipment-master', {'name': EQ, 'user_id': 'test'})
    assert code == 200, (code, j)
    for name in ('良品重量', '幅[mm]'):
        code, j = a.call('/api/operation-item-master', {'name': name, 'type': 'number', 'user_id': 'test'})
        assert code == 200, (code, j)
    a.mode('schedule')
    for lot in ('A', 'B'):
        code, j = a.call('/api/schedule/plan/add', {'equipment': EQ, 'kind': '作業', 'lotNo': lot, 'position': 'end', 'castingNo': KEY['castingNo'], 'detail': {'lotNo': lot, **KEY}})
        assert code == 200, (code, j)
    con = sqlite3.connect(shared)
    try:
        ids = {lot: pid for pid, lot in con.execute('SELECT [予定ID],[ロット番号] FROM [作業予定]')}
        set_flag(con, ids['A'], {'at': '2026-03-09T08:00', 'by': 'test'})      # A は「開始」を押した（測定画面の打刻は無い）
        set_times(con, ids['B'], {'startAt': '2026-03-09T08:00:00', 'endAt': '2026-03-09T08:45:00', 'source': '手入力'})
    finally:
        con.close()
    # 記録は予定を入れた後（入れる前に終わった記録は予定の行へ当てない・§9.612）
    save(a, 'A', {'良品重量': 321, 'オペレータ': '山田', '幅[mm]': 50}, status='編集中')
    save(a, 'B', work={'startAt': '2026-03-09T09:05:00', 'endAt': '2026-03-09T09:20:00'})

    j = actuals(a, fields=json.dumps(['settings.opData.良品重量', 'settings.opData.オペレータ', 'settings.opData.無い項目', 'settings.opData.幅[mm]']))
    by = {x['id']: x for x in j['items']}
    rec('1. 操業データの道で記録の値が引ける', by['A']['fields'] == {
        'settings.opData.良品重量': 321, 'settings.opData.オペレータ': '山田', 'settings.opData.無い項目': '', 'settings.opData.幅[mm]': 50}, by['A']['fields'])
    rec('2. 記録に時刻が無ければ予定の実績で補い、出どころを言う', (by['A']['workStart'], by['A']['workEnd']) == ('2026-03-09 08:00:00', '')
        and by['A']['timeFrom'] not in ('', '測定画面'), {k: by['A'].get(k) for k in ('workStart', 'workEnd', 'timeFrom')})
    rec('3. 記録に時刻があれば記録が正（上書きしない）', (by['B']['workStart'], by['B']['workEnd'], by['B']['timeFrom']) ==
        ('2026-03-09T09:05:00', '2026-03-09T09:20:00', '測定画面'), {k: by['B'].get(k) for k in ('workStart', 'workEnd', 'timeFrom')})
    day = actuals(a, **{'from': '2026-03-09', 'to': '2026-03-09', 'equipment': EQ, 'limit': 1})
    rec('4. 補った時刻で現場日を決める（期間で絞れる）・切ったことを言う', by['A']['workDate'] == '2026-03-09' and by['A']['workDateFrom'] == 'start'
        and (day['total'], day['count'], day['truncated']) == (2, 1, True), {k: day.get(k) for k in ('total', 'count', 'truncated')})
    rec('4. 期間の外・ほかの設備は出ない', actuals(a, to='2026-03-08')['total'] == 0 and actuals(a, equipment='ほか')['total'] == 0)

    m = material(a, 'rec')
    con = sqlite3.connect(m['path'])
    con.row_factory = sqlite3.Row
    rows = {r['ロット番号']: dict(r) for r in con.execute(f'SELECT * FROM {dict(m["tables"])[EQ]}')}
    con.close()
    rec('5. 測定データの写しに候補の列が入り、良品重量は操業データから', rows['A']['良品重量'] == 321 and any('操業データ' in k or k == '幅[mm］' for k in rows['A']), list(rows['A']))
    rec('5. `]`のある項目があっても写しを作れる（列の名前は全角の括弧）', rows['A'].get('幅[mm］') == 50, rows['A'].get('幅[mm］'))
    rec('7. 記録が変わらなければ作り直さない', material(a, 'rec')['made'] == m['made'])
    save(a, 'C')
    m2 = material(a, 'rec')
    rec('7. 記録を足したらすぐ作り直す（新しいファイル）', m2['made'] == m['made'] + 1 and m2['path'] != m['path'], (m['made'], m2['made']))
    a.mode('edit')
    code, j = a.call('/api/schedule/shift-pattern-master', {'user_id': 'test', 'name': '日勤だけ', 'equipment': [EQ], 'segments': [{'name': '日勤', 'start': '08:00', 'end': '20:00'}]})
    assert code == 200, (code, j)
    m3 = material(a, 'rec')
    con = sqlite3.connect(m3['path'])
    got = con.execute(f'SELECT [直] FROM {dict(m3["tables"])[EQ]} WHERE [ロット番号]=?', ['B']).fetchone()
    con.close()
    rec('7. 勤務体系を直したら、記録が同じでも新しい直で作り直す', got == ('日勤',) and m3['path'] != m2['path'], got)
    p = material(a, 'plan')
    con = sqlite3.connect(p['path'])
    got = con.execute(f'SELECT [ロット番号],[作業開始],[記録ID] FROM {dict(p["tables"])[EQ]} ORDER BY [ロット番号]').fetchall()
    con.close()
    rec('5. 作業予定の写しは実績の時刻と、当たった記録のIDを持つ（予定を入れる前に終わった B は当たらない）', [(x[0], x[2]) for x in got] == [('A', 'A'), ('B', '')] and got[0][1] == '2026-03-09 08:00:00', got)

    b = App(tmp / 'alone', {'pc_name': 'PC-B'})
    apps.append(b)
    save(b, 'B', work={'startAt': '2026-03-09T09:05:00', 'endAt': '2026-03-09T09:20:00'})
    j = actuals(b)
    rec('6. 作業予定が未設定でも記録の時刻だけで出る', [(x['id'], x['timeFrom']) for x in j['items']] == [('B', '測定画面')], j['items'])
    f = material(b, 'plan').get('fail') or {}
    rec('6. 作業予定の写しは理由を返す', f.get('status') == 404 and '共有先が未設定' in f.get('error', ''), f)
    rec('6. 知らない元は断る', b.call('/__core/dashboard/material', {'kind': 'x'})[0] == 400)
finally:
    for x in apps:
        x.close()
    shutil.rmtree(tmp, ignore_errors=True)
print(f'合計: {sum(R)}/{len(R)} PASS')
sys.exit(0 if all(R) else 1)
