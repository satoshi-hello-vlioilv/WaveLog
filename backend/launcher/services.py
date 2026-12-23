"""services.py: 起動したあと裏で回す処理の開始（§9.544）。

窓口が2つある——ポートで待つ`server.py`（ブラウザ版）と、標準入出力で
答える`program/sidecar.py`（デスクトップ版）。**裏で回す処理はどちらでも
同じ**でなければならない。だから開始の手順は**ここ1箇所**に置き、2つの窓口が同じ関数を呼ぶ。
入れていないもの: `watchdog.start()`（タブが0件で終わる見張り）。これは
「ブラウザを閉じたかをハートビートで推し量る」ポート版だけの仕組みで、
デスクトップ版は**標準入力が閉じたこと**で終わる（推し量りが要らない）。

どれも**失敗しても起動は止めない**（画面は前の写し・自分で書く道で動く）。
"""
import json
import os
import platform
import sys
import threading
import time

from backend.launcher import ready

_STARTED=time.strftime('%Y-%m-%d %H:%M:%S')


def about():
 """この Python の素性。Rust は知りようがないので起動のときに1回だけ名乗る（起動の状況の報告が読む・§9.802）。"""
 try:mismatch=ready.mismatch()
 except Exception as e:mismatch=[f'確かめられませんでした: {e}']
 return {'python':sys.executable,'pythonVersion':sys.version.split()[0],'platform':platform.platform(),'cwd':os.getcwd(),
         'startedAt':_STARTED,'readyMismatch':mismatch}


def start(log):
 """この Python の素性の名乗りを裏で始める。`log`は起動の記録（launcher.log）。"""
 # 共有上の読み取り専用DBを手元へ写す背景処理は Rust の写す係が持つ（§9.664・窓と HTTP の入口が起動時に始める）。
 # ここ（Python）は写さない——画面は常に手元の写しを読み、写しの場所は`db_access.mirror_local()`が Rust に聞く。
 try:
  from backend import paths  # 遅延: 読めなくても起動は止めない
  if paths.work_dir_relocated():
   log.info('作業用ファイル(写し・作業コピー)は手元へ置きます: %s（%s）',
            paths.work_dir(),paths.work_dir_reason())
 except Exception as e:
  log.warning('作業用ファイルの置き場を確かめられませんでした: %s',e)
 # 起動の状況の報告が読む素性を名乗る（§9.802）。Rust は Python より後に答え始めるので、裏で口へ届くのを待つ。
 # マスタの用意・共有マスタの最初の取り込み・一度きりの引き継ぎは Rust（`startup.rs`・§9.806）。
 try:
  from backend import core_call  # 遅延: 読めなくても起動は止めない
  def _name():
   try:
    if not core_call.wait_ready():raise core_call.CoreUnavailable('答えがありません')
    core_call.call('POST','/__core/python/about',body=json.dumps(about(),ensure_ascii=False).encode('utf-8'),
                   headers={'Content-Type':'application/json'})
   except core_call.CoreUnavailable as e:
    log.warning('この Python の素性を名乗れませんでした（起動の状況の報告が「まだ名乗っていません」と言います）: %s',e)
  threading.Thread(target=_name,name='about',daemon=True).start()
 except Exception as e:
  log.warning('この Python の素性を名乗る糸を始められませんでした: %s',e)
 # 共有スケジュールの見張り・書込役・実績を残す見回り・前の起動アイコンの付け替えは Rust が持つ（§9.791〜§9.793・§9.801・窓と HTTP の入口が起動時に始める）。
