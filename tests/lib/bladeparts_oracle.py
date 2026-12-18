"""bladeparts_oracle.py: 刃組の部材の書き手の**Python 版の写し**（§9.756・凍結した答えの係）。

書き手は Rust の`desktop/core/src/bladeset_parts.rs`の1か所へ移した（本番の Python からは消してある）。
この写しは**Python 版が何と答えていたか**を残し、`test_bladeset.py`（純粋な網）が読む側と一緒に使う。
Rust の書き手との突き合わせは`test_bladeparts.py`（同じ操作を両方へ流して行の中身を比べる）。
Python 側を消す段（P7）で、この写しも試験表へ畳んで消す。
"""
from backend.flags import flag_of
from backend.repositories import bladeset_repo as _bs
from backend.repositories.bladeset_repo import (
    ALL_EQUIPMENTS,
    BLADEPICK_DEF,
    BLADESET_DEF,
    BLADESET_TABLE,
    BLADE_CATEGORIES,
    BLADE_DEF,
    BLADE_GENERAL,
    BLADE_USES,
    FINGER_DEF,
    FINGER_MATERIALS,
    FINGER_MATERIAL_DEFAULT,
    FINGER_SHAPE,
    PICK_CATEGORY,
    RING_COLOR_CYCLE,
    RING_COLOR_TOP_OD,
    RING_DEF,
    SPACER_DEF,
    STANDARD_DEFAULTS,
    _blade_row,
    _ensure,
    _finger_material,
    _hex_norm,
    _int,
    _num,
    _rows,
    _same_eq,
    _set_stored,
    _txt,
    blade_rows,
    blade_set_name,
    blade_set_of,
    ensure_tables,
    finger_label,
    finger_rows,
    pick_rows,
    ring_color_conflicts,
    ring_color_of,
    ring_color_state,
    ring_conflict_text,
    ring_rows,
    spacer_rows,
)


def blade_set_create(c, uid, equipment, group, category=None, use=None, blades=None):
    """新しいセットを刃厚の行ごと作る（§9.529）。セット名は空いている A〜Z だけ。"""
    eq = _check_equipment(equipment)
    g = blade_set_name(group)
    if any(x['group'] == g for x in _rows(c, BLADE_DEF, _blade_row, True, eq)):
        raise ValueError('セット %s はもうあります。別の字を選んでください。' % g)
    ws = [b for b in (blades or []) if isinstance(b, dict) and _num(b.get('thickness'))]
    if not ws:
        raise ValueError('刃厚を1つ以上入れてください（1種類は セット×刃厚 で決まります）。')
    if len({_num(b['thickness']) for b in ws}) != len(ws):
        raise ValueError('同じ刃厚が2つあります。刃厚ごとに1行にしてください。')
    for b in ws:
        blade_upsert(c, uid, equipment=eq, group=g, thickness=b.get('thickness'),
                     current_dia=b.get('currentDia'), qty=b.get('qty'))
    if category is not None or use is not None:
        blade_set_update(c, uid, eq, g, category=category, use=use)
    return blade_set_of(c, eq, g)


def blade_set_rename(c, uid, equipment, group, new_group):
    """セット名を変える。刃の行・セットの行・刃選択の決まり（セットを名指しした行）を同じ字へ。"""
    eq = _check_equipment(equipment)
    old, new = _txt(group), blade_set_name(new_group)
    if old == new:
        return 0
    have = _rows(c, BLADE_DEF, _blade_row, True, eq)
    if any(x['group'] == new for x in have):
        raise ValueError('セット %s はもうあります。別の字を選んでください。' % new)
    mine = [x for x in have if x['group'] == old]
    if not mine:
        raise ValueError('変えるセットが見つかりません（ほかの端末で消されたかもしれません）。')
    for x in mine:
        BLADE_DEF.update(c, x['id'], {'組': new}, uid)
    raw = _set_stored(c, eq, old)
    if raw is not None:
        BLADESET_DEF.update(c, raw['刃セットID'], {'組': new}, uid)
    _ensure(c, BLADEPICK_DEF)
    for r in BLADEPICK_DEF.fetch(c):
        if _same_eq(_txt(r['設備名']), eq) and _txt(r['刃の組']) == old:
            BLADEPICK_DEF.update(c, r['刃選択ID'], {'刃の組': new}, uid)
    c.commit()
    return len(mine)


