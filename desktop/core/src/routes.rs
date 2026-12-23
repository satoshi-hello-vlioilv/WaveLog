//! ルートの表——どのルートを Rust が答えるか（§9.633）。**答えはこの表の1箇所**。
//!
//! - [`Mode::Serve`]  … Rust が答える。Python の側の同じルートは消してある（`tests/test_rustplan.py` が見張る）
//! - [`Mode::Shadow`] … Python が答え、Rust も答えて違いを記録する（切り替える前の確かめ）。**読むだけのルート**に限る
//!   （書くルートを2回走らせると2回書く。書くルートは一時の置き場で両方に流して DB の指紋を比べる・計画 §3.3）
//!
//! 道の `{名前}` は「1つの区切りなら何でも」（Flask の `<int:id>` 等に当たる）。

use crate::{error_reply, Ask, Reply};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Serve,
    Shadow,
}

impl Mode {
    pub fn word(self) -> &'static str {
        match self {
            Mode::Serve => "serve",
            Mode::Shadow => "shadow",
        }
    }
}

pub type Handler = fn(&Ask) -> Reply;

pub struct Route {
    pub method: &'static str,
    pub path: &'static str,
    pub mode: Mode,
    pub handler: Handler,
}

/// 本番の表。移したら1行足し、Python の側の同じルートを消す（§9.633）。
pub static ROUTES: &[Route] = &[
    // 中身（Python）から Rust を呼べるかの確かめ（§9.661）
    Route { method: "GET", path: "/__core/ping", mode: Mode::Serve, handler: crate::ping },
    // P1d（§9.644）: 連結した CSS。並びは templates/bundle.list の1箇所
    Route { method: "GET", path: "/css/boot.css", mode: Mode::Serve, handler: crate::bundle::boot_css },
    Route { method: "GET", path: "/css/app.css", mode: Mode::Serve, handler: crate::bundle::app_css },
    // 画面の本体（templates/index.html を minijinja で描く・§9.644）
    Route { method: "GET", path: "/", mode: Mode::Serve, handler: crate::index::home },
    // 更新履歴（本文は backend/changelog.json・版は changelog_data.py の APP_VERSION・§9.644）
    Route { method: "GET", path: "/api/changelog", mode: Mode::Serve, handler: crate::changelog::changelog },
    // デスクトップの起動アイコン（§9.801）。判断は app_shortcut.rs・絵は app_icon.rs・.lnk を作るのは lnk.rs
    Route { method: "GET", path: "/api/app/shortcut", mode: Mode::Serve, handler: crate::app_shortcut::status_get },
    Route { method: "POST", path: "/api/app/shortcut", mode: Mode::Serve, handler: crate::app_shortcut::create_post },
    Route { method: "POST", path: "/api/app/shortcut/decline", mode: Mode::Serve, handler: crate::app_shortcut::decline_post },
    Route { method: "GET", path: "/api/app/icon.png", mode: Mode::Serve, handler: crate::app_shortcut::icon_get },
    // アプリの更新（§9.800）。版を置く・配る・消すのは app_update.rs の1か所。beat はハートビートを受ける Python が聞く
    Route { method: "GET", path: "/api/app/update", mode: Mode::Serve, handler: crate::app_update_http::status_get },
    Route { method: "GET", path: "/api/app/update/progress", mode: Mode::Serve, handler: crate::app_update_http::progress_get },
    Route { method: "POST", path: "/api/app/update/publish", mode: Mode::Serve, handler: crate::app_update_http::publish_post },
    Route { method: "POST", path: "/api/app/update/release", mode: Mode::Serve, handler: crate::app_update_http::release_post },
    Route { method: "POST", path: "/api/app/update/recommend", mode: Mode::Serve, handler: crate::app_update_http::recommend_post },
    Route { method: "POST", path: "/api/app/update/delete", mode: Mode::Serve, handler: crate::app_update_http::delete_post },
    Route { method: "GET", path: "/__core/app-update/beat", mode: Mode::Serve, handler: crate::app_update_http::beat_get },
    // ログの閲覧（読む4つ。書き換えと起動の状況は Python のまま・§9.648）
    Route { method: "GET", path: "/api/logs", mode: Mode::Serve, handler: crate::logs::read_get },
    Route { method: "GET", path: "/api/logs/files", mode: Mode::Serve, handler: crate::logs::files_get },
    Route { method: "GET", path: "/api/logs/problems", mode: Mode::Serve, handler: crate::logs::problems_get },
    Route { method: "GET", path: "/api/logs/download", mode: Mode::Serve, handler: crate::logs::download_get },
    Route { method: "POST", path: "/api/logs/rotate", mode: Mode::Serve, handler: crate::logs::rotate_post },
    Route { method: "POST", path: "/api/logs/clear", mode: Mode::Serve, handler: crate::logs::clear_post },
    Route { method: "POST", path: "/api/logs/delete-lines", mode: Mode::Serve, handler: crate::logs::delete_lines_post },
    Route { method: "POST", path: "/api/logs/delete-old", mode: Mode::Serve, handler: crate::logs::delete_old_post },
    Route { method: "GET", path: "/api/build", mode: Mode::Serve, handler: crate::build_info::build_get },
    Route { method: "GET", path: "/api/whoami", mode: Mode::Serve, handler: crate::build_info::whoami_get },
    Route { method: "GET", path: "/api/demo", mode: Mode::Serve, handler: crate::demo_seed::state_get },
    Route { method: "POST", path: "/api/demo", mode: Mode::Serve, handler: crate::demo_seed::set_post },
    Route { method: "GET", path: "/api/boot-report", mode: Mode::Serve, handler: crate::boot_report::report_get },
    Route { method: "GET", path: "/api/feedback/context", mode: Mode::Serve, handler: crate::boot_report::context_get },
    Route { method: "POST", path: "/__core/python/about", mode: Mode::Serve, handler: crate::boot_report::python_post },
    // 端末の控え（読む3つ＝§9.646・書く4つ＝§9.665。書き手は terminal.rs の1か所）
    Route { method: "GET", path: "/api/terminal/records", mode: Mode::Serve, handler: crate::terminal::records_index },
    Route { method: "GET", path: "/api/terminal/settings", mode: Mode::Serve, handler: crate::terminal::settings_get },
    Route { method: "GET", path: "/api/terminal/status", mode: Mode::Serve, handler: crate::terminal::status_get },
    Route { method: "POST", path: "/api/terminal/records/get", mode: Mode::Serve, handler: crate::terminal::records_get },
    Route { method: "POST", path: "/api/terminal/records/put", mode: Mode::Serve, handler: crate::terminal::records_put },
    Route { method: "POST", path: "/api/terminal/records/delete", mode: Mode::Serve, handler: crate::terminal::records_delete },
    Route { method: "POST", path: "/api/terminal/settings", mode: Mode::Serve, handler: crate::terminal::settings_put },
    Route { method: "POST", path: "/api/choice-link-master", mode: Mode::Serve, handler: crate::choice_link::register_post },
    Route { method: "POST", path: "/api/choice-link-master/update", mode: Mode::Serve, handler: crate::choice_link::update_post },
    Route { method: "POST", path: "/api/choice-link-master/delete", mode: Mode::Serve, handler: crate::choice_link::delete_post },
    Route { method: "POST", path: "/api/measurement/choice-usage", mode: Mode::Serve, handler: crate::choice_usage::post },
    Route { method: "GET", path: "/api/schedule/calendar", mode: Mode::Serve, handler: crate::stop_read::get },
    Route { method: "GET", path: "/api/schedule/stop-category-master", mode: Mode::Serve, handler: crate::stop_read::get },
    Route { method: "GET", path: "/api/schedule/stop-reason-master", mode: Mode::Serve, handler: crate::stop_read::get },
    Route { method: "GET", path: "/api/schedule/stop-sub-master", mode: Mode::Serve, handler: crate::stop_read::get },
    Route { method: "GET", path: "/api/schedule/stop-minutes-master", mode: Mode::Serve, handler: crate::stop_read::get },
    Route { method: "GET", path: "/api/schedule/row-style-master", mode: Mode::Serve, handler: crate::stop_read::get },
    Route { method: "GET", path: "/api/schedule/shift-pattern-master", mode: Mode::Serve, handler: crate::stop_read::get },
    Route { method: "POST", path: "/api/schedule/row-style-master", mode: Mode::Serve, handler: crate::row_style::register_post },
    Route { method: "POST", path: "/api/schedule/row-style-master/update", mode: Mode::Serve, handler: crate::row_style::update_post },
    Route { method: "POST", path: "/api/schedule/row-style-master/delete", mode: Mode::Serve, handler: crate::row_style::delete_post },
    Route { method: "POST", path: "/api/schedule/stop-minutes-master", mode: Mode::Serve, handler: crate::stop_minutes::register_post },
    Route {
        method: "POST",
        path: "/api/schedule/stop-minutes-master/update",
        mode: Mode::Serve,
        handler: crate::stop_minutes::update_post,
    },
    Route {
        method: "POST",
        path: "/api/schedule/stop-minutes-master/delete",
        mode: Mode::Serve,
        handler: crate::stop_minutes::delete_post,
    },
    Route {
        method: "POST",
        path: "/api/schedule/stop-category-master",
        mode: Mode::Serve,
        handler: crate::stop_master::category_register_post,
    },
    Route {
        method: "POST",
        path: "/api/schedule/stop-category-master/update",
        mode: Mode::Serve,
        handler: crate::stop_master::category_update_post,
    },
    Route {
        method: "POST",
        path: "/api/schedule/stop-category-master/delete",
        mode: Mode::Serve,
        handler: crate::stop_master::category_delete_post,
    },
    Route {
        method: "POST",
        path: "/api/schedule/stop-reason-master",
        mode: Mode::Serve,
        handler: crate::stop_master::reason_register_post,
    },
    Route {
        method: "POST",
        path: "/api/schedule/stop-reason-master/update",
        mode: Mode::Serve,
        handler: crate::stop_master::reason_update_post,
    },
    Route {
        method: "POST",
        path: "/api/schedule/stop-reason-master/delete",
        mode: Mode::Serve,
        handler: crate::stop_master::reason_delete_post,
    },
    Route {
        method: "POST",
        path: "/api/schedule/stop-reason-master/duplicate",
        mode: Mode::Serve,
        handler: crate::stop_master::reason_duplicate_post,
    },
    Route { method: "POST", path: "/api/schedule/stop-sub-master", mode: Mode::Serve, handler: crate::stop_master::sub_register_post },
    Route { method: "POST", path: "/api/schedule/stop-sub-master/update", mode: Mode::Serve, handler: crate::stop_master::sub_update_post },
    Route { method: "POST", path: "/api/schedule/stop-sub-master/delete", mode: Mode::Serve, handler: crate::stop_master::sub_delete_post },
    Route { method: "POST", path: "/api/schedule/stop-rule", mode: Mode::Serve, handler: crate::stop_rules::save_post },
    Route { method: "POST", path: "/__core/config/prepare", mode: Mode::Serve, handler: crate::config_master::prepare_post },
    Route { method: "POST", path: "/api/report-block-master", mode: Mode::Serve, handler: crate::report_block::register_post },
    Route { method: "POST", path: "/api/report-block-master/update", mode: Mode::Serve, handler: crate::report_block::update_post },
    Route { method: "POST", path: "/api/report-block-master/delete", mode: Mode::Serve, handler: crate::report_block::delete_post },
    // テーブル生データ（専用画面の無いマスタ・§9.778）。catalog は表の名前より先に置く
    Route { method: "GET", path: "/api/master-table/catalog", mode: Mode::Serve, handler: crate::master_tables::catalog_get },
    Route { method: "GET", path: "/api/master-table/{table}", mode: Mode::Serve, handler: crate::master_tables::rows_get },
    Route { method: "POST", path: "/api/master-table/{table}", mode: Mode::Serve, handler: crate::master_tables::insert_post },
    Route { method: "POST", path: "/api/master-table/{table}/update", mode: Mode::Serve, handler: crate::master_tables::update_post },
    Route { method: "POST", path: "/api/master-table/{table}/drop", mode: Mode::Serve, handler: crate::master_tables::drop_post },
    Route { method: "POST", path: "/api/master-table/{table}/delete", mode: Mode::Serve, handler: crate::master_tables::delete_post },
    Route { method: "GET", path: "/api/operation-item-master", mode: Mode::Serve, handler: crate::operation_read::item_list_get },
    Route { method: "GET", path: "/api/operation-choice-master", mode: Mode::Serve, handler: crate::operation_read::choice_list_get },
    Route { method: "GET", path: "/api/operation-form", mode: Mode::Serve, handler: crate::operation_read::form_get },
    Route { method: "GET", path: "/api/report-block-master", mode: Mode::Serve, handler: crate::report_block_read::list_get },
    Route {
        method: "GET",
        path: "/api/report-block-master/sample-record",
        mode: Mode::Serve,
        handler: crate::report_block_read::sample_record_get,
    },
    Route { method: "GET", path: "/api/equipment-master", mode: Mode::Serve, handler: crate::equipment_master::list_get },
    Route { method: "GET", path: "/api/choice-link-master", mode: Mode::Serve, handler: crate::choice_link::list_get },
    Route { method: "GET", path: "/api/roll-master", mode: Mode::Serve, handler: crate::roll::list_get },
    Route { method: "GET", path: "/api/roll-master/export", mode: Mode::Serve, handler: crate::roll::export_get },
    Route { method: "POST", path: "/api/equipment-master", mode: Mode::Serve, handler: crate::equipment_master::register_post },
    Route { method: "POST", path: "/api/equipment-master/update", mode: Mode::Serve, handler: crate::equipment_master::update_post },
    Route { method: "POST", path: "/api/equipment-master/delete", mode: Mode::Serve, handler: crate::equipment_master::delete_post },
    // アクセス権限マスタ（§9.787）
    // 接続状況の画面（§9.788）
    // 測定記録を読む（§9.790）
    Route { method: "GET", path: "/api/measurement/backup/summary", mode: Mode::Serve, handler: crate::records_read::summary_get },
    Route { method: "GET", path: "/api/measurement/backup/get", mode: Mode::Serve, handler: crate::records_read::one_get },
    Route { method: "GET", path: "/api/measurement/backup/list", mode: Mode::Serve, handler: crate::records_read::list_get },
    Route { method: "GET", path: "/api/measurement/backup/list-view", mode: Mode::Serve, handler: crate::records_read::list_view_get },
    Route { method: "GET", path: "/api/measurement/actuals", mode: Mode::Serve, handler: crate::actuals_read::actuals_get },
    Route { method: "GET", path: "/api/measurement/actuals/equipments", mode: Mode::Serve, handler: crate::records_read::equipments_get },
    Route { method: "POST", path: "/api/measurement/records/recopy", mode: Mode::Serve, handler: crate::records_read::recopy_post },
    Route { method: "POST", path: "/api/measurement/record-dates", mode: Mode::Serve, handler: crate::records_read::dates_post },
    // 不要ファイルの掃除（§9.789）
    Route { method: "GET", path: "/api/cleanup", mode: Mode::Serve, handler: crate::cleanup::survey_get },
    Route { method: "POST", path: "/api/cleanup/run", mode: Mode::Serve, handler: crate::cleanup::run_post },
    Route { method: "GET", path: "/api/presence", mode: Mode::Serve, handler: crate::presence_admin::list_get },
    Route { method: "GET", path: "/api/presence/release-spread", mode: Mode::Serve, handler: crate::presence_admin::spread_get },
    Route { method: "POST", path: "/api/presence/disconnect", mode: Mode::Serve, handler: crate::presence_admin::disconnect_post },
    Route { method: "POST", path: "/api/presence/allow", mode: Mode::Serve, handler: crate::presence_admin::allow_post },
    Route { method: "POST", path: "/api/presence/forget", mode: Mode::Serve, handler: crate::presence_admin::forget_post },
    Route { method: "GET", path: "/api/access-permission-master", mode: Mode::Serve, handler: crate::access_master::list_get },
    Route { method: "POST", path: "/api/access-permission-master", mode: Mode::Serve, handler: crate::access_master::register_post },
    Route { method: "POST", path: "/api/access-permission-master/update", mode: Mode::Serve, handler: crate::access_master::update_post },
    Route { method: "POST", path: "/api/access-permission-master/delete", mode: Mode::Serve, handler: crate::access_master::delete_post },
    Route { method: "GET", path: "/api/bladeset/context", mode: Mode::Serve, handler: crate::bladeset_read::context_get },
    Route { method: "GET", path: "/api/bladeset-standard-master", mode: Mode::Serve, handler: crate::bladeset_read::standard_list_get },
    Route { method: "GET", path: "/api/bladeset/strip-design", mode: Mode::Serve, handler: crate::bladeset_read::design_get },
    Route { method: "GET", path: "/api/bladeset/blade-pick", mode: Mode::Serve, handler: crate::bladeset_read::blade_pick_get },
    Route { method: "GET", path: "/api/bladeset/blade-sets", mode: Mode::Serve, handler: crate::bladeset_read::blade_sets_get },
    Route { method: "GET", path: "/api/bladeset/hold-pick", mode: Mode::Serve, handler: crate::bladeset_read::hold_pick_get },
    Route { method: "GET", path: "/api/bladeset/history", mode: Mode::Serve, handler: crate::bladeset_read::history_get },
    Route { method: "GET", path: "/api/bladeset/carriage-state", mode: Mode::Serve, handler: crate::bladeset_read::carriage_state_get },
    Route { method: "GET", path: "/api/bladeset-blade-master", mode: Mode::Serve, handler: crate::bladeset_read::blade_list_get },
    Route { method: "GET", path: "/api/bladeset-spacer-master", mode: Mode::Serve, handler: crate::bladeset_read::spacer_list_get },
    Route { method: "GET", path: "/api/bladeset-ring-master", mode: Mode::Serve, handler: crate::bladeset_read::ring_list_get },
    Route { method: "GET", path: "/api/bladeset/ring-colors", mode: Mode::Serve, handler: crate::bladeset_read::ring_colors_get },
    Route { method: "GET", path: "/api/bladeset-finger-master", mode: Mode::Serve, handler: crate::bladeset_read::finger_list_get },
    Route {
        method: "POST",
        path: "/api/bladeset/ring-colors/check",
        mode: Mode::Serve,
        handler: crate::bladeset_read::ring_color_check_post,
    },
    Route { method: "POST", path: "/api/bladeset/strip-design", mode: Mode::Serve, handler: crate::bladeset_log::design_save_post },
    Route {
        method: "POST",
        path: "/api/bladeset/strip-design/delete",
        mode: Mode::Serve,
        handler: crate::bladeset_log::design_delete_post,
    },
    Route { method: "POST", path: "/api/bladeset/history", mode: Mode::Serve, handler: crate::bladeset_log::history_add_post },
    Route { method: "POST", path: "/api/bladeset/history/delete", mode: Mode::Serve, handler: crate::bladeset_log::history_delete_post },
    Route { method: "POST", path: "/api/bladeset-blade-master", mode: Mode::Serve, handler: crate::bladeset_parts::blade_register_post },
    Route {
        method: "POST",
        path: "/api/bladeset-blade-master/update",
        mode: Mode::Serve,
        handler: crate::bladeset_parts::blade_update_post,
    },
    Route {
        method: "POST",
        path: "/api/bladeset-blade-master/delete",
        mode: Mode::Serve,
        handler: crate::bladeset_parts::blade_delete_post,
    },
    Route { method: "POST", path: "/api/bladeset-spacer-master", mode: Mode::Serve, handler: crate::bladeset_parts::spacer_register_post },
    Route {
        method: "POST",
        path: "/api/bladeset-spacer-master/update",
        mode: Mode::Serve,
        handler: crate::bladeset_parts::spacer_update_post,
    },
    Route {
        method: "POST",
        path: "/api/bladeset-spacer-master/delete",
        mode: Mode::Serve,
        handler: crate::bladeset_parts::spacer_delete_post,
    },
    Route { method: "POST", path: "/api/bladeset-ring-master", mode: Mode::Serve, handler: crate::bladeset_parts::ring_register_post },
    Route { method: "POST", path: "/api/bladeset-ring-master/update", mode: Mode::Serve, handler: crate::bladeset_parts::ring_update_post },
    Route { method: "POST", path: "/api/bladeset-ring-master/delete", mode: Mode::Serve, handler: crate::bladeset_parts::ring_delete_post },
    Route { method: "POST", path: "/api/bladeset-finger-master", mode: Mode::Serve, handler: crate::bladeset_parts::finger_register_post },
    Route {
        method: "POST",
        path: "/api/bladeset-finger-master/update",
        mode: Mode::Serve,
        handler: crate::bladeset_parts::finger_update_post,
    },
    Route {
        method: "POST",
        path: "/api/bladeset-finger-master/delete",
        mode: Mode::Serve,
        handler: crate::bladeset_parts::finger_delete_post,
    },
    Route { method: "POST", path: "/api/bladeset/ring-colors", mode: Mode::Serve, handler: crate::bladeset_parts::ring_color_post },
    Route { method: "POST", path: "/api/bladeset/blade-sets", mode: Mode::Serve, handler: crate::bladeset_parts::blade_sets_post },
    Route { method: "POST", path: "/api/bladeset/seed", mode: Mode::Serve, handler: crate::bladeset_parts::seed_post },
    Route {
        method: "POST",
        path: "/api/bladeset-standard-master",
        mode: Mode::Serve,
        handler: crate::bladeset_rules::standard_register_post,
    },
    Route {
        method: "POST",
        path: "/api/bladeset-standard-master/update",
        mode: Mode::Serve,
        handler: crate::bladeset_rules::standard_update_post,
    },
    Route {
        method: "POST",
        path: "/api/bladeset-standard-master/delete",
        mode: Mode::Serve,
        handler: crate::bladeset_rules::standard_delete_post,
    },
    Route { method: "POST", path: "/api/bladeset/blade-pick", mode: Mode::Serve, handler: crate::bladeset_rules::pick_save_post },
    Route { method: "POST", path: "/api/bladeset/hold-pick", mode: Mode::Serve, handler: crate::bladeset_rules::hold_save_post },
    Route { method: "POST", path: "/api/operation-choice-master", mode: Mode::Serve, handler: crate::operation_choice::register_post },
    Route { method: "POST", path: "/api/operation-choice-master/update", mode: Mode::Serve, handler: crate::operation_choice::update_post },
    Route {
        method: "POST",
        path: "/api/operation-choice-master/rename-group",
        mode: Mode::Serve,
        handler: crate::operation_choice::rename_group_post,
    },
    Route {
        method: "POST",
        path: "/api/operation-choice-master/delete-group",
        mode: Mode::Serve,
        handler: crate::operation_choice::delete_group_post,
    },
    Route {
        method: "POST",
        path: "/api/operation-choice-master/reorder",
        mode: Mode::Serve,
        handler: crate::operation_choice::reorder_post,
    },
    Route { method: "POST", path: "/api/operation-choice-master/used", mode: Mode::Serve, handler: crate::operation_choice::used_post },
    Route { method: "POST", path: "/api/operation-choice-master/delete", mode: Mode::Serve, handler: crate::operation_choice::delete_post },
    Route { method: "POST", path: "/__core/operation/choice", mode: Mode::Serve, handler: crate::operation_choice::op_post },
    Route { method: "POST", path: "/api/operation-item-master", mode: Mode::Serve, handler: crate::operation_item::register_post },
    Route { method: "POST", path: "/api/operation-item-master/update", mode: Mode::Serve, handler: crate::operation_item::update_post },
    Route { method: "POST", path: "/api/operation-item-master/delete", mode: Mode::Serve, handler: crate::operation_item::delete_post },
    Route { method: "POST", path: "/__core/operation/item", mode: Mode::Serve, handler: crate::operation_item::op_post },
    Route { method: "GET", path: "/api/schedule-column-master", mode: Mode::Serve, handler: crate::list_read::get },
    Route { method: "GET", path: "/api/schedule-content-master", mode: Mode::Serve, handler: crate::list_read::get },
    Route { method: "GET", path: "/api/column-layout-master", mode: Mode::Serve, handler: crate::list_read::get },
    Route { method: "GET", path: "/api/column-preset-master", mode: Mode::Serve, handler: crate::list_read::get },
    Route { method: "GET", path: "/api/display-rule-master", mode: Mode::Serve, handler: crate::list_read::get },
    Route { method: "GET", path: "/api/filter-presets", mode: Mode::Serve, handler: crate::list_read::get },
    Route { method: "GET", path: "/api/sort-presets", mode: Mode::Serve, handler: crate::list_read::get },
    Route { method: "GET", path: "/api/list-view-master", mode: Mode::Serve, handler: crate::list_read::get },
    Route { method: "POST", path: "/api/filter-presets", mode: Mode::Serve, handler: crate::filter_preset::register_post },
    Route { method: "POST", path: "/api/filter-presets/update", mode: Mode::Serve, handler: crate::filter_preset::update_post },
    Route { method: "POST", path: "/api/filter-presets/use", mode: Mode::Serve, handler: crate::filter_preset::use_post },
    Route { method: "POST", path: "/api/filter-presets/delete", mode: Mode::Serve, handler: crate::filter_preset::delete_post },
    Route { method: "POST", path: "/api/filter-presets/marks", mode: Mode::Serve, handler: crate::filter_preset::marks_post },
    Route { method: "POST", path: "/api/filter-presets/owner", mode: Mode::Serve, handler: crate::filter_preset::owner_post },
    Route { method: "POST", path: "/api/filter-presets/combo", mode: Mode::Serve, handler: crate::filter_preset::combo_post },
    Route { method: "POST", path: "/api/sort-presets", mode: Mode::Serve, handler: crate::list_prefs::sort_register_post },
    Route { method: "POST", path: "/api/sort-presets/use", mode: Mode::Serve, handler: crate::list_prefs::sort_use_post },
    Route { method: "POST", path: "/api/sort-presets/delete", mode: Mode::Serve, handler: crate::list_prefs::sort_delete_post },
    Route { method: "POST", path: "/api/list-view-master", mode: Mode::Serve, handler: crate::list_prefs::view_save_post },
    Route { method: "POST", path: "/api/column-preset-master", mode: Mode::Serve, handler: crate::column_prefs::preset_save_post },
    Route { method: "POST", path: "/api/column-preset-master/update", mode: Mode::Serve, handler: crate::column_prefs::preset_update_post },
    Route { method: "POST", path: "/api/column-preset-master/delete", mode: Mode::Serve, handler: crate::column_prefs::preset_delete_post },
    Route { method: "POST", path: "/api/display-rule-master", mode: Mode::Serve, handler: crate::column_prefs::rule_save_post },
    Route { method: "POST", path: "/api/display-rule-master/delete", mode: Mode::Serve, handler: crate::column_prefs::rule_delete_post },
    Route { method: "POST", path: "/api/schedule-column-master", mode: Mode::Serve, handler: crate::schedule_display::column_save_post },
    Route { method: "POST", path: "/api/schedule-content-master", mode: Mode::Serve, handler: crate::schedule_display::content_save_post },
    Route { method: "POST", path: "/api/column-layout-master", mode: Mode::Serve, handler: crate::column_layout::save_post },
    Route { method: "POST", path: "/api/column-layout-master/scope", mode: Mode::Serve, handler: crate::column_layout::scope_post },
    Route { method: "POST", path: "/api/operation-item-master/layout", mode: Mode::Serve, handler: crate::operation_layout::layout_post },
    Route {
        method: "POST",
        path: "/api/operation-item-master/record-layout",
        mode: Mode::Serve,
        handler: crate::operation_layout::record_layout_post,
    },
    Route { method: "POST", path: "/api/operation-item-master/group", mode: Mode::Serve, handler: crate::operation_layout::group_post },
    Route { method: "POST", path: "/__core/records/save", mode: Mode::Serve, handler: crate::records_store::save_post },
    Route { method: "POST", path: "/__core/records/delete", mode: Mode::Serve, handler: crate::records_store::delete_post },
    Route { method: "POST", path: "/__core/report-block/op", mode: Mode::Serve, handler: crate::report_block::op_post },
    Route { method: "POST", path: "/__core/dashboard/material", mode: Mode::Serve, handler: crate::dash_material::material_post },
    // ダッシュボードの組み・セット・外した組み込み（§9.795）
    Route { method: "GET", path: "/api/dashboards", mode: Mode::Serve, handler: crate::dash_store::layouts_get },
    Route { method: "POST", path: "/api/dashboards", mode: Mode::Serve, handler: crate::dash_store::layouts_post },
    Route { method: "PUT", path: "/api/dashboards/{id}", mode: Mode::Serve, handler: crate::dash_store::layouts_put },
    Route { method: "DELETE", path: "/api/dashboards/{id}", mode: Mode::Serve, handler: crate::dash_store::layouts_delete },
    Route { method: "PUT", path: "/api/dashboards-hidden", mode: Mode::Serve, handler: crate::dash_store::hidden_put },
    Route { method: "GET", path: "/api/dashboard-sets", mode: Mode::Serve, handler: crate::dash_store::sets_get },
    Route { method: "POST", path: "/api/dashboard-sets", mode: Mode::Serve, handler: crate::dash_store::sets_post },
    Route { method: "PUT", path: "/api/dashboard-sets/{id}", mode: Mode::Serve, handler: crate::dash_store::sets_put },
    Route { method: "DELETE", path: "/api/dashboard-sets/{id}", mode: Mode::Serve, handler: crate::dash_store::sets_delete },
    Route { method: "POST", path: "/api/dashboard/query", mode: Mode::Serve, handler: crate::dash_api::query_post },
    Route { method: "POST", path: "/api/dashboard/fields", mode: Mode::Serve, handler: crate::dash_api::fields_post },
    Route { method: "GET", path: "/api/dashboard/sources", mode: Mode::Serve, handler: crate::dash_api::sources_get },
    Route { method: "GET", path: "/api/dashboard/equip-tree", mode: Mode::Serve, handler: crate::dash_api::tree_get },
    Route { method: "GET", path: "/api/masters/equipgroups", mode: Mode::Serve, handler: crate::dash_api::groups_get },
    Route { method: "POST", path: "/api/masters/equipgroups", mode: Mode::Serve, handler: crate::dash_api::groups_post },
    Route { method: "POST", path: "/api/masters/equipgroups/update", mode: Mode::Serve, handler: crate::dash_api::groups_update },
    Route { method: "POST", path: "/api/masters/equipgroups/delete", mode: Mode::Serve, handler: crate::dash_api::groups_delete },
    Route { method: "POST", path: "/api/schedule/calendar", mode: Mode::Serve, handler: crate::config_master::calendar_post },
    Route { method: "POST", path: "/api/schedule/shift-pattern-master", mode: Mode::Serve, handler: crate::config_master::pattern_post },
    Route {
        method: "POST",
        path: "/api/schedule/shift-pattern-master/delete",
        mode: Mode::Serve,
        handler: crate::config_master::pattern_delete_post,
    },
    Route { method: "POST", path: "/api/schedule/load-factors/override", mode: Mode::Serve, handler: crate::config_master::override_post },
    Route { method: "POST", path: "/api/roll-master", mode: Mode::Serve, handler: crate::roll::register_post },
    Route { method: "POST", path: "/api/roll-master/update", mode: Mode::Serve, handler: crate::roll::update_post },
    Route { method: "POST", path: "/api/roll-master/import", mode: Mode::Serve, handler: crate::roll::import_post },
    Route { method: "POST", path: "/api/roll-master/delete-all", mode: Mode::Serve, handler: crate::roll::delete_all_post },
    Route { method: "POST", path: "/api/roll-master/delete", mode: Mode::Serve, handler: crate::roll::delete_post },
    // 共有の見張り・編集セッション（§9.791）
    Route { method: "GET", path: "/api/schedule/sync-status", mode: Mode::Serve, handler: crate::schedule_watcher::status_get },
    Route { method: "POST", path: "/api/schedule/sync-now", mode: Mode::Serve, handler: crate::schedule_watcher::now_post },
    Route { method: "GET", path: "/api/schedule/lock-status", mode: Mode::Serve, handler: crate::schedule_watcher::lock_get },
    Route { method: "POST", path: "/api/schedule/keep/wake", mode: Mode::Serve, handler: crate::schedule_keep::wake_post },
    Route { method: "GET", path: "/api/schedule/session-status", mode: Mode::Serve, handler: crate::schedule_sessions::status_get },
    Route { method: "GET", path: "/api/schedule/sessions", mode: Mode::Serve, handler: crate::schedule_sessions::all_get },
    Route { method: "POST", path: "/api/schedule/session/acquire", mode: Mode::Serve, handler: crate::schedule_sessions::take_post },
    Route { method: "POST", path: "/api/schedule/session/heartbeat", mode: Mode::Serve, handler: crate::schedule_sessions::heartbeat_post },
    Route { method: "POST", path: "/api/schedule/session/take-over", mode: Mode::Serve, handler: crate::schedule_sessions::seize_post },
    Route { method: "POST", path: "/api/schedule/session/release", mode: Mode::Serve, handler: crate::schedule_sessions::drop_post },
    Route { method: "GET", path: "/api/schedule/plan", mode: Mode::Serve, handler: crate::plan_live::plan_get },
    // 予定を書く7本・運用モード・書込役（§9.792）
    Route { method: "POST", path: "/api/schedule/plan/add", mode: Mode::Serve, handler: crate::plan_change::post },
    Route { method: "POST", path: "/api/schedule/plan/update", mode: Mode::Serve, handler: crate::plan_change::post },
    Route { method: "POST", path: "/api/schedule/plan/delete", mode: Mode::Serve, handler: crate::plan_change::post },
    Route { method: "POST", path: "/api/schedule/plan/reorder", mode: Mode::Serve, handler: crate::plan_change::post },
    Route { method: "POST", path: "/api/schedule/plan/batch", mode: Mode::Serve, handler: crate::plan_change::post },
    Route { method: "POST", path: "/api/schedule/plan/start", mode: Mode::Serve, handler: crate::plan_change::post },
    Route { method: "POST", path: "/api/schedule/plan/progress", mode: Mode::Serve, handler: crate::plan_change::post },
    Route { method: "POST", path: "/api/schedule/run-mode", mode: Mode::Serve, handler: crate::plan_change::run_mode_post },
    Route { method: "GET", path: "/api/schedule/owner-status", mode: Mode::Serve, handler: crate::schedule_owner::status_get },
    Route { method: "POST", path: "/api/schedule/owner-probe", mode: Mode::Serve, handler: crate::schedule_owner::probe_post },
    Route { method: "POST", path: "/api/schedule/owner-take", mode: Mode::Serve, handler: crate::schedule_owner::take_post },
    // 予定を読む残り3つ（換算係数・俯瞰ボード・過去履歴・§9.784）
    Route { method: "GET", path: "/api/schedule/load-factors", mode: Mode::Serve, handler: crate::schedule_read::load_factors_get },
    Route { method: "GET", path: "/api/schedule/overview", mode: Mode::Serve, handler: crate::schedule_read::overview_get },
    Route { method: "GET", path: "/api/schedule/history", mode: Mode::Serve, handler: crate::schedule_history::history_get },
    // データソースの一覧（`DBS` は起動時に1回だけ作る・§9.653）
    Route { method: "GET", path: "/api/catalog", mode: Mode::Serve, handler: crate::datasource::catalog_get },
    Route { method: "GET", path: "/api/path-config-master", mode: Mode::Serve, handler: crate::path_config_read::path_config_get },
    Route { method: "GET", path: "/api/data-source-master", mode: Mode::Serve, handler: crate::path_config_read::data_source_get },
    Route { method: "GET", path: "/api/browse-path", mode: Mode::Serve, handler: crate::path_config_read::browse_get },
    Route { method: "GET", path: "/api/storage-layout", mode: Mode::Serve, handler: crate::storage_layout::layout_get },
    Route {
        method: "POST",
        path: "/api/storage-layout/local-config",
        mode: Mode::Serve,
        handler: crate::storage_layout::local_config_post,
    },
    Route { method: "POST", path: "/api/storage-layout/prepare", mode: Mode::Serve, handler: crate::storage_layout::prepare_post },
    Route { method: "POST", path: "/api/data-source-master/probe", mode: Mode::Serve, handler: crate::path_config_read::probe_post },
    Route { method: "POST", path: "/api/path-config-master", mode: Mode::Serve, handler: crate::path_config_write::settings_post },
    Route { method: "POST", path: "/api/data-source-master", mode: Mode::Serve, handler: crate::path_config_write::source_post },
    Route {
        method: "POST",
        path: "/api/data-source-master/update",
        mode: Mode::Serve,
        handler: crate::path_config_write::source_update_post,
    },
    Route {
        method: "POST",
        path: "/api/data-source-master/delete",
        mode: Mode::Serve,
        handler: crate::path_config_write::source_delete_post,
    },
    // 一覧の「表の名前」と「列の名前」（読むのは写し・§9.654）
    Route { method: "GET", path: "/api/tables", mode: Mode::Serve, handler: crate::tables::tables_get },
    Route { method: "GET", path: "/api/table-columns", mode: Mode::Serve, handler: crate::tables::columns_get },
    Route { method: "GET", path: "/api/table", mode: Mode::Serve, handler: crate::tableview::table_get },
    // 一覧の Excel 出力（渡された値を詰めて返すだけ＝読むだけ・§9.660）
    Route { method: "POST", path: "/api/table/export-xlsx", mode: Mode::Serve, handler: crate::xlsx::export_post },
    Route { method: "GET", path: "/api/table/slicer", mode: Mode::Serve, handler: crate::tabledata::slicer_get },
    // 品質データ分析・接続の診断・結合の下調べ（どれも読むだけ・§9.785）
    Route { method: "GET", path: "/api/quality/analysis", mode: Mode::Serve, handler: crate::quality_analysis::analysis_get },
    Route { method: "GET", path: "/api/db-diagnose", mode: Mode::Serve, handler: crate::source_read::diagnose_get },
    // クエリ結合マスタ（読む側＝§9.786・書く側と起動の引き継ぎ＝§9.804）
    Route { method: "GET", path: "/api/query-join-master", mode: Mode::Serve, handler: crate::join_master::list_get },
    Route { method: "POST", path: "/api/query-join-master", mode: Mode::Serve, handler: crate::join_write::register_post },
    Route { method: "POST", path: "/api/query-join-master/update", mode: Mode::Serve, handler: crate::join_write::update_post },
    Route { method: "POST", path: "/api/query-join-master/delete", mode: Mode::Serve, handler: crate::join_write::delete_post },
    Route { method: "POST", path: "/api/query-join-master/builtin", mode: Mode::Serve, handler: crate::join_write::builtin_post },
    Route { method: "POST", path: "/__core/joins/prepare", mode: Mode::Serve, handler: crate::join_write::prepare_post },
    Route { method: "POST", path: "/api/query-join-master/probe", mode: Mode::Serve, handler: crate::join_master::probe_post },
    Route { method: "GET", path: "/api/query-join/keys", mode: Mode::Serve, handler: crate::source_read::join_keys_get },
    Route { method: "POST", path: "/api/query-join/resolve", mode: Mode::Serve, handler: crate::source_read::join_resolve_post },
    // 共有 DB の写しの状態を読む2つ（控えは Python の写す係が書く・POST /refresh は Python のまま・§9.651）
    Route { method: "GET", path: "/api/db-mirror", mode: Mode::Serve, handler: crate::mirror::api_get },
    Route { method: "GET", path: "/api/db-mirror/source", mode: Mode::Serve, handler: crate::mirror::source_get },
    // 写す係（書き手は Rust・§9.664）。「再読込」と、Python の呼び手が `core_call` で叩く内部の口
    Route { method: "POST", path: "/api/db-mirror/refresh", mode: Mode::Serve, handler: crate::mirror_service::refresh_post },
    Route { method: "GET", path: "/__core/mirror/read-path", mode: Mode::Serve, handler: crate::mirror_service::read_path_get },
    Route { method: "GET", path: "/__core/mirror/has-copy", mode: Mode::Serve, handler: crate::mirror_service::has_copy_get },
    Route { method: "GET", path: "/__core/mirror/records-targets", mode: Mode::Serve, handler: crate::mirror_service::records_targets_get },
    Route {
        method: "POST",
        path: "/__core/mirror/refresh-records",
        mode: Mode::Serve,
        handler: crate::mirror_service::records_refresh_post,
    },
    Route { method: "POST", path: "/__core/mirror/written", mode: Mode::Serve, handler: crate::mirror_service::written_post },
    Route { method: "POST", path: "/__core/mirror/wake", mode: Mode::Serve, handler: crate::mirror_service::wake_post },
    // 共有マスタの書込サイクル（錠・取り込み・押し出し。書き手は master_cycle.rs の1か所・§9.673）
    Route { method: "POST", path: "/__core/master/configure", mode: Mode::Serve, handler: crate::master_service::configure_post },
    Route { method: "GET", path: "/__core/master/status", mode: Mode::Serve, handler: crate::master_service::status_get },
    Route { method: "POST", path: "/__core/master/begin", mode: Mode::Serve, handler: crate::master_service::begin_post },
    Route { method: "POST", path: "/__core/master/end", mode: Mode::Serve, handler: crate::master_service::end_post },
    Route { method: "POST", path: "/__core/master/abort", mode: Mode::Serve, handler: crate::master_service::abort_post },
    Route { method: "POST", path: "/__core/master/refresh", mode: Mode::Serve, handler: crate::master_service::refresh_post },
    Route { method: "POST", path: "/__core/master/startup", mode: Mode::Serve, handler: crate::master_service::startup_post },
    // 終わるときの片付け: 書込役をやめ、編集セッションを手放す（§9.792）
    Route { method: "POST", path: "/__core/schedule/leave", mode: Mode::Serve, handler: crate::schedule_owner::leave_post },
    // 在席のファイルを書く側（自分の在席と接続の記録。書き手は presence_write.rs の1か所・§9.676）
    // 現在のアクセスモード（持つのはここの1か所・§9.717）
    Route { method: "GET", path: "/__core/access/mode", mode: Mode::Serve, handler: crate::access_service::mode_get },
    Route { method: "POST", path: "/__core/access/start", mode: Mode::Serve, handler: crate::access_service::start_post },
    Route { method: "POST", path: "/__core/access/set", mode: Mode::Serve, handler: crate::access_service::set_post },
    Route { method: "POST", path: "/__core/presence/touch", mode: Mode::Serve, handler: crate::presence_service::touch_post },
    Route { method: "POST", path: "/__core/presence/leave", mode: Mode::Serve, handler: crate::presence_service::leave_post },
    Route { method: "POST", path: "/__core/presence/revocation", mode: Mode::Serve, handler: crate::presence_service::revocation_post },
];

