# -*- coding: utf-8 -*-
"""設定系マスタ（稼働カレンダー・勤務体系・換算係数の上書き）の書き手（Rust・§9.751）。

書く口はぜんぶ HTTP（Rust の入口）を通す。固定すること:
 1. 稼働カレンダー: 設備ごとに全置換・区分は曜日／特異日だけ・他の設備の行に触らない
 2. 勤務体系: 体系と区分を1回で保存（区分は全置換）・名称が空／時刻の形／同じ時刻を断る・1桁の時刻は HH:MM へ
 3. 日付補正は日を跨ぐ区分にだけ持つ（跨がなければ 0）・±7 で止める
 4. 設備の割当（0件＝全設備共通）・体系の更新・削除（割当も消える）
 5. 換算係数の上書き: 作る・直す（同じ行）・BASE は水準が空・係数なしで解除・数でない係数は断る
 6. 準備の口（表を作る）が何度呼んでも同じ
"""
import os, sys, json, urllib.request, urllib.error, urllib.parse

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
B = 'http://127.0.0.1:5029'
R = []
def rec(n, ok, d=''):
    R.append(bool(ok)); print(('PASS' if ok else 'FAIL') + ': ' + n + (' -- ' + str(d) if d else ''))

def get(path):
    with urllib.request.urlopen(B + path, timeout=30) as r:
        return json.loads(r.read())

def post(path, body):
    req = urllib.request.Request(B + path, data=json.dumps(body, ensure_ascii=False).encode(), headers={'Content-Type': 'application/json'})
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            return r.getcode(), json.loads(r.read())
    except urllib.error.HTTPError as e:
        try:
            return e.code, json.loads(e.read())
        except Exception:
            return e.code, {}

def has(j, word):
    return word in j.get('error', '')