def blade_set_delete(c, equipment, group):
    """セットを刃の行ごと消す。**刃選択の決まりが名指ししているセットは消さない**（理由を言う）。"""
    eq = _check_equipment(equipment)
    g = _txt(group)
    refs = [r for r in pick_rows(c, True, eq) if r['group'] == g and r.get('table') == PICK_CATEGORY]
    if refs:
        raise ValueError('刃選択の「刃のカテゴリ」の表が専用刃（%s）を%d行で名指ししています。'
                         '先にその行の答えを変えてから消してください。' % (g, len(refs)))
    mine = [x for x in _rows(c, BLADE_DEF, _blade_row, True, eq) if x['group'] == g]
    for x in mine:
        _delete(c, BLADE_DEF, x['id'])
    blade_set_reset(c, eq, g)
    return len(mine)


def blade_set_update(c, uid, equipment, group, category=None, use=None):
    """刃セットのカテゴリ・使用状態を書く（送った項目だけ・§9.212 ②）。行が無ければ作る。"""
    eq = _check_equipment(equipment)
    g = _txt(group)
    if category is not None and _txt(category) not in BLADE_CATEGORIES:
        raise ValueError('カテゴリは「' + '」「'.join(BLADE_CATEGORIES) + '」のどれかです。')
    if use is not None and _txt(use) not in BLADE_USES:
        raise ValueError('使用状態は「' + '」「'.join(BLADE_USES) + '」のどれかです。')
    now = blade_set_of(c, eq, g)
    vals = {'カテゴリ': _txt(category) if category is not None else now['category'],
            '使用状態': _txt(use) if use is not None else now['use']}
    raw = _set_stored(c, eq, g)
    if raw is not None:
        BLADESET_DEF.update(c, raw['刃セットID'], vals, uid)
    else:
        BLADESET_DEF.insert(c, dict(vals, 設備名=eq, 組=g, 表示順=0, 有効=-1), uid)
    c.commit()
    return blade_set_of(c, eq, g)


def blade_set_reset(c, equipment, group):
    """刃セットの登録を消して**初期値（刃の`状態`から起こした値）へ戻す**。消した行数を返す。"""
    raw = _set_stored(c, _check_equipment(equipment), group)
    if raw is None:
        return 0
    c.cursor().execute('DELETE FROM [%s] WHERE [刃セットID]=?' % BLADESET_TABLE, [raw['刃セットID']])
    c.commit()
    return 1


def _equipment_for(row_id, equipment):
    """保存する設備名。**新規は必須、更新は渡されたときだけ書く**（§9.212 ②）。

    受け方を各 upsert に書き写すと「更新のときだけ空でも通る」という
    同じ条件が5箇所に散る。ここ1箇所で決める。"""
    if row_id is None or equipment not in (None, ''):
        return _check_equipment(equipment)
    return None


def blade_upsert(c, uid, equipment=None, group=None, thickness=None,
                 current_dia=None, qty=None, last_grind=None,
                 grind_count=None, note=None, order=None, enabled=None, blade_id=None):
    """刃1種類を書く。**見分けるのは設備＋セット＋刃厚**（§9.529）——同じ3つの2行目は断る
    （枚数・径はその行で直す）。セット名は A〜Z（`blade_set_name()`）。名称は書かない。"""
    bid = int(blade_id) if str(blade_id or '').strip() else None
    eq = _equipment_for(bid, equipment)
    cur = BLADE_DEF.get(c, bid) if bid is not None else None
    if bid is not None and cur is None:
        raise ValueError('指定の行が見つかりません。')
    g = blade_set_name(group) if group is not None else (_txt(cur['組']) if cur else None)
    if g is None:
        raise ValueError('セット名（A〜Z）を選んでください。')
    th = _num(thickness) if thickness is not None else (_num(cur['刃厚']) if cur else None)
    if th is None or th <= 0:
        raise ValueError('刃厚（mm）を入力してください。')
    _blade_key_guard(c, eq or _txt(cur['設備名']), g, th, bid)
    vals = _only({'設備名': eq, '組': g if group is not None else None,
                  '刃厚': th if thickness is not None else None, '現状径': _num(current_dia),
                  '保有枚数': _int(qty),
                  '研磨日': _txt(last_grind) if last_grind is not None else None,
                  '研磨回数': _int(grind_count), '備考': _txt(note) if note is not None else None,
                  '表示順': _int(order),
                  '有効': None if enabled is None else (-1 if enabled else 0)})
    return _put(c, BLADE_DEF, bid, vals, uid, eq or _txt(equipment))


