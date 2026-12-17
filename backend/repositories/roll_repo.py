# -*- coding: utf-8 -*-
"""ロールマスタ(§9.239 ⑥): 設備ごとに持つロールの諸元。

**この表を書くのは Rust の`desktop/core/src/roll.rs`の1か所**（§9.747）。ここは読む側
（一覧・設備ごとの絞り込み・Excel への書き出し）だけで、**表を作らない・移行しない**
（表が無ければ空として読む）。以下の説明は約束の出どころとして残してあり、
書く側の関数（`roll_upsert`・`import_rows`など）の名前が出てくるのは Rust の同名の関数のこと。

利用者の指示:

  「モーダルにタブを追加し、欠陥を発見した際にピッチがある場合、ピッチを
   入力し、当設備の対象ロールを判定する機能を実装したいです。ロールマスタが
   必要になるので、ロールマスタは『設備／入出位置／接触面／ロール径MAX／
   ロール径MIN／ロール面長／材質／硬度／本数／ロール名／ロール使用条件／
   駆動方式／基準番号／備考』という種類だけカラムを持つものとする。
   設備のカラムはマスタに親子関係を持たせ、設備単位でロールマスタを持つ
   形とする。使うデータはこのカラムのうちロール径MAXを主とし、
   ロール径MINもデータがあるものはそれも計算に用いる。」

■ 「設備の親子関係」の持ち方 ＝ **1ロール1設備**
利用者の指示（訂正）:

  「同一ロール名でも全く違う設備の全く違うものとして管理しなければいけない
   ものも多いため厳密に設備を割ってから、個別にロール管理したいです。
   したがって設備の下に子としてロールマスタが複数ある形、1ロール1設備が
   正しいです。」

`[設備名]` は**ちょうど1つの登録済み設備名**。カンマ区切り（`'A,B'`）も
`'*'`（すべての設備）も**受け付けない**——1行が複数の設備を指せると、
「どの設備のロールか」が決まらず、同名で中身の違うロールを別物として
管理できなくなる（それがこの訂正の理由そのもの）。

**設備停止マスタの書式を借りないこと。** あちらは1行で複数の設備に効くのが
仕様で、こちらは正反対。`stop_equipment_matches()` を使い回すと `'*'` の行が
全設備に出てしまう。照合は正規化した**完全一致**（`_same_eq()`）。

自然キーは **(設備名, ロール名, 接触面, ロール径MAX, ロール径MIN, 備考)**
（`KEY_LABELS`／`roll_key()`）。設備が違えば同じ名前でも別の行で、互いに
何の関係も無い。画面（`master-maint.js` の `groupBy:'equipment'`）は
設備を親、ロールを子として束ねて出す。

鍵は2度広げてある——どちらも「現場に実在する行が登録できない／取り込むと
消える」という同じ形の報告からで、**先回りでは広げない**（§9.257 ③）:
  §9.246 ⑤ … 接触面（上／下／**上下**）
  §9.257 ③ … ロール径MAX・ロール径MIN・備考
    > 「ロールマスタについて、設備＆ロール名＆接触面だけでなく、ロール径と
    >  備考の内容も区別する情報に加えてください。」

**鍵に入れた列はExcelの往復で「直す」のではなく「増える」。** 径や備考を
書き直した行は、突き合わせで別の行になるので追加になる（古い行は残る）。
下見が「追加／上書き」で押す前に言い、`replace='file'`なら古い行は消える
——画面（`master-maint.js` のロールの`hint`と取り込みの説明）にもそう書く。
だから**言われていない列は入れない**（入出位置がその例）。

綴りは**設備マスタの表記へ寄せる**（`_canonical_eq()`）——全角/半角の
ゆれで「設備Ａ」と「設備A」が別の親になると、同じ設備の下にロールが2つの
束で並ぶ（画面の束ね方が黙って壊れる）。

■ 判定に使うのは径
欠陥が長手方向に一定のピッチで出るとき、そのピッチは**そのロールの周長**
（＝π×径）に一致する。径は摩耗で減るので、MAXとMINがあれば周長は
**範囲**になる。MINが空なら「MAXの1点」——**0で埋めないこと**
（§9.114／§9.231「引けなかったら None。0にすると何を打っても弾かれる欄に
なる」）。計算そのものは画面（`defect-locator.js`）が持つ——ここは
「何を保存するか」だけを決める。

■ 語彙はここだけが持つ
入出位置・接触面・駆動方式の選択肢は `ENTRY_POSITIONS` / `CONTACT_FACES` /
`DRIVE_KINDS` にあり、GETの戻りで画面へ渡す（§9.163。画面へ書き写すと
増やしたときに2箇所直すことになる）。**知らない値も保存できる**
（現場の呼び名は選択肢で塞げない）。
"""
from .table_def import TableDef