/// 書き手を Rust へ移した事実（SQLite の表・ファイル）。**1つの事実の書き手は1言語**（`data.md`）——
/// ここに載せた物を Python が書いていたら `tests/test_rustplan.py` が落ちる。P0 では空。
pub const OWNS: &[&str] = &[];

/// 表から1本引く（メソッドと道の区切りが全部合うもの）。
pub fn find<'t>(table: &'t [Route], method: &str, path: &str) -> Option<&'t Route> {
    table.iter().find(|r| r.method == method && matches(r.path, path))
}

fn matches(pattern: &str, path: &str) -> bool {
    let (mut p, mut q) = (pattern.split('/'), path.split('/'));
    loop {
        match (p.next(), q.next()) {
            (None, None) => return true,
            (Some(a), Some(b)) if a.starts_with('{') && a.ends_with('}') => {
                if b.is_empty() {
                    return false;
                }
            }
            (Some(a), Some(b)) if a == b => {}
            _ => return false,
        }
    }
}

/// 版の付かない答えは毎回取り直させる（Python 側 `program/app.py` の `cache_policy` と同じ決まり。API の古い答えを見せない）。
/// ハンドラが自分で `Cache-Control` を決めた答え（版付きの CSS など）はそのまま。
fn with_default_cache(mut r: Reply) -> Reply {
    if r.header("Cache-Control").is_none() {
        r.headers.push(("Cache-Control".into(), "no-store, no-cache, must-revalidate, max-age=0".into()));
        r.headers.push(("Pragma".into(), "no-cache".into()));
        r.headers.push(("Expires".into(), "0".into()));
    }
    r
}

