"""operation_item_oracle.py: 操業データ項目マスタの「項目の登録・更新・削除」の**Python 版の写し**（§9.761・凍結した答えの係）。

書き手は Rust の`desktop/core/src/operation_item.rs`の1か所へ移した（本番の Python からは消してある）。
この写しは**Python 版が何と答えていたか**を残し、`test_opitemwrite.py`（Rust の書き手との突き合わせ）と
`test_tabledef.py`等の純粋な網が使う。Python 側を消す段（P7）で、この写しも試験表へ畳んで消す。
帳票ブロックの参照の付け替えは別の書き手（Rust）なので、ここでは`item_rename_references`を持たず 0 を返す。

種と表の用意（`ensure_item_table`一式・§9.763）もここへ凍結した。

並び・群・記録配置の3口（`item_layout_save`／`record_layout_save`／`group_flags_save`・§9.762）もここへ凍結した。
"""
from operation_repo_oracle import (
    ITEM_DEF, ITEM_TABLE, PLACE_PREP, LAYOUT_OVERRIDE_KEYS, _override_map, item_rows, items_for_equipment,
    normalize_item_type, normalize_place, normalize_span, normalize_widget,
    normalize_step, normalize_unit_place, normalize_align, normalize_value_format, normalize_digits,
    stored_role, look_text, normalize_layout, normalize_group_span, normalize_limit_source,
    normalize_source_note, normalize_auto_value, normalize_choice_order, normalize_blank_tint,
    normalize_round_mode, BUILTIN_SEEDS, PLACE_MOTHER, PLACE_QUALITY, SPAN_UNIT,
)
from backend.repositories.master_repo import tables
from backend.quiet import quiet
from backend.db_access import path_config_rows
from path_config_oracle import set_path_config


def item_rename_references(c, old, new, uid):
    return 0


# **渡されなかったら今の値を保つ**列（§9.212 ②「送った項目だけ書く」）。
# [引数名] → (列名, 読み方)。設定窓は`dummy`を送らないので、触るたびに空きが解けては困る。
# 出どころ（§9.231 ②）・添え書きの置き場（§9.233 ⑤）・自動で入る値の鍵
# （§9.234 ②）・記録表示（§9.242 ④。**NULLは「出す」**）・選択肢の並び
# （§9.248 ⑤）・式（§9.256）・未入力の配色（§9.286 ⑥）・丸め方（§9.307）・
# 間接登録（§9.323 ①）も同じ約束——設定窓の他の段から保存したときに、
# 決めた値が黙って消えては困る（§9.223 ②と同じ形で7度踏んだ）。
_KEEP_WHEN_UNSENT = {
    'dummy': ('ダミー', bool),
    'no_blank': ('空欄なし', bool),
    'min_from': ('最小の出どころ', None),
    'max_from': ('最大の出どころ', None),
    'source_note': ('出どころ表示', None),
    'auto_value': ('自動値', None),
    'record_show': ('記録表示', lambda v: True if v is None else bool(v)),
    'choice_order': ('選択肢の並び', None),
    'auto_formula': ('自動計算式', None),
    'blank_tint': ('未入力配色', None),
    'round_mode': ('丸め方', None),
    'inline_add': ('手打ちを登録', bool),
}


def _keep_unsent(hit, sent):
    """送られなかった（`None`の）値を、いまの行の値で埋めて返す。新しい行（`hit`が無い）はそのまま。"""
    if hit is None:
        return sent
    out = dict(sent)
    for arg, (col, read) in _KEEP_WHEN_UNSENT.items():
        if out[arg] is None:
            out[arg] = read(hit[col]) if read else hit[col]
    return out


def _saved_order(cur, hit, item_id, equipment, name):
    """並び順を渡していないときの今の値（§9.212 ②と同じ約束）。無ければ`None`。"""
    if item_id is not None:
        return hit['表示順'] if hit is not None else None
    cur.execute('SELECT [表示順] FROM [操業データ項目マスタ] '
                'WHERE [設備名]=? AND [項目名]=?', [equipment, name])
    h = cur.fetchone()
    return h[0] if h else None


