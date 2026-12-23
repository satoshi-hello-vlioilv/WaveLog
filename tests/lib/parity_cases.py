# -*- coding: utf-8 -*-
"""parity_cases.py: Python と Rust の同じ関数が同じ答えを出すかの**試験表**（§9.634・計画 docs/RUST_MIGRATION_PLAN.md P1）。

**答えの正は Python**（移し終えるまで、利用者の端末で動いているのは Python のほう）。ここに並べた問いを Python の関数へ
通し、答えを `tests/fixtures/parity/<領域>.json` に書く。Rust（`desktop/core/tests/parity.rs`）は同じ表を読み、
同じ問いに同じ答えを返すかを `cargo test` で見る。網 `test_parity.py` は「表が今の Python の答えと同じか」を見る
（Python を直したのに表が古いと、Rust は古い答えに合わせてしまう）。

問いは**違いが出やすい所**を選ぶ: Python の `str()`（`1.0`・`1e-05`・`True`）、`strip()` の空白（全角・`\\x1c`）、
`\\d` が全角や他の字の数字にも当たること、2桁の年・閏日・14 桁の日時・午前／午後、入れ子の繰り返し、0 で割る・
累乗の行き過ぎ、壊れた条件の行。

使い方:
  python3 tests/lib/parity_cases.py --write   表を作り直す
  python3 tests/lib/parity_cases.py           表の問いの数を出す
"""
import json
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
OUT = ROOT / 'tests' / 'fixtures' / 'parity'
sys.path.insert(0, str(ROOT))

from backend import db_access, flags, master_share, path_config, paths, textnorm  # noqa: E402

