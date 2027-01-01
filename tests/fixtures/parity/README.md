# 試験表（前の Python の答え）

索引: [決定記録 §9.634](../../../docs/decisions/9.634.md)・[§9.827](../../../docs/decisions/9.826.md)

1ファイル＝1領域、1行＝1つの問い（`fn` 関数・`args` 問い・`want` 答え）。答えは、Rust へ移して消す前の Python が返した物で、
**作り直せない**（作る側がもう無い）。Rust が同じ答えを返すかは `desktop/core/tests/parity.rs` が見る（`cargo test` と網 `test_parity`）。

答えを変えると決めたときだけ、その行を手で直し、理由を決定記録に書く。

| 領域 | 何の答えか |
| --- | --- |
| `access_guard` | §9.678（凍結は§9.808）: 書込を通すか・初期モードと切り替えられるモード・PC名とログインIDの選び方。消す前の backend/access_mode.py の答え |
| `access_master` | §9.787: アクセス権限マスタの一覧・書く操作の並びと、設備を消す前の件数。消す前の routes/masters/access.py・equipment.py の答え |
| `access_repo` | §9.715（凍結は§9.808）: アクセス権限マスタを読む側（列の足りない表も）。消す前の backend/repositories/master_repo.py の答え |
| `access_state` | §9.714（凍結は§9.808）: アクセスモードの答え方（起動時・切り替えの可否・応答）。消す前の backend/access_state.py の答え |
| `actuals` | §9.794: 測定実績の一覧の行（現場日・直・予定の実績で補う時刻・期間の絞り込み）・項目の値・候補と、ダッシュボードが数える写しの行（測定データ・作業予定）。消す前の backend/actuals.py と dashboard/sources.py の答え |
| `bladeset_read` | §9.779: 刃組の11表を読む側（1画面ぶん・各表の行・判定表・刃セット・色の盤と被り）。消す前の repositories/bladeset_repo.py の答え |
| `cleanup` | §9.789: 不要ファイルの掃除（種別ごとの見立て・消すとどれが消えるか・消せなかった物の1文）。消す前の backend/file_cleanup.py の答え（保留の2度数えと作業フォルダの説明の字だけは直した後の答え） |
| `dash_answer` | §9.797: パネルの答え（集計・設備の分け方・合わせた表・別のデータを合わせる・稼働のガント・いまの作業・ABC 分析）・列の札・設備の並びと木の9場面。消す前の backend/dashboard/answer.py・ops.py の答え |
| `dash_panel` | §9.795（凍結は§9.797）: ダッシュボードのパネル1枚の掃除。消す前の backend/dashboard/layout.py の答え |
| `dash_pivot` | §9.796（凍結は§9.797）: ピボット集計（段・値・期間・設備のまとめ）と設備グループの行の決まり。最後の場面は網 test_dashpivot が素朴な数え直しと合わせていた問い34個。消す前の backend/dashboard/pivot.py・equip_groups.py の答え |
| `dash_store` | §9.795: ダッシュボードの組み・セット・外した組み込みの置き場（作る・直す・消す・外す・並び・★標準・組み込みとの入れ替え・権限と版の断り）。消す前の backend/dashboard/store.py と layout.py の答え |
| `datasource` | §9.653（凍結は§9.827）: データソースマスタの行の読み方と、読み先。消す前の `db_access.py` の答え。§9.899 で「表示順が読めなければエラー」の行を直した |
| `date_shift` | §9.642（凍結は§9.794）: 代表時刻 → 太陽暦の日・現場歴の日・直。消す前の backend/actuals.py の答え |
| `datetext` | §9.628（凍結は§9.799）: 字で届く日時・並べ替えの鍵の読み方。消す前の backend/datetext.py の答え |
| `edit_levels` | §9.680（凍結は§9.808）: マスタ編集・表示列編集の段と、書込の通し方。消す前の backend/repositories/master_repo.py の答え |
| `filter_sql` | §9.591・§9.614（凍結は§9.799）: 一覧の絞り込みの条件を整えて WHERE にする。消す前の backend/filter_sql.py の答え |
| `finish_columns` | §9.605・§9.719（凍結は§9.798）: 完了突合が持ち帰る列・開始と完了の日時の読み方。消す前の backend/query_join.py の答え |
| `flags` | §9.634（凍結は§9.827）: 画面から来る「入／切」の読み方。消す前の `flags.py` の答え |
| `formula` | §9.628（凍結は§9.799）: 計算列の式。消す前の backend/dashboard/formula.py の答え（画面の式とは test_formulaparity が毎回突き合わせる） |
| `identity` | §9.716（凍結は§9.808）: 端末の名乗り（PC 名を決めて覚える・ログイン ID）の筋書き。消す前の backend/access_mode.py の答え |
| `join_master` | §9.786: クエリ結合マスタの一覧（本文ごと）と、保存する前の下見（一覧に列を足す・完了突合・いまの予定で試す）。消す前の routes/masters/joins.py・query_join.probe()・actual_match.trial() の答え |
| `join_write` | §9.804: クエリ結合マスタの保存・削除の並び（1手ごとの答えと残った行）と、起動のときの一度きりの引き継ぎ。消す前の master_repo.py の答え |
| `lf_model` | §9.708（凍結は§9.798）: 学習に使う実績の収集と、設備ごと・全設備まとめのモデル。消す前の backend/load_factor.py の答え |
| `line_ops` | §9.713（凍結は§9.799）: 予定を現場で動かせる端末か。消す前の master_repo.line_ops_decide の答え |
| `list_read` | §9.780: 一覧の見せ方とフィルタを読む GET 8本（本文ごと・表の用意と古い表の移し替えを含む）。消す前の routes/masters/columns.py・filters.py の答え |
| `load_factor` | §9.682・§9.696（凍結は§9.798）: 換算係数の推定（ビン・外れ値・当てはめ）と作業の見積。消す前の backend/load_factor.py の答え |
| `logs` | §9.648（凍結は§9.802）: ログの1件の畳み方・同じ内容のまとめ・末尾読み。消す前の routes/logs.py の答え |
| `logs_report` | §9.802: 起動の状況の文章・直近の起動の取り出し・失敗の前後の記録・消す（件・期間・全部）。消す前の routes/logs.py の答え（待機画面の一言だけは、画面が無いので先に外した）。§9.812 で文章の頭の「Python」を「アプリ」（exe の場所）に替え、「起動前確認」の1行を外した分だけ表も直した |
| `logs_routes` | §9.648: ログの閲覧の4つの GET（絞り込みの判定 matches・通しの route）。消す前の routes/logs.py の答え |
| `lot_equipment` | §9.711（凍結は§9.798）: ロットの設計設備が予定の設備と合っているか。消す前の backend/lot_equipment.py の答え |
| `lot_identity` | §9.656（凍結は§9.807）: ロットの見分け方の読み方（保存値の字・マスタの行）。消す前の backend/lot_identity.py の答え |
| `lot_key` | §9.656（凍結は§9.798）: 一覧の行からロットの鍵を作る（別名の列・書き方のゆれ・区別の列）。消す前の lot_identity.key_of の答え |
| `master` | §9.652（凍結は§9.827）: パス設定マスタの読み方と、マスタを写しで使うかの見立て。消す前の `path_config.py`・`master_share.py` の答え |
| `master_cycle` | §9.674: 共有マスタの書込サイクルの30場面（錠・取り込み・送り直し・押し出し・控え）。消す前の backend/master_share.py の答え |
| `master_guard` | §9.745（凍結は§9.808）: 書込の門の通し（切断・モード・マスタ編集の段）。消す前の backend/access_mode.py の答え |
| `master_lock` | §9.674: 共有マスタの錠の純粋な判定（期限・自分の錠か・取れるか・書く要求か）。消す前の backend/master_share.py の答え（「マスタを書くか」の問いは Python にも残るので test_mastershare が表に合わせる） |
| `master_read` | §9.782: 設備・ロール（一覧と Excel の書き出し）・選択肢の親子を読む GET 4本（本文・シートの XML・保存名）。消す前の routes/masters/equipment.py・roll.py・choice_link.py の答え |
| `master_sync` | §9.674: 共有マスタの取り込み・送り直しの判定（取り込むか・送り直すか控えか・改訂番号）。消す前の backend/master_share.py の答え |
| `match_io` | §9.709（凍結は§9.798）: 完了突合を実際のファイルの上で答える場面。消す前の backend/actual_match.py の答え |
| `measure_context` | §9.809: 測定画面を開くときの材料——品質情報の表・列の選び方と、設備の事実・使用回数。消す前の backend/routes/measurement.py・master_repo.py の答え |
| `mirror` | §9.649: 写しを読む側（台帳・理由の言葉・設定の読み方・元の鮮度）。消す前の backend/db_mirror.py の答え |
| `mirror_copy` | §9.650: 共有からの写し取り（元を見る・書き手の印・写す・検査・世代）の場面。消す前の backend/db_mirror.py の答え |
| `mirror_state` | §9.663: 写す係の結果の扱いと周回（状態・届かない回数・ログ・待ち）の場面。消す前の backend/db_mirror.py の答え |
| `mirror_targets` | §9.662: 写す対象の数え上げ。消す前の backend/db_mirror.py の答え |
| `num_expr` | §9.628（凍結は§9.799）: 値の計算（÷1000 など）。消す前の backend/dashboard/num_expr.py の答え |
| `operation_read` | §9.783: 操業データ（項目・選択肢・入力フォーム）と帳票ブロック（一覧・見本のロット）を読む GET 5本・見本の値。消す前の routes/masters/operation.py・report_block.py の答え |
| `path_config_write` | §9.805: パス設定とデータソースの保存・更新・無効の並び（1手ごとの答えと残った行）。消す前の routes/path_config.py の答え |
| `paths` | §9.647・§9.649（凍結は§9.827）: 置き場の答え（local.json・環境変数の展開・作業場所・ネットワークか）。消す前の `paths.py` の答え |
| `pattern_pick` | §9.710（凍結は§9.798）: 設備ごとのファイルの選び方。消す前の db_access.cfg_for の答え |
| `plan_estimate` | §9.706（凍結は§9.798）: 予定1本の見積をマスタ DB から引く。消す前の schedule_calc.resolve_estimate と load_factor.py の答え。§9.898 で「読めない分はエラー」の行を直した |
| `plan_read` | §9.707（凍結は§9.798）: 予定の展開を DB から読んだ材料で行う。消す前の schedule_calc._expand_plan_with の答え。§9.898 で「読めない分はエラー」の行を直した |
| `plan_response` | §9.712（凍結は§9.798）: 予定の応答の組み立て。消す前の backend/plan_response.py の答え |
| `presence` | §9.666（凍結は§9.788）: 端末キー・版の並べ方・運用中の最新版・配布の集計。消す前の backend/presence.py の答え |
| `presence_admin` | §9.788: 接続状況の画面の5本（一覧・配る版と違う端末の数・切断・取り消し・記録を消す）の答えと、残ったファイル。消す前の routes/presence.py の答え |
| `presence_files` | §9.667（凍結は§9.788）: 在席・接続の記録・切断の指示を読む側。消す前の backend/presence.py の答え |
| `presence_write` | §9.676: 在席の書く側の21場面（自分の在席・接続の記録・片付け・切断・記録を消す）。消す前の backend/presence.py の答え（時刻は UTC の固定値） |
| `query_join` | §9.658（凍結は§9.786）: クエリ結合の定義を読む・どれが効くか・行に当てる・まとめ。消す前の query_join.apply_joins()・definitions_for()・summarize() と master_repo.query_joins() の答え。§9.899 で「表示順が読めなければエラー」の行を直した |
| `records_place` | §9.811: 設備名 → 測定データを置くフォルダ名（使えない字・末尾の点・全角のゆれ）。消す前の db_access.records_dir_name の答え |
| `records_plan` | §9.718（凍結は§9.798）: 測定データを読む順序と合わせ方。消す前の backend/records_plan.py の答え |
| `records_read` | §9.790: 測定記録を読む口（一覧の見出し・全部・閲覧モード・1件・実績のある設備・ファイルごとの読み方）。消す前の routes/measurement.py と db_access の答え |
| `rne_extract` | §9.810: RNE 抽出の中間 CSV と symnavim.conf の読み方。消す前の backend/rne_extract.py の答え（場面の作り方は §9.810） |
| `role_checks` | §9.680・§9.681（凍結は§9.799）: 段の並び・与えてよい段か・表示列の編集の可否・区分を変えてよいか。消す前の master_repo.py の答え |
| `roles` | §9.668（凍結は§9.808）: 権限区分の上下・できること・効く行。消す前の backend/repositories/master_repo.py の答え |
| `rule_cells` | §9.588（凍結は§9.799）: 判定表の条件・列の整え方。消す前の backend/rule_cells.py の答え |
| `safe_regex` | §9.629（凍結は§9.799）: 照合が止まらなくなる正規表現の見分け。消す前の backend/safe_regex.py の答え |
| `schedule_actuals` | §9.685（凍結は§9.798）: 測定の記録の索引と予定の行への配り方。消す前の backend/schedule_calc.py の答え |
| `schedule_calendar` | §9.684（凍結は§9.798）: 作業カレンダーの時刻計算（稼働帯・勤務・繰り上げ・消費）。消す前の backend/schedule_calc.py の答え |
| `schedule_estimate` | §9.695（凍結は§9.798）: 予定1本の見積の解決。消す前の backend/schedule_calc.py の答え。§9.898 で「読めない分はエラー」の行を直した |
| `schedule_expand` | §9.694（凍結は§9.798）: 予定の展開の全体。消す前の backend/schedule_calc.py の答え。§9.848 で作業時間のそろわない記録の行の時刻の登録を17問直した |
| `schedule_lookback` | §9.691（凍結は§9.798）: さかのぼりの起点。消す前の backend/schedule_calc.py の答え |
| `schedule_lookup` | §9.703（凍結は§9.798）: 完了突合の1件ぶんの判定の流れ。消す前の backend/actual_match.py の答え |
| `schedule_placer` | §9.693（凍結は§9.798）: 予定を1本ずつ時刻へ置く段。消す前の backend/schedule_calc.py の答え |
| `schedule_plan` | §9.692（凍結は§9.798）: 予定の行へ実績と完了突合を当てる段。消す前の backend/schedule_calc.py の答え |
| `schedule_read` | §9.784: 換算係数（1件ごとの点・要約）・全設備の俯瞰・過去履歴を読む GET 3本（本文ごと）。消す前の routes/schedule.py・routes/schedule_history.py・schedule_history.py・load_factor.points() の答え |
| `schedule_repo` | §9.697〜§9.702（凍結は§9.798）: 予定・稼働カレンダー・設備停止の標準時間・勤務区分・標準時間・運用モード・係数の上書き・測定バックアップの読み方。消す前の schedule_repo.py・master_repo.py・db_access.py の答え |
| `schedule_revision` | §9.720（凍結は§9.791）: 写しの改訂番号の読み方（表・列が無い、空、小数、字）。消す前の schedule_sync.py の答え |
| `schedule_settle` | §9.688（凍結は§9.798）: 済んだ行の段（設備停止の始まり・終わり・時刻の手がかり）。消す前の backend/schedule_calc.py の答え。§9.848 で作業時間のそろわない記録の行の時刻の登録を5問直した |
| `schedule_snapshot` | §9.725（凍結は§9.791）: 共有の予定の写しを取り直すかの決め（使ってよいか・見張り1回ぶん）。消す前の backend/schedule_snapshot.py の答え |
| `schedule_source` | §9.704・§9.705（凍結は§9.798）: 仕掛・実績を鍵で引く側と、持ち帰る値。消す前の backend/actual_match.py の答え |
| `schedule_state` | §9.686（凍結は§9.798）: 予定の行の状態と時刻の読み書き。消す前の backend/schedule_calc.py の答え |
| `schedule_strict` | §9.689（凍結は§9.798）: 行の「開始」「終了」と厳密モードの開始の計画。消す前の backend/schedule_calc.py の答え |
| `schedule_unplanned` | §9.687（凍結は§9.798）: 計画外の実績と「完了にならない理由」。消す前の backend/schedule_calc.py の答え |
| `schedule_view` | §9.690（凍結は§9.798）: 予定の行を画面へ渡す形にする段。消す前の backend/schedule_calc.py の答え |
| `sort_order` | §9.187・§9.581（凍結は§9.799）: 数の読み方・塊・並べ替え・表示ルールの当たり。消す前の backend/sort_order.py の答え |
| `source_capability` | §9.805: データソース1件の「できること」（1つのファイル・設備ごとのファイル）。消す前の backend/source_capability.py の答え |
| `source_read` | §9.785: 品質データ分析・接続の診断・結合の下調べと引き直し（状態コードと本文）。消す前の routes/quality.py・routes/tables.py の答え |
| `stop_read` | §9.781: 設備停止・行表示・勤務体系・稼働カレンダーを読む GET 7本（本文ごと）。消す前の routes/schedule.py・masters/stop_detail.py の答え |
| `storage_calc` | §9.669（凍結は§9.805）: 置き場の純粋な判定（種類・絶対パスか・検め・同じ根）。消す前の backend/storage_layout.py の答え |
| `table_def` | §9.742（凍結は§9.799）: マスタ1表の作り方・足し方・読み書き。消す前の repositories/table_def.py の答え |
| `tabledata` | §9.655: 一覧の行を読む側の GET（/api/table/slicer）。消す前の routes/tables.py の答え |
| `tableget` | §9.659: 一覧の行を返す GET /api/table（引数・件数・ページ・並べ替えの失敗・色付け・列の絞り・結合・内訳・鮮度）。消す前の routes/tables.py の答え |
| `tables` | §9.654: 表の名前と列の名前の2つの GET（/api/tables・/api/table-columns）と、設備ごとのファイルの型の読み方。消す前の routes/tables.py・db_access.py の答え |
| `tablesort` | §9.659: 一覧の並び順と列ごとの並べ替え（2段引き）・表示ルールの読み出し。消す前の routes/tables.py の答え |
| `terminal_write` | §9.665: 端末の控えの書き込み4つの POST（記録を控える・消す・読む・設定を重ねる・名乗りの数え方・本文の読み方）。消す前の terminal_store.py・routes/terminal.py の答え（時刻は NOW で固定） |
| `textnorm` | §9.634（凍結は§9.827）: 設備名の書き方のそろえ方・探す字の畳み方。消す前の `textnorm.py` の答え |
| `xlsxexport` | §9.660: 一覧の Excel 出力 POST /api/table/export-xlsx（シートの XML・書式・保存名の見出し・zip の部品）。消す前の routes/tables.py と werkzeug の答え |