def _blade_key_guard(c, equipment, group, thickness, blade_id=None):
    """同じ設備・同じセットの同じ刃厚は1行だけ（§9.529）。"""
    for x in _rows(c, BLADE_DEF, _blade_row, True, equipment):
        if x['id'] != blade_id and x['group'] == group and x['thickness'] is not None \
                and abs(x['thickness'] - thickness) < 1e-9:
            raise ValueError('セット %s の刃厚 %gmm はもう登録されています。径・枚数はその行で直してください。'
                             % (group, thickness))


def spacer_upsert(c, uid, equipment=None, size=None, qty=None,
                  use=None, note=None, order=None, enabled=None, spacer_id=None):
    sid = int(spacer_id) if str(spacer_id or '').strip() else None
    eq = _equipment_for(sid, equipment)
    sz = _num(size)
    if sid is None and (sz is None or sz <= 0):
        raise ValueError('スペーサーの寸法（mm）を入力してください。')
    vals = _only({'設備名': eq, '寸法': sz, '保有枚数': _int(qty),
                  '用途': _txt(use) or None,
                  '備考': _txt(note) or None, '表示順': _int(order),
                  '有効': None if enabled is None else (-1 if enabled else 0)})
    return _put(c, SPACER_DEF, sid, vals, uid, eq or _txt(equipment))


