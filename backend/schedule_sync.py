"""schedule_sync.py: スケジュール機能の排他制御基盤(docs/SCHEDULE_MODE_DESIGN.md §4)。

schedule.sqlite3の実体は共有環境(Box等、パス設定マスタの
"schedule_share_path"、マスタ管理画面から編集)に1つだけ置く想定で、
最大3端末程度の同時アクセスを見込む。SQLiteは複数プロセスからのネットワーク越し書込を推奨しておらず、
Boxのようなクラウド同期ストレージは真のファイルロックを提供しないため、
このモジュールが「共有ファイルへは常に1端末だけが、短時間だけ、取得→適用→
反映のサイクルで触れる」ことをアプリ側で保証する(直接の複数プロセス書込は
破損・データ消失のリスクがあるため、共有ファイルへ直接書き込むコードは
このモジュール以外に絶対に書かないこと)。

二段構えの排他制御:
  1. ロック(このモジュールの本体): schedule_share_pathと同じフォルダへ
     schedule.lock.jsonという小さなマーカーファイルを置き、書込系の呼び出し
     1回分だけを保持する短命ロックとして使う(既定TTL30秒。編集セッション
     全体を長時間ロックし続ける方式は採らない)。
  2. 改訂番号(スケジュールメタテーブル): ロック自体はBoxの結果整合性ゆえに
     完全なアトミック排他ではない(他端末とほぼ同時に取得を試みた場合、双方
     が「自分が確保した」と誤認する余地が理論上残る)ため、反映直前に取得
     時点からの改訂番号のずれを検出し、ずれていれば反映せずに中断する保険。

書込は必ず with_write() 経由の「ロック取得→共有ファイルをローカルへ取得→
ローカルで加工→改訂番号を確認して反映→ロック解放」というサイクルを踏む。

三段目(§9.11新設・編集セッション): 上記1・2はデータの整合性を保証する
ための機構で、書込1回ごとに数百ms保持するだけの短命ロックである。これとは
別に「設備単位で同時に1人しか編集作業に入れない」というUX上の要件のため、
acquire_session/release_session/require_sessionが編集セッション(分単位)を
schedule.sessions.jsonという軽量な別ファイルで管理する。データ本体の
with_write()サイクルとは独立しているため、1端末が何十件も連続追加する間、
毎回ネットワーク越しの共有DBバックアップを取り直す必要が無い。
"""
import sqlite3
import time
from datetime import datetime
from pathlib import Path

import json

from . import core_call
from . import schedule_snapshot
from . import paths
from .config import (SCHEDULE_LOCK_TTL_SEC_DEFAULT, SCHEDULE_LOCK_VERIFY_DELAY_MS_DEFAULT,
                     SCHEDULE_LOCK_VERIFY_DELAY_NETWORK_MS,
                     SCHEDULE_WATCH_INTERVAL_SEC_DEFAULT, SCHEDULE_WATCH_PAUSE_SEC_DEFAULT)
from .db_access import SCHEDULE_SHARE_PATH, SCHEDULE_CACHE_PATH, connect, path_config_value
from .logging_setup import app_logger
from .quiet import quiet

LOCK_FILENAME='schedule.lock.json'
META_TABLE='スケジュールメタ'

# 呼び出しのたびにパス設定マスタを読み直す(path_config_value)。以前は
# プロセス起動時に1回だけ計算していたが、この2つは接続先を決める値では
# ないため、マスタ管理画面での変更を再起動無しで反映できるようにした。
def _lock_ttl_sec():
 try:return int(path_config_value('schedule_lock_ttl_sec',SCHEDULE_LOCK_TTL_SEC_DEFAULT))
 except (TypeError,ValueError):return SCHEDULE_LOCK_TTL_SEC_DEFAULT