# ---- 凍結した表（Python の側を消したので、消す前の答えで固定した領域）--------------------------------------------------
# 表は Python が作る（答えの正は Python）が、移し終えて Python の側を消した単位は作り直せない。その表は**そのまま正**として残し、
# Rust だけが合わせ続ける（`test_parity.py` は在ることと中身が空でないことだけ見る）。
FROZEN = {
    'records_place': '§9.811: 設備名 → 測定データを置くフォルダ名（使えない字・末尾の点・全角のゆれ）。消す前の db_access.records_dir_name の答え',
    'rne_extract': '§9.810: RNE 抽出の中間 CSV と symnavim.conf の読み方。消す前の backend/rne_extract.py の答え（場面の作り方は §9.810）',
    'measure_context': '§9.809: 測定画面を開くときの材料——品質情報の表・列の選び方と、設備の事実・使用回数。消す前の backend/routes/measurement.py・master_repo.py の答え',
    'access_guard': '§9.678（凍結は§9.808）: 書込を通すか・初期モードと切り替えられるモード・PC名とログインIDの選び方。消す前の backend/access_mode.py の答え',
    'access_state': '§9.714（凍結は§9.808）: アクセスモードの答え方（起動時・切り替えの可否・応答）。消す前の backend/access_state.py の答え',
    'identity': '§9.716（凍結は§9.808）: 端末の名乗り（PC 名を決めて覚える・ログイン ID）の筋書き。消す前の backend/access_mode.py の答え',
    'master_guard': '§9.745（凍結は§9.808）: 書込の門の通し（切断・モード・マスタ編集の段）。消す前の backend/access_mode.py の答え',
    'roles': '§9.668（凍結は§9.808）: 権限区分の上下・できること・効く行。消す前の backend/repositories/master_repo.py の答え',
    'edit_levels': '§9.680（凍結は§9.808）: マスタ編集・表示列編集の段と、書込の通し方。消す前の backend/repositories/master_repo.py の答え',
    'access_repo': '§9.715（凍結は§9.808）: アクセス権限マスタを読む側（列の足りない表も）。消す前の backend/repositories/master_repo.py の答え',
    'role_checks': '§9.680・§9.681（凍結は§9.799）: 段の並び・与えてよい段か・表示列の編集の可否・区分を変えてよいか。消す前の master_repo.py の答え',
    'datetext': '§9.628（凍結は§9.799）: 字で届く日時・並べ替えの鍵の読み方。消す前の backend/datetext.py の答え',
    'safe_regex': '§9.629（凍結は§9.799）: 照合が止まらなくなる正規表現の見分け。消す前の backend/safe_regex.py の答え',
    'num_expr': '§9.628（凍結は§9.799）: 値の計算（÷1000 など）。消す前の backend/dashboard/num_expr.py の答え',
    'rule_cells': '§9.588（凍結は§9.799）: 判定表の条件・列の整え方。消す前の backend/rule_cells.py の答え',
    'sort_order': '§9.187・§9.581（凍結は§9.799）: 数の読み方・塊・並べ替え・表示ルールの当たり。消す前の backend/sort_order.py の答え',
    'filter_sql': '§9.591・§9.614（凍結は§9.799）: 一覧の絞り込みの条件を整えて WHERE にする。消す前の backend/filter_sql.py の答え',
    'formula': '§9.628（凍結は§9.799）: 計算列の式。消す前の backend/dashboard/formula.py の答え（画面の式とは test_formulaparity が毎回突き合わせる）',
    'line_ops': '§9.713（凍結は§9.799）: 予定を現場で動かせる端末か。消す前の master_repo.line_ops_decide の答え',
    'table_def': '§9.742（凍結は§9.799）: マスタ1表の作り方・足し方・読み書き。消す前の repositories/table_def.py の答え',
    'lot_identity': '§9.656（凍結は§9.807）: ロットの見分け方の読み方（保存値の字・マスタの行）。消す前の backend/lot_identity.py の答え',
    'lot_key': '§9.656（凍結は§9.798）: 一覧の行からロットの鍵を作る（別名の列・書き方のゆれ・区別の列）。消す前の lot_identity.key_of の答え',
    'load_factor': '§9.682・§9.696（凍結は§9.798）: 換算係数の推定（ビン・外れ値・当てはめ）と作業の見積。消す前の backend/load_factor.py の答え',
    'lf_model': '§9.708（凍結は§9.798）: 学習に使う実績の収集と、設備ごと・全設備まとめのモデル。消す前の backend/load_factor.py の答え',
    'schedule_calendar': '§9.684（凍結は§9.798）: 作業カレンダーの時刻計算（稼働帯・勤務・繰り上げ・消費）。消す前の backend/schedule_calc.py の答え',
    'schedule_lookback': '§9.691（凍結は§9.798）: さかのぼりの起点。消す前の backend/schedule_calc.py の答え',
    'schedule_plan': '§9.692（凍結は§9.798）: 予定の行へ実績と完了突合を当てる段。消す前の backend/schedule_calc.py の答え',
    'schedule_placer': '§9.693（凍結は§9.798）: 予定を1本ずつ時刻へ置く段。消す前の backend/schedule_calc.py の答え',
    'schedule_expand': '§9.694（凍結は§9.798）: 予定の展開の全体。消す前の backend/schedule_calc.py の答え',
    'schedule_estimate': '§9.695（凍結は§9.798）: 予定1本の見積の解決。消す前の backend/schedule_calc.py の答え',
    'plan_estimate': '§9.706（凍結は§9.798）: 予定1本の見積をマスタ DB から引く。消す前の schedule_calc.resolve_estimate と load_factor.py の答え',
    'plan_read': '§9.707（凍結は§9.798）: 予定の展開を DB から読んだ材料で行う。消す前の schedule_calc._expand_plan_with の答え',
    'schedule_repo': '§9.697〜§9.702（凍結は§9.798）: 予定・稼働カレンダー・設備停止の標準時間・勤務区分・標準時間・運用モード・係数の上書き・測定バックアップの読み方。消す前の schedule_repo.py・master_repo.py・db_access.py の答え',
    'schedule_lookup': '§9.703（凍結は§9.798）: 完了突合の1件ぶんの判定の流れ。消す前の backend/actual_match.py の答え',
    'schedule_source': '§9.704・§9.705（凍結は§9.798）: 仕掛・実績を鍵で引く側と、持ち帰る値。消す前の backend/actual_match.py の答え',
    'match_io': '§9.709（凍結は§9.798）: 完了突合を実際のファイルの上で答える場面。消す前の backend/actual_match.py の答え',
    'pattern_pick': '§9.710（凍結は§9.798）: 設備ごとのファイルの選び方。消す前の db_access.cfg_for の答え',
    'lot_equipment': '§9.711（凍結は§9.798）: ロットの設計設備が予定の設備と合っているか。消す前の backend/lot_equipment.py の答え',
    'plan_response': '§9.712（凍結は§9.798）: 予定の応答の組み立て。消す前の backend/plan_response.py の答え',
    'records_plan': '§9.718（凍結は§9.798）: 測定データを読む順序と合わせ方。消す前の backend/records_plan.py の答え',
    'finish_columns': '§9.605・§9.719（凍結は§9.798）: 完了突合が持ち帰る列・開始と完了の日時の読み方。消す前の backend/query_join.py の答え',
    'schedule_actuals': '§9.685（凍結は§9.798）: 測定の記録の索引と予定の行への配り方。消す前の backend/schedule_calc.py の答え',
    'schedule_state': '§9.686（凍結は§9.798）: 予定の行の状態と時刻の読み書き。消す前の backend/schedule_calc.py の答え',
    'schedule_unplanned': '§9.687（凍結は§9.798）: 計画外の実績と「完了にならない理由」。消す前の backend/schedule_calc.py の答え',
    'schedule_settle': '§9.688（凍結は§9.798）: 済んだ行の段（設備停止の始まり・終わり・時刻の手がかり）。消す前の backend/schedule_calc.py の答え',
    'schedule_strict': '§9.689（凍結は§9.798）: 行の「開始」「終了」と厳密モードの開始の計画。消す前の backend/schedule_calc.py の答え',
    'schedule_view': '§9.690（凍結は§9.798）: 予定の行を画面へ渡す形にする段。消す前の backend/schedule_calc.py の答え',
    'dash_answer': '§9.797: パネルの答え（集計・設備の分け方・合わせた表・別のデータを合わせる・稼働のガント・いまの作業・ABC 分析）・列の札・設備の並びと木の9場面。消す前の backend/dashboard/answer.py・ops.py の答え',
    'dash_pivot': '§9.796（凍結は§9.797）: ピボット集計（段・値・期間・設備のまとめ）と設備グループの行の決まり。最後の場面は網 test_dashpivot が素朴な数え直しと合わせていた問い34個。消す前の backend/dashboard/pivot.py・equip_groups.py の答え',
    'dash_panel': '§9.795（凍結は§9.797）: ダッシュボードのパネル1枚の掃除。消す前の backend/dashboard/layout.py の答え',
    'dash_store': '§9.795: ダッシュボードの組み・セット・外した組み込みの置き場（作る・直す・消す・外す・並び・★標準・組み込みとの入れ替え・権限と版の断り）。消す前の backend/dashboard/store.py と layout.py の答え',
    'actuals': '§9.794: 測定実績の一覧の行（現場日・直・予定の実績で補う時刻・期間の絞り込み）・項目の値・候補と、ダッシュボードが数える写しの行（測定データ・作業予定）。消す前の backend/actuals.py と dashboard/sources.py の答え',
    'date_shift': '§9.642（凍結は§9.794）: 代表時刻 → 太陽暦の日・現場歴の日・直。消す前の backend/actuals.py の答え',
    'schedule_snapshot': '§9.725（凍結は§9.791）: 共有の予定の写しを取り直すかの決め（使ってよいか・見張り1回ぶん）。消す前の backend/schedule_snapshot.py の答え',
    'schedule_revision': '§9.720（凍結は§9.791）: 写しの改訂番号の読み方（表・列が無い、空、小数、字）。消す前の schedule_sync.py の答え',
    'records_read': '§9.790: 測定記録を読む口（一覧の見出し・全部・閲覧モード・1件・実績のある設備・ファイルごとの読み方）。消す前の routes/measurement.py と db_access の答え',
    'cleanup': '§9.789: 不要ファイルの掃除（種別ごとの見立て・消すとどれが消えるか・消せなかった物の1文）。消す前の backend/file_cleanup.py の答え（保留の2度数えと作業フォルダの説明の字だけは直した後の答え）',
    'presence_admin': '§9.788: 接続状況の画面の5本（一覧・配る版と違う端末の数・切断・取り消し・記録を消す）の答えと、残ったファイル。消す前の routes/presence.py の答え',
    'presence': '§9.666（凍結は§9.788）: 端末キー・版の並べ方・運用中の最新版・配布の集計。消す前の backend/presence.py の答え',
    'presence_files': '§9.667（凍結は§9.788）: 在席・接続の記録・切断の指示を読む側。消す前の backend/presence.py の答え',
    'query_join': '§9.658（凍結は§9.786）: クエリ結合の定義を読む・どれが効くか・行に当てる・まとめ。消す前の query_join.apply_joins()・definitions_for()・summarize() と master_repo.query_joins() の答え',
    'path_config_write': '§9.805: パス設定とデータソースの保存・更新・無効の並び（1手ごとの答えと残った行）。消す前の routes/path_config.py の答え',
    'source_capability': '§9.805: データソース1件の「できること」（1つのファイル・設備ごとのファイル）。消す前の backend/source_capability.py の答え',
    'storage_calc': '§9.669（凍結は§9.805）: 置き場の純粋な判定（種類・絶対パスか・検め・同じ根）。消す前の backend/storage_layout.py の答え',
    'join_write': '§9.804: クエリ結合マスタの保存・削除の並び（1手ごとの答えと残った行）と、起動のときの一度きりの引き継ぎ。消す前の master_repo.py の答え',
    'join_master': '§9.786: クエリ結合マスタの一覧（本文ごと）と、保存する前の下見（一覧に列を足す・完了突合・いまの予定で試す）。消す前の routes/masters/joins.py・query_join.probe()・actual_match.trial() の答え',
    'access_master': '§9.787: アクセス権限マスタの一覧・書く操作の並びと、設備を消す前の件数。消す前の routes/masters/access.py・equipment.py の答え',
    'source_read': '§9.785: 品質データ分析・接続の診断・結合の下調べと引き直し（状態コードと本文）。消す前の routes/quality.py・routes/tables.py の答え',
    'schedule_read': '§9.784: 換算係数（1件ごとの点・要約）・全設備の俯瞰・過去履歴を読む GET 3本（本文ごと）。消す前の routes/schedule.py・routes/schedule_history.py・schedule_history.py・load_factor.points() の答え',
    'operation_read': '§9.783: 操業データ（項目・選択肢・入力フォーム）と帳票ブロック（一覧・見本のロット）を読む GET 5本・見本の値。消す前の routes/masters/operation.py・report_block.py の答え',
    'master_read': '§9.782: 設備・ロール（一覧と Excel の書き出し）・選択肢の親子を読む GET 4本（本文・シートの XML・保存名）。消す前の routes/masters/equipment.py・roll.py・choice_link.py の答え',
    'stop_read': '§9.781: 設備停止・行表示・勤務体系・稼働カレンダーを読む GET 7本（本文ごと）。消す前の routes/schedule.py・masters/stop_detail.py の答え',
    'list_read': '§9.780: 一覧の見せ方とフィルタを読む GET 8本（本文ごと・表の用意と古い表の移し替えを含む）。消す前の routes/masters/columns.py・filters.py の答え',
    'bladeset_read': '§9.779: 刃組の11表を読む側（1画面ぶん・各表の行・判定表・刃セット・色の盤と被り）。消す前の repositories/bladeset_repo.py の答え',
    'tables': '§9.654: 表の名前と列の名前の2つの GET（/api/tables・/api/table-columns）と、設備ごとのファイルの型の読み方。消す前の routes/tables.py・db_access.py の答え',
    'tabledata': '§9.655: 一覧の行を読む側の GET（/api/table/slicer）。消す前の routes/tables.py の答え',
    'tablesort': '§9.659: 一覧の並び順と列ごとの並べ替え（2段引き）・表示ルールの読み出し。消す前の routes/tables.py の答え',
    'tableget': '§9.659: 一覧の行を返す GET /api/table（引数・件数・ページ・並べ替えの失敗・色付け・列の絞り・結合・内訳・鮮度）。消す前の routes/tables.py の答え',
    'xlsxexport': '§9.660: 一覧の Excel 出力 POST /api/table/export-xlsx（シートの XML・書式・保存名の見出し・zip の部品）。消す前の routes/tables.py と werkzeug の答え',
    'mirror': '§9.649: 写しを読む側（台帳・理由の言葉・設定の読み方・元の鮮度）。消す前の backend/db_mirror.py の答え',
    'mirror_copy': '§9.650: 共有からの写し取り（元を見る・書き手の印・写す・検査・世代）の場面。消す前の backend/db_mirror.py の答え',
    'mirror_targets': '§9.662: 写す対象の数え上げ。消す前の backend/db_mirror.py の答え',
    'mirror_state': '§9.663: 写す係の結果の扱いと周回（状態・届かない回数・ログ・待ち）の場面。消す前の backend/db_mirror.py の答え',
    'terminal_write': '§9.665: 端末の控えの書き込み4つの POST（記録を控える・消す・読む・設定を重ねる・名乗りの数え方・本文の読み方）。消す前の terminal_store.py・routes/terminal.py の答え（時刻は NOW で固定）',
    'master_lock': '§9.674: 共有マスタの錠の純粋な判定（期限・自分の錠か・取れるか・書く要求か）。消す前の backend/master_share.py の答え（「マスタを書くか」の問いは Python にも残るので test_mastershare が表に合わせる）',
    'master_sync': '§9.674: 共有マスタの取り込み・送り直しの判定（取り込むか・送り直すか控えか・改訂番号）。消す前の backend/master_share.py の答え',
    'master_cycle': '§9.674: 共有マスタの書込サイクルの30場面（錠・取り込み・送り直し・押し出し・控え）。消す前の backend/master_share.py の答え',
    'presence_write': '§9.676: 在席の書く側の21場面（自分の在席・接続の記録・片付け・切断・記録を消す）。消す前の backend/presence.py の答え（時刻は UTC の固定値）',
    'logs': '§9.648（凍結は§9.802）: ログの1件の畳み方・同じ内容のまとめ・末尾読み。消す前の routes/logs.py の答え',
    'logs_report': '§9.802: 起動の状況の文章・直近の起動の取り出し・失敗の前後の記録・消す（件・期間・全部）。消す前の routes/logs.py の答え（待機画面の一言だけは、画面が無いので先に外した）。§9.812 で文章の頭の「Python」を「アプリ」（exe の場所）に替え、「起動前確認」の1行を外した分だけ表も直した',
    'logs_routes': '§9.648: ログの閲覧の4つの GET（絞り込みの判定 matches・通しの route）。消す前の routes/logs.py の答え',
}

