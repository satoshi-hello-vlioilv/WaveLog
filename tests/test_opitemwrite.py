# -*- coding: utf-8 -*-
"""操業データ項目マスタの「項目の登録・更新・削除」の書き手（Rust・§9.761）。

書く口はぜんぶ HTTP（Rust の入口）を通す。固定するのは**Python 版（`tests/lib/operation_item_oracle.py`・凍結した答え）と
同じ操作を流して、答え（成功・断りの文）も表の中身も同じになること**:

  1. 語彙: Rust の口（`/__core/operation/item` の `vocab`）が並べる語彙・列の並びが Python の定数と同じ
  2. 登録: 名前だけで既定の行ができる・全部の欄を渡したときの保存形・空の名前は断る・数が読めないときの断りの文
  3. 値の整え方: 欄ごとに語彙の外・空白・全角・文字の数・真偽の形を流して、保存された行が Python 版と同じ
  4. 渡していない欄は今の値を残す（12個）・IDを持たない保存は同じ（設備名，項目名）の行を直す（残す欄が無く既定へ戻る）
  5. 更新: IDが要る・無い行のIDでも断らない・並びを渡さなければ今の値
  6. 名前の変更は帳票ブロックの `settings.opData.<項目名>` も付け替える（件数と文を言う）
  7. 削除
"""
import os, sys, json, tempfile, urllib.request, urllib.error
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
sys.path.insert(0, os.path.join(ROOT, 'tests', 'lib'))
from backend.db_access import connect                      # noqa: E402
from backend.flags import flag_of, text_or                 # noqa: E402
from backend.repositories import operation_repo as op      # noqa: E402
import operation_item_oracle as oi                         # noqa: E402

B = 'http://127.0.0.1:5029'
R = []


def rec(n, ok, d=''):
    R.append(bool(ok)); print(('PASS' if ok else 'FAIL') + ': ' + n + (' -- ' + str(d)[:300] if d else ''))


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


SFX = str(os.getpid())
P = 'ZI' + SFX
IT = '/api/operation-item-master'
get(IT)                                           # 表と列を揃える（読む側が作る・Python）
master = get('/api/equipment-master')['master_path']
AUDIT = {'登録者ID', '更新者ID', '登録日時', '更新日時', '項目ID'}

tmp = connect(Path(tempfile.mkdtemp()) / 'o.sqlite3', False, 'sqlite')
oi.ensure_item_table(tmp)
rs = connect(Path(master), False)                  # 実物のマスタ（片付けと中身の読みだけに使う）
ids = {}                                           # 名前 -> (Rust の行ID, Python 版の行ID)


def rows_of(cn, pred, drop=()):
    out = []
    for d in oi.ITEM_DEF.fetch(cn):
        if pred(str(d['項目名'] or '')):
            out.append(json.dumps({k: v for k, v in d.items() if k not in AUDIT and k not in drop}, ensure_ascii=False, sort_keys=True, default=str))
    return sorted(out)


def _diff(a, b):
    """食い違った行の（項目名，列，Rust，Python）を先頭3つ。"""
    out = []
    ra = {json.loads(x)['項目名']: json.loads(x) for x in a}
    rb = {json.loads(x)['項目名']: json.loads(x) for x in b}
    for nm in sorted(set(ra) | set(rb)):
        x, y = ra.get(nm), rb.get(nm)
        if x is None or y is None:
            out.append((nm, '片方に無い', x is None, y is None))
            continue
        for k in x:
            if x[k] != y.get(k):
                out.append((nm, k, x[k], y.get(k)))
    return out[:4]


def same_tables(label, pred=None, need_rows=True, drop=()):
    pred = pred or (lambda n: n.startswith(P))
    a, b = rows_of(rs, pred, drop), rows_of(tmp, pred, drop)
    rec(label, a == b and (bool(a) or not need_rows), _diff(a, b) if a != b else len(a))


