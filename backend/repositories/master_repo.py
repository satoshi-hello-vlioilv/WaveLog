"""master_repo.py: 各種マスタのデータアクセス層。

backend/masters.py から移設。テーブル定義(ensure_*_table)・正規化
(normalize_*_name)・読み取り(*_master_rows/read_*_names)・書き込み補助
など、リクエスト処理(Flask)に
依存しないデータアクセスをここへ集める。CRUDのルート受付は
backend/routes/masters.py が持つ。

設備マスタ/オペレータマスタ(+作業可能設備)/スプール種別/内径種別/機器マスタ/
アクセス権限/選択履歴/クエリ結合を提供する（一覧の見せ方とフィルタは Rust の`list_read.rs`・§9.780）。すべてdb/master.sqlite3に保存し、
テーブルが無ければ初回アクセス時に自動作成する。
"""
import json

from ..db_access import (add_missing_columns, connect, ensure_audit_columns,
                         path_config_rows, set_path_config, tables, cols, qi)
from ..quiet import quiet
# 設備名の表記ゆれ吸収は backend/textnorm.py が持つ（§9.329）。db_access も
# 頭からこれを読むので、ここから再公開して既存の呼び出しを保つ。
from ..textnorm import normalize_equipment_name  # noqa: F401 再公開（§9.329）

EQUIPMENT_MASTER_TABLE='設備マスタ'
MAX_STRIPS_COLUMN='最大条数'
# 設備が扱う材料の形(§9.85)。コイル(巻いたまま)か板(切板)かで、現場の
# 段取りも測り方も変わるため、設備の属性として持つ。
# **空欄('')は「未設定」**で、既存の登録をそのまま動かすための状態
# (他マスタと同じ互換ポリシー。値を入れ直させない)。
EQUIPMENT_KIND_COLUMN='区分'
EQUIPMENT_KINDS=('コイル','板')

def normalize_equipment_kind(value):
 """入力を保存値へ。選択肢に無いものは未設定('')として扱う。"""
 s=str(value or '').strip()
 return s if s in EQUIPMENT_KINDS else ''

# ---------------------------------------------------------------------------
# 作業スケジュールの運用モード（§9.588、利用者の指示「運用のモードを現状が『通常モード』だとすると
# 『厳密モード』というものを作り、ロットの開始を作業スケジュール一覧の一番上のロットからしか
# できないようにする」）。**設備ごと**——ラインごとに運用の仕方が違ってよい（全部を厳密にしたければ
# 全部の設備で選ぶ）。保存値は鍵（'strict'）で、**空欄＝通常**（既存の設備は今までどおり動く）。
# 語彙と説明はサーバーが答える（§9.163・画面へ書き写さない）。
# ---------------------------------------------------------------------------
RUN_MODE_COLUMN='運用モード'
RUN_MODE_NORMAL='normal'
RUN_MODE_STRICT='strict'
# 札の一言は**短く**（設備マスタの窓の札・長いと見切れる）。くわしい説明は欄の`more`（`master-defs.js`）。
RUN_MODES=(
 (RUN_MODE_NORMAL,'通常','どのロットからでも開始できます'),
 (RUN_MODE_STRICT,'厳密','一番上のロットからだけ開始します'),
)
RUN_MODE_KEYS=tuple(k for k,_l,_n in RUN_MODES)

def normalize_run_mode(value):
 """入力を保存値へ。鍵・呼び名のどちらでも受け、知らないもの・空は通常（保存は空）。"""
 s=str(value or '').strip()
 for k,l,_n in RUN_MODES:
  if s in (k,l):return '' if k==RUN_MODE_NORMAL else k
 return ''

def _read_equipment_value(c,equipment,column,normalize,default,what):
 """設備名から1列の値を引く（**読み方はここ1箇所**・§9.588で4本の写しを畳んだ）。
 有効な行の正規化した設備名で突き合わせ、`normalize`を通す。表・列が無い・読めなければ`default`。
 読み取り専用接続でも使う。"""
 name=normalize_equipment_name(equipment)
 if not name or EQUIPMENT_MASTER_TABLE not in tables(c):return default
 try:
  if column not in set(cols(c,EQUIPMENT_MASTER_TABLE)):return default
  cur=c.cursor()
  cur.execute(f'SELECT {qi("設備名")},{qi(column)},{qi("有効")} FROM {qi(EQUIPMENT_MASTER_TABLE)}')
  for r in cur.fetchall():
   active=True if r[2] is None else bool(r[2])
   if active and normalize_equipment_name(r[0])==name:return normalize(r[1])
 except Exception as _e:quiet(f'列を読めない（{what}）',_e)
 return default

def write_equipment_run_mode(c,equipment,mode,user_id):
 """この設備の運用モードを書く（§9.592・作業スケジュールから切り替える口）。**書くのは Rust の口**（§9.754）。
 書くのは有効な行の正規化した設備名が一致する行だけ・保存値は`normalize_run_mode()`（空欄＝通常）。設備マスタに無い設備・語彙に無い字は断る（ValueError）。"""
 if mode not in RUN_MODE_KEYS:raise ValueError(f'運用モードは {"・".join(l for _k,l,_n in RUN_MODES)} のどれかを選んでください。')
 out=equipment_door(c,{'op':'run_mode','equipment':str(equipment or ''),'mode':mode,'uid':user_id})
 if out is None:raise RuntimeError('設備マスタの書く口に届きません。')
 return int(out.get('count') or 0)

def read_equipment_run_mode(c,equipment):
 """この設備の運用モード（'normal'／'strict'）。**答えはここ1箇所**——予定の応答・開始の口が同じ答えを見る。"""
 return _read_equipment_value(c,equipment,RUN_MODE_COLUMN,lambda v:normalize_run_mode(v) or RUN_MODE_NORMAL,
                              RUN_MODE_NORMAL,'運用モードは通常として扱う')
# 測定データの構造上の上限。測定値の配列も画面の条ストリップ(20行×2列)も40条で
# 組んであるため、設備ごとの設定はこれを超えられない。
STRIP_LIMIT=40
# 設備マスタに登録が無い/空の場合の既定。現在の主対象(LS4)が40条まで割れるため。
DEFAULT_MAX_STRIPS=40

def clamp_max_strips(value):
 """設備マスタの値を実際に使える条数へ丸める。未設定・不正値は既定。"""
 try:n=int(str(value).strip())
 except Exception as _e:quiet('数として読めない（既定で続ける）',_e);return DEFAULT_MAX_STRIPS
 if n<1:return DEFAULT_MAX_STRIPS
 return min(n,STRIP_LIMIT)

# 1ロットあたりの標準時間(分)。§9.114。
# **実績が1件も無いときの保険**で、実績から作る換算係数モデル
# (backend/load_factor.py)が組めるようになったらそちらが優先される。
# 空欄('')は「未設定」——他マスタと同じ互換ポリシーで、入れ直させない。
STANDARD_MINUTES_COLUMN='標準時間分'
# 上限は現実的な1作業の長さ。**入力ミスの歯止め**で、これを超える値を
# 入れるとタイムラインが何日も先まで伸びて読めなくなる(丸1日=1440分)。
STANDARD_MINUTES_MAX=1440.0

# ---------------------------------------------------------------------------
# 最大ライン速度（§9.231 ①、利用者の指示「設備マスタに最大ライン速度を追加」）
# ---------------------------------------------------------------------------
# **単位はm/min**。空欄＝未設定で、未設定を「0」と読まないこと（§9.114の
# 「空欄は未設定であって0ではない」と同じ）——0m/minのラインは無いので、
# 0を受け入れると「速度の上限0」という押しても何も入らない設定が作れる。
MAX_LINE_SPEED_COLUMN='最大ライン速度'
MAX_LINE_SPEED_MAX=100000.0

# ---------------------------------------------------------------------------
# 使える機能（§9.302、利用者の指示「設備マスタの有効・無効機能を実装して
# ください。有効無効の範囲については機能別に分けて変更できるようにしたい」）
# ---------------------------------------------------------------------------
# これまでの`[有効]`は**全部か無か**だった（マスタ画面の「削除」が0を書く）。
# ところが現場でいちばん多いのは「もうこのラインでは測らないし予定も組まない
# が、**過去のデータは見たいし帳票も刷りたい**」——全部か無かでは表せない。
#
# **保存するのは「使わない機能」のほう**（`[無効機能]`。カンマ区切り）。
# 空欄＝すべて使える、が既定になるので:
#  ・**触っていない現場は1つも変わらない**（§9.132）
#  ・**あとで機能を1つ足しても、既存の設備で黙って無効にならない**
#    （「使う機能」を保存する形だと、足した機能が全設備で最初から無効になる）
#
# `[有効]=0`（マスタ画面の「削除」）は**今までどおり全部無効**。機能別は
# その上に乗る2段目で、置き換えではない。
EQUIPMENT_DISABLED_COLUMN='無効機能'
# **並びは決める順**（測る → 予定を組む → 見る・刷る）。綴りは保存値なので
# 変えないこと（変えると保存済みの設定が「知らない機能」になる・§9.204）。
EQUIPMENT_FEATURES=(
 ('measure','測定','測定画面の「使用設備」に選べます'),
 ('schedule','作業予定','作業スケジュールの設備に出ます'),
 # **記録から出てくる設備は絞らない**——実績データの一覧・データ一覧は
 # 「何が起きたか」の履歴なので、外した設備の記録が読めなくなるのは行き過ぎ
 # （§9.15。隠すと直す手立てまで消える）。ここで絞るのは
 # 「これから紙の配置を作る設備」の候補だけ。
 ('report','帳票','帳票の配置を編集する設備の候補に出ます'),
)
EQUIPMENT_FEATURE_KEYS=tuple(k for k,_l,_n in EQUIPMENT_FEATURES)
# 外したら何が起き、何が残るか（§9.542 効き先の図）。**語彙と同じくサーバーが答える**
# ——画面へ書き写すと、機能を1つ足したときに直す場所が2つになる（§9.163）。
# 「残るもの」は設備マスタの説明（`使える機能`の more）と同じ約束を言う。
EQUIPMENT_FEATURE_EFFECTS={
 'measure':('測定画面の「使用設備」に選べなくなります','これまでの測定データ・測定実績は読めます'),
 'schedule':('作業スケジュールの設備に出なくなります','これまでの作業予定は消えません'),
 'report':('帳票の配置を編集する設備の候補から外れます','記録のある設備は候補に残ります'),
}


def normalize_equipment_features(value):
 """入力を保存値（**使わない機能**のカンマ区切り）へ。

 受けるのは「使わない機能の並び」（リストでもカンマ区切りでも）。
 **知らない綴りは捨てる**——保存値が語彙から外れると、画面のチェックに
 現れないまま効き続ける（押しても外せない設定になる）。
 全部を無効にするのは**許す**——「この設備はもうどこにも出さない」は
 現場が選べてよい（そのことは画面が文字で書く・§4）。
 """
 if value is None:return ''
 if isinstance(value,(list,tuple,set)):items=list(value)
 else:items=str(value).replace('、',',').split(',')
 out=[]
 for x in items:
  k=str(x or '').strip()
  if k in EQUIPMENT_FEATURE_KEYS and k not in out:out.append(k)
 return ','.join(k for k in EQUIPMENT_FEATURE_KEYS if k in out)


def equipment_disabled_features(value):
 """保存値 → 無効な機能の集合。"""
 return set(normalize_equipment_features(value).split(',')) - {''}


def equipment_allows(disabled_value,feature):
 """この設備をその機能で使ってよいか。**判定はここ1箇所**（§9.163）
 ——画面もルートもこの答えを見るだけで、綴りから自分で判断しない。

 `feature`が空（＝機能を指定しない問い合わせ）は**常に真**——設備マスタの
 編集画面や、名前の綴り寄せ・改名の追跡は「使えるかどうか」とは別の話で、
 ここで絞ると**無効にした設備のロールや過去の設定が引けなくなる**。
 """
 f=str(feature or '').strip()
 if not f:return True
 if f not in EQUIPMENT_FEATURE_KEYS:return True   # 知らない機能では絞らない
 return f not in equipment_disabled_features(disabled_value)


# ---------------------------------------------------------------------------
# 設備ごとに使う「入力内容」（§9.392、利用者の指示「測定画面の入力内容を、
# 設備ごとに使う使わないと切り替えられるようにしてください」）
# ---------------------------------------------------------------------------
# **保存するのは「使わない入力内容」のほう**（`[無効入力内容]`。カンマ区切り）。
# `[無効機能]`（§9.302）と同じ作法で、空欄＝すべて使える。
#  ・**触っていない現場は1つも変わらない**
#  ・**あとで入力内容を1つ足しても、既存の設備で黙って無効にならない**
#
# 語彙は**画面の`WL.measureItem.ALL`と同じ綴り・同じ並び**。ここが保存値
# なので、綴りを変えないこと（変えると保存済みの設定が「知らない項目」に
# なる・§9.204）。
MEASURE_ITEM_DISABLED_COLUMN='無効入力内容'
# (綴り, 札の字, 添え書き)。並びは測定画面の一覧と同じ（決める順ではなく
# **画面と同じ順**——マスタで並べ替えると、どれを外したのか探すことになる）。
MEASURE_ITEMS=(
 ('全長','全長','母材（コイル1本ごと）の手入力。手計算・MIN/MAX・前後オフ'),
 ('寸法・外観','寸法・外観','製品（丈ごと）の手入力。長さ・肉厚・外観・巻ズレ・エッジ形状・備考'),
 # 板厚と板幅は1つの項目（§9.607・利用者の選択「A の表＋F の振り分け」）。表は上下2段、測定器が値を振り分ける。
 ('板厚・板幅','板厚・板幅','板厚は丈位置ごとに3点（OS・CL・DS）、板幅は条ごと。マイクロメータ→板厚・ノギス→板幅'),
 ('ラテラルボー','ラテラルボー','条ごと'),
 ('バリ','バリ','条ごと'),
 ('テレスコープ','テレスコープ','条ごと'),
 ('巻ずれ','巻ずれ','条ごと'),
 ('フラットネス','フラットネス','条ごと（〇/△/×）'),
)
MEASURE_ITEM_KEYS=tuple(k for k,_l,_n in MEASURE_ITEMS)
# 入力内容を外したら何が起き、何が残るか（§9.542）。どの項目も同じなので1組。
# 伏せない約束は§9.392（測定画面）・§9.395（紙）。
# 入力内容が効くのは、この機能を使う設備だけ（測定を外した設備では入力内容は効かない）。
MEASURE_ITEM_FEATURE='measure'
MEASURE_ITEM_EFFECT=('測定画面の入力内容に出ず、残り件数にも数えません。帳票の紙からも落ちます',
                     '値を入れてある項目は伏せません（測定画面にも紙にも出ます）')
