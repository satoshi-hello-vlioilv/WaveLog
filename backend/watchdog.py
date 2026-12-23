"""watchdog.py: プロセスの寿命（片付けて終わる・明示停止）。

app.pyから起動制御を切り離したもの。業務機能の変更が起動・停止の挙動へ
影響しないようにするため、プロセスの寿命に関わる処理はここへ集める。

**終わり方は`_exit()`の1箇所**（片付け＝書込役・編集セッション・在席を通ってから）。
入口は2つ: 窓を閉じる（デスクトップ版の窓口`program/sidecar.py`が標準入力の閉じで呼ぶ）と、
明示停止（`/api/shutdown`・開発と網の入口を止める）。画面の「アプリを終了」（`/api/app/quit`・§9.301 ②）は
§9.556 で外した——×で窓を閉じれば同じ片付けを通るので、口を2つ持たない（利用者の指示）。

以前のブラウザ版は「開いているタブが0件になったら終わる」見張り（タブごとのハートビート・
閉じた通知・猶予8秒／90秒・§9.98）を持っていた。§9.548 でブラウザ版の起動の道を外したので、
その見張りも外した——窓を閉じれば窓口の入力が閉じるので、推し量る必要が無い。

os._exit()を使うのは、別スレッドからsys.exit()を呼んでもそのスレッドが
終わるだけでプロセス自体は終了しないため(SystemExitはスレッドローカル)。
"""
from flask import jsonify
import ctypes
import faulthandler
import os
import sys
import threading
import time

from . import schedule_sync
from .logging_setup import launcher_logger
from .quiet import quiet

# 片付けに使ってよい時間（§9.301 ②）。**終了そのものは止めない**——共有が
# 不調でも閉じられなくなっては困る（§9.108「確認のつもりの1行が唯一の失敗
# 原因になる」と同じ理由）。片付けは別スレッドで走らせ、この秒数で見切る。
TEARDOWN_BUDGET_SEC=3.0


def teardown():
 """終わる前の片付け（§9.301 ②、利用者の指示「安全なアプリの終了ボタンも
 欲しいです」）。

 **落ちるときに必ず1回だけ通る道**——`_exit()`から呼ぶので、タブを閉じた
 ときも`stop.bat`のときも終了ボタンのときも同じ片付けが走る（3つ持つと、
 どれか1つだけ片付け忘れる）。

 片付けないと、その端末が持っていた**共有の目印が期限まで残る**:
  ・書込役の目印(schedule.owner.json、既定90秒)……他の端末はその間ずっと
    「書込役は生きている」と信じ、書き込みのたびに届かない相手を待つ
    （利用者の報告「書き込み失敗するような場合」の正体・§9.301 ①）。
  ・編集セッション(schedule.sessions.json、既定90秒)……他の端末が
    その設備を読み取り専用のまま待たされる（§9.211 ②）。
  ・在席(presence/<端末キー>.json)……接続状況に幽霊が残る（§9.272）。

 **どれも失敗してよい**（期限で消えるのが本来の保険）。戻り値は片付けた
 内容で、終了ボタンが「何をしたか」を画面へ出せるようにしてある（§4）。
 """
 done={'owner':False,'sessions':[],'errors':[]}
 # 書込役をやめ（いちばん効く。次の端末が期限を待たずに引き継げる）、編集セッションを手放し、在席を閉じる（全部 Rust・§9.792・§9.808）
 try:
  got=schedule_sync.leave()
  done['owner']=bool(got.get('owner'));done['sessions']=got.get('sessions') or []
 except Exception as e:
  done['errors'].append(f'書込役・編集セッション・在席: {e}')
 return done


def _teardown_within_budget(log):
 """片付けを**時間で見切る**。共有が不調なときに終了が止まらないように、
 別スレッドで走らせて`TEARDOWN_BUDGET_SEC`だけ待つ。"""
 out={}
 def run():
  try:out.update(teardown() or {})
  except Exception as e:out['errors']=[str(e)]
 t=threading.Thread(target=run,name='teardown',daemon=True)
 t.start()
 t.join(TEARDOWN_BUDGET_SEC)
 if t.is_alive():
  log.info('片付け      : 時間切れ（%.1f秒）。共有の目印は期限で消えます',
           TEARDOWN_BUDGET_SEC)
  return {'timeout':True}
 log.info('片付け      : 書込役=%s / 編集セッション=%s%s',
          'やめた' if out.get('owner') else 'なし',
          ('、'.join(out.get('sessions') or []) or 'なし'),
          ('  ※'+' / '.join(out['errors']) if out.get('errors') else ''))
 return out