EQ = '回帰_設定設備'
made_patterns = []
try:
    post('/api/access-mode', {'mode': 'edit'})
    U = {'user_id': 'tests'}

    # ---- 準備の口 ----
    code, j = post('/__core/config/prepare', {})
    code2, j2 = post('/__core/config/prepare', {})
    rec('表の用意は何度呼んでも同じ（ok・移した行は無い）', code == code2 == 200 and j.get('ok') and j2.get('ok') and j2.get('moved') == {}, (j, j2))
    code, j = post('/__core/config/prepare', {'migrate': True})
    rec('共有の予定からの引き継ぎは、写しを Rust が自分で取り直して見る（§9.803）', code == 200 and j.get('migrated') is True, j)

    # ---- 1. 稼働カレンダー ----
    cal = [{'kind': '曜日', 'weekday': 0, 'active': True, 'start': '08:00', 'end': '17:00'},
           {'kind': '曜日', 'weekday': 1, 'active': False, 'start': '', 'end': ''},
           {'kind': '特異日', 'date': '2026-08-15', 'active': False}]
    code, j = post('/api/schedule/calendar', dict(U, equipment=EQ, entries=cal))
    rec('カレンダーを保存できる', code == 200 and j.get('ok') and j.get('equipment') == EQ, j)
    got = get('/api/schedule/calendar?equipment=' + urllib.parse.quote(EQ))['entries']
    rec('3行が読める（曜日・稼働の真偽・特異日の日付）', len(got) == 3 and got[0]['weekday'] == 0 and got[0]['active'] is True
        and any(e['kind'] == '特異日' and e['date'] == '2026-08-15' and e['active'] is False for e in got), got)
    other = post('/api/schedule/calendar', dict(U, equipment=EQ + '2', entries=[{'kind': '曜日', 'weekday': 3, 'active': True, 'start': '09:00', 'end': '18:00'}]))
    code, j = post('/api/schedule/calendar', dict(U, equipment=EQ, entries=cal[:1]))
    got = get('/api/schedule/calendar?equipment=' + urllib.parse.quote(EQ))['entries']
    rec('保存し直すと全置換（1行になる）', len(got) == 1, got)
    rec('ほかの設備の行は触らない', len(get('/api/schedule/calendar?equipment=' + urllib.parse.quote(EQ) + '2')['entries']) == 1)
    code, j = post('/api/schedule/calendar', dict(U, equipment=EQ, entries=[{'kind': '週', 'weekday': 1}]))
    rec('区分が曜日・特異日でなければ断る', code == 400 and has(j, '区分は曜日または特異日'), j)
    rec('断った保存は元の行を壊さない（取引ごと戻る）', len(get('/api/schedule/calendar?equipment=' + urllib.parse.quote(EQ))['entries']) == 1)
    post('/api/schedule/calendar', dict(U, equipment=EQ, entries=[]))
    post('/api/schedule/calendar', dict(U, equipment=EQ + '2', entries=[]))
    rec('空で保存すると消える', get('/api/schedule/calendar?equipment=' + urllib.parse.quote(EQ))['entries'] == [])

    # ---- 2-4. 勤務体系 ----
    segs = [{'name': '1直', 'start': '7:00', 'end': '15:00'},
            {'name': '2直', 'start': '15:00', 'end': '23:00', 'dayOffset': 3},
            {'name': '3直', 'start': '23:00', 'end': '07:00', 'dayOffset': 99}]
    code, j = post('/api/schedule/shift-pattern-master', dict(U, name='回帰_3交代', equipment=[EQ], segments=segs))
    pid = j.get('id'); made_patterns.append(pid)
    rec('体系と区分を1回で保存できる', code == 200 and j.get('created') is True and j.get('savedSegments') == 3 and pid, j)
    def item(i):
        return [x for x in get('/api/schedule/shift-pattern-master?scope=all')['items'] if x['id'] == i][0]
    it = item(pid)
    s = it['segments']
    rec('1桁の時刻は HH:MM へそろう', s[0]['start'] == '07:00', s[0])
    rec('跨がない区分の日付補正は 0（値を持たせない）', s[0]['dayOffset'] == 0 and s[1]['dayOffset'] == 0 and not s[1]['crossesMidnight'], s[:2])
    rec('跨ぐ区分は ±7 で止める', s[2]['crossesMidnight'] and s[2]['dayOffset'] == 7, s[2])
    code, j = post('/api/schedule/shift-pattern-master', dict(U, name='回帰_現場歴', equipment=[], segments=[
        {'name': '夜勤', 'start': '23:00', 'end': '7:00'}, {'name': '準夜', 'start': '19:00', 'end': '3:00', 'dayOffset': 0}]))
    pid2 = j.get('id'); made_patterns.append(pid2)
    s2 = {x['name']: x for x in item(pid2)['segments']}
    rec('日を跨ぐ区分の既定は -1（送らなければ）・明示した 0 は残る', s2['夜勤']['dayOffset'] == -1 and s2['準夜']['dayOffset'] == 0, s2)
    rec('時刻は HH:MM へそろえて返す', s2['夜勤']['end'] == '07:00' and s2['夜勤']['crossesMidnight'] is True, s2['夜勤'])
    rec('設備の割当が付く', it['equipment'] == [EQ] and it['equipmentText'] == EQ, it)
    code, j = post('/api/schedule/shift-pattern-master', dict(U, id=pid, name='回帰_3交代改', equipment=[], segments=[{'name': '日勤', 'start': '08:15', 'end': '17:05'}]))
    it = item(pid)
    rec('更新で名前・区分が入れ替わる（全置換）', code == 200 and j.get('created') is False and it['name'] == '回帰_3交代改' and [x['name'] for x in it['segments']] == ['日勤'], it)
    rec('割当が空なら全設備共通', it['equipment'] == [] and it['equipmentText'] == '全設備共通', it)
    code, j = post('/api/schedule/shift-pattern-master', dict(U, id=pid, name='回帰_3交代改', equipment=[], segments=[{'name': '日勤', 'start': '08:15', 'end': '17:05'}, {'name': '', 'start': '1:00', 'end': '2:00'}]))
    rec('区分の名称が空なら断る', code == 400 and has(j, '勤務区分の名称'), j)
    code, j = post('/api/schedule/shift-pattern-master', dict(U, id=pid, name='x', segments=[{'name': 'a', 'start': '25:00', 'end': '02:00'}]))
    rec('時刻の形が違えば断る', code == 400 and has(j, 'HH:MM'), j)
    code, j = post('/api/schedule/shift-pattern-master', dict(U, id=pid, name='x', segments=[{'name': 'a', 'start': '08:00', 'end': '08:00'}]))
    rec('開始と終了が同じなら断る', code == 400 and has(j, '同じ'), j)
    rec('断った保存は元の区分を壊さない', [x['name'] for x in item(pid)['segments']] == ['日勤'])
    code, j = post('/api/schedule/shift-pattern-master', dict(U, name='  ', segments=[]))
    rec('体系の名称が空なら断る', code == 400 and has(j, '勤務体系の名称'), j)
    code, j = post('/api/schedule/shift-pattern-master', dict(U, id=99999999, name='x'))
    rec('無い体系の更新は断る', code == 400 and has(j, '見つかりません'), j)
    code, j = post('/api/schedule/shift-pattern-master', dict(U, name='x', segments='abc'))
    rec('区分の指定が配列でなければ断る', code == 400 and has(j, '不正'), j)
    code, j = post('/api/schedule/shift-pattern-master', dict(U, id=pid, name='回帰_3交代改', equipment=[EQ]))
    rec('区分を送らない更新は区分に触らない', code == 200 and j.get('savedSegments') is None and [x['name'] for x in item(pid)['segments']] == ['日勤'], j)
    code, j = post('/api/schedule/shift-pattern-master/delete', dict(U))
    rec('削除はIDが要る', code == 400, j)
    code, j = post('/api/schedule/shift-pattern-master/delete', dict(U, id=pid))
    rec('消せる（一覧から外れる）', code == 200 and pid not in [x['id'] for x in get('/api/schedule/shift-pattern-master?scope=all')['items']], j)

    # ---- 読む口（§9.781）: 7本とも答え、読めない番号は断る ----
    for path, key in (('calendar', 'entries'), ('stop-category-master', 'items'), ('stop-reason-master', 'items'), ('stop-sub-master', 'items'),
                      ('stop-minutes-master', 'items'), ('row-style-master', 'items'), ('shift-pattern-master', 'items')):
        j = get('/api/schedule/' + path)
        rec('読む口が答える: ' + path, j.get('ok') is True and j.get('configured') is True and j.get('stale') is False and isinstance(j.get(key), list), list(j))
    try:
        get('/api/schedule/stop-sub-master?stopReasonId=abc'); bad = 200
    except urllib.error.HTTPError as e:
        bad = e.code
    rec('読めない停止理由IDは400で断る', bad == 400, bad)

    # ---- 5. 換算係数の上書き ----
    from backend.repositories import schedule_repo as sr
    def rows():
        # 効いている行（上書きID・設備・因子・水準・係数）
        mc = sr.config_master_conn()
        try:
            return mc.cursor().execute('SELECT [上書きID],[設備名],[因子],[水準],[係数] FROM [負荷率上書きマスタ] '
                                       'WHERE [設備名]=? AND ([有効] IS NULL OR [有効]<>0) ORDER BY [因子],[水準]', [EQ]).fetchall()
        finally:
            mc.close()
    O = '/api/schedule/load-factors/override'
    code, j = post(O, dict(U, equipment=EQ, factor='thickness', level='厚い', coefficient=1.25, reason='試し'))
    oid = j.get('id')
    rec('上書きを作れる', code == 200 and j.get('created') is True and oid, j)
    code, j = post(O, dict(U, equipment=EQ, factor='thickness', level='厚い', coefficient=1.5))
    rec('同じ(設備,因子,水準)は同じ行を直す', code == 200 and j.get('created') is False and j.get('id') == oid and rows()[0][4] == 1.5, j)
    code, j = post(O, dict(U, equipment=EQ, factor='BASE', level='無視される', coefficient=30))
    base = [r for r in rows() if r[2] == 'BASE']
    rec('BASE の水準は空に固定', code == 200 and base and base[0][3] == '', base)
    code, j = post(O, dict(U, equipment=EQ, factor='thickness', level='厚い', coefficient='あ'))
    rec('数でない係数は断る', code == 400 and has(j, 'float'), j)
    code, j = post(O, dict(U, equipment=EQ, factor='', coefficient=1))
    rec('因子が無ければ断る', code == 400 and has(j, '因子'), j)
    code, j = post(O, dict(U, equipment=EQ, factor='thickness', level='厚い'))
    rec('係数を送らなければ解除', code == 200 and j.get('cleared') is True and not [r for r in rows() if r[2] == 'thickness'], j)
    code, j = post(O, dict(U, equipment=EQ, factor='thickness', level='厚い'))
    rec('解除する行が無ければ断る', code == 400 and has(j, '見つかりません'), j)
    post(O, dict(U, equipment=EQ, factor='BASE'))
    rec('後片付け（BASE も解除）', rows() == [])
finally:
    for i in made_patterns:
        if i:
            try: post('/api/schedule/shift-pattern-master/delete', {'id': i})
            except Exception: pass

print('\n== %d/%d PASS ==' % (sum(1 for x in R if x), len(R)))
sys.exit(0 if all(R) else 1)
