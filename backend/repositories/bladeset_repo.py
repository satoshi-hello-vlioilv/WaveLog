"""bladeset_repo.py: 刃組（ナイフセット）の部材マスタと基準値（§9.377）。

利用者の指示（要約）:
  「設備停止マスタに連携機能の欄を1つ増やし、そこに刃組ガイダンスを
    結び付けたい。刃組に必要なデータは元コイル幅・ロット毎の切断幅・板厚で、
    追加すべきマスタは刃マスタ・スペーサーマスタ・ゴムリングマスタ・
    フィンガーマスタなど。計算ロジックも含めて移植してほしい」

------------------------------------------------------------------
何を持つか（5枚 ＋ 1枚）
------------------------------------------------------------------
  `刃マスタ`          … 刃（ナイフ）1種類＝径・刃厚・枚数・研磨の記録
  `スペーサーマスタ`  … スペーサー（現場の別名はライナー）1寸法＝枚数
  `ゴムリングマスタ`  … ゴムリング1種類＝色（＝外径）×幅の枚数
  `フィンガーマスタ`  … 板押さえ1種類＝幅・本数・適用板厚の上限
  `刃組基準値マスタ`  … 1設備＝1行。アーバー有効長・判定帯などの設備諸元
  `刃組履歴マスタ`    … 刃組を終えた記録（台車ごとの差分を出すための控え）

**どれも設備ごと**（1行1設備・ロールマスタと同じ照合。`_same_eq()`）。
設備停止マスタの `'*'`（すべての設備）は**受け付けない**——部材は設備ごとに
実物が違うので、1本が全設備の所要に混ざった瞬間に数が嘘になる
（`roll_repo` が同じ理由で断っているのと同じ）。

------------------------------------------------------------------
ゴムリングの「同じ色は同じ外径」をどこで守るか
------------------------------------------------------------------
ゴムリングは**外周研磨で径が変わり、研磨は色の単位で行う**。つまり
「色」と「外径」は1対1で、**1本は（色, 幅）の2つで決まる**（在庫も色×幅）。

表は1行＝（色, 幅）の平らな形にしてある——マスタ管理の汎用の一覧に
そのまま載るのはこの形だけだからだ。そのぶん**外径が行ごとにばらけうる**
ので、**揃えるのは `ring_upsert()`（Rust の`bladeset_parts.rs`・§9.756）の1箇所**にする（同じ設備の同じ色名の行は、
保存のたびに外径・内径・色コードを書いたものへ揃える）。判定を2箇所に
置かないための約束で、画面はこの不変条件を知らなくてよい。

------------------------------------------------------------------
基準値は「既定はコード・上書きだけがDB」
------------------------------------------------------------------
`刃組基準値マスタ` に行が無い設備でも画面は開けること。`standard_for()` は
`STANDARD_DEFAULTS` に保存行を重ねて返すので、**何も登録していない設備でも
計算は成り立つ**（登録していない設備で画面ごと止めると、直す手立ても
一緒に消える・§CLAUDE 4）。**既定値を黙ってDBへ書かない**——共有の
マスタへ勝手に行を作ると、他の端末からは「誰かが登録した」と読める。

部材（刃・スペーサー・ゴムリング・フィンガー）は現物の在庫なので既定を
持たない。代わりに `seed_standard_parts()`（Rust・§9.756）が「図面の製作数どおりの1式」を
**明示的に押したときだけ**登録する（マスタ管理の「初期セットを登録」）。
"""
import colorsys
import json
import re
import unicodedata

from ..db_access import tables
from .. import rule_cells
from ..flags import flag_of, OFF_WORDS
from .master_repo import normalize_equipment_name, core_door
from .table_def import TableDef

# ---------------------------------------------------------------------------
# 設備の照合（1行1設備。`roll_repo` と同じ約束）
# ---------------------------------------------------------------------------
# 設備停止マスタが「すべての設備」に使う印。**刃組では受け付けない**が、
# 断るときに名指しするので綴りをここに置く（§9.163）。
ALL_EQUIPMENTS = '*'


def _norm_eq(v):
    """設備名の表記ゆれを潰す。**判定にだけ使い、保存には使わない**。"""
    return normalize_equipment_name(v)


def _same_eq(a, b):
    na = _norm_eq(a)
    return bool(na) and na == _norm_eq(b)


def _num(v):
    """空欄は None のまま（**0にしない**・§9.231）。数として読めない値も None。"""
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


def _txt(v):
    return str(v or '').strip()


def _alive(v):
    """[有効] が NULL の行は**有効**（列を足したときに既存行が消えないように）。"""
    return True if v is None else bool(v)


def _enabled_pair(v):
    """真偽と**呼び名**の両方。マスタ管理の汎用フォームは選択欄しか持たないので、
    `enabledText` を返さないと編集窓が必ず「有効」を選んだ姿で開く
    （`report_block_repo` と同じ作法）。"""
    on = _alive(v)
    return on, ('有効' if on else '無効')


# ---------------------------------------------------------------------------
# 1 刃マスタ
# ---------------------------------------------------------------------------
# 刃は「径」と「刃厚」の2つで別物（同じ径でも刃厚が違えば所要は別に数える）。
# 研磨は刃ごとに進むので、研磨日・回数は**刃が持つ**（セットではない）。
BLADE_TABLE = '刃マスタ'
# `下限枚数`／`下限本数`（刃・スペーサー・ゴムリング・フィンガー）は**読まない・書かない**列（§9.539
# 利用者の指示「そもそも下限という管理項目が不要」）。古い版が開いても壊れないよう、列そのものは残す。
BLADE_COLUMNS = (
    ('設備名', 'TEXT'), ('名称', 'TEXT'), ('組', 'TEXT'), ('刃厚', 'REAL'),
    ('現状径', 'REAL'), ('保有枚数', 'INTEGER'), ('下限枚数', 'INTEGER'),
    ('研磨日', 'TEXT'), ('研磨回数', 'INTEGER'), ('状態', 'TEXT'),
    ('備考', 'TEXT'), ('表示順', 'INTEGER'), ('有効', 'INTEGER'),
)
BLADE_DEF = TableDef(BLADE_TABLE, '刃ID', BLADE_COLUMNS,
                     order_by='[設備名],[表示順],[刃ID]')
# 刃の状態。**語彙はここだけが持つ**（§9.163。画面へ写さない）。
#
# 3つしか無いのは、**状態が答えるのは「選ばれるか」の1点だけ**だから
# （§9.379、利用者の指示2）。以前は 使用中／研磨中／待機／使用不可 の4つで、
# 「いま軸に載っているか」と「選んでよいか」が混ざっていた——載っているかは
# 刃組履歴（台車）が答えるので、状態が二重に持つ必要はない。
#
#   一般        … ふつうはこれが選ばれる（既定）
#   メンテナンス中 … 研磨・修理などで**選ばれない**
#   専用        … `刃選択マスタ` の条件に当たったときだけ選ばれる
BLADE_GENERAL = '一般'
BLADE_MAINT = 'メンテナンス中'
BLADE_SPECIAL = '専用'
BLADE_STATUS = (BLADE_GENERAL, BLADE_MAINT, BLADE_SPECIAL)

# 【§9.526で分けた】刃の「状態」は**刃セット（設備＋組）の2つの軸**になった（利用者の指示
# 「刃のセットの使用状態を切り替えられるように。使用中、研磨中」「カテゴリを追加して通常刃、
# 専用刃の選択も」・選択「セット（組）ごと」）。`状態`は1つの欄に「選べるか」と「どんな時に
# 選ばれるか」を混ぜていた（一般＝使用中の通常刃／メンテナンス中＝研磨中／専用＝使用中の専用刃）。
#   カテゴリ … 通常刃＝ふつうはこれ／専用刃＝`刃選択マスタ`の条件に当たったときだけ
#   使用状態 … 使用中＝選べる／研磨中＝選ばれない
# 刃の行の`状態`は**読むだけ**（セットの行がまだ無い組の初期値を起こすのに使う・書かない）。
BLADE_CAT_NORMAL = '通常刃'
BLADE_CAT_SPECIAL = '専用刃'
BLADE_CATEGORIES = (BLADE_CAT_NORMAL, BLADE_CAT_SPECIAL)
BLADE_USE_ON = '使用中'
BLADE_USE_GRIND = '研磨中'
BLADE_USES = (BLADE_USE_ON, BLADE_USE_GRIND)
BLADESET_TABLE = '刃セットマスタ'
BLADESET_COLUMNS = (
    ('設備名', 'TEXT'), ('組', 'TEXT'), ('カテゴリ', 'TEXT'), ('使用状態', 'TEXT'),
    ('備考', 'TEXT'), ('表示順', 'INTEGER'), ('有効', 'INTEGER'),
)
BLADESET_DEF = TableDef(BLADESET_TABLE, '刃セットID', BLADESET_COLUMNS,
                        order_by='[設備名],[組],[刃セットID]')
# 【§9.529】刃1枚の種類を見分けるのは**設備＋セット＋刃厚**の3つ（利用者の指示「名称をキーには
# 使わない」「設備、刃の厚さ、セット名(アルファベットから選択)というキーは3つで管理」）。
# セット名は英大文字1字。`名称`の列は**読むだけ**（呼び名はセット＋刃厚から作る・`blade_label()`）。
BLADE_SET_NAMES = tuple(chr(ord('A') + i) for i in range(26))


def blade_set_name(v):
    """画面・APIから来たセット名を A〜Z の1字へ（全角・小文字も読む）。読めなければ断る。"""
    t = unicodedata.normalize('NFKC', _txt(v)).upper()
    if t not in BLADE_SET_NAMES:
        raise ValueError('セット名は A〜Z から1字選んでください。')
    return t


def blade_label(group, thickness):
    """刃の呼び名（例: A 10mm）。名称の欄は持たない——鍵の3つ（設備・セット・刃厚）から作る。"""
    t = _num(thickness)
    th = '' if t is None else f'{t:g}mm'
    return (f'{_txt(group) or "（セットなし）"} {th}').strip()


