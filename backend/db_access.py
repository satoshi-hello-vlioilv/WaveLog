"""db_access.py: SQLiteデータベースへの接続と共通ヘルパ。

- DBS: 画面から選択できるデータベース(仕掛/品質/マスタ)の定義
- MEAS_DB: 測定データのバックアップ先(db/records.sqlite3)
- connect/cols/tables/qi: 接続とスキーマ操作の基本関数(SQLite専用)
- パス設定マスタ: 仕掛/品質データの読み込み先・スケジュール共有パス等、
  アプリ運用中に変わり得るパス/間隔設定をdb/master.sqlite3側で管理する
  (旧config/local.json。詳細は下記「パス設定マスタ」節を参照)
- 監査列(登録者ID/更新者ID)とバックアップテーブルの整備

仕掛(SIKALOTNOW)・品質データ(SIKALOTDEF)は工場側の別システムが所有・書込する
読み取り専用だが、接続先は実機を含め全てSQLiteへ統一した(Access接続は廃止)。旧記述:
読み取る。一方、マスタ(オペレータ/設備/フィルタ等)と測定データバックアップは
本アプリ自身が読み書きするローカルストアのため、SQLite(db/フォルダ)へ移行した。
"""
from pathlib import Path
import hashlib
import json as _json
import threading
import time
from urllib.parse import urlencode

from . import core_call, paths
from .textnorm import normalize_equipment_name
from .paths import configured_path, local_config_error
from .logging_setup import app_logger
from .quiet import quiet
# SQLiteの入出力そのもの（接続・列・後から足す列）は backend/sqlite_io.py が持つ
# （§9.329）。ここから名前を再公開しているのは、`db_access.connect(...)` 等で
# 呼んでいる既存の約100箇所を1つも書き換えないため。**新しく書くコードは
# sqlite_io から直に読むこと**——置き場の答え（DBS・パス設定マスタ）が要らない
# のに db_access を読み込むと、分けたはずの輪が戻る。
from .sqlite_io import (  # noqa: F401 既存の呼び出し互換のための再公開（§9.329）
 qi,path_exists_safe,_sqlite_ro_uri,connect,
 invalidate_cols_cache,cols,tables,add_missing_columns,ensure_audit_columns)

# DBの置き場所は既定でAPP_ROOT/db。config/local.jsonの"db_dir"で上書き可能
# (未配置なら従来どおり)。個別ファイルの上書きはDBS['MASTER']['path']/
# MEAS_DBの設定時にconfigured_pathで別途反映する。
# ここ(db_dir/master_db_path/records_db_path)だけは、下記「パス設定マスタ」
# (db/master.sqlite3側)へ移行できない。マスタDB自体の置き場所を決める値を
# そのマスタDBの中に保存すると、読みに行く先が分からないまま読みに行く
# (鶏と卵)になるため、この3つに限り引き続きconfig/local.jsonが唯一の
# 設定手段(起動時に一度だけ読む、ブートストラップ専用の最小限のファイル)。
DB_DIR=paths.db_dir()
# 作り直せるファイル(共有からの写し・スケジュールの作業コピー)の置き場は
# DB_DIRとは別に決まる(§9.109)。DB_DIRが共有/クラウド同期フォルダーの上
# だと、Windowsでは置き換えが拒まれて更新できなくなるため、その場合だけ
# 自動でユーザー別のローカル領域へ逃がす。**本物のデータ(マスタ・測定
# データ)はDB_DIRのまま**——黙って移すと、同期されているつもりのデータが
# 同期対象から外れる。
WORK_DIR=paths.work_dir()
# デモモードでは本物の共有（社内サーバー）へ向かわせない——相対で書かれた読み先もデモの置き場の中で引く（§9.737）。
SIKA_DIR=paths.demo_root()/'source' if paths.demo_active() else Path(r"\\Nlmsrvngy03\Read\【New】仕掛\台帳")
class NotCopiedYet(RuntimeError):
 """共有の元を、まだ手元へ写せていない（共有は直接読まない・R8）。文はそのまま画面へ出す。"""

def mirror_enabled():
 """写して読むかどうか（パス設定マスタ`db_mirror_enabled`・既定は有効）。切っていれば元を直に読むので Rust を呼ばない。"""
 v=str(path_config_value('db_mirror_enabled','auto') or 'auto').strip().lower()
 return v not in ('off','no','false','0')

# `cfg()`は1つの操作で数千回呼ばれる熱い経路（実測 5041回/45秒・Rust への往復は1回8.6ms）。見つかった写しの場所だけを
# 短く覚える。古い世代のファイルは読み手が読み終えるまで残る（§9.108）ので、この間に台帳が進んでも読める。
MIRROR_SEEN_SEC=1.0
_mirror_seen={}

def mirror_read(key,remote):
 """実際に読む場所と、写せていない理由の文 -> (Path or None, 文)。写しを作るのは Rust の写す係（§9.664）。
 起動して最初の周回が済むまでは待つ（前回の起動の写しを出さない）。写しがまだ無ければ None（共有は直接読まない）。"""
 if not mirror_enabled() or not core_call.has_road():return Path(remote),''   # 道が無い＝写す係がいない使い方（窓・網の入口では必ず有る）
 ck=(key,str(remote))
 hit=_mirror_seen.get(ck)
 if hit and time.monotonic()<hit[0]:return hit[1],''
 status,doc=core_call.get_json('/__core/mirror/read-path',urlencode({'key':key,'remote':str(remote)}),timeout=40.0)
 if status!=200:raise core_call.CoreUnavailable(f'写しの場所を引けません（{status}）')
 p=doc.get('path')
 if not p:return None,str(doc.get('text') or '')   # 写しが無い答えは覚えない（できたらすぐ読む）
 _mirror_seen[ck]=(time.monotonic()+MIRROR_SEEN_SEC,Path(p))
 return Path(p),''

