"""master_repo.py: 各種マスタのデータアクセス層。

Python に残るのは**読む側**だけ: 設備マスタの列（区分・使わない入力内容・最大条数）・アクセス権限（権限の計算と
書込を通すかの判定）・選択履歴。書くのは表ごとに Rust の1か所（`desktop/core/src/` の `*_master.rs` ほか）で、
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


def master_edit_cap(role):
 """その区分に**付与できる上限**。画面の選択欄もこれで絞る。"""
 return ROLE_MASTER_EDIT_CAP.get(normalize_role(role),MASTER_EDIT_HIDDEN)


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
 # ダッシュボードの組み・セット(§9.628)。置き場ごとの門は`dash_store.rs`の`Who::gate()`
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

def normalize_identity_part(value):
 import unicodedata
 return unicodedata.normalize('NFKC',str(value or '')).strip().upper()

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
 （端末ごとの登録上の区分を引くのは Rust の`roles::registered_role`・§9.788）。"""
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