# ---------------------------------------------------------------------------
# 2 スペーサーマスタ（現場の別名はライナー）
# ---------------------------------------------------------------------------
# 軸方向の寸法を作るのはこちら。ゴムリングはその上に被る別の層で、
# 軸方向の寸法には効かない（リング内径 241 ＞ スペーサー外径 240）。
# **ここに登録した寸法の組み合わせだけで区間を埋める**ので、刃組表・刃組図・
# 所要のすべてがこの寸法に直結する。
SPACER_TABLE = 'スペーサーマスタ'
SPACER_COLUMNS = (
    ('設備名', 'TEXT'), ('寸法', 'REAL'), ('保有枚数', 'INTEGER'),
    ('下限枚数', 'INTEGER'), ('用途', 'TEXT'), ('備考', 'TEXT'),
    ('表示順', 'INTEGER'), ('有効', 'INTEGER'),
)
SPACER_DEF = TableDef(SPACER_TABLE, 'スペーサーID', SPACER_COLUMNS,
                      order_by='[設備名],[寸法] DESC,[スペーサーID]')
# 用途は現場の呼び方をそのまま持つ。**サジェスト**なので、ここに無い値も保存できる。
SPACER_USES = ('基準用', '基準微調整用', '巾設定用', '軽量形')


# ---------------------------------------------------------------------------
# 3 ゴムリングマスタ
# ---------------------------------------------------------------------------
# 1行＝1本の種類＝（色, 幅）。同じ色名の行は外径・内径・色コードを
# `ring_upsert()`（Rust・§9.756）が揃える（冒頭の説明）。
RING_TABLE = 'ゴムリングマスタ'
RING_COLUMNS = (
    ('設備名', 'TEXT'), ('色名', 'TEXT'), ('色コード', 'TEXT'),
    ('外径', 'REAL'), ('内径', 'REAL'), ('幅', 'REAL'),
    ('保有本数', 'INTEGER'), ('下限本数', 'INTEGER'),
    # 潤滑リング（§9.455、利用者の指示「ゴムリングマスタに潤滑リングフラグを立てて、
    # ゴムリングのサイズや在庫数を決めるのと同じように潤滑リングの設定もできるように」）。
    # 形も材質もゴムリングで、寸法と役目だけが違う——**同じ表の1行**として持ち、
    # 幅・外径・内径・在庫は同じ欄で決める。真＝潤滑リング。
    ('潤滑リング', 'INTEGER'),
    # スペーサー一体型（§9.531、利用者の指示「ゴムリングの種類にスペーサー一体型というカテゴリを追加し…
    # 刃組ガイダンスで組めるように」・選択「幅が寸法を作る」）。スペーサーの身にゴムが付いた1つの部品で、
    # **幅が軸の寸法になり（スペーサーの役）、外周のゴムが板を押さえる（ゴムリングの役）**。色（外径）ごと・
    # 幅ごとの在庫はゴムリングと同じ欄で持つ。真＝スペーサー一体型。
    ('スペーサー一体型', 'INTEGER'),
    ('備考', 'TEXT'), ('表示順', 'INTEGER'), ('有効', 'INTEGER'),
)
RING_DEF = TableDef(RING_TABLE, 'ゴムリングID', RING_COLUMNS,
                    order_by='[設備名],[外径] DESC,[幅] DESC,[ゴムリングID]')

# 外径 1mm ごとの色の周期。マスタに無い外径でも、この周期で色が決まる
# （現場は色で呼ぶので、名前の無い径を画面に出さないため）。
# 肉厚＝(外径−内径)/2 で、内径 241 のとき 赤 40.5 … ピンク 36.0 になる。
RING_COLOR_CYCLE = (
    ('赤', '#d93a34'), ('青', '#1f6fc4'), ('黄', '#e8b400'),
    ('緑', '#2e9e4f'), ('茶', '#8a5a2b'), ('灰', '#9aa0a6'),
    ('橙', '#f08a1c'), ('黒', '#2b3038'), ('水', '#33bff0'),
    ('ピンク', '#f0a882'),
)
RING_COLOR_TOP_OD = 322          # 周期の先頭（新品時の外径）


def ring_color_of(od):
    """外径から色名・色コードを引く。**マスタに無い径でも必ず答える**。"""
    n = _num(od)
    if n is None:
        return {'color': '', 'hex': '#8d97a6'}
    i = int(round(RING_COLOR_TOP_OD - n)) % len(RING_COLOR_CYCLE)
    name, hexv = RING_COLOR_CYCLE[i]
    return {'color': name, 'hex': hexv}


# ---------------------------------------------------------------------------
# 4 フィンガーマスタ（板押さえ）
# ---------------------------------------------------------------------------
# 板が薄いとゴムリングでは保持できない。そのときは板押さえ（フィンガー）で
# 保持し、軸はスペーサーだけで構成する。**適用板厚上限**は図面の値として持つだけで、
# 判定には使わない（フィンガーにするかは「保持方式」の表が決める・§9.524／§9.574）。
#
# **形は図面 N2-10689-1 / DK4-0300 LS-4（布入ベークライト）**（§9.379、利用者の
# 添付）。1本ぶんの寸法は4つで決まる:
#   幅     … W寸法。**軸方向の寸法**なので、模式図の横幅はこれで決まる
#   全長   … 560。軸から板へ差し出す向きの長さ（真横から見た図には出ない）
#   厚み   … 20±0.3。**板を押さえる向きの厚み**なので、模式図の縦はこれ
#   研削長・研削量 … 両端を上下両面から削る量（20×6＝片側16.7°／挟角33.4°）。
#                    先端ランド＝厚み−研削量×2、平行部＝全長−研削長×2
# 幅ちがいで本数が変わるので、**在庫は幅ごとに1行**（スペーサーと同じ持ち方）。
FINGER_TABLE = 'フィンガーマスタ'
FINGER_COLUMNS = (
    ('設備名', 'TEXT'), ('名称', 'TEXT'), ('幅', 'REAL'),
    ('保有本数', 'INTEGER'), ('下限本数', 'INTEGER'), ('適用板厚上限', 'REAL'),
    ('全長', 'REAL'), ('厚み', 'REAL'), ('研削長', 'REAL'), ('研削量', 'REAL'),
    ('備考', 'TEXT'), ('表示順', 'INTEGER'), ('有効', 'INTEGER'),
    ('フィンガー材質', 'TEXT'),
)
# フィンガー材質（§9.526、利用者の指示「名称入力欄は不要、その代わりにフィンガー材質という
# カテゴリを追加し、ベークライトとアルミニウムを登録して、既定はベークライトに」）。
# **1本を見分けるのは設備＋幅＋材質**（名称は持たない。`[名称]`の列は読むだけ）。
FINGER_MATERIALS = ('ベークライト', 'アルミニウム')
FINGER_MATERIAL_DEFAULT = FINGER_MATERIALS[0]
# 図面の既定値（改造後＝赤字）。**登録が無い行はこれで描く**——寸法が空だと
# 図が描けず、現場には「フィンガーだけ出ない」としか見えない（§9.231）。
FINGER_SHAPE = {'length': 560.0, 'thickness': 20.0, 'grindRun': 20.0,
                'grindDrop': 6.0}
FINGER_DEF = TableDef(FINGER_TABLE, 'フィンガーID', FINGER_COLUMNS,
                      order_by='[設備名],[表示順],[幅] DESC,[フィンガーID]')


# ---------------------------------------------------------------------------
# 5 刃組基準値マスタ
# ---------------------------------------------------------------------------
# 1行＝1設備。**既定はコード・上書きだけがDB**（冒頭の説明）。
STANDARD_TABLE = '刃組基準値マスタ'
STANDARD_COLUMNS = (
    ('設備名', 'TEXT'),
    # 「基準面」の列は §9.470 で外した（基準面は駆動側の DS に固定）。すでに在る DB の列は
    # 残るが読み書きしない（消すと古い版へ戻したときに列が無くなる）。
    ('アーバー有効長', 'REAL'), ('板の中心', 'REAL'),
    ('フローティングシート押さえ代', 'REAL'),
    ('軸外径', 'REAL'),
    ('スペーサー外径', 'REAL'), ('リング内径', 'REAL'),
    ('刃使用限界径', 'REAL'), ('研磨周期日', 'INTEGER'),
    # 刃の新品径（§9.536）: 径ゲージの満タン。空なら設備でいちばん大きい現状径（`blade_wear_scale()`）。
    ('刃新品径', 'REAL'),
    ('フィンガー切替板厚', 'REAL'), ('刃間隙間上限', 'REAL'),
    ('押上目標', 'REAL'), ('押上下限', 'REAL'), ('押上上限', 'REAL'),
    ('押上不適下限', 'REAL'), ('押上不適上限', 'REAL'),
    ('ニップ下限', 'REAL'), ('ニップ上限', 'REAL'),
    ('ニップ不適下限', 'REAL'), ('ニップ不適上限', 'REAL'),
    ('上下左右差許容', 'REAL'), ('上下左右差不適', 'REAL'),
    ('クリアランス既定', 'REAL'), ('クリアランス率', 'REAL'),
    ('ラップ既定', 'REAL'), ('刃厚既定', 'REAL'),
    ('中抜き可', 'INTEGER'), ('屑条幅既定', 'REAL'), ('寸法刻み', 'REAL'),
    ('ゴムリング空き下限', 'REAL'), ('ゴムリング空き上限', 'REAL'),
    ('フィンガー空き下限', 'REAL'), ('フィンガー空き上限', 'REAL'),
    # スペーサー一体型（§9.532）: 空きの目標・上限と、区間に潤滑リングを載せるか。
    ('一体型空き目標', 'REAL'), ('一体型空き上限', 'REAL'), ('一体型潤滑', 'INTEGER'),
    ('図の基準原点の位置', 'TEXT'), ('OSの呼び方', 'TEXT'), ('DSの呼び方', 'TEXT'),
    ('備考', 'TEXT'), ('表示順', 'INTEGER'), ('有効', 'INTEGER'),
)
STANDARD_DEF = TableDef(STANDARD_TABLE, '刃組基準ID', STANDARD_COLUMNS,
                        order_by='[設備名],[刃組基準ID]')

