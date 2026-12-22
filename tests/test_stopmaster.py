# -*- coding: utf-8 -*-
"""設備停止まわり4表（停止内容・分類・内訳・挿入条件）の書き手（Rust・§9.750）。

書く口はぜんぶ HTTP（Rust の入口）を通す。固定すること:
 1. 分類: 登録・改名・削除。使用中は 409 `stop_category_in_use`、`force` で消せる
 2. 停止内容: 登録・更新・削除（論理）・入れ直すと元の行が戻る・分類を自動で足す・複製（内訳の木と挿入条件も）
 3. 内訳: 3階層・同名は同じ行へ・親の無いIDや空名は断る・2段まで・別の停止の内訳は親にできない・改名の衝突
 4. 既定の印は兄弟のうち1つ・送らない鍵は触らない・消すと子も消える
 5. 挿入条件: 丸ごと保存→読み出しが Python の整え方（`_tidy`）と同じ・未登録へ戻せる
 6. 種（分類）が Python の`STOP_CATEGORY_SEEDS`と同じ
"""
import os, re, sys, json, time, urllib.request, urllib.error

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path[:0] = [ROOT, os.path.join(ROOT, 'tests', 'lib')]
B = 'http://127.0.0.1:5029'
R = []
def rec(n, ok, d=''):
    R.append(bool(ok)); print(('PASS' if ok else 'FAIL') + ': ' + n + (' -- ' + str(d) if d else ''))

def get(path):
    with urllib.request.urlopen(B + path, timeout=30) as r:
        return json.loads(r.read())

def post(path, body):
    req = urllib.request.Request(B + path, data=json.dumps(body, ensure_ascii=False).encode(),
                                 headers={'Content-Type': 'application/json'})
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            return r.getcode(), json.loads(r.read())
    except urllib.error.HTTPError as e:
        try:
            return e.code, json.loads(e.read())
        except Exception:
            return e.code, {}

SFX = str(int(time.time()))  # 実行ごとに名前を変える（前の実行の論理削除の行と自然キーがぶつからない）
EQ = '回帰_停止設備' + SFX
RU = '/api/schedule/stop-reason-master'
SU = '/api/schedule/stop-sub-master'
CU = '/api/schedule/stop-category-master'
made_reason, made_cat = [], []

def reasons():
    return [x for x in get(RU)['items'] if x['equipment'] == EQ or x['name'].startswith('回帰_')]
def subs(rid):
    return get(SU + '?stopReasonId=%s' % rid)['items']
def has(why, word):
    return word in why.get('error', '')

