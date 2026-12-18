# -*- coding: utf-8 -*-
"""刃組基準値・刃選択・保持方式の3表の書き手（Rust・§9.757）。

書く口はぜんぶ HTTP（Rust の入口）を通す。固定するのは**Python 版（`tests/lib/bladestandard_oracle.py`・凍結した答え）と
同じ操作を流して、答え（成功・断りの文・保存した行数）も表の中身も同じになること**:

  1. 刃組基準値: 1設備1行（綴りの違う設備名でも同じ行）・渡した鍵だけ書く・呼び名（できない）・位置（LEFT→左）・空欄は未設定・
     備考・「すべての設備」と空の設備は断る・消せる
  2. 刃選択: カテゴリ／刃厚の表を丸ごと置き換え・条件の整え方（使えない列は落ちる・source.<列名>・または・範囲・長すぎる値）・
     既定行は最後に1つ・答えの整え方・旧い決まりの行も消える・未登録へ戻せる・表の名前違い／行なしは断る
  3. 保持方式: 丸ごと置き換え・知らない保持方式はゴムリング・材質はフィンガーの行だけ・設備が空なら断る（「すべての設備」は断らない）・
     未登録へ戻せる
  4. 表の用意の口: 3表も何度呼んでも同じ
"""
import os, sys, json, sqlite3, tempfile, urllib.request, urllib.error
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
sys.path.insert(0, os.path.join(ROOT, 'tests', 'lib'))
from backend.db_access import connect                      # noqa: E402
from backend.flags import text_or                          # noqa: E402
from backend.repositories import bladeset_repo as bs       # noqa: E402
import bladestandard_oracle as ost                         # noqa: E402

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


SFX = str(os.getpid())
EQ = 'ZR設備' + SFX
EQ_FULL = 'ｚｒ設備' + SFX           # 全角小文字でも同じ設備
master = get('/api/equipment-master')['master_path']
TABLES = (bs.STANDARD_DEF, bs.BLADEPICK_DEF, bs.HOLDPICK_DEF)
AUDIT = {'登録者ID', '更新者ID', '登録日時', '更新日時'}

# 一時の Python 側（凍結した答え）
tmp = connect(Path(tempfile.mkdtemp()) / 'o.sqlite3', False, 'sqlite')
for d in TABLES:
    d.create(tmp)

ids = {}          # 名前 -> (Rust の行ID, Python 版の行ID)


def canon(x):
    out = {}
    for k, v in x.items():
        if k.endswith('JSON') and isinstance(v, str):
            try:
                v = json.dumps(json.loads(v), ensure_ascii=False, sort_keys=True)
            except ValueError:
                pass
        out[k] = v
    return json.dumps(out, ensure_ascii=False, sort_keys=True, default=str)


def rust_rows(d):
    with sqlite3.connect(master) as c:
        c.row_factory = sqlite3.Row
        try:
            rows = [dict(r) for r in c.execute(f'SELECT * FROM [{d.table}]')]
        except sqlite3.OperationalError:
            rows = []
    return sorted(canon({k: v for k, v in x.items() if k not in AUDIT and k != d.key}) for x in rows if bs._same_eq(x.get('設備名'), EQ))


def py_rows(d):
    return sorted(canon({k: v for k, v in x.items() if k not in AUDIT and k != d.key}) for x in d.fetch(tmp) if bs._same_eq(x.get('設備名'), EQ))


def same_tables(label, need_rows=True):
    bad, total = [], 0
    for d in TABLES:
        a, b = rust_rows(d), py_rows(d)
        total += len(a)
        if a != b:
            bad.append((d.table, a[:3], b[:3]))
    # 両方が空なら「同じ」は何も言っていない（空の突き合わせで通さない）
    rec(label, not bad and (total > 0 or not need_rows), bad[:1] or total)


def py_call(fn):
    try:
        return True, fn()
    except ValueError as e:
        return False, str(e)


def both(label, path, body, py, key=None, expect_ok=None, name=None, id_of=None):
    """同じ操作を Rust（HTTP）と Python 版へ流し、成功か断りか・断りの文・数（`key`）が同じことを見る。"""
    b = dict(body)
    if id_of:
        b['id'] = ids[id_of][0]
    code, r = post(path, b)
    ok_py, v = py_call(lambda: py(ids[id_of][1] if id_of else None))
    ok_rs = code == 200
    same = ok_rs == ok_py and (not ok_rs and r.get('error') == v or ok_rs)
    if ok_rs and ok_py and key:
        same = same and r.get(key) == v
    if expect_ok is not None:
        same = same and ok_rs == expect_ok
    if ok_rs and ok_py and name:
        ids[name] = (r.get('id'), v)
    rec(label, same, (code, r, v) if not same else '')
    return r if ok_rs else None