# ---- 問い ---------------------------------------------------------------------------------------------------------
_TEXTS = ['', ' ', None, 'ＡＢＣ　１２３', 'abc', ' Line-1 ', 'ｶﾞｲﾄﾞ', 'Straße', 'ǅ', '①②', 'ﬁ', '　設備Ａ　',
          '\x1c設備\x1f', 'İstanbul', 'ΣΑΣ', 12, 1.5, True]
_FLAGS = [None, '', ' ', '無効', ' 無効 ', '有効', '出さない', 'しない', 'できない', '載せない', 'false', 'False', '0', '1',
          'true', True, False, 0, 1, 2.5, 0.0, '登録しない', 'x']


# ---- P2（§9.647）: 置き場の答え（paths）------------------------------------------------------------------------------
# 環境変数と置き場（アプリの根）を問いの中で決める。根は一時の置き場で、答えの中の根は `<ROOT>` に置き換える。
_PENV = {'WLP_A': '値A', 'WLP_B': 'b b', 'WLP_C': '$WLP_A', 'HOME': '/home/wlp/'}
_PRAW = ['', None, '%WLP_A%/x', '%WLP_A%\\sub', '$WLP_A/x', '${WLP_A}/x', '%WLP_NOPE%/x', '$WLP_NOPE', '${WLP_NOPE}', '${WLP_NOPE',
         '$', '$$', '%', '%%', '100%', '%1%', '%WLP_A', 'a%WLP_A%b%WLP_B%c', '%WLP_C%/y', '$WLP_C', '${}', '$ WLP_A', '$1', '${WLP_A}${WLP_B}',
         'x/$WLP_A.y', '$WLP_A_', '~', '~/x', '~\\x', '~wlp_nouser/x', 'a~/x', '%WLP_A%%WLP_B%', '%wlp_a%', '%%WLP_A%%', 'C:\\Users\\%WLP_A%\\d']