def ring_upsert(c, uid, equipment=None, color=None, hex_code=None, od=None,
                bore=None, width=None, qty=None, note=None,
                order=None, enabled=None, ring_id=None, lube=None, integ=None):
    """ゴムリングを1本（＝色×幅）書く。`integ`＝スペーサー一体型（§9.531・`lube`と同じく渡さなければ触らない）。

    ■ 色と外径の関係（冒頭の説明）
    ゴムリングは**外周研磨で径が変わり、研磨は色の単位**で行う。だから
    「同じ色なのに外径が違う行」は現物として在り得ない。守り方は2つ:

      ・**外径を渡さなければ、その色の今の外径を引き継ぐ**
        （同じ色の幅ちがいを足すとき、径を打ち直さなくてよい）
      ・**外径を渡したら、その色ぜんぶをその値へそろえる**
        （研磨したときの入力は1行で済む。`_align_ring_color()`）

    **色名から外径を起こさないこと**——`ring_color_of()` の周期は
    「まだ名前の無い径を画面に出すとき」の言い換えで、保存の規則ではない。"""
    rid = int(ring_id) if str(ring_id or '').strip() else None
    eq = _equipment_for(rid, equipment)
    w = _num(width)
    name, tint = _txt(color), _hex_norm(hex_code)
    # 色コードは #rrggbb だけ（§9.629。前は素のまま保存し、刃組の図の fill="…" へ入って属性を抜け出せた）。空は色なし
    if _txt(hex_code) and not tint:
        raise ValueError('色コードは #rrggbb の形で入力してください（例: #c0392b）。')
    # 潤滑リングの行は色名が空なら「潤滑」（§9.455）。**渡していなければ触らない**。
    if lube and not name and rid is None:
        name = '潤滑'
    if rid is None:
        if w is None or w <= 0:
            raise ValueError('ゴムリングの幅（mm）を入力してください。')
        if not name:
            raise ValueError('ゴムリングの色名を入力してください'
                             '（現場はこの色で1本を見分けます）。')
    # 色の現況。**設備は保存する側の綴りで引く**（更新で設備を渡していない
    # ときは、その行が今属している設備を見る）。
    lookup_eq = eq or (_txt(RING_DEF.get(c, rid)['設備名'])
                       if rid is not None and RING_DEF.get(c, rid) else '')
    lookup_name = name or (_txt(RING_DEF.get(c, rid)['色名'])
                           if rid is not None and RING_DEF.get(c, rid) else '')
    known = ring_color_state(c, lookup_eq, lookup_name) if lookup_name else None
    diameter, inner = _num(od), _num(bore)
    if known and lube is None and rid is None:
        lube = known['lube']        # 同じ色の幅を足すときは種類も引き継ぐ（潤滑リングの幅違い）
    if known and integ is None and rid is None:
        integ = known['integ']      # スペーサー一体型の幅違いも同じ（§9.531）
    is_lube = bool(lube) if lube is not None else bool(
        rid is not None and RING_DEF.get(c, rid) and RING_DEF.get(c, rid)['潤滑リング'])
    if known:
        # 渡していない項目は、その色の今の値を引き継ぐ（打ち直させない）。
        if diameter is None:
            diameter = known['od']
        if inner is None:
            inner = known['bore']
        # 潤滑リングは周期の色を使わない——ゴムリングだった行の色（外径から当てた色）は引き継がない。
        if not tint and (known['lube'] or not is_lube):
            tint = known['hex']
    elif not tint and diameter is not None and not lube:
        # まだ登録の無い色。**色コードだけ**は周期から当てて画面に色を出す
        # （呼び名は利用者が書いたものを使う）。
        tint = ring_color_of(diameter)['hex']
    # **ほかの色と被らせない**（§9.528）。同じ色名・色コード・外径は断る——判定は
    # `ring_color_conflicts()`の1箇所（盤の色の保存も同じ関数を通る）。
    cf = ring_color_conflicts(c, lookup_eq, name or lookup_name, tint, diameter, is_lube,
                              current=lookup_name if known else None)
    if cf['hard']:
        raise ValueError(ring_conflict_text(cf['hard']))
    _ring_width_guard(c, lookup_eq, name or lookup_name, w, rid)
    vals = _only({'設備名': eq, '色名': name or None, '色コード': tint or None,
                  '外径': diameter, '内径': inner, '幅': w,
                  '保有本数': _int(qty),
                  '備考': _txt(note) or None, '表示順': _int(order),
                  '潤滑リング': None if lube is None else (-1 if lube else 0),
                  'スペーサー一体型': None if integ is None else (-1 if (integ and not lube) else 0),
                  '有効': None if enabled is None else (-1 if enabled else 0)})
    new_id, created = _put(c, RING_DEF, rid, vals, uid, eq or _txt(equipment))
    aligned = _align_ring_color(c, new_id, uid)
    return new_id, created, aligned


def _align_ring_color(c, ring_id, uid):
    """同じ（設備, 色名）の行を、いま書いた行の外径・内径・色コードへ揃える。

    ゴムリングは**外周研磨で径が変わり、研磨は色の単位**で行う。だから
    「同じ色なのに外径が違う行」は現物として在り得ない。行ごとに直させると
    必ず1行だけ直し忘れるので、**保存のたびにここで揃える**。"""
    row = RING_DEF.get(c, ring_id)
    if not row:
        return 0
    eq, name = _txt(row['設備名']), _txt(row['色名'])
    if not name:
        return 0
    od, bore, tint = _num(row['外径']), _num(row['内径']), _txt(row['色コード'])
    n = 0
    for raw in RING_DEF.fetch(c):
        if raw['ゴムリングID'] == ring_id:
            continue
        if not _same_eq(_txt(raw['設備名']), eq) or _txt(raw['色名']) != name:
            continue
        if _num(raw['外径']) == od and _num(raw['内径']) == bore \
                and _txt(raw['色コード']) == tint:
            continue
        RING_DEF.update(c, raw['ゴムリングID'],
                        {'外径': od, '内径': bore, '色コード': tint}, uid)
        n += 1
    return n


