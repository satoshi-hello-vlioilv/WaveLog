"""schedule_repo.py: スケジュール機能(docs/SCHEDULE_MODE_DESIGN.md §5)のデータアクセス層。

backend/repositories/master_repo.py と同じ方針(ensure_*_table・正規化・
CRUD関数)を踏襲するが、対象データは backend/schedule_sync.py が管理する
schedule.sqlite3のローカル作業コピー。排他制御(ロック・改訂番号)は
schedule_sync.pyが持つため、ここでは一切関知しない。各書込関数は
with_write(login_id,pc_name,uid,apply_fn)のapply_fn内から
`schedule_repo.plan_add(c,...)`のように呼ばれる想定で、
**行を書くのは Rust**（`schedule_plan_write.rs`・§9.732）。画面から予定を書く口は丸ごと Rust が答え
（`plan_change.rs`・§9.792）、ここに残る書く側は、実績を残す見回り（`actual_keep`）とデモの仮の予定が使う分だけ。

5テーブル: 作業予定・稼働カレンダーマスタ・設備停止マスタ・換算係数上書き
マスタ(DBテーブル名は既存互換のため`負荷率上書きマスタ`のまま)・勤務形態マスタ。
時刻展開(稼働カレンダーからのETA計算・実績突合)はschedule_calc.py
(フェーズ3)が持ち、ここでは生データのCRUDのみを提供する。

**保存先の使い分け(重要)**: 共有のschedule.sqlite3に置くのは`作業予定`だけ。
設定系の4マスタ(稼働カレンダー・設備停止・換算係数上書き・勤務形態)は
ローカルのmaster.sqlite3(他のマスタと同じ場所)に置く。作業予定は複数端末が
同時に触る運用データなので共有DBとロックが要るが、設定系マスタはそうではなく、
共有DBに置くと(1)ネットワーク共有が不調だとマスタ管理画面すら開けない
(2)1件の設定変更にも共有DBのロック→取得→適用→反映サイクルが必要で遅い、
という不利益しかなかった。CRUD関数はどれも接続`c`を引数に取るだけなので、
呼び出し側が渡す接続を変えるだけで移せる(関数のシグネチャは変更していない)。
既存データはdb_access側の初回起動時マイグレーションでmaster.sqlite3へ移す。
"""
import json as _json

from .. import core_call
from ..db_access import DBS, cols, connect, tables
from .master_repo import normalize_equipment_name
from ..quiet import quiet

# ========================================================================
# 作業予定(§5.1)
# ========================================================================
PLAN_TABLE='作業予定'
PLAN_REORDERABLE_STATE='予定'