# 既定値。出どころは添付の刃組ガイダンス（設備図面 SL-1458-01S のライン）。
# **画面へ書き写さないこと**——`/api/bladeset/context` がそのまま届ける（§9.163）。
STANDARD_DEFAULTS = {
    'arborLen': 1599.6,
    # 基準面は**駆動側（DS）に固定**（§9.470、利用者の指示「基準面をOSに切り替えるという
    # 機能は不要」）。§9.461 で入れた切り替え（`datumSide`）は外した。答えは画面の
    # `datumOf()`の1箇所。
    # 板の中心（**基準面からの距離**・§9.456／§9.461、利用者の指示「基準原点を変更したら、
    # 中心位置の測り方も連動して変更」）。
    # **空（None）なら有効長の中央**——数を書き写すと、有効長を直したときに置き去りになる。
    'centerFromDatum': None,
    # フローティングシートの押さえ代（§9.457、利用者の回答と図面）。DS端はスペーサーを
    # 粗く積み、残りをこの量までフローティングシートが吸う。既定は図面の
    # 「F.P.ストローク 0.95mm×18本（1個所使用時）」——加圧ピストンのストローク 21mm は
    # ねじ側の量で、板を押さえる側（輪の横から出るピストン）が出るのは 0.95mm。
    'floatSeatStroke': 0.95,
    'shaftDia': 200.0,
    'spacerOD': 240.0, 'ringBore': 241.0,
    'minDia': 305.0, 'grindCycleDays': 60,
    # 刃の新品径（§9.536、利用者の選択 B-9／B-10「刃の径ゲージ」）。径ゲージの満タン。
    # **空（None）なら、その設備でいちばん大きい現状径を満タンにする**——新品の径は聞いていないので
    # 勝手な数で埋めない（§9.231）。どちらで描いたかは画面が字で言う。
    'newDia': None,
    'gapMax': 5.0,
    'pushTarget': 0.5, 'pushMin': 0.4, 'pushMax': 0.9,
    'pushHardMin': 0.3, 'pushHardMax': 1.0,
    'nipMin': 0.5, 'nipMax': 1.0, 'nipHardMin': 0.3, 'nipHardMax': 1.3,
    'offsetTol': 0.05, 'offsetHardTol': 0.10,
    # クリアランスは**板厚に対する率**で持つ（§9.378、利用者の指示「実際の
    # クリアランスは、作業ロットの板厚と材質に合わせて変更になる可能性が若干
    # あります。目安として板厚の10％としておいてもらい、将来的には材質の条件も
    # 増える可能性がありますがマスタ化するなどでクリアランスマスタから
    # クリアランスが常に取れるようにするつもりです」）。
    # **いまは率の1本だけ**。材質ごとの値が要るようになったら、ここを
    # `クリアランスマスタ`（板厚×材質）へ差し替える——画面は率を直に読まず
    # `context` が届けた値を使うので、差し替えの影響はこの1箇所に留まる。
    'clearance': 0.15, 'clearanceRate': 0.1, 'overlap': 0.2, 'bladeThickness': 10.0,
    'canNakanuki': True, 'scrapWidth': 30.0, 'sizeStep': 0.05,
    # ゴムリングの組み方（§9.454、利用者の指示「ゴムリングは刃のあいだに
    # 収めますが、刃の間の寸法よりも0.2～0.5㎜小さくなるようにセットします。
    # この値は設備ごとに設定を持てるように」）。
    # **既定は2〜5mm**（§9.463、利用者の指示「ゴムリングの空きの適正範囲は
    # 2㎜～5㎜を規定値に変更してください（今設定している10倍）」）。
    'ringGapMin': 2.0, 'ringGapMax': 5.0,
    # フィンガーの空き（§9.462、利用者の指示「板押さえの適正な空きスペースの
    # 管理範囲を設定できるように」）。**現場の値はまだ聞いていないので0＝判定しない**
    # （勝手な数で埋めない・§9.231）。0のあいだは今までどおり区間いっぱいを狙う。
    'fingerGapMin': 0.0, 'fingerGapMax': 0.0,
    # スペーサー一体型（§9.532、利用者の指示「空きは作る作らないを空きの目標値を0で設定するか数値を
    # 入れるかの違いで判断」「潤滑リングはどっちも切り替えて対応できるように」・選択「一体型専用の値」）。
    # **既定は0＝空きを作らない・潤滑リングは載せない**（§9.531 の組み方のまま）。
    'integGapMin': 0.0, 'integGapMax': 0.0, 'integLube': False,
    # 図の向き（§9.463、利用者の指示「段取り向きとか図面向きというのをやめて、
    # 基準原点を左、基準原点を右といった形で迷いの少ない呼び方に…既定は基準原点を
    # 右側に表示して、呼び方もマスタから変更できるように」）。
    # **OS・DS の呼び方**（§9.472、利用者の指示「切り替えボタンのラベルだけでなく、図の中の
    # ラベルや、右表のラベルもすべて連動させて」）。§9.463 の「向きの札の呼び方（左／右）」は
    # 札の字しか変えず、図・表・説明は OS／DS のまま残った——**名前を持つのは札ではなく端**。
    # 既存の列「向きの呼び方左／右」は読み書きしない（消すと古い版へ戻したとき列が無くなる）。
    'viewDatumPos': '右', 'sideNameOS': 'OS', 'sideNameDS': 'DS',
    # 潤滑リングの寸法と在庫は**ゴムリングマスタの行**が持つ（§9.455。§9.454 で
    # ここに置いた幅・外径・内径は移した——置き場を2つにしない）。
}
# DBの列名 ↔ 画面の鍵。**対応はここだけ**（§9.324 R1 と同じ考え方）。
_STANDARD_MAP = (
    ('アーバー有効長', 'arborLen', 'num'),
    ('板の中心', 'centerFromDatum', 'num'),
    ('フローティングシート押さえ代', 'floatSeatStroke', 'num'),
    ('軸外径', 'shaftDia', 'num'),
    ('スペーサー外径', 'spacerOD', 'num'), ('リング内径', 'ringBore', 'num'),
    ('刃使用限界径', 'minDia', 'num'), ('研磨周期日', 'grindCycleDays', 'int'),
    ('刃新品径', 'newDia', 'num'),
    # `フィンガー切替板厚`（fingerMax）は§9.574で外した（保持方式の表が空から始まり、使う所が無い）。
    # DBの列は古い版のために残し、読まない・書かない（§9.539の下限と同じ）。
    ('刃間隙間上限', 'gapMax', 'num'),
    ('押上目標', 'pushTarget', 'num'), ('押上下限', 'pushMin', 'num'),
    ('押上上限', 'pushMax', 'num'), ('押上不適下限', 'pushHardMin', 'num'),
    ('押上不適上限', 'pushHardMax', 'num'),
    ('ニップ下限', 'nipMin', 'num'), ('ニップ上限', 'nipMax', 'num'),
    ('ニップ不適下限', 'nipHardMin', 'num'), ('ニップ不適上限', 'nipHardMax', 'num'),
    ('上下左右差許容', 'offsetTol', 'num'), ('上下左右差不適', 'offsetHardTol', 'num'),
    ('クリアランス既定', 'clearance', 'num'),
    ('クリアランス率', 'clearanceRate', 'num'),
    ('ラップ既定', 'overlap', 'num'),
    ('刃厚既定', 'bladeThickness', 'num'), ('中抜き可', 'canNakanuki', 'flag'),
    ('屑条幅既定', 'scrapWidth', 'num'), ('寸法刻み', 'sizeStep', 'num'),
    ('ゴムリング空き下限', 'ringGapMin', 'num'),
    ('ゴムリング空き上限', 'ringGapMax', 'num'),
    ('フィンガー空き下限', 'fingerGapMin', 'num'),
    ('フィンガー空き上限', 'fingerGapMax', 'num'),
    ('一体型空き目標', 'integGapMin', 'num'), ('一体型空き上限', 'integGapMax', 'num'),
    ('一体型潤滑', 'integLube', 'flag'),
    ('図の基準原点の位置', 'viewDatumPos', 'pos'),
    ('OSの呼び方', 'sideNameOS', 'text'), ('DSの呼び方', 'sideNameDS', 'text'),
)
# 真偽の項目の呼び名（入, 切）。**綴りはここ1箇所**——画面の選択肢（master-defs の options）と同じ字。
# 切の側は`flags.OFF_WORDS`にも並べる（§9.377）。
STANDARD_FLAG_WORDS = {'canNakanuki': ('できる', 'できない'), 'integLube': ('載せる', '載せない')}
# 図の基準原点の位置（§9.463）。**綴りはここ1箇所**。
VIEW_POSITIONS = ('右', '左')


def view_pos(v, fallback='右'):
    """図の基準原点の位置を '右'／'左' へ。読めなければ`fallback`（保存では None）。"""
    t = _txt(v)
    t = {'RIGHT': '右', 'LEFT': '左'}.get(t.upper(), t)
    return t if t in VIEW_POSITIONS else fallback


# ---------------------------------------------------------------------------
# 6 条設計マスタ（条の設計を**測定より前に**決めておく控え）
# ---------------------------------------------------------------------------
# 利用者の指示（§9.378）:「測定時のロット情報の扱いと同じで、作業スケジュールの
# 次のタイミングで作業するロットの情報から読み取り、測定メイン画面で行う
# 『条の設計』を事前に行う。記録しておき、測定作業の際は読み込んで使える
# ようにする。この『条の設計』を行ったロットの条の並びで刃組を行う。」
#
# **1設備＋1親ロットで1行**（同じロットの設計は上書き）——2行あると、刃組と
# 測定がどちらを見ればよいか決まらない。明細（どの子ロットの条を何本、どの順で）
# は**ロットごとに形が変わるのでJSONのまま**持つ（刃組履歴マスタと同じ理由）。
# 条数・元コイル幅・板厚だけは**引いて見るもの**なので列に出す。
DESIGN_TABLE = '条設計マスタ'
DESIGN_COLUMNS = (
    ('設備名', 'TEXT'), ('親ロット番号', 'TEXT'), ('条数', 'INTEGER'),
    ('元コイル幅', 'REAL'), ('板厚', 'REAL'),
    ('明細JSON', 'TEXT'), ('摘要', 'TEXT'), ('記録日時', 'TEXT'), ('有効', 'INTEGER'),
)
DESIGN_DEF = TableDef(DESIGN_TABLE, '条設計ID', DESIGN_COLUMNS,
                      order_by='[設備名],[親ロット番号],[条設計ID] DESC')