# 旧綴り → いまの保存値（§9.396）。画面側の`WL.measureItem.LEGACY_*`と**同じ対応**を
# サーバーも持つ——設備マスタの`無効入力内容`に旧綴りで保存された行は、読み替えないと
# **黙って捨てられる**（`normalize_measure_items`は知らない綴りを落とすため）。
# その結果「外してあったはずの項目が復活する」という、遠い壊れ方をする。
MEASURE_ITEM_ALIASES={
 '母材':'全長','母材/丈毎':'全長','母材・揃い/肉厚/長さ':'全長',
 '丈毎':'寸法・外観','揃い/肉厚/長さ':'寸法・外観',
 '板厚/板幅':'板厚・板幅',
}
# 1つへまとめた項目と、前の版で別々だった綴り（§9.607）。前の版の保存値は**部分が全部外してあったときだけ**
# まとめた項目を外す——板厚だけ外していた設備で、板幅まで消さない（伏せる側へ倒さない・§9.392 と同じ向き）。
MEASURE_ITEM_MERGED={'板厚・板幅':('板厚','板幅')}


def normalize_measure_items(value):
 """入力を保存値（**使わない入力内容**のカンマ区切り）へ。

 **知らない綴りは捨てる**（`normalize_equipment_features`と同じ理由）。
 **全部を外すのは許さない**のはここではなく呼び出し側の役目——この関数は
 「保存できる形へ直す」だけで、断りの文はルートが出す（§9.324 の`api_guard`と
 同じ分担）。
 """
 if value is None:return ''
 if isinstance(value,(list,tuple,set)):items=list(value)
 else:items=str(value).replace('、',',').split(',')
 out=[]
 names={str(x or '').strip() for x in items}
 for x in items:
  k=str(x or '').strip()
  k=MEASURE_ITEM_ALIASES.get(k,k)
  if k in MEASURE_ITEM_KEYS and k not in out:out.append(k)
 for merged,parts in MEASURE_ITEM_MERGED.items():
  if merged not in out and all(p in names for p in parts):out.append(merged)
 return ','.join(k for k in MEASURE_ITEM_KEYS if k in out)


def equipment_disabled_measure_items(value):
 """保存値 → 使わない入力内容の集合。"""
 return set(normalize_measure_items(value).split(',')) - {''}


def read_equipment_measure_items_off(c,equipment):
 """設備名から「使わない入力内容」を引く。**読み取り専用接続でも使う**
    （測定画面の`/api/measurement/context`が呼ぶ）。
    列が無い・読めないときは**空**（＝すべて使える）を返す——伏せる側へ
    倒すと、設定していない現場で項目が消える。
 """
 name=normalize_equipment_name(equipment)
 if not name or EQUIPMENT_MASTER_TABLE not in tables(c):return []
 try:
  if MEASURE_ITEM_DISABLED_COLUMN not in set(cols(c,EQUIPMENT_MASTER_TABLE)):return []
  cur=c.cursor()
  cur.execute(f'SELECT {qi("設備名")},{qi(MEASURE_ITEM_DISABLED_COLUMN)},{qi("有効")} '
              f'FROM {qi(EQUIPMENT_MASTER_TABLE)}')
  for r in cur.fetchall():
   active=True if r[2] is None else bool(r[2])
   if active and normalize_equipment_name(r[0])==name:
    return [k for k in MEASURE_ITEM_KEYS if k in equipment_disabled_measure_items(r[1])]
 except Exception as _e:quiet('列を読めない（入力内容はすべて使えるものとして扱う）',_e)
 return []


def normalize_max_line_speed(value):
 """入力を保存値へ。空欄・数にならないもの・0以下はNone(=未設定)。"""
 s=str(value if value is not None else '').strip()
 if not s:return None
 try:n=float(s)
 except Exception as _e:quiet('数として読めない（既定で続ける）',_e);return None
 if not (n>0):return None
 return round(min(n,MAX_LINE_SPEED_MAX),1)

def read_equipment_max_line_speed(c,equipment):
 """設備名から最大ライン速度(m/min)を引く。未設定・不正ならNone。
 読み取り専用接続でも使う(テーブル・列が無ければNone)。"""
 return _read_equipment_value(c,equipment,MAX_LINE_SPEED_COLUMN,normalize_max_line_speed,None,'最大ライン速度は無いものとして扱う')

def normalize_standard_minutes(value):
 """入力を保存値へ。空欄・数にならないもの・0以下はNone(=未設定)。
 **0を「0分」として保存しない**——0分の作業は無いので、入力ミス
 (空欄のつもりで0)を仕様として受け入れると予定が全部同時刻に潰れる。"""
 s=str(value if value is not None else '').strip()
 if not s:return None
 try:n=float(s)
 except Exception as _e:quiet('数として読めない（既定で続ける）',_e);return None
 if not (n>0):return None
 return round(min(n,STANDARD_MINUTES_MAX),1)

def read_equipment_standard_minutes(c,equipment):
 """設備名から1ロットあたりの標準時間(分)を引く。未設定・不正ならNone。
 読み取り専用接続でも使う(テーブル・列が無ければNone)。"""
 return _read_equipment_value(c,equipment,STANDARD_MINUTES_COLUMN,normalize_standard_minutes,None,'標準時間は無いものとして扱う')

def core_door(c,route,body,what):
 """Rust の書く口（`POST /__core/…`）を呼ぶ。開いている接続のファイルを`path`で渡す（デモの仮のマスタ・試験の一時の表も同じ道）。
 届かない・断られたときは`None`（呼び手は読めるぶんだけ読む）。口が理由を言って断ったときは ValueError。"""
 import json
 from .. import core_call
 try:
  row=c.execute('PRAGMA database_list').fetchone()
  path=str(row[2]) if row and row[2] else ''
 except Exception as e:
  quiet('接続のファイルを調べられない（口には既定のマスタを渡す）',e);path=''
 if path:body=dict(body,path=path)
 try:
  status,_h,raw=core_call.call('POST',route,body=json.dumps(body,ensure_ascii=False).encode('utf-8'),
                               headers={'Content-Type':'application/json'},timeout=60.0)
  out=json.loads(raw.decode('utf-8'))
 except (core_call.CoreUnavailable,ValueError) as e:
  quiet(f'{what}の書く口を呼べない（読めるぶんだけ読む）',e);return None
 if status==200 and isinstance(out,dict) and out.get('ok'):return out
 if isinstance(out,dict) and out.get('error'):raise ValueError(str(out['error']))
 return None

def equipment_door(c,body):
 """設備マスタを書く口（`POST /__core/equipment/op`・書くのは Rust の`equipment_master.rs`の1か所・§9.754）。"""
 return core_door(c,'/__core/equipment/op',body,'設備マスタ')

def ensure_equipment_master_table(c):
 """設備マスタの表を用意する。**作るのは Rust の口**（読む側はここから呼ぶだけ・口に届かなければ在るものだけ読む）。作ったときだけ True。"""
 out=equipment_door(c,{'op':'ensure'})
 return bool(out and out.get('created'))

def read_equipment_max_strips(c,equipment):
 """設備名から最大条数を引く。読み取り専用接続でも使う(テーブルが無ければ既定)。"""
 return _read_equipment_value(c,equipment,MAX_STRIPS_COLUMN,clamp_max_strips,DEFAULT_MAX_STRIPS,'最大条数は既定で扱う')

def read_equipment_kind(c,equipment):
 """設備名から区分(コイル／板)を引く。読み取り専用接続でも使う。

    §9.157: 板丈(製造板丈)の公差は**板の設備でだけ意味を持つ**。コイルは
    巻いたままなので丈が決まらない。判定できないときは`''`(未設定)を返し、
    **画面側は未設定を「板」と決め付けない**——出どころの分からない公差を
    出すより、出さないほうがよい。
 """
 return _read_equipment_value(c,equipment,EQUIPMENT_KIND_COLUMN,normalize_equipment_kind,'','設備区分は空として扱う')

def equipment_master_rows(c,feature=None):
 """有効な設備の行。**`feature`を渡すのは「人に選ばせる候補」を作るときだけ**
 （§9.302）——名前の綴り寄せ・改名の追跡・存在確認では渡さないこと。
 絞ると、その機能を切った設備のロールや過去の設定が引けなくなる。

 戻り値の末尾に`[無効機能]`・`[無効入力内容]`・`[運用モード]`が付く（既存の添字は1つも
 動かさない。§9.392・§9.588で1つずつ足した）。"""
 ensure_equipment_master_table(c)
 if EQUIPMENT_MASTER_TABLE not in tables(c):return []   # 表を作るのは Rust の口（届かなければ無いものとして読む・§9.754）
 cur=c.cursor()
 # 全行取得後にPython側で有効判定する。
 cur.execute('SELECT [設備ID],[設備名],[表示順],[有効],[更新日時],[更新者ID],[最大条数],[区分],[標準時間分],'
             '[最大ライン速度],[無効機能],[無効入力内容],[運用モード] FROM [設備マスタ] ORDER BY [表示順],[設備名]')
 rows=[]
 for r in cur.fetchall():
  active=True if r[3] is None else bool(r[3])
  if not (active and str(r[1] or '').strip()):continue
  # **`[有効]=0`は今までどおり全部無効**。機能別はその上に乗る2段目。
  if not equipment_allows(r[10] if len(r)>10 else '',feature):continue
  rows.append(r)
 return rows

# ========================================================================
# ---------------------------------------------------------------------------
# 移行が済んでいて、**アプリがもう読まない**表（§9.255 ①、利用者の報告）
# ---------------------------------------------------------------------------
# 「移行済みデータをすべて消したはずが、復活しました。
#   旧マスタは無ければ表示しない形にしたいです」
#
# 中身は§9.221 ③で`操業データ選択肢マスタ`へ、勤務形態は`勤務体系＋勤務区分`へ
# 移した。**それでも`ensure_*_table()`が「無ければ作る」ままだった**ので、
# 測定画面を1回開くだけで7つとも作り直され、マスタ管理の「移行済み」に
# 空の表が並び直していた（＝消せないマスタ）。
#
# **無ければ作らない。** 在るときだけ監査列をそろえて読む（移行前の中身を
# 見返すためだけに残す、という約束はそのまま）。消えていれば
# `/api/master-table/catalog`は実在する表しか返さないので、画面からも消える。
# **一覧はここ1箇所**——`desktop/core/src/master_tables.rs`の`RETIRED`（説明文）
# と食い違わないことを`tests/test_rawmaster.py`が機械で見る（§9.163）。
RETIRED_TABLES = ('オペレータマスタ', 'オペレータ設備マスタ', '機器マスタ',
                  'スプール種別マスタ', '内径種別マスタ', 'バリ揃えマスタ',
                  'コイル止めマスタ', '勤務形態マスタ')


def retired_table_present(c, table):
 """移行済みの表が**いま在るか**。無ければ作らない（§9.255 ①）。

 在るときだけ監査列をそろえる——移行前の中身を見返す経路（マスタ管理の
 「移行済み」）はそのまま動く。**ここを「無ければ作る」に戻さないこと。"""
 if table not in tables(c):
  return False
 ensure_audit_columns(c, table)
 return True


# オペレータマスタ（一般的なオートナンバー方式）
#  - 主キーは COUNTER（オートナンバー）で人手管理不要。
#  - 有効フラグ・表示順・登録/更新日時を持ち、論理削除で履歴を保持。
#  - 読み取り（measurement_context）もこのマスタから行う。
# ========================================================================
OPERATOR_MASTER_TABLE='オペレータマスタ'
def ensure_operator_master_table(c):
 # **移行済み（§9.221 ③）なので無ければ作らない**（§9.255 ①）。
 retired_table_present(c,OPERATOR_MASTER_TABLE)
 return False

def normalize_operator_name(value):
 import unicodedata
 return unicodedata.normalize('NFKC',str(value or '')).strip().upper()

def ensure_operator_master(path):
 # 書き込み接続でテーブルの存在を保証する。measurement_context の前処理に使う。
 with connect(path,False) as c:
  created=ensure_operator_master_table(c)
 return created

def operator_master_rows(c):
 # **表が無ければ空**（§9.255 ①）。移行済みなので作り直さない。
 if OPERATOR_MASTER_TABLE not in tables(c):return []
 ensure_operator_master_table(c)
 cur=c.cursor()
 # 全行取得後にPython側で有効判定する。
 # ﾖﾐｶﾞﾅは既存の呼び出し元のインデックス([0]〜[5])を壊さないよう末尾へ足す
 # (アクセス権限マスタでスケジュール関連3列を足したときと同じ方針)。
 cur.execute('SELECT [オペレータID],[氏名],[表示順],[有効],[更新日時],[更新者ID],[ﾖﾐｶﾞﾅ] FROM [オペレータマスタ] ORDER BY [表示順],[氏名]')
 rows=[]
 for r in cur.fetchall():
  active=True if r[3] is None else bool(r[3])
  if active and str(r[1] or '').strip():rows.append(r)
 return rows

# ------------------------------------------------------------------------
# オペレータ設備マスタ（オペレータ×設備の中間テーブル、多対多）
#  - 設備マスタと同じ表記ゆれ吸収(normalize_equipment_name)で名称突合する。
#  - あるオペレータの割当が0件＝「制限なし（全設備で表示）」として扱う。
#    既存オペレータを不用意に画面から消さないための互換ポリシー。
# ------------------------------------------------------------------------
OPERATOR_EQUIPMENT_TABLE='オペレータ設備マスタ'
def ensure_operator_equipment_table(c):
 # **移行済み（§9.221 ③）なので無ければ作らない**（§9.255 ①）。
 retired_table_present(c,OPERATOR_EQUIPMENT_TABLE)
 return False

