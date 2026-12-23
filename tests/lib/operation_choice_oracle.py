"""operation_choice_oracle.py: 操業データ選択肢マスタの書き手の**Python 版の写し**（§9.759・凍結した答えの係）。

書き手は Rust の`desktop/core/src/operation_choice.rs`の1か所へ移した（本番の Python からは消してある）。
この写しは**Python 版が何と答えていたか**を残し、`test_opchoicewrite.py`（Rust の書き手との突き合わせ）と
`test_tabledef.py`等の純粋な網が使う。Python 側を消す段（P7）で、この写しも試験表へ畳んで消す。
"""
from backend.db_access import path_config_rows
from path_config_oracle import set_path_config
from backend.repositories.master_repo import tables
from backend.quiet import quiet
from operation_repo_oracle import (
    CHOICE_DEF,
    CHOICE_SEEDS,
    CHOICE_TABLE,
    ITEM_TABLE,
    LEGACY_CHOICE_GROUPS,
    _LEGACY_MIGRATED_KEY,
    _legacy_source_rows,
    _norm_equipment,
    choice_usage,
)
from operation_item_oracle import ensure_item_table


def _ensure_choice_columns(c):
    # **足すのは`add_missing_columns()`の1箇所**（§9.315）——同時に読みに
    # 来た2本が両方足しに行くと、後の1本が`duplicate column name`で落ちる。
    return bool(CHOICE_DEF.add_missing(c))


def ensure_choice_table(c):
    names = tables(c)
    if CHOICE_TABLE not in names:
        # **列は`CHOICE_DEF`から作る**（§9.324 R1）——CREATEだけが古いままだと
        # 新しいDBで最初の1回だけ`no such column`になる（帳票ブロックで実際に
        # 起きていた形）。
        CHOICE_DEF.create(c)
        _seed_choices(c)
        return True
    _ensure_choice_columns(c)
    return False


def _seed_choices(c):
    cur = c.cursor()
    for name, values in CHOICE_SEEDS:
        for i, v in enumerate(values):
            cur.execute('INSERT INTO [操業データ選択肢マスタ] '
                        '([選択肢名],[値],[表示順],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) '
                        'VALUES (?,?,?,-1,?,?,Now(),Now())',
                        [name, v, (i + 1) * 10, 'migrate:seed', 'migrate:seed'])
    c.commit()


def choice_used_bump(c, name, value, n=1):
    """選ばれた回数を1つ増やす（§9.248 ⑤）。**無ければ何もしない**
    ——手で打った値（選択肢に無い値）まで行を作ると、マスタが打ち間違いで
    膨れる（§9.226 ①「手打ちの値は選択肢マスタへ足さない」）。"""
    nm = str(name or '').strip()
    v = str(value or '')
    if not nm or not v:
        return 0
    try:
        ensure_choice_table(c)
    except Exception as _e:
        quiet('表を用意できない（数えずに0を返す）',_e)
        return 0
    cur = c.cursor()
    cur.execute(f'UPDATE [{CHOICE_TABLE}] '
                'SET [使用回数]=COALESCE([使用回数],0)+? '
                'WHERE [選択肢名]=? AND [値]=?', [int(n), nm, v])
    c.commit()
    return cur.rowcount