# ---------------------------------------------------------------------------
# 7 刃選択マスタ（刃のカテゴリと刃厚を選ぶ2つの判定表・§9.529）
# ---------------------------------------------------------------------------
# 利用者の指示（§9.529）:「専用刃を使う条件だけになっていますが、刃厚を選ぶテーブルと通常刃か
# 専用刃を選ぶテーブルの2つを準備し、5㎜刃か10㎜刃かなど、登録している刃厚を選択対象にできるように。
# 条件テーブルは『保持方式』の選択マスタみたいな条件テーブルの作りが好ましい。自由に条件設定ができ、
# 他マスタで設定した項目(例えば板押さえ)も条件に加えられるように。」選択「答えでセットも選べる」。
#
# 表は**保持方式と同じ判定表**（§9.524）: 1行＝1つの決まり、上から見て**最初に当たった行**、
# 条件の無い行＝**最後の既定の行**（1つ・消せない）。決める順は **保持方式 → 刃のカテゴリ → 刃厚**
# で、後ろの表は前の表の答えを条件に使える（`PICK_FIELDS`の`step`）。
#   刃のカテゴリ … 答え＝通常刃／専用刃。専用刃は**セットも選べる**（`刃の組`。空＝使えるどれでも）
#   刃厚        … 答え＝登録している刃厚（空＝いちばん厚い刃＝今までの選び方）
# 1行の列: `[表]`（category／thickness）・`[答え]`・`[刃の組]`・`[条件JSON]`・`[備考]`。
# 【旧】§9.379〜§9.526 の「専用の刃を選ぶ決まり」（`[表]`が空・`[名称]`つき）は**刃のカテゴリの表の行**
# として読む（答え＝専用刃・セット＝`[刃の組]`・名前は備考へ）。条件の無い旧い行は1度も当たらなかった
# ので読まない（既定の行と取り違えない）。
BLADEPICK_TABLE = '刃選択マスタ'
BLADEPICK_COLUMNS = (
    ('設備名', 'TEXT'), ('名称', 'TEXT'), ('条件JSON', 'TEXT'),
    ('刃の組', 'TEXT'), ('備考', 'TEXT'), ('表示順', 'INTEGER'), ('有効', 'INTEGER'),
    ('表', 'TEXT'), ('答え', 'TEXT'),
    # 表の列の並び（§9.530・`table_cols()`）。どの行にも同じ値を書き、読むときは最初の行から取る。
    ('列JSON', 'TEXT'),
)
BLADEPICK_DEF = TableDef(BLADEPICK_TABLE, '刃選択ID', BLADEPICK_COLUMNS,
                         order_by='[設備名],[表示順],[刃選択ID]')
PICK_CATEGORY = 'category'
PICK_THICKNESS = 'thickness'
# 判定表の顔ぶれ（決める順）。`order`は「前の表の答え」を条件に使えるかを決める。
PICK_TABLES = (('hold', '保持方式', 1), (PICK_CATEGORY, '刃のカテゴリ', 2), (PICK_THICKNESS, '刃厚', 3))
PICK_THICKEST = ''          # 刃厚の答えの「いちばん厚い刃」（空の答え）

# 条件に使える項目。**語彙はここだけが持つ**（画面は聞いて出す・§9.163）。
# (鍵, 呼び名, 型, 群, step)——`step`の表の答えなので、それより後ろの表でだけ使える（0＝材料）。
# 群は列を足すときの見出し（ほかのマスタの答え／材料から計算した値／1本目のコイル）。
PICK_GROUPS = (('answer', 'ほかのマスタの答え'), ('calc', '材料から計算した値'),
               ('material', '1本目のコイル（仕掛）'), ('source', '仕掛の列'))
PICK_FIELDS = (
    ('hold', '板押さえ方式', 'choice', 'answer', 1),
    ('fingerMaterial', 'フィンガー材質', 'choice', 'answer', 1),
    ('category', '刃のカテゴリ', 'choice', 'answer', 2),
    ('thickness', '板厚', 'num', 'calc', 0),
    ('coilWidth', '元コイル幅', 'num', 'calc', 0),
    ('strips', '条数', 'num', 'calc', 0),
    ('minWidth', '条幅（いちばん狭い）', 'num', 'calc', 0),
    ('maxWidth', '条幅（いちばん広い）', 'num', 'calc', 0),
    ('material', '材質', 'text', 'material', 0),
    ('temper', '調質', 'text', 'material', 0),
    ('lotNo', 'ロット番号', 'text', 'material', 0),
)
# 項目の説明（§9.574、利用者の指摘「説明が不十分なところがあります」）。列を足す一覧・列の見出し・試す欄が
# 「何の値か（単位・出どころ）」をこの1行で言う。値の作り方は`blade-core.js`の`pickCtx()`／`bladeChoice()`。
PICK_FIELD_DESC = {
    'hold': '「保持方式」の表の答え（フィンガー・ゴムリング・スペーサー一体型）',
    'fingerMaterial': '「保持方式」の表で決まったフィンガーの材質',
    'category': '「刃のカテゴリ」の表の答え（通常刃・専用刃）',
    'thickness': '材料の板厚（mm）',
    'coilWidth': '1本目のコイルの元板巾（mm）',
    'strips': '割り付けた条の数',
    'minWidth': 'いちばん狭い条の幅（mm）',
    'maxWidth': 'いちばん広い条の幅（mm）',
    'material': '1本目のコイルの製造材質（無ければオーダー材質）',
    'temper': '1本目のコイルの製造調質（無ければオーダー調質）',
    'lotNo': '1本目のコイルのロット番号',
}
# 計算値（保持方式の表が前から使っていた列・§9.524）。
CALC_FIELDS = tuple((f, l, k) for f, l, k, g, _s in PICK_FIELDS if g == 'calc')
_FIELD_KIND = {f: k for f, _l, k, _g, _s in PICK_FIELDS}
# 比べ方の語彙と整え方は判定表の共通の部品（`backend/rule_cells.py`・§9.588で切り出した）。名前は今までのまま。
BLADEPICK_OPS = rule_cells.RULE_OPS
BLADEPICK_OPS_2 = rule_cells.RULE_OPS_2      # 右辺を2つ取るもの
BLADEPICK_OPS_0 = rule_cells.RULE_OPS_0      # 右辺を持たないもの


# 仕掛の列を条件に使うときの綴り（§9.524）。`source.<列名>`——帳票ブロックの道
# （§9.285）と同じ。列名は仕掛のデータに依るので、**字の形だけ**を見る。
SOURCE_FIELD_PREFIX = 'source.'


def is_source_field(field):
    return rule_cells.prefixed_field(field, SOURCE_FIELD_PREFIX)


def pick_fields_for(order):
    """`order`番目の表で使える項目（前の表の答え＋材料）。画面の「列を足す」の候補。"""
    return [{'field': f, 'label': l, 'kind': k, 'group': g, 'desc': PICK_FIELD_DESC.get(f, ''),
             **({'options': list(_FIELD_OPTIONS[f])} if f in _FIELD_OPTIONS else {})}
            for f, l, k, g, st in PICK_FIELDS if st < order]


def _pick_field_ok(order, extra_fields=True):
    """`order`より前の表の答えと材料・（`extra_fields`なら）仕掛の列を受ける。"""
    fields = {f for f, _l, _k, _g, st in PICK_FIELDS if st < order}
    return lambda f: f in fields or (extra_fields and is_source_field(f))


def normalize_pick_conditions(raw, extra_fields=True, order=9):
    """保存できる条件の配列へ整える（`rule_cells.normalize_conditions()`・`order`より前の表の答えだけを受ける）。"""
    return rule_cells.normalize_conditions(raw, _pick_field_ok(order, extra_fields))


def normalize_cols(raw, order=9):
    """判定表の列（データ）の並び（§9.530・`rule_cells.normalize_cols()`）。"""
    return rule_cells.normalize_cols(raw, _pick_field_ok(order))


def table_cols(stored, rows, order):
    """表の列の並び（`rule_cells.table_cols()`）。"""
    return rule_cells.table_cols(stored, rows, _pick_field_ok(order))


def _json_list(v):
    try:
        x = json.loads(v or '[]')
    except (ValueError, TypeError):
        return []
    return x if isinstance(x, list) else []


def _pick_row(d):
    """1行。`[表]`が空の行は旧い「専用刃の決まり」（刃のカテゴリの表へ読み替える）。"""
    try:
        conds = json.loads(d['条件JSON'] or '[]')
    except (ValueError, TypeError):
        conds = []
    table = _txt(d['表'])
    legacy = not table
    answer = _txt(d['答え'])
    if legacy:
        table, answer = PICK_CATEGORY, BLADE_CAT_SPECIAL
    return {'id': d['刃選択ID'], 'equipment': _txt(d['設備名']), 'table': table, 'legacy': legacy,
            'conditions': normalize_pick_conditions(conds),
            'answer': answer, 'group': _txt(d['刃の組']),
            'note': _txt(d['備考']) or (_txt(d['名称']) if legacy else ''),
            'cols': _json_list(d['列JSON']),
            'order': _int(d['表示順']), 'enabled': _alive(d['有効'])}


def pick_rows(c, include_disabled=False, equipment=None):
    return _rows(c, BLADEPICK_DEF, _pick_row, include_disabled, equipment)


def _pick_answer(table, r, thicknesses=None):
    """答えを整える。カテゴリ＝通常刃／専用刃（セットは専用刃だけ）、刃厚＝登録の刃厚か空（いちばん厚い刃）。"""
    if table == PICK_CATEGORY:
        a = _txt(r.get('answer'))
        a = a if a in BLADE_CATEGORIES else BLADE_CAT_NORMAL
        return a, (_txt(r.get('group')) if a == BLADE_CAT_SPECIAL else '')
    t = _num(r.get('answer'))
    if t is None or t <= 0:
        return PICK_THICKEST, ''
    return '%g' % t, ''


def _pick_tidy(table, rows):
    """決まりの行（条件あり）を上から、**既定行（条件なし）を最後に1つ**（`_hold_tidy()`と同じ約束）。"""
    order = dict((k, o) for k, _l, o in PICK_TABLES)[table]
    body, default = [], None
    for r in rows or []:
        if not isinstance(r, dict):
            continue
        conds = normalize_pick_conditions(r.get('conditions'), True, order)
        answer, group = _pick_answer(table, r)
        row = {'conditions': conds, 'answer': answer, 'group': group, 'note': _txt(r.get('note'))[:200]}
        for k in ('id', 'enabled', 'legacy'):
            if k in r:
                row[k] = r[k]
        if conds:
            body.append(row)
        else:
            default = row
    seed = _pick_seed(table)[0]
    return body + [default or seed]


