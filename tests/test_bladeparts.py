# -*- coding: utf-8 -*-
"""刃組の部材の5表（刃・刃セット・スペーサー・ゴムリング・フィンガー）の書き手（Rust・§9.756）。

書く口はぜんぶ HTTP（Rust の入口）を通す。固定するのは**Python 版（`tests/lib/bladeparts_oracle.py`・凍結した答え）と
同じ操作を流して、答え（成功・断りの文）も表の中身も同じになること**:

  1. 刃: 設備＋セット＋刃厚が鍵（2行目は断る）・セット名は全角小文字も読む・渡していない項目は今の値のまま・入切・消せる
  2. スペーサー・フィンガー: 寸法／幅は必須・材質の語彙・同じ幅×材質の2行目は断る
  3. ゴムリング: 同じ色の外径・内径・色コードをそろえる・色名／色コード／外径の被りは断る・色コードは #rrggbb だけ・
     潤滑リングの既定の名前・一体型・色ごとの保存（直す・作る・消す）
  4. 刃セット: 作る・字を変える（刃選択の組も追従）・消す（刃選択が名指していれば断る）・カテゴリ／使用状態・初期値へ戻す
  5. 初期セット: 足し算にならない・入れ替えられる・台車も入る
  6. 読む側（Rust の`bladeset_read.rs`・§9.779）: GET 13本と色の被りの確認が、同じマスタの上で Python 版の写しと同じ答え
"""
import os, sys, json, sqlite3, tempfile, urllib.request, urllib.error
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
sys.path.insert(0, os.path.join(ROOT, 'tests', 'lib'))
from backend.db_access import connect                      # noqa: E402
from backend.flags import flag_of, text_or                 # noqa: E402
import bladeset_oracle as bs                               # noqa: E402  読む側の Python 版の写し（§9.779）
import bladeparts_oracle as orc                            # noqa: E402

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
EQ = 'ZP設備' + SFX
master = get('/api/equipment-master')['master_path']
TABLES = (bs.BLADE_DEF, bs.BLADESET_DEF, bs.SPACER_DEF, bs.RING_DEF, bs.FINGER_DEF)
AUDIT = {'登録者ID', '更新者ID', '登録日時', '更新日時'}

# 一時の Python 側（凍結した答え）。台車の初期セットは Rust の口が書く表なので、同じ形の行を素の SQL で入れる。
tmp = connect(Path(tempfile.mkdtemp()) / 'o.sqlite3', False, 'sqlite')
for d in TABLES + (bs.CARRIAGE_DEF, bs.BLADEPICK_DEF):
    d.create(tmp)


def _seed_carriages(c, uid, equipment):
    have = {x['name'] for x in bs.carriage_rows(c, True, equipment)}
    n = 0
    for i, nm in enumerate(bs.CARRIAGE_SEED):
        if nm not in have:
            bs.CARRIAGE_DEF.insert(c, {'設備名': equipment, '台車名': nm, '備考': '', '表示順': (i + 1) * 10, '有効': -1}, uid)
            n += 1
    return n


bs.seed_carriages = _seed_carriages

ids = {}          # 名前 -> (Rust の行ID, Python 版の行ID)


def dump(conn_rows):
    return sorted(json.dumps(r, ensure_ascii=False, sort_keys=True, default=str) for r in conn_rows)


def rust_rows(table, d):
    with sqlite3.connect(master) as c:
        c.row_factory = sqlite3.Row
        out = []
        for r in c.execute(f'SELECT * FROM [{table}]'):
            x = dict(r)
            if bs._same_eq(x.get('設備名'), EQ):
                out.append({k: v for k, v in x.items() if k not in AUDIT and k != d.key})
        return out


def py_rows(d):
    out = []
    for x in d.fetch(tmp):
        if bs._same_eq(x.get('設備名'), EQ):
            out.append({k: v for k, v in x.items() if k not in AUDIT and k != d.key})
    return out