# 親予定ID: 分割ありの親ロットにぶら下がる子ロットの行(§9.83)。
#   NULL … 通常の予定(まとまりの親、または単独の予定)
#   値   … その予定IDの子。**時間を持たない明細行**として扱う
#          (親ロット1本をスリットする1回の作業なので、タイムラインの
#           長さを決めるのは親の見積だけ)。
PLAN_PARENT_COLUMN='親予定ID'
# 「どの端末が入れたか」(§9.180)。IDだけでは、同じ人が別のPCから触った場合を
# 見分けられない(現場は端末ごとに役割が違う)。**登録側は上書きしない**
# ——予定を入れた端末を、あとから並べ替えた端末で塗り潰さないため。
PLAN_CREATED_PC_COLUMN='登録端末名'
PLAN_UPDATED_PC_COLUMN='更新端末名'
# 実績データソースでHITした行の写し(§9.364)。**スケジュール側へ残す**
# ——実績データは次の抽出で消える（前工程が終わった行は落ちる）ので、
# 突合できた事実をあちら任せにすると、あとから理由を辿れなくなる。
PLAN_ACTUAL_JSON_COLUMN='実績JSON'
# 手で入れた実際の時刻（§9.514、利用者の指示「仕掛にないロットや時間的に完了したであろう
# 設備停止は…開始時間だけ(登録済みの時間を適用する)もしくは開始時間と終了時間を入力」）。
# **測定データの実績とは別の欄**——出どころの違う時刻を同じ欄に入れると、どちらが正か言えない。
# JSON 1つ: {'startAt','endAt','endFrom':'手入力'|'見積','minutes','by','pc','at'}。
# 読むのは`schedule_calc.manual_times()`の1箇所。
PLAN_MANUAL_TIMES_COLUMN='手入力実績JSON'
# 開始判定（§9.588、利用者の指示「作業スケジュールの中で開始判定フラグを設け、管理する」）。
# 厳密モードの設備でロットを**開始した事実**。JSON 1つ: {'at','by','pc'}。測定の開始時刻が
# まだ無くても、この行は着手として扱う（開始を押した時点で予定が動く）。書くのは開始の口だけ
# （`plan_set_start_flag()`）、読むのは`schedule_calc.start_flag()`の1箇所。
PLAN_START_FLAG_COLUMN='開始判定JSON'
# 「今回は入れない」と決めた設備停止の提案（§9.588）。**後ろのロットの行**が持つ（書くのは Rust・`plan_change.rs`）。
PLAN_STOP_SKIP_COLUMN='停止見送りJSON'
# 共有DBは既に現場で動いているため、作り直さず「無ければ足す」で移行する
# (master_repo.ensure_audit_columns 等と同じ方式)。列が増えても
# plan_rows/plan_row は列名を明示して読むので、古い版のアプリが書いた
# 行(この列がNULL)もそのまま読める。
_PLAN_COLUMNS=('予定ID','設備名','表示順','種別','ロット番号','検査番号','鋳造番号',
               '予定名称','明細JSON','固定開始日時','見積分','状態','実績測定ID','備考',
               '有効','登録日時','更新日時','更新者ID',PLAN_PARENT_COLUMN,
               '登録者ID',PLAN_CREATED_PC_COLUMN,PLAN_UPDATED_PC_COLUMN,
               PLAN_ACTUAL_JSON_COLUMN,PLAN_MANUAL_TIMES_COLUMN,
               PLAN_START_FLAG_COLUMN,PLAN_STOP_SKIP_COLUMN)

def _plan_select(c_share):
 """読む側のSELECT。**読む側は書かない**（§9.325）。

 後から足した列（親予定ID・端末名）が無い写しでは`NULL AS [列]`で読む。
 以前は読む前に`ensure_plan_table()`で列を**足して**いたが、GET系が開くのは
 共有の**写し**（`schedule_cache.sqlite3`）で、別の要求が同時に写し直して
 `Path.replace()`で差し替える。開いたまま差し替えられたファイルへ書くと
 SQLiteは`SQLITE_READONLY_DBMOVED`＝「attempt to write a readonly database」
 で断る（実測。画面では作業スケジュールが500で開けず、完了の行だけ消えた）。
 列を足すのは書込サイクル（`with_write`の中の`plan_add`等）だけ。
 位置で読む側（`r[14]`等）を1つも変えないため、**並びは`_PLAN_COLUMNS`のまま**。"""
 have=set(cols(c_share,PLAN_TABLE))
 return ('SELECT '+','.join(f'[{n}]' if n in have else f'NULL AS [{n}]' for n in _PLAN_COLUMNS)
         +' FROM [作業予定]')

class PlanWriteUnavailable(RuntimeError):
 """予定の行を書く口（Rust・§9.732）を呼べない・書けなかった。利用者へ言える文ではない（呼び手は失敗として扱う）。"""

def _plan_write(c_share,uid,pc,op):
 """予定の行を書く口（`/__core/schedule/plan/write`）へ1つ頼む。**書くのは Rust の`schedule_plan_write`の1か所**（§9.732）。

 手元の写しは別の接続で開いて書くので、**自分の接続で書いた分は先に確定する**（開いたままだと錠で待つ）。
 利用者へ言える理由は`ValueError`、口が使えない・壊れていれば`PlanWriteUnavailable`。"""
 c_share.commit()
 path=next((r[2] for r in c_share.execute('PRAGMA database_list') if r[1]=='main'),'')
 body=_json.dumps({'cache':path,'uid':uid,'pc':pc,'op':op},ensure_ascii=False).encode('utf-8')
 try:
  status,_h,raw=core_call.call('POST','/__core/schedule/plan/write',body=body,headers={'Content-Type':'application/json'},timeout=60.0)
  out=_json.loads(raw.decode('utf-8'))
 except (core_call.CoreUnavailable,ValueError) as e:
  raise PlanWriteUnavailable(f'予定を書く口（Rust）を呼べません: {e}') from e
 if status!=200 or not isinstance(out,dict):raise PlanWriteUnavailable(f'予定を書く口の答えが読めません（{status}）')
 if out.get('ok'):return out
 kind=out.get('kind')
 if kind=='value':raise ValueError(str(out.get('text') or ''))
 raise PlanWriteUnavailable(str(out.get('text') or '予定を書けませんでした。'))

