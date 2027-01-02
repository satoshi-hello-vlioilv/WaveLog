//! ルートの表——アプリが答える道の全部（§9.633・§9.812）。**答えはこの表の1箇所**。
//!
//! 表に無い道は [`not_found`] が答える。
//!
//! 道の `{名前}` は「1つの区切りなら何でも」（Flask の `<int:id>` 等に当たる）。

use crate::{error_reply, Ask, Reply};

pub type Handler = fn(&Ask) -> Reply;

/// ブラウザ（LAN の向こうの相手）にも答えるか（§9.836）。口ごとに**必ず書く**ので、足したときに決め忘れない。
/// 窓（この PC の人）には関係しない。答えた後の「この人がしてよいか」は、今までどおり権限とモードが決める。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lan {
    /// 答えない: この PC の物（端末の控え・起動アイコン・置き場・ログ・掃除・抽出）と、測定の記録を書く口。
    No,
    /// 誰にでも: 見るだけの口。許可していない相手にもここまで。
    Anyone,
    /// 許可した相手だけ: 書く口と、管理のための読む口（権限・接続先・生の表・接続状況・アプリの更新）。
    Allowed,
}
use Lan::{Allowed, Anyone, No};

pub struct Route {
    pub method: &'static str,
    pub path: &'static str,
    pub lan: Lan,
    pub handler: Handler,
}