def _lock_verify_delay_default_ms():
 """ロックを読み直して確かめるまでの待ちの**既定**（§9.267の追補）。

 **置き場の種類で変える**（§9.263の`master_share`と同じ作法）——クラウド同期
 （Box等）は結果整合なので待たないと確かめにならないが、ファイルサーバー
 （SMB）は書いた直後に読み返せる。一律1.5秒にすると、**予定を1本足すたびに
 1.2秒よけいに待たされる**（しかもロックは設備をまたいで1本なので、他の設備を
 触っている人も一緒に待つ）。

 **明示の設定があればそちらが勝つ**——`schedule_lock_verify_delay_ms`を
 現場で決めた端末の動きを、既定を賢くしたせいで変えない。
 """
 try:
  if SCHEDULE_SHARE_PATH is not None and paths.cloud_sync_hint(Path(SCHEDULE_SHARE_PATH)):
   return SCHEDULE_LOCK_VERIFY_DELAY_MS_DEFAULT
 except Exception as _e:
  quiet('置き場の種類を確かめられない（分からないものとして続ける）',_e)
  return SCHEDULE_LOCK_VERIFY_DELAY_MS_DEFAULT
 return SCHEDULE_LOCK_VERIFY_DELAY_NETWORK_MS

def _lock_verify_delay_sec():
 try:return int(path_config_value('schedule_lock_verify_delay_ms',_lock_verify_delay_default_ms()))/1000
 except (TypeError,ValueError):return _lock_verify_delay_default_ms()/1000


class ScheduleNotConfigured(Exception):
 """schedule_share_path未設定。スケジュール機能自体が無効。"""


class LockHeldError(Exception):
 """他端末がロックを保持中(423想定)。"""
 def __init__(self,holder_login,holder_pc,retry_after_sec):
  super().__init__(f'編集中です: {holder_login}@{holder_pc}')
  self.holder_login=holder_login;self.holder_pc=holder_pc;self.retry_after_sec=retry_after_sec


class RevisionConflictError(Exception):
 """反映直前に改訂番号のずれを検出(409想定)。"""
 def __init__(self,revision):
  super().__init__('別の端末の変更と競合しました。最新の状態を読み直してください。')
  self.revision=revision


class ScheduleUnavailableError(Exception):
 """共有ファイルの取得に失敗し、フォールバック用のローカルキャッシュも無い。"""


class SessionHeldError(Exception):
 """他端末がこの設備の編集セッションを保持中(423想定)。"""
 def __init__(self,equipment,holder_login,holder_pc,retry_after_sec=5):
  super().__init__(f'{equipment}は{holder_login or "?"}@{holder_pc or "?"}が編集中です。')
  self.equipment=equipment;self.holder_login=holder_login;self.holder_pc=holder_pc;self.retry_after_sec=retry_after_sec


def _require_configured():
 if SCHEDULE_SHARE_PATH is None:
  raise ScheduleNotConfigured('schedule_share_pathが未設定のため、スケジュール機能は無効です。')
 return SCHEDULE_SHARE_PATH


def _lock_path():
 return _require_configured().parent/LOCK_FILENAME


def _read_lock():
 path=_lock_path()
 if not path.exists():return None
 try:
  data=json.loads(path.read_text(encoding='utf-8'))
  return data if isinstance(data,dict) else None
 except Exception as _e:
  quiet('保存された値を読めない（既定で続ける）',_e)
  return None


def _lock_expired(lock):
 if not lock or not lock.get('expires_at'):return True
 try:
  return datetime.fromisoformat(lock['expires_at'])<=datetime.now()
 except Exception as _e:
  quiet('日時として読めない（無いものとして続ける）',_e)
  return True


def lock_status():
 """現在のロック保有者情報(GET /api/schedule/lock-statusの実体)。
 全モードから読み取り専用で参照できる(取得すること自体はロックしない)。"""
 if SCHEDULE_SHARE_PATH is None:
  return {'configured':False}
 lock=_read_lock()
 if lock is None or _lock_expired(lock):
  return {'configured':True,'locked':False}
 return {'configured':True,'locked':True,'holderLogin':lock.get('holder_login',''),
         'holderPc':lock.get('holder_pc',''),'expiresAt':lock.get('expires_at')}


