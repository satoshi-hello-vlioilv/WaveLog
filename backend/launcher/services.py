"""services.py: 起動したあと裏で回す処理の開始（§9.544）。

窓口が2つある——ポートで待つ`server.py`（ブラウザ版）と、標準入出力で
答える`program/sidecar.py`（デスクトップ版）。**裏で回す処理はどちらでも
同じ**でなければならない。共有DBの写し・共有スケジュールの見張り・書込役は、
他の端末と同じ作法で共有フォルダへ触る仕組みで、窓口によって片方だけ
動いていると、移行のあいだ混在する端末どうしの約束が崩れる。

だから開始の手順は**ここ1箇所**に置き、2つの窓口が同じ関数を呼ぶ。
入れていないもの: `watchdog.start()`（タブが0件で終わる見張り）。これは
「ブラウザを閉じたかをハートビートで推し量る」ポート版だけの仕組みで、
デスクトップ版は**標準入力が閉じたこと**で終わる（推し量りが要らない）。

どれも**失敗しても起動は止めない**（画面は前の写し・自分で書く道で動く）。
"""
import threading


def start(log):
 """写し・見張り・書込役を始める。`log`は起動の記録（launcher.log）。"""
 # 共有上の読み取り専用DBを手元へ写す背景処理は Rust の写す係が持つ（§9.664・窓と HTTP の入口が起動時に始める）。
 # ここ（Python）は写さない——画面は常に手元の写しを読み、写しの場所は`db_access.mirror_local()`が Rust に聞く。
 try:
  from backend import paths  # 遅延: 読めなくても起動は止めない
  if paths.work_dir_relocated():
   log.info('作業用ファイル(写し・作業コピー)は手元へ置きます: %s（%s）',
            paths.work_dir(),paths.work_dir_reason())
 except Exception as e:
  log.warning('作業用ファイルの置き場を確かめられませんでした: %s',e)
 # 共有に置いたマスタの最初の取り込み（§9.674）。書込サイクルは Rust が持ち、Rust は Python より後に起きるので、
 # 裏で口へ届くのを待って呼ぶ（起動は待たせない・届かなくても前の写しで動く）。
 try:
  from backend import master_share  # 遅延: 読めなくても起動は止めない
  if master_share.is_shared():
   threading.Thread(target=master_share.startup,name='master-startup',daemon=True).start()
 except Exception as e:
  log.warning('共有マスタの取り込みを始められませんでした: %s',e)
 # 共有スケジュールの見張り(§9.188)。**読むたびに共有から写すのをやめ**、
 # 改訂番号だけを見て変わったときだけ写す。写せなくても画面は前の写しで
 # 動くので、ここでの失敗は起動を止めない。
 try:
  from backend import schedule_sync, schedule_watch  # 遅延: 読めなくても起動は止めない（見張りが無くても前の写しで動く）
  if schedule_sync.SCHEDULE_SHARE_PATH and schedule_sync.watch_enabled():
   schedule_watch.start()
   log.info('共有スケジュールの見張り: %d秒ごとに確かめ、取り込んだら%d秒休みます',
            schedule_sync.watch_interval_sec(),schedule_sync.watch_pause_sec())
 except Exception as e:
  log.warning('共有スケジュールの見張りを開始できませんでした: %s',e)
 # 共有スケジュールの持ち主(§9.192→§9.269)。**既定は on**。持ち主になれた
 # 端末だけが小さな受け口をLANへ開く（画面の窓口とは別のポート。窓口が
 # パイプでも同じに開く）。切ってある現場は今までどおり各端末が自分で共有へ書く。
 # 見張りは**入れていなくても回す**（1分ごとに設定だけを見る。共有には触らない）。
 # こうしておくと、マスタ管理で入れ切りしたときに再起動を待たなくてよい。
 try:
  from backend import schedule_owner  # 遅延: 読めなくても起動は止めない（書込役が無くても各端末が自分で書く）
  schedule_owner.start()
  if schedule_owner.enabled():
   log.info('共有スケジュールの持ち主機構: 有効（受け口 %s）',
            ', '.join(schedule_owner.local_urls()))
  else:
   log.info('共有スケジュールの持ち主機構: 無効（各端末が自分で共有へ書きます）')
 except Exception as e:
  log.warning('持ち主機構を開始できませんでした: %s',e)
 # 完了突合で当たった実績を予定へ残す見回り(§9.595)。実績データは1か月で消えるので、
 # **誰も作業スケジュールを開かなくても**書込役の端末が裏で残す。書込役でなければ何もしない。
 try:
  from backend import actual_keep  # 遅延: 読めなくても起動は止めない（開いたときの保存は残る）
  actual_keep.start()
  log.info('実績の保持: %d分ごとに完了突合を見回ります',actual_keep.interval_sec()//60)
 except Exception as e:
  log.warning('実績の保持の見回りを開始できませんでした: %s',e)
 # 起動アイコンの付け替え(§9.554)。前に Start.vbs へ作ったショートカットを入口（この PC の exe）へ。
 # 窓の中でだけ・裏で（ショートカットを読むのに窓の副コマンドを起こすので、起動を待たせない）。
 try:
  from backend import desktop_shortcut  # 遅延: 読めなくても起動は止めない（前の Start.vbs のまま動く）
  def _move():
   said=desktop_shortcut.migrate()
   if said:log.info(said)
  threading.Thread(target=_move,name='shortcut-migrate',daemon=True).start()
 except Exception as e:
  log.warning('起動アイコンの付け替えを始められませんでした: %s',e)