def _ring_width_guard(c, equipment, color, width, ring_id=None):
    """同じ色の同じ幅は1行だけ（本数はその行で直す）。"""
    if width is None or not _txt(color):
        return
    for r in ring_rows(c, True, equipment):
        if r['id'] != ring_id and r['color'] == _txt(color) and r['width'] == width:
            raise ValueError('「%s」の幅 %gmm はもう登録されています。本数はその行で直してください。'
                             % (_txt(color), width))


def ring_color_save(c, uid, equipment, color, hex_code=None, od=None, bore=None,
                    lube=False, current=None, widths=None, integ=False):
    """色1つを書く（`integ`＝スペーサー一体型・§9.531。種類は作るときに決め、直すときは変えない）。`current`があれば**その色の行すべて**の色名・色コード・外径・内径を直す
    （名前を変えるときも）。無ければ新しい色を`widths`（幅と本数）で作る。"""
    eq = _check_equipment(equipment)
    name, hx, d, b = _txt(color), _hex_norm(hex_code), _num(od), _num(bore)
    if not name:
        raise ValueError('色名を入力してください（現場はこの名前で呼びます）。')
    if _txt(hex_code) and not hx:
        raise ValueError('色は #rrggbb の形で指定してください。')
    if d is None or d <= 0:
        raise ValueError('外径（mm）を入力してください。')
    if b is not None and b >= d:
        raise ValueError('内径は外径より小さくしてください。')
    cf = ring_color_conflicts(c, eq, name, hx, d, lube, current=_txt(current) or None)
    if cf['hard']:
        raise ValueError(ring_conflict_text(cf['hard']))
    if current:
        rows = [r for r in ring_rows(c, True, eq) if r['color'] == _txt(current)]
        if not rows:
            raise ValueError('直す色が見つかりません（ほかの端末で消されたかもしれません）。')
        for r in rows:
            RING_DEF.update(c, r['id'], {'色名': name, '色コード': hx or None, '外径': d, '内径': b}, uid)
        c.commit()
        return {'color': name, 'rows': len(rows), 'created': 0}
    ws = [w for w in (widths or []) if isinstance(w, dict) and _num(w.get('width'))]
    if not ws:
        raise ValueError('幅を1つ以上入れてください（1本は色×幅で決まります）。')
    if len({_num(w['width']) for w in ws}) != len(ws):
        raise ValueError('同じ幅が2つあります。幅ごとに1行にしてください。')
    for w in ws:
        ring_upsert(c, uid, equipment=eq, color=name, hex_code=hx, od=d, bore=b,
                    width=w.get('width'), qty=w.get('qty'), lube=bool(lube),
                    integ=bool(integ) and not lube)
    return {'color': name, 'rows': 0, 'created': len(ws)}


def ring_color_delete(c, equipment, color):
    """その色の行をすべて消す。消した行数を返す。"""
    eq = _check_equipment(equipment)
    rows = [r for r in ring_rows(c, True, eq) if r['color'] == _txt(color)]
    for r in rows:
        ring_delete(c, r['id'])
    return len(rows)