_HEX = lambda t: t.encode('utf-8').hex()  # noqa: E731
_LOCALS = [None, _HEX('{}'), _HEX('{"db_dir": "/data/db"}'), '\ufeff'.encode('utf-8').hex() + _HEX('{"db_dir": "/bom"}'),
           _HEX('{"db_dir": "x",}'), _HEX('[1]'), _HEX(''), _HEX('"x"'), _HEX('null'),
           '{"db_dir": "日本語"}'.encode('cp932').hex(), 'ff fe 00'.replace(' ', ''), '7b2264625f646972223a22'.replace(' ', '') + '82',
           _HEX('{"db_dir": "%WLP_A%/db", "master_db_path": "/m/", "records_db_path": "/r/R.db"}'),
           _HEX('{"master_db_path": "/shared/Master.SQLITE3"}'), _HEX('{"master_db_path": "/shared/dir//x/./y/"}'),
           _HEX('{"master_db_path": 0, "db_dir": ""}'), _HEX('{"master_db_path": 5, "db_dir": true}'), _HEX('{"master_db_path": 1.5}'),
           _HEX('{"master_db_path": "  /pad/  "}'), _HEX('{"master_db_path": "/a.db"}'), _HEX('{"master_db_path": "."}'),
           _HEX('{"db_dir": "./rel/db"}'), _HEX('{"master_db_path": "/x/.sqlite3"}'), _HEX('{"master_db_path": [], "db_dir": null}')]
