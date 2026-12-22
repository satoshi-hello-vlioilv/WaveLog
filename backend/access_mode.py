"""access_mode.py: 編集可能モード/閲覧モード/スケジュールモードの判定・切替・書込ガード。

複数の設備でこのアプリをローカル運用しており、通常は測定データの書き込みが
1台に閉じている想定(config/local.jsonのrecords_backup_export_pathで、その
1台が測定データバックアップをBox等へ複製し、他端末はそれを閲覧するだけ、
という運用を想定している)。

このモジュールは、この端末のログインID+PC名の組み合わせをアクセス権限
マスタ(backend/repositories/master_repo.py)と照合し、起動時の初期モードを
決める。該当行が無ければ「編集可能」を既定とする(既存の単一書き込みPC
運用を壊さないため。閲覧専用/スケジュール専用にしたい端末だけ明示的に登録する)。

3モード(docs/SCHEDULE_MODE_DESIGN.md §3.1):
  edit     編集可能モード   測定データ・マスタへ書込可、作業予定へは読み取りのみ
  view     閲覧モード       すべて読み取りのみ
  schedule スケジュールモード 作業予定へ書込可、測定データ・マスタは読み取りのみ
             (閲覧モードの上位互換ではない。測定データ・マスタは閲覧モードと
              同じく禁止で、作業予定という別ドメインの書込だけが開く)

現場段取り(§3.1.1)はモードとは別軸の真偽値(現場段取り可否)で、editモードの
端末に限り「作業予定の並べ替えAPIだけ」を追加で許可する権限。モードを増やす
のではなく書込1操作だけを許可する権限として設計している。

起動後は、権限のあるモードへPOST /api/access-modeで切り替えられる(切替可能な
モードの組み合わせは§3.2の表を参照)。権限は呼び出しのたびにマスタを読み直して
判定するため、権限側の変更(マスタ編集)が次回の切替から即座に反映される
(再起動不要)。

モードはこのFlaskプロセス(=この端末)のメモリ上の状態であり、同じ端末で
開いている複数タブ間で共有される(単一端末単一サーバーの前提のため)。
"""
from flask import request, jsonify
import getpass
import json
import os
import socket
import threading
import time
from urllib.parse import quote

from .db_access import DBS, connect
from .repositories.master_repo import (permission_flags, master_write_check,
                                       MASTER_EDIT_DEFAULT, ROLE_DEFAULT,
                                       MASTER_WRITE_BLUEPRINTS,
                                       COLUMN_EDIT_DEFAULT)
from .quiet import quiet
from . import access_state
from . import core_call

_lock=threading.Lock()
_mode='edit'  # 'edit' | 'view' | 'schedule'

# Blueprint名 -> 非GETを許可するモードの集合。未宣言のBlueprintは従来どおり
# 素通しにする(tables/quality/core等の読み取り専用Blueprintは非GETを持たない)。
# 新しい書込系Blueprintを追加する場合は必ずここへ追記すること(書き漏れは
# 「どのモードでも通らない」側に倒れる安全側の既定)。
_WRITE_ALLOWED_MODES={
 'measurement':{'edit'},
 'masters':{'edit'},
 # masters から分離したBlueprint(フェーズ4.1)。分離前と同じ許可を維持する。
 # **未宣言のままにするとfail-open(全モード素通し)** で、閲覧モードからも
 # 書けてしまう(下の_guard_writeの `if allowed is None: return None`)。
 'path_config':{'edit'},
 'rne':{'edit'},
 'schedule':{'schedule'},
 # 一覧系(tables)。**業務データを書くルートは1本も無い**が、宣言しないと
 # fail-openのまま「たまたま安全」な状態になる。ここに本物の書込を1本
 # 足した瞬間、閲覧モードから書けてしまう。唯一の非GETである
 # 共有DBの写し直しは_READ_ONLY_POST_ENDPOINTS側で全モードへ開けてある。
 'tables':{'edit'},
 # ログ・診断(§9.99)。読み出し(GET)は全モードから通る(ガードはGETを見ない)。
 # **消す・区切るだけをeditへ絞る**——ログは端末ごとのローカルファイルで
 # 共有データではないが、消えると調査ができなくなる。
 'logs':{'edit'},
 # 不要ファイルの掃除(§9.249 ①)。**消すのはeditだけ**——作り直せるものしか
 # 触らないが、閲覧の端末から他人の写しやログを消せる必要が無い。
 # 一覧(GET /api/cleanup)は読むだけなのでガードの対象外(全モードで見える)。
 'cleanup':{'edit'},
 # 専用画面を持たないマスタの編集(§9.249 ②)。**editだけ**——マスタ管理の
 # 他のタブと同じ扱い(scheduleモードは/api/schedule/以下だけが書ける)。
 'master_tables':{'edit'},
 # 厳密モードのロットの開始(§9.588)。**開始するのはラインの端末**（測定画面を開くのは編集モードだけ）。
 # 書くのは「一番上のロットの開始判定」と「そのすぐ上の設備停止の実際の時刻」だけで、何をどこまで書くかは
 # `schedule_calc.strict_start_plan()`が決める（予定を自由に書き換える道にはしない）。
 'schedule_start':{'edit'},
}
# 上の表より広く許可する例外(エンドポイント名 -> 追加で許可するモード)。
# 現場段取り: 並べ替えAPI(schedule.plan_reorder)だけをeditにも開ける。
# スケジュール列表示マスタ(masters.schedule_column_master_save)は、
# scheduleモードの端末が分割/ポップアップ表示中にその場で表示列を
# 選べるようにするため、マスタ管理(通常はeditモード限定)の例外として
# scheduleモードにも開く(§9.18)。表示設定のみで測定データ・他マスタには
# 触れないため、schedule運用の端末に許可しても実害が無い。
# 新しい書込系エンドポイントをここへ追記する際は、権限の絞り込みを
# ハンドラ側(_field_reorder_permitted等)で必ず二重に行うこと。
# 設定系マスタ(稼働カレンダー・設備停止・勤務体系・換算係数上書き)は、
# 保存先をmaster.sqlite3へ移して(docs/decisions/9.27.md)他のマスタと
# 同列になったため、マスタ管理画面を持つeditモードからも書けるようにする。
# scheduleモードはBlueprintの既定(_WRITE_ALLOWED_MODES)で元から書ける。
# これらは設定値であって作業予定(運用データ)ではないため、editへ開いても
# 共有スケジュールDBの排他制御(§4.2)には一切影響しない。
# 接続の管理(§9.272)。**3モードとも許す**——区分(開発者/メンテナンス者/
# 一般ユーザー)は「何を触れるか」とは別の軸で、閲覧モードの開発者でも
# 切断はできる。実際に断るのは`master_repo.role_can()`の1箇所。
_WRITE_ALLOWED_MODES['presence']={'edit','view','schedule'}
# 切断しても書いてよい段(共有へは書かないもの)。端末の控え(§9.545)は Rust が答える(§9.665)ので、ここには無い。
_LOCAL_ONLY_BLUEPRINTS={'presence'}
# システム系(§9.410)。**宣言が無いと fail-open**（`_guard_write`は
# `allowed is None`を素通しにする）で、下の`_ENDPOINT_EXTRA_MODES`は
# 効いているように見えて**一度も効いていなかった**。既定は安全側の`edit`だけに
# し、ショートカット作成だけを3モードへ開ける（この端末のデスクトップにしか
# 触らないので、現場・閲覧の端末こそ入口のアイコンが要る）。
_WRITE_ALLOWED_MODES['core']={'edit'}

