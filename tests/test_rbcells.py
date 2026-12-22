# -*- coding: utf-8 -*-
"""test_rbcells.py: 帳票ブロックの[内容]を「セル」で持つ（§9.274、利用者の指示）。

  「板厚MIN、板厚MAX、板幅MIN、板幅MAX、板丈MIN、板丈MAXをブロックに設定して
   表示させると、すべて横方向に、2段のカラムで並べられます。縦にも項目を
   並べて、横も共通軸で並べたりすることでマトリクスも整形できるようにしたい」
  「配置したデータの書式変更もできるようにしてください。数値の桁数、日付の
   書式、文字列を寄せる方向など」

固定するのは6つ。
 ① 今までの行の形（`ラベル=道|横x縦`）はそのまま読める（既に登録してある塊）
 ② 見出し・ラベルを出さない・寄せ・書式を1つでも使うとJSONで持つ
 ③ **何も新しいものを使っていない塊の保存値は1バイトも変わらない**
    （`|1`や`x1`を足さない＝触っていない塊が保存のたびに形を変えない）
 ④ 壊れたJSON・知らない綴りは倒して読む（塊が丸ごと開けなくならない）
 ⑤ 語彙（種別・寄せ・書式・日付の見本）は**サーバーが答える**（§9.163）
 ⑥ 統計の候補は**行と列の軸を名乗る**（盤の「表に組む」がこれを見る）

**画面（`fbParse`/`fbText`）と同じ例で確かめる**——読み方が2通りあると、
盤で組んだ形と紙が食い違う（§9.245）。例は`tests/fixtures/report_cells.json`。

読むのは Rust の`report_block_read.rs`の1か所（§9.783）なので、ぜんぶ HTTP（Rust の入口）の答えで見る。書く形（JSON へ切り替えるか・
保存値が1バイトも変わらないか）は画面の`fbText`が持ち、`test_rbcells.js`が見る。見本の値の決まり（統計は見本の測定値から数える・刻みと
上下限に乗る）は Rust の`report_sample.rs`の単体試験と試験表（`operation_read`）が見る。
"""
import json
import os
import re
import sys
import urllib.error
import urllib.request

R = []


def rec(name, ok, detail=''):
    R.append((name, ok, detail))
    print(('PASS' if ok else 'FAIL') + ': ' + name + (' -- ' + str(detail) if detail else ''))


HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
CASES = json.load(open(os.path.join(HERE, 'fixtures', 'report_cells.json'), encoding='utf-8'))
B = 'http://127.0.0.1:5029'


def _get(path):
    with urllib.request.urlopen(B + path, timeout=30) as r:
        return json.loads(r.read())


def _post(path, body):
    req = urllib.request.Request(B + path, data=json.dumps(body, ensure_ascii=False).encode(), headers={'Content-Type': 'application/json'})
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            return r.getcode(), json.loads(r.read())
    except urllib.error.HTTPError as e:
        try:
            return e.code, json.loads(e.read())
        except Exception:
            return e.code, {}


def _doc():
    return _get('/api/report-block-master')


def read_cells(texts):
    """`[内容]`の字を塊として保存し、読み出した`fields`（セルの並び）を順に返す。"""
    ids = []
    try:
        for i, t in enumerate(texts):
            code, out = _post('/api/report-block-master', {'equipment': '*', 'name': f'ZZセル読み{i}', 'content': t})
            assert code == 200, (code, out)
            ids.append(out['id'])
        rows = {x['id']: x for x in _doc()['items']}
        return [rows[i]['fields'] for i in ids]
    finally:
        for i in ids:
            _post('/api/report-block-master/delete', {'id': i})


KEYS = ('label', 'path', 'kind', 'span', 'rows', 'showLabel', 'stack',
        'align', 'format', 'lot')


def shape(c):
    return {k: c.get(k) for k in KEYS}


def js_cells(*cells):
    return json.dumps(list(cells), ensure_ascii=False)


_post('/api/access-mode', {'mode': 'edit'})
doc = _doc()
label = {k: [x['label'] for x in doc[k]] for k in ('cellKinds', 'formatKinds')}
keys = {k: [x['v'] for x in doc[k]] for k in ('cellKinds', 'aligns', 'formatKinds', 'repeatDirs')}

# ---- ① ② ④ 読む -----------------------------------------------------------
got = read_cells([c['text'] for c in CASES['parse']])
bad = [(c['why'], c['cells'], g) for c, g in zip(CASES['parse'], got) if [shape(x) for x in g] != [shape(x) for x in c['cells']]]
rec('① 例の通りに読める（サーバー）', not bad, bad[:2])