def ensure_plan_table(c_share):
 """表が無ければ作り、後から足した列が無ければ足す（書くのは Rust・§9.732）。作ったら True。"""
 return bool(_plan_write(c_share,'','',{'op':'ensure'}).get('created'))

def plan_rows(c_share,equipment=None,include_inactive=False):
 # **読むだけ**（§9.325）。表が無い写し（共有がまだ空）は0件。
 if PLAN_TABLE not in tables(c_share):return []
 cur=c_share.cursor()
 # 子ロットは親と同じ[表示順]を持つ(§9.83)ので、同順のときは[予定ID]順に
 # する。親は必ず子より先に作られるため、これで親→子の並びが確定する
 # (同順の並びをSQLite任せにすると、子が親の前に出ることがある)。
 cur.execute(_plan_select(c_share)+' ORDER BY [設備名],[表示順],[予定ID]')
 target=normalize_equipment_name(equipment) if equipment else ''
 rows=[]
 for r in cur.fetchall():
  active=True if r[14] is None else bool(r[14])
  if not active and not include_inactive:continue
  if target and normalize_equipment_name(r[1])!=target:continue
  rows.append(r)
 return rows

def plan_row(c_share,plan_id):
 if PLAN_TABLE not in tables(c_share):return None
 cur=c_share.cursor()
 cur.execute(_plan_select(c_share)+' WHERE [予定ID]=?',[plan_id])
 return cur.fetchone()

def plan_equipments_unsaved_actual(c_share):
 """完了突合の写しをまだ持たない作業の親行がある設備（§9.595 裏の保持が回る先）。

 **終わった・取り消した行は数えない**——保持が要るのは、これから実績に当たる行だけ。
 表が無ければ空。"""
 if PLAN_TABLE not in tables(c_share):return []
 cur=c_share.cursor()
 cur.execute(f'SELECT DISTINCT [設備名] FROM [作業予定] WHERE [種別]=? '
             f'AND ([有効] IS NULL OR [有効]<>0) AND [{PLAN_PARENT_COLUMN}] IS NULL '
             f"AND ([{PLAN_ACTUAL_JSON_COLUMN}] IS NULL OR Trim([{PLAN_ACTUAL_JSON_COLUMN}])='') "
             f"AND ([状態] IS NULL OR [状態] NOT IN ('完了','取消'))",['作業'])
 return [str(r[0]) for r in cur.fetchall() if str(r[0] or '').strip()]

def plan_equipments_untimed_stops(c_share):
 """時刻の無い設備停止がある設備（§9.605 裏の見回りが上の設備停止へ時刻を入れる先）。取り消した行は数えない。"""
 if PLAN_TABLE not in tables(c_share):return []
 if PLAN_MANUAL_TIMES_COLUMN not in set(cols(c_share,PLAN_TABLE)):return []
 cur=c_share.cursor()
 cur.execute(f'SELECT DISTINCT [設備名] FROM [作業予定] WHERE [種別]=? '
             f'AND ([有効] IS NULL OR [有効]<>0) AND [{PLAN_PARENT_COLUMN}] IS NULL '
             f"AND ([{PLAN_MANUAL_TIMES_COLUMN}] IS NULL OR Trim([{PLAN_MANUAL_TIMES_COLUMN}])='') "
             f"AND ([状態] IS NULL OR [状態]<>'取消')",['設備停止'])
 return [str(r[0]) for r in cur.fetchall() if str(r[0] or '').strip()]