def to_kw(x):
    """Python 版の route が`item_upsert`へ渡していた引数（凍結）。"""
    g = x.get
    num = lambda v: (None if v in (None, '') else float(v))
    iv = lambda v: (None if v in (None, '') else int(v))
    name = str(g('name') or '').strip()
    return dict(
        equipment=g('equipment') or '*', group=g('group') or '', name=name, order=iv(g('order')),
        kind=g('type') or '文字', decimals=iv(g('decimals')), vmin=num(g('min')), vmax=num(g('max')),
        choice=g('choice') or '', unit=g('unit') or '', required=bool(g('required')), note=g('note') or '',
        enabled=(True if g('enabled') is None else bool(g('enabled'))),
        item_id=(int(g('id')) if g('id') not in (None, '') else None),
        place=g('place'), span=g('span'), fold=bool(g('fold')), show_when=g('showWhen'), widget=g('widget'),
        initial=g('initial'), free_text=bool(g('freeText')), step=g('step'), unit_place=g('unitPlace'),
        align=g('align'), value_format=g('valueFormat'), digits=g('digits'), role=g('role'), look=g('look'),
        layout=g('layout'), group_span=g('groupSpan'), dummy=g('dummy'), no_blank=g('noBlank'),
        min_from=g('minFrom'), max_from=g('maxFrom'), source_note=g('sourceNote'), auto_value=g('autoValue'),
        auto_formula=g('autoFormula'), record_show=g('recordShow'), choice_order=g('choiceOrder'),
        blank_tint=g('blankTint'), round_mode=g('roundMode'),
        inline_add=flag_of(text_or(x, 'inlineAdd')))


def py_save(b, update=False):
    try:
        if update and b.get('id') in (None, ''):
            return False, '更新対象IDがありません。'
        if not str(b.get('name') or '').strip():
            return False, '項目名を入力してください。'
        return True, oi.item_upsert(tmp, 'u', **to_kw(b))
    except ValueError as e:
        return False, str(e)


def save(label, body, update=False, id_of=None, name=None, expect_ok=None, quiet=False):
    """同じ操作を Rust（HTTP）と Python 版へ流し、成功か断りか・断りの文が同じことを見る。"""
    b = dict(body)
    pb = dict(body)
    if id_of:
        b['id'], pb['id'] = ids[id_of]
    code, r = post(IT + ('/update' if update else ''), b)
    ok_py, v = py_save(pb, update)
    ok_rs = code == 200
    same = ok_rs == ok_py and (ok_rs or r.get('error') == v)
    if expect_ok is not None:
        same = same and ok_rs == expect_ok
    if ok_rs and ok_py and name:
        ids[name] = (r.get('id'), v)
    if not quiet or not same:
        rec(label, same, (code, r, v) if not same else '')
    return r if ok_rs else None


def cleanup():
    for cn in (rs, tmp):
        cn.execute('DELETE FROM [操業データ項目マスタ] WHERE [項目名] LIKE ?', [P + '%']); cn.commit()


def top_order(cn):
    return cn.execute('SELECT MAX([表示順]) FROM [操業データ項目マスタ]').fetchone()[0] or 0


FULL = dict(equipment='ラインA', group=' 群1 ', type='数値', decimals='2', min='0.5', max=99, choice=' 選択肢X ', unit=' kg ',
            required=1, note=' メモ ', enabled=False, place=' 母材 ', span='6', fold=1, showWhen=['a', ' b ', ''],
            widget='ラジオ', initial=7, freeText=1, step='0.25', unitPlace='内部', align='右', valueFormat='3桁区切り',
            digits='3.9', role='operator', look='色:青|形:丸|大きさ:大', layout='縦', groupSpan=99, dummy=1, noBlank=1,
            minFrom='equipment.maxStrips', maxFrom='bad', sourceNote='名前の横', autoValue=' key ', autoFormula=' [a]*2 ',
            recordShow=False, choiceOrder='よく使う順', blankTint='teal', roundMode='切り上げ', inlineAdd='入れる')