# 終了の見切り（§9.683）。`os._exit`の前（記録の書き出し・ハンドラの錠）や`os._exit`そのもの
# （Windows の`ExitProcess`は他の糸が錠を持っていると返らないことがある）で止まっても、
# プロセスが残らないように、片付けの持ち時間に足した秒数で**外から強制終了**する。
HARD_EXIT_GRACE_SEC=2.0


def _hard_exit(code):
 """OS に直接頼んでプロセスを終わらせる（`os._exit`が返らないときの最後の手）。"""
 try:
  # Windows の`os.kill`は CTRL_C/CTRL_BREAK 以外の番号なら`TerminateProcess`を呼ぶ（終了コードは番号）。ほかは SIGKILL
  os.kill(os.getpid(),9)
 except Exception as _e:
  quiet('強制終了を呼べない（os._exit に任せる）',_e)
 os._exit(code)


def _terminate_now(code):
 """終わる最後の1手。Windows では`ExitProcess`（＝`os._exit`）を通さず`TerminateProcess`を直接呼ぶ。

 `ExitProcess`は他の糸を先に止めてから DLL の後始末へ進むので、そこで錠待ちに入ると
 **見張りの糸も既に居らず**誰も終わらせられない（§9.768 の windows CI で「入力を閉じても終わらない」を観測）。
 `TerminateProcess`は後始末を通らず即座に終わる。

 **ハンドルの型を必ず付ける**: `GetCurrentProcess`の疑似ハンドル（-1）は、型を付けないと 32bit の整数として渡り、
 64bit の Windows では無効なハンドルになって**黙って失敗する**（§9.683・§9.785 で2度踏んだ）。
 返ってきたら失敗なので、実績のある`os.kill`の道（`_hard_exit`）へ倒す。"""
 if sys.platform=='win32':
  try:
   k=ctypes.WinDLL('kernel32')   # 自分だけの入口（共用の`ctypes.windll`に型を付けて他の呼び手を変えない）
   k.GetCurrentProcess.restype=ctypes.c_void_p
   k.TerminateProcess.argtypes=(ctypes.c_void_p,ctypes.c_uint)
   k.TerminateProcess(k.GetCurrentProcess(),code)
  except Exception as _e:
   quiet('TerminateProcess を呼べない（os.kill に任せる）',_e)
  _hard_exit(code)
 os._exit(code)


def _arm_hard_exit(code,delay=None):
 """終わる処理が`delay`秒で終わらなければ強制終了する見張りを立てる（戻り値は糸）。"""
 wait=(TEARDOWN_BUDGET_SEC+HARD_EXIT_GRACE_SEC) if delay is None else delay
 def guard():
  time.sleep(wait)
  _hard_exit(code)
 t=threading.Thread(target=guard,name='hard-exit',daemon=True)
 t.start()
 # 上の見張りも Python の糸なので、実行権（GIL）を握ったまま固まられると動けない。もう1段は C の糸で待ち、
 # **全部の糸がどこで止まっているかを標準エラーへ書いてから**終わらせる（§9.792 の追補・windows CI で3回目の「終わらない」）
 try:
  faulthandler.dump_traceback_later(wait+1.0,exit=True)
 except Exception as _e:
  quiet('C の見張りを立てられない（標準エラーが無い等。Python の見張りだけで続ける）',_e)
 return t


def _exit(reason,code=0):
 """終了理由を必ず記録してからプロセスを終了する(仕様書2.6)。

 **記録の前に片付ける**（§9.301 ②）——共有の目印を残したまま落ちると、
 他の端末が期限（既定90秒）まで待たされる。"""
 _arm_hard_exit(code)    # 先に立てる（以降のどこで止まっても外から終わらせる）
 log=launcher_logger()
 log.info('終了理由    : %s',reason)
 try:_teardown_within_budget(log)
 except Exception as e:log.warning('片付けで例外: %s',e)
 # OS の後始末が済まずにプロセスが残ったとき、残った糸の番号と突き合わせる（§9.793 で「1本がカーネルの中で待つ」のを観測）
 log.info('残っている糸: %s','、'.join(f'{t.name}({t.native_id})' for t in threading.enumerate()))
 log.info('--- 終了 ---')
 for handler in log.handlers:
  try:handler.flush()
  except Exception as _e:quiet('ログを書き切れない（終了は続ける）',_e)
 _terminate_now(code)

def install(app):
 """明示停止の口を Flask アプリへ登録する。ハートビートは Rust が答える（`presence_service.rs`・§9.808）。"""
 @app.post('/api/shutdown')
 def shutdown():
  """明示停止（開発と網の入口を止める・§9.548）。応答を返してから終了したいので少し遅らせる。
     片付け（書込役・編集セッション・在席）は`_exit()`が持つ（§9.301 ②）。"""
  threading.Timer(0.3,lambda:_exit('明示停止の要求を受け付けた(/api/shutdown)')).start()
  return jsonify(ok=True,stopping=True)

 return app
