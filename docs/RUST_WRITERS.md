# 書き手の対応表（Python → Rust の移行・自動で作る）

**手で書き換えない。** `python3 tests/lib/rust_progress.py --write` が `backend/` の SQL の字面から作る
（§9.633）。移す単位はこの表の「表ごとの書き手」で切る——**1つの事実の書き手は1言語**（`data.md`）。
網 `test_rustplan.py` が「今のコードと同じか」と「Rust が書き手の表を Python が書いていないか」を見る。

表 49・書く関数 146（表の名前が式で決まる所 21）

| 表 | 書く関数（モジュール:関数・文） |
| --- | --- |
| Web測定バックアップ | `backend.db_access:ensure_backup_table` CREATE<br>`backend.routes.measurement:backup` DELETE・INSERT<br>`backend.routes.measurement:backup_delete` DELETE |
| _更新情報 | `backend.rne_extract:write_sqlite` CREATE・INSERT |
| アクセス権限マスタ | `backend.repositories.master_repo:ensure_access_permission_table` CREATE<br>`backend.routes.masters.access:access_permission_master_delete` UPDATE<br>`backend.routes.masters.access:access_permission_master_register` INSERT・UPDATE<br>`backend.routes.masters.access:access_permission_master_update` UPDATE |
| オペレータ設備マスタ | `backend.repositories.master_repo:set_operator_equipment` DELETE・INSERT<br>`backend.routes.masters.equipment:equipment_master_delete` DELETE |
| クエリ結合マスタ | `backend.repositories.master_repo:ensure_query_join_table` CREATE<br>`backend.repositories.master_repo:query_join_delete` DELETE<br>`backend.repositories.master_repo:query_join_save` INSERT・UPDATE |
| ゴムリングマスタ | `backend.repositories.bladeset_repo:(モジュール)` TableDef |
| スケジュールメタ | `backend.schedule_sync:ensure_meta_table` CREATE・INSERT |
| スケジュール内容表示マスタ | `backend.repositories.master_repo:ensure_schedule_content_table` CREATE<br>`backend.repositories.master_repo:set_schedule_content_items` DELETE・INSERT |
| スケジュール列表示マスタ | `backend.repositories.master_repo:ensure_schedule_column_table` CREATE<br>`backend.repositories.master_repo:set_schedule_columns` DELETE・INSERT |
| スペーサーマスタ | `backend.repositories.bladeset_repo:(モジュール)` TableDef |
| ソートプリセットマスタ | `backend.repositories.master_repo:ensure_sort_preset_table` CREATE<br>`backend.routes.masters.filters:sort_preset_delete` UPDATE<br>`backend.routes.masters.filters:sort_preset_register` INSERT・UPDATE<br>`backend.routes.masters.filters:sort_preset_use` UPDATE |
| ダッシュボードマスタ | `backend.repositories.dashboard_repo:(モジュール)` TableDef |
| データソースマスタ | `backend.db_access:ensure_data_source_table` CREATE・UPDATE<br>`backend.db_access:register_actual_folder` INSERT<br>`backend.db_access:seed_data_sources` INSERT<br>`backend.demo_seed:seed_master` UPDATE<br>`backend.lot_identity:write` UPDATE<br>`backend.routes.path_config:data_source_master_delete` UPDATE<br>`backend.routes.path_config:data_source_master_save` INSERT・UPDATE<br>`backend.routes.path_config:data_source_master_update` UPDATE |
| パス設定マスタ | `backend.db_access:ensure_path_config_table` CREATE<br>`backend.db_access:set_path_config` DELETE・INSERT・UPDATE |
| フィルタプリセットマスタ | `backend.repositories.master_repo:_migrate_groups_to_combos` INSERT<br>`backend.repositories.master_repo:ensure_filter_preset_table` CREATE<br>`backend.routes.masters.filters:filter_preset_combo` INSERT・UPDATE<br>`backend.routes.masters.filters:filter_preset_delete` UPDATE<br>`backend.routes.masters.filters:filter_preset_owner` UPDATE<br>`backend.routes.masters.filters:filter_preset_register` INSERT・UPDATE<br>`backend.routes.masters.filters:filter_preset_update` UPDATE<br>`backend.routes.masters.filters:filter_preset_use` UPDATE |
| フィルタ個人設定マスタ | `backend.repositories.master_repo:ensure_filter_personal_table` CREATE<br>`backend.repositories.master_repo:filter_personal_set` DELETE・INSERT・UPDATE |
| フィンガーマスタ | `backend.repositories.bladeset_repo:(モジュール)` TableDef |
| ロールマスタ | `backend.repositories.roll_repo:(モジュール)` TableDef<br>`backend.repositories.roll_repo:_delete_ids` DELETE<br>`backend.repositories.roll_repo:migrate_single_equipment` INSERT・UPDATE<br>`backend.repositories.roll_repo:roll_delete` DELETE |
| 一覧表示設定マスタ | `backend.repositories.master_repo:ensure_list_view_table` CREATE<br>`backend.repositories.master_repo:set_list_view_settings` INSERT・UPDATE |
| 保持方式マスタ | `backend.repositories.bladeset_repo:(モジュール)` TableDef |
| 刃セットマスタ | `backend.repositories.bladeset_repo:(モジュール)` TableDef |
| 刃マスタ | `backend.repositories.bladeset_repo:(モジュール)` TableDef |
| 刃組基準値マスタ | `backend.repositories.bladeset_repo:(モジュール)` TableDef |
| 刃組履歴マスタ | `backend.repositories.bladeset_repo:(モジュール)` TableDef |
| 刃選択マスタ | `backend.repositories.bladeset_repo:(モジュール)` TableDef |
| 列プリセットマスタ | `backend.repositories.master_repo:delete_column_preset` DELETE<br>`backend.repositories.master_repo:ensure_column_preset_table` CREATE<br>`backend.repositories.master_repo:save_column_preset` INSERT・UPDATE<br>`backend.routes.masters.columns:column_preset_master_update` UPDATE |
| 列レイアウトマスタ | `backend.repositories.master_repo:column_layout_scope_set` INSERT<br>`backend.repositories.master_repo:ensure_column_layout_table` CREATE・UPDATE<br>`backend.repositories.master_repo:set_column_layout` DELETE<br>`backend.repositories.master_repo:set_column_layout.write` INSERT |
| 列レイアウト個人設定マスタ | `backend.repositories.master_repo:column_layout_scope_set` INSERT・UPDATE<br>`backend.repositories.master_repo:ensure_column_layout_scope_table` CREATE |
| 勤務体系マスタ | `backend.repositories.schedule_repo:_migrate_shift_pattern_equipment` UPDATE<br>`backend.repositories.schedule_repo:ensure_shift_pattern_tables` CREATE<br>`backend.repositories.schedule_repo:shift_pattern_delete` UPDATE<br>`backend.repositories.schedule_repo:shift_pattern_upsert` INSERT・UPDATE |
| 勤務体系設備マスタ | `backend.repositories.schedule_repo:_migrate_shift_pattern_equipment` INSERT<br>`backend.repositories.schedule_repo:ensure_shift_pattern_tables` CREATE<br>`backend.repositories.schedule_repo:set_shift_pattern_equipment` DELETE・INSERT<br>`backend.repositories.schedule_repo:shift_pattern_delete` DELETE |
| 勤務区分マスタ | `backend.repositories.schedule_repo:ensure_shift_pattern_tables` CREATE<br>`backend.repositories.schedule_repo:shift_segment_sync` DELETE・INSERT |
| 台車マスタ | `backend.repositories.bladeset_repo:(モジュール)` TableDef |
| 帳票ブロックマスタ | `backend.repositories.report_block_repo:(モジュール)` TableDef<br>`backend.repositories.report_block_repo:_ensure_columns` UPDATE<br>`backend.repositories.report_block_repo:_seed_builtins` INSERT・UPDATE<br>`backend.repositories.report_block_repo:block_delete` DELETE<br>`backend.repositories.report_block_repo:seed_default_cells` UPDATE |
| 操業データ選択肢マスタ | `backend.repositories.operation_repo:(モジュール)` TableDef<br>`backend.repositories.operation_repo:_seed_choices` INSERT<br>`backend.repositories.operation_repo:choice_delete` DELETE<br>`backend.repositories.operation_repo:choice_delete_group` DELETE<br>`backend.repositories.operation_repo:choice_rename_group` DELETE・UPDATE<br>`backend.repositories.operation_repo:choice_reorder` UPDATE<br>`backend.repositories.operation_repo:choice_used_bump` UPDATE |
| 操業データ項目マスタ | `backend.repositories.operation_repo:(モジュール)` TableDef<br>`backend.repositories.operation_repo:_ensure_item_columns` UPDATE<br>`backend.repositories.operation_repo:_override_write` UPDATE<br>`backend.repositories.operation_repo:_seed_builtins` INSERT・UPDATE<br>`backend.repositories.operation_repo:_seed_items` INSERT<br>`backend.repositories.operation_repo:choice_rename_group` UPDATE<br>`backend.repositories.operation_repo:group_flags_save` UPDATE<br>`backend.repositories.operation_repo:item_delete` DELETE<br>`backend.repositories.operation_repo:item_layout_save` UPDATE<br>`backend.repositories.operation_repo:migrate_legacy_choice_masters` UPDATE<br>`backend.repositories.operation_repo:record_layout_save` UPDATE<br>`backend.repositories.operation_repo:revise_seeds` UPDATE<br>`backend.repositories.operation_repo:seed_mother_builtins` INSERT<br>`backend.repositories.operation_repo:seed_quality_note` INSERT |
| 条設計マスタ | `backend.repositories.bladeset_repo:(モジュール)` TableDef |
| 稼働カレンダーマスタ | `backend.repositories.schedule_repo:calendar_sync` DELETE・INSERT<br>`backend.repositories.schedule_repo:ensure_calendar_table` CREATE |
| 行表示マスタ | `backend.repositories.schedule_repo:ensure_row_style_table` CREATE<br>`backend.repositories.schedule_repo:row_style_delete` DELETE<br>`backend.repositories.schedule_repo:row_style_upsert` INSERT・UPDATE |
| 表示ルールマスタ | `backend.repositories.master_repo:delete_display_rule` DELETE<br>`backend.repositories.master_repo:ensure_display_rule_table` CREATE<br>`backend.repositories.master_repo:set_display_rule` DELETE・INSERT |
| 設備グループマスタ | `backend.repositories.dashboard_repo:(モジュール)` TableDef |
| 設備マスタ | `backend.demo_seed:seed_master` INSERT<br>`backend.repositories.master_repo:ensure_equipment_master_table` CREATE<br>`backend.routes.masters.equipment:_insert_equipment` INSERT<br>`backend.routes.masters.equipment:equipment_master_delete` UPDATE<br>`backend.routes.masters.equipment:equipment_master_register` UPDATE<br>`backend.routes.masters.equipment:equipment_master_update` UPDATE |
| 設備停止サブカテゴリマスタ | `backend.repositories.schedule_repo:_stop_sub_set_default` UPDATE<br>`backend.repositories.schedule_repo:ensure_stop_sub_table` CREATE・UPDATE<br>`backend.repositories.schedule_repo:stop_sub_delete` UPDATE<br>`backend.repositories.schedule_repo:stop_sub_upsert` INSERT・UPDATE |
| 設備停止マスタ | `backend.repositories.schedule_repo:ensure_stop_reason_table` CREATE<br>`backend.repositories.schedule_repo:stop_reason_delete` UPDATE<br>`backend.repositories.schedule_repo:stop_reason_upsert` INSERT・UPDATE |
| 設備停止分類マスタ | `backend.repositories.schedule_repo:_seed_stop_categories` INSERT<br>`backend.repositories.schedule_repo:ensure_stop_category_table` CREATE<br>`backend.repositories.schedule_repo:stop_category_delete` UPDATE<br>`backend.repositories.schedule_repo:stop_category_upsert` INSERT・UPDATE |
| 設備停止挿入条件マスタ | `backend.repositories.stop_rule_repo:ensure_table` CREATE<br>`backend.repositories.stop_rule_repo:rules_replace` DELETE・INSERT<br>`backend.repositories.stop_rule_repo:rules_reset` DELETE |
| 設備停止時間マスタ | `backend.repositories.schedule_repo:ensure_stop_minutes_table` CREATE・INSERT<br>`backend.repositories.schedule_repo:stop_minutes_delete` UPDATE<br>`backend.repositories.schedule_repo:stop_minutes_upsert` INSERT・UPDATE |
| 負荷率上書きマスタ | `backend.repositories.schedule_repo:ensure_load_factor_override_table` CREATE<br>`backend.repositories.schedule_repo:load_factor_override_delete` UPDATE<br>`backend.repositories.schedule_repo:load_factor_override_upsert` INSERT・UPDATE |
| 選択履歴マスタ | `backend.repositories.master_repo:choice_usage_bump` INSERT・UPDATE<br>`backend.repositories.master_repo:ensure_choice_usage_table` CREATE |
| 選択肢リンクマスタ | `backend.repositories.operation_repo:choice_link_delete` DELETE<br>`backend.repositories.operation_repo:choice_link_upsert` INSERT・UPDATE<br>`backend.repositories.operation_repo:ensure_choice_link_table` CREATE |
| (式で決まる) | `backend.dashboard.sources:_write` CREATE・INSERT<br>`backend.demo_seed:_make` INSERT<br>`backend.repositories.bladeset_repo:_delete` DELETE<br>`backend.repositories.bladeset_repo:blade_set_reset` DELETE<br>`backend.repositories.bladeset_repo:hold_replace` DELETE<br>`backend.repositories.bladeset_repo:hold_reset` DELETE<br>`backend.repositories.bladeset_repo:pick_reset` DELETE<br>`backend.repositories.dashboard_repo:delete` DELETE<br>`backend.repositories.master_repo:rename_equipment_references` DELETE・UPDATE<br>`backend.repositories.master_repo:write_equipment_run_mode` UPDATE<br>`backend.repositories.operation_repo:item_rename_references` UPDATE<br>`backend.repositories.schedule_repo:migrate_config_masters_from_shared` INSERT<br>`backend.repositories.table_def:TableDef.create_sql` CREATE<br>`backend.repositories.table_def:TableDef.insert` INSERT<br>`backend.repositories.table_def:TableDef.update` UPDATE<br>`backend.rne_extract:write_sqlite` CREATE・INSERT<br>`backend.routes.master_tables:master_table_delete` DELETE<br>`backend.routes.master_tables:master_table_drop` DROP<br>`backend.routes.master_tables:master_table_insert` INSERT<br>`backend.routes.master_tables:master_table_update` UPDATE<br>`backend.sqlite_io:add_missing_columns` ALTER |