# Rust が答える書く口（Flask に実体が無い）。例外表のキーのうち、実在の見張りで「Flask に無くてよい」物。
_SERVED_BY_RUST=frozenset({'schedule.row_style_register','schedule.row_style_update','schedule.row_style_delete_route',
                          'masters.stop_minutes_register','masters.stop_minutes_update','masters.stop_minutes_delete_route',
                          # 設備停止の4表（§9.750）
                          'schedule.stop_reason_register','schedule.stop_reason_update','schedule.stop_reason_delete',
                          'schedule.stop_category_register','schedule.stop_category_update','schedule.stop_category_delete',
                          'masters.stop_sub_register','masters.stop_sub_update','masters.stop_sub_delete_route',
                          'masters.stop_reason_duplicate_route','masters.stop_rule_save',
                          # テーブル生データ（§9.778）。Blueprint ごと Rust（許可モードの表は残す＝Rust のガードが同じ表を写している）
                          'master_tables.master_table_insert','master_tables.master_table_update',
                          'master_tables.master_table_drop','master_tables.master_table_delete',
                          # 帳票ブロックマスタ（§9.753）
                          'masters.report_block_register','masters.report_block_update','masters.report_block_delete',
                          # 設備マスタの登録・更新（§9.754）。削除は確かめが Python なので Flask のまま（書くのは Rust の口）
                          'masters.equipment_master_register','masters.equipment_master_update',
                          # 刃組の記録の3表（§9.755）
                          'masters.bladeset_design_save','masters.bladeset_design_delete',
                          'masters.bladeset_history_add','masters.bladeset_history_delete',
                          # 刃組の部材の5表（§9.756）
                          'masters.bladeset_blade_register','masters.bladeset_blade_update','masters.bladeset_blade_delete',
                          'masters.bladeset_spacer_register','masters.bladeset_spacer_update','masters.bladeset_spacer_delete',
                          'masters.bladeset_ring_register','masters.bladeset_ring_update','masters.bladeset_ring_delete',
                          'masters.bladeset_ring_color_save','masters.bladeset_finger_register','masters.bladeset_finger_update',
                          'masters.bladeset_finger_delete','masters.bladeset_sets_save','masters.bladeset_seed',
                          # 刃組基準値・刃選択・保持方式の3表（§9.757）
                          'masters.bladeset_standard_register','masters.bladeset_standard_update','masters.bladeset_standard_delete',
                          'masters.bladeset_pick_save','masters.bladeset_hold_save',
                          # 稼働カレンダー・換算係数の上書き・勤務体系（§9.751）
                          'schedule.calendar_save','schedule.shift_pattern_save','schedule.shift_pattern_delete_route',
                          'schedule.load_factor_override_save',
                          # 操業データ選択肢マスタの書く7口（§9.759）
                          'masters.operation_choice_register','masters.operation_choice_update',
                          'masters.operation_choice_rename_group','masters.operation_choice_delete_group',
                          'masters.operation_choice_reorder','masters.operation_choice_used',
                          'masters.operation_choice_delete',
                          # 操業データ項目マスタの項目の登録・更新・削除（§9.761）
                          'masters.operation_item_register','masters.operation_item_update',
                          'masters.operation_item_delete',
                          # 並び・記録配置・群の設定（§9.762）
                          'masters.operation_item_layout','masters.operation_item_record_layout',
                          'masters.operation_item_group',
                          # ソートプリセット3口・一覧表示設定の保存（§9.766）
                          'masters.sort_preset_register','masters.sort_preset_use','masters.sort_preset_delete',
                          'masters.list_view_master_save',
                          # 保存したフィルタの書く7口（§9.767）
                          'masters.filter_preset_register','masters.filter_preset_update','masters.filter_preset_use',
                          'masters.filter_preset_delete','masters.filter_preset_marks','masters.filter_preset_owner',
                          'masters.filter_preset_combo',
                          # 列プリセット3口・表示ルール2口（§9.768）
                          'masters.column_preset_master_save','masters.column_preset_master_update','masters.column_preset_master_delete',
                          'masters.display_rule_master_save','masters.display_rule_master_delete',
                          # スケジュール列表示・内容表示の2表（§9.769）
                          'masters.schedule_column_master_save','masters.schedule_content_master_save',
                          # 列レイアウト・個人設定の2表（§9.770）
                          'masters.column_layout_master_save','masters.column_layout_master_scope'})
