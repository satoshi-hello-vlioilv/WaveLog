//! WaveLog の業務を Python から Rust へ移す先（計画は docs/RUST_MIGRATION_PLAN.md、土台は §9.633）。
//!
//! **窓（Tauri）も Windows も知らない**——Linux で `cargo test` が全部回る。窓（`desktop/src`）と、開発と網のための
//! HTTP の入口（`bin/serve.rs`）の両方が、同じ [`Core::answer`] を通して答える（入口で答えが変わらない）。
//!
//! 問い合わせの流れ（1箇所＝[`Core::answer`]）:
//!   1. ルートの表（[`routes::ROUTES`]）で「Rust が答える」ルート … Rust が答える
//!   2. 「影」のルート … Python が答え、Rust も同じ問い合わせに答えて違いを記録する（[`shadow`]）
//!   3. それ以外 … Python（窓では子の sidecar.py、HTTP の入口では内側の app.py）
//!
//! 移し終えたルートは表へ1行足し、Python の側を消す（同じ役目を2つ持たない）。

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
pub mod equipment_master;
pub mod finish_columns;
pub mod identity;
pub mod index;
pub mod join_master;
pub mod join_write;
pub mod lf_model;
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
pub mod records_export;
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
pub mod shadow;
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

// P1（§9.634）: Python から移した純粋な関数。答えが Python と同じかは試験表（tests/fixtures/parity）が見る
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
use std::path::PathBuf;

/// 答え（HTTP の答えと同じ中身）。
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    /// JSON の答え（Python の `jsonify` と同じ Content-Type）。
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

/// 表に無い問い合わせを答える係（いまは Python）。窓は子の sidecar.py、HTTP の入口は内側の app.py。
pub trait Backend: Send + Sync {
    fn ask(&self, ask: &Ask) -> Reply;
}

/// 中身（Python）から Rust を呼ぶ口（§9.661）。**Rust が答えるルートだけ**に答える——表に無い道を Python へ回すと、
/// 呼んだ側へ戻って詰まる（呼び返し）。窓は標準入出力の枠で、網と開発は HTTP の入口で、同じ口へ届く。
pub fn call(ask: &Ask) -> Reply {
    match routes::find(routes::ROUTES, ask.method, ask.path) {
        Some(r) if r.mode == routes::Mode::Serve => routes::run(r, ask),
        _ => error_reply(404, "not_in_core", &format!("Rust が答えるルートではありません: {} {}", ask.method, ask.path)),
    }
}

/// 裏の周回を始める（置き場を決めた後に、窓の exe と HTTP の入口が1回ずつ呼ぶ）。どれも失敗しても起動は止めない。
pub fn start_background() {
    startup::start(); // マスタの用意（読み先を決める前に・§9.806）
    access_service::start(); // この端末の名乗りとアクセスモード（マスタの権限から・§9.808）
    storage_layout::start(); // いま効いている置き場を決めておく
    mirror_service::start(); // 共有の写し
    log_file::start(); // 大きくなったログの世代を送る
    cleanup::start(); // 作り直せるファイルの掃除
    schedule_watcher::start(); // 共有の予定の見張り
    schedule_owner::start(); // 書込役
    schedule_keep::start(); // 当たった実績を予定へ残す見回り
    rne::start(); // RNE 抽出の周回（§9.810）
    app_shortcut::start(); // 前の起動アイコンの付け替え（窓の中だけ）
}

/// 呼べるかの確かめ（`GET /__core/ping`）。Python の `core_call` と枠の網が最初に呼ぶ。
pub fn ping(_ask: &Ask) -> Reply {
    Reply::json(200, &json!({"ok": true, "by": "rust"}))
}

/// 誤りの答え（画面の `api()` が読む形 `{"error", "kind"}`）。
pub fn error_reply(status: u16, kind: &str, message: &str) -> Reply {
    Reply::json(status, &json!({"error": message, "kind": kind}))
}

/// 誰が答えたか（`X-WaveLog-By` の字。自己診断・網・不具合の切り分けに使う）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Rust,
    Python,
}

impl By {
    pub fn word(self) -> &'static str {
        match self {
            By::Rust => "rust",
            By::Python => "python",
        }
    }
}

/// 移行の状態を答える道（物差しの口・`tests/rust_progress.py` と網が読む）。
pub const STATUS_PATH: &str = "/__rust/status";

/// 業務の入口。ルートの表と影の記録を持つ。
pub struct Core {
    pub table: &'static [routes::Route],
    pub shadow: shadow::ShadowLog,
    /// 影の Rust 側を答えのあとの裏の糸で走らせる（重い読みで利用者を待たせない）。試験は同期（数をすぐ見るため）。
    pub shadow_later: bool,
}

impl Core {
    /// 本番の表で作る。影の違いは `log_dir/shadow.jsonl` へ（`None` なら数えるだけ）。
    pub fn new(log_dir: Option<PathBuf>) -> Core {
        Core { table: routes::ROUTES, shadow: shadow::ShadowLog::new(log_dir.map(|d| d.join("shadow.jsonl"))), shadow_later: true }
    }

