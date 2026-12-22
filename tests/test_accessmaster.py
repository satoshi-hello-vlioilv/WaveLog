# -*- coding: utf-8 -*-
"""アクセス権限マスタの4つの口（一覧・登録・更新・削除）が、動いているサーバーで門を通しているか（§9.764・§9.787）。

答えの中身（一覧の形・「できること」・区分の門・表の用意）は試験表`access_master`が見張る。ここが見るのは**つなぎ**——
Rust の口が「いま操作しているこの端末」の行をマスタから読み、区分・マスタ編集の段・モードで実際に断ること:

  1. 一覧: 行ごとの「できること」・見張り・語彙が載る
  2. 開発者: 下位を登録できる／同じ組み合わせは更新に倒れる／自分の行の区分は変えられない・消せない
  3. メンテナンス者: 下位は作れる・開発者は作れない・上限を超えるマスタ編集は断る
  4. 一般ユーザー: 同格へ引き上げられない・上位の行は消せない・区分に触らない更新は通る
  5. 段とモード: 部分的編集可・設備作業者・閲覧モードでは断る

この端末の行の区分と段を SQL で置き換えて試し、最後に元の行へ戻す。
"""
import json, os, sqlite3, sys, urllib.error, urllib.request

B = os.environ.get('WAVELOG_CORE_URL', 'http://127.0.0.1:5029')
R = []
D, M, U, O = '開発者', 'メンテナンス者', '一般ユーザー', '設備作業者'
FULL, PART, HIDE = '編集可', '部分的編集可', '非表示'
PRE = 'ZACC_'
URL = '/api/access-permission-master'


def rec(n, ok, d=''):
    R.append(bool(ok)); print(('PASS' if ok else 'FAIL') + ': ' + n + (' -- ' + str(d)[:260] if d else ''))


def call(path, body=None):
    req = urllib.request.Request(B + path, headers={'Content-Type': 'application/json'},
                                 data=None if body is None else json.dumps(body, ensure_ascii=False).encode())
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            return r.status, json.loads(r.read())
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b'{}')


def items():
    return {x['loginId']: x for x in call(URL)[1].get('items', [])}


def reg(login, role, level=FULL, **k):
    return call(URL, dict({'loginId': PRE + login, 'pcName': 'PC-' + login, 'canEdit': '編集可', 'role': role, 'masterEdit': level, 'user_id': 'test'}, **k))


mode = call('/api/access-mode')[1]
call('/api/access-mode', {'mode': 'edit'})   # 書く口は編集モードだけ（スケジュール系の網の後に回っても同じ前提で始める）
code, first = call(URL)
master = first['master_path']


def sql(q, a=()):
    with sqlite3.connect(master) as c:
        return c.execute(q, a).fetchall()


me = [it for it in first['items'] if it['loginId'] == mode.get('loginId') and it['pcName'] == mode.get('pcName')]
rec('前提: この端末の行がマスタに在る（名乗りはサーバーが答える）', len(me) == 1, (mode.get('loginId'), mode.get('pcName'), len(me)))
if not me:
    sys.exit(1)
ME = me[0]['id']
was = sql('SELECT [権限区分],[マスタ編集] FROM [アクセス権限マスタ] WHERE [権限ID]=?', (ME,))[0]


def be(role, level=FULL):
    sql('UPDATE [アクセス権限マスタ] SET [権限区分]=?,[マスタ編集]=? WHERE [権限ID]=?', (role, level, ME))


def why(r):
    return r[0], r[1].get('error', '')


def mine(**k):
    return dict({'id': ME, 'loginId': me[0]['loginId'], 'pcName': me[0]['pcName'], 'canEdit': me[0]['canEdit'], 'canSchedule': me[0]['canSchedule'],
                 'canFieldReorder': me[0]['canFieldReorder'], 'fieldReorderEquipment': me[0]['fieldReorderEquipment'], 'columnEdit': me[0]['columnEdit'],
                 'masterEdit': FULL, 'user_id': 'test'}, **k)