_ENDPOINT_EXTRA_MODES={
 'schedule.plan_reorder':{'edit'},
 # 運用モードの切り替え(§9.592)。段（schedule_start）の既定はeditだけなので、**scheduleモードへも開ける**。
 # 切り替えてよい端末か（その設備を並べ替えられるか）はハンドラ側(`line_ops_allowed()`)で二重に絞る。
 'schedule_start.run_mode_set':{'schedule'},
 # 予定の行の「開始」「終了」(§9.611)。ラインで起きた事実なので scheduleモードへも開ける（端末はハンドラの`line_ops_allowed()`）。
 'schedule_start.plan_progress':{'schedule'},
 # ロットの見分け方(§9.612)。作業スケジュールの仕掛一覧から変える（端末はハンドラの「管理のマスタを直せるか」で絞る）。
 'schedule_start.lot_identity_set':{'schedule'},
 # 実際の時刻の登録(§9.518、利用者の選択「その場で入れられる」)。**編集モードで通すのは
 # 実際の時刻だけ**で、入れてよい端末か（スケジュール可否／その設備の現場段取り）も
 # ハンドラ側(`routes/schedule.py`の`line_ops_allowed()`)で二重に絞る。
 'schedule.plan_update':{'edit'},
 # 編集セッション(§9.211 ②、利用者の指示「スケジュール編集者が1名になる
 # まで、後から入った人は編集権を持たずREADONLY」)。現場段取り(edit)の
 # 端末も**同じ設備を並べ替える**のに、セッションの取得口がscheduleモード
 # 限定だったため、edit端末は編集権を取れず・在席にも出ず・2台で同時に
 # 並べ替えられる状態だった(守るのは`with_write()`のロックだけ)。
 # **取る・延ばす・返す・奪うの4つ**をeditへ開ける。取れるのは
 # 「現場段取りの対象設備」に限られる(画面側`sessionApplicable()`が
 # `scState.editable`を見る)ので、無関係な端末が掴むことはない。
 # 一覧(GET /api/schedule/sessions)は読むだけなのでガードの対象外。
 'schedule.session_acquire':{'edit'},
 'schedule.session_heartbeat':{'edit'},
 # **返すのはどのモードからでも通す**(§9.211 ②の追補)。モードを切り替えると
 # `switchAccessMode()`は**先にサーバーのモードを変えてから**画面を開き直す
 # ので、`syncSession()`が投げる解放は**切り替えた後のモード**で評価される。
 # editへしか開けていないと、編集モードで編集権を持っていた端末が閲覧モードへ
 # 移った瞬間の解放が403で落ち、**本人は読み取り専用の画面に居るのに、
 # 他の端末からはTTL(90秒)のあいだ「その端末が編集中」と見え続ける**
 # ——利用者の言う「抜けているのに残っていて編集権が映らない」そのもので、
 # 在席表示を出した今は全員の画面にその嘘が出る。
 # 解放は**権利を手放すだけ**で、`release_session()`が
 # `login`と`pc`の一致を見て**自分の分しか消さない**(schedule_sync.py:385)。
 # 塞いでも守るものが無く、塞ぐと幽霊の持ち主が残る。
 'schedule.session_release':{'edit','view'},
 'schedule.session_take_over':{'edit'},
 'schedule.calendar_save':{'edit'},
 'schedule.stop_reason_register':{'edit'},
 'schedule.stop_reason_update':{'edit'},
 'schedule.stop_reason_delete':{'edit'},
 'schedule.stop_category_register':{'edit'},
 'schedule.stop_category_update':{'edit'},
 'schedule.stop_category_delete':{'edit'},
 # 行の見せ方(§9.198)。**配色とアイコンだけ**で、予定にも測定データにも
 # 触れない。設備停止マスタと同じ「設定値」なので、マスタ管理を持つeditにも
 # 開ける(scheduleはBlueprintの既定で元から書ける)。
 # **この3つの口は Rust が答える**（`desktop/core/src/row_style.rs`・§9.748）。Flask には無く、Rust のガード
 # （`master_guard::live`）がこの表（と`access_calc.rs`の写し）を読む。`_SERVED_BY_RUST`が実在の見張りから外す。
 'schedule.row_style_register':{'edit'},
 'schedule.row_style_update':{'edit'},
 'schedule.row_style_delete_route':{'edit'},
 'schedule.shift_pattern_save':{'edit'},
 'schedule.shift_pattern_delete_route':{'edit'},
 'schedule.load_factor_override_save':{'edit'},
 # 刃組の記録(§9.377)。**現場の端末からも押せる**——刃組を終えたことを
 # 記録するのはラインに居る人で、その端末はscheduleモードで動いている。
 # 書くのは`刃組履歴マスタ`だけ（部材マスタ・基準値はeditのまま）。
 'masters.bladeset_design_save':{'schedule'},
 'masters.bladeset_design_delete':{'schedule'},
 'masters.bladeset_history_add':{'schedule'},
 'masters.bladeset_history_delete':{'schedule'},
 # 設備停止の内訳（サブカテゴリ）と時間の選択肢（§9.389）。**設備停止マスタと
 # 同じ「設定値」**なので、あちらと同じ2つのモードから触れる必要がある——
 # 設備停止マスタ側は`schedule.stop_reason_*`がscheduleを既定で持ちeditを
 # ここで足しているが、こちらは`masters`のBlueprintなので**逆向きに**
 # scheduleを足す（editは`masters`の既定で元から書ける）。
 # **8本とも載せること**——1本開け忘れると、その操作だけが403で黙って
 # 弾かれる（画面には「押しても何も起きないボタン」として出る・§CLAUDE 4）。
 # 停止内容の複製（§9.400、利用者の指示）。**作業スケジュールの画面から
 # 押す**ので、`masters`のBlueprintだがscheduleモードを足す（上の8本と
 # 同じ事情。載せ忘れると押しても403で黙って弾かれる）。
 'masters.stop_reason_duplicate_route':{'schedule'},
 # 設備停止の挿入条件（§9.588）。設備停止マスタと同じ「設定値」なので同じ2つのモードから。
 'masters.stop_rule_save':{'schedule'},
 'masters.stop_sub_register':{'schedule'},
 'masters.stop_sub_update':{'schedule'},
 'masters.stop_sub_delete_route':{'schedule'},
 'masters.stop_minutes_register':{'schedule'},
 'masters.stop_minutes_update':{'schedule'},
 'masters.stop_minutes_delete_route':{'schedule'},
 'masters.schedule_column_master_save':{'schedule'},
 'masters.schedule_content_master_save':{'schedule'},
 # 作業スケジュールの履歴(作業中・完了)を消す導線(§9.61)。計画外実績は
 # **バックアップ(records.sqlite3)にしか無い**行から合成されるため、
 # 測定した端末以外(=計画端末)からは消す手段が無く、別PCで作られた行や
 # 削除に失敗した残骸が「データ一覧には無いのにスケジュールには居座る」
 # 状態のまま残っていた。計画盤を整えるのは計画端末の役目なので、
 # scheduleモードにも開く。閲覧モードには開かない(既定のまま拒否)。
 'measurement.backup_delete':{'schedule'},
 # 登録フィルタ(§9.80)。一覧の絞り込み条件は**その端末のその画面の見え方**の
 # 設定で、測定データにも他マスタにも触れない。scheduleモードの端末は
 # 仕掛一覧を主に使うのに、保存だけ403で弾かれていた(しかも画面は失敗を
 # ローカル退避したうえで直後の再読込で消しており、「登録したのに出ない」
 # としか見えなかった)。列表示マスタ(masters.schedule_column_master_save)を
 # scheduleへ開けているのと同じ理由でここも開ける。
 # 対象モードごとに保存先が分かれるので、scheduleで作った条件がeditの一覧へ
 # 混ざることはない。
 # デスクトップの起動ショートカット（§9.410）。**この端末のデスクトップに
 # `.lnk`を1本置くだけ**で、共有にもマスタにも測定データにも触れない。
 # 現場の端末（scheduleモード）・閲覧専用の端末こそ入口のアイコンが要るので、
 # 3モードとも通す（ここを開け忘れると、押しても403で黙って弾かれる）。
 'core.app_shortcut_create':{'edit','view','schedule'},
 'core.app_shortcut_decline':{'edit','view','schedule'},
 'masters.filter_preset_register':{'schedule'},
 'masters.filter_preset_delete':{'schedule'},
 'masters.filter_preset_use':{'schedule'},
 # **印(いつも適用)と持ち主の切り替えも同じ**(§9.190)。ここを開け忘れていた
 # ため、scheduleモードで「いつも適用」に印を付けても403で弾かれ、画面の
 # 控えにだけ残っていた。次に登録フィルタを読み直した時点でサーバーの
 # 答え(印なし)で上書きされ、**「鍵をかけたのに画面を切り替えると外れる」**
 # という形で出ていた(実機で報告)。書込ガードは黙って弾くので、
 # **1つ開け忘れると機能だけが静かに欠ける**。
 'masters.filter_preset_marks':{'schedule'},
 'masters.filter_preset_owner':{'schedule'},
 # 組み合わせ（プリセット）の作成・付け替え（§9.288 ②）。**同じ理由で開ける**
 # ——スケジュールモードの端末も仕掛一覧を主に使うので、ここを開け忘れると
 # 「組み合わせを作っても保存されない」が静かに起きる。
 'masters.filter_preset_combo':{'schedule'},
 # 保存したフィルタを直す（§9.614）。登録・削除と同じ理由で開ける（開け忘れると直しても黙って弾かれる）。
 'masters.filter_preset_update':{'schedule'},
 # 一覧の見せ方(§9.88)。列の並び・幅・表示名・書式・読み替え・行間・
 # いつも使う並び順は、**その画面の見え方**の設定で、測定データにも
 # 業務マスタにも触れない。登録フィルタ・列表示マスタと同じ理由で
 # scheduleへ開ける(スケジュールモードの端末は仕掛一覧を主に使うのに、
 # 列を動かした瞬間だけ403で弾かれる、という形で出る)。
 'masters.column_layout_master_save':{'schedule'},
 # 列の見せ方を「みんなと同じ／自分だけ」で切り替える(§9.259)。保存の口と
 # 同じ扱いにする——切り替えられるのに保存できない、の逆も作らない。
 'masters.column_layout_master_scope':{'schedule'},
 'masters.list_view_master_save':{'schedule'},
 'masters.display_rule_master_save':{'schedule'},
 'masters.display_rule_master_delete':{'schedule'},
 'masters.sort_preset_register':{'schedule'},
 'masters.sort_preset_delete':{'schedule'},
 'masters.sort_preset_use':{'schedule'},
 # ダッシュボードの組み・セット（§9.628）。一覧の列・フィルタと同じ「見せ方」の保存で、スケジュールモードの端末も
 # ダッシュボードを使う。置き場ごとの門（共通デフォルト＝開発者・共通＝現場のマスタを書ける端末・自分だけ＝本人）は
 # ハンドラ側の`dashboard.store.Who.gate()`が二重に見る。
 'masters.dashboards_create':{'schedule'},
 'masters.dashboards_update':{'schedule'},
 'masters.dashboards_delete':{'schedule'},
 'masters.dashboards_hidden':{'schedule'},
 'masters.dashboard_sets_create':{'schedule'},
 'masters.dashboard_sets_update':{'schedule'},
 'masters.dashboard_sets_delete':{'schedule'},
}
# 書込ではないがPOSTで受けるもの(§9.50の「今すぐ抽出」)。データを書き換えず、
# 抽出元(RNE)から読み直すだけなので、閲覧モードの端末からも実行できてよい。
# キーは「Blueprint名.関数名」。フェーズ4.1でRNEをrne.pyへ分離したため
# masters. → rne. へ更新した(合わせないと、全モードで叩けたはずの手動実行が
# editモード以外で403になる)。
# 共有DBの写し直し(§9.89)も同じ性質。一覧の「再読込」から呼ばれ、共有上の
# .sqlite3 を手元のキャッシュへ写すだけで、業務データは1行も書き換えない。
# **読むだけのPOST**。データソースの下書き確認(§9.168)は、入力中の設定で
# 実際にファイルを開いて「何ができるか」を返すだけでマスタには1件も書かない。
# 除外せず表に載せるのは、あとで本物の書込を足したときに無防備にならない
# ようにするため(CLAUDE.md「読み取り専用のPOSTしか持たないBlueprintも宣言する」)。
_READ_ONLY_POST_ENDPOINTS={'rne.rne_extract_run',
                           # ダッシュボードのパネルの数・列の札(§9.628)。数えるだけ（パネルの中身が長いので POST）。
                           'masters.dashboard_query','masters.dashboard_fields',
                           # 測定データの写し直し(§9.619)。共有を手元へ写すだけ。
                           'measurement.records_recopy',
                           # 帳票の左の木の日付と直(§9.642)。記録の時刻から勤務形態マスタで引くだけ。
                           'measurement.record_dates',
                           'path_config.data_source_master_probe',
                           # クエリ結合(§9.193)。**読むだけ**——渡された鍵の値に
                           # 相手のデータを当てて返す。POSTなのはキーの組を
                           # まとめて送るためで、URLに載せると長くなりすぎる。
                           'tables.api_query_join_resolve',
                           'masters.query_join_master_probe',
                           # 共有スケジュールを手元へ取り込むだけ(§9.188)。
                           # 作業予定は書き換えないので全モードから通す。
                           'schedule.sync_now',
                           # 書込役が応答するかを**確かめるだけ**(§9.301 ①)。
                           # 共有には一切触らず、目印に書いてあるURLへ
                           # `/owner/ping`を投げて返事を見るだけ。POSTなのは
                           # 数秒かかりうる能動的な確認だから（GETだと
                           # 画面の10秒巡回に混ざって毎回待たされる）。
                           # **`owner-take`はここへ入れない**——あちらは共有の
                           # 目印を書き換える本物の書込。
                           'schedule.owner_probe',
                           # 選択肢が選ばれた回数を1つ増やすだけ(§9.248 ⑤)。
                           # **現場の設定は1つも変わらない**——数えているのは
                           # 「選ばれた」という事実だけ。ここをeditへ絞ると、
                           # 閲覧・スケジュールモードの端末で測ったぶんだけが
                           # 数えられず、**並びが端末によって食い違う**。
                           'masters.operation_choice_used'}