def finger_upsert(c, uid, equipment=None, width=None, qty=None,
                  max_thickness=None, note=None, order=None,
                  enabled=None, finger_id=None, material=None):
    """1本を見分けるのは**設備＋幅＋材質**（§9.526・名称は持たない）。同じ組は2行目を作らせない。"""
    fid = int(finger_id) if str(finger_id or '').strip() else None
    eq = _equipment_for(fid, equipment)
    if material is not None and _txt(material) and _txt(material) not in FINGER_MATERIALS:
        raise ValueError('フィンガー材質は「' + '」「'.join(FINGER_MATERIALS) + '」のどれかです。')
    mat = _finger_material(material) if (material is not None or fid is None) else None
    if fid is None and _num(width) is None:
        raise ValueError('フィンガーの幅を入力してください。')
    cur = FINGER_DEF.get(c, fid) if fid is not None else None
    w_now = _num(width) if width is not None else (_num(cur['幅']) if cur else None)
    m_now = mat or (_finger_material(cur['フィンガー材質']) if cur else FINGER_MATERIAL_DEFAULT)
    for x in finger_rows(c, True, eq):
        if x['id'] != fid and x['width'] == w_now and x['material'] == m_now:
            raise ValueError(f'同じ幅・材質のフィンガー（{finger_label(m_now, w_now)}）がこの設備に登録済みです。本数はその行で直してください。')
    vals = _only({'設備名': eq, 'フィンガー材質': mat, '名称': finger_label(m_now, w_now), '幅': _num(width),
                  '保有本数': _int(qty),
                  '適用板厚上限': _num(max_thickness), '備考': _txt(note) or None,
                  '表示順': _int(order),
                  '有効': None if enabled is None else (-1 if enabled else 0)})
    return _put(c, FINGER_DEF, fid, vals, uid, eq or _txt(equipment))


def blade_delete(c, blade_id):
    return _delete(c, BLADE_DEF, blade_id)


def spacer_delete(c, spacer_id):
    return _delete(c, SPACER_DEF, spacer_id)


def ring_delete(c, ring_id):
    return _delete(c, RING_DEF, ring_id)


def finger_delete(c, finger_id):
    return _delete(c, FINGER_DEF, finger_id)


# ---------------------------------------------------------------------------
# 初期セット（図面の製作数どおりの1式）
# ---------------------------------------------------------------------------
# 出どころは添付の刃組ガイダンス。**押したときだけ登録する**——共有の
# マスタへ黙って行を作らない（冒頭の説明）。
# 用途は現場での呼び方をそのまま持つ:
#   基準用       … 10.025（2枚だけ。基準を作るための1枚）
#   基準微調整用 … 10.05〜10.90（0.05／0.1 刻みで基準を追い込む）
#   巾設定用     … 6〜30（条幅そのものを作る）
#   軽量形       … 50・100（外周に逃がしが入った厚物）
SEED_SPACERS = (
    (100, 30, '軽量形'), (50, 50, '軽量形'), (30, 50, '巾設定用'),
    (20, 60, '巾設定用'), (15, 60, '巾設定用'), (14, 60, '巾設定用'),
    (13, 60, '巾設定用'), (12, 60, '巾設定用'), (11, 60, '巾設定用'),
    (10.9, 40, '基準微調整用'), (10.8, 40, '基準微調整用'),
    (10.75, 40, '基準微調整用'), (10.7, 40, '基準微調整用'),
    (10.6, 40, '基準微調整用'), (10.5, 40, '基準微調整用'),
    (10.4, 40, '基準微調整用'), (10.3, 42, '基準微調整用'),
    (10.2, 42, '基準微調整用'), (10.1, 42, '基準微調整用'),
    (10.05, 22, '基準微調整用'), (10.025, 2, '基準用'),
    (10, 60, '巾設定用'), (9, 60, '巾設定用'), (8, 60, '巾設定用'),
    (7, 60, '巾設定用'), (6, 60, '巾設定用'),
)


# ゴムリングの幅と本数（色ごとに同じ顔ぶれで持つ）。
SEED_RING_WIDTHS = ((50, 50), (30, 40), (20, 40), (15, 30), (10, 30))


# 潤滑リング（§9.455）。寸法は利用者の指示（幅10・外径270・内径240）。
# **本数は図面に無い**ので、40条の刃組（広い側の区間ごとに2本＝80本）が
# 1回組める数を置く。現物の本数はマスタで直す。
SEED_LUBE = {'color': '潤滑', 'width': 10.0, 'od': 270.0, 'bore': 240.0, 'qty': 80}


# 刃は 5mm と 10mm の2種類を3組（A・B・C）、各 70 枚。
SEED_BLADE_GROUPS = ('A', 'B', 'C')


SEED_BLADE_THICKNESS = (10, 5)