def same_tables(label):
    bad, total = [], 0
    for d in TABLES:
        a, b = dump(rust_rows(d.table, d)), dump(py_rows(d))
        total += len(a)
        if a != b:
            bad.append((d.table, a[:3], b[:3]))
    # 両方が空なら「同じ」は何も言っていない（空の突き合わせで通さない）
    rec(label, not bad and total > 0, bad[:1] or total)


def rid(name):
    return ids[name][0] if name else None


def pid(name):
    return ids[name][1] if name else None


def py_call(fn):
    try:
        return True, fn()
    except ValueError as e:
        return False, str(e)


def both(label, path, body, py, name=None, id_of=None, expect_ok=None):
    """同じ操作を Rust（HTTP）と Python 版へ流し、成功か断りか・断りの文が同じことを見る。"""
    b = dict(body)
    if id_of:
        b['id'] = rid(id_of)
    code, r = post(path, b)
    ok_py, v = py_call(lambda: py(pid(id_of)))
    ok_rs = code == 200
    same = ok_rs == ok_py and (ok_rs or r.get('error') == v)
    if expect_ok is not None:
        same = same and ok_rs == expect_ok
    if ok_rs and ok_py and name:
        ids[name] = (r.get('id'), v[0] if isinstance(v, tuple) else v)
    rec(label, same, (code, r, v) if not same else '')
    return r if ok_rs else None


def en(x):
    return flag_of(text_or(x, 'enabled'))