# ------------------------------------------------------------------------
# 編集セッション(§9.11新設): 「設備単位で同時に1人しか編集作業に入れない」
# ための助言的ロック。schedule.lock.json(このファイル冒頭のロック)は
# 書込1回分(数百ms)だけを保持する短命ロックのため、複数ロットの一括追加
# 中は取得のたびに解放・再取得を繰り返すことになり、体感速度が悪化する
# うえ、他端末の書込と交互に割り込まれて表示が乱れる余地もある。
# 編集セッションは「この設備のスケジュール画面を開いている間」という
# 分単位の長さを持つ別レイヤーのロックとして、schedule.sqlite3本体とは
# 別の小さなJSONファイル(schedule.sessions.json)へ直接読み書きする
# (with_write()のsqlite取得→適用→反映サイクルを経由しない。1端末が
# 何十件も連続追加する間、毎回ネットワーク越しのDBバックアップを取り直す
# 必要が無いようにするための軽量化)。データ本体の整合性はwith_write()の
# ロック+改訂番号チェックが引き続き最終防御として機能するため、この
# セッション機構はあくまで「同じ設備を2人が同時にいじり始めない」ための
# UX上の安全策(以下require_session参照)。
SESSION_FILENAME='schedule.sessions.json'
SESSION_TTL_SEC_DEFAULT=90


def _sessions_path():
 return _require_configured().parent/SESSION_FILENAME


def _read_sessions_raw():
 path=_sessions_path()
 if not path.exists():return {}
 try:
  data=json.loads(path.read_text(encoding='utf-8'))
  return data if isinstance(data,dict) else {}
 except Exception as _e:
  quiet('保存された値を読めない（既定で続ける）',_e)
  return {}


def _prune_expired(sessions):
 now=datetime.now()
 kept={}
 for eq,entry in sessions.items():
  try:
   if isinstance(entry,dict) and datetime.fromisoformat(entry.get('expires_at',''))>now:
    kept[eq]=entry
  except Exception as _e:
   quiet('日時として読めない（無いものとして続ける）',_e)
   continue
 return kept


def session_status(equipment,login_id='',pc_name=''):
 """現在このequipmentの編集セッションを誰が保持しているか(読み取りのみ、
 排他制御なし。schedule.lock.jsonのlock_status()と同じ位置づけ)。"""
 if SCHEDULE_SHARE_PATH is None:
  return {'configured':False}
 equipment=str(equipment or '').strip()
 entry=_prune_expired(_read_sessions_raw()).get(equipment) if equipment else None
 if not entry:
  return {'configured':True,'held':False}
 # **持ち主かどうかの比べ方は acquire_session と1つにそろえる**(§9.211 ②)。
 # 以前は「login_id も pc_name も空なら必ず False」としていたため、素性を
 # 名乗れない端末は**自分が取ったセッションで自分の書込を423にしていた**
 # (acquire は通るのに require_session だけが弾く、という分かりにくい形)。
 # PC名は§9.208 ⑧で必ず取れるようにしたので通常は起きないが、判定が
 # 2通りある状態そのものを残さない。
 mine=(entry.get('login')==login_id and entry.get('pc')==pc_name)
 return {'configured':True,'held':True,'holderLogin':entry.get('login',''),
         'holderPc':entry.get('pc',''),'expiresAt':entry.get('expires_at'),'mine':mine}


def sessions_all(login_id='',pc_name=''):
 """いま生きている編集セッションを**全部**返す(§9.211 ②)。

 画面の在席表示のため。`session_status()`は設備1つぶんしか答えられないので、
 「誰が入っているか」を帯へ出すにはこちらが要る。**読むだけ**(排他なし)。
 期限切れは`_prune_expired`で落ちるので、返るのは今この瞬間の持ち主だけ。
 """
 if SCHEDULE_SHARE_PATH is None:
  return {'configured':False,'sessions':[],'me':{'loginId':login_id,'pcName':pc_name}}
 live=_prune_expired(_read_sessions_raw())
 out=[]
 for eq in sorted(live):
  entry=live[eq]
  out.append({'equipment':eq,
              'holderLogin':entry.get('login',''),'holderPc':entry.get('pc',''),
              'expiresAt':entry.get('expires_at'),'acquiredAt':entry.get('acquired_at'),
              'takenFrom':entry.get('taken_from') or None,
              'mine':entry.get('login')==login_id and entry.get('pc')==pc_name})
 return {'configured':True,'sessions':out,'ttlSec':SESSION_TTL_SEC_DEFAULT,
         'me':{'loginId':login_id,'pcName':pc_name}}