try:
    # ---- 1. 一覧 ----
    be(D)
    code, j = call(URL)
    row = next(x for x in j['items'] if x['id'] == ME)
    rec('一覧: 行ごとの「できること」が11項目・並びと見張りと語彙が載る',
        code == 200 and all(len(x['caps']) == 11 for x in j['items']) and [d['key'] for d in j['capDefs']] == [c['key'] for c in row['caps']]
        and set(j['capWatch']) == {'counts', 'lone'} and j['roles'] == [D, M, U, O] and j['masterEditByRole'][O] == [HIDE], j['capWatch'])
    rec('一覧: 開発者の行は、管理のマスタを保存でき区分も変えられる',
        {c['key']: c['state'] for c in row['caps']}['role:grant'] == ('yes' if row['canEdit'] == '編集可' else 'no') and j['roleBootstrap'] is False, row['caps'])
    # ---- 2. 開発者 ----
    r = reg('A', U)
    rec('開発者: 一般ユーザーを登録できる', r[0] == 200 and r[1].get('registered') is True, r)
    r = reg('A', M, HIDE)
    rec('開発者: 同じ組み合わせは更新に倒れ、値が入る', r[0] == 200 and r[1].get('registered') is False and (items()[PRE + 'A']['role'], items()[PRE + 'A']['masterEdit']) == (M, HIDE), r)
    r = call(URL + '/update', mine(role=U))
    rec('自分の行の区分は自分では変えられない（降格も）', r[0] == 403 and '自分' in why(r)[1], why(r))
    r = call(URL + '/delete', {'id': ME})
    rec('自分の行は消せない（消すと区分が既定へ戻る）', r[0] == 403 and '自分' in why(r)[1], why(r))
    r = call(URL + '/update', mine(role=D))
    rec('区分に触らなければ自分の行も更新できる', r[0] == 200, r)
    # ---- 3. メンテナンス者 ----
    be(M)
    rec('メンテナンス者: 設備作業者を作れる（自分より下位）', reg('C', O, HIDE)[0] == 200)
    r = reg('B', D)
    rec('メンテナンス者: 開発者は作れない', r[0] == 403 and '与えられません' in why(r)[1] and PRE + 'B' not in items(), why(r))
    r = reg('E', O, FULL)
    rec('上限を超えるマスタ編集は断る', r[0] == 403 and '上限' in why(r)[1], why(r))
    # ---- 4. 一般ユーザー ----
    be(U)
    got = items(); cid, aid = got[PRE + 'C']['id'], got[PRE + 'A']['id']
    base = {'loginId': PRE + 'C', 'pcName': 'PC-C', 'user_id': 'test', 'masterEdit': HIDE}
    r = call(URL + '/update', dict(base, id=cid, role=U, canEdit='編集可'))
    rec('一般ユーザー: 同格へは引き上げられない', r[0] == 403, why(r))
    r = call(URL + '/update', dict(base, id=cid, role=O, canEdit='閲覧のみ'))
    rec('一般ユーザー: 区分に触らない更新は通り、値が入る', r[0] == 200 and items()[PRE + 'C']['canEdit'] == '閲覧のみ', r)
    r = call(URL + '/delete', {'id': aid})
    rec('一般ユーザー: 上位（メンテナンス者）の行は消せない', r[0] == 403 and PRE + 'A' in items(), why(r))
    # ---- 5. 段とモード ----
    be(U, PART)
    r = reg('F', U)
    rec('部分的編集可の端末は管理のマスタへ書けない', r[0] == 403 and '管理のマスタ' in why(r)[1], why(r))
    be(O)
    r = reg('F', U)
    rec('設備作業者の端末はマスタへ書けない（保存値が編集可でも）', r[0] == 403 and 'マスタは変更できません' in why(r)[1], why(r))
    be(D)
    call('/api/access-mode', {'mode': 'view'})
    r = reg('F', U)
    call('/api/access-mode', {'mode': 'edit'})
    rec('閲覧モードでは登録できない', r[0] == 403 and PRE + 'F' not in items(), why(r))
    r = call(URL + '/delete', {'id': aid, 'user_id': 'test'})
    rec('開発者なら消せる（無効化・行は残る）', r[0] == 200 and PRE + 'A' not in items() and sql('SELECT [有効] FROM [アクセス権限マスタ] WHERE [権限ID]=?', (aid,)) == [(0,)], r)
    r = call(URL, {'loginId': ' ', 'pcName': ''})
    rec('ログインIDもPC名も空は断る（400）', r[0] == 400 and '少なくとも一方' in why(r)[1], why(r))
finally:
    sql('UPDATE [アクセス権限マスタ] SET [権限区分]=?,[マスタ編集]=? WHERE [権限ID]=?', (*was, ME))
    sql('DELETE FROM [アクセス権限マスタ] WHERE [ログインID] LIKE ?', (PRE + '%',))
    call('/api/access-mode', {'mode': mode['mode']})

bad = R.count(False)
print(f'\n合計 {len(R)} / FAIL {bad}')
sys.exit(1 if bad else 0)
