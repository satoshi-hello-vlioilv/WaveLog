#!/usr/bin/env python3
"""test_actualmatch.py: 仕掛から消えたロットを「実績」で突き合わせる（§9.364）。

============================================================
利用者の指示
------------------------------------------------------------
「作業スケジュール表に組んだロットが、仕掛データから消えた場合は、作業完了
 または作業開始したものとして扱いたいです。…「仕掛」「品質」に続いて
 「実績」というジャンルを1つ追加します。このデータが設定ある場合、仕掛
 データから消えたロットを「実績」から「ロット番号」と「鋳造番号」と
 「前工程実績_作業終了_日付」の組み合わせで検索し、対象のロットがHITした
 場合、作業完了とし、スケジュールデータにHITした実績データを保存して実績
 データが今度更新されてなくなっても保持できるようにしてください。この
 キーの組み合わせは後から変更できるようにしてほしいです。」

ここで固定すること:
 1. 役割「実績」が語彙にあり、データソース1件に付けられる
 2. 突合キーは**後から変えられる**（既定はロット番号／鋳造番号／
    前工程実績_作業終了_日付。空欄は既定に戻る）
 3. **仕掛に在る**ロットは今までどおり「予定」のまま
 4. **仕掛から消えて実績にHIT** → 完了。HITした実績の行が付く
 5. **仕掛から消えて実績に無い** → 完了（§9.514で改めた・利用者の指示「仕掛からなくなった
    ものは基本的に作業完了している」。§9.364の「着手」は撤回）。時刻は「未登録」と名乗る
 6. HITした実績は**予定へ保存**され、実績データが消えても残る
 7. 判定できないときは**状態を1つも動かさない**（分からないことを
    分かったことにしない）
 8. **時刻の登録**（§9.514）: 仕掛落ちのロットと、後ろの作業が始まった設備停止は
    完了側へ移り「時刻未登録」。開始だけ（見積で終わる）／開始と終了を登録でき、
    登録すると完了が確定して段「履歴」にも時刻つきで出る。履歴から直せる

**材料は自分で用意する**（§9.351）——検証用の実績DB
（`db/test_fixture/sikalotact_test.sqlite3`）は仕掛に**居ない**ロットを
3件だけ持つ。予定は自分で足して、自分で消す。
============================================================
"""
import json
import os
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

import os as _os; _os.environ.setdefault('WAVELOG_CORE_URL','http://127.0.0.1:5029')   # 共有の予定の取り直しは Rust の口（網が立てる入口・§9.726）
# noqa: E402 は「ROOT を sys.path へ入れてから import する」ため（ほかの網と同じ作法）。
import apppath  # noqa: F401 `program/` を探索先へ（§9.404）
import app as flask_app                                    # noqa: E402 パスを通してから読む
from backend import db_access, actual_match, schedule_sync, schedule_calc as sc  # noqa: E402 パスを通してから読む
from backend.repositories import schedule_repo as sr       # noqa: E402 パスを通してから読む

R = []


def joins_now():
    """登録した結合（Rust の口・§9.786）。"""
    import urllib.request
    with urllib.request.urlopen(_os.environ['WAVELOG_CORE_URL'] + '/api/query-join-master', timeout=60) as f:
        return json.loads(f.read().decode('utf-8')).get('items') or []



def rec(name, ok, detail=''):
    R.append(ok)
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + detail) if detail else ''))


client = flask_app.app.test_client()


class _Reply:
    def __init__(self, status, body):
        self.status_code, self._body = status, body

    def get_json(self):
        return self._body


def plan_get(path):
    """Rust の入口が答える読み出し（予定の応答＝§9.735・設備停止のマスタ＝§9.781・過去履歴＝§9.784。Python の側の同じルートは消した）。"""
    import urllib.error, urllib.parse, urllib.request
    try:
        with urllib.request.urlopen(os.environ['WAVELOG_CORE_URL'] + urllib.parse.quote(path, safe='/?=&'), timeout=60) as f:
            return _Reply(f.status, json.loads(f.read().decode('utf-8')))
    except urllib.error.HTTPError as e:
        return _Reply(e.code, json.loads(e.read().decode('utf-8') or '{}'))