def _item_vals(*, equipment, group, name, order, kind, decimals, vmin, vmax, choice, unit,
               required, note, enabled, builtin, place, span, fold, show_when, widget,
               initial, free_text, step, unit_place, align, value_format, digits, role,
               look, layout, group_span, dummy, no_blank, min_from, max_from, source_note,
               auto_value, record_show, choice_order, auto_formula, blank_tint, round_mode,
               inline_add):
    """1行ぶんの書く値。書く列は**この辞書の鍵だけ**（`ITEM_DEF`が知らない列は断る）。

    ここに無い列（`[設備別レイアウト]`・`[記録群]`・`[記録順]`）は専用の口が書き、
    ここでは触らない——以前は`args`の44個を3本のSQLと**位置で**突き合わせて
    おり、列を1つ足すたびに「末尾へ足すこと」を4箇所で気を付けていた。
    """
    return {
        '設備名': equipment, '群': str(group or '').strip(), '項目名': name,
        '表示順': order, '型': kind, '小数桁': decimals, '最小値': vmin, '最大値': vmax,
        '選択肢名': str(choice or '').strip(), '単位': str(unit or '').strip(),
        '必須': -1 if required else 0, '備考': str(note or ''), '有効': -1 if enabled else 0,
        '組み込みキー': builtin, '置き場': normalize_place(place), '列幅': normalize_span(span),
        '群折りたたみ': -1 if fold else 0,
        '表示条件': (','.join(x.strip() for x in (show_when or []) if str(x).strip())
                 if isinstance(show_when, (list, tuple)) else str(show_when or '')),
        '入力方法': normalize_widget(widget),
        # §9.220 ②③⑤。初期値は**そのまま文字で持つ**——選択肢の値も
        # 数値も同じ1つの列に入るので、型ごとに解釈するのは読む側の仕事。
        '初期値': str(initial or ''), '手打ち可': -1 if free_text else 0,
        'ステップ量': normalize_step(step),
        # §9.221 ⑦。見せ方は保存値をそのまま持つ（効くかどうかの判定は
        # 読む側の`_row_to_item`が1箇所で行う）。
        '単位位置': normalize_unit_place(unit_place), '文字寄せ': normalize_align(align),
        '表示書式': normalize_value_format(value_format), '表示桁数': normalize_digits(digits),
        # §9.223 ①③。役割は**組み込みキーと同じ語**で持つ（移行前の行が
        # 空でも`role_of()`が組み込みキーを役割として読むので、書き足す
        # 必要が無い）。見た目は既定なら空文字（行に意味の無い値を残さない）。
        # **組み込みキーと同じ役割は保存しない**（§9.300 ③）。判定は
        # `stored_role()`の1箇所——ここで落とさないと、組み込みの欄を
        # 開いて保存しただけで暫定が明示に化け、二度と下がらなくなる。
        '役割': stored_role(role, builtin), '意匠': look_text(look),
        # §9.226 ①③
        '並べ方': normalize_layout(layout), '群幅': normalize_group_span(group_span),
        # §9.228 ② ダミー（空き）は**項目1枚の属性**。§9.228 ④ 空欄の札を並べないか。
        'ダミー': -1 if dummy else 0, '空欄なし': -1 if no_blank else 0,
        # §9.231 ② 上下限の出どころ。空＝この行の数をそのまま使う。
        '最小の出どころ': normalize_limit_source(min_from),
        '最大の出どころ': normalize_limit_source(max_from),
        # §9.233 ⑤ 自動で入る値の添え書きの置き場。
        '出どころ表示': normalize_source_note(source_note),
        # §9.234 ② 自動で入る値の鍵。空＝人が打つ欄。
        '自動値': normalize_auto_value(auto_value),
        # §9.242 ④ ③「記録した値」へ出すか。**既定は出す**（Noneも出す）。
        '記録表示': 0 if record_show is False else -1,
        # §9.248 ⑤ 選択肢の並び。§9.256 式で作る自動値の式。
        '選択肢の並び': normalize_choice_order(choice_order),
        '自動計算式': str(auto_formula or '').strip(),
        # §9.286 ⑥ 未入力の配色。§9.307 入力値の丸めの向き（単位は`[ステップ量]`）。
        '未入力配色': normalize_blank_tint(blank_tint),
        '丸め方': normalize_round_mode(round_mode),
        # §9.323 ① 測定画面からその場で選択肢マスタへ足せるか。
        '手打ちを登録': -1 if inline_add else 0,
    }


def _insert_or_update_by_key(c, cur, uid, equipment, name, order, vals):
    """IDを持たない保存。自然キーは(設備名,項目名)——同じ設備に同じ名前を2つ置かない
    （値はこの名前を鍵にレコードへ入るので、2つあるとどちらの値か決まらない）。"""
    cur.execute('SELECT [項目ID] FROM [操業データ項目マスタ] WHERE [設備名]=? AND [項目名]=?',
                [equipment, name])
    same = cur.fetchone()
    if same:
        # 鍵そのもの（設備名・項目名）は書き換えない。
        ITEM_DEF.update(c, same[0], {k: v for k, v in vals.items()
                                     if k not in ('設備名', '項目名')}, uid)
        return int(same[0])
    if order is None:
        cur.execute('SELECT MAX([表示順]) FROM [操業データ項目マスタ]')
        top = cur.fetchone()[0] or 0
        vals['表示順'] = int(top) + 10
    return ITEM_DEF.insert(c, vals, uid)