def mirror_local(key,remote):
 """`mirror_read()`の写し。まだ無ければ`NotCopiedYet`（文は画面へそのまま出す）。"""
 p,text=mirror_read(key,remote)
 if p is None:raise NotCopiedYet(text)
 return p


def mirror_post(path,body=None,timeout=60.0):
 """写す係への書き込み系の呼び出し（再読込・今すぐ確かめる・書いたファイルを知らせる・起こす）。答えの JSON を返す。"""
 if not core_call.has_road():return {}
 _mirror_seen.clear()   # 写し直しや書いたファイルの知らせのあとは、場所を聞き直す
 status,_h,raw=core_call.call('POST',path,'',_json.dumps(body or {}).encode('utf-8'),{'Content-Type':'application/json'},timeout=timeout)
 try:return _json.loads(raw.decode('utf-8'))
 except ValueError as e:raise core_call.CoreUnavailable(f'写す係の答えが JSON ではありません（{path}・{status}）') from e

def records_door(route,body,timeout=60.0):
 """測定記録（`[Web測定バックアップ]`）の書く口（`POST /__core/records/…`・書くのは Rust の`records_store.rs`の1か所・§9.776）。
 書く先のファイル（`path`）は呼び手が決めて渡す。**届かない・断られたときは例外**（保存の失敗として画面へ返る）。"""
 if not core_call.has_road():raise RuntimeError('書き込み役（Rust）に届きません。アプリを開き直してください。')
 status,_h,raw=core_call.call('POST',route,'',_json.dumps(body,ensure_ascii=False).encode('utf-8'),{'Content-Type':'application/json'},timeout=timeout)
 try:out=_json.loads(raw.decode('utf-8'))
 except ValueError as e:raise RuntimeError(f'書き込み役の答えが JSON ではありません（{route}・{status}）') from e
 if status!=200 or not isinstance(out,dict) or not out.get('ok'):
  raise RuntimeError(str((out or {}).get('error') or f'書き込みに失敗しました（{route}・{status}）') if isinstance(out,dict) else f'書き込みに失敗しました（{route}・{status}）')
 return out


def cfg(k):
 """そのデータソースの設定。**読む場所は写し(あれば)を指す**(§9.89)。

 共有上の .sqlite3 は別PCの別アプリが更新しており、直接読むと更新と
 重なったときに正しく読めない。Rust の写す係（§9.664）が手元へ写しているので、
 読むときはそちらを見る。設定として保存されている元のパスは
 ['path_remote'] に残す(パス設定画面・接続診断はこちらを使う)。"""
 if k not in DBS:
  # **何が正しいのかまで書く。** 以前は「不正です」だけを返しており、
  # データソースマスタでキーを変えた端末では、左メニューに残った古いキーの
  # ボタンがこの文言だけを出して原因に辿り着けなかった(実機で発生)。
  raise ValueError(f'データベース指定が不正です（指定: {k or "(空欄)"} / '
                   f'選べるのは: {"、".join(DBS)}）。'
                   'マスタ管理 > データソースの「キー」と合っているか確認してください。')
 entry=DBS[k]
 if entry.get('role')!='readonly':return entry
 if entry.get('pattern'):
  # 設備ごとのファイル(§9.595)。**フォルダは1つの表として開けない**——読むのは Rust の`tables::cfg_for_key()`。
  raise ValueError(f'データソース「{entry.get("label") or k}」は設備ごとのファイルです'
                   f'（フォルダ「{entry["path"]}」・型「{entry["pattern"]}」）。'
                   '一覧としては開けません（完了突合の相手として使います）。')
 # **共有は直接読まない**（§9.582・docs/SHARED_READ.md の R8）。写しがまだ無ければ理由を言って断る
 # （以前は写しが無い・引けないと共有の元を返していた＝DataRelay の置き換えを止めうる読み方）。
 local=mirror_local(k,entry['path'])
 if Path(local)==Path(entry['path']):return entry
 out=dict(entry);out['path_remote']=entry['path'];out['path']=Path(local);out['mirrored']=True
 return out


# 旧い置き場からの引き継ぎ(`resolve_local_db`)と、設定値→DBファイル(`resolve_db_file`)は
# `paths`が答える(§9.497の追補3。読み込んでも何も起きない置き場へ移した)。
from .paths import DB_FILE_SUFFIXES, resolve_db_file, resolve_local_db  # noqa: F401 既存の呼び出し互換のための再公開

# ブートストラップ設定(config/local.json)を**読めなかったことを黙らせない**
# (§9.271、利用者の報告「master_db_pathを書いたのに正しく読み込んでいない」)。
# ここは値を実際に使う場所なので、効いていないことに気づける唯一の場所。
_LOCAL_CFG_ERROR=local_config_error()
if _LOCAL_CFG_ERROR:
 app_logger().warning('%s この端末の置き場は既定のままで動いています。',_LOCAL_CFG_ERROR)


# マスタDB(db/master.sqlite3)自体の置き場所はブートストラップ専用設定
# (db_dir/master_db_path、上記参照)でのみ決まる。ここで先に確定させておく
# ことで、以降のパス設定マスタ読み込み(_master_path_config等)がこの値を
# 使える。
_MASTER_PATH_CONFIGURED=paths.master_db_file()
# マスタを共有に置いたときは**手元の写しを読む**(§9.263)。共有でなければ
# 設定どおりのパスがそのまま返るので、手元に置いている端末は何も変わらない。
# **ここで1回だけ差し替える**——以降のコードは今までどおり`_MASTER_PATH`
# （＝`DBS['MASTER']['path']`）を開けばよく、72箇所を書き換えずに済む。
from . import master_share as _master_share
from . import path_config as _path_config
_MASTER_PATH=_master_share.configure(_MASTER_PATH_CONFIGURED)
MEAS_DB=resolve_db_file(configured_path('records_db_path'),'records.sqlite3') or resolve_local_db('records.sqlite3',['測定データ.sqlite3','Measurement.sqlite3'])
# 共有スケジュールDBのローカル作業コピー。**共有から取り直せる**ので
# WORK_DIR側(§9.109)。毎回の取得で丸ごと置き換えるため、共有・クラウド
# 同期フォルダーの上にあると置き換えを拒まれる(§9.108)。
SCHEDULE_CACHE_PATH=WORK_DIR/'schedule_cache.sqlite3'