def plan_add(c_share,equipment,kind,uid,pc='',**fields):
 """予定へ1件足して予定IDを返す。**マスタを引いて入れる値を決めるのも、書くのも Rust**（`plan_spec.rs`・§9.792）。
 `fields`は画面の口（`POST /api/schedule/plan/add`）と同じ鍵（`lotNo`・`detail`・`title`・`position`・`stopReasonId`…）。"""
 ensure_plan_table(c_share)
 return _plan_write(c_share,uid,pc,dict(fields,op='add',master=str(DBS['MASTER']['path']),equipment=equipment,kind=kind))['id']

def plan_set_manual_times(c_share,plan_id,uid,payload,pc='',keep=False):
 """手で入れた実際の時刻を書き、**完了を確定する**（§9.514・書くのは Rust・§9.732）。
 判定（時刻が読めるか・終わりが始まりより前でないか）は呼ぶ側（`schedule_calc.manual_payload()`）が済ませてある。
 `keep=True`は自動で入れるとき（§9.605）——**時刻が既にある行は書かない**（人が入れた時刻が正）・取り消した行も書かない。"""
 return _plan_write(c_share,uid,pc,{'op':'manual_times','id':plan_id,'payload':payload,'keep':bool(keep)})['n']
# 「始まった」の印（[開始判定JSON]）を持てる種別（§9.588 作業・§9.611 設備停止も——終了で次の停止が始まる）。
PLAN_START_KINDS=('作業','設備停止')

def plan_set_start_flag(c_share,plan_id,uid,payload,pc=''):
 """開始判定を書く（§9.588・§9.611・書くのは Rust・§9.732）。**親の作業と設備停止だけ**・**既に開始した行は書き直さない**
 （2台から同時に押しても、最初に開始した時刻が残る）。戻り値: 書いた行数。"""
 return _plan_write(c_share,uid,pc,{'op':'start_flag','id':plan_id,'payload':payload})['n']

# ========================================================================
# 稼働カレンダーマスタ(§5.2)
# ========================================================================
CALENDAR_TABLE='稼働カレンダーマスタ'

def calendar_rows(c_master,equipment=None):
 # equipment未指定なら全設備既定([設備名]='')・指定ありならその設備専用行のみ。
 # 適用時の優先順位(特異日>設備別の曜日>全設備既定)の解決はschedule_calc.py側で行う。
 if CALENDAR_TABLE not in tables(c_master):return []  # 表を作るのは Rust（§9.751）。無いあいだは空
 cur=c_master.cursor()
 cur.execute('SELECT [カレンダーID],[設備名],[区分],[曜日],[日付],[稼働],[開始時刻],[終了時刻],[表示順],[有効] FROM [稼働カレンダーマスタ] ORDER BY [設備名],[区分],[曜日],[日付],[表示順]')
 target=normalize_equipment_name(equipment) if equipment else ''
 rows=[]
 for r in cur.fetchall():
  active=True if r[9] is None else bool(r[9])
  if not active:continue
  if normalize_equipment_name(r[1])!=target:continue
  rows.append(r)
 return rows

# ========================================================================
# 設備停止マスタ(§5.3)
# ========================================================================
STOP_REASON_TABLE='設備停止マスタ'

# ------------------------------------------------------------------------
# 対象設備(§9.81)
#  [設備名]の1列に「この停止内容がどの設備に登録されているか」を書く。
#  1設備だけでなく、複数設備とワイルドカードも1行で書ける。
#    'A'      … 設備Aだけ(従来の登録はすべてこの形)
#    'A,B,C'  … 列挙した設備
#    '*'      … すべての設備
#  書式はアクセス権限マスタの[現場段取り対象設備]
#  (master_repo.FIELD_REORDER_ALL)と同じにしてある。列を増やすと既存行の
#  移行が要るうえ、判定する場所(サーバー・画面)を全部直さないと
#  「画面では対象なのにサーバーが弾く」といった食い違いが出るため、
#  **書式は文字列のまま・判定はこの5関数へ集約**する
#  (list / text / matches / named / label。呼び出し側で
#   normalize_equipment_name() の直接比較を書かないこと)。
STOP_EQUIPMENT_ALL='*'