try:
    post('/api/access-mode', {'mode': 'edit'})
    U = {'user_id': 'tests'}

    # ---- 1. 分類 ----
    code, j = post(CU, dict(U, name='回帰_分類' + SFX, colorKey=''))
    cid = j.get('id'); made_cat.append(cid)
    rec('分類を登録できる', code == 200 and j.get('created') is True and cid, j)
    code, j = post(CU + '/update', dict(U, id=cid, name='回帰_分類改' + SFX))
    rec('分類を改名できる', code == 200 and any(x['id'] == cid and x['name'] == '回帰_分類改' + SFX for x in get(CU)['items']), j)
    code, j = post(CU + '/update', dict(U, name='x'))
    rec('分類の更新はIDが要る', code == 400 and has(j, 'ID'), j)
    code, j = post(CU, dict(U, name='  '))
    rec('分類名が空なら断る', code == 400 and has(j, '分類名'), j)

    # ---- 2. 停止内容 ----
    code, j = post(RU, dict(U, equipment=EQ, name='回帰_刃組待ち' + SFX, category='回帰_分類改' + SFX, standardMinutes=60))
    blade = j.get('id'); made_reason.append(blade)
    rec('停止内容を登録できる', code == 200 and j.get('created') is True and blade, j)
    code, j = post(CU + '/delete', dict(U, id=cid))
    rec('使用中の分類は 409 で件数を言う', code == 409 and j.get('code') == 'stop_category_in_use' and j['references']['stopReasonRows'] >= 1, j)
    code, j = post(RU, dict(U, equipment=EQ, name='回帰_刃組待ち' + SFX, standardMinutes=60))
    rec('同じ(設備,名称)の登録は同じ行（増えない）', code == 200 and j.get('created') is False and j.get('id') == blade, j)
    code, j = post(RU + '/update', dict(U, id=blade, equipment=EQ, name='回帰_刃組待ち' + SFX, standardMinutes=75, linkKey='bladeset'))
    row = [x for x in reasons() if x['id'] == blade][0]
    rec('更新で分と連携機能が変わる', code == 200 and row['standardMinutes'] == 75 and row['linkKey'] == 'bladeset', row)
    code, j = post(RU + '/update', dict(U, id=blade, equipment=EQ, name='回帰_刃組待ち' + SFX))
    row = [x for x in reasons() if x['id'] == blade][0]
    rec('連携機能を送らない更新では消えない', row['linkKey'] == 'bladeset', row['linkKey'])
    code, j = post(RU + '/update', dict(U, name='x'))
    rec('停止内容の更新はIDが要る', code == 400 and has(j, 'ID'), j)
    code, j = post(RU, dict(U, equipment='', name='回帰_空設備' + SFX))
    rec('対象設備が空なら断る', code == 400 and has(j, '対象設備'), j)

    # ---- 3. 内訳 ----
    def sub(name, **kw):
        return post(SU, dict(U, stopReasonId=blade, name=name, **kw))
    code, j = sub('ゴムリング'); s_ring = j.get('id')
    code2, j2 = sub('フィンガー'); s_fing = j2.get('id')
    code3, j3 = sub('刃出し', standardMinutes=90); s_out = j3.get('id')
    rec('内訳を3件登録できる', code == code2 == code3 == 200 and j.get('created') and s_ring and s_fing and s_out)
    rec('並びは登録順', [x['name'] for x in subs(blade)] == ['ゴムリング', 'フィンガー', '刃出し'], [x['name'] for x in subs(blade)])
    code, j = sub('ゴムリング')
    rec('同じ親・同じ名前は同じ行', j.get('id') == s_ring and j.get('created') is False, j)
    code, j = post(SU, dict(U, stopReasonId=99999999, name='x'))
    rec('親の無いIDでは登録できない', code == 400 and has(j, '設備停止が見つかりません'), j)
    code, j = sub('   ')
    rec('名前が空のサブは作れない', code == 400 and has(j, 'サブカテゴリ名'), j)
    code, j = post(SU, dict(U, name='x'))
    rec('親を選ばずには作れない', code == 400 and has(j, 'どの設備停止'), j)
    code, j = post(SU + '/update', dict(U, id=s_ring, stopReasonId=blade, name='フィンガー'))
    rec('改名で同じ親の同名とはぶつかる', code == 400 and has(j, '既に登録'), j)
    code, j = sub('交換', parentSubId=s_ring); k_ring = j.get('id')
    code2, j2 = sub('交換', parentSubId=s_fing); k_fing = j2.get('id')
    rec('親が違えば同じ名前の2段目が両立する', code == code2 == 200 and k_ring != k_fing)
    code, j = sub('さらに下', parentSubId=k_ring)
    rec('段は2つまで', code == 400 and has(j, '2段'), j)
    other = post(RU, dict(U, equipment=EQ, name='回帰_別の停止' + SFX, category='回帰_分類改' + SFX))[1].get('id'); made_reason.append(other)
    code, j = post(SU, dict(U, stopReasonId=other, name='よそ', parentSubId=s_ring))
    rec('別の停止内容の内訳は親にできない', code == 400 and has(j, '別の設備停止'), j)
    names = [(x['name'], x['parentSubId']) for x in subs(blade)]
    rec('並びは「親 → その子」', names.index(('交換', s_ring)) == names.index(('ゴムリング', 0)) + 1, names)
    rec('一覧が親の名前を添える', all(x['stopReasonName'] == '回帰_刃組待ち' + SFX for x in subs(blade)))

    # ---- 4. 既定の印 ----
    post(SU + '/update', dict(U, id=s_out, stopReasonId=blade, name='刃出し', standardMinutes=90, isDefault=True))
    post(SU + '/update', dict(U, id=s_ring, stopReasonId=blade, name='ゴムリング', isDefault=True))
    flags = {x['name']: x['isDefault'] for x in subs(blade) if not x['parentSubId']}
    rec('印は兄弟のうち1つだけ（立てると他は降りる）', sum(flags.values()) == 1 and flags['ゴムリング'], flags)
    post(SU + '/update', dict(U, id=s_ring, stopReasonId=blade, name='ゴムリング2'))
    flags = {x['id']: x['isDefault'] for x in subs(blade)}
    rec('名前を直しても既定は落ちない（送らない鍵は触らない）', flags[s_ring] is True, flags)
    post(SU + '/update', dict(U, id=s_ring, stopReasonId=blade, name='ゴムリング', isDefault=False))
    rec('印は外せる', not {x['id']: x['isDefault'] for x in subs(blade)}[s_ring])
    code, j = post(SU + '/delete', dict(U, id=s_fing))
    ids = [x['id'] for x in subs(blade)]
    rec('親を消すと子も消える', code == 200 and s_fing not in ids and k_fing not in ids, ids)
    code, j = sub('フィンガー')
    rec('同じ名前を入れ直すと元の行が戻る', j.get('id') == s_fing and s_fing in [x['id'] for x in subs(blade)], j)
    code, j = post(SU + '/delete', dict(U, id=99999999))
    rec('無い内訳の削除は断る', code == 400 and has(j, '見つかりません'), j)

    # ---- 5. 挿入条件 ----
    rows = [{'conditions': [{'field': 'next.製造板厚', 'op': 'gt', 'value': '1'}], 'count': 2, 'minutes': [10, 20], 'action': 'auto', 'note': ' メモ '},
            {'conditions': [], 'count': 0, 'minutes': [], 'action': 'warn'}]
    code, j = post('/api/schedule/stop-rule', dict(U, stopId=blade, rows=rows, cols=['next.製造板厚']))
    got = [x for x in reasons() if x['id'] == blade][0]['insertRule']
    import stop_rule_oracle as srr  # 凍結した Python 版（§9.781）
    want = srr._tidy(rows)
    rec('条件を保存できる（登録済みの印）', code == 200 and got['stored'] is True and j.get('rows') == len(want), (code, j))
    rec('読み出しが Python の整え方と同じ（行の中身）',
        [(r['count'], r['minutes'], r['action'], r['note']) for r in got['rows']] == [(r['count'], r['minutes'], r['action'], r['note']) for r in want],
        (got['rows'], want))
    code, j = post(RU + '/duplicate', dict(U, id=blade))
    dup = j.get('id'); made_reason.append(dup)
    d = [x for x in reasons() if x['id'] == dup]
    rec('複製は名前に（写し）を付ける', code == 200 and d and d[0]['name'].startswith('回帰_刃組待ち' + SFX), j)
    rec('複製は内訳の木も写す', d and sum(1 for x in subs(dup)) == sum(1 for x in subs(blade)), (len(subs(dup)), len(subs(blade))))
    rec('複製は挿入条件も写す', d and d[0]['insertRule']['stored'] is True and len(d[0]['insertRule']['rows']) == len(got['rows']))
    code, j = post(RU + '/duplicate', dict(U))
    rec('複製元のIDが無ければ断る', code == 400 and has(j, '複製元'), j)
    code, j = post('/api/schedule/stop-rule', dict(U, stopId=blade, reset=True))
    rec('未登録へ戻せる', code == 200 and [x for x in reasons() if x['id'] == blade][0]['insertRule']['stored'] is False, j)
    code, j = post('/api/schedule/stop-rule', dict(U))
    rec('停止理由IDが無ければ断る', code == 400, j)

    # ---- 6. 種 ----
    import stop_read_oracle as so  # 凍結した Python 版（§9.781）
    src = open(os.path.join(ROOT, 'desktop/core/src/stop_master.rs'), encoding='utf-8').read()
    m = re.search(r'const CATEGORY_SEEDS: \[&str; \d+\] = \[(.*?)\];', src)
    rust = re.findall(r'"([^"]+)"', m.group(1))
    rec('分類の種が Rust と Python で同じ', rust == list(so.STOP_CATEGORY_SEEDS), (rust, so.STOP_CATEGORY_SEEDS))
finally:
    for i in made_reason:
        if i:
            try: post(RU + '/delete', {'id': i})
            except Exception: pass
    for i in made_cat:
        if i:
            try: post(CU + '/delete', {'id': i, 'force': True})
            except Exception: pass

print('\n== %d/%d PASS ==' % (sum(1 for x in R if x), len(R)))
sys.exit(0 if all(R) else 1)