def item_upsert(c, uid, equipment='*', group='', name='', order=None, kind='文字',
                decimals=None, vmin=None, vmax=None, choice='', unit='',
                required=False, note='', enabled=True, item_id=None,
                place=None, span=None, fold=None, show_when=None, builtin=None,
                widget=None, initial=None, free_text=None, step=None,
                unit_place=None, align=None, value_format=None, digits=None,
                role=None, look=None, layout=None, group_span=None, report=None,
                dummy=None, no_blank=None, min_from=None, max_from=None,
                source_note=None, auto_value=None, record_show=None,
                choice_order=None, auto_formula=None, blank_tint=None,
                round_mode=None, inline_add=None):
    ensure_item_table(c)
    name = str(name or '').strip()
    if not name:
        raise ValueError('項目名を入力してください。')
    equipment = str(equipment or '').strip() or '*'
    kind = normalize_item_type(kind)
    cur = c.cursor()
    # **組み込みの行は付け替えられない**（§9.216 ②）。組み込みキーは画面が
    # 持っている入力欄そのものを指すので、後から書き換えると「どの欄の設定
    # なのか」が決まらなくなる。既存行のキーはそのまま残す。
    hit = ITEM_DEF.get(c, int(item_id)) if item_id is not None else None
    cur_builtin = str(hit['組み込みキー'] or '').strip() if hit is not None else ''
    prev_name = str(hit['項目名'] or '').strip() if hit is not None else ''
    kept = _keep_unsent(hit, dict(
        dummy=dummy, no_blank=no_blank, min_from=min_from, max_from=max_from,
        source_note=source_note, auto_value=auto_value, record_show=record_show,
        choice_order=choice_order, auto_formula=auto_formula, blank_tint=blank_tint,
        round_mode=round_mode, inline_add=inline_add))
    if builtin is None:
        builtin = cur_builtin
    builtin = str(builtin or '').strip()
    if order is None:
        order = _saved_order(cur, hit, item_id, equipment, name)
    vals = _item_vals(
        equipment=equipment, group=group, name=name, order=order, kind=kind,
        decimals=decimals, vmin=vmin, vmax=vmax, choice=choice, unit=unit,
        required=required, note=note, enabled=enabled, builtin=builtin, place=place,
        span=span, fold=fold, show_when=show_when, widget=widget, initial=initial,
        free_text=free_text, step=step, unit_place=unit_place, align=align,
        value_format=value_format, digits=digits, role=role, look=look, layout=layout,
        group_span=group_span, **kept)
    if item_id is None:
        return _insert_or_update_by_key(c, cur, uid, equipment, name, order, vals)
    ITEM_DEF.update(c, int(item_id), vals, uid)
    # **名前で結び付いている設定も付け替える**（§9.226 ①）。
    moved = item_rename_references(c, prev_name, name, uid)
    if isinstance(report, dict):
        report['oldName'] = prev_name
        report['renamedRefs'] = moved
    return int(item_id)


def item_delete(c, item_id, uid):
    ensure_item_table(c)
    cur = c.cursor()
    cur.execute('DELETE FROM [操業データ項目マスタ] WHERE [項目ID]=?', [int(item_id)])
    c.commit()
    return cur.rowcount


def _override_json(m):
    import json
    m = {k: v for k, v in (m or {}).items() if v}
    return json.dumps(m, ensure_ascii=False) if m else None


def _same_as_common(key, value, common):
    """その鍵の値が共通の行と同じか（§9.239 ②）。

    **形をそろえてから比べる**——`showWhen`は共通側がリスト・上書き側が
    カンマ区切りの文字列、`fold`/`dummy`はAccess由来の`-1`と`True`という形で
    同じことを言う。素で比べると「同じなのに違う」と判定され、落とすはずの
    鍵が全部残る（＝この関数を足した意味が無くなる）。"""
    cur = common.get(key)
    if key == 'showWhen':
        norm = lambda v: ','.join(
            x.strip() for x in (v if isinstance(v, (list, tuple)) else str(v or '').split(','))
            if str(x).strip())
        return norm(value) == norm(cur)
    if key in ('fold', 'dummy'):
        return bool(value) == bool(cur)
    if key in ('order', 'span', 'groupSpan'):
        try:
            return int(value) == int(cur if cur is not None else 0)
        except (TypeError, ValueError):
            return False
    return str(value or '').strip() == str(cur or '').strip()


def _override_write(cur, uid, item_id, equipment, patch, common=None):
    """1行の「設備ごとの上書き」を書く（§9.239 ②）。

    **触った項目だけを重ねる**——`patch`に無い鍵はそのまま残す（§9.212 ②）。

    **共通と同じ値になった鍵は落とす**（`common`を渡したときだけ）。
    落とさないと、盤で1回並べ替えただけで**その設備の全部の欄が共通から
    切り離される**——以降どれだけ共通を直しても、その設備には1つも届かない
    （§9.198「既定へ戻す＝行を消す」と同じ理由。設定が黙って効かなくなる形は
    §CLAUDE 4）。判定に使う`common`は**上書きを重ねる前の行**であること。"""
    cur.execute(f'SELECT [設備別レイアウト] FROM [{ITEM_TABLE}] WHERE [項目ID]=?', [item_id])
    hit = cur.fetchone()
    m = _override_map(hit[0] if hit else None)
    eq = str(equipment or '').strip()
    if not eq:
        return 0
    one = dict(m.get(eq) or {})
    for k, v in (patch or {}).items():
        if k not in LAYOUT_OVERRIDE_KEYS:
            continue
        if v is None or (common is not None and _same_as_common(k, v, common)):
            one.pop(k, None)
        else:
            one[k] = v
    if one:
        m[eq] = one
    else:
        m.pop(eq, None)
    cur.execute(f'UPDATE [{ITEM_TABLE}] SET [設備別レイアウト]=?,'
                '[更新者ID]=?,[更新日時]=Now() WHERE [項目ID]=?',
                [_override_json(m), uid, item_id])
    return cur.rowcount