def operator_equipment_map(c):
 # {オペレータID: [設備名, ...]} を返す。**表が無ければ空**（§9.255 ①）
 # ——移行済みなので、消えていれば「割当は無い」でよい。
 if OPERATOR_EQUIPMENT_TABLE not in tables(c):return {}
 ensure_operator_equipment_table(c)
 cur=c.cursor();cur.execute('SELECT [オペレータID],[設備名] FROM [オペレータ設備マスタ] ORDER BY [設備名]')
 out={}
 for oid,name in cur.fetchall():
  nm=str(name or '').strip()
  if not nm:continue
  out.setdefault(oid,[]).append(nm)
 return out

def ensure_operator_equipment(path):
 # 書き込み接続でテーブルの存在を保証する。measurement_context の前処理に使う。
 with connect(path,False) as c:
  created=ensure_operator_equipment_table(c)
 return created

# 設備名の改名連動（設備名を字で持つ内部マスタの書き換え）は Rust の`equipment_master.rs`の`rename_references()`が持つ（§9.754）。

def read_operator_names(c,equipment=None):
 # 読み取り専用接続から、有効なオペレータ氏名を表示順で取得する。
 # equipment指定時は、割当設備を持つオペレータをその設備でフィルタする。
 # 割当が1件もないオペレータは「制限なし」として常に含める（互換ポリシー）。
 if OPERATOR_MASTER_TABLE not in tables(c):return []
 cur=c.cursor();cur.execute('SELECT [オペレータID],[氏名],[表示順],[有効] FROM [オペレータマスタ] ORDER BY [表示順],[氏名]')
 rows=cur.fetchall()
 target=normalize_equipment_name(equipment) if equipment else ''
 eqmap=operator_equipment_map(c) if (target and OPERATOR_EQUIPMENT_TABLE in tables(c)) else {}
 out=[];seen=set()
 for oid,nm,order,active in rows:
  active=True if active is None else bool(active);nm=str(nm or '').strip()
  if not active or not nm:continue
  if target:
   assigned=eqmap.get(oid) or []
   if assigned and not any(normalize_equipment_name(a)==target for a in assigned):continue
  if nm.casefold() not in seen:seen.add(nm.casefold());out.append(nm)
 return out

# ========================================================================
# スプール種別マスタ（一般的なオートナンバー方式）
#  - 主キーは COUNTER（オートナンバー）で人手管理不要。
#  - 有効フラグ・表示順・登録/更新日時を持ち、論理削除で履歴を保持。
#  - 読み取り（measurement_context）もこのマスタから行う。
# ========================================================================
SPOOL_MASTER_TABLE='スプール種別マスタ'
def ensure_spool_master_table(c):
 # **移行済み（§9.221 ③）なので無ければ作らない**（§9.255 ①）。
 retired_table_present(c,SPOOL_MASTER_TABLE)
 return False

def normalize_spool_name(value):
 import unicodedata
 return unicodedata.normalize('NFKC',str(value or '')).strip().upper()

def ensure_spool_master(path):
 # 書き込み接続でテーブルの存在を保証する。measurement_context の前処理に使う。
 with connect(path,False) as c:
  created=ensure_spool_master_table(c)
 return created

def spool_master_rows(c):
 # **表が無ければ空**（§9.255 ①）。移行済みなので作り直さない。
 if SPOOL_MASTER_TABLE not in tables(c):return []
 ensure_spool_master_table(c)
 cur=c.cursor()
 # 全行取得後にPython側で有効判定する。
 cur.execute('SELECT [スプールID],[種別名],[表示順],[有効],[更新日時],[更新者ID] FROM [スプール種別マスタ] ORDER BY [表示順],[種別名]')
 rows=[]
 for r in cur.fetchall():
  active=True if r[3] is None else bool(r[3])
  if active and str(r[1] or '').strip():rows.append(r)
 return rows

def read_spool_names(c):
 # 読み取り専用接続から、有効なスプール種別名を表示順で取得する。
 if SPOOL_MASTER_TABLE not in tables(c):return []
 cur=c.cursor();cur.execute('SELECT [種別名],[表示順],[有効] FROM [スプール種別マスタ] ORDER BY [表示順],[種別名]')
 out=[];seen=set()
 for r in cur.fetchall():
  active=True if r[2] is None else bool(r[2]);nm=str(r[0] or '').strip()
  if active and nm and nm.casefold() not in seen:seen.add(nm.casefold());out.append(nm)
 return out

# ========================================================================
# 内径種別マスタ（一般的なオートナンバー方式）
#  - 主キーは COUNTER（オートナンバー）で人手管理不要。
#  - 有効フラグ・表示順・登録/更新日時を持ち、論理削除で履歴を保持。
#  - 読み取り（measurement_context）もこのマスタから行う。
# ========================================================================
INNER_MASTER_TABLE='内径種別マスタ'
def ensure_inner_master_table(c):
 # **移行済み（§9.221 ③）なので無ければ作らない**（§9.255 ①）。
 retired_table_present(c,INNER_MASTER_TABLE)
 return False

def normalize_inner_name(value):
 import unicodedata
 return unicodedata.normalize('NFKC',str(value or '')).strip().upper()

def ensure_inner_master(path):
 # 書き込み接続でテーブルの存在を保証する。measurement_context の前処理に使う。
 with connect(path,False) as c:
  created=ensure_inner_master_table(c)
 return created

def inner_master_rows(c):
 # **表が無ければ空**（§9.255 ①）。移行済みなので作り直さない。
 if INNER_MASTER_TABLE not in tables(c):return []
 ensure_inner_master_table(c)
 cur=c.cursor()
 # 全行取得後にPython側で有効判定する。
 cur.execute('SELECT [内径ID],[内径種別],[表示順],[有効],[更新日時],[更新者ID] FROM [内径種別マスタ] ORDER BY [表示順],[内径種別]')
 rows=[]
 for r in cur.fetchall():
  active=True if r[3] is None else bool(r[3])
  if active and str(r[1] or '').strip():rows.append(r)
 return rows

def read_inner_names(c):
 # 読み取り専用接続から、有効な内径種別を表示順で取得する。
 if INNER_MASTER_TABLE not in tables(c):return []
 cur=c.cursor();cur.execute('SELECT [内径種別],[表示順],[有効] FROM [内径種別マスタ] ORDER BY [表示順],[内径種別]')
 out=[];seen=set()
 for r in cur.fetchall():
  active=True if r[2] is None else bool(r[2]);nm=str(r[0] or '').strip()
  if active and nm and nm.casefold() not in seen:seen.add(nm.casefold());out.append(nm)
 return out

# ========================================================================
# 選択肢だけの単純マスタ（バリ揃え・コイル止め）
#  - 測定画面の「バリ揃え」「コイル止め」は、以前は画面へ直接書かれた固定の
#    選択肢（ラジオ／チェックボックス）だった。他の選択項目（オペレータ・
#    内径・スプール・機器）がすべてマスタから引いているのに、この2つだけ
#    現場で増やせず、見た目も他と揃っていなかったため、同じ作りへ揃える。
#  - 構造はスプール種別マスタ／内径種別マスタと同一（オートナンバー・
#    有効フラグ・表示順・論理削除）。2種類が完全に同じ形なので、写経して
#    片方だけ直る事故を避けるため生成関数でまとめる。
#  - **作成時に既定値を種として入れる**。空のマスタにすると選べる値が無く
#    なり、これまで通りの入力ができなくなるため（画面側にも同じ既定値の
#    フォールバックを持たせて二重に守る）。
# ========================================================================
BURR_MASTER_TABLE='バリ揃えマスタ'
COIL_STOP_MASTER_TABLE='コイル止めマスタ'
BURR_MASTER_SEED=['上バリ揃え','下バリ揃え','指定なし']
COIL_STOP_MASTER_SEED=['内巻両面テープ','指定なし']

def _build_simple_master(table,id_col,name_col,seed):
 """名称+備考だけの単純マスタ一式(ensure_table/ensure/rows/read_names/normalize)を作る。"""
 def ensure_table(c):
  # **移行済み（§9.221 ③）なので無ければ作らない**（§9.255 ①）。
  # 既定の選択肢（`seed`）は`operation_repo.CHOICE_SEEDS`が持つので、
  # まっさらな端末でも選べる値は在る——ここで作り直す理由はもう無い。
  retired_table_present(c,table)
  return False
 def ensure(path):
  with connect(path,False) as c:
   return ensure_table(c)
 def rows(c):
  # **表が無ければ空**（§9.255 ①）。
  if table not in tables(c):return []
  ensure_table(c)
  cur=c.cursor()
  cur.execute(f'SELECT [{id_col}],[{name_col}],[表示順],[有効],[更新日時],[更新者ID] FROM [{table}] ORDER BY [表示順],[{name_col}]')
  out=[]
  for r in cur.fetchall():
   active=True if r[3] is None else bool(r[3])
   if active and str(r[1] or '').strip():out.append(r)
  return out
 def read_names(c):
  # 読み取り専用接続から、有効な名称を表示順で取得する。
  if table not in tables(c):return []
  cur=c.cursor();cur.execute(f'SELECT [{name_col}],[表示順],[有効] FROM [{table}] ORDER BY [表示順],[{name_col}]')
  out=[];seen=set()
  for r in cur.fetchall():
   active=True if r[2] is None else bool(r[2]);nm=str(r[0] or '').strip()
   if active and nm and nm.casefold() not in seen:seen.add(nm.casefold());out.append(nm)
  return out
 def normalize(value):
  import unicodedata
  return unicodedata.normalize('NFKC',str(value or '')).strip().upper()
 return ensure_table,ensure,rows,read_names,normalize

ensure_burr_master_table,ensure_burr_master,burr_master_rows,read_burr_names,normalize_burr_name=\
 _build_simple_master(BURR_MASTER_TABLE,'バリ揃えID','バリ揃え',BURR_MASTER_SEED)
ensure_coil_stop_master_table,ensure_coil_stop_master,coil_stop_master_rows,read_coil_stop_names,normalize_coil_stop_name=\
 _build_simple_master(COIL_STOP_MASTER_TABLE,'コイル止めID','コイル止め',COIL_STOP_MASTER_SEED)

# ========================================================================
# 機器マスタ（一般的なオートナンバー方式）
#  - 主キーは COUNTER（オートナンバー）で人手管理不要。
#  - 測定区分（板厚/板幅 等）を1列で保持し、用途別に読み分ける。
#  - 有効フラグ・表示順・登録/更新日時を持ち、論理削除で履歴を保持。
#  - 読み取り（measurement_context）もこのマスタから行う。
# ========================================================================
DEVICE_MASTER_TABLE='機器マスタ'
def ensure_device_master_table(c):
 # **移行済み（§9.221 ③）なので無ければ作らない**（§9.255 ①）。
 retired_table_present(c,DEVICE_MASTER_TABLE)
 return False

def normalize_device_name(value):
 import unicodedata
 return unicodedata.normalize('NFKC',str(value or '')).strip().upper()

def ensure_device_master(path):
 # 書き込み接続でテーブルの存在を保証する。measurement_context の前処理に使う。
 with connect(path,False) as c:
  created=ensure_device_master_table(c)
 return created

def device_master_rows(c):
 # **表が無ければ空**（§9.255 ①）。移行済みなので作り直さない。
 if DEVICE_MASTER_TABLE not in tables(c):return []
 ensure_device_master_table(c)
 cur=c.cursor()
 # 全行取得後にPython側で有効判定する。
 cur.execute('SELECT [機器ID],[機器名],[測定区分],[表示順],[有効],[更新日時],[更新者ID] FROM [機器マスタ] ORDER BY [測定区分],[表示順],[機器名]')
 rows=[]
 for r in cur.fetchall():
  active=True if r[4] is None else bool(r[4])
  if active and str(r[1] or '').strip():rows.append(r)
 return rows

def read_device_names(c,kind):
 # 読み取り専用接続から、指定測定区分の有効な機器名を表示順で取得する。
 if DEVICE_MASTER_TABLE not in tables(c):return []
 cur=c.cursor();cur.execute('SELECT [機器名],[測定区分],[表示順],[有効] FROM [機器マスタ] ORDER BY [表示順],[機器名]')
 target=normalize_device_name(kind);out=[];seen=set()
 for r in cur.fetchall():
  active=True if r[3] is None else bool(r[3]);nm=str(r[0] or '').strip();kd=normalize_device_name(r[1])
  if not active or not nm:continue
  # 測定区分が一致、または区分が板厚/板幅を含む表記の揺れも許容する。
  if kd==target or (target and target in kd):
   if nm.casefold() not in seen:seen.add(nm.casefold());out.append(nm)
 return out

# ========================================================================
# アクセス権限マスタ（ログインID×PC名の組み合わせで編集可否を管理）
#  - 起動時にこの端末のログインID+PC名で照合し、編集可能/閲覧のみを判定する
#    (backend/access_mode.pyが使う)。該当行が無い場合は「編集可能」を既定と
#    する(複数のPCでローカル運用しており、通常は書き込みが1台に閉じている
#    現状の運用を壊さないため。閲覧専用にしたいPCだけ明示的に登録する)。
#  - キーはログインID＋PC名の組み合わせ(両方完全一致)。ワイルドカード
#    (空欄で「任意」扱い)は現状サポートしない。
# ========================================================================
ACCESS_PERMISSION_TABLE='アクセス権限マスタ'
# スケジュールモード(docs/SCHEDULE_MODE_DESIGN.md §3.2)で追加した3列。
# 既存の ensure_audit_columns と同じ「列が無ければ ALTER TABLE で足す」方式。
_SCHEDULE_PERMISSION_COLUMNS=(('スケジュール可否','INTEGER'),('現場段取り可否','INTEGER'),('現場段取り対象設備','TEXT'))
# ------------------------------------------------------------------------
# 権限区分（§9.272、利用者の指示「アクセス権限マスタに上位概念としてカテゴリ
# 追加し、開発者、メンテナンス者、一般ユーザーの3タイプを作ってください」）
#
# 既存の3つ（編集可否・スケジュール可否・現場段取り可否）が「**何を触れるか**」
# なのに対し、こちらは「**アプリそのものをどこまで管理できるか**」——在席を
# 見る／他の端末を切断する、という運用側の権限。**上位概念**なので、区分だけで
# 判定し、編集可否などとは掛け合わせない（閲覧モードの開発者も切断はできる）。
#
# **既定は一般ユーザー**。登録の無い端末に管理の権限を配らない（触れる範囲が
# 広がる側の既定は安全側へ倒す、という既存の約束と同じ）。編集可否の既定が
# 「可」なのは互換のためで、**そちらへ揃えないこと**。
# ------------------------------------------------------------------------
ROLE_DEVELOPER='開発者'
ROLE_MAINTAINER='メンテナンス者'
ROLE_USER='一般ユーザー'
# 設備作業者（§9.322、利用者の指示「測定の実績登録はできるが、マスタ類は
# 表示せず触れないというのが基本」「1設備1ユーザーをより実現しやすくしたい」）。
# **一般ユーザーより下**——今までの4区分の中でいちばん触れる範囲が狭い。
ROLE_OPERATOR='設備作業者'
# **並びは上位から**（画面の選択欄もこの順で出す）。
ROLES=(ROLE_DEVELOPER,ROLE_MAINTAINER,ROLE_USER,ROLE_OPERATOR)
ROLE_DEFAULT=ROLE_USER
# 上下関係。**「より上位の人しか区分を変えられない」の物差し**（§9.322）で、
# ここ1箇所が答える——ルートにも画面にも書き写さない（写すと「画面では
# 押せるのにサーバーが断る」が作れる）。
ROLE_RANK={ROLE_DEVELOPER:3,ROLE_MAINTAINER:2,ROLE_USER:1,ROLE_OPERATOR:0}
_ROLE_COLUMNS=(('権限区分','TEXT'),('マスタ編集','TEXT'))