def stop_equipment_list(stored):
 """保存文字列を設備名のリストへ。'*'は ['*'] を返す。"""
 s=str(stored or '').strip()
 if not s:return []
 if s==STOP_EQUIPMENT_ALL:return [STOP_EQUIPMENT_ALL]
 return [p.strip() for p in s.replace('、',',').split(',') if p.strip()]

def stop_equipment_matches(stored,equipment):
 """この対象設備に、指定の設備が含まれるか。"""
 items=stop_equipment_list(stored)
 if not items:return False
 if items[0]==STOP_EQUIPMENT_ALL:return True
 target=normalize_equipment_name(equipment)
 if not target:return False
 return any(normalize_equipment_name(x)==target for x in items)

def stop_reason_rows(c_master,equipment=None):
 # 表を作る・書くのは Rust（`desktop/core/src/stop_master.rs`・§9.750）。表がまだ無いあいだは空として読む。
 if STOP_REASON_TABLE not in tables(c_master):return []
 cur=c_master.cursor()
 cur.execute('SELECT [停止理由ID],[設備名],[分類],[名称],[標準所要分],[色キー],[表示順],[有効],[更新日時],[更新者ID],[連携機能] FROM [設備停止マスタ] ORDER BY [設備名],[表示順],[名称]')
 rows=[]
 for r in cur.fetchall():
  active=True if r[7] is None else bool(r[7])
  if not active:continue
  # 設備を指定した問い合わせには、その設備を含む行だけを返す
  # (複数設備の行・全設備('*')の行もここで拾う)。
  if equipment and not stop_equipment_matches(r[1],equipment):continue
  rows.append(r)
 return rows

def stop_reason_standard_minutes(c_master,equipment,name):
 # §5.1: 設備停止の予定は[見積分]がNULLなら、追加時点ではなく展開の都度
 # このマスタの現在値を引く(スナップショットしない。plan_addのコメント参照)。
 # 予定側にはstopReasonIdの参照列が無いため、(対象設備,名称)の自然キーで
 # 引き直す(対象設備は複数設備・全設備を含めて照合、名称は完全一致。
 # stop_reason_upsertと同じ方式)。同じ設備を指す同名の行はupsertが作らせない
 # ため、最初に見つかった行で確定してよい。
 if STOP_REASON_TABLE not in tables(c_master):return None
 cur=c_master.cursor()
 cur.execute('SELECT [設備名],[名称],[標準所要分],[有効] FROM [設備停止マスタ]')
 target_name=str(name or '').strip()
 for eq,nm,minutes,active in cur.fetchall():
  active=True if active is None else bool(active)
  if active and str(nm or '').strip()==target_name and stop_equipment_matches(eq,equipment):
   return minutes
 return None

# ========================================================================
# 換算係数上書きマスタ(§5.4、DBテーブル名は既存互換のため`負荷率上書きマスタ`のまま)
#  - テーブル定義のみフェーズ2で用意する。算出・上書きAPI・見積内訳は
#    backend/load_factor.py(フェーズ5、未実装)が持つ。
# ========================================================================
LOAD_FACTOR_OVERRIDE_TABLE='負荷率上書きマスタ'

def load_factor_override_rows(c_master,equipment=None):
 # §5.4。設備名は空文字が「全設備共通」の意味を持つため、他マスタと違い
 # normalize_equipment_nameでの絞り込みはしない(呼び出し側で設備別/全体
 # 共通の両方を必要に応じて引く。load_factor.pyのresolve_overrides参照)。
 if LOAD_FACTOR_OVERRIDE_TABLE not in tables(c_master):return []
 cur=c_master.cursor()
 cur.execute('SELECT [上書きID],[設備名],[因子],[水準],[係数],[理由],[有効],[更新日時],[更新者ID] FROM [負荷率上書きマスタ] ORDER BY [設備名],[因子],[水準]')
 rows=[]
 for r in cur.fetchall():
  active=True if r[6] is None else bool(r[6])
  if not active:continue
  if equipment is not None and str(r[1] or '').strip()!=str(equipment or '').strip():continue
  rows.append(r)
 return rows