val = lambda **kw: dict({'label': 'x', 'path': 'basic.lotNo', 'kind': 'value'}, **kw)
one = lambda f: val(format=f)
blank, broken, odd, plain = read_cells([
    '|1\nA=basic.lotNo',
    '[こわれている',
    js_cells(one({'kind': '色'}), one('x'), one({'kind': 'number', 'decimals': 99}), one({'kind': 'number', 'decimals': 'あ'}),
             one({'kind': 'text'}), one({'kind': 'text', 'suffix': 'mm'}), val(align='ななめ'), val(align='right')),
    js_cells(val(label='板厚', path='stat.thickness.min', span=2, rows=3, showLabel=False, align='right',
                 format={'kind': 'number', 'decimals': 3, 'thousands': True, 'suffix': 'mm'}),
             {'label': 'MIN', 'path': '', 'kind': 'head'}, {'label': '', 'path': '', 'kind': 'blank', 'span': 2})])
# `blank` は kind から決まる（読む側が `f.blank` を見ているので消せない）
rec('`blank`は今までどおり付く（画面と紙が`f.blank`で見ている）', blank[0]['blank'] is True and blank[1]['blank'] is False, blank)
rec('② 読み出した fields は「セル」の形（画面がそのまま紙へ渡せる）',
    len(plain) == 3 and plain[0]['kind'] == 'value' and plain[0]['showLabel'] is False and plain[0]['rows'] == 3
    and plain[0]['format'] == {'kind': 'number', 'decimals': 3, 'thousands': True, 'suffix': 'mm'}
    and plain[1]['kind'] == 'head' and plain[2]['blank'] is True, plain)

# ---- ④ 壊れたものを倒す ----------------------------------------------------
rec('④ 壊れたJSONは行の形として読み直す（黙って空にしない）', len(broken) == 1, broken)
f = [x['format'] for x in odd]
rec('④ 知らない書式はNone（そのまま）', f[0] is None and f[1] is None, f[:2])
rec('④ 小数桁は範囲へ丸め、数でなければ「そのまま」', f[2]['decimals'] == doc['decimalMax'] and f[3]['decimals'] is None, f[2:4])
rec('④ 既定だけの「文字」の書式は持たない（保存のたびに形が変わらない）', f[4] is None and f[5] == {'kind': 'text', 'suffix': 'mm'}, f[4:6])
rec('④ 知らない寄せは自動へ倒す', (odd[6]['align'], odd[7]['align']) == ('', 'right'))

# ---- ⑤ 語彙はサーバーが持つ -------------------------------------------------
rec('⑤ 種別は3つ（値・見出し・空き）', keys['cellKinds'] == ['value', 'head', 'blank'])
rec('⑤ 寄せは一覧（§9.239 ④）と同じ綴り', keys['aligns'] == ['', 'left', 'center', 'right'])
rec('⑤ 書式の綴りは WL.cellFormat と同じ', keys['formatKinds'] == ['', 'number', 'datetime', 'text'])
rec('⑤ 日付の見本を持つ（手で書いてもよいが、選べる）', len(doc['datePatterns']) >= 4 and 'yyyy/MM/dd' in doc['datePatterns'])

# **画面へ写していないこと**（§9.163）。写すと書式を1つ足すたびに2箇所直す。
js = open(os.path.join(ROOT, 'static', 'js', 'master', 'master-maint.js'), encoding='utf-8').read()
# **見分けの付く呼び名だけを見る**——`数値`や`文字`は操業データ項目マスタの
# `[型]`の選択肢でもあるので、それを数えると常に落ちる（意味のない網）。
leaked = [lb for lb in label['cellKinds'] + ['日付・時刻'] if lb in js]
rec('⑤ 呼び名を画面へ書き写していない（語彙はサーバーが答える）', not leaked and '日付・時刻' in label['formatKinds'], leaked)

# ---- ⑥ 候補は「軸の名前と値」だけを名乗る（§9.277）-----------------------------
# §9.274 では `row`/`col` という**置き場つきの名前**を名乗っており、
# 「板厚は行・MINは列」という**決め打ちの1通り**しか作れなかった。
# いまは `axes`（軸の名前→値）だけを返し、**置き場は盤が決める**。
groups = doc['catalog']
stat = next((g['items'] for g in groups if g['group'] == '測定した値の統計'), [])
axes = {x['path']: x.get('axes') for x in stat}
rec('⑥ 統計の候補は軸を「名前→値」で名乗る（盤の「表に組む」がこれを見る）',
    axes.get('stat.thickness.min') == {'項目': '板厚', '集計': 'MIN'}
    and all(isinstance(a, dict) and a and set(a) <= set(doc['pivotAxes']) for a in axes.values()), len(axes))
# 軸の並び順が**既定の置き場**を決める（1つ目が行・残りが列）。
rec('⑥ 軸の語彙と並び順はサーバーが持つ', doc['pivotAxes'] == ['対象', '項目', '集計'] and doc['axisLot'] == '対象', doc['pivotAxes'])
# 繰り返しの**向き**（縦に積む／横に並べる）。**既定は縦**——これまでの見え方を黙って変えない。
rec('⑥ 繰り返しの向きは2つで、既定は縦に積む', len(keys['repeatDirs']) == 2 and keys['repeatDirs'][0] == '', doc['repeatDirs'])
# 軸を名乗らない群もある（そこは表に組めない、と画面が言える）
others = [x for g in groups if g['group'] != '測定した値の統計' for x in g['items']]
rec('⑥ 候補の一覧でも軸が届く／軸を持たない群と見分けが付く', bool(stat) and bool(others) and not any(x.get('axes') for x in others))
# **置き場は候補が持たない**（§9.277）——`row`/`col`を返していた頃は
# 行と列を入れ替えられず、3つ目の軸（対象）も足せなかった。
placed = [x['path'] for x in stat + others if x.get('row') or x.get('col')]
rec('⑥ 候補は置き場（行／列）を持たない——決めるのは盤', not placed, placed[:3])