SEED_BLADE_QTY = 70


SEED_BLADE_DIA = 318.2


# フィンガー（板押さえ）。板厚 0.6 未満で使う。
# **図面 N2-10689-1 の製作表そのまま**（§9.379、利用者の添付。合計 790 本）。
# 幅の刻みが 20〜30 に1mmずつあるのは、条幅に合わせて選ぶため——ここを
# 間引くと、選べる幅が無くて区間を埋められない条が出る。
SEED_FINGERS = (
    ('フィンガー 10', 10.0, 60), ('フィンガー 20', 20.0, 60),
    ('フィンガー 21', 21.0, 60), ('フィンガー 22', 22.0, 60),
    ('フィンガー 23', 23.0, 60), ('フィンガー 24', 24.0, 60),
    ('フィンガー 25', 25.0, 60), ('フィンガー 26', 26.0, 60),
    ('フィンガー 27', 27.0, 60), ('フィンガー 28', 28.0, 60),
    ('フィンガー 29', 29.0, 60), ('フィンガー 30', 30.0, 50),
    ('フィンガー 50', 50.0, 50), ('フィンガー 100', 100.0, 30),
)


# 初期セットのフィンガーの「適用板厚上限」（図面の値）。保持方式の判定には使わない（§9.574）。
SEED_FINGER_MAX_THICK = 0.6


def seed_standard_parts(c, uid, equipment, replace=False):
    """その設備へ「図面どおりの1式」を登録する。

    **既に1件でもあれば足さない**（`replace=False`）——押し間違いで在庫が
    倍になるのを防ぐ。入れ替えたいときは `replace=True` で今の行を消してから
    入れる（押す前に何が起きるかは画面が言う・§CLAUDE 4）。
    戻りは登録した件数の内訳。"""
    eq = _check_equipment(equipment)
    ensure_tables(c)
    made = {'blade': 0, 'spacer': 0, 'ring': 0, 'finger': 0, 'carriage': 0}
    existing = {'blade': blade_rows(c, True, eq), 'spacer': spacer_rows(c, True, eq),
                'ring': ring_rows(c, True, eq), 'finger': finger_rows(c, True, eq)}
    if replace:
        for x in existing['blade']:
            blade_delete(c, x['id'])
        for x in existing['spacer']:
            spacer_delete(c, x['id'])
        for x in existing['ring']:
            ring_delete(c, x['id'])
        for x in existing['finger']:
            finger_delete(c, x['id'])
        existing = {k: [] for k in existing}
    order = 0
    if not existing['blade']:
        for g in SEED_BLADE_GROUPS:
            for tk in SEED_BLADE_THICKNESS:
                order += 10
                BLADE_DEF.insert(c, {
                    '設備名': eq, '組': g,
                    '刃厚': float(tk), '現状径': SEED_BLADE_DIA,
                    '保有枚数': SEED_BLADE_QTY,
                    '状態': BLADE_GENERAL,
                    '表示順': order, '有効': -1}, uid)
                made['blade'] += 1
    if not existing['spacer']:
        order = 0
        for sz, qty, use in SEED_SPACERS:
            order += 10
            SPACER_DEF.insert(c, {
                '設備名': eq, '寸法': float(sz), '保有枚数': int(qty),
                '用途': use, '表示順': order, '有効': -1}, uid)
            made['spacer'] += 1
    if not existing['ring']:
        order = 0
        for i, (color, tint) in enumerate(RING_COLOR_CYCLE):
            od = float(RING_COLOR_TOP_OD - i)
            for width, qty in SEED_RING_WIDTHS:
                order += 10
                RING_DEF.insert(c, {
                    '設備名': eq, '色名': color, '色コード': tint,
                    '外径': od, '内径': float(STANDARD_DEFAULTS['ringBore']),
                    '幅': float(width), '保有本数': int(qty),
                    '潤滑リング': 0, '表示順': order, '有効': -1}, uid)
                made['ring'] += 1
        order += 10
        RING_DEF.insert(c, {
            '設備名': eq, '色名': SEED_LUBE['color'], '色コード': None,
            '外径': SEED_LUBE['od'], '内径': SEED_LUBE['bore'],
            '幅': SEED_LUBE['width'], '保有本数': SEED_LUBE['qty'],
            '潤滑リング': -1, '表示順': order, '有効': -1}, uid)
        made['ring'] += 1
    if not existing['finger']:
        order = 0
        for name, width, qty in SEED_FINGERS:
            order += 10
            FINGER_DEF.insert(c, {
                '設備名': eq, '名称': finger_label(FINGER_MATERIAL_DEFAULT, width),
                'フィンガー材質': FINGER_MATERIAL_DEFAULT, '幅': float(width),
                '保有本数': int(qty),
                '適用板厚上限': SEED_FINGER_MAX_THICK,
                '全長': FINGER_SHAPE['length'], '厚み': FINGER_SHAPE['thickness'],
                '研削長': FINGER_SHAPE['grindRun'], '研削量': FINGER_SHAPE['grindDrop'],
                '表示順': order, '有効': -1}, uid)
            made['finger'] += 1
    # 台車（§9.424、利用者の指示）。**刃組ガイダンスを使う設備＝台車が要る**ので、
    # 部材と同じ1回の操作で A台車・B台車 を用意する。`replace` では消さない
    # ——部材を入れ替えても台車そのものは同じ物で、記録（`刃組履歴マスタ.台車`）が
    # 名前で結び付いている。2度押しても増えない（同じ名前が在れば何もしない）。
    made['carriage'] = _bs.seed_carriages(c, uid, eq)
    c.commit()
    return made


