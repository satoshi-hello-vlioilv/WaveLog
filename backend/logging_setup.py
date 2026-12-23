"""logging_setup.py: ログの初期化（Python の側の書き手）。

「起動しない」「画面が開かない」「処理が止まった」という現象を、利用者の説明だけに頼らず調査できるようにするための
記録。目的別に2系統へ分ける。

  launcher.log : 起動入口の記録（Python 環境・起動前の確認・起動の可否・終了理由）
  app.log      : アプリ本体の記録（リクエスト処理中のエラー等。Rust の側も同じファイル・同じ書式で足す）

置き場はユーザー別のローカル領域（%LOCALAPPDATA%\\WaveLog\\logs）。共有フォルダー配置でも端末どうしで衝突しない。

**1件ごとに開いて足して閉じる**（`_Appender`・§9.802）。開いたまま持つと、Windows ではその間だれもファイルの名前を
変えられず、世代を送る（1MB を越えたら `app.log.1` へ）ことも、画面から消すこともできない。世代を送る・短くするのは
Rust の`log_file.rs`の1か所で、ここは足すだけ。
"""
import logging
import os
import sys

from .paths import APP_ROOT, logs_dir
from .quiet import quiet

_FORMAT='%(asctime)s %(levelname)-7s [%(name)s] %(message)s'


class _Appender(logging.Handler):
 """1件を1回の書き込みで足す（トレースバックつきの長い1件に、相手の1件が割り込まない）。"""

 def __init__(self,path):
  super().__init__()
  self.path=path
  self.setFormatter(logging.Formatter(_FORMAT))

 def emit(self,record):
  try:
   with open(self.path,'ab',buffering=0) as f:f.write((self.format(record)+'\n').encode('utf-8','replace'))
  except Exception:
   self.handleError(record)   # ログを書けないこと自体でアプリを止めない


def get_logger(name,filename):
 """名前付きロガーを返す。二重に呼んでもハンドラは重複追加しない。

 **「既にハンドラが1つでも付いていたら何もしない」にしないこと。**
 Flaskは`app.logger`へ初めて触れたときに、ハンドラが無ければ既定の
 StreamHandler(標準エラー)を自分で付ける。`Flask(__name__)`のnameは`app`
 なので、これは`app_logger()`と**同じロガー**である。先にFlask側が付けて
 しまうと、後から`app_logger()`を呼んでも「もうハンドラがある」と判断して
 ファイルへの出力を足さず、以後アプリ本体のログが app.log へ一切
 残らなくなる。しかも利用者の起動はコンソールを持たないため、
 標準エラーへ出した内容はどこにも残らない——**未処理例外のtracebackが
 消える**。実際に別端末の「Internal Server Error」を調べようとして、
 app.log に何も無く追えなかった(§9.77)。

 そのため、自分が付けたハンドラかどうかを目印で判定し、無ければ足す。
 """
 logger=logging.getLogger(name)
 logger.setLevel(logging.INFO)
 logger.propagate=False
 mark='_wavelog_'+filename
 if any(getattr(h,mark,False) for h in logger.handlers):
  return logger
 handlers=[]
 try:handlers.append(_Appender(logs_dir()/filename))
 except Exception as _e:quiet('ログの置き場を決められない（画面へは出したまま続ける）',_e)
 # pythonw(コンソール非表示)では標準出力が無いためStreamHandlerを付けない。
 if sys.stdout is not None:
  handlers.append(logging.StreamHandler(sys.stdout))
  handlers[-1].setFormatter(logging.Formatter(_FORMAT))
 for h in handlers:
  setattr(h,mark,True)
  logger.addHandler(h)
 return logger

def launcher_logger():
 """起動まわりの記録。"""
 return get_logger('launcher','launcher.log')

def app_logger():
 return get_logger('app','app.log')

def log_environment(logger):
 """調査の起点になる基本情報。起動のたびに必ず残す(仕様書2.6)。"""
 logger.info('--- 起動 ---')
 logger.info('Python      : %s',sys.executable or '(不明)')
 logger.info('バージョン  : %s',sys.version.replace('\n',' '))
 logger.info('アプリ配置  : %s',APP_ROOT)
 logger.info('プロセスID  : %s',os.getpid())
 logger.info('ログ出力先  : %s',logs_dir())