def base_minutes_override(c_master,equipment):
 # §6.1のT0(基準時間)。因子='BASE'(水準は空)の行を設備別優先で読む。
 # フェーズ5(load_factor.py)が実績から自動算出するまでの間、
 # schedule_calc.pyの「一律見積(係数1.0)」はこの値(無ければ既定値)を使う。
 if LOAD_FACTOR_OVERRIDE_TABLE not in tables(c_master):return None
 cur=c_master.cursor()
 cur.execute("SELECT [設備名],[係数],[有効] FROM [負荷率上書きマスタ] WHERE [因子]='BASE'")
 rows=[r for r in cur.fetchall() if (True if r[2] is None else bool(r[2]))]
 target=normalize_equipment_name(equipment)
 specific=next((r[1] for r in rows if normalize_equipment_name(r[0])==target and target),None)
 if specific is not None:return specific
 global_row=next((r[1] for r in rows if not str(r[0] or '').strip()),None)
 return global_row

# ========================================================================
# 勤務形態マスタ(§5.5新設)
#  - 時刻(HH:MM)の範囲と勤務名称の対応表。稼働カレンダーマスタ(§5.2)と
#    同じ設計方針: [設備名]が空文字なら全設備既定、指定ありならその設備
#    専用行。適用時の優先順位(設備別>全設備既定)の解決はschedule_calc.py
#    側で行う(稼働カレンダーマスタのworking_slots_for_dateと同じ構造)。
#    終了時刻<=開始時刻は日跨ぎ勤務として扱う(例: 23:00〜07:00の3直)。
# ========================================================================
# 現場歴の日付補正(§9.195)。日を跨ぐ勤務区分の**跨いだ後の時間帯**に当てる
# 日数。未設定は -1（＝跨いだ部分は前の日として数える。3直 23:00〜翌7:00 の
# 翌2:00は「その日の3直」）。跨がない区分には効かない（当てる時間帯が無い）。
# **日付の演算をここへ埋め込まないこと**(利用者の指示)——現場ごとに
# 「どこで日が変わるか」は違うので、マスタの1列で直せる形にしてある。
SHIFT_SEGMENT_DAYOFF_COLUMN=('日付補正','INTEGER')
SHIFT_DAYOFF_DEFAULT=-1
SHIFT_DAYOFF_LIMIT=7

SHIFT_TABLE='勤務形態マスタ'          # 旧・フラット構造(移行元としてのみ参照)
SHIFT_PATTERN_TABLE='勤務体系マスタ'   # 親: 日勤 / 交替勤務(1,2,3直) など
SHIFT_SEGMENT_TABLE='勤務区分マスタ'   # 子: 1直 7:00-15:00 など

def crosses_midnight(start,end):
 """日を跨ぐ勤務区分か（終了<=開始）。判定はここ1箇所。"""
 def hm(v):
  t=str(v or '').strip().split(':')
  try:return int(t[0])*60+int(t[1])
  except Exception as _e:quiet('数として読めない（既定で続ける）',_e);return None
 a,b=hm(start),hm(end)
 if a is None or b is None:return False
 return b<=a

def segment_day_offset(start,end,raw):
 """この区分の「跨いだ後の時間帯」に当てる日付補正（現場歴。§9.195）。

 **跨がない区分は必ず0**——当てる時間帯そのものが無いので、値を持たせても
 効かない（効かない設定を画面に出さないための判定もここを見る）。
 未設定は -1。0を明示すれば太陽暦どおりに戻せる。"""
 if not crosses_midnight(start,end):return 0
 if raw in (None,''):return SHIFT_DAYOFF_DEFAULT
 try:n=int(raw)
 except Exception as _e:quiet('数として読めない（既定で続ける）',_e);return SHIFT_DAYOFF_DEFAULT
 return max(-SHIFT_DAYOFF_LIMIT,min(SHIFT_DAYOFF_LIMIT,n))

# ------------------------------------------------------------------------
# 勤務体系の適用設備(複数)
#  1つの勤務体系を複数設備へ割り当てたいという要望に対応するため、
#  単一値だった[適用設備]列から子テーブルへ移した(オペレータ設備マスタと
#  同じ方式)。**割当が0件 = 全設備既定**で、旧仕様の「空文字=全設備既定」を
#  そのまま引き継ぐ。移行後は[適用設備]列を読まない(単一の情報源にするため、
#  移行時に空へ更新して残骸を残さない)。
# ------------------------------------------------------------------------
SHIFT_PATTERN_EQUIPMENT_TABLE='勤務体系設備マスタ'