def _pick_seed(table):
    """登録の無い表。**今までの選び方をそのまま表にしたもの**——カテゴリは通常刃、刃厚はいちばん厚い刃。"""
    return [{'conditions': [], 'answer': BLADE_CAT_NORMAL if table == PICK_CATEGORY else PICK_THICKEST,
             'group': '', 'note': ''}]


def pick_tables(c, equipment):
    """その設備の刃選択の2つの表。`{表: {'rows':[...], 'stored':bool}}`（`hold_rows()`と同じ形）。
    旧い決まりの行（条件あり）はカテゴリの表の上に読み、条件の無い旧い行は読まない。"""
    eq = _txt(equipment)
    rows = [r for r in pick_rows(c, False, eq) if not (r['legacy'] and not r['conditions'])]
    orders = dict((k, o) for k, _l, o in PICK_TABLES)
    out = {}
    for table in (PICK_CATEGORY, PICK_THICKNESS):
        mine = [r for r in rows if r['table'] == table]
        tidy = _pick_tidy(table, mine) if mine else _pick_seed(table)
        out[table] = {'rows': tidy, 'stored': bool(mine),
                      'cols': table_cols(mine[0]['cols'] if mine else [], tidy, orders[table])}
    return out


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


# ---------------------------------------------------------------------------
# 9 台車マスタ（§9.424、利用者の指示）
# ---------------------------------------------------------------------------
# 利用者の言葉:「台車マスタは、A台車、B台車を登録しておいてください。設備ごと
# ですがスリッターがない設備もあるので。」「刃組ガイダンス使う設備＝台車マスタ必要」
#
# **台車は設備の持ち物**（何台あるか・何と呼ぶか）で、設備によって台数が違う。
# 以前は画面のHTMLに `A`/`B` を直に書いていたので、**3台目のあるラインを
# 登録できず**、呼び名も変えられなかった。
#
# **行を持つのは刃組ガイダンスを使う設備だけ。** スリッターの無い設備には
# 1行も作らない——「全設備に2台ある」ことにすると、無い物の差分を出せる
# 画面ができてしまう。入れ方は初期セット（`seed_standard_parts`・Rust）で、
# 部材と同じ1回の操作にまとめる（別々に覚えさせない・§CLAUDE 2）。
CARRIAGE_TABLE = '台車マスタ'
CARRIAGE_COLUMNS = (
    ('設備名', 'TEXT'), ('台車名', 'TEXT'), ('備考', 'TEXT'),
    ('表示順', 'INTEGER'), ('有効', 'INTEGER'),
)
CARRIAGE_DEF = TableDef(CARRIAGE_TABLE, '台車ID', CARRIAGE_COLUMNS,
                        order_by='[設備名],[表示順],[台車ID]')
# 初期セットで入れる顔ぶれ。**呼び名はここ1箇所**（画面へ書き写さない）。
CARRIAGE_SEED = ('A台車', 'B台車')
# 台車を使わないラインの呼び名（§9.424、利用者の指示「ごくまれにスリッターが
# ある設備でも、台車なしというパターンがありました。自動で組み込む必要は
# ないですが、スケジュール上の選択肢として使えるようにしてください」）。
# **初期セットでは入れない**——めったに無い形なので、既定で2台＋1行にすると
# ふつうのラインの札が3つになる。台車マスタへ1行足せばそのまま選べるので、
# **綴りだけをここが持つ**（画面はこれを案内に出し、利用者が打ち間違えない）。
CARRIAGE_NONE = '台車なし'


def _carriage_row(d):
    return {'id': d['台車ID'], 'equipment': _txt(d['設備名']),
            'name': _txt(d['台車名']), 'note': _txt(d['備考']),
            'order': _int(d['表示順']), 'enabled': _alive(d['有効'])}


def carriage_rows(c, include_disabled=False, equipment=None):
    return _rows(c, CARRIAGE_DEF, _carriage_row, include_disabled, equipment)


# ---------------------------------------------------------------------------
# 8 刃組履歴マスタ
# ---------------------------------------------------------------------------
# ラインは2台の台車を交互に使う。直前の刃組はラインで稼働中なので、
# いま組み替える台車に載っているのは「2回前」の構成。その差分を出すための控え。
# 明細は部材の顔ぶれごとに形が変わるので **JSONのまま持つ**（列にできない）。
HISTORY_TABLE = '刃組履歴マスタ'
HISTORY_COLUMNS = (
    ('設備名', 'TEXT'), ('台車', 'TEXT'), ('記録日時', 'TEXT'),
    ('摘要', 'TEXT'), ('明細JSON', 'TEXT'), ('有効', 'INTEGER'),
)
HISTORY_DEF = TableDef(HISTORY_TABLE, '刃組履歴ID', HISTORY_COLUMNS,
                       order_by='[設備名],[記録日時] DESC,[刃組履歴ID] DESC')
# 1設備あたり残す履歴の件数（古いものから捨てる）は Rust の`bladeset_log.rs`の`HISTORY_KEEP`


# ---------------------------------------------------------------------------
# 表を作る・足す
# ---------------------------------------------------------------------------
# ---------------------------------------------------------------------------
# 10 保持方式マスタ（フィンガー／ゴムリングを選ぶ条件表・§9.524）
# ---------------------------------------------------------------------------
# 利用者の言葉:「フィンガーとゴムリングを選ぶ条件を今は板厚だけで…条件が複雑に
# なるので、取得済みデータを列に持つ条件テーブルを組めるようにマスタを追加して
# ください。」（選択: 列＝計算値＋仕掛の列／表の形＝列がデータの判定表／
# 当たらないときは表の最後の既定行で決める）
#
# 1行＝1つの決まり。**上から順に見て最初に当たった1行**の保持方式を使う
# （刃選択マスタと同じ作法・同じ条件の語彙）。**条件の無い行＝既定行**で、
# 表の最後に必ず1つ置く（`hold_replace()`が整える）——保持方式が決まらない
# 作業を作らない。
# **登録が無い設備の表は空**（既定行＝ゴムリングだけ・§9.574、利用者の選択「表も判定も空」）。
# 前は刃組基準値のフィンガー切替板厚から「板厚 < 切替板厚 → フィンガー」の行を作って返していたが、
# 利用者が決めていない条件が最初から入っていて、表を空から組めなかった。
HOLDPICK_TABLE = '保持方式マスタ'
HOLDPICK_COLUMNS = (
    ('設備名', 'TEXT'), ('条件JSON', 'TEXT'), ('保持方式', 'TEXT'),
    ('備考', 'TEXT'), ('表示順', 'INTEGER'), ('有効', 'INTEGER'),
    # フィンガー材質（§9.527、利用者の選択「保持方式の表で決める」）。フィンガーの行だけが持ち、
    # 空欄は既定（`FINGER_MATERIAL_DEFAULT`）。ゴムリングの行では読まない・書かない。
    ('フィンガー材質', 'TEXT'),
    # 表の列の並び（§9.530・`table_cols()`）。
    ('列JSON', 'TEXT'),
)
HOLDPICK_DEF = TableDef(HOLDPICK_TABLE, '保持方式ID', HOLDPICK_COLUMNS,
                        order_by='[設備名],[表示順],[保持方式ID]')
HOLD_FINGER = 'フィンガー'
HOLD_RING = 'ゴムリング'
# スペーサー一体型のリングで組む（§9.531、利用者の選択「保持方式の表で選ぶ」）。綴りはリングの種類と同じ字。
HOLD_INTEG = 'スペーサー一体型'
HOLD_METHODS = (HOLD_FINGER, HOLD_RING, HOLD_INTEG)
# 条件表の列に使える項目＝**材料**（計算値・1本目のコイルの材質など）。保持方式は最初に決める表なので、
# ほかの表の答えは使えない（`PICK_TABLES`の order＝1）。仕掛の列は `source.<列名>` で別に足せる。
HOLD_ORDER = 1
# 候補から選ぶ項目の顔ぶれ（前の表の答え）。
_FIELD_OPTIONS = {'hold': HOLD_METHODS, 'fingerMaterial': FINGER_MATERIALS, 'category': BLADE_CATEGORIES}


def _hold_row(d):
    try:
        conds = json.loads(d['条件JSON'] or '[]')
    except (ValueError, TypeError):
        conds = []
    hold = _txt(d['保持方式'])
    hold = hold if hold in HOLD_METHODS else HOLD_RING
    return {'id': d['保持方式ID'], 'equipment': _txt(d['設備名']),
            'conditions': normalize_pick_conditions(conds, True, HOLD_ORDER),
            'hold': hold, 'material': _hold_material(hold, d['フィンガー材質']),
            'note': _txt(d['備考']), 'order': _int(d['表示順']),
            'cols': _json_list(d['列JSON']),
            'enabled': _alive(d['有効'])}


def hold_seed():
    """登録の無い設備の表。**空**——既定行（ゴムリング）だけ（§9.574）。"""
    return [{'conditions': [], 'hold': HOLD_RING, 'note': '', 'material': ''}]


def hold_rows(c, equipment):
    """その設備の条件表（上から評価順・最後が既定行）と、それが登録か種か。

    戻りは `{'rows':[...], 'stored':bool}`——画面は「いま効いている表」と
    「それが登録によるものか」の両方を出す（出どころを画面に出す・§CLAUDE 6）。"""
    eq = _txt(equipment)
    rows = _rows(c, HOLDPICK_DEF, _hold_row, False, eq)
    if rows:
        tidy = _hold_tidy(rows)
        return {'rows': tidy, 'stored': True, 'cols': table_cols(rows[0]['cols'], tidy, HOLD_ORDER)}
    seed = hold_seed()
    return {'rows': seed, 'stored': False, 'cols': table_cols([], seed, HOLD_ORDER)}


def _hold_material(hold, material):
    """その行のフィンガー材質。**フィンガーの行だけ**が持ち、空欄・知らない字は''（＝既定）。"""
    m = _txt(material)
    return m if hold == HOLD_FINGER and m in FINGER_MATERIALS else ''