def choice_upsert(c, name, value, uid, order=None, choice_id=None, enabled=None, note=None,
                  reading=None, equipment=None, parent_value=None):
    """選択肢を1件書く。**`enabled=None`は「送っていない」で、今の値を残す**
       （§9.212 ②）——`True`を既定にすると、説明だけを直す呼び出しが
       「出さない」にしてあった行を毎回「出す」へ戻す。新規のときだけ`True`。"""
    ensure_choice_table(c)
    name = str(name or '').strip()
    value = str(value if value is not None else '').strip()
    if not name:
        raise ValueError('選択肢名を入力してください。')
    if not value:
        raise ValueError('値を入力してください。')
    cur = c.cursor()
    if choice_id is not None:
        # **送っていない項目は今の値を残す**（§9.212 ②）。1つ書き漏らすと
        # その設定だけが保存のたびに消える。並び順も同じ——空欄で保存した
        # つもりがNULLになると、その行だけ先頭へ飛ぶ。
        hit = CHOICE_DEF.get(c, int(choice_id)) or {}
        if order is None:
            order = hit.get('表示順')
        if note is None:
            note = hit.get('説明') or ''
        if reading is None:
            reading = hit.get('よみ') or ''
        if equipment is None:
            equipment = hit.get('対象設備') or ''
        if enabled is None:
            enabled = bool(hit.get('有効', -1))
        # §9.306 **送っていない親の値は今の値を残す**（§9.212 ②）——1つ
        # 書き漏らすと、他の欄を直しただけで親子の割り当てが消える。
        if parent_value is None:
            parent_value = hit.get('親の値') or ''
        CHOICE_DEF.update(c, int(choice_id),
                          {'選択肢名': name, '値': value, '説明': str(note or ''),
                           '表示順': order, '有効': -1 if enabled else 0,
                           'よみ': str(reading or ''),
                           '対象設備': _norm_equipment(equipment),
                           '親の値': _norm_equipment(parent_value)}, uid)
        return int(choice_id)
    # 自然キーは(選択肢名,値)。同じ値を2つ並べない——どちらを選んでも同じ。
    hits = CHOICE_DEF.fetch(c, '[選択肢名]=? AND [値]=?', [name, value], order_by='')
    if hits:
        hit = hits[0]
        CHOICE_DEF.update(c, hit['選択肢ID'],
                          {'表示順': hit['表示順'] if order is None else order,
                           '説明': str((hit['説明'] if note is None else note) or ''),
                           '有効': -1 if (bool(hit['有効']) if enabled is None else enabled) else 0,
                           'よみ': str((hit['よみ'] if reading is None else reading) or ''),
                           '対象設備': _norm_equipment(hit['対象設備'] if equipment is None
                                                   else equipment),
                           '親の値': _norm_equipment((hit['親の値'] or '') if parent_value is None
                                                  else parent_value)}, uid)
        return int(hit['選択肢ID'])
    if order is None:
        cur.execute('SELECT MAX([表示順]) FROM [操業データ選択肢マスタ] WHERE [選択肢名]=?', [name])
        top = cur.fetchone()[0] or 0
        order = int(top) + 10
    return CHOICE_DEF.insert(c, {'選択肢名': name, '値': value, '説明': str(note or ''),
                                 '表示順': order,
                                 '有効': -1 if (True if enabled is None else enabled) else 0,
                                 'よみ': str(reading or ''),
                                 '対象設備': _norm_equipment(equipment),
                                 '親の値': _norm_equipment(parent_value)}, uid)


def choice_rename_group(c, src, dst, uid):
    """まとまりの名前を変える(§9.221 ②)。**参照している項目の`[選択肢名]`も
    一緒に書き換える**——結び付けは名前なので(§9.215)、片方だけ変えると
    その項目の選択肢が黙って消える。

    移動先に同じ値が既にあるときは**その行を残して古いほうを消す**
    （同じ値が2つ並ぶと、どちらを選んでも同じで選ぶ意味が無い）。"""
    ensure_choice_table(c)
    src = str(src or '').strip()
    dst = str(dst or '').strip()
    if not src or not dst:
        raise ValueError('まとまり名を入力してください。')
    cur = c.cursor()
    cur.execute(f'SELECT [値] FROM [{CHOICE_TABLE}] WHERE [選択肢名]=?', [dst])
    taken = {str(r[0] or '').strip().casefold() for r in cur.fetchall()}
    cur.execute(f'SELECT [選択肢ID],[値] FROM [{CHOICE_TABLE}] WHERE [選択肢名]=?', [src])
    moved = 0
    for cid, val in cur.fetchall():
        if str(val or '').strip().casefold() in taken:
            cur.execute(f'DELETE FROM [{CHOICE_TABLE}] WHERE [選択肢ID]=?', [cid])
            continue
        cur.execute(f'UPDATE [{CHOICE_TABLE}] SET [選択肢名]=?,[更新者ID]=?,[更新日時]=Now() '
                    'WHERE [選択肢ID]=?', [dst, uid, cid])
        moved += 1
    ensure_item_table(c)
    cur.execute(f'UPDATE [{ITEM_TABLE}] SET [選択肢名]=?,[更新者ID]=?,[更新日時]=Now() '
                'WHERE [選択肢名]=?', [dst, uid, src])
    c.commit()
    return moved