def shift_pattern_equipment_map(c_master):
 """{勤務体系ID: [設備名, ...]}。割当の無い体系はキー自体が無い(=全設備既定)。"""
 if SHIFT_PATTERN_EQUIPMENT_TABLE not in tables(c_master):return {}  # 表を作るのは Rust（§9.751）
 cur=c_master.cursor()
 cur.execute('SELECT [勤務体系ID],[設備名] FROM [勤務体系設備マスタ] ORDER BY [設備名]')
 out={}
 for pid,name in cur.fetchall():
  nm=str(name or '').strip()
  if nm:out.setdefault(pid,[]).append(nm)
 return out

def shift_pattern_rows(c_master,equipment=None):
 """勤務体系の一覧。equipment指定時はその設備が割当に含まれる体系、
 未指定なら割当0件の体系(=全設備既定)。equipment='__all__'で全件。"""
 if SHIFT_PATTERN_TABLE not in tables(c_master):return []
 cur=c_master.cursor()
 cur.execute('SELECT [勤務体系ID],[適用設備],[名称],[表示順],[有効] FROM [勤務体系マスタ] ORDER BY [表示順],[勤務体系ID]')
 rows=[r for r in cur.fetchall() if (True if r[4] is None else bool(r[4]))]
 if equipment=='__all__':return rows
 assigned=shift_pattern_equipment_map(c_master)
 if not equipment:
  # 全設備既定 = どの設備にも割り当てていない体系
  return [r for r in rows if not assigned.get(r[0])]
 target=normalize_equipment_name(equipment)
 return [r for r in rows
         if any(normalize_equipment_name(n)==target for n in assigned.get(r[0],[]))]

def shift_segment_rows(c_master,pattern_id):
 if SHIFT_SEGMENT_TABLE not in tables(c_master):return []
 cur=c_master.cursor()
 # 日付補正は後から足した列（足すのは Rust）。まだ無い古い表でも読めるよう NULL で読む。
 off='[日付補正]' if '日付補正' in cols(c_master,SHIFT_SEGMENT_TABLE,use_cache=False) else 'NULL'
 cur.execute(f'SELECT [勤務区分ID],[勤務体系ID],[名称],[開始時刻],[終了時刻],[表示順],[有効],{off} FROM [勤務区分マスタ] WHERE [勤務体系ID]=? ORDER BY [表示順],[勤務区分ID]',[pattern_id])
 # 8番目に**効いている日付補正**を載せる。生の値ではなく解決済みにするのは、
 # 読む側（画面・schedule_calc）が既定の決め方を持たなくて済むようにするため。
 return [tuple(r[:7])+(segment_day_offset(r[3],r[4],r[7]),)
         for r in cur.fetchall() if (True if r[6] is None else bool(r[6]))]

def shift_rows(c_master,equipment=None):
 """勤務名称の解決に使う勤務区分の一覧。
 **戻り値のタプル形は旧フラット構造のまま**
 (勤務ID,設備名,名称,開始時刻,終了時刻,表示順,有効)にしてある。
 schedule_calc.resolve_shift_label()は形しか見ないため、階層化しても
 あちらは無改修で済む(呼び出し規約: equipment未指定=全設備既定)。
 該当設備の勤務体系が複数あれば表示順で最初の1件を使う。"""
 patterns=shift_pattern_rows(c_master,equipment)
 if not patterns:return []
 # [適用設備]列は移行済みで空。呼び出し元が渡した設備名をそのまま載せる
 # (resolve_shift_label()は形しか見ないが、意味のある値を入れておく)。
 pid=patterns[0][0]
 eq=str(equipment or '')
 # 8番目の日付補正(§9.195)も渡す。resolve_shift_label は形しか見ないので
 # 足しても壊れない（読むのは resolve_shift_info だけ）。
 return [(r[0],eq,r[2],r[3],r[4],r[5],r[6],r[7]) for r in shift_segment_rows(c_master,pid)]