def _session_door(op,equipment,login_id,pc_name,ttl_sec=None):
 """編集セッションの書く側は Rust の口（`/__core/schedule/session/*`・§9.728）。置き場と名乗りを渡して答えを返す。
 他端末が持っているときは`SessionHeldError`、それ以外の失敗は`ScheduleUnavailableError`。"""
 shared=_require_configured()
 out=_door(f'/__core/schedule/session/{op}',{'shared':str(shared),'equipment':equipment,'login':login_id,'pc':pc_name,
                                              'ttlSec':ttl_sec if ttl_sec is not None else SESSION_TTL_SEC_DEFAULT})
 if out.get('ok'):return out
 if out.get('kind')=='held':raise SessionHeldError(out.get('equipment') or equipment,out.get('login',''),out.get('pc',''))
 raise ScheduleUnavailableError(str(out.get('text') or '編集セッションの口が失敗しました。'))


def take_over_session(equipment,login_id,pc_name,ttl_sec=None):
 """**持ち主を強制的に入れ替える**(§9.211 ②、利用者の指示)。

 セッションはTTL(既定90秒)で自然に消える。それでも奪う手立てが要るのは、
 「抜けているのに残っている」時間が現場では長すぎるため——
   - 端末ごと落ちて解放(release)が届かなかった
   - 共有への置き換えが失敗して解放だけが落ちた(§9.108)
   - ブラウザが残ったままハートビートだけ打ち続けている
 のいずれでも、待つしか手立てが無いと**その設備の予定を誰も直せない**。

 奪われた側は**次のハートビート(25秒以内)で423**になり、その場でREADONLYへ落ちる。
 気づかないまま書き続けることは無い(書込APIも`require_session()`で二重に弾く)。
 誰から奪ったかは`taken_from`として残す——**黙って入れ替えない**。
 書く側（奪って待って確かめる）は Rust（`schedule_sessions`・§9.728）。"""
 equipment=str(equipment or '').strip()
 if not equipment:raise ValueError('設備名を指定してください。')
 out=_session_door('take-over',equipment,login_id,pc_name,ttl_sec)
 taken_from=out.get('takenFrom') or None
 app_logger().info('スケジュール編集権を引き継ぎました: %s <- %s (%s@%s)',equipment,taken_from,login_id,pc_name)
 return {'expiresAt':out['expiresAt'],'takenFrom':taken_from}


def acquire_session(equipment,login_id,pc_name,ttl_sec=None):
 """取得(自分がまだ保持していなければ新規、既に保持していれば延長=ハートビートも兼ねる)。
 他端末が保持中ならSessionHeldError。延長で監査の跡（誰から奪ったか）を消さない・新規は書いて待って確かめる
 （書く側は Rust・§9.728）。"""
 equipment=str(equipment or '').strip()
 if not equipment:raise ValueError('設備名を指定してください。')
 return _session_door('acquire',equipment,login_id,pc_name,ttl_sec)['expiresAt']


def release_session(equipment,login_id,pc_name):
 """自分が保持している分だけ解放する(他端末が既に上書きしていたら何もしない)。ベストエフォート。"""
 if SCHEDULE_SHARE_PATH is None:return
 equipment=str(equipment or '').strip()
 if not equipment:return
 try:_session_door('release',equipment,login_id,pc_name)
 except Exception as e:
  app_logger().warning('スケジュール編集セッションの解放に失敗しました: %s',e)


def release_my_sessions(login_id,pc_name):
 """自分が持っている編集セッションを**全部**手放す（§9.301 ②）。終わるときの片付け用で、
 **1回の書き込みでまとめて消す**（終了は待たせたくない場面）。戻り値は手放した設備名。
 **ベストエフォート**——消せなくても期限で消える。"""
 if SCHEDULE_SHARE_PATH is None:return []
 try:return _session_door('release-mine','',login_id,pc_name).get('released') or []
 except Exception as e:
  app_logger().warning('編集セッションの一括解放に失敗しました: %s',e)
  return []


def require_session(equipment,login_id,pc_name):
 """書込系ハンドラの入口用: このequipmentの編集セッションを自分が保持して
 いる(または誰も保持していない)ことを確認する。他端末が保持中なら
 SessionHeldError。schedule_share_path未設定時は素通し(with_write()側の
 ScheduleNotConfiguredに任せる)。"""
 equipment=str(equipment or '').strip()
 if not equipment or SCHEDULE_SHARE_PATH is None:return
 status=session_status(equipment,login_id,pc_name)
 if status.get('held') and not status.get('mine'):
  raise SessionHeldError(equipment,status.get('holderLogin',''),status.get('holderPc',''))


