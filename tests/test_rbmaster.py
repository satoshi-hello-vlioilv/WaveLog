# -*- coding: utf-8 -*-
"""帳票ブロックマスタの書き手（Rust・§9.753）。書く口はぜんぶ HTTP（Rust の入口）を通す。

固定すること:
 1. 作る・幅と行数は規格の数へ寄る・列数は 0〜12・同じ（設備,名前）は新しい行を作らず同じ行を直す
 2. 呼び名（`kindText`など）でも受ける・知らない値は既定へ倒す
 3. 渡していない設定は今の値のまま（備考だけ直しても内容・繰返・最大表示が残る）
 4. 既定の塊と同じ名前の自作は断る・名前が空・IDが無いは400
 5. 既定の塊は消せない・自作は消せる
 6. 項目名の付け替え（口 `rename`）は`settings.opData.<旧>`だけを書き換える・用意の口は何度呼んでも同じ
 7. 種のJSON（Rust が読む）が Python の定義と同じ（`tests/lib/rb_seeds.py`）
"""
import os, sys, json, subprocess, urllib.request, urllib.error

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


def blocks():
    return get('/api/report-block-master')['items']


def by_id(i):
    return next((b for b in blocks() if b['id'] == i), None)


made = []
SFX = str(os.getpid())
try:
    post('/api/access-mode', {'mode': 'edit'})
    # ---- 1 ----
    code, a = post('/api/report-block-master', {'equipment': '*', 'name': 'ZZ塊' + SFX, 'span': 5, 'rows': 7, 'cols': 99, 'content': 'ロット=basic.lotNo'})
    made.append(a.get('id'))
    b = by_id(a.get('id')) or {}
    rec('作る: 幅5→4・行数7→6・列数99→12', code == 200 and (b.get('span'), b.get('rows'), b.get('cols')) == (4, 6, 12), (code, b.get('span'), b.get('rows'), b.get('cols')))
    code, again = post('/api/report-block-master', {'equipment': '*', 'name': 'ZZ塊' + SFX, 'note': '同じ行'})
    rec('同じ（設備,名前）は新しい行を作らず同じ行を直す', again.get('id') == a.get('id') and by_id(a['id'])['note'] == '同じ行', again)

    # ---- 2 ----
    code, c = post('/api/report-block-master', {'equipment': '*', 'name': 'ZZ呼び名' + SFX, 'kindText': 'エリア（枠と文字）', 'repeatText': '分割後の子ロットごと',
                                                 'fullText': '記録された数だけ出す', 'labelPlaceText': 'ラベルは上・値は下', 'factAlignText': '中央',
                                                 'repeatDirText': '横に並べる', 'enabledText': '無効', 'text': '貼る場所'})
    made.append(c.get('id'))
    d = by_id(c.get('id')) or next((x for x in get('/api/report-block-master')['items'] if x['id'] == c.get('id')), {})
    rec('呼び名でも受ける（種別・向き・最大表示・欄の見せ方・無効）',
        code == 200 and d.get('kind') == 'エリア' and d.get('repeat') == '' and d.get('full') == '' and d.get('labelPlace') == '上下'
        and d.get('factAlign') == 'center' and d.get('repeatDir') == '横' and d.get('enabled') is False and d.get('text') == '貼る場所',
        {k: d.get(k) for k in ('kind', 'repeat', 'full', 'labelPlace', 'factAlign', 'repeatDir', 'enabled', 'text')})
    code, e = post('/api/report-block-master', {'equipment': '*', 'name': 'ZZ不明' + SFX, 'kind': 'でたらめ', 'full': 'でたらめ', 'repeat': 'でたらめ'})
    made.append(e.get('id'))
    f = by_id(e.get('id')) or {}
    rec('知らない値は既定へ倒す', code == 200 and (f.get('kind'), f.get('full'), f.get('repeat')) == ('', '', ''), f)

    # ---- 3 ----
    code, g = post('/api/report-block-master', {'equipment': '*', 'name': 'ZZ残す' + SFX, 'content': 'a=b|2', 'repeat': '子ロット', 'full': '最大', 'cols': 3})
    made.append(g.get('id'))
    post('/api/report-block-master/update', {'id': g.get('id'), 'name': 'ZZ残す' + SFX, 'note': 'memo'})
    h = by_id(g.get('id')) or {}
    rec('備考だけ直しても内容・繰返・最大表示・列数は残る', (h.get('content'), h.get('repeat'), h.get('full'), h.get('cols'), h.get('note')) == ('a=b|2', '子ロット', '最大', 3, 'memo'), h)

    # ---- 4 ----
    builtin = next(x for x in blocks() if x['builtin'])
    code, err = post('/api/report-block-master', {'equipment': '*', 'name': builtin['name']})
    rec('既定の塊と同じ名前の自作は断る（400）', code == 400 and 'もともと持っている' in err.get('error', ''), (code, err))
    rec('名前が空は400', post('/api/report-block-master', {'name': '  '})[0] == 400)
    rec('更新でIDが無いは400', post('/api/report-block-master/update', {'name': 'x'})[0] == 400)
    rec('削除でIDが無いは400', post('/api/report-block-master/delete', {})[0] == 400)

    # ---- 5 ----
    code, err = post('/api/report-block-master/delete', {'id': builtin['id']})
    rec('既定の塊は消せない（400）', code == 400 and '消せません' in err.get('error', '') and by_id(builtin['id']) is not None, (code, err))
    code, ok = post('/api/report-block-master/delete', {'id': a['id']})
    rec('自作は消せる', code == 200 and ok.get('deleted') == 1 and by_id(a['id']) is None, (code, ok))

    # ---- 6 ----
    code, r = post('/api/report-block-master', {'equipment': '*', 'name': 'ZZ参照' + SFX, 'content': '運転=settings.opData.旧名' + SFX + '\n別=settings.opData.別' + SFX})
    made.append(r.get('id'))
    code, mv = post('/__core/report-block/op', {'op': 'rename', 'old': '旧名' + SFX, 'new': '新名' + SFX, 'uid': 'test'})
    k = by_id(r.get('id')) or {}
    rec('項目名の付け替えは旧名の参照だけ書き換える', code == 200 and mv.get('moved') == 1 and k.get('content') == '運転=settings.opData.新名' + SFX + '\n別=settings.opData.別' + SFX, (mv, k.get('content')))
    rec('旧名と新名が同じ・空なら何もしない', post('/__core/report-block/op', {'op': 'rename', 'old': 'x', 'new': 'x'})[1].get('moved') == 0)
    c1 = post('/__core/report-block/op', {'op': 'ensure'})[1]
    c2 = post('/__core/report-block/op', {'op': 'ensure'})[1]
    rec('用意の口は何度呼んでも同じ（2回目は作らない）', c1.get('ok') and c2.get('ok') and c2.get('created') is False, (c1, c2))
finally:
    for i in made:
        if i is not None:
            post('/api/report-block-master/delete', {'id': i})

# ---- 7 ----
p = subprocess.run([sys.executable, os.path.join(ROOT, 'tests', 'lib', 'rb_seeds.py')], capture_output=True, text=True)
rec('種のJSON（Rust が読む）が Python の定義と同じ', p.returncode == 0, p.stdout.strip())

print(f'\n合計 {sum(R)}/{len(R)} PASS')
sys.exit(0 if all(R) else 1)