def _hold_tidy(rows):
    """決まりの行（条件あり）を上から、**既定行（条件なし）を最後に1つ**。
    既定行が無ければゴムリングで足す——保持方式が決まらない作業を作らない。
    途中にある条件なしの行は、最後の1つだけを既定として残す。"""
    body, default = [], None
    for r in rows or []:
        if not isinstance(r, dict):
            continue
        conds = normalize_pick_conditions(r.get('conditions'), True, HOLD_ORDER)
        hold = _txt(r.get('hold'))
        hold = hold if hold in HOLD_METHODS else HOLD_RING
        row = {'conditions': conds, 'hold': hold, 'note': _txt(r.get('note'))[:200],
               'material': _hold_material(hold, r.get('material'))}
        for k in ('id', 'order', 'enabled', 'equipment'):
            if k in r:
                row[k] = r[k]
        if conds:
            body.append(row)
        else:
            default = row
    return body + [default or {'conditions': [], 'hold': HOLD_RING, 'note': '', 'material': ''}]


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


_ALL_DEFS = (BLADE_DEF, SPACER_DEF, RING_DEF, FINGER_DEF, STANDARD_DEF,
             HISTORY_DEF, DESIGN_DEF, BLADEPICK_DEF, CARRIAGE_DEF, HOLDPICK_DEF,
             BLADESET_DEF)


# 書くのを Rust の口が持つ表（§9.755 記録の3表・§9.756 部材の5表）。表の用意もその口（読む側はここから頼むだけ・届かなければ在るものだけ読む）。
RUST_TABLES = ('条設計マスタ', '刃組履歴マスタ', '台車マスタ', '刃マスタ', '刃セットマスタ', 'スペーサーマスタ', 'ゴムリングマスタ', 'フィンガーマスタ')


def bladeset_door(c, body):
    """刃組の記録の3表・部材の5表を書く口（`POST /__core/bladeset/op`・書くのは Rust の`bladeset_log.rs`・`bladeset_parts.rs`）。"""
    return core_door(c, '/__core/bladeset/op', body, '刃組の記録')


def ensure_tables(c):
    """11枚をまとめて用意する。**足すのは `add_missing()` の1箇所**（§9.315）。8枚（記録3・部材5）は Rust の口が用意する。"""
    have = tables(c)
    created = []
    for d in _ALL_DEFS:
        if d.table in RUST_TABLES:
            if (bladeset_door(c, {'op': 'ensure', 'table': d.table}) or {}).get('created'):
                created.append(d.table)
        elif d.table not in have:
            d.create(c)
            created.append(d.table)
        else:
            d.add_missing(c)
    return created


def _ensure(c, d):
    if d.table in RUST_TABLES:
        bladeset_door(c, {'op': 'ensure', 'table': d.table})
    elif d.table not in tables(c):
        d.create(c)
    else:
        d.add_missing(c)


# ---------------------------------------------------------------------------
# 読む
# ---------------------------------------------------------------------------
def _blade_row(d):
    return {'id': d['刃ID'], 'equipment': _txt(d['設備名']),
            'name': blade_label(d['組'], d['刃厚']), 'group': _txt(d['組']),
            'thickness': _num(d['刃厚']), 'currentDia': _num(d['現状径']),
            'qty': _int(d['保有枚数']),
            'lastGrind': _txt(d['研磨日']), 'grindCount': _int(d['研磨回数']),
            'status': _txt(d['状態']), 'note': _txt(d['備考']),
            'order': d['表示順'], 'enabled': _alive(d['有効']),
            'enabledText': _enabled_pair(d['有効'])[1]}


def _spacer_row(d):
    return {'id': d['スペーサーID'], 'equipment': _txt(d['設備名']),
            'size': _num(d['寸法']), 'qty': _int(d['保有枚数']),
            'use': _txt(d['用途']),
            'note': _txt(d['備考']), 'order': d['表示順'],
            'enabled': _alive(d['有効']),
            'enabledText': _enabled_pair(d['有効'])[1]}


# 「種類」の呼び名（§9.455）。**綴りはここ1箇所**——画面の選択肢も送り返しも同じ字。
RING_KIND_RUBBER = 'ゴムリング'
RING_KIND_LUBE = '潤滑リング'
RING_KIND_INTEG = 'スペーサー一体型'
RING_KINDS = (RING_KIND_RUBBER, RING_KIND_LUBE, RING_KIND_INTEG)


def ring_kind_flags(kind):
    """種類の呼び名（`RING_KINDS`）を（潤滑リングか, スペーサー一体型か）へ。送っていなければ (None, None)。
    知らない呼び名は断る（黙ってゴムリングにしない）。"""
    k = _txt(kind)
    if not k:
        return None, None
    if k not in RING_KINDS:
        raise ValueError('種類は「' + '」「'.join(RING_KINDS) + '」のどれかです。')
    return k == RING_KIND_LUBE, k == RING_KIND_INTEG


def ring_kind_word(lube, integ):
    return RING_KIND_LUBE if lube else (RING_KIND_INTEG if integ else RING_KIND_RUBBER)


def ring_is_lube(v):
    """画面・APIから来る「種類」を真偽へ。`None`は「送っていない」。
    判定は`flags.flag_of()`の1箇所（§9.324 R4）へ、`ゴムリング`を「切」の側として渡す。"""
    return flag_of(v, off=OFF_WORDS + (RING_KIND_RUBBER,))


def _ring_row(d):
    od = _num(d['外径'])
    auto = ring_color_of(od)
    lube = bool(d['潤滑リング'])
    integ = bool(d['スペーサー一体型']) and not lube
    return {'id': d['ゴムリングID'], 'equipment': _txt(d['設備名']),
            # 色名・色コードは**空なら外径から起こす**（§9.163。画面で推測させない）。
            # **潤滑リングは外径の色の周期を当てない**——周期はゴムリングの色で、
            # 潤滑リングは「どのゴムリングとも違う色」（画面のトークン）で出す。
            'color': _txt(d['色名']) or ('潤滑' if lube else auto['color']),
            'hex': _txt(d['色コード']) or ('' if lube else auto['hex']),
            'lube': lube, 'integ': integ, 'kind': ring_kind_word(lube, integ),
            'lubeText': RING_KIND_LUBE if lube else RING_KIND_RUBBER,
            'od': od, 'bore': _num(d['内径']), 'width': _num(d['幅']),
            'qty': _int(d['保有本数']),
            'note': _txt(d['備考']), 'order': d['表示順'],
            'enabled': _alive(d['有効']),
            'enabledText': _enabled_pair(d['有効'])[1]}


def _finger_material(v):
    t = _txt(v)
    return t if t in FINGER_MATERIALS else FINGER_MATERIAL_DEFAULT


def finger_label(material, width):
    """フィンガーの呼び名（名称の欄を持たない・§9.526）。材質＋幅から作る（例: ベークライト 20）。"""
    w = _num(width)
    return f'{_finger_material(material)} {w:g}' if w is not None else _finger_material(material)


def _finger_row(d):
    mat = _finger_material(d['フィンガー材質'])
    return {'id': d['フィンガーID'], 'equipment': _txt(d['設備名']),
            'material': mat, 'name': finger_label(mat, d['幅']), 'width': _num(d['幅']),
            'qty': _int(d['保有本数']),
            'maxThickness': _num(d['適用板厚上限']),
            # 形は「空なら図面の既定」（§9.231 引けなかった値を0にしない）
            'length': _num(d['全長']) or FINGER_SHAPE['length'],
            'thickness': _num(d['厚み']) or FINGER_SHAPE['thickness'],
            'grindRun': _num(d['研削長']) or FINGER_SHAPE['grindRun'],
            'grindDrop': _num(d['研削量']) or FINGER_SHAPE['grindDrop'],
            'note': _txt(d['備考']),
            'order': d['表示順'], 'enabled': _alive(d['有効']),
            'enabledText': _enabled_pair(d['有効'])[1]}


def _standard_row(d):
    out = {'id': d['刃組基準ID'], 'equipment': _txt(d['設備名']),
           'note': _txt(d['備考']), 'order': d['表示順'],
           'enabled': _alive(d['有効']),
           'enabledText': _enabled_pair(d['有効'])[1]}
    for col, key, kind in _STANDARD_MAP:
        v = d[col]
        if kind == 'int':
            out[key] = _int(v)
        elif kind == 'pos':
            out[key] = view_pos(v, None)
        elif kind == 'text':
            out[key] = _txt(v) or None
        elif kind == 'flag':
            on = None if v is None else bool(v)
            out[key] = on
            # **呼び名も返す**（上の`enabledText`と同じ理由）。既定は
            # 「登録が無い＝基準値の既定に従う」なので、そのときは既定の側を出す。
            fallback = bool(STANDARD_DEFAULTS.get(key))
            yes, no = STANDARD_FLAG_WORDS.get(key, ('できる', 'できない'))
            out[key + 'Text'] = yes if (fallback if on is None else on) else no
        else:
            out[key] = _num(v)
    return out


def _history_row(d):
    try:
        detail = json.loads(d['明細JSON'] or '{}')
    except (ValueError, TypeError):
        detail = {}
    return {'id': d['刃組履歴ID'], 'equipment': _txt(d['設備名']),
            'carriage': _txt(d['台車']), 'at': _txt(d['記録日時']),
            'note': _txt(d['摘要']), 'detail': detail,
            'enabled': _alive(d['有効'])}


def _design_row(d):
    """条の設計1件。**明細は読めなければ空**——壊れたJSONで画面ごと止めない
    （黙って捨てずに理由を残すのは `quiet` の役目だが、ここは repo なので
    空へ倒し、件数で気づけるようにする）。"""
    try:
        groups = json.loads(d['明細JSON'] or '[]')
    except (ValueError, TypeError):
        groups = []
    if not isinstance(groups, list):
        groups = []
    return {'id': d['条設計ID'], 'equipment': _txt(d['設備名']),
            'lot': _txt(d['親ロット番号']), 'strips': _int(d['条数']) or 0,
            'coilWidth': _num(d['元コイル幅']), 'thickness': _num(d['板厚']),
            'groups': groups, 'note': _txt(d['摘要']), 'at': _txt(d['記録日時']),
            'enabled': _alive(d['有効'])}


def _rows(c, d, to_row, include_disabled=False, equipment=None):
    _ensure(c, d)
    out = []
    for raw in d.fetch(c):
        x = to_row(raw)
        if not x['enabled'] and not include_disabled:
            continue
        if equipment is not None and not _same_eq(x['equipment'], equipment):
            continue
        out.append(x)
    return out


