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

三段目(§9.11・編集セッション): 上記1・2はデータの整合を守る機構で、書込1回
ごとに数百ms保持するだけの短命ロックである。これとは別に「設備単位で同時に
1人しか編集作業に入れない」ための分単位の錠を、schedule.sessions.json という
別ファイルで管理する（書く側と画面の口は Rust の`schedule_sessions`）。

錠・写しの取り直し・版の確かめ・押し出し・見張りは Rust が持つ（§9.727・§9.791）。
ここは場所と名乗りを渡して口を呼び、`apply_fn`を手元の写しに当てるだけ。
"""
from pathlib import Path

import json

from . import core_call
from . import paths
from .config import (SCHEDULE_LOCK_TTL_SEC_DEFAULT, SCHEDULE_LOCK_VERIFY_DELAY_MS_DEFAULT,
                     SCHEDULE_LOCK_VERIFY_DELAY_NETWORK_MS)
from .db_access import SCHEDULE_SHARE_PATH, SCHEDULE_CACHE_PATH, connect, path_config_value
from .logging_setup import app_logger
from .quiet import quiet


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


# ------------------------------------------------------------------------
# 編集セッション(§9.11): 「この設備のスケジュール画面を開いている間」の助言的な錠。データ本体の整合は with_write() の
# 錠＋改訂番号が守り、こちらは「同じ設備を2人が同時にいじり始めない」ための安全策。画面の口（取る・延ばす・奪う・返す・
# 在席）は Rust（`schedule_sessions.rs`・§9.791）。ここに残るのは、予定を書く口の入口の確かめと、終わるときの片付けだけ。
def _session_door(op,login_id,pc_name,equipment=''):
 out=_door(f'/__core/schedule/session/{op}',{'shared':str(_require_configured()),'equipment':equipment,'login':login_id,'pc':pc_name})
 if out.get('ok'):return out
 if out.get('kind')=='held':raise SessionHeldError(out.get('equipment') or equipment,out.get('login',''),out.get('pc',''))
 raise ScheduleUnavailableError(str(out.get('text') or '編集セッションの口が失敗しました。'))


def release_my_sessions(login_id,pc_name):
 """自分が持っている編集セッションを**全部**手放す（§9.301 ②）。終わるときの片付け用で、
 **1回の書き込みでまとめて消す**（終了は待たせたくない場面）。戻り値は手放した設備名。
 **ベストエフォート**——消せなくても期限で消える。"""
 if SCHEDULE_SHARE_PATH is None:return []
 try:return _session_door('release-mine',login_id,pc_name).get('released') or []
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
 _session_door('check',login_id,pc_name,equipment)


# ========================================================================
# 手元の写し(§9.188)
# ========================================================================
# 読む先はいつも手元の写し。取り直すかの決め・取り直し・見張り（裏の周回・いま取り込む・状態）は Rust の1か所
# （`plan_prep`・`schedule_watcher`・§9.791）。ここは写しを開く前に口を1回通すだけ。


def share_state():
 """錠と見張りのいまの状態（失敗の報告に添える・§9.578）。画面が読む口と同じ答え。"""
 return {k:core_call.get_json(f'/api/schedule/{p}-status')[1] for k,p in (('lock','lock'),('watch','sync'))}


def catch_up(rev):
 """書込役（§9.192）が「改訂番号 rev まで書いた」と答えた。写しがそこへ届くまで古いとみなし、すぐ取り込みに行く（§9.613）。"""
 _door('/__core/schedule/caught',{'rev':rev})


def fetch_snapshot(force=False):
 """手元の写しを使える形にして返す: (ローカルパス, stale: bool)。`force`なら共有から必ず取り直す。
 見張りが「最新」と言っているうちは共有へ触らない。取れなければ前の写し（stale=True）、それも無ければ
 ScheduleUnavailableError（§4.5）。"""
 out=_door('/__core/schedule/prepare',{'shared':str(_require_configured()),'cache':str(SCHEDULE_CACHE_PATH),'force':bool(force)})
 if not out.get('ok'):raise ScheduleUnavailableError(str(out.get('text') or '共有データを取得できませんでした。'))
 return SCHEDULE_CACHE_PATH,bool(out.get('stale'))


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
 shared=_require_configured()
 # 書込は**必ず取り直す**(§9.188)。取り直した・押し出した・途中で失敗した、を見張りに覚えさせるのも口の側（§9.791）
 cid=_check(_door('/__core/schedule/begin',{'shared':str(shared),'cache':str(SCHEDULE_CACHE_PATH),'login':login_id,'pc':pc_name,
                                            'ttlSec':_lock_ttl_sec(),'verifyDelayMs':int(_lock_verify_delay_sec()*1000)}))['id']
 try:
  c=connect(SCHEDULE_CACHE_PATH,False,'sqlite')
  try:
   result=apply_fn(c)
   c.commit()
  finally:
   c.close()
 except BaseException:
  try:_door('/__core/schedule/abort',{'id':cid})
  except Exception as _e:quiet('錠を返す口を呼べない（期限で切れる）',_e)
  raise
 done=_check(_door('/__core/schedule/end',{'id':cid,'uid':uid}))
 return (result,done.get('revision')) if with_revision else result