# editモードで許可する際、さらに「現場段取り可否」を要求するエンドポイント。
# 作業予定を実際に動かす操作だけが対象で、設定系マスタの保存は含めない。
_FIELD_REORDER_ENDPOINTS={'schedule.plan_reorder'}
# **自分のアプリを閉じる操作は、いつでも通す**（§9.301 ②）。切断（§9.272）は
# 「共有への**書き込み**を止める」仕組みで、**別のPCのプロセスを殺さない**の
# と同じ理由で、その端末が自分を閉じることまで止める意味は無い（閉じられない
# ほうが、書きかけの測定を抱えたまま居座ることになる）。
# app直付けなので`request.blueprint`はNone＝モードのガードは元から素通し。
# ここで外すのは切断の判定だけ。
_SELF_LIFECYCLE_ENDPOINTS={'app_quit','shutdown'}

def _relayed_identity():
 """持ち主へ中継されてきたリクエストか(§9.192)。そうなら、**頼んだ端末の**
 ログインIDと端末名を返す。

 **ここを通さないと、中継した瞬間に全員が持ち主の名前になる**——ロックの
 保持者も編集セッションも「持ち主PCの誰か」になり、設備単位の排他が
 全端末で自分扱いになって一切効かなくなる。ヘッダは誰でも付けられるので、
 **合言葉を確かめてから**信じること(schedule_owner側で照合する)。"""
 try:
  from flask import request, has_request_context
  if not has_request_context():return None
  from . import schedule_owner
  return schedule_owner.relayed_identity(request.headers)
 except Exception as _e:
  quiet('中継の素性を読めない（この端末の素性で扱う）',_e)
  return None