def blade_rows(c, include_disabled=False, equipment=None):
    """刃の行。**セットのカテゴリ・使用状態を載せて返す**（§9.526）——答えは刃セットの1箇所で、
    刃の行は自分の組のセットを名乗るだけ。"""
    rows = _rows(c, BLADE_DEF, _blade_row, include_disabled, equipment)
    sets = {}
    for x in rows:
        key = (_eq_key(x['equipment']), x['group'])
        if key not in sets:
            sets[key] = blade_set_of(c, x['equipment'], x['group'], rows)
        x['category'] = sets[key]['category']
        x['use'] = sets[key]['use']
    return rows


def _eq_key(eq):
    return normalize_equipment_name(eq) if eq else ''


def _legacy_set(blades):
    """セットの行がまだ無い組の初期値。刃の行の`状態`（§9.379の3値）から起こす——
    専用が1枚でもあれば専用刃、全部がメンテナンス中なら研磨中（今までの選ばれ方と同じ）。"""
    st = [_txt(b.get('status')) for b in blades]
    cat = BLADE_CAT_SPECIAL if BLADE_SPECIAL in st else BLADE_CAT_NORMAL
    use = BLADE_USE_GRIND if st and all(x == BLADE_MAINT for x in st) else BLADE_USE_ON
    return cat, use


def _set_stored(c, equipment, group):
    _ensure(c, BLADESET_DEF)
    for raw in BLADESET_DEF.fetch(c):
        if _same_eq(_txt(raw['設備名']), equipment) and _txt(raw['組']) == _txt(group):
            return raw
    return None


def blade_set_of(c, equipment, group, blades=None):
    """刃セット（設備＋組）のカテゴリと使用状態。**登録が無ければ刃の`状態`から起こした初期値**。"""
    raw = _set_stored(c, equipment, group)
    if raw is not None:
        cat, use = _txt(raw['カテゴリ']), _txt(raw['使用状態'])
        return {'category': cat if cat in BLADE_CATEGORIES else BLADE_CAT_NORMAL,
                'use': use if use in BLADE_USES else BLADE_USE_ON, 'stored': True}
    mine = [b for b in (blades if blades is not None else _rows(c, BLADE_DEF, _blade_row, True, equipment))
            if _same_eq(b['equipment'], equipment) and b['group'] == _txt(group)]
    cat, use = _legacy_set(mine)
    return {'category': cat, 'use': use, 'stored': False}


def blade_sets(c, equipment):
    """その設備の刃セットの一覧（刃の組から作る・A→Z）。セットごとに刃の行（刃厚の大きい順）と
    合計枚数を添える——盤は1往復で一覧と詳細の両方を描く（§9.529）。"""
    rows = _rows(c, BLADE_DEF, _blade_row, True, equipment)
    out = {}
    for b in rows:
        g = b['group']
        if g not in out:
            out[g] = dict(blade_set_of(c, equipment, g, rows), group=g, rows=[], thicknesses=[])
        out[g]['rows'].append(b)
    for o in out.values():
        o['rows'].sort(key=lambda b: -(b['thickness'] or 0))
        o['thicknesses'] = [b['thickness'] for b in o['rows'] if b['thickness'] is not None]
        o['blades'] = len(o['rows'])
        o['total'] = sum(b['qty'] or 0 for b in o['rows'] if b['enabled'])
    return [out[g] for g in sorted(out, key=lambda x: (x == '', x))]


def blade_wear_scale(c, equipment):
    """径ゲージの物差し（§9.536）。使用限界径・研磨周期は刃組基準値、満タン（`top`）は**新品径**——
    登録が無ければ**その設備でいちばん大きい現状径**（`topFrom`='max'）。どちらも使用限界径より
    大きくなければ`top`は None（棒を描かず、残りの mm だけを言う）。"""
    v = standard_for(c, equipment)['values']
    md, nd = _num(v.get('minDia')), _num(v.get('newDia'))
    dias = [b['currentDia'] for b in _rows(c, BLADE_DEF, _blade_row, False, equipment) if b['currentDia'] is not None]
    top, frm = None, None
    if nd is not None and (md is None or nd > md):
        top, frm = nd, 'newDia'
    elif dias and (md is None or max(dias) > md):
        top, frm = max(dias), 'max'
    return {'minDia': md, 'grindCycleDays': _int(v.get('grindCycleDays')), 'newDia': nd, 'top': top, 'topFrom': frm}











def spacer_rows(c, include_disabled=False, equipment=None):
    return _rows(c, SPACER_DEF, _spacer_row, include_disabled, equipment)


def ring_rows(c, include_disabled=False, equipment=None):
    return _rows(c, RING_DEF, _ring_row, include_disabled, equipment)


def finger_rows(c, include_disabled=False, equipment=None):
    return _rows(c, FINGER_DEF, _finger_row, include_disabled, equipment)


def standard_rows(c, include_disabled=False, equipment=None):
    return _rows(c, STANDARD_DEF, _standard_row, include_disabled, equipment)


def history_rows(c, include_disabled=False, equipment=None):
    return _rows(c, HISTORY_DEF, _history_row, include_disabled, equipment)


def standard_for(c, equipment):
    """その設備の基準値。**登録が無ければ既定値**（冒頭の説明）。

    戻りは `{'values':{...}, 'stored':bool, 'id':None|int}`——画面は
    「いま効いている値」と「それが登録によるものか」の両方を出す
    （出どころを画面に出す・§CLAUDE 6）。"""
    values = dict(STANDARD_DEFAULTS)
    rows = standard_rows(c, False, equipment)
    row = rows[0] if rows else None
    if row:
        for _col, key, _kind in _STANDARD_MAP:
            v = row.get(key)
            if v is not None:
                values[key] = v
    return {'values': values, 'stored': bool(row),
            'id': row['id'] if row else None}


# ---------------------------------------------------------------------------
# 書く
# ---------------------------------------------------------------------------
def design_rows(c, include_disabled=False, equipment=None):
    return _rows(c, DESIGN_DEF, _design_row, include_disabled, equipment)


def design_for(c, equipment, lot):
    """その設備・その親ロットの条の設計。**無ければ None**（既定を作らない
    ——「設計していない」と「こう設計した」を混ぜない）。"""
    key = _txt(lot)
    if not key:
        return None
    for x in design_rows(c, False, equipment):
        if x['lot'] == key:
            return x
    return None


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








def ring_color_state(c, equipment, color):
    """その設備の「その色」がいま何ミリか。登録が無ければ None。

    色は**現物に塗ってある目印**で、外径は研磨で減る値。1対1なので、
    色さえ分かれば外径は引ける——**同じ色の2本目を足すときに外径を
    もう一度打たせない**ための引き口（思い出させない・§CLAUDE 冒頭）。"""
    name = _txt(color)
    if not name:
        return None
    for x in ring_rows(c, True, equipment):
        if x['color'] == name and x['od'] is not None:
            return {'od': x['od'], 'bore': x['bore'], 'hex': x['hex'], 'lube': x['lube'],
                    'integ': x['integ']}
    return None






# ---- 色ごとの盤（§9.528、利用者の指示「色ごとに外径内径は共通にして、幅毎に本数を管理」
#      「今まで登録した色と被らないようにしたい」） ----
# 行は今までどおり**色×幅で1行**（刃組の計算・記録はこの形で読む）。色の属性（色名・色コード・
# 外径・内径）は同じ色の行すべてが同じ値を持ち、**書くのは Rust の`ring_color_save()`と
# `_align_ring_color()`だけ**。被りの判定は`ring_color_conflicts()`の1箇所。
# 見分けにくいほど近い色（CIE76の色差）。標準10色どうしの最小は 29.3（黄と橙）なので、
# 標準の色どうしでは注意を出さない。
RING_NEAR_DE = 20.0
# 潤滑リングの**見えている色**（色コードが空のとき）。画面は`--bs-fig-lube`＝`--look-violet`で塗るので、
# 被りの判定も同じ色で比べる（§9.529、利用者の指摘「色の被り判定の中に潤滑リングが入っていません」
# ——色コードが空のまま比べていたので、どの色とも被らないことになっていた）。値はCSSと同じ（網が見る）。
RING_LUBE_HEX = '#7150c4'


def ring_tone(hex_code, lube):
    """その行が画面で塗られる色。色コードがあればそれ、潤滑リングで空なら`RING_LUBE_HEX`。"""
    return _hex_norm(hex_code) or (RING_LUBE_HEX if lube else '')


def _hex_norm(v):
    t = _txt(v).lower()
    return t if re.fullmatch(r'#[0-9a-f]{6}', t) else ''


def _lab(hexv):
    r, g, b = [int(hexv[i:i + 2], 16) / 255 for i in (1, 3, 5)]
    lin = [x / 12.92 if x <= 0.04045 else ((x + 0.055) / 1.055) ** 2.4 for x in (r, g, b)]
    xyz = (
        (0.4124 * lin[0] + 0.3576 * lin[1] + 0.1805 * lin[2]) / 0.95047,
        0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2],
        (0.0193 * lin[0] + 0.1192 * lin[1] + 0.9505 * lin[2]) / 1.08883)
    f = [v ** (1 / 3) if v > 0.008856 else 7.787 * v + 16 / 116 for v in xyz]
    return 116 * f[1] - 16, 500 * (f[0] - f[1]), 200 * (f[1] - f[2])


def ring_color_delta(h1, h2):
    """2つの色の色差（CIE76）。どちらかが色コードとして読めなければ None。"""
    a, b = _hex_norm(h1), _hex_norm(h2)
    if not a or not b:
        return None
    return sum((x - y) ** 2 for x, y in zip(_lab(a), _lab(b))) ** 0.5


def ring_colors(c, equipment):
    """その設備のゴムリングを**色ごとに**まとめる（盤の1枚＝1色）。ゴムリングは外径の大きい順、
    潤滑リングは後ろ。幅は大きい順・合計本数つき。"""
    groups = {}
    for r in ring_rows(c, True, equipment):
        g = groups.get(r['color'])
        if g is None:
            g = groups[r['color']] = {'color': r['color'], 'hex': r['hex'], 'tone': ring_tone(r['hex'], r['lube']),
                                      'od': r['od'], 'bore': r['bore'], 'lube': r['lube'],
                                      'integ': r['integ'], 'kind': r['kind'], 'widths': []}
        g['widths'].append({k: r[k] for k in ('id', 'width', 'qty', 'enabled', 'note')})
    out = sorted(groups.values(), key=lambda g: (g['lube'], -(g['od'] or 0), g['color']))
    for g in out:
        g['widths'].sort(key=lambda w: -(w['width'] or 0))
        g['total'] = sum(w['qty'] or 0 for w in g['widths'])
    return out