def item_layout_save(c, uid, rows, equipment=''):
    """並び・群・列幅・置き場・必須・出す/出さないを**まとめて1回で**書く
    (§9.216 ②)。D&Dで並べ替える画面なので1行ずつのPOSTでは往復が増え、
    途中で切れると**並びが半分だけ変わった状態**が残る。

    **渡された行だけを書く**——一覧に出していない設備の行を巻き添えに
    しない（§9.212 ②と同じ約束）。

    **順番は「席の入れ替え」で書く**（§9.219 ③）。以前は渡された順に
    `(i+1)*10`を振っていたため、**一部の行だけを渡すと、その行が先頭へ
    集まって他の群のあいだへ割り込んだ**——同じ群が3つの帯に割れ、
    「その群へ項目を移動できない」という形で実機に出た。いま在る席
    （表示順）を集めて昇順に均し、**新しい並びでその席へ座らせる**ので、
    渡していない行との前後関係は1つも動かない。"""
    ensure_item_table(c)
    cur = c.cursor()
    todo = []
    for r in (rows or []):
        try:
            todo.append((int(r.get('id')), r))
        except (TypeError, ValueError):
            continue
    if not todo:
        return 0
    slots = []
    for item_id, _r in todo:
        cur.execute(f'SELECT [表示順] FROM [{ITEM_TABLE}] WHERE [項目ID]=?', [item_id])
        hit = cur.fetchone()
        slots.append(int(hit[0]) if hit and hit[0] is not None else 0)
    slots.sort()
    # 同じ席が2つあると順番が決まらないので、**厳密に増える形へ均す**。
    for i in range(1, len(slots)):
        if slots[i] <= slots[i - 1]:
            slots[i] = slots[i - 1] + 1
    n = 0
    eq = str(equipment or '').strip()
    if eq:
        # **設備を選んで並べているときは共通の行を書き換えない**（§9.239 ②）。
        # 書き換えると、その設備で並べ替えただけで**他の設備の並びも動く**
        # ——「設備ごと」にした意味が消える。
        # **共通と同じ値は上書きに残さない**（§9.239 ②）。盤は画面に出ている
        # 全部のカードを送ってくるので、比べずに書くと**1回並べ替えただけで
        # その設備の全部の欄が共通から切り離される**。材料は`item_rows()`＝
        # **上書きを重ねる前の行**（`items_for_equipment()`は重ねたあとなので
        # 使えない——自分の上書きと比べることになり、1つも落ちない）。
        base = {x['id']: x for x in item_rows(c, True)}
        for i, (item_id, r) in enumerate(todo):
            when = r.get('showWhen')
            if isinstance(when, (list, tuple)):
                when = ','.join(str(x).strip() for x in when if str(x).strip())
            n += _override_write(cur, uid, item_id, eq, {
                'group': str(r.get('group') or '').strip(),
                'order': slots[i],
                'span': normalize_span(r.get('span')),
                'place': normalize_place(r.get('place')),
                'fold': bool(r.get('fold')),
                'showWhen': str(when or ''),
            }, common=base.get(item_id))
        c.commit()
        return n
    for i, (item_id, r) in enumerate(todo):
        when = r.get('showWhen')
        if isinstance(when, (list, tuple)):
            when = ','.join(str(x).strip() for x in when if str(x).strip())
        cur.execute('UPDATE [操業データ項目マスタ] SET [群]=?,[表示順]=?,[列幅]=?,[置き場]=?,'
                    '[必須]=?,[有効]=?,[群折りたたみ]=?,[表示条件]=?,'
                    '[更新者ID]=?,[更新日時]=Now() WHERE [項目ID]=?',
                    [str(r.get('group') or '').strip(), slots[i],
                     normalize_span(r.get('span')), normalize_place(r.get('place')),
                     -1 if r.get('required') else 0,
                     0 if r.get('enabled') is False else -1,
                     -1 if r.get('fold') else 0,
                     str(when or ''), uid, item_id])
        n += cur.rowcount
    c.commit()
    return n