def choice_delete_group(c, name, uid):
    """まとまりごと消す。**使っている項目があれば断る**（§9.216 ④の裏返し
    ——消すとその項目は黙って空の欄になる）。"""
    ensure_choice_table(c)
    name = str(name or '').strip()
    if not name:
        raise ValueError('まとまり名がありません。')
    # **読めなかったら消さない**（§9.117）。`choice_usage`が None を返すのは
    # 「使っている項目を数えられなかった」であって「誰も使っていない」では
    # ない。取り違えると、使用中のまとまりを丸ごと物理削除して、参照して
    # いた項目が黙って空の欄になる。
    usage = choice_usage(c)
    if usage is None:
        raise ValueError('「%s」を使っている項目を確かめられませんでした。'
                         '消すと使っている項目の選択肢が黙って空になるため、'
                         '中止します。マスタ管理を開き直してからもう一度お試し'
                         'ください。' % name)
    used = usage.get(name) or []
    if used:
        raise ValueError('「%s」は %d 件の項目が使っています（%s）。先に項目側の'
                         '選択肢を差し替えてください。' % (name, len(used), '、'.join(used[:4])))
    cur = c.cursor()
    cur.execute(f'DELETE FROM [{CHOICE_TABLE}] WHERE [選択肢名]=?', [name])
    c.commit()
    return cur.rowcount


def choice_reorder(c, ids, uid):
    """1つのまとまりの中の並びをまとめて書く。**渡された行だけ**を触る
    （§9.212 ②と同じ約束）。"""
    ensure_choice_table(c)
    cur = c.cursor()
    n = 0
    for i, cid in enumerate(ids):
        try:
            key = int(cid)
        except (TypeError, ValueError):
            continue
        cur.execute(f'UPDATE [{CHOICE_TABLE}] SET [表示順]=?,[更新者ID]=?,[更新日時]=Now() '
                    'WHERE [選択肢ID]=?', [(i + 1) * 10, uid, key])
        n += cur.rowcount
    c.commit()
    return n


def choice_delete(c, choice_id, uid):
    ensure_choice_table(c)
    cur = c.cursor()
    cur.execute('DELETE FROM [操業データ選択肢マスタ] WHERE [選択肢ID]=?', [int(choice_id)])
    c.commit()
    return cur.rowcount


def migrate_legacy_choice_masters(c):
    """1度だけ、6つのマスタを選択肢マスタへ写す。**目印はパス設定マスタ**
    （データソースの種まきと同じ作法）——「行が無ければ写す」にすると、
    利用者が全部消した瞬間に復活する消せないマスタになる。"""
    ensure_choice_table(c)
    if path_config_rows(c).get(_LEGACY_MIGRATED_KEY):
        return False
    rows, failed = _legacy_source_rows(c)
    for group, value, reading, equipment, order in rows:
        try:
            choice_upsert(c, group, value, 'migrate:legacy', order=order,
                          reading=reading, equipment=equipment)
        except ValueError:
            continue
    # 組み込みの欄へ**まとまり名を張る**。触っていない欄だけ（既に選ばれて
    # いれば現場の設定が勝つ）。
    ensure_item_table(c)
    cur = c.cursor()
    for group, key in LEGACY_CHOICE_GROUPS:
        cur.execute(f"UPDATE [{ITEM_TABLE}] SET [選択肢名]=? "
                    "WHERE [組み込みキー]=? AND ([選択肢名] IS NULL OR [選択肢名]='')",
                    [group, key])
    c.commit()
    # **1つでも読めなかったら目印を立てない。** 立ててしまうと、読めなかった
    # まとまり（列名のゆれ・古い版に無い列・共有越しの一時的な失敗——まさに
    # 上の except が吸収している事象）が0件のまま「移行済み」になり、次に
    # 開いたときには二度と写されない。写せたぶんは既に入っているので、
    # 次回はそこから続き（choice_upsert は同じ値を二重に作らない）。
    if failed:
        return False
    set_path_config(c, _LEGACY_MIGRATED_KEY, 'done', 'migrate:legacy')
    return True