try:
    post('/api/access-mode', {'mode': 'edit'})
    # ---- 1 刃 ----
    BL = '/api/bladeset-blade-master'

    def blade(x):
        return lambda i: orc.blade_upsert(tmp, 'u', equipment=x.get('equipment'), group=x.get('group'), thickness=x.get('thickness'),
                                          current_dia=x.get('currentDia'), qty=x.get('qty'), last_grind=x.get('lastGrind'),
                                          grind_count=x.get('grindCount'), note=x.get('note'), order=x.get('order'),
                                          enabled=en(x), blade_id=i)

    x = {'equipment': EQ, 'group': 'A', 'thickness': 10, 'currentDia': 318.2, 'qty': 70, 'lastGrind': '2026-01-01', 'grindCount': 2, 'note': 'メモ'}
    both('刃を登録できる', BL, x, blade(x), name='b1', expect_ok=True)
    both('同じ（セット・刃厚）の2行目は断る', BL, {'equipment': EQ, 'group': 'a', 'thickness': 10, 'currentDia': 300}, blade({'equipment': EQ, 'group': 'a', 'thickness': 10, 'currentDia': 300}), expect_ok=False)
    x = {'equipment': EQ, 'group': 'ａ', 'thickness': 5, 'currentDia': 318, 'order': 5}
    both('全角小文字のセット名も読む', BL, x, blade(x), name='b2', expect_ok=True)
    x = {'currentDia': 317.9}
    both('更新は渡した項目だけ書く', BL + '/update', x, blade(x), id_of='b1', expect_ok=True)
    x = {'thickness': 10}
    both('更新で同じ刃厚に寄せると断る', BL + '/update', x, blade(x), id_of='b2', expect_ok=False)
    x = {'enabled': False}
    both('無効にできる', BL + '/update', x, blade(x), id_of='b1', expect_ok=True)
    x = {'enabledText': '有効', 'note': ''}
    both('呼び名（有効）で戻せる・備考は空にできる', BL + '/update', x, blade(x), id_of='b1', expect_ok=True)
    for lab, x in (('すべての設備は断る', {'equipment': '*', 'group': 'A', 'thickness': 5}), ('設備が空は断る', {'equipment': '', 'group': 'A', 'thickness': 5}),
                   ('セット名がA〜Z以外は断る', {'equipment': EQ, 'group': 'あ', 'thickness': 5}), ('2字は断る', {'equipment': EQ, 'group': 'AB', 'thickness': 5}),
                   ('セット名なしは断る', {'equipment': EQ, 'thickness': 5}), ('刃厚なしは断る', {'equipment': EQ, 'group': 'D'}),
                   ('刃厚が0以下は断る', {'equipment': EQ, 'group': 'D', 'thickness': 0})):
        both('刃: ' + lab, BL, x, blade(x), expect_ok=False)
    same_tables('刃の登録・更新のあと表の中身が Python 版と同じ')
    # ---- 2 スペーサー・フィンガー ----
    SP = '/api/bladeset-spacer-master'

    def spacer(x):
        return lambda i: orc.spacer_upsert(tmp, 'u', equipment=x.get('equipment'), size=x.get('size'), qty=x.get('qty'), use=x.get('use'),
                                           note=x.get('note'), order=x.get('order'), enabled=en(x), spacer_id=i)

    x = {'equipment': EQ, 'size': 10.025, 'qty': 2, 'use': '基準用'}
    both('スペーサーを登録できる', SP, x, spacer(x), name='s1', expect_ok=True)
    both('寸法なしは断る', SP, {'equipment': EQ}, spacer({'equipment': EQ}), expect_ok=False)
    x = {'qty': 3, 'note': 'x'}
    both('スペーサーの更新', SP + '/update', x, spacer(x), id_of='s1', expect_ok=True)
    FG = '/api/bladeset-finger-master'

    def finger(x):
        return lambda i: orc.finger_upsert(tmp, 'u', equipment=x.get('equipment'), material=x.get('material'), width=x.get('width'), qty=x.get('qty'),
                                           max_thickness=x.get('maxThickness'), note=x.get('note'), order=x.get('order'), enabled=en(x), finger_id=i)

    x = {'equipment': EQ, 'width': 20, 'qty': 10}
    both('フィンガーを登録できる（材質は既定）', FG, x, finger(x), name='f1', expect_ok=True)
    x = {'equipment': EQ, 'width': 20, 'qty': 4, 'material': 'アルミニウム'}
    both('同じ幅でも材質が違えば別の1本', FG, x, finger(x), name='f2', expect_ok=True)
    x = {'equipment': EQ, 'width': 20, 'material': 'ベークライト'}
    both('同じ幅・材質の2行目は断る', FG, x, finger(x), expect_ok=False)
    x = {'equipment': EQ, 'width': 30, 'material': '鉄'}
    both('語彙の外の材質は断る', FG, x, finger(x), expect_ok=False)
    x = {'equipment': EQ, 'qty': 1}
    both('幅なしは断る', FG, x, finger(x), expect_ok=False)
    x = {'qty': 6, 'maxThickness': 0.6}
    both('フィンガーの更新', FG + '/update', x, finger(x), id_of='f2', expect_ok=True)
    same_tables('スペーサー・フィンガーのあと表の中身が Python 版と同じ')
    # ---- 3 ゴムリング ----
    RG = '/api/bladeset-ring-master'

    def ring(x):
        def go(i):
            if x.get('kind'):
                lube, integ = bs.ring_kind_flags(x.get('kind'))
                kw = {'lube': lube, 'integ': integ}
            else:
                kw = {'lube': bs.ring_is_lube(text_or(x, 'lube'))}
            return orc.ring_upsert(tmp, 'u', equipment=x.get('equipment'), color=x.get('color'), hex_code=x.get('hex'), od=x.get('od'),
                                   bore=x.get('bore'), width=x.get('width'), qty=x.get('qty'), note=x.get('note'), order=x.get('order'),
                                   enabled=en(x), ring_id=i, **kw)
        return go

    for w, name in ((50, 'r50'), (30, 'r30')):
        x = {'equipment': EQ, 'color': '赤', 'od': 322, 'bore': 241, 'width': w, 'qty': 5}
        both(f'ゴムリング 赤×{w} を登録できる', RG, x, ring(x), name=name, expect_ok=True)
    both('同じ色の同じ幅の2行目は断る', RG, {'equipment': EQ, 'color': '赤', 'width': 30, 'qty': 1}, ring({'equipment': EQ, 'color': '赤', 'width': 30, 'qty': 1}), expect_ok=False)
    x = {'od': 318}
    r = both('外径を直すと同じ色の全行がそろう', RG + '/update', x, ring(x), id_of='r50', expect_ok=True)
    rec('そろえた行数を知らせる', r and r.get('aligned') == 1, r)
    x = {'equipment': EQ, 'color': '青', 'od': 318, 'width': 10}
    both('別の色が同じ外径は断る', RG, x, ring(x), expect_ok=False)
    x = {'equipment': EQ, 'color': '赤', 'od': 300, 'width': 99}
    both('同じ色名へ別の外径を渡すと全行がそろう', RG, x, ring(x), name='r99', expect_ok=True)
    x = {'equipment': EQ, 'color': 'x', 'width': 10, 'hex': 'red;background:url(//x)'}
    both('色コードが #rrggbb でなければ断る', RG, x, ring(x), expect_ok=False)
    x = {'equipment': EQ, 'color': '新', 'od': 321, 'width': 10}
    both('外径から色コードを起こして登録', RG, x, ring(x), name='rn', expect_ok=True)
    x = {'equipment': EQ, 'color': '朱', 'hex': '#d93a34', 'od': 290, 'width': 10}
    both('同じ色コードは断る', RG, x, ring(x), expect_ok=False)
    x = {'equipment': EQ, 'width': 10}
    both('色名なしは断る', RG, x, ring(x), expect_ok=False)
    x = {'equipment': EQ, 'color': '潤', 'width': 12, 'qty': 3, 'kind': '潤滑リング', 'od': 270, 'bore': 240}
    both('潤滑リングを登録できる', RG, x, ring(x), name='rl', expect_ok=True)
    x = {'kind': 'ゴムリング'}
    both('種類をゴムリングへ戻す', RG + '/update', x, ring(x), id_of='rl', expect_ok=True)
    x = {'equipment': EQ, 'color': '一体', 'hex': '#1f6b4f', 'od': 340, 'bore': 241, 'width': 20, 'qty': 2, 'kind': 'スペーサー一体型'}
    both('スペーサー一体型を登録できる', RG, x, ring(x), name='ri', expect_ok=True)
    x = {'equipment': EQ, 'color': 'y', 'width': 5, 'kind': '鉄'}
    both('知らない種類は断る', RG, x, ring(x), expect_ok=False)
    same_tables('ゴムリングのあと表の中身が Python 版と同じ')
    # ---- 3b 色ごとの保存 ----
    RC = '/api/bladeset/ring-colors'

    def color(x):
        def go(_):
            if x.get('delete'):
                return orc.ring_color_delete(tmp, x.get('equipment'), x.get('current'))
            return orc.ring_color_save(tmp, 'u', x.get('equipment'), x.get('color'), hex_code=x.get('hex'), od=x.get('od'), bore=x.get('bore'),
                                       lube=bool(x.get('lube')), current=x.get('current'),
                                       widths=x.get('widths') if isinstance(x.get('widths'), list) else None, integ=bool(x.get('integ')))
        return go

    x = {'equipment': EQ, 'color': '紫', 'hex': '#7b3fb0', 'od': 312, 'bore': 241, 'widths': [{'width': 50, 'qty': 5}, {'width': 30, 'qty': 4}]}
    both('色を幅つきで足せる', RC, x, color(x), expect_ok=True)
    for lab, x in (('幅なしは断る', {'equipment': EQ, 'color': '緋', 'hex': '#aa0011', 'od': 305, 'bore': 241}),
                   ('同じ幅が2つは断る', {'equipment': EQ, 'color': '緋', 'hex': '#aa0011', 'od': 305, 'bore': 241, 'widths': [{'width': 10}, {'width': 10}]}),
                   ('内径が外径以上は断る', {'equipment': EQ, 'color': '緋', 'hex': '#aa0011', 'od': 240, 'bore': 241, 'widths': [{'width': 10}]}),
                   ('色コードが読めなければ断る', {'equipment': EQ, 'color': '緋', 'hex': 'あか', 'od': 305, 'bore': 241, 'widths': [{'width': 10}]}),
                   ('色名なしは断る', {'equipment': EQ, 'od': 305, 'widths': [{'width': 10}]})):
        both('色の保存: ' + lab, RC, x, color(x), expect_ok=False)
    x = {'equipment': EQ, 'color': '朱', 'hex': '#e0452b', 'od': 330, 'bore': 241, 'current': '紫'}
    both('色を直すとその色の行ぜんぶが変わる', RC, x, color(x), expect_ok=True)
    x = {'equipment': EQ, 'color': '朱', 'od': 330, 'current': '無い色'}
    both('直す色が無ければ断る', RC, x, color(x), expect_ok=False)
    x = {'equipment': EQ, 'delete': True, 'current': '朱'}
    r = both('色を消すとその色の行ぜんぶが消える', RC, x, color(x), expect_ok=True)
    rec('消した行数を知らせる', r and r.get('removed') == 2, r)
    same_tables('色の保存・削除のあと表の中身が Python 版と同じ')
    # ---- 4 刃セット ----
    SET = '/api/bladeset/blade-sets'
    # 刃選択マスタ（まだ Python が書く表）の1行。両方の側へ同じ行を入れる。
    rc = connect(Path(master), False, 'sqlite')
    try:
        for conn in (rc, tmp):
            bs.BLADEPICK_DEF.insert(conn, {'設備名': EQ, '表': 'category', '答え': '専用刃', '刃の組': 'M', '条件JSON': '[]', '表示順': 1, '有効': -1}, 'u')
            conn.commit()
    finally:
        rc.close()

    def sets(x):
        def go(_):
            e, g, u = x.get('equipment'), x.get('group'), 'u'
            if x.get('reset'):
                return orc.blade_set_reset(tmp, e, g)
            if x.get('create'):
                return orc.blade_set_create(tmp, u, e, g, x.get('category'), x.get('use'), x.get('blades'))
            if x.get('rename') not in (None, ''):
                return orc.blade_set_rename(tmp, u, e, g, x.get('rename'))
            if x.get('delete'):
                return orc.blade_set_delete(tmp, e, g)
            return orc.blade_set_update(tmp, u, e, g, category=x.get('category'), use=x.get('use'))
        return go

    x = {'equipment': EQ, 'group': 'k', 'create': True, 'category': '専用刃', 'use': '使用中', 'blades': [{'thickness': 10, 'currentDia': 318, 'qty': 5}, {'thickness': 5}]}
    both('セットを刃厚の行ごと作れる', SET, x, sets(x), expect_ok=True)
    for lab, x in (('あるセットの字は断る', {'equipment': EQ, 'group': 'K', 'create': True, 'blades': [{'thickness': 3}]}),
                   ('刃厚なしは断る', {'equipment': EQ, 'group': 'L', 'create': True, 'blades': []}),
                   ('同じ刃厚が2つは断る', {'equipment': EQ, 'group': 'L', 'create': True, 'blades': [{'thickness': 3}, {'thickness': 3.0}]}),
                   ('語彙の外のカテゴリは断る', {'equipment': EQ, 'group': 'K', 'category': '一般'}),
                   ('語彙の外の使用状態は断る', {'equipment': EQ, 'group': 'K', 'use': 'メンテナンス中'}),
                   ('設備が無ければ断る', {'equipment': '', 'group': 'K', 'use': '使用中'})):
        both('刃セット: ' + lab, SET, x, sets(x), expect_ok=False)
    x = {'equipment': EQ, 'group': 'K', 'rename': 'm'}
    r = both('セット名を変える（刃選択の組も追従）', SET, x, sets(x), expect_ok=True)
    rec('変えた刃の行数を知らせる', r and r.get('rows') == 2, r)
    x = {'equipment': EQ, 'group': 'M', 'rename': 'A'}
    both('あるセットの字へは変えられない', SET, x, sets(x), expect_ok=False)
    x = {'equipment': EQ, 'group': 'M', 'use': '研磨中'}
    both('使用状態だけ書く', SET, x, sets(x), expect_ok=True)
    x = {'equipment': EQ, 'group': 'M', 'delete': True}
    both('刃選択が名指ししているセットは消さない', SET, x, sets(x), expect_ok=False)
    rc = connect(Path(master), False, 'sqlite')
    try:
        for conn in (rc, tmp):
            conn.cursor().execute('DELETE FROM [刃選択マスタ] WHERE [設備名]=?', [EQ])
            conn.commit()
    finally:
        rc.close()
    both('名指しが無ければ消せる', SET, x, sets(x), expect_ok=True)
    x = {'equipment': EQ, 'group': 'M', 'reset': True}
    both('登録の無いセットを戻しても0行', SET, x, sets(x), expect_ok=True)
    same_tables('刃セットの操作のあと表の中身が Python 版と同じ')
    # ---- 5 初期セット（別の設備で）----
    EQ_SEED = EQ + 'S'
    code, a = post('/api/bladeset/seed', {'equipment': EQ_SEED})
    ok_py, v = py_call(lambda: orc.seed_standard_parts(tmp, 'u', EQ_SEED))
    rec('初期セットを入れる（件数が Python 版と同じ）', code == 200 and ok_py and a.get('made') == v, (code, a, v))
    code, a = post('/api/bladeset/seed', {'equipment': EQ_SEED})
    ok_py, v = py_call(lambda: orc.seed_standard_parts(tmp, 'u', EQ_SEED))
    rec('2度押しても増えない', code == 200 and ok_py and a.get('made') == v and sum(v.values()) == 0, (code, a, v))
    code, a = post('/api/bladeset/seed', {'equipment': EQ_SEED, 'replaceText': '入れ替える'})
    ok_py, v = py_call(lambda: orc.seed_standard_parts(tmp, 'u', EQ_SEED, replace=bool(flag_of(text_or({'replaceText': '入れ替える'}, 'replace')))))
    rec('入れ替えられる（台車は消さない）', code == 200 and ok_py and a.get('made') == v and v['carriage'] == 0 and v['blade'] == 6, (code, a, v))
    code, e = post('/api/bladeset/seed', {'equipment': '*'})
    rec('すべての設備は断る', code == 400 and e.get('error'), (code, e))
    EQ_SAVE, EQ = EQ, EQ_SEED
    same_tables('初期セットのあと表の中身が Python 版と同じ')
    EQ = EQ_SAVE
    # ---- 6 読む側（Rust）が、同じマスタの上で Python 版の写しと同じ答え（§9.779） ----
    from urllib.parse import quote
    rc = connect(Path(master), False, 'sqlite')
    try:
        for eq in (EQ, EQ_SEED, '無い設備' + SFX):
            q = '?equipment=' + quote(eq)
            asks = [('/api/bladeset/context', bs.context(rc, eq)),
                    ('/api/bladeset-standard-master', {'items': bs.standard_rows(rc, True, eq), 'standardDefaults': bs.STANDARD_DEFAULTS, 'equipments': bs.equipments(rc)}),
                    ('/api/bladeset/strip-design', {'items': bs.design_rows(rc, False, eq)}),
                    ('/api/bladeset/blade-pick', {'tables': bs.pick_tables(rc, eq)}),
                    ('/api/bladeset/blade-sets', {'items': bs.blade_sets(rc, eq), 'wear': bs.blade_wear_scale(rc, eq), 'setNames': list(bs.BLADE_SET_NAMES)}),
                    ('/api/bladeset/hold-pick', dict(bs.hold_rows(rc, eq), fields=bs.pick_fields_for(bs.HOLD_ORDER))),
                    ('/api/bladeset/history', {'items': bs.history_rows(rc, False, eq)}),
                    ('/api/bladeset/carriage-state', {'items': bs.carriage_state(rc, eq)}),
                    ('/api/bladeset-blade-master', {'items': bs.blade_rows(rc, True, eq)}),
                    ('/api/bladeset-spacer-master', {'items': bs.spacer_rows(rc, True, eq), 'spacerUses': list(bs.SPACER_USES)}),
                    ('/api/bladeset-ring-master', {'items': bs.ring_rows(rc, True, eq)}),
                    ('/api/bladeset/ring-colors', {'colors': bs.ring_colors(rc, eq), 'suggest': bs.ring_color_suggest(rc, eq), 'nearDe': bs.RING_NEAR_DE}),
                    ('/api/bladeset-finger-master', {'items': bs.finger_rows(rc, True, eq), 'fingerMaterials': list(bs.FINGER_MATERIALS)})]
            off = []
            for path, want in asks:
                got = get(path + q)
                want = json.loads(json.dumps(want, ensure_ascii=False))
                off += [(path, k, got.get(k), v) for k, v in want.items() if got.get(k) != v or got.get('ok') is not True or got.get('equipment') != eq]
            rec(f'読む GET 13本の答えが Python 版と同じ（{eq}）', not off, off[:1] or len(asks))
        x = {'equipment': EQ_SEED, 'color': '赤', 'hex': '#d93a35', 'od': 321}
        cf = bs.ring_color_conflicts(rc, EQ_SEED, '赤', '#d93a35', 321, False)
        code, a = post('/api/bladeset/ring-colors/check', x)
        rec('色の被りの確認も同じ（断る理由の文つき）', code == 200 and cf['hard'] and (a.get('hard'), a.get('near'), a.get('text')) ==
            (cf['hard'], cf['near'], bs.ring_conflict_text(cf['hard'])), (code, a, cf))
    finally:
        rc.close()
    # ---- 7 削除 ----
    for lab, path, nm in (('刃', BL, 'b2'), ('スペーサー', SP, 's1'), ('ゴムリング', RG, 'r99'), ('フィンガー', FG, 'f2')):
        code, e = post(path + '/delete', {})
        rec(f'{lab}の削除: IDなしは400', code == 400 and e.get('error') == '削除対象IDがありません。', (code, e))
        code, d = post(path + '/delete', {'id': rid(nm)})
        rec(f'{lab}を消せる', code == 200 and d.get('ok') is True, (code, d))
    for fn, nm in ((orc.blade_delete, 'b2'), (orc.spacer_delete, 's1'), (orc.ring_delete, 'r99'), (orc.finger_delete, 'f2')):
        fn(tmp, pid(nm))
    tmp.commit()
    same_tables('削除のあと表の中身が Python 版と同じ')
    code, e = post(BL + '/update', {'group': 'A'})
    rec('更新でIDなしは400', code == 400 and e.get('error') == '更新対象IDがありません。', (code, e))
finally:
    try:
        with sqlite3.connect(master) as c:
            for t in ('刃マスタ', '刃セットマスタ', 'スペーサーマスタ', 'ゴムリングマスタ', 'フィンガーマスタ', '刃選択マスタ', '台車マスタ'):
                try:
                    c.execute(f'DELETE FROM [{t}] WHERE [設備名] LIKE ?', ['ZP%' + SFX + '%'])
                except sqlite3.OperationalError:
                    pass
    except Exception as e:
        print('後片付けに失敗: ' + repr(e))

bad = [i for i, ok in enumerate(R) if not ok]
print(f'\n合計 {len(R)} 件 / 失敗 {len(bad)} 件')
sys.exit(1 if bad else 0)
