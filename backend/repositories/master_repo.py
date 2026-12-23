"""master_repo.py: 各種マスタのデータアクセス層。

Python に残るのは**読む側**だけ: 設備マスタの列（区分・使わない入力内容・最大条数）と選択履歴。アクセス権限と書込の門は
Rust（`access_repo.rs`・`master_guard.rs`・§9.808）。書くのは表ごとに Rust の1か所（`desktop/core/src/` の `*_master.rs` ほか）で、
クエリ結合の書き手も Rust の`join_write.rs`へ移した（§9.804）。
"""
from ..db_access import tables, cols, qi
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
# 並びは測定画面の一覧と同じ。添え書きと「外したら何が起きるか」は Rust の`equipment_master.rs`が持つ（§9.782）。
MEASURE_ITEM_KEYS=('全長','寸法・外観','板厚・板幅','ラテラルボー','バリ','テレスコープ','巻ずれ','フラットネス')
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
 「保存できる形へ直す」だけで、断りの文はルートが出す（§9.324 と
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


# ========================================================================
# 移行が済んでアプリがもう読まない表（オペレータ・機器・スプール種別・内径種別・バリ揃え・コイル止め・勤務形態）の一覧は
# Rust の`master_tables.rs`の`RETIRED`の1か所。元の6マスタから選択肢への1度だけの移行も Rust の`operation_choice.rs`（§9.783）。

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