_SEEDS = [None, _HEX('{}'), _HEX('{"master_db_path": "  /seed/m  ", "master_share_mode": " on "}'), _HEX('{"master_share_mode": ""}'),
          _HEX('{"master_db_path": "   "}'), _HEX('[1]'), _HEX('oops'), '\ufeff'.encode('utf-8').hex() + _HEX('{"master_db_path": "/bom/m"}')]
_PKEYS = ['master_db_path', 'master_share_mode', 'db_dir', 'records_db_path', 'other']
_FILES = [[], ['db/master.sqlite3'], ['Master.sqlite3'], ['data/マスタ.sqlite3', 'マスタデータ.sqlite3'], ['マスタ.sqlite3', 'data/Master.sqlite3']]


def _in_root(local, seed, files, env, fn):
    """一時の置き場を「アプリの根」にして `fn()` を呼ぶ。答えの中の根は `<ROOT>`。環境変数は問いのとおり（決めた名前は後で戻す）。"""
    import os
    import tempfile
    import unittest.mock as mock
    with tempfile.TemporaryDirectory(prefix='wl-parity-') as d:
        root = pathlib.Path(d).resolve()
        (root / 'config').mkdir()
        for name, hexs in (('local.json', local), ('install.json', seed)):
            if hexs is not None:
                (root / 'config' / name).write_bytes(bytes.fromhex(hexs))
        for f in files:
            (root / f).parent.mkdir(parents=True, exist_ok=True)
            (root / f).write_bytes(b'')
        with mock.patch.object(paths, 'APP_ROOT', root), mock.patch.object(paths, '_LEGACY_LOCATIONS', (root / 'data', root)), \
                mock.patch.dict(os.environ, env or {}):
            out = fn()
        return _unroot(out, str(root))


def _unroot(v, root):
    if isinstance(v, str):
        return v.replace(root, '<ROOT>')
    if isinstance(v, (list, tuple)):
        return [_unroot(x, root) for x in v]
    if isinstance(v, dict):
        return {k: _unroot(x, root) for k, x in v.items()}
    return v


def _p_expand(raw, home_less=False):
    import os
    import unittest.mock as mock
    with mock.patch.dict(os.environ, _PENV):
        return paths.expand_path(raw)


def _p_load(local, seed):
    def go():
        c = paths.load_local_config()
        return [c, paths.local_config_error() is not None]
    return _in_root(local, seed, [], None, go)


def _p_setting(local, seed, key):
    return _in_root(local, seed, [], None, lambda: list(paths.setting(key)))


def _p_configured(local, key):
    return _in_root(local, None, [], _PENV, lambda: str(paths.configured_path(key)) if paths.configured_path(key) else None)


def _p_master(local, seed, files):
    return _in_root(local, seed, files, _PENV, lambda: [str(paths.master_db_file()), str(paths.db_dir())])


