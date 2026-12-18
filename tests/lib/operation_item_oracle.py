"""operation_item_oracle.py: 操業データ項目マスタの「項目の登録・更新・削除」の**Python 版の写し**（§9.761・凍結した答えの係）。

書き手は Rust の`desktop/core/src/operation_item.rs`の1か所へ移した（本番の Python からは消してある）。
この写しは**Python 版が何と答えていたか**を残し、`test_opitemwrite.py`（Rust の書き手との突き合わせ）と
`test_tabledef.py`等の純粋な網が使う。Python 側を消す段（P7）で、この写しも試験表へ畳んで消す。
帳票ブロックの参照の付け替えは別の書き手（Rust）なので、ここでは`item_rename_references`を持たず 0 を返す。
"""
from backend.repositories.operation_repo import (
    ITEM_DEF, ensure_item_table, normalize_item_type, normalize_place, normalize_span, normalize_widget,
    normalize_step, normalize_unit_place, normalize_align, normalize_value_format, normalize_digits,
    stored_role, look_text, normalize_layout, normalize_group_span, normalize_limit_source,
    normalize_source_note, normalize_auto_value, normalize_choice_order, normalize_blank_tint,
    normalize_round_mode,
)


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
