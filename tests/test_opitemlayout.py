# -*- coding: utf-8 -*-
"""操業データ項目マスタの並び・群・記録配置の書き手（Rust・§9.762）。

Python 版（`tests/lib/operation_item_oracle.py`・凍結した答え）と同じ操作を HTTP（Rust の入口）へ流して、
答え（保存した数・文）も表の中身（設備別レイアウトは中の JSON で）も同じになることを見る:

  1. 並び（共通）: 席の入れ替え・必須・出す/出さない・畳み・開く条件・読めないIDは飛ばす
  2. 並び（設備を選んで）: 共通の行を書き換えない・共通と同じ値は上書きに残さない・触った鍵だけ重ねる
  3. 記録配置: 出す/出さない・記録群・渡した順の10刻み・follow は並びを空へ戻す・無い行も1と数える
  4. 群のふるまい（共通・設備を選んで）: 渡した欄だけ書く（群幅・ダミーは渡したときだけ）・効いている群で引く
  5. 断り: items が配列でない・群が無い
"""
import os, sys, json, tempfile, urllib.request, urllib.error
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
sys.path.insert(0, os.path.join(ROOT, 'tests', 'lib'))
from backend.db_access import connect                      # noqa: E402
from backend.flags import flag_of, text_or                 # noqa: E402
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
            row = {k: v for k, v in d.items() if k not in AUDIT and k not in drop}
            if row.get('設備別レイアウト'):                     # 中の JSON で比べる（書き方の違いは見ない）
                row['設備別レイアウト'] = json.loads(row['設備別レイアウト'])
            out.append(json.dumps(row, ensure_ascii=False, sort_keys=True, default=str))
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



LY, RL, GR = IT + '/layout', IT + '/record-layout', IT + '/group'
EQ = 'ラインA' + SFX
G1, G2 = P + 'G1', P + 'G2'


def side(rows, idx):
    """Rust 側 (0) か Python 版 (1) のIDへ読み替えた行。名前のままの id はそのまま。"""
    out = []
    for r in rows:
        r = dict(r)
        if isinstance(r.get('id'), str) and r['id'] in ids:
            r['id'] = ids[r['id']][idx]
        out.append(r)
    return out


def both(label, url, body, py, need=True, eq_text=True):
    """Rust（HTTP）と Python 版へ同じ操作。保存した数と文が同じで、表の中身も同じこと。"""
    b = dict(body)
    if 'items' in b:
        b['items'] = side(b['items'], 0)
    code, r = post(url, b)
    try:
        pv = py(side(body['items'], 1) if 'items' in body else None)
    except ValueError as e:
        pv = str(e)
    ok = code == 200
    rec(label + '（保存した数）', ok and r.get('saved') == pv, (code, r, pv))
    same_tables(label + '（表の中身）', need_rows=need)
    return r