def record_layout_save(c, uid, rows):
    """③「記録した値」のカードの配置を**まとめて1回で**書く（§9.243）。

    利用者の指示:
      「現在操業データ項目マスタで設定している内容を候補に出して視覚的に
       配置して設定できるようなマスタを別で追加立ち上げして簡単にD&Dで
       配置修正再設定、編集できるようにしてほしいです」

    D&Dで組み替える盤なので、1行ずつのPOSTでは往復が増え、途中で切れると
    **並びが半分だけ変わった状態**が残る（`item_layout_save`と同じ理由）。

    書くのは3つだけ——`[記録表示]`（カードへ出すか）・`[記録群]`（カードの中の
    見出し）・`[記録順]`（カードの中の並び）。**型・選択肢・役割・意匠には
    触らない**（あちらは「何を記録するか」で、ここは「どう並べるか」）。

    **渡された行だけを書く**（§9.212 ②）——盤に出していない設備の行を
    巻き添えにしない。

    **群が空なら`[記録群]`も空へ戻す**——空＝この項目の`[群]`に従う、という
    既定へ帰れること（戻せない設定を作らない）。

    **順番も同じように戻せること**（`follow=True`で`[記録順]`をNULLへ）。
    ここを「必ず`(i+1)*10`で振り直す」にすると、盤の「既定へ戻す」を押しても
    **今日の`[表示順]`と同じ数を焼き付けるだけ**になり、あとで
    操業データ項目マスタの`[表示順]`を変えてもカードが追随しない
    （**押しても戻らない設定**になる。§9.169で「押しても保存されない設定」を
    作った罠と同じ形）。触っていない項目は`follow`のまま送られてくるので、
    **盤で掴んだ項目だけ**が並びから切り離される。

    順番は渡された順に`(i+1)*10`：ここは**カードの中だけの並び**で、他の画面と
    席を分け合っていないので、`item_layout_save`のような席の入れ替えは要らない。
    """
    ensure_item_table(c)
    cur = c.cursor()
    n = 0
    for i, r in enumerate(rows or []):
        try:
            item_id = int(r.get('id'))
        except (TypeError, ValueError):
            continue
        show = r.get('show')
        group = str(r.get('group') or '').strip()
        order = None if r.get('follow') else (i + 1) * 10
        cur.execute(f'UPDATE [{ITEM_TABLE}] SET [記録表示]=?,[記録群]=?,[記録順]=?,'
                    '[更新者ID]=?,[更新日時]=Now() WHERE [項目ID]=?',
                    [0 if show is False else -1, group, order, uid, item_id])
        n += cur.rowcount if cur.rowcount and cur.rowcount > 0 else 1
    c.commit()
    return n


def group_flags_save(c, uid, place, group, fold, show_when, group_span=None,
                     dummy=None, equipment=''):
    """群のふるまい（畳む・開く条件・幅）だけを、その群の全部の行へ書く
    (§9.216 ④／§9.226 ③)。

    **`item_layout_save`で代用しないこと。** あちらは行の中身をまるごと
    書くので、直前に1件だけ更新した内容（列幅など）を**古い写しで
    上書きしてしまう**（実際にそれで「列幅を変えても戻る」が起きた）。
    ここで触るのは3列だけ。

    **群幅は渡されたときだけ書く**（§9.212 ②の「送った項目だけ書く」）。
    畳むボタンを押しただけで幅まで既定へ戻るのでは、設定が黙って消える。"""
    ensure_item_table(c)
    if isinstance(show_when, (list, tuple)):
        show_when = ','.join(str(x).strip() for x in show_when if str(x).strip())
    cur = c.cursor()
    eq = str(equipment or '').strip()
    if eq:
        # **設備を選んでいるときは上書き側へ**（§9.239 ②）。以前はWHEREに
        # `[設備名]`が無く、設備Aで群を畳んだだけで**全設備の行**が畳まれた
        # ——「半分だけ設備ごと」という一番分かりにくい状態になる。
        # **効いている群で引く**——上書きで別の群へ移した項目は、共通の
        # `[群]`列とは食い違う。共通の列で引くと「盤で同じ帯に並んでいる
        # のに畳めない項目」が出る（設備ごとにした意味が半分消える）。
        want_g, want_p = str(group or ''), normalize_place(place)
        ids = [x['id'] for x in items_for_equipment(c, eq, True)
               if str(x.get('group') or '') == want_g
               and normalize_place(x.get('place')) == want_p]
        patch = {'fold': bool(fold), 'showWhen': str(show_when or '')}
        if group_span is not None:
            patch['groupSpan'] = normalize_group_span(group_span)
        if dummy is not None:
            patch['dummy'] = bool(dummy)
        n = 0
        # ここも**共通と同じ値なら上書きに残さない**（§9.239 ②）。畳んで
        # 開き直しただけで、その群が共通から切り離されてしまう。
        base = {x['id']: x for x in item_rows(c, True)}
        for i in ids:
            n += _override_write(cur, uid, i, eq, patch, common=base.get(i))
        c.commit()
        return n
    sets = '[群折りたたみ]=?,[表示条件]=?'
    args = [-1 if fold else 0, str(show_when or '')]
    if group_span is not None:
        sets += ',[群幅]=?'
        args.append(normalize_group_span(group_span))
    # ダミーも**渡されたときだけ**（§9.212 ②）。
    if dummy is not None:
        sets += ',[ダミー]=?'
        args.append(-1 if dummy else 0)
    cur.execute(f'UPDATE [{ITEM_TABLE}] SET {sets},'
                '[更新者ID]=?,[更新日時]=Now() '
                'WHERE COALESCE([群],\'\')=? AND COALESCE(NULLIF([置き場],\'\'),?)=?',
                args + [uid, str(group or ''), PLACE_PREP, normalize_place(place)])
    c.commit()
    return cur.rowcount