/// 1本を走らせる。**途中で止まっても窓ごと落とさない**（500 の答えにする）。
pub fn run(route: &Route, ask: &Ask) -> Reply {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (route.handler)(ask))) {
        Ok(r) => with_default_cache(r),
        Err(e) => {
            let why = e.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| e.downcast_ref::<String>().cloned()).unwrap_or_default();
            error_reply(500, "rust_panic", &format!("アプリの中身（Rust）が {} {} の途中で止まりました: {why}", route.method, route.path))
        }
    }
}

/// 表の決まり（重ならない・影は読むだけ・道の形）。網と `cargo test` が見る。
pub fn check(table: &[Route]) -> Result<(), String> {
    for (i, r) in table.iter().enumerate() {
        if !r.path.starts_with('/') {
            return Err(format!("道は / で始める: {}", r.path));
        }
        if !matches!(r.method, "GET" | "POST" | "PUT" | "DELETE" | "PATCH") {
            return Err(format!("知らないメソッド: {} {}", r.method, r.path));
        }
        if r.mode == Mode::Shadow && r.method != "GET" {
            return Err(format!("影は読むだけのルート（GET）に限る: {} {}", r.method, r.path));
        }
        if table[..i].iter().any(|o| o.method == r.method && o.path == r.path) {
            return Err(format!("同じルートが2行: {} {}", r.method, r.path));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_not_cached_unless_the_handler_says_so() {
        let r = with_default_cache(Reply::json(200, &serde_json::json!({})));
        assert_eq!(r.header("Cache-Control"), Some("no-store, no-cache, must-revalidate, max-age=0"));
        assert_eq!((r.header("Pragma"), r.header("Expires")), (Some("no-cache"), Some("0")));
        let mut own = Reply::json(200, &serde_json::json!({}));
        own.headers.push(("Cache-Control".into(), "public, max-age=1".into()));
        let r = with_default_cache(own);
        assert_eq!((r.header("Cache-Control"), r.header("Pragma")), (Some("public, max-age=1"), None), "自分で決めた答えは変えない");
    }

    #[test]
    fn segments() {
        assert!(matches("/api/a/{id}", "/api/a/12"));
        assert!(!matches("/api/a/{id}", "/api/a/"), "空の区切りは当たらない");
        assert!(!matches("/api/a/{id}", "/api/a/1/2"));
        assert!(!matches("/api/a", "/api/a/"));
        assert!(matches("/", "/"));
    }

    fn h(_: &Ask) -> Reply {
        Reply::json(200, &serde_json::json!({}))
    }

    #[test]
    fn rules_of_the_table() {
        let bad_shadow = [Route { method: "POST", path: "/api/x", mode: Mode::Shadow, handler: h }];
        assert!(check(&bad_shadow).unwrap_err().contains("影は読むだけ"));
        let dup = [
            Route { method: "GET", path: "/api/x", mode: Mode::Serve, handler: h },
            Route { method: "GET", path: "/api/x", mode: Mode::Shadow, handler: h },
        ];
        assert!(check(&dup).unwrap_err().contains("2行"));
        assert!(check(&[Route { method: "GET", path: "api/x", mode: Mode::Serve, handler: h }]).is_err());
    }
}
