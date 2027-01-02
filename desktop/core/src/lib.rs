//! WaveLog の業務（画面が呼ぶ口の全部・裏の周回・DB の読み書き）。
//!
//! **窓（Tauri）を知らない**——Linux で `cargo test` が全部回る。窓（`desktop/src`）と、開発と網のための HTTP の入口
//! （`bin/serve.rs`）の両方が、同じ [`answer`] を通して答える（入口で答えが変わらない）。
//!
//! 答える道はルートの表（[`routes::ROUTES`]）の1箇所。前は Python（Flask）が答えていた（移した経緯は docs/RUST_MIGRATION_PLAN.md・§9.812）。

pub mod access_calc;
pub mod access_repo;
pub mod access_service;
pub mod access_state;
pub mod actual_lookup;
pub mod actual_source;
pub mod actuals_read;
pub mod app_icon;
pub mod app_shortcut;
pub mod app_update;
pub mod app_update_http;
pub mod atomic_io;
pub mod bladeset_log;
pub mod bladeset_parts;
pub mod bladeset_read;
pub mod bladeset_rules;
pub mod boot_report;
pub mod broken_db;
pub mod browsers;
pub mod build_info;
pub mod bundle;
pub mod changelog;
pub mod choice_link;
pub mod choice_usage;
pub mod cleanup;
pub mod column_layout;
pub mod column_prefs;
pub mod config_master;
pub mod dash_abc;
pub mod dash_aggregate;
pub mod dash_answer;
pub mod dash_api;
pub mod dash_equip;
pub mod dash_keys;
pub mod dash_layout;
pub mod dash_material;
pub mod dash_ops;
pub mod dash_pivot;
pub mod dash_sources;
pub mod dash_store;
pub mod dash_work;
pub mod dashboard_master;
pub mod datasource;
pub mod demo_seed;
pub mod display_rules;
pub mod edit_levels;
pub mod env;
pub mod equip_servers;
pub mod equipment_master;
pub mod finish_columns;
pub mod http_door;
pub mod identity;
pub mod index;
pub mod join_master;
pub mod join_write;
pub mod lan;
pub mod lf_model;
pub mod life;
pub mod line_ops;
pub mod lnk;
pub mod load_factor;
pub mod log_file;
pub mod logs;
pub mod lot_equipment;
pub mod lot_identity;
pub mod master;
pub mod master_cycle;
pub mod master_guard;
pub mod master_http;
pub mod master_lock;
pub mod master_service;
pub mod master_sync;
pub mod master_tables;
pub mod master_watcher;
pub mod master_write;
pub mod match_io;
pub mod measure_context;
pub mod mirror;
pub mod mirror_copy;
pub mod mirror_service;
pub mod mirror_state;
pub mod mirror_targets;
pub mod navigator;
pub mod os_names;
pub mod owner_wire;
pub mod path_config_read;
pub mod path_config_write;
pub mod paths;
pub mod peer;
pub mod plan_change;
pub mod plan_estimate;
pub mod plan_live;
pub mod plan_prep;
pub mod plan_read;
pub mod plan_response;
pub mod plan_service;
pub mod plan_spec;
pub mod presence_admin;
pub mod presence_calc;
pub mod presence_files;
pub mod presence_service;
pub mod presence_write;
pub mod quality_analysis;
pub mod query;
pub mod query_join;
pub mod record_facts;
pub mod records_export;
pub mod records_place;
pub mod records_plan;
pub mod records_read;
pub mod records_store;
pub mod report_block;
pub mod report_block_read;
pub mod report_sample;
pub mod rne;
pub mod rne_extract;
pub mod roles;
pub mod roll;
pub mod routes;
pub mod row_style;
pub mod schedule_actuals;
pub mod schedule_calendar;
pub mod schedule_cycle;
pub mod schedule_display;
pub mod schedule_estimate;
pub mod schedule_expand;
pub mod schedule_fetch;
pub mod schedule_history;
pub mod schedule_keep;
pub mod schedule_lookback;
pub mod schedule_owner;
pub mod schedule_placer;
pub mod schedule_plan;
pub mod schedule_plan_write;
pub mod schedule_read;
pub mod schedule_repo;
pub mod schedule_sessions;
pub mod schedule_settle;
pub mod schedule_snapshot;
pub mod schedule_state;
pub mod schedule_strict;
pub mod schedule_unplanned;
pub mod schedule_view;
pub mod schedule_watch;
pub mod schedule_watcher;
pub mod server_update;
pub mod source_capability;
pub mod source_read;
pub mod sqlfn;
pub mod startup;
pub mod statics;
pub mod stop_master;
pub mod stop_minutes;
pub mod stop_read;
pub mod stop_rules;
pub mod storage_calc;
pub mod storage_layout;
pub mod table_def;
pub mod tabledata;
pub mod tables;
pub mod tableview;
pub mod terminal;
pub mod xlsx;
pub mod xlsx_read;
pub mod zip_read;