def ensure_meta_table(c):
 cur=c.cursor()
 cur.execute("SELECT name FROM sqlite_master WHERE type='table' AND name=?",[META_TABLE])
 if not cur.fetchone():
  cur.execute(f'CREATE TABLE [{META_TABLE}] ([改訂番号] INTEGER, [最終更新者ID] TEXT, [最終更新日時] DATETIME)')
  cur.execute(f"INSERT INTO [{META_TABLE}] ([改訂番号],[最終更新者ID],[最終更新日時]) VALUES (0,'',Now())")
  c.commit()


def _read_revision_only(c):
 """テーブル未作成(初回)でも例外にせず0を返す、読み取り専用接続向けの版。"""
 try:
  cur=c.cursor();cur.execute(f'SELECT [改訂番号] FROM [{META_TABLE}] LIMIT 1')
  row=cur.fetchone()
  return int(row[0]) if row and row[0] is not None else 0
 except sqlite3.OperationalError:
  return 0


# ========================================================================
# 共有の見張り(§9.188)
# ========================================================================
# 以前は**GETのたびにfetch_snapshot()**を呼んでおり、1画面を開くだけで共有
# ファイル全体のbackup()が何度も走っていた。共有(Box等)越しでは1回が数百ms
# かかり、しかもそのあいだ共有ファイルを掴むので、他の端末の書込とぶつかる。
#
# 直したのは「いつ写すか」だけで、**読む先は今までどおり手元の作業コピー**。
#   ・改訂番号だけを見る(1行のSELECT。全体のbackup()より桁違いに軽い)
#   ・変わっていなければ写さない。写しはそのまま使う
#   ・変わっていたら写す。写したら**しばらく休む**(既定30秒)——更新が
#     続いているときに毎回写すと、こちらが共有を掴み続けることになる
#
# 「最後に確かめた時刻」を持ち、間隔の内側なら読みは共有へ触らない。
# **見張りが止まっていても読めること**が最優先なので、確かめてから
# 間隔を過ぎていたらその場で写す(＝従来の挙動へ落ちる)。
# 見張りの状態（最後に最新と確かめた時刻・そのときの共有の見かけ・写した回数・休み・書込役が答えた改訂番号…）の持ち主は
# Rust の`schedule_watch`の1か所（§9.729）。ここは口を呼ぶだけ。決める（取り直すか）のは`schedule_snapshot`。


def _watch_state():
 """見張りのいまの状態（Rust の持ち物の写し）。signature は(更新時刻ns, バイト数)か None。"""
 st=_door('/__core/schedule/watch/get',{})
 sig=st.get('signature')
 st['signature']=tuple(sig) if sig else None
 return st


def _watch_note(**kw):
 """見張りの記録（`error`・`changed`・`running`）。記録できなくても読み書きは止めない。"""
 try:_door('/__core/schedule/watch/note',kw)
 except ScheduleUnavailableError as e:quiet('見張りの記録を残せない（読み書きは続ける）',e)


def watch_reset(paused_only=False):
 """見張りの状態を白紙へ（試験用）。`paused_only`なら写した直後の休みだけ解く。"""
 _door('/__core/schedule/watch/reset',{'pausedOnly':bool(paused_only)})


def watch_enabled():
 v=str(path_config_value('schedule_watch_enabled','auto') or 'auto').strip().lower()
 return v!='off'


def watch_interval_sec():
 try:n=int(path_config_value('schedule_watch_interval_sec',SCHEDULE_WATCH_INTERVAL_SEC_DEFAULT))
 except (TypeError,ValueError):n=SCHEDULE_WATCH_INTERVAL_SEC_DEFAULT
 return max(5,n)


def watch_pause_sec():
 try:n=int(path_config_value('schedule_watch_pause_sec',SCHEDULE_WATCH_PAUSE_SEC_DEFAULT))
 except (TypeError,ValueError):n=SCHEDULE_WATCH_PAUSE_SEC_DEFAULT
 return max(0,n)


def expect_revision(rev):
 """書込役（§9.192）が「改訂番号 rev まで書いた」と答えたことを覚える（§9.613）。

 中継で書いたあと、手元の写しは**まだ書く前のまま**のことがある（写した直後の休み・
 共有の見かけの控え・Box の同期待ち）。覚えた番号に写しが届くまでは、休みも見かけも
 当てにせず確かめ直す——でないと、書いた本人の画面へ書く前の並びを返す。"""
 try:rev=int(rev)
 except (TypeError,ValueError):return
 _door('/__core/schedule/watch/expect',{'rev':rev})