TABLE = 'ロールマスタ'
# 入出位置・接触面・駆動方式の呼び名。**選択肢で塞がない**（現場の呼び名は
# 事前に数え切れないので、ここに無い値も保存できる）。画面はこの一覧を
# サジェストとして出すだけ。
ENTRY_POSITIONS = ('入側', '出側', '中間', 'ルーパー', '巻取', '巻出')
# 接触面は **上 / 下 / 上下** が現場の呼び名（§9.246 ⑤、利用者の指示
# 「接触面は『上』『下』だけではなく、『上下』というものも存在する」）。
# ここは**サジェスト**なので、これに無い値（旧`上面`など）も今までどおり
# 保存でき、既に入っている行はそのまま残る。
CONTACT_FACES = ('上', '下', '上下', '端面', '非接触')
DRIVE_KINDS = ('駆動', '従動', 'フリー', 'ブレーキ')

# 列の並び（§9.324 R1）。**ここが唯一の定義**——CREATE・「無ければ足す」・
# SELECT・辞書化・UPDATE・INSERTの全部が`DEF`から作られる。**新しい列は末尾へ**。
COLUMNS = (
    ('設備名', 'TEXT'), ('入出位置', 'TEXT'), ('接触面', 'TEXT'),
    ('ロール径MAX', 'REAL'), ('ロール径MIN', 'REAL'), ('ロール面長', 'REAL'),
    ('材質', 'TEXT'), ('硬度', 'TEXT'), ('本数', 'INTEGER'), ('ロール名', 'TEXT'),
    ('ロール使用条件', 'TEXT'), ('駆動方式', 'TEXT'), ('基準番号', 'TEXT'),
    ('備考', 'TEXT'), ('表示順', 'INTEGER'), ('有効', 'INTEGER'),
)
DEF = TableDef(TABLE, 'ロールID', COLUMNS, order_by='[設備名],[表示順],[ロールID]')


def _num(v):
    """空欄は None のまま（**0にしない**）。数として読めない値も None。"""
    if v in (None, ''):
        return None
    try:
        n = float(v)
    except (TypeError, ValueError):
        return None
    return n if n == n else None            # NaN を弾く


def _int(v):
    n = _num(v)
    return None if n is None else int(n)


# ---------------------------------------------------------------------------
# 設備の解決（§9.239 ⑥ 訂正: 1ロール1設備）
# ---------------------------------------------------------------------------
# **語彙はここだけが持つ**（§9.163）。画面もルートも「1つだけ」「登録済み」の
# 判定を書き写さない——2箇所に置くと、画面が通す値をサーバーが弾く（または
# その逆）という食い違いが必ず生まれる。

def _norm_eq(v):
    """設備名の表記ゆれを潰す。**判定にだけ使い、保存には使わない**
    （保存するのは設備マスタの綴りそのもの。`_canonical_eq()`）。"""
    from .master_repo import normalize_equipment_name
    return normalize_equipment_name(v)


def _same_eq(a, b):
    na = _norm_eq(a)
    return bool(na) and na == _norm_eq(b)


# 自然キーの中身。**呼び名はここだけが持つ**（§9.163）——断り文句も
# 取り込みの説明も画面も、この一覧を見て文章を組み立てる。
KEY_LABELS = ('設備名', 'ロール名', '接触面', 'ロール径MAX', 'ロール径MIN', '備考')


def _row(d):
    """`DEF.fetch()`の1行（列名→値）を画面の形へ。**位置では読まない**（§9.324 R1）。"""
    return {'id': d['ロールID'],
            'equipment': str(d['設備名'] or '').strip(),
            'entryPos': str(d['入出位置'] or '').strip(),
            'contactFace': str(d['接触面'] or '').strip(),
            'diaMax': _num(d['ロール径MAX']), 'diaMin': _num(d['ロール径MIN']),
            'faceLen': _num(d['ロール面長']),
            'material': str(d['材質'] or '').strip(),
            'hardness': str(d['硬度'] or '').strip(),
            'count': _int(d['本数']),
            'name': str(d['ロール名'] or '').strip(),
            'useCond': str(d['ロール使用条件'] or '').strip(),
            'driveKind': str(d['駆動方式'] or '').strip(),
            'refNo': str(d['基準番号'] or '').strip(),
            'note': str(d['備考'] or ''),
            'order': d['表示順'],
            # [有効] が NULL の行は**有効**として扱う（列を足したときに
            # 既存の行が勝手に消えないように。他マスタと同じ約束）。
            'enabled': True if d['有効'] is None else bool(d['有効'])}