def normalize_role(value):
 """保存値 -> 4つのどれか。知らない綴り・空欄は既定（一般ユーザー）。"""
 v=str(value or '').strip()
 return v if v in ROLES else ROLE_DEFAULT

def role_rank(value):
 """区分の上下。大きいほど上位。"""
 return ROLE_RANK.get(normalize_role(value),0)

# ------------------------------------------------------------------------
# マスタ編集（§9.322、利用者の指示「アクセス権限マスタの管理カテゴリに
# 『マスタ編集』を追加してください、非表示・閲覧のみ・部分的編集可・編集可の
# パターンが欲しいです」）
#
# 「何を触れるか」の3つ（編集可否・スケジュール可否・現場段取り可否）が
# **どのドメインへ書けるか**を決めるのに対し、こちらは**マスタ管理という
# 画面そのものをどこまで開くか**を決める。段は4つで、下から順に:
#   非表示     … マスタ管理の入口を出さない（画面へ辿り着けない）
#   閲覧のみ   … 開いて読めるが、1件も書けない
#   部分的編集可 … 現場のマスタ（測定・帳票・設備・スケジュールの設定）だけ書ける
#   編集可     … すべて書ける（今までと同じ）
#
# **既定は「編集可」**（§9.132）——登録の無い端末・この列を持たない既存の行の
# 見え方を1つも変えない。権限区分の既定（一般ユーザー）が安全側なのとは
# 理由が違う: あちらは「新しく配る管理の権限」、こちらは「現場が今使っている
# マスタ管理」で、絞ると触っていない端末の画面が黙って減る。
#
# **ただし区分の上限（キャップ）で頭打ちにする**（利用者の指示「権限区分以上の
# 権限は付与できないようにしてください」）。設備作業者だけが「非表示」に
# 張り付き、残る3区分は今までどおり「編集可」まで許す——一般ユーザーを絞ると、
# 登録の無い端末（＝既定で一般ユーザー）がマスタ管理を失い、しかも
# **アクセス権限マスタごと触れなくなって誰も直せない**（締め出し）。
# ------------------------------------------------------------------------
MASTER_EDIT_HIDDEN='非表示'
MASTER_EDIT_VIEW='閲覧のみ'
MASTER_EDIT_PARTIAL='部分的編集可'
MASTER_EDIT_FULL='編集可'
MASTER_EDIT_LEVELS=(MASTER_EDIT_HIDDEN,MASTER_EDIT_VIEW,MASTER_EDIT_PARTIAL,MASTER_EDIT_FULL)
MASTER_EDIT_RANK={MASTER_EDIT_HIDDEN:0,MASTER_EDIT_VIEW:1,MASTER_EDIT_PARTIAL:2,MASTER_EDIT_FULL:3}
MASTER_EDIT_DEFAULT=MASTER_EDIT_FULL
ROLE_MASTER_EDIT_CAP={ROLE_DEVELOPER:MASTER_EDIT_FULL,
                      ROLE_MAINTAINER:MASTER_EDIT_FULL,
                      ROLE_USER:MASTER_EDIT_FULL,
                      ROLE_OPERATOR:MASTER_EDIT_HIDDEN}

def normalize_master_edit(value):
 """保存値 -> 4段のどれか。知らない綴り・空欄は既定（編集可）。"""
 v=str(value or '').strip()
 return v if v in MASTER_EDIT_LEVELS else MASTER_EDIT_DEFAULT

def master_edit_rank(value):
 return MASTER_EDIT_RANK.get(normalize_master_edit(value),0)

def master_edit_cap(role):
 """その区分に**付与できる上限**。画面の選択欄もこれで絞る。"""
 return ROLE_MASTER_EDIT_CAP.get(normalize_role(role),MASTER_EDIT_HIDDEN)

def master_edit_options(role):
 """その区分で選べる段（上限まで）。**画面へ写さないための窓口**。"""
 top=master_edit_rank(master_edit_cap(role))
 return [lv for lv in MASTER_EDIT_LEVELS if MASTER_EDIT_RANK[lv]<=top]

def master_edit_effective(role,stored):
 """保存値に区分の上限を掛けた**実際に効く段**。

 保存値のほうが上でも上限で頭打ちにする——区分を下げただけで、前に
 与えてあった段が黙って効き続けることが無いようにする。"""
 want=normalize_master_edit(stored)
 cap=master_edit_cap(role)
 return want if MASTER_EDIT_RANK[want]<=MASTER_EDIT_RANK[cap] else cap

# マスタの区別。**管理のマスタ**＝アプリそのものの動きを決めるもの（権限・
# 置き場・接続・後片付け・生データ）で、`部分的編集可`では書けない。
# 綴りは画面のタブのキー（`MASTER_DEFS`の`key`）。**ここが正**で、画面は
# `/api/access-mode`の`adminMasters`を読むだけ（§9.163）。
# **書き込みがこの段に載っているタブだけを並べる**——`presence`（接続状況）と
# `importBackup`（データ引継ぎ）は書き先が別のBlueprint（`presence`／
# `measurement`）で、段では1つも止まらない。並べると画面の帯が
# 「読み取り専用」と名乗るのに実際は切断も引き継ぎもできる＝**合図が嘘をつく**
# （§CLAUDE 6）。接続状況は区分そのもの（`role_can('presence:view')`）が答える。
ADMIN_MASTER_KEYS=('accessPermission','pathConfig','dataSource','queryJoin',
                   'cleanup','rawTable')

def master_scope_of(key):
 """タブのキー -> 'admin'（管理のマスタ）/ 'field'（現場のマスタ）。"""
 return 'admin' if str(key or '').strip() in ADMIN_MASTER_KEYS else 'field'

def master_edit_can(level,action,scope='field'):
 """この段で何ができるか。**ここ1箇所が答える**（§9.163）。

   'open'  … マスタ管理の画面を開く（入口を出す）
   'write' … その`scope`のマスタへ書く
 """
 lv=normalize_master_edit(level)
 if action=='open':
  return lv!=MASTER_EDIT_HIDDEN
 if action=='write':
  if lv==MASTER_EDIT_FULL:return True
  if lv==MASTER_EDIT_PARTIAL:return str(scope or 'field')!='admin'
  return False
 return False

def master_edit_capabilities(role,stored):
 """画面へ渡す「できること」。判定を画面へ書き写さないための窓口。"""
 lv=master_edit_effective(role,stored)
 return {'masterEdit':lv,
         'masterEditStored':normalize_master_edit(stored),
         'masterEditCap':master_edit_cap(role),
         'canOpenMaster':master_edit_can(lv,'open'),
         'canEditFieldMaster':master_edit_can(lv,'write','field'),
         'canEditAdminMaster':master_edit_can(lv,'write','admin'),
         'adminMasters':list(ADMIN_MASTER_KEYS)}

# ------------------------------------------------------------------------
# 表示列の編集（§9.512、利用者の指示「表示列の編集権限もマスタのアクセス権限の
# ところに管理できる内容として組み込んでください」）
#
# 一覧・作業スケジュールの**列の見せ方**（並び・幅・出す/出さない・名前・書式・
# 式・揃え）を誰が変えられるか。段は3つで、下から順に:
#   変更不可     … 列の見せ方を保存しない（見るだけ。幅を引いても保存されない）
#   自分の分だけ … 自分だけの見せ方（§9.259）は変えられる。みんなの分は変えない
#                  ——みんなと同じを見ているときに触ると、自分だけへ切り替えてから保存する
#   編集可       … みんなと同じの見せ方も変えられる（今までと同じ）
#
# **既定は「編集可」**（§9.132）——この列を持たない既存の行・登録の無い端末の
# 動きを1つも変えない。マスタ編集（上）とは**別の軸**: あちらはマスタ管理の
# 画面、こちらは一覧の画面の「見せ方」で、マスタ編集の段は見せ方に掛からない
# （`MASTER_EDIT_EXEMPT_ENDPOINTS`）。見せ方を絞る口はこの1列だけ。
# ------------------------------------------------------------------------
COLUMN_EDIT_NONE='変更不可'
COLUMN_EDIT_SELF='自分の分だけ'
COLUMN_EDIT_FULL='編集可'
COLUMN_EDIT_LEVELS=(COLUMN_EDIT_NONE,COLUMN_EDIT_SELF,COLUMN_EDIT_FULL)
COLUMN_EDIT_DEFAULT=COLUMN_EDIT_FULL
_COLUMN_EDIT_COLUMNS=(('表示列編集','TEXT'),)

def normalize_column_edit(value):
 """保存値 -> 3段のどれか。知らない綴り・空欄は既定（編集可）。"""
 v=str(value or '').strip()
 return v if v in COLUMN_EDIT_LEVELS else COLUMN_EDIT_DEFAULT

def column_edit_can(level,action):
 """この段で何ができるか。**ここ1箇所が答える**（§9.163）。

   'own'    … 自分だけの見せ方を保存する・みんなと同じ⇄自分だけを切り替える
   'common' … みんなと同じの見せ方を保存する
 """
 lv=normalize_column_edit(level)
 if action=='own':return lv in (COLUMN_EDIT_SELF,COLUMN_EDIT_FULL)
 if action=='common':return lv==COLUMN_EDIT_FULL
 return False

def column_edit_capabilities(level):
 """画面へ渡す「できること」。判定を画面へ書き写さないための窓口。"""
 lv=normalize_column_edit(level)
 return {'columnEdit':lv,
         'canEditOwnColumns':column_edit_can(lv,'own'),
         'canEditCommonColumns':column_edit_can(lv,'common')}

# 段が掛からない対象。`report:<設備>`は**帳票の紙の配置**（§9.174）で、同じ
# 列レイアウトマスタに住んでいるが「表示列」ではない（帳票ブロック・帳票
# レイアウトマスタと組で決めるもの）。住まいが同じだけで絞ると、帳票を
# 直す人が表示列の段で止まる。
COLUMN_EDIT_EXEMPT_PREFIXES=('report:',)

def column_edit_applies(target):
 """その対象に「表示列の編集」の段が掛かるか。"""
 return not str(target or '').startswith(COLUMN_EDIT_EXEMPT_PREFIXES)

def column_edit_for_target(level,target):
 """その対象で何ができるか（画面の列の設定パネルが読む）。"""
 if not column_edit_applies(target):
  return {'columnEdit':COLUMN_EDIT_FULL,'canEditOwnColumns':True,'canEditCommonColumns':True}
 return column_edit_capabilities(level)

def column_edit_check(level,owner,target=''):
 """列の見せ方を保存してよいか。`owner`は保存先（''＝みんなと同じ）。
    `(ok, reason)`を返す。理由は**次にすること**まで言う。"""
 if target and not column_edit_applies(target):return True,''
 lv=normalize_column_edit(level)
 if not column_edit_can(lv,'own'):
  return False,('この端末の「表示列の編集」は「変更不可」です。列の並び・幅・表示は保存されません。'
                '変更が要る場合は、アクセス権限マスタで「表示列の編集」を上げてもらってください。')
 if not owner and not column_edit_can(lv,'common'):
  return False,('この端末の「表示列の編集」は「自分の分だけ」です。みんなと同じ表示列は変えられません。'
                '列の設定で「自分だけ」に切り替えてから変えてください。')
 return True,''

# 何ができるか。**ここ1箇所が答える**（§9.163）——画面にもルートにも
# 書き写さない。写すと「画面には切断ボタンが出るのにサーバーが断る」が作れる。
#   'presence:view'       … 接続状況を見る
#   'presence:disconnect' … 他の端末を切断する（対象の区分も見る）
#   'presence:forget'     … 使わなくなった端末の接続の記録を消す（§9.513）
#   'role:grant'          … 他の端末の権限区分を変える（対象の区分も見る）
#   'choice:inline-add'   … 測定画面から選択肢マスタへ間接的に登録する
#   'app:release'         … アプリの版を共有の置き場へ置く・配る版を決める（§9.555）
def role_can(role,action,target_role=''):
 r=normalize_role(role)
 if action=='app:release':
  # 全PCの中身が入れ替わる操作。切断・記録の整理と同じ区分（開発者・メンテナンス者）だけに許す。
  return r in (ROLE_DEVELOPER,ROLE_MAINTAINER)
 if action=='demo:use':
  # デモモードに**入る**のは開発者・メンテナンス者だけ（§9.736）。抜けるのは誰でも（通常の運用へ戻すだけ）。
  return r in (ROLE_DEVELOPER,ROLE_MAINTAINER)
 if action=='presence:view':
  # **設備作業者は見られない**（§9.322）——接続状況はマスタ管理の中の
  # 管理のタブで、「マスタ類は表示せず触れない」に含まれる。
  return r!=ROLE_OPERATOR
 if action=='presence:disconnect':
  if r==ROLE_DEVELOPER:return True
  if r==ROLE_MAINTAINER:
   # **開発者は切れない**（利用者の指示「開発者を除いて実行可能」）。
   return normalize_role(target_role)!=ROLE_DEVELOPER
  return False
 if action=='presence:forget':
  # 記録を消すと「古い版の端末」の数が変わる＝配布の判断が変わる。
  # 切断できる区分（開発者・メンテナンス者）だけに許す（§9.513）。
  return r in (ROLE_DEVELOPER,ROLE_MAINTAINER)
 if action=='role:grant':
  # **より上位の人しか区分を触れない**（§9.322、利用者の指示「権限区分に
  # 関しての変更はより上位権限を持つ人からの変更しか受け付けない」）。
  # **例外は開発者だけ**——`presence:disconnect`と同じ「開発者＝制限なし」の
  # 約束をここでも通す。通さないと**開発者の行を誰も直せない**（自分の行は
  # 自分で触れない・同格も不可、で行き止まりになる）し、開発者を新しく
  # 1人増やすこともできない。
  if r==ROLE_DEVELOPER:return True
  return role_rank(r)>role_rank(target_role)
 if action=='choice:inline-add':
  # 測定画面からの間接登録（§9.322、利用者の指示）。**設備作業者にも許す**
  # ——マスタ管理は閉じるが、測定の途中で候補に無い値を打てる設定
  # （手打ち可）が入っている欄はその場で通す。
  return True
 return False