# ---- 表の用意・種（§9.763で本番の Python から移した・凍結） ----------------------------------------------------
ITEM_SEEDS = (
    ('ラフレベラー', 'ラフレベラー 入', '整数', 0, None, None, '', ''),
    ('ラフレベラー', 'ラフレベラー 出', '整数', 0, None, None, '', ''),
    ('ワインダーテンション', 'ワインダーテンション トータルユニット', '正の数', 1, None, None, '', ''),
    ('巻取り', '運転方式', '選択', 0, None, None, '運転方式', ''),
    ('巻取り', '設定張力 アンコイラ', '正の数', 1, None, None, '', ''),
    ('巻取り', '設定張力 MD', '正の数', 1, None, None, '', ''),
    ('巻取り', 'MDライナー 主', '選択', 0, None, None, 'MDライナー主', ''),
    ('巻取り', 'MDライナー ミニ', '選択', 0, None, None, 'MDライナーミニ', ''),
    ('巻取り', 'セパレータ クリアランス', '正の数', 1, None, None, '', ''),
    ('巻取り', 'セパレータ リコイラーモード', '選択', 0, None, None, 'リコイラーモード', ''),
    ('巻取り', '反り 入側ピンチ圧', '正の数', 1, None, None, '', ''),
    ('巻取り', '反り 出側デフライナー', '選択', 0, None, None, '出側デフライナー', ''),
    ('巻取り', 'その他 速度', '正の整数', 0, None, None, '', ''),
    ('巻取り', 'リール径', '選択', 0, None, None, 'リール径', 'mm'),
    ('巻取り', 'リコイラ拡大圧', '正の数', 1, None, None, '', ''),
    ('製品', '製品 内巻', '選択', 0, None, None, '内巻', ''),
    ('製品', '製品 後端', '選択', 0, None, None, '後端', ''),
    ('スリット', 'スリット 台車', '選択', 0, None, None, '台車', ''),
    ('スリット', 'スリット 刃厚', '選択', 0, None, None, '刃厚', ''),
    ('スリット', 'スリット 刃セット', '選択', 0, None, None, '刃セット', ''),
    ('スリット', 'スリット 刃径', '正の数', 1, None, None, '', 'mm'),
    # **クリアランスは小数2桁**（0.13mm など。利用者の指示・§9.606）。1桁だと 0.13 が 0.1 で記録された。
    ('スリット', 'スリット クリアランス', '正の数', 2, None, None, '', ''),
    # 利用者の一覧でここだけ「正の数」ではなく「数値」だった＝**マイナスも入る**。
    ('スリット', 'スリット 実ラップ', '数値', 1, None, None, '', ''),
    ('スリット', 'スリット R/F', '選択', 0, None, None, 'R/F', ''),
    ('スリット', 'スリット 大径リング色', '選択', 0, None, None, 'リング色', ''),
    ('スリット', 'スリット 小径リング色', '選択', 0, None, None, 'リング色', ''),
)


def _ensure_item_columns(c):
    cur = c.cursor()
    have = {r[1] for r in cur.execute(f'PRAGMA table_info([{ITEM_TABLE}])')}
    # **マスの数え方が変わったことの目印は「列そのもの」**（§9.218 ②）。
    # 6マス→12マスにしたので、保存済みの`[列幅]`は倍にしないと**全部が
    # 半分の幅になる**。専用の目印を別に持つと、それを消したときに二重に
    # 掛かる——`[入力方法]`が無い＝12マスへ移る前の行、という1つの事実で
    # 判断する（列を足す作業そのものが1度きりなので、目印として確実）。
    grow = '入力方法' not in have and '列幅' in have
    # **足すのは`add_missing_columns()`の1箇所**（§9.315）。ここが
    # 「読んでから足すまでに別のリクエストが足す」で落ちていた
    # （利用者の報告『duplicate column name: 丸め方』。その版へ上げた
    # 最初の1回だけ起き、リロードすると直る）。
    added = ITEM_DEF.add_missing(c)
    if grow:
        cur.execute(f'UPDATE [{ITEM_TABLE}] SET [列幅]=[列幅]*{SPAN_UNIT} '
                    'WHERE [列幅] IS NOT NULL AND [列幅]>0')
        c.commit()
    return bool(added)