EQ = 'テスト設備A'
TAG = 'AM' + str(os.getpid())
made = []
mine = {}


def add_plan(lot, casting, end_date):
    """予定を1件足す。**明細（仕掛行の写し）に突合キーの値を入れる**——
    実運用でも投入時の写しがそのまま鍵になる。

    **予定を足せるのはスケジュールモードだけ**（`_check_session`の関所）。
    editモードのまま呼ぶと403で1件も入らないのに、フィクスチャに元から
    ある同じロットの予定を拾って**通ってしまう**（実際に踏んだ）。
    ここでIDを控え、以降は**自分が足した行だけ**を見る。"""
    r = client.post('/api/schedule/plan/add', json={
        'equipment': EQ, 'kind': '作業', 'lotNo': lot, 'castingNo': casting,
        'title': TAG + lot,
        'detail': {'ロット番号': lot, '鋳造番号': casting,
                   '前工程実績_作業終了_日付': end_date},
        'user_id': 'tests'})
    j = r.get_json() or {}
    if j.get('id'):
        made.append(j['id'])
        mine[lot] = j['id']
    else:
        print('  [add] %s: %s %s' % (lot, r.status_code, j))
    return j


def mode(m):
    client.post('/api/access-mode', json={'mode': m})


def entries():
    r = plan_get('/api/schedule/plan?equipment=' + EQ)
    return (r.get_json() or {}).get('entries') or []


def find(lot):
    """**自分が足した行だけ**を引く。ロット番号で引くと、フィクスチャに
    元からある同じロットの予定に当たる。"""
    pid = mine.get(lot)
    if pid is None:
        return None
    for e in entries():
        if str(e.get('id')) == str(pid):
            return e
    return None


def cleanup():
    try:
        client.post('/api/access-mode', json={'mode': 'schedule'})
    except Exception as e:
        print('  [cleanup] モードを戻せない:', e)
    for pid in made:
        try:
            client.post('/api/schedule/plan/delete', json={'id': pid, 'equipment': EQ,
                                                           'user_id': 'tests'})
        except Exception as e:
            print('  [cleanup]', e)
    # **モードは必ず戻す**（同じ群の後続は編集モードで走る）。
    try:
        client.post('/api/access-mode', json={'mode': 'edit'})
    except Exception as e:
        print('  [cleanup] editへ戻せない:', e)