def _relayed_write_ok():
 """持ち主の受け口から**入れ直された**書き込みか(§9.192)。

 中継は「頼んだ端末のFlaskが自分のモードで判定を通したあと」に起きる
 ので、持ち主側でもう一度自分のモードで判定すると**二重に弾く**ことに
 なる（持ち主はたいていeditモードなので、scheduleモードの端末からの
 予定の書き込みが全部403になる）。判定済みの依頼だけを通す。

 通してよい根拠は3つ揃っていることで、どれか1つでも欠けたら通さない:
   ①自分が持ち主である（受け口を開いているのは持ち主だけ）
   ②合言葉が一致する（目印ファイルを読める端末しか知らない）
   ③受け口が通したパスである（RELAY_PATHSのallowlist。受け口の側で判定済み）
 """
 try:
  from . import schedule_owner
  if not schedule_owner.is_owner():return False
  return schedule_owner.relayed_identity(request.headers) is not None
 except Exception as _e:
  quiet('中継の書込かを確かめられない（通さない側へ倒す）',_e)
  return False

def current_login_id():
 """この端末を動かしている人のログインID。**答えるのはここ1箇所**（§9.163）。

 アクセス権限マスタとの照合・監査列（誰が更新したか）・フィルタの持ち主が
 すべてこの値を見る。**出どころを複数持ち、使えた最初のものを採る**
 （§9.208 ⑧のPC名と同じ作法）——`os.getlogin()`は端末につながっていない
 プロセス（サービス起動・コンテナ）では`OSError`を投げるので、それ1本だと
 **IDが丸ごと空になり、マスタを1件も更新できない端末ができる**。
 `getpass.getuser()`は環境変数→パスワードデータベースの順に見るので、
 その穴を埋める。

 **設定で名乗り直せるようにはしない**——PC名と違い、ここは権限の照合に
 使う値なので、自己申告できると区分（§9.272）を名乗れてしまう。
 """
 who=_relayed_identity()
 if who and who[0]:return who[0]
 return first_login_id(_login_candidates())

def _login_candidates():
 """ログインIDの出どころ（OSが答えられる順）。引けなかった出どころは黙って飛ばす。"""
 for get in (lambda:os.getlogin(),
             lambda:getpass.getuser(),
             lambda:os.environ.get('USERNAME'),
             lambda:os.environ.get('USER'),
             lambda:os.environ.get('LOGNAME')):
  try:yield get()
  except Exception as _e:quiet('ログインIDを引けない（空として続ける）',_e)

# ---------- この端末の呼び名（§9.208 ⑧、利用者の指示） ----------
# 「PC名が取得できていないようなので工夫してください。起動時に取得して
#  設定情報として保持する形で、確実に取得を」
#
# `socket.gethostname()`1本だけに頼っていたため、それが空・`localhost`・
# 例外を返す端末では**PC名が丸ごと欠けた**。PC名はアクセス権限マスタとの
# 照合・監査列（誰がどの端末で）・編集セッションの持ち主表示のすべてが
# 見ている値なので、欠けると権限も来歴も分からなくなる。
#
#  ・**出どころを複数持ち、使えた最初のものを採る**
#  ・**起動時に1回だけ決めて持ち続ける**（リクエストのたびに解決し直すと、
#    共有不調のときにそれ自体が失敗の原因になる。§9.109と同じ作法）
#  ・**設定で名乗り直せる**（共通設定の「この端末の名前」）。決め打ちの
#    自動判定だけだと、直す手立てが現場に無い
#  ・**健全な端末の答えを変えない**——`gethostname()`が使える値を返すなら
#    今までどおりそれ（既に登録済みの権限マスタの行を無効にしない）
_USELESS_PC_NAMES={'','localhost','localhost.localdomain','local','unknown',
                   '(none)','none','127.0.0.1','::1','ip6-localhost'}
_pc_name_cache={'name':'','source':'','tried':[]}
_pc_name_lock=threading.Lock()

def _usable_pc_name(v):
 t=str(v or '').strip().strip('.')
 if not t:return ''
 if t.lower() in _USELESS_PC_NAMES:return ''
 return t[:80]

def _pc_name_override():
 """共通設定の`pc_name`。**読めなくても落ちない**（マスタDBがまだ無い端末でも
 起動できること優先）。"""
 try:
  from .db_access import path_config_value
  return _usable_pc_name(path_config_value('pc_name'))
 except Exception as _e:
  quiet('設定のPC名を読めない（名乗り直さない）',_e)
  return ''