def _behind():
 """写しが、書込役の答えた改訂番号へまだ届いていないか（§9.613）。"""
 exp=int(_watch_state()['expect'] or 0)
 if not exp:return False
 mine=local_revision()
 return mine is None or mine<exp


def revision_of(c):
 """開いている接続（写し）の改訂番号。表が無ければ0（読むだけ・作らない）。"""
 return _read_revision_only(c)


def shared_revision():
 """共有側の改訂番号。**開けなければNone**（無いのか読めないのかは
    ここでは区別しない——呼び出し側は「確かめられなかった」として扱う）。
    共有ファイルを開く前に`Path.exists()`を挟まない(CLAUDE.mdの約束)。"""
 shared=SCHEDULE_SHARE_PATH
 if not shared:return None
 try:
  c=connect(shared,True,'sqlite')
  try:return _read_revision_only(c)
  finally:c.close()
 except Exception as e:
  _watch_note(error=str(e))
  return None


def local_revision():
 if not SCHEDULE_CACHE_PATH.exists():return None
 try:
  c=connect(SCHEDULE_CACHE_PATH,True,'sqlite')
  try:return _read_revision_only(c)
  finally:c.close()
 except Exception as _e:
  quiet('写しの改訂番号を読めない（分からないものとして扱う）',_e)
  return None


def _shared_signature():
 """共有ファイルの見かけ(更新時刻・バイト数)。**確かめられなければNone**。

 共有越しでは「statだけ失敗してopenは成功する」ことがある(CLAUDE.md)。
 ここは**確認のためだけ**に使うので、失敗は「分からない」として扱い、
 それを理由に読みを止めない(分からないときは時間の窓で判断する)。"""
 shared=SCHEDULE_SHARE_PATH
 if not shared:return None
 try:
  st=shared.stat()
  return (int(st.st_mtime_ns),int(st.st_size))
 except Exception as _e:
  quiet('数として読めない（既定で続ける）',_e)
  return None


def _snapshot_is_fresh():
 """手元の写しをそのまま使ってよいか。決めるのは`schedule_snapshot.snapshot_fresh()`（Rust にも在る・§9.725）。

 **見かけが変わっていたら、間隔の内側でも写し直す**——アプリの外から共有ファイルを差し替えることがある
 (検証用の種入れ・別のツール)。見かけが確かめられないときだけ、時間の窓で判断する。"""
 if not watch_enabled():return False
 st=_watch_state();verified=st['verified_at'];sig=st['signature']
 if not verified:return False
 return schedule_snapshot.snapshot_fresh(True,verified,_behind(),_shared_signature(),sig,time.time(),watch_interval_sec(),SCHEDULE_CACHE_PATH.exists())


def mark_verified(revision=None,fetched=False,signature=None):
 """「写しは最新」と分かった時刻を記録する。書込のあと(＝手元が正)や、
    改訂番号が一致したときに呼ぶ。

 signatureは**確かめる前に**取った共有ファイルの見かけを渡すこと。
 取ったあとに取り直すと、写しているあいだに他の端末が書いた変更を
 「見た」ことにしてしまい、二度と写し直さなくなる。"""
 sig=signature if signature is not None else _shared_signature()
 _door('/__core/schedule/watch/mark',{'revision':revision,'fetched':bool(fetched),'signature':list(sig) if sig else None,
                                      'pauseSec':watch_pause_sec() if fetched else 0})


def watch_check():
 """1回ぶんの見張り。戻り値: 'fetched'（写した）/'same'（変化なし）/
    'paused'（休み中）/'unknown'（確かめられなかった）/'off'（見張らない）。"""
 if not watch_enabled():return 'off'
 if not SCHEDULE_SHARE_PATH:return 'off'
 paused=bool(_door('/__core/schedule/watch/checked',{}).get('paused'))
 if paused and not _behind():return 'paused'
 sig=_shared_signature()   # **読む前に**取る(§9.188)
 rev=shared_revision()
 if rev is None:
  # 共有が読めない。**写しがあるなら黙って使い続ける**(fail-open)。
  return 'unknown'
 known=_watch_state()['signature']
 # **見かけが変わっていたら改訂番号を信じない**（決めるのは`schedule_snapshot.check_plan()`）。改訂番号を上げずに中身が
 # 差し替わることがある(検証用の種入れ・別のツール)。ここで「同じ」と記録してしまうと、以後の読みが古い写しを最新だと思い込む。
 mine=local_revision()
 if schedule_snapshot.check_plan(True,True,False,_behind(),rev,sig,known,mine)=='same':
  mark_verified(revision=rev,signature=sig)
  return 'same'
 try:
  fetch_snapshot(force=True)
 except Exception as e:
  _watch_note(error=str(e))
  return 'unknown'
 _watch_note(changed=True)
 return 'fetched'


