//! 予定の応答の本番の材料（P5(am)・§9.722）。[`crate::plan_service::Env`] を、実際の置き場・写し・マスタ・この端末の権限で満たす。
//!
//! 読むだけ。共有の予定の写しは取り直さない（Python が取った作業コピーを開く）。測定の記録は写しから読む（写しが無い他の端末の分は入れない）。
//! この端末の名乗りは環境変数とホスト名の出どころ（`pc_candidates`）から決め、設定の PC 名があればそれが先。**まだ誰も呼ばない**。

use crate::lot_equipment::Rows;
use crate::lot_identity::Conf;
use crate::match_io::{work_key, DbsResolve, Matcher};
use crate::plan_service::Env;
use crate::{access_repo, access_state, datasource, env, master, mirror, mirror_service, paths, query_join, records_plan, schedule_repo};
use chrono::{Local, NaiveDateTime};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const CACHE_NAME: &str = "schedule_cache.sqlite3";
const SYNC_KEY: &str = "schedule_source_sync";

pub struct Live<'a> {
    matcher: Matcher<'a>,
}

impl<'a> Live<'a> {
    pub fn new(resolve: &'a DbsResolve, work_key: &'a str) -> Self {
        Live { matcher: Matcher::new(resolve, work_key) }
    }
}

fn open_ro(p: &Path) -> Option<Connection> {
    p.exists().then(|| Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI).ok()).flatten()
}

/// この端末の測定データ（`db_access.MEAS_DB` と同じ答え）。
pub(crate) fn meas_db(root: &Path) -> PathBuf {
    paths::configured_path(root, "records_db_path", &paths::std_env)
        .and_then(|p| paths::resolve_db_file(&p.to_string_lossy(), "records.sqlite3"))
        .unwrap_or_else(|| {
            paths::resolve_local_db(root, &paths::std_env, "records.sqlite3", &["測定データ.sqlite3", "Measurement.sqlite3"])
        })
}

/// この端末の名乗りの出どころ（設定 → ホスト名 → 環境変数の順・`access_mode._pc_name_candidates` の写し）。
pub(crate) fn pc_candidates() -> crate::identity::Candidates {
    let env_of = |k: &str| std::env::var(k).unwrap_or_default();
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").map(|s| s.trim().to_string()).unwrap_or_default();
    let etc = std::fs::read_to_string("/etc/hostname").map(|s| s.trim().to_string()).unwrap_or_default();
    let over = crate::master::path_config(env::root().unwrap_or(Path::new(".")), &paths::std_env);
    let over = master::path_config_value(&over, "pc_name").unwrap_or_default();
    vec![
        ("設定（共通設定のPC名）".into(), json!(over)),
        ("socket.gethostname()".into(), json!(host)),
        ("COMPUTERNAME".into(), json!(env_of("COMPUTERNAME"))),
        ("HOSTNAME".into(), json!(env_of("HOSTNAME"))),
        ("/etc/hostname".into(), json!(etc)),
    ]
}

/// OS が答えるユーザー名（`getpass.getuser()` の最後の道＝passwd。Windows は環境変数の `USERNAME` で足りる）。
fn passwd_user() -> String {
    let uid = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("Uid:").and_then(|r| r.split_whitespace().next().map(str::to_string))))
        .unwrap_or_default();
    std::fs::read_to_string("/etc/passwd")
        .ok()
        .and_then(|t| {
            t.lines().find_map(|l| {
                let f: Vec<&str> = l.split(':').collect();
                (f.len() > 2 && f[2] == uid).then(|| f[0].to_string())
            })
        })
        .unwrap_or_default()
}

pub(crate) fn login_values() -> Vec<Value> {
    let mut v: Vec<Value> = ["USERNAME", "USER", "LOGNAME"].iter().map(|k| json!(std::env::var(k).unwrap_or_default())).collect();
    v.insert(0, json!(passwd_user())); // Python は `os.getlogin()`→`getpass.getuser()`→環境変数の順
    v
}