def _pc_name_candidates():
 import platform
 def env(k):
  try:return os.environ.get(k) or ''
  except Exception as _e:quiet('環境変数を読めない（次の出どころを試す）',_e);return ''
 def host():
  try:return socket.gethostname()
  except Exception as _e:quiet('gethostnameが使えない（次の出どころを試す）',_e);return ''
 def node():
  try:return platform.node()
  except Exception as _e:quiet('platform.nodeが使えない（次の出どころを試す）',_e);return ''
 def fqdn():
  try:return str(socket.getfqdn() or '').split('.')[0]
  except Exception as _e:quiet('getfqdnが使えない（次の出どころを試す）',_e);return ''
 def etc():
  try:
   with open('/etc/hostname','r',encoding='utf-8',errors='replace') as f:
    return f.read().strip()
  except Exception as _e:
   quiet('/etc/hostnameを読めない（次の出どころを試す）',_e)
   return ''
 # 並びは「今までの答え → Windowsの正式な機械名 → 保険」の順。
 return [(_PC_NAME_OVERRIDE_LABEL,_pc_name_override()),
         ('socket.gethostname()',host()),
         ('COMPUTERNAME',env('COMPUTERNAME')),
         ('platform.node()',node()),
         ('HOSTNAME',env('HOSTNAME')),
         ('socket.getfqdn()',fqdn()),
         ('/etc/hostname',etc())]

def pick_pc_name(candidates):
 """出どころの並び[(札,値)…]から、使えた最初の名前を採る**純粋な判定**（Rust の`pick_pc_name`と同じ答え・§9.679）。"""
 tried=[]
 name,source='',''
 for label,raw in candidates:
  ok=_usable_pc_name(raw)
  tried.append({'source':label,'value':str(raw or '')[:80],'usable':bool(ok)})
  if ok and not name:name,source=ok,label
 return {'name':name,'source':source,'tried':tried}

_PC_NAME_OVERRIDE_LABEL='設定（共通設定のPC名）'

def pc_name_stale(info,override):
 """設定の名乗りと覚えている答えが食い違っているか（食い違えば決め直す・Rust の`pc_name_stale`）。"""
 if override and info['name']!=override:return True
 return bool(not override and info['source']==_PC_NAME_OVERRIDE_LABEL)

def first_login_id(values):
 """出どころの並びから、使えた最初のログインID（前後の空白を除く・無ければ空・Rust の`first_login_id`）。"""
 for v in values:
  t=str(v or '').strip()
  if t:return t
 return ''

def resolve_pc_name(force=False):
 """この端末の呼び名を決めて覚える。戻り値は {'name','source','tried'}。"""
 with _pc_name_lock:
  if not force and _pc_name_cache['name']:return dict(_pc_name_cache)
  _pc_name_cache.update(pick_pc_name(_pc_name_candidates()))
  return dict(_pc_name_cache)

def pc_name_info():
 """画面へ出すための素性（名前・出どころ・試した順）。"""
 info=resolve_pc_name()
 # 設定で名乗り直したときはその場で効かせる（再起動を待たせない）。
 if pc_name_stale(info,_pc_name_override()):info=resolve_pc_name(force=True)
 return info

def current_pc_name():
 who=_relayed_identity()
 if who and who[1]:return who[1]
 return pc_name_info()['name']

# マスタが読めない/未整備のときの既定。**区分とマスタ編集も必ず入れる**
# （§9.322）——欠けると`flags['masterEdit']`を見る側がKeyErrorで落ちるか、
# `.get()`の既定に散らばって「答える場所が2つ」になる。
_FALLBACK_FLAGS={'canEdit':True,'canSchedule':False,'canFieldReorder':False,
                 'fieldReorderEquipment':'','role':ROLE_DEFAULT,
                 'masterEdit':MASTER_EDIT_DEFAULT,'masterEditStored':MASTER_EDIT_DEFAULT,
                 'columnEdit':COLUMN_EDIT_DEFAULT,
                 'matchedId':None}

def _permission_flags():
 # マスタ未整備/未接続でも既定(編集可・スケジュール不可・現場段取り不可)を
 # 維持する(安全側・互換ポリシー。master_repo.permission_flagsの既定と同じ)。
 path=DBS['MASTER']['path']
 if not path.exists():
  return dict(_FALLBACK_FLAGS)
 try:
  with connect(path,True) as c:
   return permission_flags(c,current_login_id(),current_pc_name())
 except Exception as e:
  # **倒れた理由を持って返す**——黙って既定へ倒れると、画面には「スケジュール
  # モードが無い」だけが出て、なぜかを誰も言えない（利用者の報告で踏んだ）。
  quiet('権限を読めない（既定の権限で続ける）',e)
  return dict(_FALLBACK_FLAGS,error=f'{type(e).__name__}: {e}')

def current_permission_flags():
 # 他モジュール(schedule.pyの現場段取りAPI等)がこの端末の権限を参照する
 # ための公開版。_permission_flags()自体は毎回マスタを読み直す(再起動不要
 # ポリシー)ため、呼び出し側でキャッシュしないこと。
 return _permission_flags()

def _permitted():
 return _permission_flags()['canEdit']

def _field_reorder_permitted():
 return _permission_flags()['canFieldReorder']

def _initial_mode(flags):
 return access_state.initial_mode(flags)

def _allowed_modes(flags):
 return access_state.allowed_modes(flags)

# 切断の指示は共有の置き場にあるので、**リクエストのたびに読みに行かない**
# （書込の1本ごとに共有を往復すると、切断の仕組みが遅さの原因になる）。
_REVOCATION_CACHE_SEC=5.0
_revocation={'at':0.0,'value':None}
_revocation_lock=threading.Lock()

def revocation_now():
 """この端末に効いている切断の指示（無ければNone）。"""
 now=time.monotonic()
 with _revocation_lock:
  if (now-_revocation['at'])<_REVOCATION_CACHE_SEC:
   return _revocation['value']
 try:
  from . import presence
  value=presence.my_revocation(current_login_id(),current_pc_name())
 except Exception as _e:
  quiet('切断の指示を読めない（切断されていないものとして続ける）',_e)
  value=None                      # **読めなかったら止めない**（fail-open）
 with _revocation_lock:
  _revocation['at']=now;_revocation['value']=value
 return value

def forget_revocation():
 with _revocation_lock:
  _revocation['at']=0.0;_revocation['value']=None