def role_capabilities(role,):
 """画面へ渡す「できること」。**判定を画面へ写さないための窓口**。"""
 r=normalize_role(role)
 return {'role':r,
         'canView':role_can(r,'presence:view'),
         'canDisconnect':role_can(r,'presence:disconnect'),
         'canDisconnectDeveloper':role_can(r,'presence:disconnect',ROLE_DEVELOPER),
         'canForget':role_can(r,'presence:forget')}
# ------------------------------------------------------------------------
# マスタ編集の段を「どの書き込みに掛けるか」（§9.322）
#
# **段が掛かるのはマスタ管理の画面が書くものだけ。** 一覧・作業スケジュール・
# 測定の各画面が書く「見せ方」（列の並び・絞り込み・並べ替え・表示ルール）は
# マスタ管理の外にあり、CLAUDE.mdでも「一覧画面から編集する」と決めてある
# ——ここを塞ぐと、閲覧のみの端末で列幅ひとつ直せなくなる。
#
# 網の張り方は**Blueprintごと（＝書き漏らしは安全側）＋名指しの例外**。
# 逆（守る側を名指し）にすると、マスタを1つ足したときに**黙って穴が空く**。
# 例外を書き漏らしたときは画面が目に見えて断られるので、直せる。
# ------------------------------------------------------------------------
MASTER_WRITE_BLUEPRINTS=('masters','path_config','master_tables','cleanup','rne')
# 管理のマスタ（`部分的編集可`では書けない）。Blueprint単位で管理のものと、
# `masters`の中の名指しの2つ。
_ADMIN_WRITE_BLUEPRINTS=('path_config','master_tables','cleanup','rne')
_ADMIN_WRITE_ENDPOINTS=('masters.access_permission_master_register',
                        'masters.access_permission_master_update',
                        'masters.access_permission_master_delete',
                        'masters.query_join_master_register',
                        'masters.query_join_master_update',
                        'masters.query_join_master_delete',
                        'masters.query_join_master_builtin')
# 「見せ方」の保存。段は掛からない（上のコメント）。
MASTER_EDIT_EXEMPT_ENDPOINTS=(
 'masters.column_layout_master_save','masters.column_layout_master_scope',
 'masters.column_preset_master_save','masters.column_preset_master_update',
 'masters.column_preset_master_delete',
 'masters.display_rule_master_save','masters.display_rule_master_delete',
 'masters.list_view_master_save',
 'masters.sort_preset_register','masters.sort_preset_use','masters.sort_preset_delete',
 'masters.filter_preset_register','masters.filter_preset_use','masters.filter_preset_delete',
 'masters.filter_preset_marks','masters.filter_preset_owner','masters.filter_preset_combo',
 'masters.filter_preset_update',
 'masters.schedule_column_master_save','masters.schedule_content_master_save',
 # ダッシュボードの組み・セット(§9.628)。置き場ごとの門は`dashboard.store.Who.gate()`
 'masters.dashboards_create','masters.dashboards_update','masters.dashboards_delete','masters.dashboards_hidden',
 'masters.dashboard_sets_create','masters.dashboard_sets_update','masters.dashboard_sets_delete')
# 測定画面からの間接登録（§9.322、利用者の指示「測定作業時、汎用カスタム部分の
# 選択肢でリストにないものを登録できるモード設定があった場合に測定画面から
# 入力してマスタに間接的に登録する形のマスタ登録は許可する」）。
# **段（非表示・閲覧のみ）を素通りするのはここだけ**で、通してよいかは
# `role_can(...,'choice:inline-add')`が答える。
MASTER_EDIT_INLINE_ENDPOINTS=('masters.operation_choice_register',)

def master_write_scope(blueprint,endpoint):
 """その書き込みは管理のマスタか現場のマスタか。"""
 if endpoint in _ADMIN_WRITE_ENDPOINTS:return 'admin'
 return 'admin' if blueprint in _ADMIN_WRITE_BLUEPRINTS else 'field'

def master_write_check(role,level,blueprint,endpoint):
 """マスタへの書き込みを通してよいか。`(ok, reason)`を返す。

 **ここ1箇所が答える**（§9.163）——`access_mode`の書込ガードはこれを呼ぶだけ。"""
 if blueprint not in MASTER_WRITE_BLUEPRINTS:return True,''
 if endpoint in MASTER_EDIT_EXEMPT_ENDPOINTS:return True,''
 if endpoint in MASTER_EDIT_INLINE_ENDPOINTS:
  if role_can(role,'choice:inline-add'):return True,''
 lv=master_edit_effective(role,level)
 scope=master_write_scope(blueprint,endpoint)
 if master_edit_can(lv,'write',scope):return True,''
 if lv==MASTER_EDIT_PARTIAL:
  return False,('この端末のマスタ編集は「部分的編集可」です。'
                '権限・置き場・接続などの管理のマスタは変更できません。')
 return False,(f'この端末のマスタ編集は「{lv}」です（権限区分: {normalize_role(role)}）。'
               'マスタは変更できません。変更が要る場合は、'
               'アクセス権限マスタで「マスタ編集」を上げてもらってください。')

def access_door(c,body):
 """アクセス権限マスタを書く口（`POST /__core/access/permission`・書くのは Rust の`access_master.rs`の1か所・§9.764）。"""
 return core_door(c,'/__core/access/permission',body,'アクセス権限マスタ')

def ensure_access_permission_table(c):
 """表と列をそろえる。**作るのは Rust の口**（§9.764）。作ったときだけ True。すでに表と列が在れば口を呼ばない。
 口に届かなければ作らず、在るものだけ読む（表が無ければ空・無い列は空として読む）。"""
 if ACCESS_PERMISSION_TABLE in tables(c):
  have=set(cols(c,ACCESS_PERMISSION_TABLE))
  if all(n in have for n in _PERMISSION_READ_COLUMNS):return False
 return bool((access_door(c,{'op':'ensure'}) or {}).get('created'))

def normalize_identity_part(value):
 import unicodedata
 return unicodedata.normalize('NFKC',str(value or '')).strip().upper()

def ensure_access_permission_master(path):
 # 書き込み接続でテーブルの存在を保証する。access_mode.pyの起動時判定の前処理に使う。
 with connect(path,False) as c:
  created=ensure_access_permission_table(c)
 return created

# 読む列。**並びが呼び出し側の添字そのもの**（`r[8]`＝スケジュール可否…）。
# スケジュール関連3列は既存の呼び出し元（masters.pyのCRUD一覧等）の
# インデックス([0]〜[7])を壊さないよう末尾へ追加してある。
_PERMISSION_READ_COLUMNS=('権限ID','ログインID','PC名','編集可否','表示順','有効','更新日時','更新者ID',
                          'スケジュール可否','現場段取り可否','現場段取り対象設備',
                          '権限区分','マスタ編集','表示列編集')

def access_permission_master_rows(c):
 # **読むのに書込を要らないこと**（利用者の報告「開発者権限なのに、スケジュール
 # モードへの切り替えができなくなりました」）。権限は読み取り専用の接続で
 # 引く（`access_mode._permission_flags()`）が、以前はここで列を足しにいき
 # ——後の版で足した列（表示列編集・§9.512 など）が1つでも無いマスタでは
 # `ALTER`が「読み取り専用」で投げ、呼び出し側は**黙って既定**（スケジュール
 # 不可・一般ユーザー）へ倒れていた。共有に置いたマスタは写しを読むので、
 # 誰かがこの表へ保存するまで直らない。足せるなら足し、足せなければ
 # **無い列は空として読む**（空の読み方は既定と同じ——列が無い＝まだ誰も
 # 決めていない）。
 # **表も列も足さない**（§9.764・作るのは Rust の口）。読むだけの接続・共有の写しへ書きに行かない。
 if ACCESS_PERMISSION_TABLE not in tables(c):return []
 have=set(cols(c,ACCESS_PERMISSION_TABLE))
 pick=','.join(qi(n) if n in have else f'NULL AS {qi(n)}' for n in _PERMISSION_READ_COLUMNS)
 cur=c.cursor()
 # 全行取得後にPython側で有効判定する。
 cur.execute(f'SELECT {pick} FROM [アクセス権限マスタ] ORDER BY [表示順],[ログインID],[PC名]')
 rows=[]
 for r in cur.fetchall():
  active=True if r[5] is None else bool(r[5])
  if active:rows.append(r)
 return rows

def has_edit_permission(c,login_id,pc_name):
 return permission_flags(c,login_id,pc_name)['canEdit']

_DEFAULT_PERMISSION_FLAGS={'canEdit':True,'canSchedule':False,'canFieldReorder':False,'fieldReorderEquipment':'',
 'role':ROLE_DEFAULT,
 # マスタ編集の既定は**編集可**（§9.322/§9.132）——登録の無い端末の
 # マスタ管理を黙って取り上げない。区分の既定（一般ユーザー）の上限が
 # 編集可なので、キャップを掛けても値は変わらない。
 'masterEdit':MASTER_EDIT_DEFAULT,'masterEditStored':MASTER_EDIT_DEFAULT,
 # 表示列の編集の既定も**編集可**（§9.512/§9.132）。
 'columnEdit':COLUMN_EDIT_DEFAULT,
 # どの行が効いているか（§9.322）。**自分の区分を決めている行**は
 # 自分では触れない、を判定するのに要る。登録が無ければNone。
 'matchedId':None}

# 現場段取りの対象設備。1設備だけでなく、複数設備とワイルドカードも書ける。
#   ''          … 未設定（権限なし。空欄は「全設備許可」ではない）
#   '*'         … すべての設備（開発・保守用の全設備権限）
#   'A,B,C'     … 列挙した設備だけ
# 保存はTEXT1列のまま。列を増やすと既存行の移行が要るうえ、判定する場所
# (サーバー2箇所・画面2箇所)を全部直さないと食い違うため、文字列の書式で
# 表現して**判定はこの関数1つに集約**する。
FIELD_REORDER_ALL='*'
def field_reorder_equipment_list(stored):
 """保存文字列を設備名のリストへ。'*'は ['*'] を返す。"""
 s=str(stored or '').strip()
 if not s:return []
 if s==FIELD_REORDER_ALL:return [FIELD_REORDER_ALL]
 return [p.strip() for p in s.replace('、',',').split(',') if p.strip()]

def field_reorder_equipment_allows(stored,equipment):
 """この保存内容で、指定の設備の並べ替えを許してよいか。"""
 items=field_reorder_equipment_list(stored)
 if not items:return False
 if items[0]==FIELD_REORDER_ALL:return True
 target=normalize_equipment_name(equipment)
 if not target:return False
 return any(normalize_equipment_name(x)==target for x in items)

def line_ops_decide(mode,flags,equipment):
 """この設備の予定を**現場で動かせる端末か**の純粋な判定（§9.518・§9.592・§9.713）。スケジュールモードは可・
 編集モードでなければ不可・編集モードはスケジュール可否か、現場段取りでその設備を持つこと。Rust にも在る。"""
 if mode=='schedule':return True
 if mode!='edit':return False
 return bool(flags.get('canSchedule')) or (bool(flags.get('canFieldReorder'))
        and field_reorder_equipment_allows(flags.get('fieldReorderEquipment'),equipment))

# ------------------------------------------------------------------------
# この端末ができること（§9.538、利用者の選択 D-6＋D-10「権限の表」）
#
# 列の設定（区分・マスタ編集・表示列の編集・編集可否・スケジュール・現場段取り）を
# 掛け合わせた**実際に効く答え**。判定は既存の窓口（`role_can`／`master_edit_can`／
# `column_edit_can`／`field_reorder_equipment_list`）を呼ぶだけで、ここで新しい
# 決まりを作らない。画面（アクセス権限マスタの行を開く・見張りのタブ）はこの答えを
# 読むだけ——写すと「画面では○なのにサーバーが断る」が作れる。
#   yes … できる／limited … 条件つき（`note`が条件を言う）／no … できない
# 並びと群は**ここ1箇所**（鍵・群・名前・短い名前）。
# ------------------------------------------------------------------------
PERMISSION_CAPS=(
 ('master:open','マスタ管理','マスタ管理を開く','マスタを開く'),
 ('master:field','マスタ管理','現場のマスタを保存する（測定・帳票・設備・予定）','現場のマスタ保存'),
 ('master:admin','マスタ管理','管理のマスタを保存する（権限・共通設定・接続）','管理のマスタ保存'),
 ('role:grant','マスタ管理','他の端末の権限区分を変える','区分を変える'),
 ('presence:view','接続状況','接続状況を見る','接続を見る'),
 ('presence:disconnect','接続状況','他の端末を切断する','切断する'),
 ('measure:write','作業','測定の実績を登録する','実績の登録'),
 ('schedule:write','作業','作業スケジュールを動かす','予定を動かす'),
 ('field:reorder','作業','現場段取り（予定の並べ替え）','現場段取り'),
 ('columns:own','一覧の見せ方','表示列を変える（自分の分）','表示列（自分）'),
 ('columns:common','一覧の見せ方','表示列を変える（みんなの分）','表示列（みんな）'))
CAP_YES,CAP_LIMITED,CAP_NO='yes','limited','no'

def permission_cap_defs():
 """画面へ渡す「できること」の並び（鍵・群・名前・短い名前）。"""
 return [{'key':k,'group':g,'label':l,'short':sh} for k,g,l,sh in PERMISSION_CAPS]