def ring_color_conflicts(c, equipment, color, hex_code=None, od=None, lube=False, current=None):
    """ほかの色との被り。**断る**（`hard`）＝同じ色名・同じ色コード・ゴムリングどうしで同じ外径
    （刃組の計算は色を外径で引くので、同じ外径の2色は取り違える）。**注意**（`near`）＝色差が
    `RING_NEAR_DE`未満。`current`は今直している色の名前（自分とは比べない）。"""
    # 色は**見えている色**どうしで比べる（潤滑リングは色コードが空でも紫で見えている・`ring_tone()`）。
    name, hx, d = _txt(color), ring_tone(hex_code, lube), _num(od)
    hard, near = [], []
    for g in ring_colors(c, equipment):
        if current and g['color'] == current:
            continue
        gh = g['tone']
        if name and g['color'] == name:
            hard.append({'color': g['color'], 'hex': gh, 'why': 'name'})
        if hx and gh == hx:
            hard.append({'color': g['color'], 'hex': gh, 'why': 'hex'})
        if not lube and not g['lube'] and d is not None and g['od'] is not None and abs(g['od'] - d) < 1e-6:
            hard.append({'color': g['color'], 'hex': gh, 'why': 'od', 'od': g['od']})
        de = ring_color_delta(hx, gh) if hx and gh != hx else None
        if de is not None and de < RING_NEAR_DE:
            near.append({'color': g['color'], 'hex': gh, 'de': round(de, 1)})
    near.sort(key=lambda x: x['de'])
    return {'hard': hard, 'near': near}


_CONFLICT_WORD = {'name': 'と同じ色名です', 'hex': 'と同じ色です', 'od': 'と同じ外径です'}


def ring_conflict_text(hard):
    """断る理由を1文に（「「赤」と同じ外径です（322mm）」）。画面とAPIが同じ字を使う。"""
    return '／'.join('「%s」%s%s' % (x['color'], _CONFLICT_WORD[x['why']],
                                    '（%gmm）' % x['od'] if x['why'] == 'od' else '')
                    for x in hard) + '。ほかの色と被らない値にしてください。'








def _far_hex(used):
    """登録済みの色（見えている色）から**いちばん離れた色**。色相を15°ごとに回した候補から選ぶ
    （§9.529。新しい色を開いたとき、最初から潤滑リングの紫などに寄った色を出さない）。"""
    best, far = '', -1.0
    for i in range(24):
        for lum in (0.42, 0.62):
            r, g, b = colorsys.hls_to_rgb(i / 24, lum, 0.7)
            h = '#%02x%02x%02x' % (round(r * 255), round(g * 255), round(b * 255))
            d = min((ring_color_delta(h, u) for u in used), default=999.0)
            if d > far:
                best, far = h, d
    return best


def ring_color_suggest(c, equipment):
    """次に足す色の候補。**標準の周期のうち、名前・色・外径のどれも使っていない最初の色**。
    全部使っていれば、いちばん小さい外径の1mm下と、**登録済みの色からいちばん離れた色**
    （名前は利用者が付ける）。"""
    used = ring_colors(c, equipment)
    names = {g['color'] for g in used}
    hexes = {g['tone'] for g in used}
    ods = {g['od'] for g in used if not g['lube']}
    for i, (n, h) in enumerate(RING_COLOR_CYCLE):
        od = float(RING_COLOR_TOP_OD - i)
        if n not in names and h not in hexes and od not in ods:
            return {'color': n, 'hex': h, 'od': od, 'bore': float(STANDARD_DEFAULTS['ringBore'])}
    low = min(ods) if ods else float(RING_COLOR_TOP_OD) + 1
    return {'color': '', 'hex': _far_hex([h for h in hexes if h]), 'od': low - 1,
            'bore': float(STANDARD_DEFAULTS['ringBore'])}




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


def _flagged(v):
    """画面から来る「入/切」を真偽へ。判定は`flags.flag_of()`の1箇所（§9.324 R4）。"""
    got = flag_of(v)
    return True if got is None else got


def _delete(c, d, row_id):
    """1行を消す。**論理削除ではなく実削除**——部材マスタは「持っていない物」を
    残す意味が無い（設備停止マスタのように予定から参照されることもない）。"""
    _ensure(c, d)
    cur = c.cursor()
    cur.execute('DELETE FROM [%s] WHERE [%s]=?' % (d.table, d.key), [row_id])
    n = cur.rowcount
    c.commit()
    return n










def standard_delete(c, standard_id):
    return _delete(c, STANDARD_DEF, standard_id)


def carriage_state(c, equipment):
    """その設備の台車が、いまどの刃組で組まれているか。**判定はここ1箇所**。

    利用者の言葉（§9.378）:「台車で準備されているかどうかで作業スケジュール上に
    刃組待ちができるかどうかが決まるので、スケジュール上でもその設備で登録中の
    台車がどの刃のセット状態かわかるように」。

    ふつうは2台の台車を交互に使う。
      直前の刃組 … ラインで**稼働中**（その部材は外せない）
      その次に見つかる別の台車 … いま**組み替える**台車に載っている構成
    画面が履歴を数え直さなくて済むよう、役割まで付けて返す。

    **何台あるかは台車マスタが決める**（§9.424）——ここに 2 を書いていたので、
    3台のラインでは3台目が出ず、台車を使わないライン（`台車なし` の1行）では
    無い2台目を探し続けていた。登録が無いときだけ、履歴に出てくる顔ぶれで
    数える（古い記録しか無い設備でも、今までどおり見える）。
    """
    rows = history_rows(c, False, equipment)     # 新しい順
    known = [r['name'] for r in carriage_rows(c, False, equipment) if r['name']]
    limit = len(known) if known else 2
    out, seen = [], set()
    for r in rows:
        car = r['carriage']
        if not car or car in seen:
            continue
        seen.add(car)
        d = r.get('detail') or {}
        out.append({
            'carriage': car,
            'role': '稼働中' if len(out) == 0 else '組み替え対象',
            'at': r['at'], 'note': r['note'],
            'set': _txt(d.get('set')),
            'cond': d.get('cond') if isinstance(d.get('cond'), dict) else None,
        })
        if len(out) >= limit:
            break
    return out








# ---------------------------------------------------------------------------
# 画面へ渡すひとまとまり（§9.163: 判定と語彙はサーバーが持つ）
# ---------------------------------------------------------------------------
def context(c, equipment):
    """刃組ガイダンス1画面ぶんの材料を**1往復で**返す。

    画面は6本のAPIを順に叩かない——開くたびに6往復すると、共有フォルダー
    越しでは目に見えて遅い（§9.198「遅いときはどこが遅いかを画面に出す」の
    前に、そもそも往復を減らす）。"""
    eq = _txt(equipment)
    std = standard_for(c, eq)
    holds = hold_rows(c, eq)
    return {
        'equipment': eq,
        'standard': std['values'], 'standardStored': std['stored'],
        'standardId': std['id'], 'standardDefaults': dict(STANDARD_DEFAULTS),
        'blades': blade_rows(c, False, eq),
        'spacers': spacer_rows(c, False, eq),
        'rings': ring_rows(c, False, eq),
        'fingers': finger_rows(c, False, eq),
        'history': history_rows(c, False, eq),
        # 刃選択の2つの表（§9.529）。登録が無ければ今までの選び方の「種」。
        'pickTables': pick_tables(c, eq),
        # 保持方式の条件表（§9.524）。登録が無ければ今までの決め方の「種」。
        'holds': holds['rows'], 'holdsStored': holds['stored'],
        'holdMethods': list(HOLD_METHODS),
        # 台車（§9.424）。**行が無い設備は「台車の登録がない」と言う**
        # ——画面が勝手に A/B を作ると、無い台車の差分を出せてしまう。
        'carriages': carriage_rows(c, False, eq),
        'carriageSeed': list(CARRIAGE_SEED),
        'carriageNone': CARRIAGE_NONE,
        # 条の設計（§9.381）。**測定が読むのと同じ行**を画面へも渡す
        # ——「記録済みか」を別の口で数えると、答えが2つに割れる。
        'designs': design_rows(c, False, eq),
        # 刃セット（§9.526）。刃の行にも category／use を載せてある。
        'bladeSets': blade_sets(c, eq),
        **_vocabulary(),
    }


def _vocabulary():
    """刃組ガイダンスの語彙（画面へ書き写さない・§9.163）。`context()`が1往復に載せる。"""
    return {
        'bladeStatus': list(BLADE_STATUS),
        'bladeCategories': list(BLADE_CATEGORIES), 'bladeUses': list(BLADE_USES),
        'bladeCatNormal': BLADE_CAT_NORMAL, 'bladeCatSpecial': BLADE_CAT_SPECIAL,
        'bladeUseOn': BLADE_USE_ON, 'bladeUseGrind': BLADE_USE_GRIND,
        'fingerMaterials': list(FINGER_MATERIALS),
        'bladeGeneral': BLADE_GENERAL,
        'bladeSpecial': BLADE_SPECIAL,
        'bladeMaint': BLADE_MAINT,
        'fingerShape': dict(FINGER_SHAPE),
        # 判定表の語彙（§9.529）。決める順（保持方式→刃のカテゴリ→刃厚）と、表ごとに使える項目
        # （材料＋前の表の答え・`pick_fields_for()`の1箇所）。
        'pickTableDefs': [{'key': k, 'label': l, 'order': o, 'fields': pick_fields_for(o)}
                          for k, l, o in PICK_TABLES],
        'pickGroups': [{'key': k, 'label': l} for k, l in PICK_GROUPS],
        'pickThickest': PICK_THICKEST,
        'spacerUses': list(SPACER_USES),
        'ringColors': [{'color': c0, 'hex': h,
                        'od': float(RING_COLOR_TOP_OD - i)}
                       for i, (c0, h) in enumerate(RING_COLOR_CYCLE)],
    }


def equipments(c):
    """刃組の部材が登録されている設備名（画面の束ね方の材料）。"""
    seen = []
    for rows in (blade_rows(c, True), spacer_rows(c, True), ring_rows(c, True),
                 finger_rows(c, True), standard_rows(c, True)):
        for x in rows:
            if x['equipment'] and x['equipment'] not in seen:
                seen.append(x['equipment'])
    return seen