def watch_status():
 """画面へ出す状態(§9.188)。**覚えていることは画面に書く**——黙って
    古い写しを見せると「他のPCの変更が来ない」と受け取られる。"""
 st=_watch_state()
 now=st['now']
 age=lambda t:(None if not t else round(now-t,1))
 return {
  'enabled':watch_enabled(),
  'running':st['running'],
  'intervalSec':watch_interval_sec(),
  'pauseSec':watch_pause_sec(),
  'revision':st['revision'],
  'snapshotAgeSec':age(st['snapshot_at']),
  'verifiedAgeSec':age(st['verified_at']),
  'lastChangeAgeSec':age(st['last_change_at']),
  'pausedForSec':max(0,round(st['paused_until']-now,1)) or None,
  'checks':st['checks'],'fetches':st['fetches'],
  'lastError':st['last_error'],
  'configured':bool(SCHEDULE_SHARE_PATH),
 }


_core_registered=False


def register_core():
 """共有の予定の場所（共有・手元の写し）を Rust へ預ける（`/__core/schedule/config`・§9.733）。

 **場所を起動時に1回決めるのは Python**（データソースの役割までたどる決めがここに在る）。Rust は預かった場所で
 予定の応答の前ごしらえ（写しの新しさの確かめ・取り直し）をする。預けられなくても読み書きは止めない（次に呼ぶとき試す）。"""
 global _core_registered
 if _core_registered:return
 try:
  _door('/__core/schedule/config',{'shared':str(SCHEDULE_SHARE_PATH) if SCHEDULE_SHARE_PATH else None,'cache':str(SCHEDULE_CACHE_PATH)})
  _core_registered=True
 except ScheduleUnavailableError as e:quiet('共有の予定の場所を Rust へ預けられない（次に呼ぶとき試す）',e)


def fetch_snapshot(force=False):
 """共有ファイルをローカルの作業コピーへ整合性のとれた状態で取得する
 (sqlite3.Connection.backup()。単純なファイルコピーは書込中に壊れたコピーを
 作りうるため使わない、§4.2手順2)。取得・検証に失敗した場合は直前に取得
 できていた最後の正常ローカルキャッシュへフォールバックする(§4.5)。
 キャッシュも無ければScheduleUnavailableError。
 戻り値: (ローカルパス, stale: bool)"""
 register_core()
 shared=_require_configured()
 # **見張りが「最新」と言っているうちは共有へ触らない**(§9.188)。
 # 書込(with_write)は必ずforce=Trueで来るので、排他の保証は変わらない。
 if not force and _snapshot_is_fresh():
  return SCHEDULE_CACHE_PATH,False
 sig=_shared_signature()   # **写す前に**取る(写しているあいだの変更を見落とさない)
 # 共有→一時ファイル→検め→置き換え（だめなら写し込む）→前の写しへ倒す、のファイルの上の仕事は Rust（§9.726）。
 # 一時ファイル名は呼び出しごとに一意（Rust が決める）——GET系からロック無しで同時に呼ばれても取り合わない（最終の置き換えは
 # OSレベルでアトミックなので、どちらが後でも常に完全な写しが残る）。
 out=_door('/__core/schedule/fetch',{'shared':str(shared),'cache':str(SCHEDULE_CACHE_PATH)})
 kind=out.get('kind')
 if not out.get('ok'):raise ScheduleUnavailableError(str(out.get('text') or '共有データを取得できませんでした。'))
 if kind=='fresh':
  mark_verified(revision=local_revision(),fetched=True,signature=sig)
  return SCHEDULE_CACHE_PATH,False
 if kind=='empty':
  mark_verified(revision=0,fetched=True)
  return SCHEDULE_CACHE_PATH,False
 # 取れなかったので前の写しを使う（理由は記録に残す・§4.5）
 app_logger().warning('スケジュールデータの取得に失敗しました(%s): %s',shared,out.get('reason') or '')
 return SCHEDULE_CACHE_PATH,True