try:
    post('/api/access-mode', {'mode': 'edit'})
    # ---- 1 語彙 ----
    code, v = post('/__core/operation/item', {'op': 'vocab'})
    v = v.get('vocab', {})
    mine = {
        'PLACES': list(op.PLACES), 'SPANS': list(op.SPANS), 'DEFAULT_SPAN': op.DEFAULT_SPAN, 'GRID_COLS': op.GRID_COLS,
        'WIDGETS': list(op.WIDGETS), 'LAYOUTS': list(op.LAYOUTS), 'UNIT_PLACES': list(op.UNIT_PLACES),
        'ALIGNS': list(op.ALIGNS), 'VALUE_FORMATS': list(op.VALUE_FORMATS), 'LOOK_COLORS': list(op.LOOK_COLORS),
        'LOOK_SHAPES': list(op.LOOK_SHAPES), 'LOOK_SIZES': list(op.LOOK_SIZES),
        'LOOK_SHAPE_ALIASES': [list(x) for x in op.LOOK_SHAPE_ALIASES.items()],
        'LOOK_DEFAULT': [op.LOOK_DEFAULT['color'], op.LOOK_DEFAULT['shape'], op.LOOK_DEFAULT['size']],
        'ROLE_KEYS': list(op.ROLE_KEYS), 'CHOICE_ORDERS': list(op.CHOICE_ORDERS), 'BLANK_TINTS': list(op.BLANK_TINTS),
        'ROUND_MODES': list(op.ROUND_MODES), 'SOURCE_NOTE_PLACES': list(op.SOURCE_NOTE_PLACES),
        'ITEM_TYPES': list(op.ITEM_TYPES), 'LIMIT_SOURCE_KEYS': list(op.LIMIT_SOURCE_KEYS),
        'columns': list(op.ITEM_DEF.all_names()),
    }
    for k, want in mine.items():
        rec('語彙 ' + k + ' が Python と同じ', v.get(k) == want, (v.get(k), want) if v.get(k) != want else '')

    # ---- 2 登録 ----
    top_rs, top_py = top_order(rs), top_order(tmp)
    save('名前だけで登録できる（既定の行）', {'name': P + 'min'}, expect_ok=True, name='min')
    same_tables('既定の行が Python 版と同じ（並びは最大＋10）', drop=('表示順',))
    a, b = rs.execute('SELECT [表示順] FROM [操業データ項目マスタ] WHERE [項目名]=?', [P + 'min']).fetchone()[0], tmp.execute('SELECT [表示順] FROM [操業データ項目マスタ] WHERE [項目名]=?', [P + 'min']).fetchone()[0]
    rec('並びの既定は表全体の最大＋10', a == top_rs + 10 and b == top_py + 10, (a, top_rs, b, top_py))
    save('空の名前は断る', {'name': '  '}, expect_ok=False)
    save('全部の欄を渡して登録する', dict(FULL, name=P + 'full', order=5), expect_ok=True, name='full')
    same_tables('保存形が Python 版と同じ（空白・語彙・数・真偽）')
    for bad in ({'order': 'x'}, {'decimals': 'a.b'}, {'min': 'abc'}, {'max': 'zz'}, {'id': 'q'}):
        save('読めない数は断る ' + json.dumps(bad), dict(bad, name=P + 'bad'), update=False, expect_ok=False)
    same_tables('断った操作は何も書かない', pred=lambda n: n == P + 'bad', need_rows=False)

    # ---- 3 値の整え方（欄ごとに変な値を1つずつ） ----
    weird = {
        'type': ['選択', '整数', ' 正の数 ', 'zzz', '', None, 3],
        'place': ['準備', '入力内容', ' 母材 ', '品質情報の下', 'x', '', 5],
        'span': [1, 12, '6', ' 3 ', 6.9, 13, 0, 'x', True, None],
        'widget': ['ラジオ', ' 強調 ', 'x', '', None, 1],
        'layout': ['横1行', '3列', 'zzz', ''],
        'groupSpan': [3, '5', 99, -2, 'x', 0.5, None],
        'unitPlace': ['内部', '出さない', 'x', ''],
        'align': ['左', '中央', 'x', ''],
        'valueFormat': ['ゼロ埋め', '3桁区切り', 'x', ''],
        'digits': [1, 12, 13, 0, '4.9', 'x', '', None, True],
        'step': [0.5, '0.25', 0, -1, 'x', '', None, True],
        'role': ['operator', 'crewSize', 'x', ''],
        'look': ['色:赤', '形:角', '大きさ:大', '色:青|形:丸|大きさ:小', '色:既定|形:標準|大きさ:中', '色:x|形:y', '', {'color': '緑', 'shape': '丸', 'size': '小'}, {'color': 'x'}, '色:茶、形:角'],
        'minFrom': ['equipment.maxLineSpeed', 'x', ''],
        'sourceNote': ['出さない', 'x', ''],
        'choiceOrder': ['よく使う順', 'x'],
        'blankTint': ['gray', 'なし', 'x'],
        'roundMode': ['切り捨て', '四捨五入', 'x'],
        'showWhen': [['a', 'b'], ' a,b ', [], ['  '], None],
        'group': [' g ', '', None, 5],
        'unit': [' mm ', 0],
        'note': [' x ', '', 0],
        'initial': [0, 1.5, ' a '],
        'required': [0, 1, 'x', '', True, False],
        'fold': [0, 1, 'x', ''],
        'freeText': [0, 1, 'x', ''],
        'enabled': [0, 1, 'x', '', None, False],
        'dummy': [0, 1, False, True, ''],
        'noBlank': [0, 1, False, True],
        'recordShow': [0, 1, False, True, ''],
        'inlineAdd': ['入れる', '入れない', 'しない', '無効', 'x', '', 0, 1],
        'equipment': [' ラインB ', '', None, '*', 'A,B'],
        'min': [0, '1.5', ' 2 ', '', None],
        'decimals': [0, '3', 2.9, ''],
    }
    n = 0
    for key, vals in weird.items():
        for val in vals:
            n += 1
            nm = f'{P}w{n}'
            save(f'{key}={val!r}', {'name': nm, 'order': n, key: val}, expect_ok=True, name=nm, quiet=True)
    same_tables(f'欄ごとの変な値{n}通りの保存形が Python 版と同じ')

    # ---- 4 渡していない欄は今の値を残す ----
    save('全部の欄つきで登録', dict(FULL, name=P + 'keep', order=20), expect_ok=True, name='keep')
    save('備考だけ更新しても12個の欄・上書きは残る', {'name': P + 'keep', 'note': '直した'}, update=True, id_of='keep', expect_ok=True)
    same_tables('その結果が同じ')
    save('送った欄だけ変わる（ダミー・記録表示）', {'name': P + 'keep', 'dummy': 0, 'recordShow': 0}, update=True, id_of='keep', expect_ok=True)
    same_tables('その結果も同じ（記録表示は文字どおり false のときだけ「出さない」）')
    save('偽の記録表示 false は出さない', {'name': P + 'keep', 'recordShow': False}, update=True, id_of='keep', expect_ok=True)
    same_tables('その結果も同じ')
    save('IDを渡さない保存は同じ（設備名，項目名）の行を直す（残す欄が無く既定へ戻る）', {'name': P + 'keep', 'equipment': 'ラインA'}, expect_ok=True)
    same_tables('その結果も同じ')
    save('並びを渡さない更新は今の値のまま', {'name': P + 'keep'}, update=True, id_of='keep', expect_ok=True)
    same_tables('その結果も同じ')
    save('更新はIDが要る', {'name': P + 'keep'}, update=True, expect_ok=False)
    save('無い行のIDでも断らない（何も書かない）', {'name': P + 'ghost', 'id': 987654321}, update=True, expect_ok=True)
    same_tables('その結果も同じ（行は増えない）', pred=lambda n: n == P + 'ghost', need_rows=False)

    # ---- 5 名前の変更は帳票ブロックの参照も付け替える ----
    code, blk = post('/api/report-block-master', {'equipment': '*', 'name': 'ZZ項目参照' + SFX, 'content': '値=settings.opData.' + P + 'old\n別=settings.opData.' + P + 'oth'})
    save('付け替える相手の項目', {'name': P + 'old', 'order': 99}, expect_ok=True, name='old')
    code, r = post(IT + '/update', {'id': ids['old'][0], 'name': P + 'new'})
    rec('名前を変えると帳票の参照を1件付け替えて言う', code == 200 and r.get('renamedRefs') == 1 and ('「' + P + 'old」') in r.get('message', '') and '1件' in r.get('message', ''), (code, r))
    py_save({'id': ids['old'][1], 'name': P + 'new'})
    same_tables('その結果の項目の行も同じ')
    code, r = post(IT + '/update', {'id': ids['old'][0], 'name': P + 'new', 'note': 'x'})
    rec('名前が同じなら付け替えない（0件・文も足さない）', code == 200 and r.get('renamedRefs') == 0 and r.get('message') == '操業データの項目を保存しました。', (code, r))
    blocks = get('/api/report-block-master').get('items', [])
    mineb = [x for x in blocks if x.get('name') == 'ZZ項目参照' + SFX]
    rec('帳票の内容が新しい名前に変わり、別の参照は残る', bool(mineb) and mineb[0].get('content') == '値=settings.opData.' + P + 'new\n別=settings.opData.' + P + 'oth', mineb[:1])
    if mineb:
        post('/api/report-block-master/delete', {'id': mineb[0].get('id')})

    # ---- 6 削除 ----
    code, r = post(IT + '/delete', {})
    rec('削除はIDが要る', code == 400 and r.get('error') == '削除対象IDがありません。', (code, r))
    code, r = post(IT + '/delete', {'id': 'x'})
    rec('読めないIDは断る', code == 400, (code, r))
    n_before = len(rows_of(rs, lambda n: n.startswith(P)))
    code, r = post(IT + '/delete', {'id': ids['min'][0]})
    n_after = len(rows_of(rs, lambda n: n.startswith(P)))
    rec('削除できる（1件）', code == 200 and r.get('deleted') == 1 and n_before - n_after == 1, (code, r))
    code, r = post(IT + '/delete', {'id': ids['min'][0]})
    rec('もう無い行は0件で成功', code == 200 and r.get('deleted') == 0, (code, r))
finally:
    try:
        cleanup()
    except Exception as e:                   # 理由を残す
        print('後片付けに失敗:', e)
    post('/api/access-mode', {'mode': 'edit'})
print(f'{sum(R)} PASS / {len(R) - sum(R)} FAIL')
sys.exit(0 if all(R) else 1)