// 純粋な関数。前の版（Python）と同じ答えかは試験表（tests/fixtures/parity）が見る（§9.634）
pub mod access_master;
pub mod datetext;
pub mod filter_preset;
pub mod filter_sql;
pub mod flags;
pub mod formula;
pub mod list_prefs;
pub mod list_read;
pub mod num_expr;
pub mod operation_choice;
pub mod operation_item;
pub mod operation_layout;
pub mod operation_read;
pub mod pyish;
pub mod rule_cells;
pub mod safe_regex;
pub mod sort_order;
pub mod textnorm;

use serde_json::{json, Value};

/// 答え（HTTP の答えと同じ中身）。
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    /// JSON の答え。
    pub fn json(status: u16, v: &Value) -> Reply {
        Reply { status, headers: vec![("Content-Type".into(), "application/json".into())], body: serde_json::to_vec(v).unwrap_or_default() }
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// 問い合わせ（窓・HTTP の入口が受けた問い合わせを、そのまま渡す形）。
pub struct Ask<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub query: &'a str,
    pub headers: Vec<(String, String)>,
    pub body: &'a [u8],
}

impl Ask<'_> {
    /// 見出しの値（無ければ空）。
    pub fn header(&self, name: &str) -> &str {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map_or("", |(_, v)| v)
    }
}

/// 1つの問い合わせに答える（答えを決めるのはここの1箇所）。
pub fn answer(ask: &Ask) -> Reply {
    match routes::find(routes::ROUTES, ask.method, ask.path) {
        Some(r) => routes::run(r, ask),
        None => routes::not_found(ask),
    }
}

/// アプリを始める（置き場を決めた後に、窓の exe と HTTP の入口が1回ずつ呼ぶ）。どれも失敗しても起動は止めない。
/// 終わるときは [`life::end`]。
pub fn start() {
    life::begin(); // 起動の記録・前の置き場の DB の取り込み（マスタを開く前に・§9.812）
    startup::start(); // マスタの用意（読み先を決める前に・§9.806）
    access_service::start(); // この端末の名乗りとアクセスモード（マスタの権限から・§9.808）
    master_watcher::start(); // ほかの PC が直したマスタの取り込み（§9.930）
    storage_layout::start(); // いま効いている置き場を決めておく
    mirror_service::start(); // 共有の写し
    record_facts::start(); // 測定の記録の材料を先に作っておく（§9.829）
    log_file::start(); // 大きくなったログの世代を送る
    cleanup::start(); // 作り直せるファイルの掃除
    schedule_watcher::start(); // 共有の予定の見張り
    schedule_owner::start(); // 書込役
    schedule_keep::start(); // 当たった実績を予定へ残す見回り
    rne::start(); // RNE 抽出の周回（§9.810）
    lan::start(); // ほかの PC のブラウザの受け口（設定した PC だけ・§9.836）
    equip_servers::start(); // 設備のサーバーの目印（受け口を開けた PC だけ・§9.838）
    app_shortcut::start(); // 前の起動アイコンの付け替え（窓の中だけ）
}

/// 答えられるかの確かめ（`GET /__core/ping`）。
pub fn ping(_ask: &Ask) -> Reply {
    Reply::json(200, &json!({"ok": true, "by": "rust"}))
}

/// 誤りの答え（画面の `api()` が読む形 `{"error", "kind"}`）。
pub fn error_reply(status: u16, kind: &str, message: &str) -> Reply {
    Reply::json(status, &json!({"error": message, "kind": kind}))
}