def _p_resolve(raw, filename):
    r = paths.resolve_db_file(raw, filename)
    return None if r is None else str(r)


# ---- P3 (a)（§9.649）: 作り直せるファイルの置き場（work_dir）と、写しを読む側（db_mirror の台帳・理由の言葉・設定）--------------------
_DBDIRS = [None, '/data/db', '/home/OneDrive/db', '/x/Box/y', '/x/Dropbox/y', '//srv/share/db', '\\\\srv\\share\\db', 'C:\\Users\\a\\OneDrive - 社\\db',
           '/g/Google Drive/x', '/home/GoogleDrive/x', '/x/boxdrive/y', '/x/ICLOUD/y', '/n/Nextcloud/z', '/plain', '/x/boxes/y', '/x/BOX', '///x/y', '']


def _p_workdir(dbdir):
    import pathlib as pl
    import unittest.mock as mock
    local = None if dbdir is None else _HEX(json.dumps({'db_dir': dbdir}, ensure_ascii=False))

    def go():
        with mock.patch.object(paths, 'local_root', lambda: pl.Path('/lr')):
            path, why = paths._decide_work_dir()
        return [str(path), why]
    return _in_root(local, None, [], None, go)


def _p_install(db_dir):
    import unittest.mock as mock
    with mock.patch.object(paths, 'db_dir', lambda: db_dir):
        return paths._install_id()


# ---- P3 手順 B の3つ目（§9.652）: マスタ DB を読む側 ---------------------------------------------------------------------
_PC_SPECS = [{'file': False}, {'file': True, 'table': False}, {'garbage': True}, {'file': True, 'table': True, 'rows': []},
             {'rows': [['db_mirror_enabled', 'off'], ['db_mirror_interval_sec', '30']]},
             {'rows': [['a', ''], ['b', None], ['', 'x'], [None, 'y'], ['c', ' z ']]},
             {'rows': [['n', 5], ['f', 1.5], ['g', 1e20], ['h', 0], ['i', -0.0], [7, 'seven'], [0, 'zero']]},
             {'rows': [['dup', '1'], ['dup', '2']]}, {'rows': [['日本語', '値 あ']]}, {'rows': [['q', "it's"]]}]


def _m_pathconfig(spec):
    """`path_config.read(path)`。一時のマスタ DB を spec どおりに作って読ませる。"""
    import sqlite3
    import tempfile
    with tempfile.TemporaryDirectory(prefix='wl-parity-') as d:
        p = pathlib.Path(d) / 'm.sqlite3'
        if spec.get('garbage'):
            p.write_bytes(b'not a database at all')
        elif spec.get('file', True):
            c = sqlite3.connect(p)
            if spec.get('table', True):
                c.execute('CREATE TABLE [パス設定マスタ] ([設定キー] TEXT, [設定値] TEXT)')
                c.executemany('INSERT INTO [パス設定マスタ] VALUES (?,?)', spec.get('rows') or [])
            else:
                c.execute('CREATE TABLE [別の表] (x TEXT)')
            c.commit()
            c.close()
        return path_config.read(p)


_MASTER_MODES = [None, 'on', 'off', 'auto', 'ON', ' On ', 'x', '', 'OFF\u3000']
_MASTER_PATHS = ['/data/db/master.sqlite3', '//srv/share/m.sqlite3', '/x/Box/y/m.sqlite3', '/home/OneDrive/m.sqlite3', 'C:\\Users\\a\\OneDrive\\m',
                 '\\\\srv\\s\\m', '/g/Google Drive/m', 'rel/m.sqlite3', '/plain/boxes/m']


def _m_sharewanted(mode, master):
    import unittest.mock as mock
    local = None if mode is None else _HEX(json.dumps({'master_share_mode': mode}, ensure_ascii=False))

    def go():
        with mock.patch.object(paths, 'work_dir', lambda: pathlib.Path('/w')):
            return master_share._mirror_of(pathlib.Path(master)) is not None
    return _in_root(local, None, [], None, go)