def permission_capabilities(role,master_edit,column_edit,can_edit,can_schedule,can_field_reorder,field_equipment=''):
 """1行の設定から「できること」を答える。戻りは`PERMISSION_CAPS`の順の`[{key,state,note}]`。

 **マスタ・測定の書込は編集可能モードの端末だけ**（`access_mode`の`_WRITE_ALLOWED_MODES`）——
 編集可否が「閲覧のみ」の端末はマスタ編集の段に関係なく書けない。現場段取りも編集可能モードの
 端末に足す権限（§3.1.1）なので、編集可否が要る。"""
 r=normalize_role(role);lv=master_edit_effective(r,master_edit);ce=normalize_column_edit(column_edit)
 w=bool(can_edit)
 def st(ok,limited=False,note=''):
  return (CAP_LIMITED,note) if ok and limited else ((CAP_YES,'') if ok else (CAP_NO,''))
 eq=field_reorder_equipment_list(field_equipment)
 grant=w and master_edit_can(lv,'write','admin') and role_can(r,'role:grant',ROLE_OPERATOR)
 ans={
  'master:open':st(master_edit_can(lv,'open')),
  'master:field':st(w and master_edit_can(lv,'write','field')),
  'master:admin':st(w and master_edit_can(lv,'write','admin')),
  'role:grant':st(grant,r!=ROLE_DEVELOPER,'下位の区分だけ'),
  'presence:view':st(role_can(r,'presence:view')),
  'presence:disconnect':st(role_can(r,'presence:disconnect',ROLE_USER),
                           not role_can(r,'presence:disconnect',ROLE_DEVELOPER),'開発者は切断できない'),
  'measure:write':st(w),
  'schedule:write':st(bool(can_schedule)),
  'field:reorder':st(w and bool(can_field_reorder) and bool(eq),
                     bool(eq) and eq[0]!=FIELD_REORDER_ALL,'対象設備だけ'),
  'columns:own':st(column_edit_can(ce,'own')),
  'columns:common':st(column_edit_can(ce,'common'))}
 return [{'key':k,'state':ans[k][0],'note':ans[k][1]} for k,_g,_l,_s in PERMISSION_CAPS]

def permission_watch(cap_rows):
 """登録した端末の「できること」から、**できる端末の台数**を数える（見張りのタブ）。
 1台以下は「その1台が使えなくなると誰もできない」（締め出しの手前）。
 **登録の無い端末は数えない**——どの端末が当たるかは表から分からない。"""
 counts={k:0 for k,_g,_l,_s in PERMISSION_CAPS}
 for caps in cap_rows:
  for x in caps:
   if x['state']!=CAP_NO:counts[x['key']]+=1
 return {'counts':counts,'lone':[k for k,_g,_l,_s in PERMISSION_CAPS if counts[k]<=1]}

def permission_flags(c,login_id,pc_name):
 # ログインID・PC名は汎用的に使えるよう、どちらか一方だけの登録
 # (もう一方は空欄)も許す(register/update側もどちらか一方の入力のみで
 # 登録できる)。一致度の高い順に判定する: 両方一致 > ログインIDのみ登録の
 # 行がログインID一致(PC名は問わない) > PC名のみ登録の行がPC名一致
 # (ログインIDは問わない) > 両方空欄で登録された行(全端末共通の既定上書き)。
 # 該当行が無ければ編集可否は「可」を既定とする(既存の互換ポリシー、上記
 # コメント参照)。スケジュール可否・現場段取り可否は未登録/未設定なら
 # 「不可」を既定とする(触れる範囲が広がる側の既定は安全側に倒す。
 # docs/SCHEDULE_MODE_DESIGN.md §3.2)。
 if ACCESS_PERMISSION_TABLE not in tables(c):
  return dict(_DEFAULT_PERMISSION_FLAGS)
 return permission_flags_from_rows(access_permission_master_rows(c),login_id,pc_name)

def _flags_of_row(r):
 """登録の1行 -> 画面へ渡す権限（Rust の`flags_of_row`と同じ答え・§9.681）。"""
 role=normalize_role(r[11] if len(r)>11 else '')
 stored=normalize_master_edit(r[12] if len(r)>12 else '')
 return {'canEdit':bool(r[3]),'canSchedule':bool(r[8]),'canFieldReorder':bool(r[9]),'fieldReorderEquipment':str(r[10] or '').strip(),
         'role':role,
         # **保存値ではなく効いている段を配る**（§9.322）——区分を下げたのに
         # 前の段が効き続ける、を作らない。保存値も別に持って画面に出す。
         'masterEdit':master_edit_effective(role,stored),'masterEditStored':stored,
         'columnEdit':normalize_column_edit(r[13] if len(r)>13 else ''),
         'matchedId':r[0]}

def permission_flags_from_rows(rows,login_id,pc_name):
 """登録の行から、その端末の権限（効く行が無ければ既定）。**純粋な判定**（表の有無と行の読み出しは呼ぶ側）。"""
 matched=_permission_row(rows,login_id,pc_name)
 return _flags_of_row(matched) if matched else dict(_DEFAULT_PERMISSION_FLAGS)

def _permission_row(rows,login_id,pc_name):
 """その人・その端末に効く1行（無ければNone）。一致の読み方は**ここ1箇所**
 （`permission_flags()`と`registered_roles()`が同じ答えを使う）。"""
 target_login=normalize_identity_part(login_id);target_pc=normalize_identity_part(pc_name)
 exact=login_only=pc_only=global_rule=None
 for r in rows:
  rl,rp=normalize_identity_part(r[1]),normalize_identity_part(r[2])
  if rl and rp:
   if rl==target_login and rp==target_pc:exact=r
  elif rl:
   if rl==target_login:login_only=r
  elif rp:
   if rp==target_pc:pc_only=r
  else:
   global_rule=r
 return exact or login_only or pc_only or global_rule

def registered_roles(c,pairs):
 """(ログインID, PC名) の組ごとの**登録上の**区分（§9.516）。表は1回だけ読む
 ——接続状況は端末の数だけ引くので、1件ずつ開くと共有越しの往復がその数だけ要る。"""
 pairs=list(pairs)
 if ACCESS_PERMISSION_TABLE not in tables(c):
  return {p:ROLE_DEFAULT for p in pairs}
 rows=access_permission_master_rows(c)
 out={}
 for p in pairs:
  r=_permission_row(rows,p[0],p[1])
  out[p]=normalize_role(r[11] if r is not None and len(r)>11 else '')
 return out

# ------------------------------------------------------------------------
# 権限区分・マスタ編集を「書き換えてよいか」（§9.322、利用者の指示
# 「権限区分に関しての変更はより上位権限を持つ人からの変更しか受け付けない
#  ようにして、自分自身で自分の権限区分を触れないようにしてください」）
#
# **判定はこの1箇所**（§9.163）——登録・更新・削除の3つのルートが同じここを
# 通る。散らすと「登録では通るのに更新では断られる」が作れる。
#
# 3つの門を順に見る:
#   ① 自分の区分を決めている行か     … 自分では触れない（自己昇格を塞ぐ唯一の門）
#   ② まだ管理者が1人も居ないか      … 居なければ通す（最初の1人を作る道。
#                                      これが無いと、既定の一般ユーザーしか
#                                      居ない新しい現場で開発者を作れない）
#   ③ 相手の区分・与える区分より上位か … `role_can(...,'role:grant',...)`
# ------------------------------------------------------------------------
def has_admin_role_row(c):
 """一般ユーザーより上位の区分を持つ有効な行が1つでもあるか。"""
 if ACCESS_PERMISSION_TABLE not in tables(c):return False
 return has_admin_in_rows(access_permission_master_rows(c))

def has_admin_in_rows(rows):
 """行の中に、一般ユーザーより上位の区分があるか（純粋な判定・Rust にも在る）。"""
 top=role_rank(ROLE_USER)
 return any(role_rank(r[11] if len(r)>11 else '')>top for r in rows)

def identity_covers(row_login,row_pc,login_id,pc_name):
 """この行は、その人・その端末に当たるか（空欄＝問わない）。

 `permission_flags`の一致度判定と同じ読み方。**新しく作る行**には権限IDが
 まだ無く「効いている行か」で見分けられないので、こちらで見る。"""
 rl=normalize_identity_part(row_login);rp=normalize_identity_part(row_pc)
 tl=normalize_identity_part(login_id);tp=normalize_identity_part(pc_name)
 return (not rl or rl==tl) and (not rp or rp==tp)

def role_change_check(c,actor_login,actor_pc,old_role,new_role,
                      row_id=None,row_login='',row_pc=''):
 """区分を`old_role`から`new_role`へ変えてよいか。`(ok, reason)`を返す。

 `row_id`が無い（新規登録）ときは、その行が自分に当たるかで自己判定する。
 **変わらないなら何も要らない**——区分に触っていない更新（名前や編集可否
 だけを直す、既定のまま新しい端末を登録する）を巻き添えにしない。
 判定そのものは`role_change_decide()`の1箇所（Rust にも在る・§9.681）。ここは読み出しだけ。"""
 old=normalize_role(old_role);new=normalize_role(new_role)
 if old==new:return True,''
 me=permission_flags(c,actor_login,actor_pc)
 return role_change_decide(me,lambda:has_admin_role_row(c),actor_login,actor_pc,old,new,row_id,row_login,row_pc)

def role_change_decide(me,has_admin,actor_login,actor_pc,old_role,new_role,row_id=None,row_login='',row_pc=''):
 """`role_change_check`の純粋な判定。`me`＝操作する端末の権限（`role`・`matchedId`）、
 `has_admin`＝管理者が1人でも居るかを答える呼べる物（必要になるまで読まない）。"""
 old=normalize_role(old_role);new=normalize_role(new_role)
 if old==new:return True,''
 mine=(row_id is not None and me.get('matchedId') is not None
       and str(row_id)==str(me['matchedId'])) \
      or (row_id is None and identity_covers(row_login,row_pc,actor_login,actor_pc))
 if mine:
  return False,('自分の権限区分は自分では変更できません'
                f'（いまの区分: {me["role"]}）。上位の区分を持つ人に変更してもらってください。')
 if not has_admin():
  # まだ誰も管理者が居ない＝最初の1人を作る場面。ここを塞ぐと、既定
  # （一般ユーザー）しか居ない現場で開発者を1つも作れない。
  return True,''
 actor=me['role']
 if not role_can(actor,'role:grant',old):
  return False,(f'この端末の権限区分（{actor}）では、{old}の登録の区分を変更できません。'
                'より上位の区分を持つ人に依頼してください。')
 if not role_can(actor,'role:grant',new):
  return False,(f'この端末の権限区分（{actor}）では、{new}を与えられません。'
                '自分より上位（同格を含む）の区分は付与できません。')
 return True,''

def master_edit_check(role,level):
 """その区分にその段を与えてよいか。`(ok, reason)`を返す（§9.322、利用者の
 指示「権限区分以上の権限は付与できないようにしてください」）。"""
 r=normalize_role(role);lv=normalize_master_edit(level)
 cap=master_edit_cap(r)
 if master_edit_rank(lv)<=master_edit_rank(cap):return True,''
 return False,(f'権限区分「{r}」に「{lv}」は与えられません（上限は「{cap}」）。'
               '先に権限区分を上げるか、マスタ編集を上限までにしてください。')

def field_reorder_terminal_count(c,equipment):
 # docs/SCHEDULE_MODE_DESIGN.md §5.0.1: 設備削除確認で使う。現場段取り
 # 対象設備としてこの設備名を登録している端末数(現場段取り可否が真の
 # 行のみを数える)。
 if ACCESS_PERMISSION_TABLE not in tables(c):return 0
 target=normalize_equipment_name(equipment)
 return sum(1 for r in access_permission_master_rows(c) if bool(r[9]) and normalize_equipment_name(str(r[10] or '').strip())==target)

# ---- 書式(§9.88 段3) ----------------------------------------------------
# 値を「どう整形して見せるか」。**保存するのは指定だけ**で、整形そのものは
# 画面側が行う(サーバーは生の値を返す。並べ替えや絞り込みは生の値で効く
# ままにしたいので、整形をサーバーへ持ち込まない)。
FORMAT_KINDS=('','number','datetime','text')

def normalize_format(raw):
 """保存できる書式指定へ整える。何も指定が無ければNone(=そのまま表示)。"""
 if not isinstance(raw,dict):return None
 kind=str(raw.get('kind') or '').strip()
 if kind not in FORMAT_KINDS:kind=''
 pattern=str(raw.get('pattern') or '').strip()[:60]
 try:decimals=int(raw.get('decimals')) if raw.get('decimals') not in (None,'') else None
 except (TypeError,ValueError):decimals=None
 if decimals is not None:decimals=max(0,min(6,decimals))
 thousands=bool(raw.get('thousands'))
 prefix=str(raw.get('prefix') or '')[:8]
 suffix=str(raw.get('suffix') or '')[:8]
 if not kind and not pattern and decimals is None and not thousands and not prefix and not suffix:
  return None
 return {'kind':kind,'pattern':pattern,'decimals':decimals,
         'thousands':thousands,'prefix':prefix,'suffix':suffix}


# ---- 揃え(§9.239 ④、利用者の指示) ------------------------------------
# 「数値は右詰め、文字列は左詰めなど自動で書式に合わせた設定になりますが、
#  手動での任意変更もできるようにしてください。また、カラムの文字列は
#  データとは別で中央位置をデフォルトにして、データの位置に追従するか、
#  別で設定するか選べるようにしてください」。
#
# **2つの値を別々に持つ**——値の揃えと見出しの揃えは「別のもの」だと
# 利用者が明示している。1つにまとめると「見出しだけ中央」が表現できない。
#  値  : ''=自動(書式が数値なら右・それ以外は左) / left / center / right
#  見出し: ''=既定(中央) / follow(値に追従) / left / center / right
# **既定を空文字で表す**のは他の設定と同じ約束（列を足しても既存行が
# 勝手に変わらない）。解決そのものは画面が持つ——サーバーは生の値を返し、
# 整形も揃えも画面側だけで行う（並べ替え・絞り込みを生の値で効かせたまま
# にするため。§9.88 段3と同じ理由）。
VALUE_ALIGNS=('','left','center','right')
HEAD_ALIGNS=('','follow','left','center','right')