def _door(path,body):
 """Rust の口を呼んで答え（JSON）を返す。道が無い・届かない・JSON でないは`ScheduleUnavailableError`（呼び手は理由を画面へ出す）。"""
 try:
  status,_h,raw=core_call.call('POST',path,body=json.dumps(body,ensure_ascii=False).encode('utf-8'),headers={'Content-Type':'application/json'},timeout=60.0)
  val=json.loads(raw.decode('utf-8'))
 except (core_call.CoreUnavailable,ValueError) as e:
  raise ScheduleUnavailableError(f'共有の予定の口（Rust）を呼べません: {e}') from e
 if status!=200 or not isinstance(val,dict):
  raise ScheduleUnavailableError(f'共有の予定の口の答えが読めません（{path}・{status}）')
 return val


def _check(out):
 """口の失敗の答え → 例外（種類は Rust の`fail_json`）。成功ならそのまま返す。"""
 if out.get('ok'):return out
 kind=out.get('kind')
 if kind=='held':raise LockHeldError(out.get('login',''),out.get('pc',''),int(out.get('remaining') or 5))
 if kind=='conflict':raise RevisionConflictError(out.get('revision'))
 raise ScheduleUnavailableError(str(out.get('text') or '共有のスケジュールの口が失敗しました。'))


def with_write(login_id,pc_name,uid,apply_fn,with_revision=False):
 """§4.2の全サイクル。apply_fn(conn)はローカルの作業コピーへ変更を加えて
 良い(コミットは呼び出し側で行うため、apply_fn内でのcommitは不要)。
 戻り値はapply_fnの戻り値。

 錠・共有の取り直し・版の確かめ・共有への押し出しは Rust の口（`/__core/schedule/begin`・`end`・`abort`・§9.727）。
 ここは「口で始める → 手元の写しを書き換える → 口で終える」の間（apply_fn）だけを持つ。
 **古い写しへ書いて共有へ戻さない**（取れなければ口が断る・§9.638）／**版を確かめられなければ書かない**（§9.638）。

 例外: ScheduleNotConfigured / LockHeldError(423想定) /
 RevisionConflictError(409想定) / ScheduleUnavailableError。
 with_revision=True なら (戻り値, 書いたあとの改訂番号) を返す（§9.613。画面が「この番号より古い
 読みは書く前のもの」と見分けるため）。"""
 register_core()
 shared=_require_configured()
 sig=_shared_signature()   # **取り直す前に**取る(取り直しているあいだの他端末の変更を見落とさない)
 begun=_check(_door('/__core/schedule/begin',{'shared':str(shared),'cache':str(SCHEDULE_CACHE_PATH),'login':login_id,'pc':pc_name,
                                              'ttlSec':_lock_ttl_sec(),'verifyDelayMs':int(_lock_verify_delay_sec()*1000)}))
 cid=begun['id']
 try:
  # 書込は**必ず取り直す**(§9.188)。取り直したので見張りの状態も更新する（共有が無い初回は改訂番号0）。
  mark_verified(revision=begun.get('revision'),fetched=True,signature=sig if begun.get('fetched')=='fresh' else None)
  c=connect(SCHEDULE_CACHE_PATH,False,'sqlite')
  try:
   result=apply_fn(c)
   c.commit()
  finally:
   c.close()
 except BaseException:
  try:_door('/__core/schedule/abort',{'id':cid})
  except Exception as _e:quiet('錠を返す口を呼べない（期限で切れる）',_e)
  # 予定の行を書く口（Rust・§9.732）は自分の取引で確定するので、途中で失敗すると**一部だけ手元の写しへ入っている**。
  # 「確かめた」ことにせず、次の読みで共有から取り直す。
  _watch_note(invalidate=True)
  raise
 done=_check(_door('/__core/schedule/end',{'id':cid,'uid':uid}))
 # 反映したので**手元の写しが正**。次の読みで写し直さない(§9.188)。
 mark_verified(revision=local_revision())
 return (result,done.get('revision')) if with_revision else result