/// 本番の表。口を足すときは1行足す。
pub static ROUTES: &[Route] = &[
    // ブラウザの申し込みと許可（§9.836）。申し込むのは、まだ許可していない相手
    Route { method: "GET", path: "/api/browsers/me", lan: Anyone, handler: crate::browsers::me_get },
    Route { method: "POST", path: "/api/browsers/ask", lan: Anyone, handler: crate::browsers::ask_post },
    Route { method: "GET", path: "/api/browsers/door", lan: No, handler: crate::lan::door_get },
    Route { method: "POST", path: "/api/browsers/door", lan: No, handler: crate::lan::door_post },
    // 設備のサーバー（§9.838）
    Route { method: "GET", path: "/api/servers", lan: Anyone, handler: crate::equip_servers::list_get },
    Route { method: "POST", path: "/api/servers/go", lan: Anyone, handler: crate::equip_servers::go_post },
    Route { method: "POST", path: "/api/servers/hand", lan: Anyone, handler: crate::equip_servers::hand_post },
    Route { method: "GET", path: "/arrive", lan: Anyone, handler: crate::equip_servers::arrive_get },
    Route { method: "GET", path: "/api/browsers", lan: Allowed, handler: crate::browsers::list_get },
    Route { method: "POST", path: "/api/browsers/allow", lan: Allowed, handler: crate::browsers::allow_post },
    Route { method: "POST", path: "/api/browsers/refuse", lan: Allowed, handler: crate::browsers::refuse_post },
    Route { method: "POST", path: "/api/browsers/remove", lan: Allowed, handler: crate::browsers::remove_post },
    // 答えられるかの確かめ（網と、もう1台を起こす道具が最初に呼ぶ）
    Route { method: "GET", path: "/__core/ping", lan: Anyone, handler: crate::ping },
    // P1d（§9.644）: 連結した CSS。並びは templates/bundle.list の1箇所
    Route { method: "GET", path: "/css/boot.css", lan: Anyone, handler: crate::bundle::boot_css },
    Route { method: "GET", path: "/css/app.css", lan: Anyone, handler: crate::bundle::app_css },
    // 画面の本体（templates/index.html を minijinja で描く・§9.644）
    Route { method: "GET", path: "/", lan: Anyone, handler: crate::index::home },
    // 更新履歴（本文は backend/changelog.json・版は`changelog::version_in()`・§9.644）
    Route { method: "GET", path: "/api/changelog", lan: Anyone, handler: crate::changelog::changelog },
    // デスクトップの起動アイコン（§9.801）。判断は app_shortcut.rs・絵は app_icon.rs・.lnk を作るのは lnk.rs
    Route { method: "GET", path: "/api/app/shortcut", lan: No, handler: crate::app_shortcut::status_get },
    Route { method: "POST", path: "/api/app/shortcut", lan: No, handler: crate::app_shortcut::create_post },
    Route { method: "POST", path: "/api/app/shortcut/decline", lan: No, handler: crate::app_shortcut::decline_post },
    Route { method: "GET", path: "/api/app/icon.png", lan: No, handler: crate::app_shortcut::icon_get },
    // アプリの更新（§9.800）。版を置く・配る・消すのは app_update.rs の1か所
    Route { method: "GET", path: "/api/app/update", lan: Allowed, handler: crate::app_update_http::status_get },
    Route { method: "GET", path: "/api/app/update/progress", lan: Allowed, handler: crate::app_update_http::progress_get },
    Route { method: "POST", path: "/api/app/update/publish", lan: Allowed, handler: crate::app_update_http::publish_post },
    Route { method: "POST", path: "/api/app/update/release", lan: Allowed, handler: crate::app_update_http::release_post },
    Route { method: "POST", path: "/api/app/update/recommend", lan: Allowed, handler: crate::app_update_http::recommend_post },
    Route { method: "POST", path: "/api/app/update/delete", lan: Allowed, handler: crate::app_update_http::delete_post },
    // 動いているサーバーの更新を頼む（§9.843）。窓の画面の返事はこの PC の物、`peer` は合言葉を持つサーバーどうし
    Route { method: "POST", path: "/api/app/update/say", lan: No, handler: crate::server_update::say_post },
    Route { method: "GET", path: "/api/servers/update", lan: Allowed, handler: crate::server_update::list_get },
    Route { method: "POST", path: "/api/servers/update", lan: Allowed, handler: crate::server_update::ask_post },
    Route { method: "GET", path: "/api/servers/update/peer", lan: Anyone, handler: crate::server_update::peer_any },
    Route { method: "POST", path: "/api/servers/update/peer", lan: Anyone, handler: crate::server_update::peer_any },
    // ログの閲覧と書き換え（§9.648・§9.802）
    Route { method: "GET", path: "/api/logs", lan: No, handler: crate::logs::read_get },
    Route { method: "GET", path: "/api/logs/files", lan: No, handler: crate::logs::files_get },
    Route { method: "GET", path: "/api/logs/problems", lan: No, handler: crate::logs::problems_get },
    Route { method: "GET", path: "/api/logs/download", lan: No, handler: crate::logs::download_get },
    Route { method: "POST", path: "/api/logs/rotate", lan: No, handler: crate::logs::rotate_post },
    Route { method: "POST", path: "/api/logs/clear", lan: No, handler: crate::logs::clear_post },
    Route { method: "POST", path: "/api/logs/delete-lines", lan: No, handler: crate::logs::delete_lines_post },
    Route { method: "POST", path: "/api/logs/delete-old", lan: No, handler: crate::logs::delete_old_post },
    Route { method: "GET", path: "/api/build", lan: Anyone, handler: crate::build_info::build_get },
    Route { method: "GET", path: "/api/whoami", lan: Anyone, handler: crate::build_info::whoami_get },
    Route { method: "GET", path: "/api/demo", lan: Anyone, handler: crate::demo_seed::state_get },
    Route { method: "POST", path: "/api/demo", lan: No, handler: crate::demo_seed::set_post },
    Route { method: "GET", path: "/api/boot-report", lan: Allowed, handler: crate::boot_report::report_get },
    Route { method: "GET", path: "/api/feedback/context", lan: Allowed, handler: crate::boot_report::context_get },
    // 端末の控え（読む3つ＝§9.646・書く4つ＝§9.665。書き手は terminal.rs の1か所）
    Route { method: "GET", path: "/api/terminal/records", lan: No, handler: crate::terminal::records_index },
    Route { method: "GET", path: "/api/terminal/settings", lan: No, handler: crate::terminal::settings_get },
    Route { method: "GET", path: "/api/terminal/status", lan: No, handler: crate::terminal::status_get },
    Route { method: "POST", path: "/api/terminal/records/get", lan: No, handler: crate::terminal::records_get },
    Route { method: "POST", path: "/api/terminal/records/put", lan: No, handler: crate::terminal::records_put },
    Route { method: "POST", path: "/api/terminal/records/delete", lan: No, handler: crate::terminal::records_delete },
    Route { method: "POST", path: "/api/terminal/settings", lan: No, handler: crate::terminal::settings_put },
    Route { method: "POST", path: "/api/choice-link-master", lan: Allowed, handler: crate::choice_link::register_post },
    Route { method: "POST", path: "/api/choice-link-master/update", lan: Allowed, handler: crate::choice_link::update_post },
    Route { method: "POST", path: "/api/choice-link-master/delete", lan: Allowed, handler: crate::choice_link::delete_post },
    Route { method: "POST", path: "/api/measurement/choice-usage", lan: No, handler: crate::choice_usage::post },
    Route { method: "GET", path: "/api/schedule/lot-identity", lan: Anyone, handler: crate::lot_identity::get },
    Route { method: "POST", path: "/api/schedule/lot-identity", lan: Allowed, handler: crate::lot_identity::set },
    Route { method: "GET", path: "/api/schedule/calendar", lan: Anyone, handler: crate::stop_read::get },
    Route { method: "GET", path: "/api/schedule/stop-category-master", lan: Anyone, handler: crate::stop_read::get },
    Route { method: "GET", path: "/api/schedule/stop-reason-master", lan: Anyone, handler: crate::stop_read::get },
    Route { method: "GET", path: "/api/schedule/stop-sub-master", lan: Anyone, handler: crate::stop_read::get },
    Route { method: "GET", path: "/api/schedule/stop-minutes-master", lan: Anyone, handler: crate::stop_read::get },
    Route { method: "GET", path: "/api/schedule/row-style-master", lan: Anyone, handler: crate::stop_read::get },
    Route { method: "GET", path: "/api/schedule/shift-pattern-master", lan: Anyone, handler: crate::stop_read::get },
    Route { method: "POST", path: "/api/schedule/row-style-master", lan: Allowed, handler: crate::row_style::register_post },
    Route { method: "POST", path: "/api/schedule/row-style-master/update", lan: Allowed, handler: crate::row_style::update_post },
    Route { method: "POST", path: "/api/schedule/row-style-master/delete", lan: Allowed, handler: crate::row_style::delete_post },
    Route { method: "POST", path: "/api/schedule/stop-minutes-master", lan: Allowed, handler: crate::stop_minutes::register_post },
    Route { method: "POST", path: "/api/schedule/stop-minutes-master/update", lan: Allowed, handler: crate::stop_minutes::update_post },
    Route { method: "POST", path: "/api/schedule/stop-minutes-master/delete", lan: Allowed, handler: crate::stop_minutes::delete_post },
    Route { method: "POST", path: "/api/schedule/stop-category-master", lan: Allowed, handler: crate::stop_master::category_register_post },
    Route {
        method: "POST",
        path: "/api/schedule/stop-category-master/update",
        lan: Allowed,
        handler: crate::stop_master::category_update_post,
    },
    Route {
        method: "POST",
        path: "/api/schedule/stop-category-master/delete",
        lan: Allowed,
        handler: crate::stop_master::category_delete_post,
    },
    Route { method: "POST", path: "/api/schedule/stop-reason-master", lan: Allowed, handler: crate::stop_master::reason_register_post },
    Route {
        method: "POST",
        path: "/api/schedule/stop-reason-master/update",
        lan: Allowed,
        handler: crate::stop_master::reason_update_post,
    },
    Route {
        method: "POST",
        path: "/api/schedule/stop-reason-master/delete",
        lan: Allowed,
        handler: crate::stop_master::reason_delete_post,
    },
    Route {
        method: "POST",
        path: "/api/schedule/stop-reason-master/duplicate",
        lan: Allowed,
        handler: crate::stop_master::reason_duplicate_post,
    },
    Route { method: "POST", path: "/api/schedule/stop-sub-master", lan: Allowed, handler: crate::stop_master::sub_register_post },
    Route { method: "POST", path: "/api/schedule/stop-sub-master/update", lan: Allowed, handler: crate::stop_master::sub_update_post },
    Route { method: "POST", path: "/api/schedule/stop-sub-master/delete", lan: Allowed, handler: crate::stop_master::sub_delete_post },
    Route { method: "POST", path: "/api/schedule/stop-rule", lan: Allowed, handler: crate::stop_rules::save_post },
    Route { method: "POST", path: "/api/report-block-master", lan: Allowed, handler: crate::report_block::register_post },
    Route { method: "POST", path: "/api/report-block-master/update", lan: Allowed, handler: crate::report_block::update_post },
    Route { method: "POST", path: "/api/report-block-master/delete", lan: Allowed, handler: crate::report_block::delete_post },
    // テーブル生データ（専用画面の無いマスタ・§9.778）。catalog は表の名前より先に置く
    Route { method: "GET", path: "/api/master-table/catalog", lan: Allowed, handler: crate::master_tables::catalog_get },
    Route { method: "GET", path: "/api/master-table/{table}", lan: Allowed, handler: crate::master_tables::rows_get },
    Route { method: "POST", path: "/api/master-table/{table}", lan: Allowed, handler: crate::master_tables::insert_post },
    Route { method: "POST", path: "/api/master-table/{table}/update", lan: Allowed, handler: crate::master_tables::update_post },
    Route { method: "POST", path: "/api/master-table/{table}/drop", lan: No, handler: crate::master_tables::drop_post },
    Route { method: "POST", path: "/api/master-table/{table}/delete", lan: Allowed, handler: crate::master_tables::delete_post },
    Route { method: "GET", path: "/api/operation-item-master", lan: Anyone, handler: crate::operation_read::item_list_get },
    Route { method: "GET", path: "/api/operation-choice-master", lan: Anyone, handler: crate::operation_read::choice_list_get },
    Route { method: "GET", path: "/api/operation-form", lan: Anyone, handler: crate::operation_read::form_get },
    Route { method: "GET", path: "/api/report-block-master", lan: Anyone, handler: crate::report_block_read::list_get },
    Route {
        method: "GET",
        path: "/api/report-block-master/sample-record",
        lan: Anyone,
        handler: crate::report_block_read::sample_record_get,
    },
    Route { method: "GET", path: "/api/equipment-master", lan: Anyone, handler: crate::equipment_master::list_get },
    Route { method: "GET", path: "/api/choice-link-master", lan: Anyone, handler: crate::choice_link::list_get },
    Route { method: "GET", path: "/api/roll-master", lan: Anyone, handler: crate::roll::list_get },
    Route { method: "GET", path: "/api/roll-master/export", lan: Anyone, handler: crate::roll::export_get },
    Route { method: "POST", path: "/api/equipment-master", lan: Allowed, handler: crate::equipment_master::register_post },
    Route { method: "POST", path: "/api/equipment-master/update", lan: Allowed, handler: crate::equipment_master::update_post },
    Route { method: "POST", path: "/api/equipment-master/delete", lan: Allowed, handler: crate::equipment_master::delete_post },
    // アクセス権限マスタ（§9.787）
    // 接続状況の画面（§9.788）
    // 測定記録を読む（§9.790）
    Route { method: "GET", path: "/api/measurement/backup/summary", lan: Anyone, handler: crate::records_read::summary_get },
    Route { method: "GET", path: "/api/measurement/backup/get", lan: Anyone, handler: crate::records_read::one_get },
    Route { method: "GET", path: "/api/measurement/backup/kept", lan: Anyone, handler: crate::records_read::kept_get },
    Route { method: "GET", path: "/api/measurement/backup/list", lan: Anyone, handler: crate::records_read::list_get },
    Route { method: "GET", path: "/api/measurement/backup/list-view", lan: Anyone, handler: crate::records_read::list_view_get },
    Route { method: "GET", path: "/api/measurement/context", lan: Anyone, handler: crate::measure_context::context_get },
    Route { method: "GET", path: "/api/measurement/actuals", lan: Anyone, handler: crate::actuals_read::actuals_get },
    Route { method: "GET", path: "/api/measurement/actuals/equipments", lan: Anyone, handler: crate::records_read::equipments_get },
    Route { method: "POST", path: "/api/measurement/records/recopy", lan: No, handler: crate::records_read::recopy_post },
    Route { method: "POST", path: "/api/measurement/backup", lan: No, handler: crate::records_store::backup_post },
    Route { method: "POST", path: "/api/measurement/backup/kept/settle", lan: No, handler: crate::records_store::settle_post },
    Route { method: "POST", path: "/api/measurement/backup/delete", lan: No, handler: crate::records_store::delete_post },
    Route { method: "POST", path: "/api/measurement/record-dates", lan: Anyone, handler: crate::records_read::dates_post },
    // 不要ファイルの掃除（§9.789）
    Route { method: "GET", path: "/api/cleanup", lan: No, handler: crate::cleanup::survey_get },
    Route { method: "POST", path: "/api/cleanup/run", lan: No, handler: crate::cleanup::run_post },
    Route { method: "GET", path: "/api/access-mode", lan: Anyone, handler: crate::access_service::mode_get },
    Route { method: "POST", path: "/api/access-mode", lan: Anyone, handler: crate::access_service::mode_post },
    Route { method: "GET", path: "/api/masters/fresh", lan: Allowed, handler: crate::master_watcher::fresh_get },
    Route { method: "POST", path: "/api/heartbeat", lan: Anyone, handler: crate::presence_service::heartbeat_post },
    Route { method: "GET", path: "/api/presence", lan: Allowed, handler: crate::presence_admin::list_get },
    Route { method: "GET", path: "/api/presence/release-spread", lan: Anyone, handler: crate::presence_admin::spread_get },
    Route { method: "POST", path: "/api/presence/disconnect", lan: Allowed, handler: crate::presence_admin::disconnect_post },
    Route { method: "POST", path: "/api/presence/allow", lan: Allowed, handler: crate::presence_admin::allow_post },
    Route { method: "POST", path: "/api/presence/forget", lan: Allowed, handler: crate::presence_admin::forget_post },
    Route { method: "GET", path: "/api/access-permission-master", lan: Allowed, handler: crate::access_master::list_get },
    Route { method: "POST", path: "/api/access-permission-master", lan: Allowed, handler: crate::access_master::register_post },
    Route { method: "POST", path: "/api/access-permission-master/update", lan: Allowed, handler: crate::access_master::update_post },
    Route { method: "POST", path: "/api/access-permission-master/delete", lan: Allowed, handler: crate::access_master::delete_post },
    Route { method: "GET", path: "/api/bladeset/context", lan: Anyone, handler: crate::bladeset_read::context_get },
    Route { method: "GET", path: "/api/bladeset-standard-master", lan: Anyone, handler: crate::bladeset_read::standard_list_get },
    Route { method: "GET", path: "/api/bladeset/strip-design", lan: Anyone, handler: crate::bladeset_read::design_get },
    Route { method: "GET", path: "/api/bladeset/blade-pick", lan: Anyone, handler: crate::bladeset_read::blade_pick_get },
    Route { method: "GET", path: "/api/bladeset/blade-sets", lan: Anyone, handler: crate::bladeset_read::blade_sets_get },
    Route { method: "GET", path: "/api/bladeset/hold-pick", lan: Anyone, handler: crate::bladeset_read::hold_pick_get },
    Route { method: "GET", path: "/api/bladeset/history", lan: Anyone, handler: crate::bladeset_read::history_get },
    Route { method: "GET", path: "/api/bladeset/carriage-state", lan: Anyone, handler: crate::bladeset_read::carriage_state_get },
    Route { method: "GET", path: "/api/bladeset-blade-master", lan: Anyone, handler: crate::bladeset_read::blade_list_get },
    Route { method: "GET", path: "/api/bladeset-spacer-master", lan: Anyone, handler: crate::bladeset_read::spacer_list_get },
    Route { method: "GET", path: "/api/bladeset-ring-master", lan: Anyone, handler: crate::bladeset_read::ring_list_get },
    Route { method: "GET", path: "/api/bladeset/ring-colors", lan: Anyone, handler: crate::bladeset_read::ring_colors_get },
    Route { method: "GET", path: "/api/bladeset-finger-master", lan: Anyone, handler: crate::bladeset_read::finger_list_get },
    Route { method: "POST", path: "/api/bladeset/ring-colors/check", lan: Anyone, handler: crate::bladeset_read::ring_color_check_post },
    Route { method: "POST", path: "/api/bladeset/strip-design", lan: Allowed, handler: crate::bladeset_log::design_save_post },
    Route { method: "POST", path: "/api/bladeset/strip-design/delete", lan: Allowed, handler: crate::bladeset_log::design_delete_post },
    Route { method: "POST", path: "/api/bladeset/history", lan: Allowed, handler: crate::bladeset_log::history_add_post },
    Route { method: "POST", path: "/api/bladeset/history/delete", lan: Allowed, handler: crate::bladeset_log::history_delete_post },
    Route { method: "POST", path: "/api/bladeset-blade-master", lan: Allowed, handler: crate::bladeset_parts::blade_register_post },
    Route { method: "POST", path: "/api/bladeset-blade-master/update", lan: Allowed, handler: crate::bladeset_parts::blade_update_post },
    Route { method: "POST", path: "/api/bladeset-blade-master/delete", lan: Allowed, handler: crate::bladeset_parts::blade_delete_post },
    Route { method: "POST", path: "/api/bladeset-spacer-master", lan: Allowed, handler: crate::bladeset_parts::spacer_register_post },
    Route { method: "POST", path: "/api/bladeset-spacer-master/update", lan: Allowed, handler: crate::bladeset_parts::spacer_update_post },
    Route { method: "POST", path: "/api/bladeset-spacer-master/delete", lan: Allowed, handler: crate::bladeset_parts::spacer_delete_post },
    Route { method: "POST", path: "/api/bladeset-ring-master", lan: Allowed, handler: crate::bladeset_parts::ring_register_post },
    Route { method: "POST", path: "/api/bladeset-ring-master/update", lan: Allowed, handler: crate::bladeset_parts::ring_update_post },
    Route { method: "POST", path: "/api/bladeset-ring-master/delete", lan: Allowed, handler: crate::bladeset_parts::ring_delete_post },
    Route { method: "POST", path: "/api/bladeset-finger-master", lan: Allowed, handler: crate::bladeset_parts::finger_register_post },
    Route { method: "POST", path: "/api/bladeset-finger-master/update", lan: Allowed, handler: crate::bladeset_parts::finger_update_post },
    Route { method: "POST", path: "/api/bladeset-finger-master/delete", lan: Allowed, handler: crate::bladeset_parts::finger_delete_post },
    Route { method: "POST", path: "/api/bladeset/ring-colors", lan: Allowed, handler: crate::bladeset_parts::ring_color_post },
    Route { method: "POST", path: "/api/bladeset/blade-sets", lan: Allowed, handler: crate::bladeset_parts::blade_sets_post },
    Route { method: "POST", path: "/api/bladeset/seed", lan: Allowed, handler: crate::bladeset_parts::seed_post },
    Route { method: "POST", path: "/api/bladeset-standard-master", lan: Allowed, handler: crate::bladeset_rules::standard_register_post },
    Route {
        method: "POST",
        path: "/api/bladeset-standard-master/update",
        lan: Allowed,
        handler: crate::bladeset_rules::standard_update_post,
    },
    Route {
        method: "POST",
        path: "/api/bladeset-standard-master/delete",
        lan: Allowed,
        handler: crate::bladeset_rules::standard_delete_post,
    },
    Route { method: "POST", path: "/api/bladeset/blade-pick", lan: Allowed, handler: crate::bladeset_rules::pick_save_post },
    Route { method: "POST", path: "/api/bladeset/hold-pick", lan: Allowed, handler: crate::bladeset_rules::hold_save_post },
    Route { method: "POST", path: "/api/operation-choice-master", lan: Allowed, handler: crate::operation_choice::register_post },
    Route { method: "POST", path: "/api/operation-choice-master/update", lan: Allowed, handler: crate::operation_choice::update_post },
    Route {
        method: "POST",
        path: "/api/operation-choice-master/rename-group",
        lan: Allowed,
        handler: crate::operation_choice::rename_group_post,
    },
    Route {
        method: "POST",
        path: "/api/operation-choice-master/delete-group",
        lan: Allowed,
        handler: crate::operation_choice::delete_group_post,
    },
    Route { method: "POST", path: "/api/operation-choice-master/reorder", lan: Allowed, handler: crate::operation_choice::reorder_post },
    Route { method: "POST", path: "/api/operation-choice-master/used", lan: Allowed, handler: crate::operation_choice::used_post },
    Route { method: "POST", path: "/api/operation-choice-master/delete", lan: Allowed, handler: crate::operation_choice::delete_post },
    Route { method: "POST", path: "/api/operation-item-master", lan: Allowed, handler: crate::operation_item::register_post },
    Route { method: "POST", path: "/api/operation-item-master/update", lan: Allowed, handler: crate::operation_item::update_post },
    Route { method: "POST", path: "/api/operation-item-master/delete", lan: Allowed, handler: crate::operation_item::delete_post },
    Route { method: "GET", path: "/api/schedule-column-master", lan: Anyone, handler: crate::list_read::get },
    Route { method: "GET", path: "/api/schedule-content-master", lan: Anyone, handler: crate::list_read::get },
    Route { method: "GET", path: "/api/column-layout-master", lan: Anyone, handler: crate::list_read::get },
    Route { method: "GET", path: "/api/column-preset-master", lan: Anyone, handler: crate::list_read::get },
    Route { method: "GET", path: "/api/display-rule-master", lan: Anyone, handler: crate::list_read::get },
    Route { method: "GET", path: "/api/filter-presets", lan: Anyone, handler: crate::list_read::get },
    Route { method: "GET", path: "/api/sort-presets", lan: Anyone, handler: crate::list_read::get },
    Route { method: "GET", path: "/api/list-view-master", lan: Anyone, handler: crate::list_read::get },
    Route { method: "POST", path: "/api/filter-presets", lan: Allowed, handler: crate::filter_preset::register_post },
    Route { method: "POST", path: "/api/filter-presets/update", lan: Allowed, handler: crate::filter_preset::update_post },
    Route { method: "POST", path: "/api/filter-presets/use", lan: Allowed, handler: crate::filter_preset::use_post },
    Route { method: "POST", path: "/api/filter-presets/delete", lan: Allowed, handler: crate::filter_preset::delete_post },
    Route { method: "POST", path: "/api/filter-presets/marks", lan: Allowed, handler: crate::filter_preset::marks_post },
    Route { method: "POST", path: "/api/filter-presets/owner", lan: Allowed, handler: crate::filter_preset::owner_post },
    Route { method: "POST", path: "/api/filter-presets/combo", lan: Allowed, handler: crate::filter_preset::combo_post },
    Route { method: "POST", path: "/api/sort-presets", lan: Allowed, handler: crate::list_prefs::sort_register_post },
    Route { method: "POST", path: "/api/sort-presets/use", lan: Allowed, handler: crate::list_prefs::sort_use_post },
    Route { method: "POST", path: "/api/sort-presets/delete", lan: Allowed, handler: crate::list_prefs::sort_delete_post },
    Route { method: "POST", path: "/api/list-view-master", lan: Allowed, handler: crate::list_prefs::view_save_post },
    Route { method: "POST", path: "/api/column-preset-master", lan: Allowed, handler: crate::column_prefs::preset_save_post },
    Route { method: "POST", path: "/api/column-preset-master/update", lan: Allowed, handler: crate::column_prefs::preset_update_post },
    Route { method: "POST", path: "/api/column-preset-master/delete", lan: Allowed, handler: crate::column_prefs::preset_delete_post },
    Route { method: "POST", path: "/api/display-rule-master", lan: Allowed, handler: crate::column_prefs::rule_save_post },
    Route { method: "POST", path: "/api/display-rule-master/delete", lan: Allowed, handler: crate::column_prefs::rule_delete_post },
    Route { method: "POST", path: "/api/schedule-column-master", lan: Allowed, handler: crate::schedule_display::column_save_post },
    Route { method: "POST", path: "/api/schedule-content-master", lan: Allowed, handler: crate::schedule_display::content_save_post },
    Route { method: "POST", path: "/api/column-layout-master", lan: Allowed, handler: crate::column_layout::save_post },
    Route { method: "POST", path: "/api/column-layout-master/scope", lan: Allowed, handler: crate::column_layout::scope_post },
    Route { method: "POST", path: "/api/operation-item-master/layout", lan: Allowed, handler: crate::operation_layout::layout_post },
    Route {
        method: "POST",
        path: "/api/operation-item-master/record-layout",
        lan: Allowed,
        handler: crate::operation_layout::record_layout_post,
    },
    Route { method: "POST", path: "/api/operation-item-master/group", lan: Allowed, handler: crate::operation_layout::group_post },
    // ダッシュボードの組み・セット・外した組み込み（§9.795）
    Route { method: "GET", path: "/api/dashboards", lan: Anyone, handler: crate::dash_store::layouts_get },
    Route { method: "POST", path: "/api/dashboards", lan: Allowed, handler: crate::dash_store::layouts_post },
    Route { method: "PUT", path: "/api/dashboards/{id}", lan: Allowed, handler: crate::dash_store::layouts_put },
    Route { method: "DELETE", path: "/api/dashboards/{id}", lan: Allowed, handler: crate::dash_store::layouts_delete },
    Route { method: "PUT", path: "/api/dashboards-hidden", lan: Allowed, handler: crate::dash_store::hidden_put },
    Route { method: "GET", path: "/api/dashboard-sets", lan: Anyone, handler: crate::dash_store::sets_get },
    Route { method: "POST", path: "/api/dashboard-sets", lan: Allowed, handler: crate::dash_store::sets_post },
    Route { method: "PUT", path: "/api/dashboard-sets/{id}", lan: Allowed, handler: crate::dash_store::sets_put },
    Route { method: "DELETE", path: "/api/dashboard-sets/{id}", lan: Allowed, handler: crate::dash_store::sets_delete },
    Route { method: "POST", path: "/api/dashboard/query", lan: Anyone, handler: crate::dash_api::query_post },
    Route { method: "POST", path: "/api/dashboard/fields", lan: Anyone, handler: crate::dash_api::fields_post },
    Route { method: "GET", path: "/api/dashboard/sources", lan: Anyone, handler: crate::dash_api::sources_get },
    Route { method: "GET", path: "/api/dashboard/equip-tree", lan: Anyone, handler: crate::dash_api::tree_get },
    Route { method: "GET", path: "/api/masters/equipgroups", lan: Anyone, handler: crate::dash_api::groups_get },
    Route { method: "POST", path: "/api/masters/equipgroups", lan: Allowed, handler: crate::dash_api::groups_post },
    Route { method: "POST", path: "/api/masters/equipgroups/update", lan: Allowed, handler: crate::dash_api::groups_update },
    Route { method: "POST", path: "/api/masters/equipgroups/delete", lan: Allowed, handler: crate::dash_api::groups_delete },
    Route { method: "POST", path: "/api/schedule/calendar", lan: Allowed, handler: crate::config_master::calendar_post },
    Route { method: "POST", path: "/api/schedule/shift-pattern-master", lan: Allowed, handler: crate::config_master::pattern_post },
    Route {
        method: "POST",
        path: "/api/schedule/shift-pattern-master/delete",
        lan: Allowed,
        handler: crate::config_master::pattern_delete_post,
    },
    Route { method: "POST", path: "/api/schedule/load-factors/override", lan: Allowed, handler: crate::config_master::override_post },
    Route { method: "POST", path: "/api/roll-master", lan: Allowed, handler: crate::roll::register_post },
    Route { method: "POST", path: "/api/roll-master/update", lan: Allowed, handler: crate::roll::update_post },
    Route { method: "POST", path: "/api/roll-master/import", lan: Allowed, handler: crate::roll::import_post },
    Route { method: "POST", path: "/api/roll-master/delete-all", lan: Allowed, handler: crate::roll::delete_all_post },
    Route { method: "POST", path: "/api/roll-master/delete", lan: Allowed, handler: crate::roll::delete_post },
    // 共有の見張り・編集セッション（§9.791）
    Route { method: "GET", path: "/api/schedule/sync-status", lan: Anyone, handler: crate::schedule_watcher::status_get },
    Route { method: "GET", path: "/api/schedule/news", lan: Anyone, handler: crate::schedule_watcher::news_get },
    Route { method: "POST", path: "/api/schedule/sync-now", lan: Anyone, handler: crate::schedule_watcher::now_post },
    Route { method: "GET", path: "/api/schedule/lock-status", lan: Anyone, handler: crate::schedule_watcher::lock_get },
    Route { method: "POST", path: "/api/schedule/keep/wake", lan: Anyone, handler: crate::schedule_keep::wake_post },
    Route { method: "GET", path: "/api/schedule/session-status", lan: Anyone, handler: crate::schedule_sessions::status_get },
    Route { method: "GET", path: "/api/schedule/sessions", lan: Anyone, handler: crate::schedule_sessions::all_get },
    Route { method: "POST", path: "/api/schedule/session/acquire", lan: Allowed, handler: crate::schedule_sessions::take_post },
    Route { method: "POST", path: "/api/schedule/session/heartbeat", lan: Allowed, handler: crate::schedule_sessions::heartbeat_post },
    Route { method: "POST", path: "/api/schedule/session/take-over", lan: Allowed, handler: crate::schedule_sessions::seize_post },
    Route { method: "POST", path: "/api/schedule/session/release", lan: Allowed, handler: crate::schedule_sessions::drop_post },
    Route { method: "GET", path: "/api/schedule/plan", lan: Anyone, handler: crate::plan_live::plan_get },
    // 予定を書く7本・運用モード・書込役（§9.792）
    Route { method: "POST", path: "/api/schedule/plan/add", lan: Allowed, handler: crate::plan_change::post },
    Route { method: "POST", path: "/api/schedule/plan/update", lan: Allowed, handler: crate::plan_change::post },
    Route { method: "POST", path: "/api/schedule/plan/delete", lan: Allowed, handler: crate::plan_change::post },
    Route { method: "POST", path: "/api/schedule/plan/reorder", lan: Allowed, handler: crate::plan_change::post },
    Route { method: "POST", path: "/api/schedule/plan/batch", lan: Allowed, handler: crate::plan_change::post },
    Route { method: "POST", path: "/api/schedule/plan/start", lan: Allowed, handler: crate::plan_change::post },
    Route { method: "POST", path: "/api/schedule/plan/progress", lan: Allowed, handler: crate::plan_change::post },
    Route { method: "POST", path: "/api/schedule/run-mode", lan: Allowed, handler: crate::plan_change::run_mode_post },
    Route { method: "GET", path: "/api/schedule/owner-status", lan: Anyone, handler: crate::schedule_owner::status_get },
    Route { method: "POST", path: "/api/schedule/owner-probe", lan: No, handler: crate::schedule_owner::probe_post },
    Route { method: "POST", path: "/api/schedule/owner-take", lan: No, handler: crate::schedule_owner::take_post },
    // 予定を読む残り3つ（換算係数・俯瞰ボード・過去履歴・§9.784）
    Route { method: "GET", path: "/api/schedule/load-factors", lan: Anyone, handler: crate::schedule_read::load_factors_get },
    Route { method: "GET", path: "/api/schedule/overview", lan: Anyone, handler: crate::schedule_read::overview_get },
    Route { method: "GET", path: "/api/schedule/history", lan: Anyone, handler: crate::schedule_history::history_get },
    // データソースの一覧（`DBS` は起動時に1回だけ作る・§9.653）
    Route { method: "GET", path: "/api/catalog", lan: Anyone, handler: crate::datasource::catalog_get },
    Route { method: "GET", path: "/api/path-config-master", lan: Allowed, handler: crate::path_config_read::path_config_get },
    Route { method: "GET", path: "/api/data-source-master", lan: Allowed, handler: crate::path_config_read::data_source_get },
    Route { method: "GET", path: "/api/browse-path", lan: No, handler: crate::path_config_read::browse_get },
    Route { method: "GET", path: "/api/storage-layout", lan: No, handler: crate::storage_layout::layout_get },
    Route { method: "POST", path: "/api/storage-layout/local-config", lan: No, handler: crate::storage_layout::local_config_post },
    Route { method: "POST", path: "/api/storage-layout/prepare", lan: No, handler: crate::storage_layout::prepare_post },
    Route { method: "POST", path: "/api/data-source-master/probe", lan: No, handler: crate::path_config_read::probe_post },
    Route { method: "POST", path: "/api/path-config-master", lan: No, handler: crate::path_config_write::settings_post },
    Route { method: "POST", path: "/api/data-source-master", lan: No, handler: crate::path_config_write::source_post },
    Route { method: "POST", path: "/api/data-source-master/update", lan: No, handler: crate::path_config_write::source_update_post },
    Route { method: "POST", path: "/api/data-source-master/delete", lan: No, handler: crate::path_config_write::source_delete_post },
    // 一覧の「表の名前」と「列の名前」（読むのは写し・§9.654）
    Route { method: "GET", path: "/api/tables", lan: Anyone, handler: crate::tables::tables_get },
    Route { method: "GET", path: "/api/table-columns", lan: Anyone, handler: crate::tables::columns_get },
    Route { method: "GET", path: "/api/table", lan: Anyone, handler: crate::tableview::table_get },
    // 一覧の Excel 出力（渡された値を詰めて返すだけ＝読むだけ・§9.660）
    Route { method: "POST", path: "/api/table/export-xlsx", lan: Anyone, handler: crate::xlsx::export_post },
    Route { method: "GET", path: "/api/table/slicer", lan: Anyone, handler: crate::tabledata::slicer_get },
    // 品質データ分析・接続の診断・結合の下調べ（どれも読むだけ・§9.785）
    Route { method: "GET", path: "/api/quality/analysis", lan: Anyone, handler: crate::quality_analysis::analysis_get },
    Route { method: "GET", path: "/api/db-diagnose", lan: Allowed, handler: crate::source_read::diagnose_get },
    // クエリ結合マスタ（読む側＝§9.786・書く側と起動の引き継ぎ＝§9.804）
    Route { method: "GET", path: "/api/query-join-master", lan: Anyone, handler: crate::join_master::list_get },
    Route { method: "POST", path: "/api/query-join-master", lan: Allowed, handler: crate::join_write::register_post },
    Route { method: "POST", path: "/api/query-join-master/update", lan: Allowed, handler: crate::join_write::update_post },
    Route { method: "POST", path: "/api/query-join-master/delete", lan: Allowed, handler: crate::join_write::delete_post },
    Route { method: "POST", path: "/api/query-join-master/builtin", lan: Allowed, handler: crate::join_write::builtin_post },
    Route { method: "POST", path: "/api/query-join-master/probe", lan: Anyone, handler: crate::join_master::probe_post },
    Route { method: "GET", path: "/api/query-join/keys", lan: Anyone, handler: crate::source_read::join_keys_get },
    Route { method: "POST", path: "/api/query-join/resolve", lan: Anyone, handler: crate::source_read::join_resolve_post },
    // 共有 DB の写しの状態を読む2つ（控えを書くのは写す係の mirror_service.rs・§9.651）
    Route { method: "GET", path: "/api/db-mirror", lan: Anyone, handler: crate::mirror::api_get },
    Route { method: "GET", path: "/api/db-mirror/source", lan: Anyone, handler: crate::mirror::source_get },
    // 写す係への「再読込」（§9.664）
    Route { method: "POST", path: "/api/db-mirror/refresh", lan: Anyone, handler: crate::mirror_service::refresh_post },
    // 共有マスタの書込サイクル（錠・取り込み・押し出し。書き手は master_cycle.rs の1か所・§9.673）
    // 終わるときの片付け: 書込役をやめ、編集セッションを手放す（§9.792）
    // RNE 抽出の状態と手動実行（§9.810）
    Route { method: "GET", path: "/api/rne-extract/status", lan: Anyone, handler: crate::rne::status_get },
    Route { method: "POST", path: "/api/rne-extract/run", lan: No, handler: crate::rne::run_post },
    // 在席のファイルを書く側（自分の在席と接続の記録。書き手は presence_write.rs の1か所・§9.676）
    // 現在のアクセスモード（持つのはここの1か所・§9.717）
];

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