# ========================================================================
# パス設定マスタ（仕掛/品質データの読み込み先・共有パス等の運用設定）
#  - 旧config/local.json相当。マスタ管理画面(master-maint.jsの
#    MASTER_DEFS、key:pathConfig)から編集できるよう、db/master.sqlite3の
#    テーブルとして持つ(他の各種マスタと同じくキー1件=1行、値の無い項目は
#    行自体が無い＝既定値を使う、という互換ポリシー)。
#  - 本来ならbackend/repositories/master_repo.pyへ置く各種マスタと同じ
#    層だが、ここに置く（master_repo.pyへ置けない）理由: このモジュール
#    自身が起動直後にDBS/MEAS_DB等の接続先パスを1回だけ確定させる必要が
#    あり、master_repo.pyはdb_accessに依存する側(逆方向)のため、
#    db_access.py→master_repo.pyの参照は循環importになってしまう。
#  - 書くのは Rust（画面からの保存は`path_config_write.rs`・起動のときの用意は`startup.rs`）。ここは読むだけ。
# ========================================================================
# 起動時に1回だけ決まる物（接続先）は`_PATH_CONFIG`、呼ぶたびに読み直す物は`path_config_value()`。鍵の顔ぶれは Rust の
# `path_config_write.rs`が持つ。

# 表の読み方の答えは`path_config`の1箇所（読み込んでも何も起きない置き場・§9.497の追補3）。
from .path_config import rows as path_config_rows  # noqa: E402 既存の呼び出し互換のための再公開

def _master_path_config():
 """db/master.sqlite3のパス設定マスタを読み込む。ファイル/テーブルが
 まだ無ければ空(新規環境・未設定時は上書き無し=既定動作のまま)。読み方は`path_config.read()`。"""
 return _path_config.read(_MASTER_PATH)

def path_config_value(key,default=None):
 """マスタDBから都度読み直して1項目を返す（間隔・入切など、再起動なしで効く設定）。
 呼ぶたびにマスタを開き直すので、頻繁に呼ぶ用途には使わない。接続先は起動時に決まった値（DBS 等）を使うこと。"""
 v=_master_path_config().get(key)
 return v if v not in (None,'') else default

# ========================================================================
# データソースマスタ（§9.79）
# ------------------------------------------------------------------------
# 「RNEから抽出して .sqlite3 を作り、それを一覧として読む」というのが、
# 参照データの唯一の作られ方。以前はその1本の流れが3箇所に分かれて
# ハードコードされていた:
#   ・何を抽出するか        rne_scheduler.JOBS
#   ・どこへ書くか          JOBS[].output
#   ・どこを読むか          db_access.DBS[].path
# 増やすには3箇所を直す必要があり、しかも**抽出先と読込先を別々に書ける**
# ため「抽出しているのに読まない」状態が作れてしまった。
# 1行=1データソースにして、作る側と読む側を隣り合う欄に置く。
#
# パス設定マスタと同じくここ(db_access.py)に自己完結させる。master_repo.py
# は db_access に依存する側なので、あちらへ置くと循環importになる。
# ========================================================================
DATA_SOURCE_TABLE='データソースマスタ'
# ---- 役割(§9.87) -------------------------------------------------------
# 「どれが作業対象の一覧(仕掛)で、どれが品質データか」を**1行の設定として
# 持つ**。以前はキーの文字列そのもの('SIKALOTNOW'/'SIKALOTDEF')を全画面で
# 直接比較しており、マスタでキーを変えると
#   ・左メニューに古いキーのボタンが残って「データベース指定が不正です」
#   ・測定/予定の列・品質データ結合・条割の再検索が黙って消える
# という壊れ方をした(実機で発生)。役割で判定すれば、キーは利用者が自由に
# 付けてよい**ただの識別子**に戻る。
#
# **役割は「読むかどうか」ではなく「何として使うか」**(§9.193、利用者の指示
# 「今までのようにデータを読むだけで終わらず、使うかどうか、どのデータとして
# 使うかを選択できることで幅を広げたい」)。読むだけの行は「その他」のまま
# 一覧に出る——役割を付けた行だけが、測定・予定投入・スケジュール本体という
# **決まった役目**に就く。
PURPOSE_WORK='仕掛'          # 作業対象の一覧。測定・予定投入の対象
PURPOSE_QUALITY='品質'       # 品質データ
PURPOSE_ACTUAL='実績'        # 前工程の実績(§9.364)。仕掛から消えたロットの行き先
PURPOSE_SCHEDULE='スケジュール'  # 作業予定の本体(共有スケジュールDB)
PURPOSE_OTHER=''             # その他(一覧として見るだけ)
DATA_SOURCE_PURPOSES=(PURPOSE_WORK,PURPOSE_QUALITY,PURPOSE_ACTUAL,PURPOSE_SCHEDULE,PURPOSE_OTHER)
# 旧い呼び名(§9.193)。書き換えるのは Rust（起動のとき）。書き換え前の行を読む道があるので、読む側にも別名を置く。
_PURPOSE_ALIASES={'作業':PURPOSE_WORK}

def normalize_purpose(raw):
 """保存値・画面からの入力を今の呼び名へ寄せる。知らない値は「その他」。"""
 v=str(raw or '').strip()
 v=_PURPOSE_ALIASES.get(v,v)
 return v if v in DATA_SOURCE_PURPOSES else PURPOSE_OTHER