# ---- P3 手順 B の4a（§9.653）: データソース（`DBS`）を読む側 ----------------------------------------------------------
_DS_BASE = [1, 'K1', 'ラベル', 'K1.RNE', '仕掛', 'k1.sqlite3', 'K1.sqlite3', '仕掛', 10, 1]
_DS_SPECS = [
    {'cols': 'none'}, {'cols': 'full', 'rows': []},
    {'cols': 'full', 'rows': [_DS_BASE + ['仕掛', '', None, '', ''], [2, 'K2', '', '', '', '', '', '', 5, 1, '品質', 'share', 0, 'a,b', '実績_{設備}.sqlite3']]},
    {'cols': 'old', 'rows': [_DS_BASE, [2, 'K2', None, None, None, None, None, None, None, None]]},
    {'cols': 'full', 'rows': [_DS_BASE + ['作業', 'RNE', 1, '', ''], [3, 'K1', 'dup', '', '', '', '', '', 10, 1, '', '', None, '', '']]},
    {'cols': 'full', 'rows': [[1, ' K ', 'x', '', '', '', '', '', '3', 0, 'zzz', 'bad', 0, '', '{設備}.db'], [2, 'L', 'y', '', '', '', '', '', 2.7, None, '実績', ' Share ', 1, '', 'a_{設備}_{設備}.db']]},
    {'cols': 'full', 'rows': [[1, '', 'blank key', '', '', '', '', '', 1, 1, '', '', None, '', ''], [2, 'M', 'm', '', '', '', '', '', 'x', 1, '', '', None, '', '']]},
    {'cols': 'full', 'rows': [[1, 'N', 'n', '', '', '', '', '', 1, '0', '仕掛', '', 0, '', ''], [2, 'O', 'o', '', '', '', '', '', 1, 0, 'スケジュール', 'RNE', 0, '', '｛設備｝.SQLite3']]},
    {'cols': 'full', 'rows': [[1, 'P', 'p', '', '', '', '', '', ' 7 ', 1, '', '', None, '', ''], [2, 'Q', 'q', '', '', '', '', '', '1_0', 1, '', '', None, '', '']]},
]


def _m_dsrows(spec, include_disabled):
    import sqlite3
    import tempfile
    with tempfile.TemporaryDirectory(prefix='wl-parity-') as d:
        c = sqlite3.connect(pathlib.Path(d) / 'm.sqlite3')
        names = ['ソースID', 'キー', '表示名', 'RNEファイル', '抽出テーブル', '出力ファイル', '共有パス', '既定テーブル', '表示順', '有効']
        if spec['cols'] != 'none':
            if spec['cols'] == 'full':
                names += ['役割', '読み方', '一覧表示', '突合キー', 'ファイル名の型']
            c.execute('CREATE TABLE [データソースマスタ] (' + ','.join(f'[{n}]' for n in names) + ')')
            c.executemany('INSERT INTO [データソースマスタ] VALUES (' + ','.join('?' * len(names)) + ')', [r[:len(names)] for r in spec['rows']])
        c.commit()
        try:
            return db_access.data_source_rows(c, include_disabled)
        except Exception as e:
            return {'error': type(e).__name__}
        finally:
            c.close()


_DS_ONE = [
    {'key': 'K1', 'output': 'k1.sqlite3', 'share': 'K1.sqlite3', 'mode': ''},
    {'key': 'K1', 'output': 'k1.sqlite3', 'share': 'K1.sqlite3', 'mode': 'rne'},
    {'key': 'K1', 'output': 'k1.sqlite3', 'share': 'K1.sqlite3', 'mode': 'share'},
    {'key': 'K1', 'output': '', 'share': 'K1.sqlite3', 'mode': 'rne'},
    {'key': 'K1', 'output': 'k1.sqlite3', 'share': '', 'mode': 'share'},
    {'key': 'K1', 'output': '', 'share': '', 'mode': ''},
    {'key': 'KEY2', 'output': '/abs/o.sqlite3', 'share': '/abs/s.sqlite3', 'mode': ''},
    {'key': 'KEY2', 'output': 'sub//o.sqlite3', 'share': './s.sqlite3', 'mode': 'rne'},
    {'key': 'ＫＥＹ', 'output': '', 'share': '', 'mode': 'x'},
    {'key': 'K1', 'output': 'o', 'share': 's'},
]
_DS_CFGS = [{}, {'k1_path': ' /x/y.sqlite3 '}, {'key2_path': ''}, {'k1_path': 'rel/o.db'}, {'ｋｅｙ_path': '/z'}, {'k1_path': 5}]


def _m_dspath(entry, cfgmap, local):
    import unittest.mock as mock
    from backend import db_access
    s = dict(entry)
    with mock.patch.object(db_access, 'DB_DIR', pathlib.Path('/db')), mock.patch.object(db_access, 'SIKA_DIR', pathlib.Path('/sika')), \
            mock.patch.object(db_access, 'SIKALOT_SOURCE', 'local' if local else 'network'):
        return [str(db_access._source_path(s, cfgmap)), db_access.source_read_mode(s, cfgmap)]


def _m_dsentry(src):
    import unittest.mock as mock
    with mock.patch.object(db_access, 'DB_DIR', pathlib.Path('/db')), mock.patch.object(db_access, 'SIKA_DIR', pathlib.Path('/sika')), \
            mock.patch.object(db_access, '_PATH_CONFIG', {}), mock.patch.object(db_access, 'SIKALOT_SOURCE', 'network'):
        e = db_access._dbs_entry(src)
    return {k: (str(v) if k == 'path' else v) for k, v in e.items() if k not in ('engine', 'source')}