def main():
    # **予定を足せるのはスケジュールモードだけ**（`_check_session`）。
    # 最後に必ず edit へ戻す（後続の網は編集モードで走る・§9.121）。
    client.post('/api/access-mode', json={'mode': 'schedule'})

    # ---- 1) 役割「実績」が語彙にある ----
    got = (client.get('/api/data-source-master').get_json() or {})
    purposes = got.get('purposes') or []
    rec('役割の語彙に「実績」がある', '実績' in purposes, '/'.join(purposes))
    # 突合キーの欄は**データ接続から消した**（§9.367、利用者の指示「データ接続部
    # にはなくてもよい」）。設定はマスタ管理 > クエリ結合の1行が持つ。
    rec('データ接続は突合キーを画面へ返さない（§9.367）',
        'matchKeyDefaults' not in got and not any('matchKeyList' in x
                                                  for x in (got.get('items') or [])),
        str(sorted(k for k in got if 'matchKey' in k)))
    act = [x for x in (got.get('items') or []) if x.get('purpose') == '実績']
    rec('検証用フィクスチャに役割「実績」の行がある', len(act) == 1,
        str([x.get('key') for x in act]))

    # ---- 2) 突合キーは後から変えられる ----
    rec('既定の突合キーが効いている',
        db_access.actual_match_keys() == ['ロット番号', '鋳造番号', '前工程実績_作業終了_日付'],
        str(db_access.actual_match_keys()))
    rec('読点区切りでも読める（手で直した行を捨てない）',
        db_access.parse_match_keys('ロット番号, 鋳造番号') == ['ロット番号', '鋳造番号'])
    rec('空欄は既定へ戻る',
        db_access.parse_match_keys('') == list(db_access.DEFAULT_ACTUAL_MATCH_KEYS))
    rec('読めない値は既定へ倒す（黙って壊れない）',
        db_access.parse_match_keys('[こわれた') == list(db_access.DEFAULT_ACTUAL_MATCH_KEYS))

    # 突合の設定は**定義ごと**に答える（§9.365）。旧い突合キーは一度きりの
    # 移行で`クエリ結合マスタ`の普通の1行になっている（§9.367）ので、
    # **保存されていない「既定の1件」は無い**。
    d = actual_match.describe()
    one = (d.get('definitions') or [{}])[0]
    rec('突合の設定を「定義ごと」に答える（保存された行が名乗っている）',
        d['configured'] and len(d['definitions']) == 1 and not one.get('builtin')
        and bool(one.get('id')),
        json.dumps({'n': len(d.get('definitions') or []),
                    'id': one.get('id'), 'name': one.get('name')}, ensure_ascii=False))
    rec('仕掛と実績を実際に読めている',
        d['ready'] and one.get('actualRows', 0) >= 3 and not one.get('actualError'),
        json.dumps({k: one.get(k) for k in ('workRows', 'actualRows', 'workColumns',
                                            'actualColumns', 'actualError')},
                   ensure_ascii=False))
    # **仕掛には無い列がある**（実測: 仕掛は前工程実績_作業終了_日付を持たない）。
    # 在席の判定は「仕掛にも実在する列だけ」で行う、が要件。
    rec('仕掛の在席は「仕掛にも実在する列だけ」で見る',
        one.get('workColumns') == ['ロット番号', '鋳造番号']
        and one.get('actualColumns') == ['ロット番号', '鋳造番号', '前工程実績_作業終了_日付'],
        str(one.get('workColumns')) + ' / ' + str(one.get('actualColumns')))
    # 移行した行も、利用者が名指しした列（§9.364の原文）を完了日時に使う。
    rec('移行した行は「前工程実績_作業終了_日付」を完了日時に使う',
        one.get('finishColumn') == '前工程実績_作業終了_日付',
        str(one.get('finishColumn')))

    # ---- 3) 仕掛に在るロットは動かさない ----
    with db_access.connect(db_access.cfg('SIKALOTNOW')['path'], True) as c:
        alive = c.execute('SELECT [ロット番号],[鋳造番号] FROM [仕掛] '
                          'WHERE [ロット番号]<>"" LIMIT 1').fetchone()
    if not alive:
        rec('仕掛に1件はロットがある（この網の前提）', False, '0件')
        return
    add_plan(str(alive[0]), str(alive[1] or ''), '2026-09-01')
    e = find(str(alive[0]))
    rec('仕掛に在るロットは「予定」のまま',
        bool(e) and e['state'] == '予定' and e.get('missingFromWork') is False,
        json.dumps({'state': e and e.get('state'),
                    'missing': e and e.get('missingFromWork')}, ensure_ascii=False))

    # ---- 4) 消えて実績にHIT → 完了 ----
    add_plan('ACT0001', 'C9001', '2026-09-01')
    hit = find('ACT0001')
    rec('仕掛から消えて実績にHITしたら「完了」',
        bool(hit) and hit['state'] == '完了' and hit.get('missingFromWork') is True
        and bool(hit.get('actualSource')),
        json.dumps({'state': hit and hit.get('state'),
                    'actual': (hit or {}).get('actualSource'),
                    'reason': (hit or {}).get('missingReason')}, ensure_ascii=False)[:220])
    src = (hit or {}).get('actualSource') or {}
    rec('HITした実績の中身がそのまま付く（列を選り好みしない）',
        src.get('前工程実績_設備名') == '前工程1号' and src.get('前工程実績_数量') == 120,
        json.dumps(src, ensure_ascii=False)[:160])
    # 完了時刻(§9.365)。**さかのぼりで隠せるのはここに時刻が入った行だけ**。
    rec('完了日時が「指定した列」から入る',
        str((hit or {}).get('finishedAt') or '').startswith('2026-09-01'),
        str((hit or {}).get('finishedAt')))

    # ---- 5) 消えて実績に無い → 完了（§9.514で改めた。§9.364・§9.462の「着手」は撤回） ----
    add_plan(TAG + 'GONE', 'C0000', '2026-09-09')
    gone = find(TAG + 'GONE')
    rec('仕掛から消えて実績にも無ければ「完了」（仕掛から無くなった＝作業は終わっている）',
        bool(gone) and gone['state'] == '完了' and gone.get('missingFromWork') is True
        and not gone.get('actualSource'),
        json.dumps({'state': gone and gone.get('state'),
                    'reason': (gone or {}).get('missingReason')}, ensure_ascii=False)[:200])
    rec('時刻が分からないことを名乗る（時刻未登録・理由つき）',
        bool(gone) and gone.get('timesNeeded') is True and '仕掛' in str(gone.get('doneReason') or ''),
        json.dumps({k: (gone or {}).get(k) for k in ('timesNeeded', 'doneReason')}, ensure_ascii=False))
    rec('完了側の行は後ろの予定を押さない（作業中として居座らない）',
        bool(gone) and not gone.get('ongoing') and gone.get('plannedStart') is None,
        json.dumps({k: (gone or {}).get(k) for k in ('ongoing', 'plannedStart', 'plannedEnd')},
                   ensure_ascii=False))

    # ---- 5b) 完了にならない理由を行が名乗る（§9.462） ----
    # 3項目の突合(§7.4)で当たらないのに、同じロットの測定データは完了している
    # ——突き合わせの問題なので、**どの項目が違うか**を行に書く。
    fin = {'id': 'x', 'startAt': '2026-09-01T08:00:00', 'endAt': '2026-09-01T09:00:00',
           'status': '完了', 'updatedAt': '1', 'basic': {'castingNo': 'C1', 'mfgMaterial': 'M1'}}
    lots = {'L1': [fin]}
    base = {'kind': '作業', 'state': '予定', 'parentId': None, 'lotNo': 'L1', 'castingNo': '',
            'missingFromWork': False, 'missingReason': '仕掛にあります。'}
    n1 = sc.advance_note(dict(base), {'lotNo': 'L1', 'castingNo': 'C1'}, lots)
    rec('測定済みなのに製造材質が予定に無ければ「測定済み・不一致」と名指しする',
        bool(n1) and n1['code'] == 'recordMismatch' and '製造材質（予定: 空' in n1['text']
        and '鋳造番号（' not in n1['text'], json.dumps(n1, ensure_ascii=False)[:200])
    n2 = sc.advance_note(dict(base), {'lotNo': 'L1', 'castingNo': 'C1', 'mfgMaterial': 'M1'}, lots)
    rec('3項目がそろって一致するなら理由を付けない（完了になる側）', n2 is None, str(n2))
    n3 = sc.advance_note(dict(base, missingFromWork=None,
                              missingReason='予定の側に突合キー（検査番号）の値が揃っていません。'),
                         {'lotNo': 'L2'}, lots)
    rec('仕掛から消えたかを判定できない行は「完了判定できず」と理由を出す',
        bool(n3) and n3['code'] == 'finishUnknown' and '検査番号' in n3['text'], str(n3))
    n4 = sc.advance_note(dict(base, missingFromWork=None,
                              missingReason='完了突合の設定がありません'), {'lotNo': 'L2'}, lots)
    rec('完了突合が無いことは行には付けない（全行に共通・warningsで1回言う）', n4 is None, str(n4))

    # ---- 6) HITした実績は予定へ保存され、実績が消えても残る ----
    # 開いたときの保存は、応答が`keepPending`で言い、画面が見回りを起こす（§9.734・§9.735）。ここでは見回りを直に回す。
    pend_n = (plan_get('/api/schedule/plan?equipment=' + EQ).get_json() or {}).get('keepPending')
    rec('未保存の実績があれば応答が keepPending で言う', bool(pend_n) and pend_n >= 1, str(pend_n))
    from backend import actual_keep  # noqa: E402 パスを通してから読む
    sweep = actual_keep.sweep_once()
    hit = find('ACT0001')
    rec('見回りが HITした実績を予定へ保存する', bool(hit) and hit.get('actualSourceSaved') is True,
        '%s %s' % ((hit or {}).get('actualSourceSaved'), sweep))
    rec('保存したあとは keepPending が0（残すものが無い）',
        (plan_get('/api/schedule/plan?equipment=' + EQ).get_json() or {}).get('keepPending') == 0, '')
    saved = ''
    try:
        local, _stale = schedule_sync.fetch_snapshot(force=True)
        with db_access.connect(local, True, 'sqlite') as c:
            row = c.execute('SELECT [%s] FROM [作業予定] WHERE [ロット番号]=?'
                            % sr.PLAN_ACTUAL_JSON_COLUMN, ['ACT0001']).fetchone()
            saved = str((row or [''])[0] or '')
    except Exception as e:
        saved = 'error: %s' % e
    rec('共有スケジュールの行に実績の写しが入っている',
        '前工程1号' in saved, saved[:120])
    # **突合先が消えても保持される**——完了突合の行そのものを止めても、
    # 保存済みの行は完了のまま（§9.367。定義が無ければ「変換しない」だけで、
    # 一度突き合わせて保存したものは残る）。
    jid = one.get('id')
    row = None
    for x in (joins_now()):
        if x.get('id') == jid:
            row = x
    body = {k: (row or {}).get(k) for k in
            ('name', 'left', 'leftTable', 'right', 'rightTable', 'keys', 'columns',
             'prefix', 'multi', 'kind', 'purpose', 'finishColumn', 'useInSchedule',
             'order')}
    try:
        mode('edit')
        client.post('/api/query-join-master/update',
                    json=dict(body, id=jid, enabled='無効', user_id='tests'))
        actual_match.forget()
        mode('schedule')
        still = find('ACT0001')
        rec('完了突合を止めても、保存済みなら完了のまま',
            bool(still) and still['state'] == '完了' and bool(still.get('actualSource')),
            json.dumps({'state': still and still.get('state'),
                        'reason': (still or {}).get('missingReason')}, ensure_ascii=False)[:200])
        # そして**保存していない行は「今まで通り」**（状態を動かさない）。
        gone = find(TAG + 'GONE')
        rec('完了突合を止めると、保存していない行は状態を動かさない',
            bool(gone) and gone['state'] == '予定' and gone.get('missingFromWork') is None,
            json.dumps({'state': gone and gone.get('state'),
                        'reason': (gone or {}).get('missingReason')}, ensure_ascii=False)[:200])
    finally:
        mode('edit')
        client.post('/api/query-join-master/update',
                    json=dict(body, id=jid, enabled='有効', user_id='tests'))
        actual_match.forget()
        mode('schedule')
    back = [x for x in (joins_now())
            if x.get('id') == jid and x.get('active')]
    rec('止めた完了突合を有効へ戻せている', bool(back), str(bool(back)))

    # ---- 8) 時刻の登録（§9.514） ----------------------------------------
    times_section()

    # ---- 7) 判定できないときは状態を動かさない ----
    r = client.post('/api/schedule/plan/add', json={
        'equipment': EQ, 'kind': '作業', 'lotNo': '', 'castingNo': '',
        'title': TAG + 'NOKEY', 'detail': {}, 'user_id': 'tests'})
    j = r.get_json() or {}
    if j.get('id'):
        made.append(j['id'])
    blank = None
    for e in entries():
        if str(e.get('title') or '') == TAG + 'NOKEY':
            blank = e
    rec('鍵が揃わない行は状態を動かさない（分からないことを分かったことにしない）',
        bool(blank) and blank['state'] == '予定' and blank.get('missingFromWork') is None
        # §9.596: 理由は**足りない鍵を名指す**（「ロット番号」「鋳造番号」の値がありません）。
        and 'の値がありません' in str(blank.get('missingReason') or ''),
        json.dumps({'state': blank and blank.get('state'),
                    'missing': blank and blank.get('missingFromWork'),
                    'reason': (blank or {}).get('missingReason')}, ensure_ascii=False)[:200])