# 既定の2件（マスタを読めないときの保険）。種として入れるのは Rust の`startup.rs`で、中身は`datasource::default_sources()`と同じ。
_DEFAULT_DATA_SOURCES=(
 {'key':'SIKALOTNOW','label':'仕掛（現在）','rne':'SIKALOTNOW.RNE','table':'仕掛',
  'output':'sikalotnow.sqlite3','share':'SIKALOTNOW.sqlite3','preferred':'仕掛','order':10,
  'purpose':PURPOSE_WORK},
 {'key':'SIKALOTDEF','label':'品質データ','rne':'SIKALOTDEF.RNE','table':'仕掛',
  'output':'sikalotdef.sqlite3','share':'SIKALOTDEF.sqlite3','preferred':'仕掛','order':20,
  'purpose':PURPOSE_QUALITY},
)

# ---- 読み方(§9.168) ---------------------------------------------------
# 「このデータソースをどこから読むか」を**行ごとに**持つ。
#   ''      … 指定なし。全体設定(参照データの取得元)に従う（従来どおり）
#   'share' … 共有フォルダの .sqlite3 をそのまま読む（RNEを使わない）
#   'rne'   … この端末でRNEから抽出した出力ファイルを読む
# **RNEが無い端末・現場がある**（利用者の指摘）ので、全体スイッチ1つで
# 全ソースの読み方が決まる作りをやめた。空欄を残してあるのは、既に動いて
# いる環境の挙動を1つも変えないため。
READ_MODE_AUTO=''
READ_MODE_SHARE='share'
READ_MODE_RNE='rne'
# パス設定マスタの個別上書き(<キー>_path)が入っているときだけ名乗る、
# 画面向けの4つ目の呼び名。**保存値ではない**(上書きの有無で決まる)。
READ_MODE_DIRECT='direct'
DATA_SOURCE_READ_MODES=(READ_MODE_AUTO,READ_MODE_SHARE,READ_MODE_RNE)

def _read_mode_value(raw,key=''):
 v=str(raw or '').strip().lower()
 if v in DATA_SOURCE_READ_MODES:return v
 if v:
  app_logger().warning('データソースマスタの読み方(%r, キー=%s)は%sのいずれでもないため'
                       '「全体設定に従う」として扱います。',v,key,
                       '/'.join(x or '空欄' for x in DATA_SOURCE_READ_MODES))
 return READ_MODE_AUTO

def data_source_rows(c,include_disabled=False):
 """{キー: 設定}のリスト。テーブルが無ければ空(読み取り専用接続からも
 安全に呼べるよう、CREATEはしない)。

 **同じキーの行が2つあったら後の行は捨てる。** DBS は辞書なので黙って
 片方に潰れ、画面には2つ並ぶ(=どちらを押しても同じものが出る)という
 分かりにくい状態になるため、読む時点で1つに決めて警告を残す。"""
 if DATA_SOURCE_TABLE not in tables(c):return []
 have=({n for n in cols(c,DATA_SOURCE_TABLE)})
 has_purpose='役割' in have
 has_mode='読み方' in have
 has_listed='一覧表示' in have
 has_match='突合キー' in have
 has_pattern='ファイル名の型' in have
 cur=c.cursor()
 cur.execute('SELECT [ソースID],[キー],[表示名],[RNEファイル],[抽出テーブル],[出力ファイル],'
             '[共有パス],[既定テーブル],[表示順],[有効],'
             +('[役割]' if has_purpose else "''")+','
             +('[読み方]' if has_mode else "''")+','
             +('[一覧表示]' if has_listed else 'NULL')+','
             +('[突合キー]' if has_match else "''")+','
             +('[ファイル名の型]' if has_pattern else "''")+' FROM [データソースマスタ] '
             'ORDER BY [表示順],[キー]')
 out=[];seen={}
 for r in cur.fetchall():
  active=True if r[9] is None else bool(r[9])
  key=str(r[1] or '').strip()
  if not key or (not active and not include_disabled):continue
  if key in seen:
   app_logger().warning('データソースマスタにキー%rの行が複数あります。表示順が先のソースID=%s'
                        'を使い、ソースID=%sは読み飛ばしました。',key,seen[key],r[0])
   continue
  seen[key]=r[0]
  purpose=normalize_purpose(r[10])
  if purpose==PURPOSE_OTHER and str(r[10] or '').strip():
   # 想定外の値は「その他」として扱う(勝手に作業対象へ昇格させない)。
   app_logger().warning('データソースマスタの役割(%r, キー=%s)は%sのいずれでもないため'
                        '「その他」として扱います。',str(r[10]).strip(),key,
                        '/'.join(x or '空欄' for x in DATA_SOURCE_PURPOSES))
  out.append({'id':r[0],'key':key,'label':str(r[2] or '').strip() or key,
              'rne':str(r[3] or '').strip(),'table':str(r[4] or '').strip() or '仕掛',
              'output':str(r[5] or '').strip(),'share':str(r[6] or '').strip(),
              'preferred':str(r[7] or '').strip(),'order':int(r[8] or 0),'active':active,
              'purpose':purpose,'mode':_read_mode_value(r[11],key),
              # 空欄＝出す。役割「仕掛」だけは隠せない（隠すと主画面が消える）。
              'listed':(True if r[12] is None else bool(r[12])) or purpose==PURPOSE_WORK,
              # 実績との突合キー(§9.364)。空欄は既定として読む側が補う。
              'matchKeys':str(r[13] or '').strip(),
              # 設備ごとのファイルの型(§9.595)。空欄＝1つのファイル。
              'filePattern':normalize_file_pattern(r[14])})
 return out

