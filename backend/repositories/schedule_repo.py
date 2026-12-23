"""schedule_repo.py: 共有の予定のファイルと、設定系の表の入れ物を開く道具。

予定の行を読む・書く・時刻へ置くのは Rust（`schedule_repo.rs`・`schedule_plan_write.rs`・`schedule_expand.rs`）で、Python の
読み手と計算（`schedule_calc.py` ほか）は §9.798 で消した。ここに残るのは
  ・`plan_add()`: デモの仮の予定と網の材料（手元のファイルへ、書く口を通して入れる）
  ・`config_master_conn()`: 設定系の表（稼働カレンダー・設備停止・換算係数上書き・勤務体系）を持つマスタの接続

**保存先の使い分け**: 共有の schedule.sqlite3 に置くのは`作業予定`だけ。設定系の表は master.sqlite3 に置く（共有に置くと、
ネットワークが不調なときにマスタ管理すら開けず、1件の変更にも共有の錠が要る）。
"""
import json as _json

from .. import core_call
from ..db_access import DBS, connect
from ..quiet import quiet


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


def plan_add(c_share,equipment,kind,uid,pc='',**fields):
 """予定へ1件足して予定IDを返す。**マスタを引いて入れる値を決めるのも、書くのも Rust**（`plan_spec.rs`・§9.792）。
 `fields`は画面の口（`POST /api/schedule/plan/add`）と同じ鍵（`lotNo`・`detail`・`title`・`position`・`stopReasonId`…）。"""
 ensure_plan_table(c_share)
 return _plan_write(c_share,uid,pc,dict(fields,op='add',master=str(DBS['MASTER']['path']),equipment=equipment,kind=kind))['id']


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
