# -*- coding: utf-8 -*-
"""行表示マスタの書き手（Rust・§9.748）。

ここで固定すること:
 1. 3つの書く口（登録・更新・既定へ戻す）が Rust で答え、Python の route は無い
 2. 区分キーが自然キー（同じ区分キーの登録は更新に倒れる）
 3. **送らなかった題名の項目は今の値を残す**（§9.212 ②）／空で送れば既定へ
 4. 色キーの形・区分キーの空・同じ区分キーの二重・無いIDを断る（400）
 5. 既定へ戻すのは行ごと消す（消した区分はまた作れる）
 6. 題名の選択肢（画面へ渡す側）は、どれもそのまま保存できる（語彙は1か所）
"""
import os, sys, json, urllib.request, urllib.error

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
B = 'http://127.0.0.1:5029'
TAG = 'rstest%d' % os.getpid()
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

U = '/api/schedule/row-style-master'
made = []
def mine():
    return next((x for x in get(U)['items'] if x['key'] == 'cat:' + TAG), None)

try:
    post('/api/access-mode', {'mode': 'edit'})
    code, j = post(U, {'key': 'cat:' + TAG, 'colorKey': 'red', 'icon': 'bolt', 'titleLook': 'バッジ', 'user_id': 'tests'})
    if j.get('id'): made.append(j['id'])
    rec('登録できる（作った印つき）', code == 200 and j.get('created') is True and j.get('ok') is True, j)
    row = mine() or {}
    rec('読むと入っている', row.get('colorKey') == 'red' and row.get('titleLook') == 'バッジ' and row.get('icon') == 'bolt', row)

    code, j = post(U, {'key': 'cat:' + TAG, 'colorKey': 'blue', 'user_id': 'tests'})
    rec('同じ区分キーの登録は更新に倒れる', code == 200 and j.get('created') is False and j.get('id') == made[0], j)
    row = mine() or {}
    rec('送らなかった題名の項目は今の値を残す', row.get('colorKey') == 'blue' and row.get('titleLook') == 'バッジ', row)

    code, j = post(U + '/update', {'id': made[0], 'key': 'cat:' + TAG, 'colorKey': 'blue', 'titleLook': '', 'titleTime': 'なし'})
    row = mine() or {}
    rec('空で送れば既定へ・ほかの項目は別々に効く', code == 200 and row.get('titleLook') == '' and row.get('titleTime') == 'なし', row)
    code, j = post(U + '/update', {'id': made[0], 'key': 'cat:' + TAG, 'titleLook': 'へんな値'})
    rec('外れた値は既定へ', (mine() or {}).get('titleLook') == '', code)

    code, j = post(U, {'key': '', 'user_id': 'tests'})
    rec('区分キーが空なら断る', code == 400 and '区分' in j.get('error', ''), j)
    code, j = post(U, {'key': 'cat:' + TAG + 'x', 'colorKey': 'Red'})
    rec('色キーの形が外れれば断る', code == 400 and '色' in j.get('error', ''), j)
    code, j = post(U + '/update', {'key': 'cat:' + TAG})
    rec('更新はIDが要る', code == 400 and 'ID' in j.get('error', ''), j)
    code, j = post(U + '/update', {'id': 99999999, 'key': 'cat:' + TAG + 'none'})
    rec('無いIDの更新は断る', code == 400 and '見つかりません' in j.get('error', ''), j)
    code, j = post(U + '/delete', {})
    rec('削除はIDが要る', code == 400, j)
    code, j = post(U + '/delete', {'id': 99999999})
    rec('無いIDの削除は断る', code == 400 and '見つかりません' in j.get('error', ''), j)

    code, j = post(U + '/delete', {'id': made[0]})
    rec('既定へ戻す（行ごと消す）', code == 200 and j.get('deleted') == 1 and mine() is None, j)
    code, j = post(U, {'key': 'cat:' + TAG, 'user_id': 'tests'})
    if j.get('id'): made.append(j['id'])
    rec('消した区分はまた作れる', code == 200 and j.get('created') is True, j)

    # 語彙: 保存できる値と、画面へ渡す選択肢は同じ1つ（Rust の`row_style.rs`・§9.781）。選択肢の先頭は既定（空）
    j = get(U)
    looks = {k: [x['key'] for x in j[k]] for k in ('titleLooks', 'titlePlaces', 'titleAligns', 'titleTimes')}
    rec('題名の選択肢は先頭が既定で、呼び名を持つ', all(v and v[0] == '' for v in looks.values()) and all(x['label'] for k in looks for x in j[k]), looks)
    ok = []
    for field, key in (('titleLook', 'titleLooks'), ('titlePlace', 'titlePlaces'), ('titleAlign', 'titleAligns'), ('titleTime', 'titleTimes')):
        for v in looks[key]:
            post(U + '/update', {'id': made[-1], 'key': 'cat:' + TAG, field: v})
            ok.append((mine() or {}).get(field) == v)
    rec('画面へ渡した選択肢は、どれもそのまま保存できる', ok and all(ok), ok)
finally:
    for i in made:
        try: post(U + '/delete', {'id': i})
        except Exception: pass

print('\n== %d/%d PASS ==' % (sum(1 for x in R if x), len(R)))
sys.exit(0 if all(R) else 1)