# 現在のモードを持つのは Rust の口（`/__core/access/*`・§9.717）。ここの`_mode`は**道が無いとき**（単発のスクリプト・
# Rust 抜きの開発・純粋な網）と、口を呼べなかったときの最後に知った値。道があるときは書き手は口の1つだけ。
_MODE_CACHE_SEC=1.0
_mode_cache={'at':0.0,'value':None}

def _door(method,path,body=None):
 """Rust のモードの口を呼ぶ。答えの JSON（道が無い・届かない・200 でないときは None）。"""
 if not core_call.has_road():return None
 try:
  status,_h,raw=core_call.call(method,path,body=json.dumps(body,ensure_ascii=False).encode('utf-8') if body is not None else b'',
                               headers={'Content-Type':'application/json'},timeout=5.0)
  return json.loads(raw.decode('utf-8')) if status==200 else None
 except (core_call.CoreUnavailable,ValueError) as e:
  quiet('モードの口を呼べない（最後に知った値で続ける）',e)
  return None

def _learn_mode(mode):
 global _mode
 with _lock:
  _mode=mode
  _mode_cache['at']=time.monotonic();_mode_cache['value']=mode

def get_mode():
 if not core_call.has_road():
  with _lock:return _mode
 with _lock:
  if _mode_cache['value'] is not None and (time.monotonic()-_mode_cache['at'])<_MODE_CACHE_SEC:return _mode_cache['value']
 r=_door('GET','/__core/access/mode')
 if r is None:
  with _lock:return _mode
 if not r.get('started'):
  # まだ決めていない（Rust が起きたあと・Python の起動前に呼ばれた）。**権限から決めてから**答える（編集可を先に答えない）。
  r=_door('POST','/__core/access/start',{'flags':_permission_flags()}) or r
 mode=str(r.get('mode') or 'edit')
 _learn_mode(mode)
 return mode

def _install_master_share(app):
 """マスタを共有に置いたときの書込サイクル(§9.263)の入口と出口。`install()`が呼ぶ。"""
 # ロック → 取り直し → （ここでハンドラが当てる）→ 改訂番号 → 丸ごと置換。
 # **書込ガードの後に登録すること**——先に走ると、権限で断るリクエストの
 # ためにロックを取ってしまう（Flaskは登録順にbefore_requestを呼ぶ）。
 # 読みは手元の写しからなので、GETはここを通らない。
 @app.before_request
 def _master_share_begin():
  from . import master_share
  from flask import g
  if not master_share.writes_master(request.blueprint,request.method,request.endpoint):
   return None
  try:
   g._master_cycle=master_share.begin_write(current_login_id(),current_pc_name())
  except master_share.MasterLockHeld as e:
   # **待たせずに理由を返す**——押した手応えが無いまま固まるより、
   # 誰が何秒握っているかを言って、もう一度押してもらうほうがよい(§4)。
   return jsonify(error=str(e)),409
  except Exception as e:
   from .logging_setup import app_logger
   app_logger().warning('共有マスタのロックを取れませんでした: %s',e)
   return jsonify(error=f'共有のマスタを更新できませんでした: {e}'),503
  return None

 def _master_share_close():
  """書込サイクルを閉じ、画面へ知らせる字を返す（無ければ空）。"""
  from flask import g
  cycle=getattr(g,'_master_cycle',None)
  if cycle is None:return ''
  g._master_cycle=None
  try:
   cycle.end(current_login_id())
  except Exception as e:
   from .logging_setup import app_logger
   app_logger().warning('共有マスタへ書き出せませんでした（写しに残し、次の書込で送り直します）: %s',e)
  return cycle.notice

 # **応答を返す前に閉じる**（§9.576）——書き出せなかったことを応答の頭
 # （`X-WL-Master-Notice`）で画面へ渡すため。以前は teardown で閉じていたので、
 # 失敗しても記録に警告が残るだけで、画面は「保存できた」としか読めなかった。
 # 変更は写しに残って送り直されるので、状態コードは変えない（押し直させない）。
 @app.after_request
 def _master_share_end(resp):
  note=_master_share_close()
  if note:
   resp.headers['X-WL-Master-Notice']=quote(note)
  return resp

 # **teardownでも閉じる**——ハンドラが投げると after_request は呼ばれない。
 # ロックを返すための保険（ここで閉じたときは画面へ字を渡せない）。
 @app.teardown_request
 def _master_share_teardown(exc=None):
  _master_share_close()


def _master_edit_error(bp,endpoint):
 """マスタ編集の段(§9.322)の断りの理由（通すなら None）。判定は`master_repo.master_write_check()`の1箇所（§9.163）。

 **マスタのBlueprint以外では権限を読みに行かない**——`_permission_flags()`は呼ぶたびにマスタDBを開く
 （再起動不要にするため・§9.163）ので、測定や作業予定の書き込み1本ごとに1回開くことになる。"""
 if bp not in MASTER_WRITE_BLUEPRINTS:return None
 flags=_permission_flags()
 ok,reason=master_write_check(flags.get('role',''),flags.get('masterEditStored',''),bp,endpoint)
 return None if ok else reason