/// 版の付かない答えは毎回取り直させる（API の古い答えを見せない）。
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

/// 表に無い道の答え。口（`/api/`・`/__core/`）は画面の `api()` が読む JSON（`no_route` なら画面が「開き直す」を案内する）、それ以外は人が読む1行。
pub fn not_found(ask: &Ask) -> Reply {
    let why = format!("この道はありません: {} {}", ask.method, ask.path);
    if ask.path.starts_with("/api/") || ask.path.starts_with("/__") {
        return with_default_cache(error_reply(404, "no_route", &why));
    }
    with_default_cache(Reply {
        status: 404,
        headers: vec![("Content-Type".into(), "text/plain; charset=utf-8".into())],
        body: why.into_bytes(),
    })
}

/// 表の決まり（重ならない・道の形）。網と `cargo test` が見る。
pub fn check(table: &[Route]) -> Result<(), String> {
    for (i, r) in table.iter().enumerate() {
        if !r.path.starts_with('/') {
            return Err(format!("道は / で始める: {}", r.path));
        }
        if !matches!(r.method, "GET" | "POST" | "PUT" | "DELETE" | "PATCH") {
            return Err(format!("知らないメソッド: {} {}", r.method, r.path));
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
        let dup = [
            Route { method: "GET", path: "/api/x", lan: Anyone, handler: h },
            Route { method: "GET", path: "/api/x", lan: Anyone, handler: h },
        ];
        assert!(check(&dup).unwrap_err().contains("2行"));
        assert!(check(&[Route { method: "GET", path: "api/x", lan: Anyone, handler: h }]).is_err());
        assert!(check(&[Route { method: "HEAD", path: "/api/x", lan: Allowed, handler: h }]).is_err());
    }

    #[test]
    fn production_table_is_sound() {
        check(ROUTES).unwrap();
    }

    /// 途中で止まっても窓は落ちず、500 の答えになる。
    #[test]
    fn a_panic_becomes_500_not_a_crash() {
        fn boom(_: &Ask) -> Reply {
            panic!("試しに止まる")
        }
        let r = run(&Route { method: "GET", path: "/api/boom", lan: Anyone, handler: boom }, &ask("GET", "/api/boom"));
        assert_eq!(r.status, 500);
        assert!(String::from_utf8_lossy(&r.body).contains("rust_panic"));
    }

    fn ask<'a>(method: &'a str, path: &'a str) -> Ask<'a> {
        Ask { method, path, query: "", headers: vec![], body: b"" }
    }

    #[test]
    fn an_unknown_path_says_so() {
        let r = crate::answer(&ask("GET", "/api/not-here"));
        assert_eq!((r.status, r.header("Cache-Control").is_some()), (404, true));
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&r.body).unwrap()["kind"], "no_route");
        assert_eq!(crate::answer(&ask("POST", "/__core/ping")).status, 404, "メソッドが違えば表に無い");
        assert_eq!(crate::answer(&ask("GET", "/__core/ping")).status, 200);
        assert!(crate::answer(&ask("GET", "/nowhere")).header("Content-Type").unwrap().starts_with("text/plain"));
    }
}