def cases():
    tn = [('normalize_equipment_name', [v], textnorm.normalize_equipment_name) for v in _TEXTS] + \
         [('search_fold', [v], textnorm.search_fold) for v in _TEXTS]
    fl = [('flag_of', [v], flags.flag_of) for v in _FLAGS] + \
         [('text_or', [x, 'enabled'], flags.text_or) for x in
          ({'enabledText': '無効', 'enabled': True}, {'enabled': False}, {}, {'enabledText': None, 'enabled': 1}, {'enabledText': ''})]
    pa = [('expand_path', [r], _p_expand) for r in _PRAW] + \
         [('load_local_config', [lo, se], _p_load) for lo in _LOCALS for se in (None, _SEEDS[2])] + \
         [('setting', [lo, se, k], _p_setting) for lo in _LOCALS[:12] + _LOCALS[15:20] for se in _SEEDS for k in _PKEYS] + \
         [('configured_path', [lo, k], _p_configured) for lo in _LOCALS for k in ('db_dir', 'master_db_path', 'records_db_path')] + \
         [('master_db_file', [lo, se, f], _p_master) for lo in _LOCALS for se in (None, _SEEDS[2]) for f in _FILES] + \
         [('resolve_db_file', [r, n], _p_resolve) for r in (None, '', '  ', '/x/y', '/x/y/', '/x/y\\\\', ' /x/y.db ', '/x/M.SQLITE3', '/x/m.Db', '/x/.sqlite3',
                                                              '/x/a.sqlite', '/x/a.txt', 'rel/dir', 'a//b', '/x/./y', '.', '..', '/x/a.') for n in ('master.sqlite3', 'records.sqlite3')]
    pa += [('work_dir', [d], _p_workdir) for d in _DBDIRS] + \
          [('install_id', [d], _p_install) for d in ('/data/db', '', 'C:\\\\Users\\\\a', '日本語/db', '/x', 'a b', '\\\\\\\\srv\\\\s')] + \
          [('cloud_sync_hint', [d], paths.cloud_sync_hint) for d in _DBDIRS + [None, 'BOXDRIVE', 'Google　Drive', 'D:\\\\Box\\\\y', 'D:\\\\BOX\\\\y', '/a/box/']] + \
          [('is_network_path', [d], paths.is_network_path) for d in _DBDIRS[1:] + ['', '/x', '//srv/x', '\\\\\\\\srv\\\\x', '///x', 'rel', 'C:\\\\x', 'x//y', '/a/b/..', '.', '\\\\x']]
    ma = [('path_config', [sp], _m_pathconfig) for sp in _PC_SPECS] + \
          [('share_wanted', [m, mp], _m_sharewanted) for m in _MASTER_MODES for mp in _MASTER_PATHS]
    ds = [('data_source_rows', [sp, inc], _m_dsrows) for sp in _DS_SPECS for inc in (False, True)] + \
         [('source_path', [e, cm, lc], _m_dspath) for e in _DS_ONE for cm in _DS_CFGS for lc in (False, True)] + \
         [('dbs_entry', [e], _m_dsentry) for e in ({'key': 'A', 'label': 'a', 'output': 'a.sqlite3', 'share': '', 'purpose': '仕掛', 'listed': True, 'preferred': 'p', 'table': 't', 'filePattern': ''},
                                                   {'key': 'B', 'label': 'b', 'output': '', 'share': 's.sqlite3', 'listed': False, 'table': 't', 'filePattern': '実績_{設備}.db'},
                                                   {'key': 'C', 'label': 'c'}, {'key': 'D', 'label': 'd', 'preferred': '', 'table': '', 'listed': 0, 'purpose': ''})]
    return {'textnorm': tn, 'flags': fl, 'paths': pa, 'master': ma, 'datasource': ds}


def _plain(v):
    """JSON に書ける形へ。組（tuple）は並び、有限でない数（inf・nan）は `{"$float": "inf"}`（JSON に無いので）、
    割れたサロゲート（JS の字を UTF-16 の単位で切った物・`formula.u16slice`）を持つ字は `{"$u16": [単位…]}`（UTF-8 に書けないので）。"""
    if isinstance(v, str) and any('\ud800' <= c <= '\udfff' for c in v):
        b = v.encode('utf-16-le', 'surrogatepass')
        return {'$u16': [int.from_bytes(b[i:i + 2], 'little') for i in range(0, len(b), 2)]}
    if isinstance(v, float) and v != v:
        return {'$float': 'nan'}
    if isinstance(v, float) and v in (float('inf'), float('-inf')):
        return {'$float': 'inf' if v > 0 else '-inf'}
    if isinstance(v, (list, tuple)):
        return [_plain(x) for x in v]
    if isinstance(v, dict):
        return {k: _plain(x) for k, x in v.items()}
    return v


def table(area):
    """1つの領域の試験表（JSON に書く形）。"""
    return [{'fn': fn, 'args': args, 'want': _plain(run(*args))} for fn, args, run in cases()[area]]


def text(area):
    return json.dumps(table(area), ensure_ascii=False, indent=0, allow_nan=False) + '\n'


if __name__ == '__main__':
    if '--write' in sys.argv:
        OUT.mkdir(parents=True, exist_ok=True)
        for a in cases():
            (OUT / f'{a}.json').write_text(text(a), encoding='utf-8')
        print('書き直しました: ' + ', '.join(f'tests/fixtures/parity/{a}.json' for a in cases()))
    else:
        print({a: len(v) for a, v in cases().items()})