def _master_data_sources():
 """データソースマスタの行を**読むだけ**。種を入れるのは Rust の`startup.rs`（窓は Python を起こす前に済ませる・§9.806）。
 表がまだ無ければ空を返し、呼び出し側が`_DEFAULT_DATA_SOURCES`（種と同じ中身）へ落ちる。"""
 try:
  if not _MASTER_PATH.exists():return []
  with connect(_MASTER_PATH,True) as c:
   return data_source_rows(c)
 except Exception as e:
  app_logger().warning('データソースマスタを読めませんでした(既定の2件で続行します): %s',e)
  return []

_VALID_SIKALOT_SOURCES=('network','local')
# プロセス起動時に1回だけ読み込むスナップショット（接続先を決める項目はこれを使う。変更は再起動から効く）。
_PATH_CONFIG=_master_path_config()
def _static_path_cfg(key,default=None):
 v=_PATH_CONFIG.get(key)
 return v if v not in (None,'') else default

_sikalot_source_raw=_static_path_cfg('sikalot_source')
if _sikalot_source_raw and _sikalot_source_raw not in _VALID_SIKALOT_SOURCES:
 app_logger().warning('パス設定マスタのsikalot_source(%r)は"network"/"local"以外の値のため、既定のnetworkとして扱います。',_sikalot_source_raw)
 _sikalot_source_raw=None
# ---------- 設備ごとのファイル（§9.595、利用者の指示） ----------
# 「実績_LS4.sqlite3といったような、『実績_＊＊＊.sqlite3』の＊＊＊が設備名となるファイルを検索
#  設備名が一致するものを突合せ対象とし」
# データソースの行が**ファイル名の型**（`{設備}`を1つ含む）を持つと、その行の置き場はフォルダになり、
# 型に合うファイルが設備ごとに1つずつの読み先になる。
# ここは型の答えだけで、フォルダの一覧と設備で引く道は Rust の`tables.rs`（§9.595・§9.710）。
EQUIPMENT_TOKEN='{設備}'
FILE_PATTERN_MAX=80
def normalize_file_pattern(raw):
 """保存値・画面からの入力を型へ寄せる。`{設備}`がちょうど1つ・拡張子が DB のものだけを型と認める
 （それ以外は空＝1つのファイル）。全角の括弧で打っても通るよう`｛設備｝`も読む。"""
 v=str(raw or '').strip().replace('｛','{').replace('｝','}')[:FILE_PATTERN_MAX]
 if v.count(EQUIPMENT_TOKEN)!=1 or '/' in v or '\\' in v:return ''
 if not v.lower().endswith(DB_FILE_SUFFIXES):return ''
 return v

# 仕掛(SIKALOTNOW)・品質データ(SIKALOTDEF)の読み込み元は既定でネットワーク
# 共有上のAccessファイル(工場側システムが所有)だが、パス設定マスタの
# "sikalot_source"="local"にすると、WaveLog自身がRNE経由で定期的に抽出・
# 更新するローカルSQLite3(db/sikalotnow.sqlite3・db/sikalotdef.sqlite3、
# backend/rne_scheduler.pyが背景スレッドで更新)を読む運用に切り替えられる。
# ネットワーク共有への到達性が無い/不安定な環境向けの切替で、2つのDBを
# まとめて1つのスイッチで切り替える(個別切替は用途が無いため)。
SIKALOT_SOURCE='local' if _sikalot_source_raw=='local' else 'network'
# "sikalotnow_path"/"sikalotdef_path"による明示的な上書き(検証用に手元へ
# 複製したファイルを指す、等)はsikalot_sourceの切替より常に優先する
# (従来からの開発/検証用の上書き挙動を変えないため)。上書き先の拡張子が
# .sqlite3等であれば自動的にSQLiteとして接続する(_engine_for)。
def source_override_key(key):
 """そのデータソースの読み込み先を個別に上書きする、パス設定マスタのキー
 （§9.163）。**データソースを増やしても増える**——固定の2件を書き並べない
 ため、名前はキーから機械的に作る。"""
 return f"{str(key or '').lower()}_path"

def _source_override(entry,cfg_map=None):
 """パス設定マスタの個別上書き(<キー>_path)。**常に最優先**で、検証用に
    手元の複製へ向ける従来の仕掛け(tests/run_all.sh もこれで差し替える)。"""
 # cfg_map を渡すとその設定で計算する（マスタ管理が「再起動したらどこを
 # 読むか」を先に見せるため。省略＝プロセス起動時に確定した設定）。
 return str((cfg_map.get(source_override_key(entry['key'])) if cfg_map is not None
             else _static_path_cfg(source_override_key(entry['key']))) or '').strip()

def source_read_mode(entry,cfg_map=None):
 """このデータソースを**どこから読むか**を1語で答える(§9.168)。
    'direct'/'rne'/'share' のいずれかで、**画面もサーバーもこの1箇所を見る**
    ——判定が散ると「画面には共有と出ているのに実際はRNEの出力を読む」と
    いう食い違いが起きる(§9.87でキー文字列の直接比較が実際にそうなった)。
    行に指定が無ければ全体設定(参照データの取得元)から決める。"""
 if _source_override(entry,cfg_map):return READ_MODE_DIRECT
 mode=_read_mode_value(entry.get('mode'),entry.get('key',''))
 if mode:return mode
 return READ_MODE_RNE if SIKALOT_SOURCE=='local' else READ_MODE_SHARE