def roll_rows(c, include_disabled=False):
    out = []
    for d in DEF.fetch(c):
        x = _row(d)
        if not x['enabled'] and not include_disabled:
            continue
        out.append(x)
    return out


def rolls_for_equipment(c, equipment, include_disabled=False):
    """**その設備のロールだけ**（1ロール1設備。§9.239 ⑥ 訂正）。

    照合は正規化した完全一致で、**設備停止マスタの `stop_equipment_matches()`
    を借りないこと**——あちらは `'*'` を「すべての設備」として通すので、
    1本のロールが全設備の判定に混ざる。ロールは設備ごとに実物が違うので、
    混ざった瞬間に「当設備の対象ロールを判定する」という機能の意味が消える。

    **設備が空なら1本も返さない**（全部返す方が親切に見えるが、他の設備の
    ロールを候補に出すのはこの機能では嘘になる）。"""
    eq = str(equipment or '').strip()
    if not eq:
        return []
    return [x for x in roll_rows(c, include_disabled) if _same_eq(x['equipment'], eq)]


def equipments(c):
    """ロールが登録されている設備名。画面の束ね方（親）の材料。

    **`'*'` は出てこない**（1ロール1設備なので存在しない）。設備が空の行は
    移行し損ねた古い行なので、**黙って隠さず** `''` のまま返して画面に
    「設備なし」として見せる——隠すと直す手立てごと消える（§CLAUDE 4）。"""
    seen = []
    for x in roll_rows(c, True):
        eq = x['equipment']
        if eq not in seen:
            seen.append(eq)
    return seen


# ---------------------------------------------------------------------------
# Excel の持ち出し・取り込み（§9.240、利用者の指示）
# ---------------------------------------------------------------------------
# 「ロールマスタについて EXCELでのインポート＆エクスポート機能を実装して
#  ください。」
#
# **列の並びと見出しはここ1つが持つ**（§9.163）。画面にもテストにも
# 書き写さない——書き写すと、列を1本足したときに書き出しと取り込みで
# 食い違う（見出しで突き合わせているので、片方だけ直すと黙って空になる）。
#
# **突き合わせは自然キー (設備名, ロール名)**（§9.239 ⑥ 訂正）。同じ設備に
# 同じ名前があれば上書き、無ければ追加。**IDの列は持ち出さない**——IDは
# 端末ごとの連番なので、別のPCで取り込むと無関係な行を書き換える（§9.171
# 「印はIDでなく名前で運ぶ」と同じ理由）。
IO_COLUMNS = (
    # (見出し, 鍵, 型, 列幅の目安)
    ('設備名',         'equipment',   'text', 18),
    ('ロール名',       'name',        'text', 22),
    ('入出位置',       'entryPos',    'text', 12),
    ('接触面',         'contactFace', 'text', 10),
    ('ロール径MAX',    'diaMax',      'num',  12),
    ('ロール径MIN',    'diaMin',      'num',  12),
    ('ロール面長',     'faceLen',     'num',  12),
    ('材質',           'material',    'text', 12),
    ('硬度',           'hardness',    'text', 10),
    ('本数',           'count',       'int',  8),
    ('ロール使用条件', 'useCond',     'text', 20),
    ('駆動方式',       'driveKind',   'text', 10),
    ('基準番号',       'refNo',       'text', 14),
    ('備考',           'note',        'text', 30),
    ('表示順',         'order',       'int',  8),
    ('有効',           'enabledText', 'text', 8),
)
IO_HEADER = tuple(x[0] for x in IO_COLUMNS)

def export_bytes(c, equipment=''):
    """いまのロールを .xlsx の bytes で返す（§9.240）。

    **無効な行も出す**（`[有効]` 列で分かる）——出さないと、書き出して
    直して取り込む往復で**無効にした行が消える**。
    `equipment` を渡すとその設備だけ。"""
    from ..xlsx_io import write_sheet
    eq = str(equipment or '').strip()
    rows = rolls_for_equipment(c, eq, True) if eq else roll_rows(c, True)
    out = []
    for x in rows:
        line = []
        for _label, key, kind, _w in IO_COLUMNS:
            if key == 'enabledText':
                line.append('有効' if x.get('enabled', True) else '無効')
                continue
            v = x.get(key)
            if v is None or v == '':
                line.append('')
            elif kind in ('num', 'int'):
                line.append(v)              # 数はセルも数（Excelで計算できる）
            else:
                line.append(str(v))
        out.append(line)
    name = ('ロール_' + eq) if eq else 'ロール'
    return write_sheet(IO_HEADER, out,
                       widths=[x[3] for x in IO_COLUMNS], sheet_name=name)
