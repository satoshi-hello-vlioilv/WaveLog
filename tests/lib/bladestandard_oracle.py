"""bladestandard_oracle.py: 刃組基準値・刃選択・保持方式の書き手の**Python 版の写し**（§9.757・凍結した答えの係）。

書き手は Rust の`desktop/core/src/bladeset_rules.rs`の1か所へ移した（本番の Python からは消してある）。
この写しは**Python 版が何と答えていたか**を残し、`test_bladeset.py`（純粋な網）が読む側と一緒に使う。
Rust の書き手との突き合わせは`test_bladerules.py`（同じ操作を両方へ流して行の中身を比べる）。
Python 側を消す段（P7）で、この写しも試験表へ畳んで消す。
"""
import json

from backend.repositories.bladeset_repo import (
    BLADEPICK_DEF,
    BLADEPICK_TABLE,
    HOLDPICK_DEF,
    HOLDPICK_TABLE,
    HOLD_ORDER,
    PICK_CATEGORY,
    PICK_TABLES,
    PICK_THICKNESS,
    STANDARD_DEF,
    _STANDARD_MAP,
    _ensure,
    _hold_tidy,
    _int,
    _num,
    _pick_tidy,
    _same_eq,
    _txt,
    pick_rows,
    table_cols,
    view_pos,
)
from bladeparts_oracle import _check_equipment, _delete, _flagged, _put


def standard_upsert(c, uid, equipment=None, values=None, note=None,
                    standard_id=None):
    """基準値を書く。**1設備1行**——同じ設備の2行目は作らせない
    （どちらの値が効くのか決まらなくなる）。"""
    sid = int(standard_id) if str(standard_id or '').strip() else None
    eq = _check_equipment(equipment)
    _ensure(c, STANDARD_DEF)
    if sid is None:
        for raw in STANDARD_DEF.fetch(c):
            if _same_eq(_txt(raw['設備名']), eq):
                sid = raw['刃組基準ID']
                break
    src = values if isinstance(values, dict) else {}
    vals = {'設備名': eq}
    for col, key, kind in _STANDARD_MAP:
        if key not in src:
            continue
        v = src[key]
        if kind == 'flag':
            vals[col] = None if v in (None, '') else (-1 if _flagged(v) else 0)
        elif kind == 'pos':
            vals[col] = view_pos(v, None)
        elif kind == 'text':
            vals[col] = (_txt(v) or None) if v is not None else None
        elif kind == 'int':
            vals[col] = _int(v)
        else:
            vals[col] = _num(v)
    if note is not None:
        vals['備考'] = _txt(note) or None
    return _put(c, STANDARD_DEF, sid, vals, uid, eq)


def standard_delete(c, standard_id):
    return _delete(c, STANDARD_DEF, standard_id)


def pick_replace(c, uid, equipment, table, rows, cols=None):
    """その設備の1つの表を**丸ごと置き換える**（旧い決まりの行もカテゴリの表として消して書き直す）。
    `cols`は列の並び（§9.530）——条件の無い列も並びとして残る。"""
    eq = _check_equipment(equipment)
    if table not in (PICK_CATEGORY, PICK_THICKNESS):
        raise ValueError('表は「刃のカテゴリ」か「刃厚」です。')
    tidy = _pick_tidy(table, rows)
    order = dict((k, o) for k, _l, o in PICK_TABLES)[table]
    cj = json.dumps(table_cols(cols, tidy, order), ensure_ascii=False)
    pick_reset(c, eq, table, commit=False)
    for i, r in enumerate(tidy):
        BLADEPICK_DEF.insert(c, {'設備名': eq, '表': table, '答え': r['answer'],
                                 '刃の組': r['group'] or None,
                                 '条件JSON': json.dumps(r['conditions'], ensure_ascii=False),
                                 '備考': r['note'] or None, '列JSON': cj, '表示順': (i + 1) * 10, '有効': -1}, uid)
    c.commit()
    return len(tidy)


def pick_reset(c, equipment, table, commit=True):
    """その表の登録を消して**未登録（今までの選び方）へ戻す**。カテゴリの表は旧い決まりの行も消す。"""
    eq = _check_equipment(equipment)
    _ensure(c, BLADEPICK_DEF)
    n = 0
    for r in pick_rows(c, True, eq):
        if r['table'] == table:
            c.cursor().execute('DELETE FROM [%s] WHERE [刃選択ID]=?' % BLADEPICK_TABLE, [r['id']])
            n += 1
    if commit:
        c.commit()
    return n


def hold_reset(c, equipment):
    """その設備の登録を消して**未登録へ戻す**（表は空＝既定行だけになる）。
    「既定へ戻す」は本当に空へ帰す（§9.243）——種を行として保存しない。"""
    eq = _txt(equipment)
    if not eq:
        raise ValueError('設備を選んでください。')
    _ensure(c, HOLDPICK_DEF)
    cur = c.cursor()
    cur.execute('DELETE FROM [%s] WHERE [設備名]=?' % HOLDPICK_TABLE, [eq])
    n = cur.rowcount
    c.commit()
    return n


def hold_replace(c, uid, equipment, rows, cols=None):
    """その設備の条件表を**丸ごと置き換える**（表は1枚として編集するので）。
    戻りは保存した行数（既定行を含む）。`cols`は列の並び（§9.530）。"""
    eq = _txt(equipment)
    if not eq:
        raise ValueError('設備を選んでください。')
    _ensure(c, HOLDPICK_DEF)
    tidy = _hold_tidy(rows)
    cj = json.dumps(table_cols(cols, tidy, HOLD_ORDER), ensure_ascii=False)
    cur = c.cursor()
    cur.execute('DELETE FROM [%s] WHERE [設備名]=?' % HOLDPICK_TABLE, [eq])
    for i, r in enumerate(tidy):
        HOLDPICK_DEF.insert(c, {'設備名': eq,
                                '条件JSON': json.dumps(r['conditions'], ensure_ascii=False),
                                '保持方式': r['hold'], '備考': r['note'] or None,
                                'フィンガー材質': r['material'] or None, '列JSON': cj,
                                '表示順': (i + 1) * 10, '有効': -1}, uid)
    c.commit()
    return len(tidy)