def normalize_align(value,head=False):
 """保存できる揃えへ整える。知らない値は''(=既定)へ倒す。"""
 v=str(value or '').strip().lower()
 return v if v in (HEAD_ALIGNS if head else VALUE_ALIGNS) else ''


# 段組の配置（§9.553）。**1件ぶんを「段×横96マス」の盤**に置く——どの段の・何マス目から・何マスぶん。
# 盤の寸法は画面の`WL.recordLayout`（`record-layout.js`の`UNITS`/`LINES`）と同じ値（網`test_recordlayout`が突き合わせる）。
# サーバーは保存する値を盤に収まる形へ整えるために使う。
# §9.577で24→96マスにした（幅を中身から配るため）。配置は何マスの盤で置いたか（`u`）を名乗り、
# **名乗らない配置は24マスの頃の物**として倍へ読み替える（画面の`onBoard()`と同じ決まり）。
PLACE_UNITS=96
PLACE_LINES=4
PLACE_LEGACY_UNITS=24

def normalize_place(value):
 """保存できる配置へ整える。読めない・盤からはみ出す値はNone（＝置いていない・自動で置く）。

 **はみ出しを縮めて救わない**——縮めると利用者が決めていない幅が保存され、
 「置いたとおりに出ない」が黙って起きる。"""
 if isinstance(value,str):
  try:value=json.loads(value) if value.strip() else None
  except ValueError:return None
 if not isinstance(value,dict):return None
 try:
  line=int(value.get('line'));col=int(value.get('col'));span=int(value.get('span'))
  units=int(value.get('u') or PLACE_LEGACY_UNITS)
 except (TypeError,ValueError):return None
 if units<=0 or PLACE_UNITS%units:return None
 col,span=col*(PLACE_UNITS//units),span*(PLACE_UNITS//units)
 if not (1<=line<=PLACE_LINES and 0<=col<PLACE_UNITS and 1<=span<=PLACE_UNITS-col):return None
 return {'line':line,'col':col,'span':span,'u':PLACE_UNITS}


# ------------------------------------------------------------------------
# 選択履歴マスタ(設備ごと・項目ごとの使用回数、§9.133)
# ------------------------------------------------------------------------
# 準備の入力欄(オペレータ・検査員・板厚測定器・板幅測定器…)は、選択肢が
# マスタ由来で**増え続ける**。実データのオペレータは171人おり、五十音順に
# 並べると「いつもの人」を毎回探すことになる。ここに設備ごとの使用回数を
# 持ち、**よく使うものを上へ**並べる。
#
# **なぜ端末(localStorage)ではなくマスタDBか。** 同じ設備を別のPCから
# 開くことがあり、端末に持つと台数ぶん別々に育つ。「その設備でよく使う人」
# は設備の性質であって端末の性質ではない。
#
# **なぜ測定データから数えないか。** 実績(records.sqlite3)にも設定は
# 入っているが、数えるには全件のペイロードを解く必要があり、選択肢を
# 並べるだけのために毎回それをやるのは重い(§9.91と同じ理由)。
CHOICE_USAGE_TABLE='選択履歴マスタ'
# 表を作る・数え上げる書き手は Rust の`choice_usage.rs`の1か所（§9.771）。ここは読むだけ（表が無ければ空）。
def choice_usage_for(c,equipment):
 """設備の使用回数を {項目:{値:回数}} で返す。**未登録は空**(=マスタの
 並び順のまま)。設備名の全角/半角ゆれは normalize_equipment_name で吸収。"""
 if CHOICE_USAGE_TABLE not in tables(c):return {}
 cur=c.cursor()
 cur.execute('SELECT [設備名],[項目],[値],[使用回数] FROM [選択履歴マスタ]')
 target=normalize_equipment_name(equipment)
 out={}
 for eq,field,value,cnt in cur.fetchall():
  if not target or normalize_equipment_name(eq)!=target:continue
  f=str(field or '').strip();v=str(value or '').strip()
  if not f or not v:continue
  try:n=int(cnt or 0)
  except Exception as _e:quiet('数として読めない（既定で続ける）',_e);n=0
  out.setdefault(f,{})[v]=n
 return out

# ========================================================================
# クエリ結合マスタ(§9.193): データソース同士を突合キーでつなぐ
# ------------------------------------------------------------------------
# 以前、別のデータソースの列を一覧へ足せるのは**品質データだけ**で、しかも
# 「ロット番号・鋳造番号・製造材質の3つで突き合わせる」と決め打ちだった。
# 参照データを増やせるようにした(§9.94・§9.163)のに、増やしたデータは
# 「一覧として見る」以外に使い道が無かった。
#
# 1行＝1つの結合。左(対象)はどの一覧に足すか、右(相手)はどこから持ってくるか。
# **保存するのは定義だけ**で、実際の突合は backend/query_join.py が
# 1箇所で行う(画面もサーバーも同じ答えになるようにするため)。
# ========================================================================
QUERY_JOIN_TABLE='クエリ結合マスタ'
# 同じキーに相手が2件以上当たったときの扱い。
#   'first' … 表示順の最初の1件を使う(既定。今までの品質データ結合と同じ)
#   'blank' … 空にする(どれが正しいか決められないので出さない)
QUERY_JOIN_MULTI=('first','blank')
# 結合の仕方(§9.194)。SQLのJOINと同じ6通りで、**行がどう増減するか**が違う。
#   'left'      … 左外部: この一覧は全部残す(既定。今までの品質データ結合と同じ)
#   'inner'     … 内部  : 両方にある行だけ
#   'right'     … 右外部: 相手は全部残す(相手にしかない行が増える)
#   'full'      … 完全外部: どちらかにあれば残す
#   'leftOnly'  … 左のみ: この一覧にしかない行だけ(相手の列は空)
#   'rightOnly' … 右のみ: 相手にしかない行だけ
# **既定を'left'から動かさないこと**——保存済みの行は結合方法を持たないので、
# 既定が変わると設定を触っていない現場の一覧が黙って変わる。
QUERY_JOIN_KINDS=('left','inner','right','full','leftOnly','rightOnly')
QUERY_JOIN_KIND_DEFAULT='left'
# 用途(§9.365)。**1行が「何のための結合か」を名乗る。**
#   ''       … 一覧に列を足す(今までどおり。既定)
#   '完了突合' … 仕掛から消えたロットを相手のデータで探し、当たれば完了にする
# **既定を''から動かさないこと**——保存済みの行は用途を持たないので、既定を
# 変えると設定を触っていない現場の結合が別のものとして動き出す。
QUERY_JOIN_PURPOSE_LIST=''
QUERY_JOIN_PURPOSE_FINISH='完了突合'
QUERY_JOIN_PURPOSES=(QUERY_JOIN_PURPOSE_LIST,QUERY_JOIN_PURPOSE_FINISH)
# 後から足した列。**共有せず現場で動いているDBを作り直さない**ため、他のマスタと
# 同じ「無ければALTER TABLEで足す」方式にする(§9.194で[結合方法]を足したのと同じ)。
# **[スケジュール除外]の保存値は「使わない」側**(§9.132の作法)——1が入っている
# 行だけがスケジュール表から外れるので、設定を触っていない行の見え方は変わらない。
_QUERY_JOIN_EXTRA_COLUMNS=(('結合方法','TEXT'),('用途','TEXT'),
                           ('完了日時列','TEXT'),('スケジュール除外','INTEGER'),
                           # 完了突合の開始日時と「いつ完了にするか」(§9.595)。
                           ('開始日時列','TEXT'),('完了の条件','TEXT'),
                           # 完了突合が予定へ持ち帰る値(§9.605)。空＝取り込む列の選び方のまま（今までどおり）。
                           ('持ち帰る値','TEXT'))
# 完了突合を**いつ完了にするか**(§9.595、利用者の指示「実績に当たったら」)。
# 保存値は鍵、空＝`gone`（今までどおり「仕掛から消えて、相手に当たったら」）。
# `hit`は仕掛に残っていても相手に当たった時点で完了（実績が先に届く運用のため）。
QUERY_JOIN_FINISH_WHEN=(('gone','仕掛から消えたら'),('hit','実績に当たったら'))
# 画面の札が言う中身（どちらを選ぶと何が起きるか）。語彙と同じ所に持つ（画面へ写さない）。
QUERY_JOIN_FINISH_WHEN_SUMMARY={
 'gone':'仕掛から無くなったロットを相手で探します（仕掛に残っている間は予定のまま）。',
 'hit':'仕掛に残っていても、相手に当たった時点で完了にします。'}
QUERY_JOIN_FINISH_WHEN_DEFAULT='gone'
def finish_when_of(raw):
 v=str(raw or '').strip()
 return v if v in dict(QUERY_JOIN_FINISH_WHEN) else QUERY_JOIN_FINISH_WHEN_DEFAULT
# 完了突合が**予定へ持ち帰る値**(§9.605、利用者の指示「完了突合せ自体は開始終了時刻をスケジュールに取り込みますが、
# 仕掛情報にデータの結合する処理ではないので…選ばないという選択肢(もしくは自動処理に使う項目はチェックを外せない)」)。
# `times`＝開始・終了の列だけ／`some`＝選んだ列（開始・終了の列はいつも入る）／`all`＝実績の全列。
# 保存値は`times`だけを持ち、`some`と`all`は今までどおり[取り込む列JSON]が空かどうかで言う（古い行の意味を変えない）。
QUERY_JOIN_TAKE=(('times','開始・終了の時刻だけ'),('some','選んだ列も残す'),('all','実績の列をすべて'))
QUERY_JOIN_TAKE_SUMMARY={
 'times':'作業時間に使う2列だけ',
 'some':'内容欄に出す列も選ぶ',
 'all':'実績の行を丸ごと残す'}
def take_of(raw,columns=None):
 """持ち帰る値の鍵（`times`／`some`／`all`）。答えはここ1箇所（保存・読む・下見が同じ）。"""
 v=str(raw or '').strip()
 if v in dict(QUERY_JOIN_TAKE):
  if v=='some' and not columns:return 'times'
  return v
 return 'some' if columns else 'all'
# 読むときに必ずある列。**後から足した列は`_QUERY_JOIN_EXTRA_COLUMNS`で、
# 実際にある列だけをSELECTする**——読み取り専用で開く経路があるのでここでは
# ALTER TABLEできず、古い表もそのまま読めなければならない。
_QUERY_JOIN_BASE_COLUMNS=('結合ID','結合名','対象データソース','対象テーブル',
                          '相手データソース','相手テーブル','突合キーJSON',
                          '取り込む列JSON','接頭辞','複数一致','表示順','有効')
# 1つの結合で持てる突合キーと取り込む列の上限。**画面が壊れない範囲**で
# 切る(キーが10も要る突合は、たいてい元データの持ち方が間違っている)。
QUERY_JOIN_MAX_KEYS=6
QUERY_JOIN_MAX_COLUMNS=400

def _add_missing_column(c,table,name,decl):
 """無ければ足す。**足したときだけTrue**。実処理は`add_missing_columns()`の1箇所（§9.315。同時に走っても壊れない）。"""
 return bool(add_missing_columns(c,table,((name,decl),)))

def ensure_query_join_table(c):
 names=tables(c);created=False
 if QUERY_JOIN_TABLE not in names:
  cur=c.cursor()
  cur.execute('CREATE TABLE [クエリ結合マスタ] ([結合ID] INTEGER PRIMARY KEY AUTOINCREMENT, '
              '[結合名] TEXT, [対象データソース] TEXT, [対象テーブル] TEXT, '
              '[相手データソース] TEXT, [相手テーブル] TEXT, [突合キーJSON] TEXT, '
              '[取り込む列JSON] TEXT, [接頭辞] TEXT, [複数一致] TEXT, '
              '[表示順] INTEGER, [有効] INTEGER, '
              '[登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')
  cur.execute('CREATE INDEX [IX_クエリ結合マスタ_対象] ON [クエリ結合マスタ] '
              '([対象データソース],[対象テーブル],[表示順])')
  c.commit();created=True
 ensure_audit_columns(c,QUERY_JOIN_TABLE)
 # 後から足した列(結合方法=§9.194、用途・完了日時列・スケジュール除外=§9.365)。
 for name,decl in _QUERY_JOIN_EXTRA_COLUMNS:
  _add_missing_column(c,QUERY_JOIN_TABLE,name,decl)
 return created

def normalize_join_keys(raw):
 """突合キーの配列へ整える。[{'left':列名,'right':列名}, ...]。

 **片側だけの行は落とす**(どちらと突き合わせるのか決まらない)。落とすのは
 その行だけで、定義ごと捨てない——1行の打ち間違いで結合の設定が丸ごと
 消えると、利用者からは「保存したのに戻っている」としか見えない。"""
 out=[]
 for item in (raw if isinstance(raw,list) else []):
  if not isinstance(item,dict):continue
  l=str(item.get('left') or '').strip()[:120]
  r=str(item.get('right') or '').strip()[:120]
  if not l or not r:continue
  if any(x['left']==l and x['right']==r for x in out):continue
  out.append({'left':l,'right':r})
  if len(out)>=QUERY_JOIN_MAX_KEYS:break
 return out

def normalize_join_columns(raw):
 """取り込む列。**空＝相手の列をすべて**(選び直さずに済むほうが普通)。"""
 out=[]
 for x in (raw if isinstance(raw,list) else []):
  n=str(x or '').strip()[:120]
  if n and n not in out:out.append(n)
  if len(out)>=QUERY_JOIN_MAX_COLUMNS:break
 return out

def _json_list(raw):
 try:return json.loads(raw) if raw else []
 except Exception as _e:
  quiet('保存された値を読めない（既定で続ける）',_e);return []

def _join_row(d):
 """1行を画面・エンジンが読む形へ。**受けるのは列名の辞書**——後から足した
 列は表にあるとは限らないので、位置ではなく名前で読む(無ければ既定)。"""
 jid=d.get('結合ID')
 name=str(d.get('結合名') or '').strip()
 multi=str(d.get('複数一致') or '').strip()
 kind=str(d.get('結合方法') or '').strip()
 purpose=str(d.get('用途') or '').strip()
 active=d.get('有効')
 return {'id':jid,'name':name or f'結合{jid}',
         'kind':kind if kind in QUERY_JOIN_KINDS else QUERY_JOIN_KIND_DEFAULT,
         'purpose':purpose if purpose in QUERY_JOIN_PURPOSES else QUERY_JOIN_PURPOSE_LIST,
         'left':str(d.get('対象データソース') or '').strip(),
         'leftTable':str(d.get('対象テーブル') or '').strip(),
         'right':str(d.get('相手データソース') or '').strip(),
         'rightTable':str(d.get('相手テーブル') or '').strip(),
         'keys':normalize_join_keys(_json_list(d.get('突合キーJSON'))),
         'columns':normalize_join_columns(_json_list(d.get('取り込む列JSON'))),
         'prefix':str(d.get('接頭辞') or '').strip()[:40],
         'finishColumn':str(d.get('完了日時列') or '').strip()[:120],
         'startColumn':str(d.get('開始日時列') or '').strip()[:120],
         'finishWhen':finish_when_of(d.get('完了の条件')),
         'take':(take_of(d.get('持ち帰る値'),_json_list(d.get('取り込む列JSON')))
                 if purpose==QUERY_JOIN_PURPOSE_FINISH else 'all'),
         # **保存されているのは「使わない」側**(§9.132)。空＝使う。
         'useInSchedule':not bool(d.get('スケジュール除外')),
         'multi':multi if multi in QUERY_JOIN_MULTI else 'first',
         'order':int(d.get('表示順') or 0),
         'active':True if active is None else bool(active)}

def query_joins(c,include_disabled=False):
 """登録されている結合。表が無ければ空(読み取り専用接続から呼べる)。

 **後から足した列が無い古い表も読めること**——読み取り専用で開く経路が
 あるのでここではALTER TABLEできない。実際にある列だけをSELECTし、
 無い列は`_join_row()`が既定で埋める。"""
 if QUERY_JOIN_TABLE not in tables(c):return []
 cur=c.cursor()
 have={r[1] for r in cur.execute(f'PRAGMA table_info([{QUERY_JOIN_TABLE}])')}
 names=list(_QUERY_JOIN_BASE_COLUMNS)+[n for n,_d in _QUERY_JOIN_EXTRA_COLUMNS if n in have]
 sel=','.join(f'[{n}]' for n in names)
 cur.execute(f'SELECT {sel} FROM [クエリ結合マスタ] ORDER BY [表示順],[結合ID]')
 out=[]
 for r in cur.fetchall():
  d=_join_row(dict(zip(names,r)))
  if d['active'] or include_disabled:out.append(d)
 return out

def query_join_save(c,data,uid,jid=None):
 """1件を登録／更新する。戻り値は結合ID。

 **同じ名前は1つだけ**——結合名は列名がぶつかったときの接頭辞にも
 見出しにも使うので、2つあるとどちらの列か分からなくなる。"""
 ensure_query_join_table(c)
 name=str((data or {}).get('name') or '').strip()[:60]
 if not name:raise ValueError('結合名を入れてください。')
 left=str((data or {}).get('left') or '').strip()
 right=str((data or {}).get('right') or '').strip()
 if not left:raise ValueError('どの一覧へ足すか（対象のデータソース）を選んでください。')
 if not right:raise ValueError('どこから持ってくるか（相手のデータソース）を選んでください。')
 keys=normalize_join_keys((data or {}).get('keys'))
 if not keys:raise ValueError('突合キーを1組以上入れてください（左右どちらの列名も要ります）。')
 columns=normalize_join_columns((data or {}).get('columns'))
 multi=str((data or {}).get('multi') or 'first').strip()
 if multi not in QUERY_JOIN_MULTI:multi='first'
 kind=str((data or {}).get('kind') or '').strip()
 if kind not in QUERY_JOIN_KINDS:kind=QUERY_JOIN_KIND_DEFAULT
 purpose=str((data or {}).get('purpose') or '').strip()
 if purpose not in QUERY_JOIN_PURPOSES:purpose=QUERY_JOIN_PURPOSE_LIST
 finish_col=str((data or {}).get('finishColumn') or '').strip()[:120]
 # 開始日時列・完了の条件(§9.595)は**送られてこなければ今の値のまま**——古い画面・
 # 網は送らないので、送らなかっただけで設定が消えないようにする（§9.392と同じ作法）。
 start_col=(data or {}).get('startColumn')
 finish_when=(data or {}).get('finishWhen')
 take=(data or {}).get('take')
 if (start_col is None or finish_when is None or take is None) and jid is not None:
  # 列は冒頭の`ensure_query_join_table()`が足してある。
  row=c.execute('SELECT [開始日時列],[完了の条件],[持ち帰る値] FROM [クエリ結合マスタ] WHERE [結合ID]=?',
                [int(jid)]).fetchone()
  if row:
   if start_col is None:start_col=row[0]
   if finish_when is None:finish_when=row[1]
   if take is None:take=row[2]
 start_col=str(start_col or '').strip()[:120]
 finish_when=finish_when_of(finish_when)
 if purpose==QUERY_JOIN_PURPOSE_FINISH:
  # 完了突合は「当たったら完了にする」1通りしか無いので、結合の仕方は既定へ寄せる
  # (押せるのに効かない設定を残さない。§4)。
  kind=QUERY_JOIN_KIND_DEFAULT
  # 持ち帰る値(§9.605)。「時刻だけ」と「すべて」は列の並びを持たない（選び直したときに前の選択が残らない）。
  take=take_of(take,columns) if take is not None else take_of('',columns)
  if take!='some':columns=[]
 else:
  # 完了突合でない行には効かない設定を残さない（押せるのに効かない設定・§4）。
  finish_col='';start_col='';finish_when=QUERY_JOIN_FINISH_WHEN_DEFAULT;take='all'
 # **保存するのは「使わない」側**(§9.132)。渡されなければ「使う」。
 excluded=0 if (data or {}).get('useInSchedule',True) else 1
 cur=c.cursor()
 sql='SELECT [結合ID] FROM [クエリ結合マスタ] WHERE [結合名]=?'
 args=[name]
 if jid is not None:sql+=' AND [結合ID]<>?';args.append(int(jid))
 cur.execute(sql,args)
 if cur.fetchone():raise ValueError(f'結合名「{name}」は既に登録されています。別の名前にしてください。')
 vals=[name,left,str((data or {}).get('leftTable') or '').strip(),
       right,str((data or {}).get('rightTable') or '').strip(),
       json.dumps(keys,ensure_ascii=False),json.dumps(columns,ensure_ascii=False),
       str((data or {}).get('prefix') or '').strip()[:40],multi,
       int((data or {}).get('order') or 0),
       0 if str((data or {}).get('enabled') or '').strip()=='無効' else -1,
       kind,purpose,finish_col,excluded,start_col,
       '' if finish_when==QUERY_JOIN_FINISH_WHEN_DEFAULT else finish_when,
       take if take in ('times','some') else '',uid]
 if jid is not None:
  cur.execute('SELECT [結合ID] FROM [クエリ結合マスタ] WHERE [結合ID]=?',[int(jid)])
  if not cur.fetchone():raise ValueError('指定の結合が見つかりません。')
  cur.execute('UPDATE [クエリ結合マスタ] SET [結合名]=?,[対象データソース]=?,[対象テーブル]=?,'
              '[相手データソース]=?,[相手テーブル]=?,[突合キーJSON]=?,[取り込む列JSON]=?,'
              '[接頭辞]=?,[複数一致]=?,[表示順]=?,[有効]=?,[結合方法]=?,[用途]=?,[完了日時列]=?,'
              '[スケジュール除外]=?,[開始日時列]=?,[完了の条件]=?,[持ち帰る値]=?,[更新者ID]=?,[更新日時]=Now() '
              'WHERE [結合ID]=?',vals+[int(jid)])
  c.commit();return int(jid)
 cur.execute('INSERT INTO [クエリ結合マスタ] ([結合名],[対象データソース],[対象テーブル],'
             '[相手データソース],[相手テーブル],[突合キーJSON],[取り込む列JSON],[接頭辞],'
             '[複数一致],[表示順],[有効],[結合方法],[用途],[完了日時列],[スケジュール除外],'
             '[開始日時列],[完了の条件],[持ち帰る値],[更新者ID],[登録者ID],[登録日時],[更新日時]) '
             'VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,Now(),Now())',vals+[uid])
 c.commit()
 return int(cur.lastrowid)

# ---- 旧い突合キーの移行(§9.367) ---------------------------------------
# §9.364では`データソースマスタ[突合キー]`が突合キーの並びを1つ持ち、§9.365は
# それを「保存されていない既定の1件」としてこのエンジンへ乗せた。**保存されて
# いないものは編集も削除もできない**（利用者の指摘「固定されてしまい実績の
# クエリが修正できません」）ので、**一度きりの移行で普通の1行にする**。
# 移したあとは他の結合とまったく同じ——編集・複製・削除ができる。
FINISH_JOIN_MIGRATED_KEY='__finish_join_migrated__'
# 移行で作る行の名前。**現場が見て意味の分かる名前**にする（`結合12`のような
# 通し番号だと、何のための行か開くまで分からない）。
FINISH_JOIN_MIGRATED_NAME='実績突合'

def migrate_finish_join(c,work_key,actual_key,keys,finish_column=''):
 """旧い突合キーを、クエリ結合マスタの「完了突合」1行へ移す。

 戻り値は作った結合IDか None。**何度呼んでも同じ**（目印があれば何もしない）。

 移さないのは次のとき——いずれも**目印は立てる**（次に開くたびに試し続けない）:
  ・役割「仕掛」か「実績」が無い（突合そのものが成り立たない）
  ・突合キーが1つも無い
  ・既に完了突合の行がある（利用者が自分で作った。そちらが正）
 """
 if path_config_rows(c).get(FINISH_JOIN_MIGRATED_KEY):
  return None
 ensure_query_join_table(c)
 made=None
 have=[d for d in query_joins(c,include_disabled=True)
       if str(d.get('purpose') or '')==QUERY_JOIN_PURPOSE_FINISH]
 names=[str(k or '').strip() for k in (keys or []) if str(k or '').strip()]
 if work_key and actual_key and names and not have:
  # **名前がぶつからないようにする**——同じ名前は1つだけ（`query_join_save`が
  # 弾く）ので、移行が例外で止まると目印も立たず毎回試すことになる。
  used={str(d.get('name') or '') for d in query_joins(c,include_disabled=True)}
  name=FINISH_JOIN_MIGRATED_NAME
  n=2
  while name in used:
   name=f'{FINISH_JOIN_MIGRATED_NAME}{n}';n+=1
  made=query_join_save(c,{
   'name':name,'left':work_key,'leftTable':'','right':actual_key,'rightTable':'',
   # 旧い設定は**左右で同じ列名**しか持てなかった（それがこの移行の動機）。
   'keys':[{'left':k,'right':k} for k in names],
   'columns':[],'prefix':'','multi':'first','kind':QUERY_JOIN_KIND_DEFAULT,
   'purpose':QUERY_JOIN_PURPOSE_FINISH,
   'finishColumn':(finish_column if finish_column in names else ''),
   'useInSchedule':True,'order':0,'enabled':'有効'},'migrate:finish-join')
 set_path_config(c,FINISH_JOIN_MIGRATED_KEY,'done','migrate:finish-join')
 return made

# ---- BOX実績の突合の登録(§9.595、一度きり) ----------------------------
# 利用者の指示「『ﾛｯﾄ番号』、『鋳造番号』、『BOX番号』をキーとして突合せを行い、データを取得する。
# 取得したデータの中から、『BOX実績_作業開始_日付』と『BOX実績_作業終了_日付』を使って作業時間を
# 登録し、完了データへ移行する」。**一度きり**——作ったあとは普通の1行で、マスタ管理 > クエリ結合で
# 直せる（§9.367で「固定されて直せない」を撤回したのと同じ作法）。
BOX_ACTUAL_JOIN_KEY='__box_actual_join_registered__'
BOX_ACTUAL_JOIN_NAME='BOX実績突合'
BOX_ACTUAL_JOIN_KEYS=(('ロット番号','ﾛｯﾄ番号'),('鋳造番号','鋳造番号'),('BOX番号','BOX番号'))
BOX_ACTUAL_START_COLUMN='BOX実績_作業開始_日付'
BOX_ACTUAL_FINISH_COLUMN='BOX実績_作業終了_日付'

def migrate_box_actual_join(c,work_key,actual_key):
 """BOX実績の完了突合を1行作る。戻り値は作った結合IDか None。

 仕掛か実績の置き場が無ければ**目印を立てずに**戻る（揃った起動で作る）。既に同じ相手の
 完了突合があれば作らない（利用者が自分で作った行が正）。"""
 if path_config_rows(c).get(BOX_ACTUAL_JOIN_KEY):return None
 if not work_key or not actual_key:return None
 ensure_query_join_table(c)
 joins=query_joins(c,include_disabled=True)
 made=None
 if not any(d.get('purpose')==QUERY_JOIN_PURPOSE_FINISH and d.get('right')==actual_key for d in joins):
  used={str(d.get('name') or '') for d in joins}
  name=BOX_ACTUAL_JOIN_NAME;n=2
  while name in used:
   name=f'{BOX_ACTUAL_JOIN_NAME}{n}';n+=1
  made=query_join_save(c,{
   'name':name,'left':work_key,'leftTable':'','right':actual_key,'rightTable':'',
   'keys':[{'left':l,'right':r} for l,r in BOX_ACTUAL_JOIN_KEYS],
   'columns':[],'prefix':'','multi':'first','kind':QUERY_JOIN_KIND_DEFAULT,
   'purpose':QUERY_JOIN_PURPOSE_FINISH,
   'finishColumn':BOX_ACTUAL_FINISH_COLUMN,'startColumn':BOX_ACTUAL_START_COLUMN,
   # 持ち帰るのは作業時間に使う2つの列だけ（§9.605。仕掛の一覧へ何も足さない）。
   'finishWhen':'hit','take':'times','useInSchedule':True,'order':0,'enabled':'有効'},'migrate:box-actual')
 set_path_config(c,BOX_ACTUAL_JOIN_KEY,'done','migrate:box-actual')
 return made

def query_join_delete(c,jid):
 """1件消す。**本当に消す**——無効にするだけの行が溜まると、どの結合が
 効いているのかを毎回読んで確かめることになる(有効/無効は別に持つ)。"""
 if QUERY_JOIN_TABLE not in tables(c):return 0
 cur=c.cursor()
 cur.execute('DELETE FROM [クエリ結合マスタ] WHERE [結合ID]=?',[int(jid)])
 n=cur.rowcount;c.commit()
 return n