try:
    post('/api/access-mode', {'mode': 'edit'})
    # ---- 材料: 共通の行3つ＋その設備だけの行1つ ----
    names = {}
    for key, (order, grp, place, span, eqp) in {
            'a': (10, G1, '準備', 4, '*'), 'b': (20, G1, '準備', 6, '*'), 'c': (30, G2, '入力内容', 4, '*'),
            'd': (40, G2, '入力内容', 3, EQ)}.items():
        names[key] = P + key
        save('材料 ' + key, {'name': P + key, 'order': order, 'group': grp, 'place': place, 'span': span, 'equipment': eqp,
                            'showWhen': ['x', 'y'] if key == 'a' else '', 'dummy': key == 'c'}, expect_ok=True, name=key, quiet=True)
    save('並びが同じ席のもう1行', {'name': P + 'e', 'order': 20, 'group': G1}, expect_ok=True, name='e', quiet=True)
    same_tables('材料が Python 版と同じ')

    # ---- 1 並び（共通） ----
    rows1 = [{'id': 'c', 'group': ' ' + G2 + ' ', 'span': 8, 'place': '母材', 'required': 1, 'enabled': False, 'fold': 1, 'showWhen': ['a', ' b ']},
             {'id': 'a', 'group': G1, 'span': '5', 'place': 'x', 'enabled': True, 'showWhen': 'k'},
             {'id': 'b', 'group': '', 'place': '入力内容', 'required': 0, 'enabled': 0},
             {'id': 'e', 'group': G1}]
    both('並び（共通・席の入れ替え）', LY, {'items': rows1}, lambda it: oi.item_layout_save(tmp, 'u', it, equipment=''))
    both('読めないIDと無いIDは飛ばす', LY, {'items': [{'id': 'x'}, {'id': None}, {'group': 'g'}, {'id': 987654321, 'group': 'g'}, {'id': 'a', 'group': G2}]},
         lambda it: oi.item_layout_save(tmp, 'u', it, equipment=''))
    code, r = post(LY, {'items': []})
    rec('空の並びは0件', code == 200 and r.get('saved') == 0, (code, r))
    code, r = post(LY, {'items': 'x'})
    rec('配列でなければ断る', code == 400 and r.get('error') == 'items（並び）がありません。', (code, r))
    code, r = post(LY, {'items': [{'id': ids['e'][0], 'group': G1}], 'equipment': ''})
    rec('設備なしの文（共通）', code == 200 and '共通（すべての設備）' in r.get('message', ''), r)

    # ---- 2 並び（設備を選んで） ----
    rows2 = [{'id': 'a', 'group': G1, 'span': 5, 'place': '準備', 'fold': 0, 'showWhen': ['x', 'y']},    # 共通と同じ値が混じる
             {'id': 'b', 'group': G2, 'span': 6, 'place': '入力内容', 'fold': 1, 'showWhen': 'p,q'},
             {'id': 'd', 'group': G2, 'span': 3, 'place': '入力内容'}]
    both('並び（設備を選んで）', LY, {'items': rows2, 'equipment': EQ}, lambda it: oi.item_layout_save(tmp, 'u', it, equipment=EQ))
    both('同じ操作をもう一度（上書きは増えない）', LY, {'items': rows2, 'equipment': EQ}, lambda it: oi.item_layout_save(tmp, 'u', it, equipment=EQ))
    rows3 = [{'id': 'b', 'group': G1, 'span': 6, 'place': '準備', 'fold': 0, 'showWhen': ''}]
    both('共通へ戻る値は上書きから落ちる', LY, {'items': rows3, 'equipment': EQ}, lambda it: oi.item_layout_save(tmp, 'u', it, equipment=EQ))
    code, r = post(LY, {'items': [{'id': 987654321, 'group': G1}], 'equipment': EQ})
    rec('設備ありの文', code == 200 and EQ in r.get('message', '') and r.get('equipment') == EQ, r)

    # ---- 3 記録配置 ----
    rows4 = [{'id': 'a', 'show': False, 'group': ' 記録群 '}, {'id': 'x'}, {'id': 'b', 'show': True, 'follow': True},
             {'id': 987654321, 'show': True}, {'id': 'c', 'group': '', 'follow': 0}]
    both('記録配置（無い行も1と数える・読めないIDは飛ばす）', RL, {'items': rows4}, lambda it: oi.record_layout_save(tmp, 'u', it))
    code, r = post(RL, {'items': 5})
    rec('記録配置: 配列でなければ断る', code == 400 and r.get('error') == 'items（配置）がありません。', (code, r))

    # ---- 4 群のふるまい ----
    def grp(body, **kw):
        """Python 版は route が渡していた引数へ直して呼ぶ。"""
        return lambda _it: oi.group_flags_save(tmp, 'u', body.get('place'), body['group'], bool(body.get('fold')), body.get('showWhen'),
                                               body.get('groupSpan'), body.get('dummy'), equipment=str(body.get('equipment') or '').strip())
    for label, b in [
            ('群（畳む・開く条件）', {'group': G1, 'place': '準備', 'fold': 1, 'showWhen': ['a', 'b']}),
            ('群（群幅とダミーも渡す）', {'group': G1, 'place': '準備', 'fold': 0, 'showWhen': '', 'groupSpan': 99, 'dummy': 1}),
            ('群（群幅だけ渡さない＝今の値のまま）', {'group': G1, 'place': '準備', 'fold': 1, 'showWhen': 'z'}),
            ('群（置き場が語彙の外なら準備）', {'group': G1, 'place': 'x', 'fold': 1}),
            ('群（別の置き場の群には当たらない）', {'group': G2, 'place': '準備', 'fold': 1}),
            ('群（設備を選んで・上書きへ）', {'group': G2, 'place': '入力内容', 'fold': 1, 'showWhen': 'm', 'groupSpan': 6, 'equipment': EQ}),
            ('群（設備を選んで・共通と同じなら落ちる）', {'group': G1, 'place': '準備', 'fold': 0, 'showWhen': '', 'equipment': EQ}),
            ('群（設備を選んで・ダミー）', {'group': G1, 'place': '準備', 'fold': 0, 'dummy': True, 'equipment': EQ}),
    ]:
        both(label, GR, b, grp(b), need=True)
    code, r = post(GR, {'group': '  ', 'place': '準備'})
    rec('群が無ければ断る', code == 400 and r.get('error') == '群がありません。', (code, r))
finally:
    try:
        cleanup()
    except Exception as e:                   # 理由を残す
        print('後片付けに失敗:', e)
    post('/api/access-mode', {'mode': 'edit'})
print(f'{sum(R)} PASS / {len(R) - sum(R)} FAIL')
sys.exit(0 if all(R) else 1)