def std_py(x):
    values = {k: text_or(x, k) for k in bs.STANDARD_DEFAULTS if k in x or (k + 'Text') in x}
    return lambda i: ost.standard_upsert(tmp, 'u', equipment=x.get('equipment'), values=values, note=x.get('note'), standard_id=i)[0]


def pick_py(x):
    if x.get('reset') is True:
        return lambda i: ost.pick_reset(tmp, x.get('equipment'), x.get('table'))
    return lambda i: ost.pick_replace(tmp, 'u', x.get('equipment'), x.get('table'), x['rows'], x.get('cols'))


def hold_py(x):
    if x.get('reset') is True:
        return lambda i: ost.hold_reset(tmp, x.get('equipment'))
    return lambda i: ost.hold_replace(tmp, 'u', x.get('equipment'), x['rows'], x.get('cols'))


def cond(field, op, value='', **kw):
    return {'field': field, 'op': op, 'value': value, **kw}


try:
    post('/api/access-mode', {'mode': 'edit'})
    # ---- 1 刃組基準値 ----
    ST = '/api/bladeset-standard-master'
    x = {'equipment': EQ, 'arborLen': '1600', 'canNakanuki': 'できない', 'viewDatumPos': 'LEFT', 'grindCycleDays': '45.9',
         'newDia': '', 'sideNameOS': '操作側', 'sideNameDS': '', 'note': 'メモ'}
    both('基準値を登録できる', ST, x, std_py(x), name='s1', expect_ok=True)
    same_tables('登録のあと表の中身が Python 版と同じ')
    x = {'equipment': EQ_FULL, 'gapMax': 4, 'integLube': True, 'canNakanukiText': 'できる'}
    both('綴りの違う設備名でも同じ行を更新する（1設備1行）', ST, x, std_py(x), expect_ok=True)
    same_tables('同じ設備の2行目は作らない・渡していない鍵は今の値のまま')
    n = len([r for r in rust_rows(bs.STANDARD_DEF)])
    rec('同じ設備の行は1行のまま', n == 1, n)
    x = {'equipment': EQ, 'datumSide': 'OS', 'viewDatumPos': 'どこか', 'pushTarget': 'あ', 'note': ''}
    both('知らない鍵は書かない・読めない位置と数は未設定へ・備考は空へ', ST, x, std_py(x), expect_ok=True)
    same_tables('その結果も同じ')
    x = {'equipment': EQ, 'integLube': '', 'canNakanuki': None, 'sideNameDS': None}
    both('真偽の空欄は未設定（更新）', ST + '/update', x, std_py(x), id_of='s1', expect_ok=True)
    same_tables('真偽の空欄の結果も同じ')
    for lab, eqv in (('「すべての設備」は断る', '*'), ('設備が空なら断る', '')):
        x = {'equipment': eqv, 'arborLen': 1}
        both(lab, ST, x, std_py(x), expect_ok=False)
    x = {'equipment': EQ, 'arborLen': 1}
    code, e = post(ST + '/update', x)
    rec('更新でIDなしは400', code == 400 and e.get('error') == '更新対象IDがありません。', (code, e))
    code, e = post(ST + '/update', {**x, 'id': 987654321})
    ok_py, v = py_call(lambda: ost.standard_upsert(tmp, 'u', equipment=EQ, values={'arborLen': 1}, standard_id=987654321))
    rec('無い行の更新は断る（文も同じ）', code == 400 and not ok_py and e.get('error') == v, (code, e, v))
    code, e = post(ST + '/delete', {})
    rec('削除でIDなしは400', code == 400 and e.get('error') == '削除対象IDがありません。', (code, e))
    code, d = post(ST + '/delete', {'id': ids['s1'][0]})
    ost.standard_delete(tmp, ids['s1'][1])
    rec('基準値を消せる', code == 200 and d.get('ok') is True and '既定値に戻ります' in d.get('message', ''), (code, d))
    same_tables('消したあと表の中身が Python 版と同じ（どちらも空）', need_rows=False)
    rec('消したあと設備の行が無い', not rust_rows(bs.STANDARD_DEF))

    # ---- 2 刃選択 ----
    PK = '/api/bladeset/blade-pick'
    rows = [
        {'conditions': [cond('thickness', 'ge', '2'), cond('thickness', 'lt', '9', **{'or': True}), cond('category', 'eq', 'x'),
                        cond('source.品種', 'contains', 'AB'), cond('bogus', 'eq', '1'), cond('strips', 'between', '1', value2='9'),
                        cond('material', 'empty', 'zzz'), cond('lotNo', 'nope', '1'), cond('temper', 'eq', 'x' * 300)],
         'answer': '専用刃', 'group': 'B', 'note': 'あ' * 250},
        {'conditions': [cond('strips', 'ge', '20')], 'answer': 'へんな', 'group': 'Z'},
        {'conditions': [], 'answer': '専用刃', 'group': 'Q', 'note': '最初の既定'},
        {'conditions': [], 'answer': '通常刃', 'group': 'W', 'note': '最後の既定'},
        'ゴミ', 3, None,
    ]
    x = {'equipment': EQ, 'table': 'category', 'rows': rows, 'cols': ['strips', 'hold', 'strips', 'source.x', 'nope', 'thickness']}
    both('カテゴリの表を保存できる', PK, x, pick_py(x), key='rows', expect_ok=True)
    same_tables('カテゴリの表の中身が Python 版と同じ')
    x = {'equipment': EQ, 'table': 'thickness', 'rows': [
        {'conditions': [cond('category', 'eq', '専用刃'), cond('hold', 'eq', 'フィンガー')], 'answer': '5.50'},
        {'conditions': [cond('thickness', 'lt', '1')], 'answer': '0'},
        {'conditions': [cond('thickness', 'lt', '2')], 'answer': 'abc'},
        {'conditions': [cond('thickness', 'lt', '3')], 'answer': 3},
    ]}
    both('刃厚の表を保存できる（答えは正の数だけ・無ければいちばん厚い刃）', PK, x, pick_py(x), key='rows', expect_ok=True)
    same_tables('刃厚の表の中身が Python 版と同じ')
    x = {'equipment': EQ, 'table': 'thickness', 'rows': [], 'cols': 'x'}
    both('空の表を保存すると既定行だけになる', PK, x, pick_py(x), key='rows', expect_ok=True)
    same_tables('空の表の結果も同じ')
    # 旧い決まり（`表`が空）の行はカテゴリの表の保存・リセットで消える
    legacy = {'設備名': EQ, '名称': '旧', '条件JSON': json.dumps([cond('thickness', 'ge', '2')]), '刃の組': 'B', '表示順': 5, '有効': -1}
    with sqlite3.connect(master) as c:
        c.execute('INSERT INTO [刃選択マスタ] ([設備名],[名称],[条件JSON],[刃の組],[表示順],[有効]) VALUES (?,?,?,?,?,?)',
                  [legacy['設備名'], legacy['名称'], legacy['条件JSON'], legacy['刃の組'], legacy['表示順'], legacy['有効']])
    bs.BLADEPICK_DEF.insert(tmp, {k: v for k, v in legacy.items()}, 'u')
    same_tables('旧い決まりの行を入れた状態が同じ')
    x = {'equipment': EQ, 'table': 'category', 'reset': True}
    both('カテゴリの表を未登録へ戻す（旧い行も消える・消した数が同じ）', PK, x, pick_py(x), key='removed', expect_ok=True)
    same_tables('戻したあとの表の中身が同じ（刃厚の表だけ残る）')
    x = {'equipment': EQ, 'table': 'thickness', 'reset': True}
    both('刃厚の表を未登録へ戻す', PK, x, pick_py(x), key='removed', expect_ok=True)
    same_tables('どちらも空', need_rows=False)
    x = {'equipment': EQ, 'table': 'hold', 'rows': []}
    both('表の名前が違えば断る', PK, x, pick_py(x), expect_ok=False)
    for lab, eqv in (('設備が空なら断る', ''), ('「すべての設備」は断る', '*')):
        x = {'equipment': eqv, 'table': 'category', 'rows': []}
        both('刃選択: ' + lab, PK, x, pick_py(x), expect_ok=False)
        x = {'equipment': eqv, 'table': 'category', 'reset': True}
        both('刃選択のリセット: ' + lab, PK, x, pick_py(x), expect_ok=False)
    code, e = post(PK, {'equipment': EQ, 'table': 'category'})
    rec('行（rows）が無ければ400', code == 400 and e.get('error') == '表の行（rows）がありません。', (code, e))
    code, e = post(PK, {'equipment': EQ, 'table': 'category', 'reset': 'true'})
    rec('reset は真偽の true だけ（文字の true は行なしと同じ扱い）', code == 400, (code, e))

    # ---- 3 保持方式 ----
    HD = '/api/bladeset/hold-pick'
    x = {'equipment': EQ, 'rows': [
        {'conditions': [cond('thickness', 'lt', '1'), cond('hold', 'eq', 'x'), cond('fingerMaterial', 'eq', 'y')], 'hold': 'フィンガー', 'material': 'アルミニウム', 'note': 'い' * 250},
        {'conditions': [cond('strips', 'ge', '20')], 'hold': 'ゴムリング', 'material': 'アルミニウム'},
        {'conditions': [cond('source.品種', 'startsWith', 'A')], 'hold': 'スペーサー一体型'},
        {'conditions': [cond('lotNo', 'eq', 'a')], 'hold': 'フィンガー', 'material': '鉄'},
        {'conditions': [], 'hold': 'なぞ', 'material': 'ベークライト'},
        'ゴミ', None,
    ], 'cols': ['strips', 'bogus', 'source.品種']}
    both('保持方式の表を保存できる', HD, x, hold_py(x), key='rows', expect_ok=True)
    same_tables('保持方式の表の中身が Python 版と同じ')
    x = {'equipment': EQ, 'rows': []}
    both('空の表を保存するとゴムリングの既定行だけになる', HD, x, hold_py(x), key='rows', expect_ok=True)
    same_tables('空の表の結果も同じ')
    x = {'equipment': EQ_FULL, 'rows': [{'conditions': [cond('thickness', 'ge', '3')], 'hold': 'フィンガー'}]}
    both('綴りの違う設備名は別の設備として扱う（Python 版と同じ）', HD, x, hold_py(x), key='rows', expect_ok=True)
    with sqlite3.connect(master) as c:
        n_other = c.execute('SELECT COUNT(*) FROM [保持方式マスタ] WHERE [設備名]=?', [EQ_FULL]).fetchone()[0]
    rec('別の綴りの設備の行ができる', n_other == 2, n_other)
    x = {'equipment': EQ_FULL, 'reset': True}
    both('その設備の表を未登録へ戻す（消した数が同じ）', HD, x, hold_py(x), key='removed', expect_ok=True)
    x = {'equipment': EQ, 'reset': True}
    both('保持方式を未登録へ戻す', HD, x, hold_py(x), key='removed', expect_ok=True)
    same_tables('戻したあと表の中身が同じ（どの表も空）', need_rows=False)
    x = {'equipment': '', 'rows': []}
    both('設備が空なら断る', HD, x, hold_py(x), expect_ok=False)
    x = {'equipment': '', 'reset': True}
    both('戻すときも設備が空なら断る', HD, x, hold_py(x), expect_ok=False)
    code, e = post(HD, {'equipment': EQ})
    rec('保持方式: 行（rows）が無ければ400', code == 400 and e.get('error') == '表の行（rows）がありません。', (code, e))
    x = {'equipment': '*', 'rows': [{'conditions': [cond('thickness', 'ge', '3')], 'hold': 'フィンガー'}]}
    both('「すべての設備」は断らない（保持方式だけ・Python 版と同じ）', HD, x, hold_py(x), expect_ok=True)
    post(HD, {'equipment': '*', 'reset': True})
    hold_py({'equipment': '*', 'reset': True})(None)
    # ---- 4 表の用意 ----
    for t in ('刃組基準値マスタ', '刃選択マスタ', '保持方式マスタ'):
        c1, r1 = post('/__core/bladeset/op', {'op': 'ensure', 'table': t})
        c2, r2 = post('/__core/bladeset/op', {'op': 'ensure', 'table': t})
        rec(f'表の用意の口: {t}は何度呼んでも同じ', c1 == 200 and c2 == 200 and r1.get('created') is False and r2.get('created') is False, (r1, r2))
finally:
    try:
        with sqlite3.connect(master) as c:
            for t in ('刃組基準値マスタ', '刃選択マスタ', '保持方式マスタ'):
                try:
                    c.execute(f'DELETE FROM [{t}] WHERE [設備名] LIKE ?', ['%R設備' + SFX + '%'])
                    c.execute(f'DELETE FROM [{t}] WHERE [設備名] LIKE ?', ['ｚｒ設備' + SFX + '%'])
                except sqlite3.OperationalError:
                    pass
    except Exception as e:
        print('後片付けに失敗: ' + repr(e))

bad = [i for i, ok in enumerate(R) if not ok]
print(f'\n合計 {len(R)} 件 / 失敗 {len(bad)} 件')
sys.exit(1 if bad else 0)