def _source_path(entry,cfg_map=None):
 """1件のデータソースが「今どこを読むか」を決める。優先順位は
    (1) パス設定マスタの個別上書き(<キー>_path。常に最優先)
    (2) 行の読み方が 'rne' なら 出力ファイル / 'share' なら 共有パス
    (3) 指定が無ければ 全体設定(sikalot_source)から決める
    (4) 指定した側が空欄なら、もう片方で読む(設定の途中でも一覧を出す)
    相対パスは、出力ファイルは db/、共有パスは仕掛の共有フォルダを基点にする
    (現場は「ファイル名だけ」を入れることが多く、絶対パスを強制すると
    設定の手間と打ち間違いが増えるため)。"""
 override=_source_override(entry,cfg_map)
 if override:return Path(override)
 local=entry.get('output') or ''
 share=entry.get('share') or ''
 mode=source_read_mode(entry,cfg_map)
 if mode==READ_MODE_RNE and local:
  p=Path(local);return p if p.is_absolute() else DB_DIR/p
 if mode==READ_MODE_SHARE and share:
  p=Path(share);return p if p.is_absolute() else SIKA_DIR/p
 if share:
  p=Path(share);return p if p.is_absolute() else SIKA_DIR/p
 if local:
  p=Path(local);return p if p.is_absolute() else DB_DIR/p
 return DB_DIR/f"{entry['key'].lower()}.sqlite3"

DATA_SOURCES=_master_data_sources() or [
 # マスタを読めなかった場合の保険。既定の2件で従来どおり動かす。
 {'key':d['key'],'label':d['label'],'rne':d['rne'],'table':d['table'],
  'output':d['output'],'share':d['share'],'preferred':d['preferred'],
  'order':d['order'],'active':True,'id':None,'purpose':d['purpose'],'listed':True}
 for d in _DEFAULT_DATA_SOURCES]

def _dbs_entry(s):
 """データソースの行 → このプロセスが読む設定（`DBS`の1件）。作り方はここ1箇所。"""
 return {"path":_source_path(s),"label":s['label'],"role":"readonly",
         "preferred":s.get('preferred') or s.get('table') or '仕掛',
         "purpose":s.get('purpose') or PURPOSE_OTHER,
         # 左メニューに並べるか(§9.193)。**読むこと自体は止めない**
         # ——結合の相手として引くのはこのフラグと無関係。
         "listed":bool(s.get('listed',True)),
         # 設備ごとのファイル(§9.595)。あれば`path`はフォルダで、読むのは Rust の`tables::cfg_for_key()`。
         "pattern":s.get('filePattern') or '',
         "engine":"sqlite","source":s}

DBS={s['key']:_dbs_entry(s) for s in DATA_SOURCES}
DBS["MASTER"]={"path":_MASTER_PATH,"label":"マスタ一覧","role":"master",
               "purpose":PURPOSE_OTHER,"listed":True,
               "preferred":"オペレータマスタ","engine":"sqlite"}

def _purpose_key(purpose):
 """その役割を担うデータソースのキー。無ければNone。
 **役割は1件だけ**(2件以上あってもどちらを使うか決められないので先頭)。"""
 hit=[s['key'] for s in DATA_SOURCES if (s.get('purpose') or PURPOSE_OTHER)==purpose]
 if len(hit)>1:
  app_logger().warning('データソースマスタに役割「%s」の行が%d件あります(%s)。'
                       '先頭の%sを使います。',purpose,len(hit),'/'.join(hit),hit[0])
 return hit[0] if hit else None

# 「仕掛」「品質」「実績」「スケジュール」がどのキーかは**ここだけが決める**。
# 画面・APIはキーの文字列を直接比較せず、この4つを参照すること(§9.87・§9.193・§9.364)。
WORK_DB_KEY=_purpose_key(PURPOSE_WORK)
QUALITY_DB_KEY=_purpose_key(PURPOSE_QUALITY)
ACTUAL_DB_KEY=_purpose_key(PURPOSE_ACTUAL)
SCHEDULE_DB_KEY=_purpose_key(PURPOSE_SCHEDULE)
if not WORK_DB_KEY:
 app_logger().warning('データソースマスタに役割「%s」の行がありません。'
                      '測定・予定投入の対象一覧が決まらないため、一覧は閲覧のみになります。'
                      'マスタ管理 > データソースで役割を選んでください。',PURPOSE_WORK)
# 閲覧用の追加複製先(パス設定マスタの"records_backup_export_path")。
# 未設定ならNoneのままで、複製を一切行わない(既定は現状維持)。複製は Rust の`records_export.rs`。
_records_backup_export_override=_static_path_cfg('records_backup_export_path')
RECORDS_BACKUP_EXPORT_PATH=Path(_records_backup_export_override) if _records_backup_export_override else None

# ---------- 測定データの置き場は設備ごとに1ファイル(§9.258) ----------
# 共有スペースを正とする運用では、測定データを**設備ごとに1ファイル**へ分ける。
# 1台の測定端末が担当するのは1設備なので、こうすると「1つのファイルを書くのは
# いつも1台だけ」が**構造として**成り立つ——クラウド同期で壊れるのは同じ
# ファイルを2台が変えたときだけなので、その条件そのものが消える(書込役を
# 立てる§9.192より強い。設定も要らない)。
#
#   <records_share_dir>\<設備>\records.sqlite3
#
# **ファイル名は据え置く**(`records.sqlite3`)。分ける手段はフォルダなので、
# 名前まで設備ごとにすると汎用性が落ちる(利用者の指示)。
#
# **未設定なら今までどおりMEAS_DB 1本**で、この節は何も変えない——現場で
# 動いている置き方を黙って変えないため(§9.251の「既定は今までどおり」と
# 同じ作法)。移行の途中でも、読む側は下記のとおり**旧い置き場も一緒に**
# 読むので、どちらに保存された記録も消えない。
_records_share_dir_override=_static_path_cfg('records_share_dir')
RECORDS_SHARE_DIR=Path(_records_share_dir_override) if _records_share_dir_override else None

# 置き場が決まっていない記録(設備を名乗らない古いレコード)の行き先。
# **捨てないこと**——設備を書き足す手立ては画面にしか無いので、隠すと
# 直しようが無くなる(§9.248 ⑥と同じ理由)。
RECORDS_UNSET_DIR_NAME='_未設定'
RECORDS_FILE_NAME='records.sqlite3'
# Windowsがフォルダ名に使えない文字。設備名は現場が付けるので、
# ここを通さないと**フォルダごと作れない設備**が出る(§9.240でシート名に
# ついて踏んだのと同じ罠)。
_RECORDS_BAD_CHARS='<>:"/\\|?*'