# ---- 書き手の共通の道具（本番の Python からは §9.757 で消した・この写しが持つ） ----

def _check_equipment(equipment):
    eq = _txt(equipment)
    if not eq:
        raise ValueError('設備を選んでください。')
    if eq == ALL_EQUIPMENTS:
        raise ValueError('刃組の部材は設備ごとに実物が違うため、'
                         '「すべての設備」では登録できません。設備を1つ選んでください。')
    return eq


def _next_order(c, d, equipment):
    """その設備の中での表示順の最大+10（設備ごとの並びを保つ）。"""
    _ensure(c, d)
    top = 0
    for raw in d.fetch(c):
        if not _same_eq(_txt(raw['設備名']), equipment):
            continue
        try:
            top = max(top, int(raw['表示順'] or 0))
        except (TypeError, ValueError):
            continue
    return top + 10


def _put(c, d, row_id, vals, uid, equipment):
    """`vals` の鍵だけを書く（**渡していない列は今の値のまま**・§9.212 ②）。"""
    _ensure(c, d)
    if row_id is not None:
        if d.get(c, row_id) is None:
            raise ValueError('指定の行が見つかりません。')
        d.update(c, row_id, vals, uid)
        return int(row_id), False
    vals = dict(vals)
    # **その表に無い列は足さない**——`表示順` を持たない表（条設計マスタのように
    # 並びが設備＋ロットで決まるもの）へ既定を入れると `TableDef` が弾く。
    if '表示順' in d.names:
        vals.setdefault('表示順', _next_order(c, d, equipment))
    vals.setdefault('有効', -1)
    return d.insert(c, vals, uid), True


def _only(vals):
    """`None` の項目は「渡していない」として落とす（§9.212 ②）。"""
    return {k: v for k, v in vals.items() if v is not None}


def _delete(c, d, row_id):
    """1行を消す。**論理削除ではなく実削除**——部材マスタは「持っていない物」を
    残す意味が無い（設備停止マスタのように予定から参照されることもない）。"""
    _ensure(c, d)
    cur = c.cursor()
    cur.execute('DELETE FROM [%s] WHERE [%s]=?' % (d.table, d.key), [row_id])
    n = cur.rowcount
    c.commit()
    return n


def _flagged(v):
    """画面から来る「入/切」を真偽へ。判定は`flags.flag_of()`の1箇所（§9.324 R4）。"""
    got = flag_of(v)
    return True if got is None else got