def _seed_builtins(c):
    """準備の入力欄をマスタの行として置く。**1度だけ**（組み込みの行が
    1つも無いときだけ）——利用者が消した行を毎回作り直すと、消せない設定に
    なってしまう。"""
    cur = c.cursor()
    cur.execute(f"SELECT COUNT(*) FROM [{ITEM_TABLE}] "
                "WHERE [組み込みキー] IS NOT NULL AND [組み込みキー]<>''")
    if (cur.fetchone() or [0])[0]:
        return False
    # **組み込みは先頭へ**。自由項目（挙がっていた26項目）は既に並んでいるので、
    # そのぶんを後ろへ送ってから前を空ける（並びの意味は変えない）。
    cur.execute(f'UPDATE [{ITEM_TABLE}] SET [表示順]=COALESCE([表示順],0)+1000')
    for i, (key, group, name, span, req, place, fold, when) in enumerate(BUILTIN_SEEDS):
        cur.execute(f'INSERT INTO [{ITEM_TABLE}] '
                    '([設備名],[群],[項目名],[表示順],[型],[小数桁],[最小値],[最大値],'
                    '[選択肢名],[単位],[必須],[備考],[有効],[組み込みキー],[置き場],[列幅],'
                    '[群折りたたみ],[表示条件],[入力方法],[登録者ID],[更新者ID],[登録日時],[更新日時]) '
                    "VALUES (?,?,?,?,'',NULL,NULL,NULL,'','',?,'',-1,?,?,?,?,?,'',?,?,Now(),Now())",
                    ['*', group, name, (i + 1) * 10, -1 if req else 0,
                     key, place, span, -1 if fold else 0, when,
                     'migrate:seed', 'migrate:seed'])
    c.commit()
    return True


# 後から足した組み込みの欄の種まき（§9.232）。**目印はパス設定マスタ**
# （`migrate_legacy_choice_masters`と同じ作法）——「行が無ければ足す」に
# すると、利用者が消した瞬間に復活する**消せない欄**になる。
_MOTHER_SEEDED_KEY = '__op_mother_seeded__'
_MOTHER_KEYS = tuple(x[0] for x in BUILTIN_SEEDS if x[5] == PLACE_MOTHER)


def seed_mother_builtins(c):
    """母材の11欄をマスタの行として置く（既に組み込みの行がある端末向け）。

    `_seed_builtins()`は「組み込みの行が1つも無い」ときだけ走るので、
    先に立ち上がっている端末では**後から足した欄が一生入らない**。
    ここは**1度だけ**・**まだ無い鍵だけ**足す。
    """
    if path_config_rows(c).get(_MOTHER_SEEDED_KEY):
        return 0
    cur = c.cursor()
    cur.execute(f"SELECT [組み込みキー] FROM [{ITEM_TABLE}] "
                "WHERE [組み込みキー] IS NOT NULL AND [組み込みキー]<>''")
    have = {str(r[0]).strip() for r in cur.fetchall()}
    if not have:
        # まだ1つも無い＝`_seed_builtins()`が全部入れる。目印だけ立てて任せる。
        set_path_config(c, _MOTHER_SEEDED_KEY, 'done', 'migrate:mother')
        return 0
    cur.execute(f'SELECT MAX([表示順]) FROM [{ITEM_TABLE}]')
    base = int((cur.fetchone() or [0])[0] or 0)
    made = 0
    for i, (key, group, name, span, req, place, fold, when) in enumerate(BUILTIN_SEEDS):
        if place != PLACE_MOTHER or key in have:
            continue
        cur.execute(f'INSERT INTO [{ITEM_TABLE}] '
                    '([設備名],[群],[項目名],[表示順],[型],[小数桁],[最小値],[最大値],'
                    '[選択肢名],[単位],[必須],[備考],[有効],[組み込みキー],[置き場],[列幅],'
                    '[群折りたたみ],[表示条件],[入力方法],[登録者ID],[更新者ID],[登録日時],[更新日時]) '
                    "VALUES (?,?,?,?,'',NULL,NULL,NULL,'','',?,'',-1,?,?,?,?,?,'',?,?,Now(),Now())",
                    ['*', group, name, base + (i + 1) * 10, -1 if req else 0,
                     key, place, span, -1 if fold else 0, when,
                     'migrate:mother', 'migrate:mother'])
        made += 1
    c.commit()
    set_path_config(c, _MOTHER_SEEDED_KEY, 'done', 'migrate:mother')
    return made


# ---------------------------------------------------------------------------
# 組み込みの欄の初期値（§9.286 ⑤、利用者の指示）
# ---------------------------------------------------------------------------
# 「操業データのカスタム機能ができる前から入力値としてあった項目で、途中から
#  汎用仕様に落とし込んだものの中に、初期値を『-』でハードコーディングして
#  いるものが残っており、『オペレータ』や『検査員』や『板厚測定器』など他にも
#  同様に存在しています。初期値も含めて汎用化対応しているので、
#  ハードコーディング部分を除去してきれいに汎用部品のみで対応できるように
#  してください。」
#
# **直したのはサーバーではなく画面のほう**（`base.js`の`optionFill()`と
# `measure-view.js`の`blankMeasure()`）。`-`は「選ばない」の**札の字**で
# あって値ではないのに、画面が値として`operator:'-'`を書き込んでいたため、
# `applyInitials()`が見る「まだ何も選ばれていない」の判定を画面の側が先に
# 埋めてしまい、**マスタの`[初期値]`が一度も効かなかった**。
#
# **`上出し`・`指定なし`のような「値として意味のある既定」は触っていない**
# ——あれは「選んでいない」ではなく1つの選択肢なので、空にすると
# 設定を触っていない現場の見え方が黙って変わる（§9.132）。