impl Env for Live<'_> {
    fn shared(&self) -> Option<Connection> {
        let root = env::root()?;
        open_ro(&paths::work_dir(root, &paths::std_env).join(CACHE_NAME))
    }
    fn master(&self) -> Option<Connection> {
        master::open(&datasource::dbs()?.master_path).ok()
    }
    fn backup_rows(&self) -> Vec<Value> {
        let Some(root) = env::root() else { return vec![] };
        let (share, export) = mirror_service::records_paths();
        let (files, targets, written) = mirror_service::service().records_inputs();
        let s = |p: &Path| p.to_string_lossy().into_owned();
        let files: Vec<String> = files.iter().map(|p| s(p)).collect();
        let paths_all = records_plan::paths_all(&files, Some(&s(&meas_db(root))), export.as_deref().map(s).as_deref());
        let targets: Vec<(String, String)> = targets.iter().map(|(k, p)| (k.clone(), s(p))).collect();
        let view = mirror_service::read_view();
        let read = |key: &str, remote: &str| -> Option<String> {
            match &view {
                Some((cache, true)) => mirror::copied(cache, key, remote).map(|p| s(&p)),
                _ => Some(remote.to_string()),
            }
        };
        let plan = records_plan::read_plan(&paths_all, &targets, &written, &read);
        let rows_of = |path: &str| -> Vec<Value> {
            open_ro(Path::new(path)).and_then(|c| schedule_repo::backup_file_rows(&c).ok()).unwrap_or_default()
        };
        records_plan::merged(&plan, share.as_deref().map(s).as_deref(), &rows_of)
    }
    fn conf(&self) -> Conf {
        crate::lot_identity::identity()
    }
    fn finish_defs(&self) -> Vec<Value> {
        let wk = work_key();
        query_join::all_definitions(&query_join::Live, false)
            .into_iter()
            .filter(|d| {
                d.get("purpose").and_then(Value::as_str) == Some("完了突合")
                    && (wk.is_empty() || d.get("left").and_then(Value::as_str) == Some(wk.as_str()))
            })
            .collect()
    }
    fn lookup(&self, detail: &Value, plan_row: &Value, defs: &[Value]) -> Value {
        self.matcher.lookup(detail, plan_row, defs)
    }
    fn lot_rows(&self) -> &dyn Rows {
        &self.matcher
    }
    fn now(&self) -> NaiveDateTime {
        Local::now().naive_local()
    }
    fn stamp(&self) -> String {
        Local::now().naive_local().format("%Y-%m-%dT%H:%M:%S%.6f").to_string()
    }
    fn mode(&self) -> String {
        let flags = self.flags();
        access_service_mode(&flags)
    }
    fn flags(&self) -> Value {
        live_flags()
    }
    fn prepare(&self) -> crate::plan_prep::Prep {
        let Some(root) = env::root() else { return crate::plan_prep::Prep::NotConfigured };
        crate::plan_prep::prepare_live(&master::path_config(root, &paths::std_env))
    }
    fn sync_raw(&self) -> Value {
        let Some(root) = env::root() else { return json!("") };
        let c = master::path_config(root, &paths::std_env);
        json!(master::path_config_value(&c, SYNC_KEY).unwrap_or_default())
    }
}

/// この端末の権限（名乗りは起動のあと覚えた PC 名とログイン ID・マスタは読み取り専用で開く。マスタが無ければ既定）。
pub(crate) fn live_flags() -> Value {
    let Some(d) = datasource::dbs() else { return crate::roles::default_permission_flags() };
    let info = names().resolve(false, &pc_candidates);
    let pc = info.get("name").cloned().unwrap_or(Value::Null);
    let login = crate::identity::current_login_id(None, &login_values);
    match open_ro(&d.master_path) {
        Some(c) => access_repo::permission_flags(&c, &login, &pc),
        None => crate::roles::default_permission_flags(),
    }
}

/// この端末の PC 名は起動から1つだけ覚える（Python の`_pc_name_cache`）。
pub(crate) fn names() -> &'static crate::identity::PcNames {
    static N: std::sync::OnceLock<crate::identity::PcNames> = std::sync::OnceLock::new();
    N.get_or_init(crate::identity::PcNames::new)
}

pub(crate) fn access_service_mode(flags: &Value) -> String {
    let (mode, started) = crate::access_service::current();
    if started {
        mode
    } else {
        access_state::initial_mode(flags).map(str::to_string).unwrap_or(mode)
    }
}

/// 本番の材料で答える（`GET /api/schedule/plan`）。
pub fn plan_get(ask: &crate::Ask) -> crate::Reply {
    let resolve = DbsResolve;
    let wk = work_key();
    let live = Live::new(&resolve, &wk);
    crate::plan_service::answer(&live, ask)
}