def add_stop(name):
    # 設備停止は停止理由（マスタの行）から入れる。**フィクスチャの行を1つ借りる**（網が作らない）。
    items = (plan_get('/api/schedule/stop-reason-master?equipment=' + EQ).get_json() or {}).get('items') or []
    rid = (items[0] or {}).get('id') if items else None
    r = client.post('/api/schedule/plan/add', json={
        'equipment': EQ, 'kind': '設備停止', 'title': TAG + name, 'stopReasonId': rid,
        'estimateMinutes': 30, 'user_id': 'tests'})
    j = r.get_json() or {}
    if j.get('id'):
        made.append(j['id'])
        mine[name] = j['id']
    else:
        print('  [add stop] %s: %s %s' % (name, r.status_code, j))
    return j


def update(pid, **kw):
    r = client.post('/api/schedule/plan/update', json=dict(kw, id=pid, equipment=EQ, user_id='tests'))
    return r.status_code, (r.get_json() or {})


def times_section():
    """§9.514。並び: …（前の節の行）→ 停止S1 → 仕掛落ちGONE2 → 停止S2。
    GONE2 は完了側へ移るので、その前の S1 は「後ろの作業が始まった」＝済んだ停止。
    S2 の後ろには何も無いので予定のまま（対照）。"""
    add_stop('S1')
    add_plan(TAG + 'GONE2', 'C0001', '2026-09-09')
    add_stop('S2')
    by = {str(e.get('id')): e for e in entries()}
    s1, g2, s2 = (by.get(str(mine.get(k))) for k in ('S1', TAG + 'GONE2', 'S2'))
    rec('後ろの作業が始まった設備停止は完了側へ移り、時刻未登録と名乗る',
        bool(s1) and s1['state'] == '完了' and s1.get('timesNeeded') is True
        and '後ろ' in str(s1.get('doneReason') or ''),
        json.dumps({k: (s1 or {}).get(k) for k in ('state', 'timesNeeded', 'doneReason')}, ensure_ascii=False))
    rec('後ろに何も始まっていない設備停止は予定のまま（対照）',
        bool(s2) and s2['state'] == '予定' and not s2.get('timesNeeded'),
        json.dumps({k: (s2 or {}).get(k) for k in ('state', 'timesNeeded')}, ensure_ascii=False))
    hint = (g2 or {}).get('timesHint') or {}
    rec('入力の手がかり（開始の候補とその出どころ・見積の分）をサーバーが添える',
        bool(hint.get('minutes')) and 'startFrom' in hint, json.dumps(hint, ensure_ascii=False))
    # 開始だけ登録 → 終わりは開始＋見積（登録済みの時間を当てる）
    st, j = update(mine.get(TAG + 'GONE2'), actualStart='2026-09-26T08:00')
    by = {str(e.get('id')): e for e in entries()}
    g2 = by.get(str(mine.get(TAG + 'GONE2'))) or {}
    a = g2.get('actual') or {}
    rec('開始だけ登録すると、終わりは開始＋見積（出どころ「見積」）',
        st == 200 and a.get('startAt', '').startswith('2026-09-26T08:00') and bool(a.get('endAt'))
        and a.get('source') == '手入力' and a.get('endFrom') == '見積' and not g2.get('timesNeeded'),
        json.dumps({'status': st, 'actual': a, 'err': j.get('error')}, ensure_ascii=False)[:220])
    # 開始と終了を登録
    st, j = update(mine.get('S1'), actualStart='2026-09-26T07:30', actualEnd='2026-09-26T07:55')
    by = {str(e.get('id')): e for e in entries()}
    s1 = by.get(str(mine.get('S1'))) or {}
    a = s1.get('actual') or {}
    rec('開始と終了を登録できる（分単位・完了が確定する）',
        st == 200 and a.get('endAt', '').startswith('2026-09-26T07:55') and a.get('minutes') == 25
        and a.get('endFrom') == '手入力' and s1['state'] == '完了' and not s1.get('timesNeeded'),
        json.dumps({'status': st, 'actual': a, 'err': j.get('error')}, ensure_ascii=False)[:220])
    st, j = update(mine.get('S1'), actualStart='2026-09-26T08:00', actualEnd='2026-09-26T07:00')
    rec('終わりが始まりより前なら断る（理由を言う）', st == 400 and '前' in str(j.get('error') or ''),
        json.dumps(j, ensure_ascii=False)[:120])
    # 段「履歴」にも時刻つきで出る
    h = (plan_get('/api/schedule/history?equipment=' + EQ + '&from=2026-09-25&to=2026-09-26')
         .get_json() or {})
    hb = {str(e.get('id')): e for e in (h.get('entries') or [])}
    hg, hs = hb.get(str(mine.get(TAG + 'GONE2'))), hb.get(str(mine.get('S1')))
    rec('登録した作業は段「履歴」に完了として時刻つきで出る（出どころ＝手入力）',
        bool(hg) and hg.get('cat') == 'done' and str(hg.get('start') or '').startswith('2026-09-26T08:00')
        and '手入力' in str(hg.get('atSource') or ''),
        json.dumps(hg or {}, ensure_ascii=False)[:200])
    rec('登録した設備停止も段「履歴」に止めた時刻で出る',
        bool(hs) and hs.get('cat') == 'stop' and str(hs.get('start') or '').startswith('2026-09-26T07:30')
        and hs.get('minutes') == 25, json.dumps(hs or {}, ensure_ascii=False)[:200])
    rec('履歴の行は時刻を直せるかを名乗る（手で入れた時刻だけ）',
        bool(hs) and hs.get('timesEditable') is True, json.dumps((hs or {}).get('timesEditable')))
    # 履歴から直す（同じ口）
    st, j = update(mine.get('S1'), actualStart='2026-09-26T07:35', actualEnd='2026-09-26T08:05')
    h = (plan_get('/api/schedule/history?equipment=' + EQ + '&from=2026-09-25&to=2026-09-26')
         .get_json() or {})
    hs = {str(e.get('id')): e for e in (h.get('entries') or [])}.get(str(mine.get('S1'))) or {}
    rec('履歴から時刻を直せる（直した時刻がそのまま出る）',
        st == 200 and str(hs.get('start') or '').startswith('2026-09-26T07:35') and hs.get('minutes') == 30,
        json.dumps(hs, ensure_ascii=False)[:160])


try:
    main()
except Exception as e:
    import traceback
    traceback.print_exc()
    rec('FATAL', False, str(e))
finally:
    cleanup()

print('\n%d PASS / %d FAIL' % (sum(1 for x in R if x), sum(1 for x in R if not x)))
sys.exit(0 if all(R) else 1)