# ==========================================================
# ⑦ 同じ名前の塊を2つ置かせない（§9.282、利用者の報告「帳票ブロック
#    マスタでは正しく再現して表示もするのに、紙の帳票レイアウトだと、
#    全然違う表を持ってくる」）
# ----------------------------------------------------------
# 紙は塊を**名前で**引く（並び・幅・高さ・出す/出さないが全部その鍵）。
# 自作の行に既定の塊と同じ名前が入ると、紙はどちらを出すか決められず、
# 先に見つけたほうを出して**もう片方を隠す**。しかも`/api/report-block-master`
# は`組み込みキー`を渡さないので、既定の名前でPOSTすると**空の組み込みキーを
# 持つ別の行**ができる——盤ではその行を編集していて正しく見えるのに、紙は
# 既定の塊のほうを出す（＝「盤は合っているのに紙が別物」）。入口で断る。
# ==========================================================
dup = doc['builtinKeys'][0]
code, out = _post('/api/report-block-master', {'equipment': 'テスト設備A', 'name': dup,
                                                'content': '[{"kind":"value","path":"basic.lotNo","label":"ロット"}]'})
err = out.get('error', '')
rows = [r for r in _doc()['items'] if r['name'] == dup and not r['builtin']]
rec('⑦ 既定の塊と同じ名前では新しい行を作れない', code == 400 and bool(err) and not rows,
    (code, err[:40], len(rows)))
rec('⑦ 断り方は「なぜ」と「どうすれば」を言う（§4）',
    ('画面がもともと持っている' in err) and ('違う名前' in err), err[:80])
# 既定の行そのものは今までどおり編集できる（名前を鍵にした引き当て）
base = [r for r in _doc()['items'] if r['name'] == dup and r['builtin']]
code2, out2 = _post('/api/report-block-master/update', {'id': base[0]['id'], 'name': dup, 'span': 6}) if base else (0, {})
rec('⑦ 既定の塊そのもの（組み込みキーつき）は今までどおり直せる', bool(base) and code2 == 200 and out2.get('ok'),
    (code2, out2.get('error', '')))

# ==========================================================
# ⑧ 品質等級の呼び名は画面とそろっている（§9.285 ②）
# ==========================================================
# 記録は`qualityGrades[<呼び名>]`（`measure-view.js`の
# `QUALITY_GRADE_SOURCE`が書く）。候補の綴りがずれると、**選んでも必ず空欄**に
# なる（§CLAUDE 6「見本が嘘をつく」の裏返し）。**目で数えないこと**——
# 呼び名は12個あり、片方だけ直した状態が作れる。
_read = lambda *p: open(os.path.join(ROOT, *p), encoding='utf-8').read()
VOCAB = json.loads(_read('desktop', 'core', 'src', 'report_block_vocab.json'))
_m = re.search(r'const QUALITY_GRADE_SOURCE=\{(.*?)\n\};', _read('static', 'js', 'measure', 'measure-view.js'), re.S)
_screen = set(re.findall(r"'([^']+)':\[", _m.group(1))) if _m else set()
_server = set(VOCAB['qualityGrades'])
rec('⑧ 品質等級の呼び名がサーバーと画面でそろっている', bool(_screen) and _screen == _server, sorted(_screen ^ _server))
# 母材の道（§9.285 ②）。**記録の置き場は`mother.<キー>`**——組み込みキーの
# 綴りは`motherManual`だが、`collect()`は`[data-mother]`を見て`mother.manual`へ
# 書く。候補が`settings.motherManual`を答えていたため、実データでは必ず空だった。
_keys = set(re.findall(r'data-mother="([^"]+)"', _read('templates', 'index.html')))
_paths = VOCAB['builtinPaths']
_mapped = {v.split('.', 1)[1] for v in _paths.values() if v.startswith('mother.')}
rec('⑧ 母材の組み込みキーは記録の置き場（mother.<キー>）へ読み替える', _keys and _keys == _mapped, (sorted(_keys), sorted(_mapped)))
rec('⑧ 記録に残らない欄は読み替えの表にも候補にも出さない',
    all(k not in _paths for k in VOCAB['unrecordedBuiltins'])
    and not any(x['path'].endswith('.' + k) for k in VOCAB['unrecordedBuiltins'] for x in others), VOCAB['unrecordedBuiltins'])

ng = [x for x in R if not x[1]]
print('\n=== SUMMARY ===')
print('%d/%d passed' % (len(R) - len(ng), len(R)))
for n, _o, d in ng:
    print(' -', n, d)
sys.exit(1 if ng else 0)