def _records_equipment_ident(equipment):
 # 設備の同一判定は**アプリ全体で1つ**(全角/半角のゆれを吸収する。§9.239 ⑥)。
 return normalize_equipment_name(equipment)

def records_dir_name(equipment):
 """設備名 -> その設備の測定データを置くフォルダ名。

 使えない文字は`_`へ落とし、**落としたときだけ**短い識別子を付ける
 ——落とすだけだと`A/B`と`A:B`が同じフォルダになり、**別の設備の測定
 データが1つのファイルに混ざる**。ふつうの設備名(`LS4`等)は素のまま。
 """
 ident=_records_equipment_ident(equipment)
 if not ident:return RECORDS_UNSET_DIR_NAME
 safe=''.join(('_' if (ch in _RECORDS_BAD_CHARS or ord(ch)<32) else ch) for ch in ident)
 safe=safe.rstrip(' .')  # Windowsは末尾の空白とピリオドを落とす
 if safe!=ident or not safe:
  safe=(safe or 'eq')+'-'+hashlib.sha1(ident.encode('utf-8')).hexdigest()[:6]
 return safe

def records_path_for(equipment,create=False):
 """その設備の測定データを**書き込む**ファイル。

 置き場が未設定なら今までどおりMEAS_DB(この端末のdb/records.sqlite3)。
 `create=True`のときだけフォルダを作る——**読む側では作らない**
 (存在しない設備のフォルダが読むたびに増える)。
 """
 if RECORDS_SHARE_DIR is None:return MEAS_DB
 d=RECORDS_SHARE_DIR/records_dir_name(equipment)
 if create:
  try:
   existed=d.is_dir()
   d.mkdir(parents=True,exist_ok=True)
   # **作ったときだけ**一覧の覚えを捨てる(毎回捨てると共有の走査が増える)。
   if not existed:invalidate_records_dirs_cache()
  except Exception as e:
   # 共有が不調でも**測定は続けられること**が最優先。手元へ落として理由を残す。
   app_logger().warning('測定データの置き場(%s)を作れませんでした: %s。この端末の%sへ保存します。',d,e,MEAS_DB)
   return MEAS_DB
  # **書く先として渡した時点で覚える**(§9.268)。以後この端末はここを
  # 写しではなく実物から読む——写しは間隔ぶん古いので、自分の書込が
  # 自分に見えなくなる。`create=True`は書くときにしか来ない。
  note_records_written(d/RECORDS_FILE_NAME)
 return d/RECORDS_FILE_NAME

# 設備フォルダの一覧は共有越しの走査になるので、短いあいだ覚える
# (§9.188と同じ考え方。新しい設備のフォルダが増えるのは稀で、
#  遅れて見えても実害が無い)。
RECORDS_DIR_SCAN_TTL_SEC=20.0
_records_dirs_cache={'paths':None,'ts':0.0}
_records_dirs_lock=threading.Lock()

def invalidate_records_dirs_cache():
 with _records_dirs_lock:
  _records_dirs_cache['paths']=None;_records_dirs_cache['ts']=0.0


def _holds_records(folder):
 """そのフォルダが測定データのファイルを持つか（§9.620）。**無いと分かったフォルダだけ外す**——置き場には
 設備のフォルダのほかに、接続の記録（`presence`）など別の役目のフォルダも並ぶ（マスタと同じ置き場にしたとき）。
 前は全部を設備とみなし、`presence`を「まだ写せていない1本」と数えて、届かないと警告し続けていた。
 確かめられない（権限・ネットワーク）なら外さない（写しの係が理由を言う）。"""
 try:
  (folder/RECORDS_FILE_NAME).stat()
  return True
 except FileNotFoundError:
  return False
 except OSError:
  return True

def _records_share_files():
 if RECORDS_SHARE_DIR is None:return []
 now=time.time()
 with _records_dirs_lock:
  cached=_records_dirs_cache['paths']
  if cached is not None and (now-_records_dirs_cache['ts'])<RECORDS_DIR_SCAN_TTL_SEC:
   return cached
 found=[]
 try:
  for entry in sorted(RECORDS_SHARE_DIR.iterdir(),key=lambda e:e.name):
   try:
    if entry.is_dir() and _holds_records(entry):found.append(entry/RECORDS_FILE_NAME)
   except Exception as _e:quiet('共有の中を辿れない（この項目を飛ばす）',_e);continue
 except Exception as e:
  # **読めなかったことを「1件も無い」と同じに扱わない**(§9.211 ②)。
  # 前に読めた一覧があればそれを使い続ける。
  app_logger().warning('測定データの置き場(%s)を一覧できませんでした: %s',RECORDS_SHARE_DIR,e)
  with _records_dirs_lock:
   return _records_dirs_cache['paths'] or []
 with _records_dirs_lock:
  _records_dirs_cache['paths']=found;_records_dirs_cache['ts']=time.time()
 return found

def records_paths_holding(ids):
 """その記録IDを実際に持っているファイルだけを返す({path: [記録ID,...]})。

 消すときに使う。**持っていないファイルは開かない**——1つの記録は1つの
 ファイルにしか無いので、全部へDELETEを流すと、無関係な設備のファイルまで
 この端末が書いたことになる(§9.258の「1ファイル1書き手」が崩れる)。
 """
 want={str(i).strip() for i in (ids or []) if str(i or '').strip()}
 out={}
 if not want:return out
 for path in records_paths_all():
  if path is None or path_exists_safe(path) is False:continue
  try:
   with connect(path,True) as c:
    if 'Web測定バックアップ' not in tables(c):continue
    cur=c.cursor()
    qs=','.join('?' for _ in want)
    cur.execute('SELECT [記録ID] FROM [Web測定バックアップ] WHERE [記録ID] IN ('+qs+')',list(want))
    hit=[str(r[0]) for r in cur.fetchall()]
  except Exception as e:
   app_logger().warning('測定データ(%s)を確かめられませんでした: %s',path,e)
   continue
  if hit:out[path]=hit
 return out