    /// 1つの問い合わせに答える（答えを決めるのはここの1箇所）。
    pub fn answer<B: Backend + ?Sized>(&self, ask: &Ask, fallback: &B) -> (Reply, By) {
        if ask.method == "GET" && ask.path == STATUS_PATH {
            return (Reply::json(200, &self.status()), By::Rust);
        }
        match routes::find(self.table, ask.method, ask.path) {
            Some(r) if r.mode == routes::Mode::Serve => (routes::run(r, ask), By::Rust),
            Some(r) => {
                let py = fallback.ask(ask);
                if self.shadow_later {
                    let (log, py2) = (self.shadow.share(), py.clone());
                    let own = (ask.method.to_string(), ask.path.to_string(), ask.query.to_string(), ask.headers.clone(), ask.body.to_vec());
                    std::thread::spawn(move || {
                        let a = Ask { method: &own.0, path: &own.1, query: &own.2, headers: own.3.clone(), body: &own.4 };
                        let rs = routes::run(r, &a);
                        log.record(r, &a, &py2, &rs);
                    });
                } else {
                    let rs = routes::run(r, ask);
                    self.shadow.record(r, ask, &py, &rs);
                }
                (py, By::Python)
            }
            None => match routes::gate(ask) {
                Some(no) => (no, By::Rust),
                None => (fallback.ask(ask), By::Python),
            },
        }
    }

    /// 移行の状態（表の顔ぶれ・Rust が書き手の事実・影の数）。
    pub fn status(&self) -> Value {
        let routes: Vec<Value> = self.table.iter().map(|r| json!({"method": r.method, "path": r.path, "mode": r.mode.word()})).collect();
        json!({
            "routes": routes,
            "serve": self.table.iter().filter(|r| r.mode == routes::Mode::Serve).count(),
            "shadow": self.shadow.counts(),
            "owns": routes::OWNS,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Py(AtomicUsize, Reply);
    impl Backend for Py {
        fn ask(&self, _: &Ask) -> Reply {
            self.0.fetch_add(1, Ordering::SeqCst);
            self.1.clone()
        }
    }

    fn ask<'a>(method: &'a str, path: &'a str) -> Ask<'a> {
        Ask { method, path, query: "", headers: vec![], body: b"" }
    }

    fn hello(_: &Ask) -> Reply {
        Reply::json(200, &json!({"a": 1, "b": [1, 2]}))
    }
    fn boom(_: &Ask) -> Reply {
        panic!("試しに止まる")
    }

    static TABLE: &[routes::Route] = &[
        routes::Route { method: "GET", path: "/api/rs", mode: routes::Mode::Serve, handler: hello },
        routes::Route { method: "GET", path: "/api/shadow/{id}", mode: routes::Mode::Shadow, handler: hello },
        routes::Route { method: "GET", path: "/api/boom", mode: routes::Mode::Serve, handler: boom },
    ];

    fn core() -> Core {
        Core { table: TABLE, shadow: shadow::ShadowLog::new(None), shadow_later: false }
    }

    #[test]
    fn each_kind_goes_to_its_place() {
        let c = core();
        let py = Py(AtomicUsize::new(0), Reply::json(200, &json!({"b": [1, 2], "a": 1})));
        let (r, by) = c.answer(&ask("GET", "/api/rs"), &py);
        assert_eq!((by, r.status, py.0.load(Ordering::SeqCst)), (By::Rust, 200, 0), "表で Rust のルートは Python を呼ばない");
        let (_, by) = c.answer(&ask("POST", "/api/rs"), &py);
        assert_eq!(by, By::Python, "メソッドが違えば表に無い");
        let (_, by) = c.answer(&ask("GET", "/api/none"), &py);
        assert_eq!(by, By::Python);
        let (r, by) = c.answer(&ask("GET", "/api/shadow/7"), &py);
        assert_eq!((by, r.body.clone()), (By::Python, py.1.body.clone()), "影は Python の答えを返す");
        assert_eq!(c.shadow.counts()["GET /api/shadow/{id}"], json!({"same": 1, "diff": 0}), "鍵の順だけ違う JSON は同じ");
    }

    #[test]
    fn a_panic_becomes_500_not_a_crash() {
        let c = core();
        let py = Py(AtomicUsize::new(0), Reply::json(200, &json!({})));
        let (r, by) = c.answer(&ask("GET", "/api/boom"), &py);
        assert_eq!((r.status, by), (500, By::Rust), "Rust の中で止まっても窓は落ちず 500 で返す");
        assert!(String::from_utf8_lossy(&r.body).contains("rust_panic"));
    }

    #[test]
    fn status_says_the_table() {
        let c = core();
        let py = Py(AtomicUsize::new(0), Reply::json(200, &json!({})));
        let (r, by) = c.answer(&ask("GET", STATUS_PATH), &py);
        let v: Value = serde_json::from_slice(&r.body).unwrap();
        assert_eq!((by, v["serve"].as_u64(), v["routes"].as_array().map(Vec::len)), (By::Rust, Some(2), Some(3)));
    }

    #[test]
    fn call_answers_only_what_rust_serves() {
        let ok = call(&ask("GET", "/__core/ping"));
        assert_eq!((ok.status, ok.header("Cache-Control").is_some()), (200, true));
        let no = call(&ask("GET", "/api/not-here"));
        assert_eq!(no.status, 404, "表に無い道は Python へ回さない（呼び返しで詰まる）");
        assert!(String::from_utf8_lossy(&no.body).contains("not_in_core"));
    }

    #[test]
    fn production_table_is_sound() {
        routes::check(routes::ROUTES).unwrap();
    }
}