def ensure_schedule_tables(c_share):
 # 共有schedule.sqlite3側。作業予定だけを用意する(設定系マスタは
 # master.sqlite3へ移したため、下のensure_config_master_tablesが受け持つ)。
 # with_write()のapply_fn冒頭やGET系ルートの前処理から呼ぶ想定
 # (ensure_*_tableは冪等なので複数回呼んでも安全)。
 ensure_plan_table(c_share)

# 共有schedule.sqlite3から移してきた設定系マスタ。**新しく作るマスタを
# ここへ足さないこと**——この一覧は「昔は共有側にあったので引き継ぎが要る」
# ものの一覧で、最初からmaster側にあるものは引き継ぐ元が無い
# (行表示マスタ(§9.198)はこちらに該当しないので載せていない)。

def config_master_conn():
 """設定系4マスタの保存先(master.sqlite3)への書込可能な接続。
 呼び出し側は `with sr.config_master_conn() as mc:` で使う。"""
 return connect(DBS['MASTER']['path'],False)

# ------------------------------------------------------------------------
# 共有schedule.sqlite3 -> master.sqlite3 への一度きりの移行
# ------------------------------------------------------------------------
# 設定系4マスタの保存先を変更したため、既存環境に入っているデータを引き継ぐ。
# 共有ファイルへ到達できない場合は「まだ移行していない」まま何もせず戻り、
# 次回以降のアクセスで再挑戦する(移行済みの目印は成功時のみ立てる)。
# パス設定マスタの_migrate_legacy_path_configと同じ、目印付き一度きり方式。
_CONFIG_MIGRATION_MARKER='__schedule_config_masters_migrated__'
_config_migration_done=False
_config_prepared=False  # 表の用意を Rust へ頼み終えたか（この起動のあいだ）

def _marker_table_ready(mc):
 from ..db_access import PATH_CONFIG_TABLE, ensure_path_config_table
 ensure_path_config_table(mc)
 return PATH_CONFIG_TABLE

def migrate_config_masters_from_shared():
 """設定系マスタの表を用意し（Rust）、共有schedule.sqlite3にだけ残っている行をmaster.sqlite3へ複製する（Rust・§9.751）。
 **表を作るのも複製するのも Rust の口**（`POST /__core/config/prepare`）で、ここは「いつ頼むか」と目印だけ持つ。
 master側に既に行があるテーブルは触らない(二重取り込みを避ける)。Rust へ届かないときは何もせず、次回のアクセスで再挑戦する。"""
 global _config_migration_done,_config_prepared
 if _config_migration_done:return
 from ..db_access import path_config_rows, set_path_config
 from ..logging_setup import app_logger
 from .. import schedule_sync
 mc=config_master_conn()
 try:
  _marker_table_ready(mc)
  done=_CONFIG_MIGRATION_MARKER in path_config_rows(mc)
  mc.commit()  # Rust が別の接続で書くので、こちらの書きかけを先に確定して錠を手放す
 finally:
  mc.close()
 if done:
  _config_migration_done=True
 snapshot=''
 if not done:
  try:
   snapshot=str(schedule_sync.fetch_snapshot()[0])
  except Exception as _e:
   # 共有が未設定・未到達。目印は立てず、次回のアクセスで再挑戦する（表の用意だけは下で済ませる）。
   quiet('共有の写しを取れない（手元のマスタで続ける）',_e)
 if not snapshot and _config_prepared:return
 try:
  out=schedule_sync._door('/__core/config/prepare',{'snapshot':snapshot})
  if not out.get('ok'):raise RuntimeError(str(out.get('error') or '設定系マスタの準備に失敗しました。'))
 except Exception as e:
  quiet('設定系マスタの用意を Rust へ頼めない（次回再試行します）',e)
  return
 _config_prepared=True
 if not snapshot:return
 mc=config_master_conn()
 try:
  set_path_config(mc,_CONFIG_MIGRATION_MARKER,'done','migrate:schedule.sqlite3')
  mc.commit()
 finally:
  mc.close()
 _config_migration_done=True
 moved=out.get('moved') or {}
 if moved:
  app_logger().info('設定系マスタを共有schedule.sqlite3からmaster.sqlite3へ移行しました: %s',moved)
