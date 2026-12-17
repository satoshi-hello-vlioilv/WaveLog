# -*- coding: utf-8 -*-
"""設備停止時間マスタの書き手（Rust・§9.749）。

ここで固定すること:
 1. 3つの書く口（登録・更新・消す）が Rust で答える
 2. 0分・負・数でないものは断る／0.05分未満の差は同じ時間（増えない）
 3. 別の行を在る分へ直すのは断る・無いIDは断る
 4. 消すのは論理削除（一覧から消え、同じ分を入れ直すと元の行が戻る）
 5. 一覧は分の小さい順で、スライダーは選択肢そのもの（最小〜最大）から作る
 6. 種（Rust）が Python の`STOP_MINUTES_SEEDS`と同じ
"""
import os, re, sys, json, urllib.request, urllib.error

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

U = '/api/schedule/stop-minutes-master'
def mins():
    return [x['minutes'] for x in get(U)['items']]
made = []
try:
    post('/api/access-mode', {'mode': 'edit'})
    base = mins()
    # 検証用の分（種と重ならない・0.1刻み）
    code, j = post(U, {'minutes': 7.3, 'user_id': 'tests'})
    if j.get('id'): made.append(j['id'])
    rec('登録できる（作った印つき）', code == 200 and j.get('created') is True, j)
    rec('一覧に入り、分の小さい順', 7.3 in mins() and mins() == sorted(mins()), mins())
    sl = get(U)['slider']
    rec('スライダーは選択肢そのもの（最小〜最大）', sl and sl['min'] == min(mins()) and sl['max'] == max(mins()), sl)
    code, j = post(U, {'minutes': 7.32})
    rec('0.05分未満の差は同じ時間（増えない）', code == 200 and j.get('created') is False and j.get('id') == made[0], j)
    for v, word in ((0, '0より大きい'), (-3, '0より大きい'), ('あ', '数値'), (None, '数値')):
        code, j = post(U, {'minutes': v})
        rec('断る: %r' % (v,), code == 400 and word in j.get('error', ''), j)
    code, j = post(U + '/update', {'minutes': 8})
    rec('更新はIDが要る', code == 400 and 'ID' in j.get('error', ''), j)
    code, j = post(U + '/update', {'id': 99999999, 'minutes': 8.1})
    rec('無いIDの更新は断る', code == 400 and '見つかりません' in j.get('error', ''), j)
    code, j = post(U + '/update', {'id': made[0], 'minutes': 30})
    rec('別の行を在る分へ直すのは断る', code == 400 and '既に' in j.get('error', ''), j)
    code, j = post(U + '/update', {'id': made[0], 'minutes': 7.4})
    rec('自分の行を直せる', code == 200 and 7.4 in mins() and 7.3 not in mins(), j)
    code, j = post(U + '/delete', {})
    rec('削除はIDが要る', code == 400, j)
    code, j = post(U + '/delete', {'id': 99999999})
    rec('無いIDの削除は断る', code == 400 and '見つかりません' in j.get('error', ''), j)
    code, j = post(U + '/delete', {'id': made[0]})
    rec('消せる（論理削除）', code == 200 and 7.4 not in mins(), j)
    code, j = post(U, {'minutes': 7.4})
    rec('同じ分を入れ直すと元の行が戻る', code == 200 and j.get('id') == made[0] and 7.4 in mins(), j)

    from backend.repositories import schedule_repo as sr
    src = open(os.path.join(ROOT, 'desktop/core/src/stop_minutes.rs'), encoding='utf-8').read()
    m = re.search(r'const SEEDS: \[i64; \d+\] = \[(.*?)\];', src)
    rust = [int(x) for x in re.findall(r'\d+', m.group(1))]
    rec('種が Rust と Python で同じ', rust == list(sr.STOP_MINUTES_SEEDS), (rust, sr.STOP_MINUTES_SEEDS))
finally:
    for i in made:
        try: post(U + '/delete', {'id': i})
        except Exception: pass

print('\n== %d/%d PASS ==' % (sum(1 for x in R if x), len(R)))
sys.exit(0 if all(R) else 1)