# ---------- この端末が書いたファイル（§9.268） ----------
# 測定データの閲覧は手元の写しから（読み手が共有のファイルの錠を持つと、測定端末の書込を待たせる）。**自分が書いたファイルだけは
# 写しでなく実物を読む**——写しは間隔ぶん古く、自分の書込が自分に見えなくなる。読み方を決めるのは Rust の`records_read.rs`で、
# ここは「書いた」と知らせるだけ（1ファイルにつき1回）。
_records_written_here=set()
_records_written_lock=threading.Lock()

def note_records_written(path):
 """このプロセスがそのファイルへ書いたことを覚える（§9.268）。"""
 if path is None:return
 with _records_written_lock:
  if str(path) in _records_written_here:return
  _records_written_here.add(str(path))
 # 写す対象から外れるので、写す係（Rust）に知らせて台帳を作り直させる。
 try:mirror_post('/__core/mirror/written',{'path':str(path)},timeout=5.0)
 except Exception as _e:quiet('写す係へ書いたファイルを知らせられない（次の周回まで写す対象に残る）',_e)

def records_paths_all():
 """測定データを**読む**ときに見るファイルの全部。

 閲覧は全設備の測定データが見られるべき(利用者の指示)なので、設備フォルダを
 全部並べる。**旧い置き場も必ず末尾に足す**——移行の途中でどちらに保存された
 記録も消えないようにするため(片方だけを見る形にすると、移行した瞬間に
 それまでの記録が画面から消える)。同じファイルは1回だけ。
 """
 return list(dict.fromkeys(p for p in [*_records_share_files(),MEAS_DB,RECORDS_BACKUP_EXPORT_PATH] if p is not None))

# スケジュール機能(docs/SCHEDULE_MODE_DESIGN.md §4)のデータ本体。共有環境
# (Box等)上のパスをパス設定マスタの"schedule_share_path"で指定する。
# 未設定ならNoneのままで、機能自体が無効になる(仕掛/品質データのsikalotnow_path等と同じく、
# 検証時はここをローカルの空ファイルへ一時的に切り替えて安全に試せる)。
# 共有スケジュールのファイル名。**フォルダを指定されたらこの名前を足す**
# （§9.262、利用者の指示「フォルダがなければフォルダは自動生成し、ファイルも
# 自動生成、フォルダがあればファイルを探し、ファイルがあればそれを使う」）。
SCHEDULE_FILE_NAME='schedule.sqlite3'

def resolve_schedule_share(raw):
 """設定値 -> 実際に読み書きする schedule.sqlite3 のパス。

 **フォルダを指定できる**——利用者が共有フォルダを指定して「登録を
 受け付けない」と読んだのはここ。判定は**綴りだけ**で行う（`.sqlite3`／
 `.db`で終わらなければフォルダ扱い）——共有越しでは`is_dir()`が失敗する
 ことがあり、**存在確認そのものが唯一の失敗原因になる**のを避けるため
 （`Path.exists()`を接続の前に置かない、という既存の約束と同じ理由）。
 """
 # **答えるのは resolve_db_file の1箇所**——マスタ・測定データと同じ約束。
 return resolve_db_file(raw,SCHEDULE_FILE_NAME)

_schedule_share_override=_static_path_cfg('schedule_share_path')
if _schedule_share_override:
 SCHEDULE_SHARE_PATH=resolve_schedule_share(_schedule_share_override)
elif SCHEDULE_DB_KEY and DBS.get(SCHEDULE_DB_KEY):
 # 役割「スケジュール」を付けたデータソースから決める(§9.193)。**共通設定の
 # schedule_share_path が最優先**——既に現場で効いている設定を、役割を付けた
 # 瞬間に別の場所へ向けないため。役割側は「まだ設定していない端末のための
 # もう1本の道」で、どちらで決まったかはマスタ管理の画面に出す。
 SCHEDULE_SHARE_PATH=Path(DBS[SCHEDULE_DB_KEY]['path'])
else:
 SCHEDULE_SHARE_PATH=None
# どちらで決まったか(画面に出すためだけの目印。判定には使わない)。
SCHEDULE_SHARE_FROM=('path-config' if _schedule_share_override
                     else ('data-source' if SCHEDULE_SHARE_PATH else ''))

# 測定データのバックアップに残す「誰が・どの端末で」(§9.180)。
# **共有DBは既に現場で動いているので作り直さない**——他のマスタと同じ
# 「無ければ足す」で移行する(古い版のアプリが書いた行はNULLのまま読める)。
# [更新時刻ISO]は**レコード自身の`updatedAt`をそのまま**入れる列(§9.208 ⑤)。
# [更新日時]はサーバーが`Now()`で押す**その端末の現地時刻**で、画面が持つ
# `updatedAt`(UTCのISO)とは物差しが違う。文字列で比べていたため、
#   ・10桁目が' '(0x20)と'T'(0x54)なので、ふつうは常に「共有のほうが古い」
#   ・現地時刻の日付がUTCの日付を追い越す時間帯(JSTなら0〜9時)は**常に
#     「共有のほうが新しい」**
# となり、**自分で保存しただけのデータに「新しい版あり」が付いていた**
# (実機で報告)。同じ物差しの列を1本足して、そちらで比べる。
# 表を作る・行を書くのは Rust の`records_store.rs`の1か所（§9.776）。ここは読むだけ（表が無ければ空）。