_QUALITY_NOTE_KEY = '__op_quality_note_seeded__'
# 品質情報の下に最初から置く1欄（§9.606）。名前・型・幅はマスタで変えられ、消せば戻らない（印で1度だけ）。
QUALITY_NOTE_SEED = ('品質', '品質メモ', '文字', 12)


def seed_quality_note(c):
    """品質情報の下の欄を1つ置く（**1度だけ**・その置き場にまだ1つも無いときだけ）。置いた数を返す。"""
    if path_config_rows(c).get(_QUALITY_NOTE_KEY):
        return 0
    cur = c.cursor()
    cur.execute(f'SELECT COUNT(*) FROM [{ITEM_TABLE}] WHERE [置き場]=?', [PLACE_QUALITY])
    made = 0
    if not (cur.fetchone() or [0])[0]:
        cur.execute(f'SELECT MAX([表示順]) FROM [{ITEM_TABLE}]')
        base = int((cur.fetchone() or [0])[0] or 0)
        group, name, kind, span = QUALITY_NOTE_SEED
        cur.execute(f'INSERT INTO [{ITEM_TABLE}] '
                    '([設備名],[群],[項目名],[表示順],[型],[小数桁],[最小値],[最大値],'
                    '[選択肢名],[単位],[必須],[備考],[有効],[置き場],[列幅],'
                    '[登録者ID],[更新者ID],[登録日時],[更新日時]) '
                    "VALUES (?,?,?,?,?,NULL,NULL,NULL,'','',0,'',-1,?,?,?,?,Now(),Now())",
                    ['*', group, name, base + 10, kind, PLACE_QUALITY, span, 'migrate:quality', 'migrate:quality'])
        made = 1
        c.commit()
    set_path_config(c, _QUALITY_NOTE_KEY, 'done', 'migrate:quality')
    return made


def ensure_item_table(c):
    names = tables(c)
    if ITEM_TABLE not in names:
        # **列は`ITEM_DEF`から作る**（§9.324 R1）——CREATEだけが古いままだと
        # 新しいDBで最初の1回だけ`no such column: 役割`になる（実際に起きていた）。
        ITEM_DEF.create(c)
        _seed_items(c)
        _seed_builtins(c)
        # 種はもう新しい値なので、改訂の印だけ立てる（後で利用者が選び直した値を改訂が上書きしない）。
        revise_seeds(c)
        seed_quality_note(c)
        return True
    _ensure_item_columns(c)
    _seed_builtins(c)
    try:
        revise_seeds(c)
        seed_quality_note(c)
    except Exception as _e:
        quiet('種の値の改訂・品質メモの欄を当てられない（次に開いたときに当てる）', _e)
    # **後から足した組み込みの欄も入れる**（§9.232）。1度だけ・まだ無い鍵だけ。
    try:
        seed_mother_builtins(c)
    except Exception as _e:
        quiet('母材の組み込み欄を入れられない（次に開いたときに入る）',_e)
    return False


# 種の値を後から改めたもの（§9.606）。(印の名前, 項目名, 列, 前の種の値, 新しい値)
# **前の種の値のままの行だけ**を直し、パス設定マスタへ印を立てる（`seed_mother_builtins()`と同じ「1度だけ」の
# 持ち方）——印があれば2回目は当たらず、利用者がこの後に選び直した値（1桁へ戻す等）を上書きしない。
SEED_REVISIONS = (
    ('slit_clearance_dec2', 'スリット クリアランス', '小数桁', 1, 2),
)


def revise_seeds(c):
    """`SEED_REVISIONS`を当てる（印の無いものだけ）。直した行の数を返す。"""
    done = path_config_rows(c)
    cur, n = c.cursor(), 0
    for mark, name, col, old, new in SEED_REVISIONS:
        key = f'__op_seed_rev_{mark}__'
        if done.get(key):
            continue
        cur.execute(f'UPDATE [{ITEM_TABLE}] SET [{col}]=?, [更新者ID]=?, [更新日時]=Now() '
                    f'WHERE [項目名]=? AND [{col}]=?', [new, 'migrate:seed', name, old])
        n += cur.rowcount or 0
        c.commit()
        set_path_config(c, key, 'done', 'migrate:seed')
    return n


def _seed_items(c):
    cur = c.cursor()
    for i, (group, name, kind, dec, lo, hi, choice, unit) in enumerate(ITEM_SEEDS):
        cur.execute('INSERT INTO [操業データ項目マスタ] '
                    '([設備名],[群],[項目名],[表示順],[型],[小数桁],[最小値],[最大値],'
                    '[選択肢名],[単位],[必須],[備考],[有効],'
                    '[登録者ID],[更新者ID],[登録日時],[更新日時]) '
                    'VALUES (?,?,?,?,?,?,?,?,?,?,0,?,-1,?,?,Now(),Now())',
                    ['*', group, name, (i + 1) * 10, kind, dec, lo, hi, choice, unit, '',
                     'migrate:seed', 'migrate:seed'])
    c.commit()