def write_decision(method,endpoint,blueprint,mode,revoked,relayed_ok,master_reason,field_ok):
 """非GETの書込を通すか。→ (状態コード, 断りの文, 効いている切断の指示)。**通すなら (0, '', None)**。

 モード（`mode`）・切断（`revoked`）・中継（`relayed_ok`）・マスタ編集の断り（`master_reason`）・現場段取り（`field_ok`）は
 **呼べる物**で受け、必要になるまで読まない（権限を読むたびにマスタDBを開くので・§9.163）。
 この関数は請求（Flask）を知らない——Rust の`access_calc::write_decision`が同じ表と同じ順で答え、試験表（`access_guard`）で見張る（§9.678）。"""
 if method=='GET':return 0,'',None
 if endpoint in _READ_ONLY_POST_ENDPOINTS:return 0,'',None  # 読み直すだけのPOST(§9.50)
 # ---- 切断されている端末は書けない(§9.272) ----
 # **読みは止めない**。開いている画面を消すのではなく、書き込みだけを落として理由を出す
 # （別のPCのプロセスを外から殺さない、という方針）。冷却時間で自然に解けるので、間違えても直せる。
 if endpoint in _SELF_LIFECYCLE_ENDPOINTS:return 0,'',None  # 自分を閉じる(§9.301 ②)
 rev=revoked()
 if rev is not None and blueprint not in _LOCAL_ONLY_BLUEPRINTS:
  return 403,('この端末は接続を解除されています'
              f'（{rev.get("by") or "不明"}／{rev.get("byPc") or "不明"}、'
              f'あと約{max(1,int(rev.get("remainingSec") or 0)//60+1)}分）。'
              +(f' 理由: {rev["reason"]}' if rev.get('reason') else '')),rev
 if relayed_ok():return 0,'',None   # 持ち主への中継(§9.192)。判定は依頼元で済んでいる
 if blueprint is None:return 0,'',None            # app直付け(モード切替API・shutdown等)は対象外
 allowed=_WRITE_ALLOWED_MODES.get(blueprint)
 if allowed is None:return 0,'',None       # 未宣言のBlueprintは従来どおり素通し
 mode=mode()
 # ---- マスタ編集の段(§9.322) ----
 # **モードの門より後に置くこと**——先に置くと、そもそもモードで断られる書き込みに
 # マスタ編集の理由を返してしまい、打つ手を取り違えさせる。
 extra=_ENDPOINT_EXTRA_MODES.get(endpoint)
 if mode in allowed:
  reason=master_reason()
  return (403,reason,None) if reason else (0,'',None)
 if extra and mode in extra:
  # 現場段取り権限を追加で要求するのは並べ替えAPIだけ(§3.1.1)。以前は「editモードで例外的に許可された
  # 非GET」すべてにこの判定をかけていたため、設定系マスタの保存まで現場段取り権限が無いと403になっていた。
  if mode=='edit' and endpoint in _FIELD_REORDER_ENDPOINTS and not field_ok():
   return 403,'この端末には現場段取り(並べ替え)の権限がありません。',None
  reason=master_reason()
  return (403,reason,None) if reason else (0,'',None)
 return 403,'現在のモードでは、この操作は実行できません。',None

def install(app):
 global _mode
 # **起動時に1回だけ決めて持ち続ける**(§9.208 ⑧、利用者の指示)。ここで
 # 記録に残しておくと、現地で「PC名が取れていない」と言われたときに、
 # どの出どころを試して何が返ったかがログだけで分かる。
 try:
  info=resolve_pc_name(force=True)
  from .logging_setup import app_logger
  app_logger().info('この端末の名前: %s (出どころ: %s / 試した順: %s)',
                    info['name'] or '（取得できませんでした）',info['source'] or '-',
                    ', '.join(f"{t['source']}={t['value'] or '空'}" for t in info['tried']))
 except Exception as _e:
  quiet('この端末の名前を記録できない（判定そのものは動く）',_e)
 with _lock:
  flags=_permission_flags()
  _mode=_initial_mode(flags)
  _mode_cache['value']=None
 # 起動時に1回決める（書き手は口の1つ。口を呼べなくても上の`_mode`が最後に知った値になる）。
 r=_door('POST','/__core/access/start',{'flags':flags})
 if r is not None:_learn_mode(str(r.get('mode') or _mode))

 @app.get('/api/access-mode')
 def access_mode_get():
  # 応答の組み立ては`access_state.payload()`の1箇所（§9.714）。ここは権限と名乗りを読んで渡すだけ。
  return jsonify(access_state.payload(get_mode(),_permission_flags(),current_login_id(),current_pc_name(),
                                      pc_name_info()['source'],revocation_now()))

 @app.post('/api/access-mode')
 def access_mode_set():
  x=request.get_json(force=True) or {}
  flags=_permission_flags()
  r=_door('POST','/__core/access/set',{'mode':x.get('mode'),'flags':flags})
  if r is None:
   status,error,mode=access_state.set_decide(x.get('mode'),flags)
   if status!=200:return jsonify(error=error),status
  elif not r.get('ok'):return jsonify(error=r.get('error')),int(r.get('status') or 400)
  else:mode=str(r['mode'])
  _learn_mode(mode)
  return jsonify(ok=True,mode=get_mode())

 @app.before_request
 def _guard_write():
  # 判定そのものは`write_decision()`の1箇所（Rust にも同じ物が在る・§9.678）。ここは Flask の請求から値を渡して答えを返すだけ。
  bp=request.blueprint
  endpoint=request.endpoint
  status,error,rev=write_decision(request.method,endpoint,bp,get_mode,revocation_now,_relayed_write_ok,
                                  lambda:_master_edit_error(bp,endpoint),_field_reorder_permitted)
  if not status:return None
  if rev is not None:return jsonify(error=error,revoked=rev),status
  return jsonify(error=error),status

 # ---- マスタを共有に置いたときの書込サイクル(§9.263)。書込ガードの後 ----
 _install_master_share(app)

 return app

# ========================================================================
# この操作をしたのは誰か・どの端末か（§9.180／§9.329）
# ------------------------------------------------------------------------
# 以前は db_access が持っていたが、答えを持っているのは**このモジュール**
# （current_login_id/current_pc_name）で、db_access はそれを関数の中から
# 遅延importして呼び戻していた——db_access→access_mode→db_access の輪。
# 「誰が触ったか」は接続の話ではなくこの層の話なので、こちらへ移した。
# ========================================================================
def request_user_id(x):
 x=x or {}
 for k in ('user_id','userId','updated_by','更新者ID'):
  v=str(x.get(k) or '').strip()
  if v:return v[:50]
 # 指定が無ければ端末のログインIDを使う。画面からの操作は必ず利用者IDを
 # 送るが、直接APIを叩いた場合に空文字のまま[更新者ID]へ入ると「誰が変えたか」
 # が残らない。分かる範囲で埋めておく(監査列は空より端末の主が有用)。
 try:
  return str(current_login_id() or '')[:50]
 except Exception as _e:
  quiet('ログインIDを引けない（空として続ける）',_e)
  return ''

def request_pc_name(x=None):
 """この操作をした端末(PC)名。**request_user_id と対で使う**(§9.180)。

 「どのPC・どのIDが編集したのか」を残すのが目的で、IDだけでは同じ人が
 別のPCから触った場合を見分けられない(現場は端末ごとに役割が違う)。

 **サーバーは各端末で動いている**(1台1プロセス、共有DBを読み書きする作り)
 ので、`socket.gethostname()`はそのまま操作した端末の名前になる。
 画面が明示的に送ってきた値(`pc_name`)を優先するのは、**別のPCで作られた
 データを引き継いで保存する場合**に「作った端末」を上書きしないため。
 """
 x=x or {}
 for k in ('pc_name','pcName','端末名'):
  v=str(x.get(k) or '').strip()
  if v:return v[:80]
 try:
  return str(current_pc_name() or '')[:80]
 except Exception as _e:
  quiet('端末名を引けない（空として続ける）',_e)
  return ''
