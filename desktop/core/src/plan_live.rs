//! 予定の応答の本番の材料（P5(am)・§9.722）。[`crate::plan_service::Env`] を、実際の置き場・写し・マスタ・この端末の権限で満たす。
//!
//! 読むだけ。共有の予定の写しは取り直さない（取り直した後の作業コピーを開く）。測定の記録は写しから読む（写しが無い他の端末の分は入れない）。
//! この端末の名乗りは環境変数とホスト名の出どころ（`pc_candidates`）から決め、設定の PC 名があればそれが先。

use crate::lot_equipment::Rows;
use crate::lot_identity::Conf;
use crate::match_io::{work_key, DbsResolve, Matcher};
use crate::plan_service::Env;
use crate::{access_repo, datasource, env, master, mirror_service, paths, query_join};
use chrono::{Local, NaiveDateTime};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub(crate) const CACHE_NAME: &str = "schedule_cache.sqlite3";
const SYNC_KEY: &str = "schedule_source_sync";

pub struct Live<'a> {
    matcher: Matcher<'a>,
    /// 起動直後、ほかの端末の記録を取り込み終えるのを待たずに前回の写しで答える（予定を**見せる**口だけ・§9.829）。
    at_once: bool,
}

impl<'a> Live<'a> {
    pub fn new(resolve: &'a DbsResolve, work_key: &'a str) -> Self {
        Live { matcher: Matcher::new(resolve, work_key), at_once: false }
    }

    /// 後で読み直す画面（`provisional=1`）には、待たせずに前回の写しで答える。1度も写せていない端末は待つ（実績の無い予定を見せない）。
    pub fn for_screen(mut self, ask: &crate::Ask) -> Self {
        let wants = crate::query::get(ask.query, "provisional").as_deref() == Some("1");
        self.at_once = wants && mirror_service::settling() && !crate::records_read::uncopied();
        self
    }
}

fn open_ro(p: &Path) -> Option<Connection> {
    p.exists().then(|| read_only(p).ok()).flatten()
}

fn read_only(p: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI)
}

/// この端末の測定データ（`db_access.MEAS_DB` と同じ答え）。
pub(crate) fn meas_db(root: &Path) -> PathBuf {
    paths::configured_path(root, "records_db_path", &paths::std_env)
        .and_then(|p| paths::resolve_db_file(&p.to_string_lossy(), "records.sqlite3"))
        .unwrap_or_else(|| {
            paths::resolve_local_db(root, &paths::std_env, "records.sqlite3", &["測定データ.sqlite3", "Measurement.sqlite3"])
        })
}

/// 共通設定で決めた PC 名（無ければ空）。
fn pc_override() -> String {
    let cfg = crate::master::path_config(env::root().unwrap_or(Path::new(".")), &paths::std_env);
    master::path_config_value(&cfg, "pc_name").unwrap_or_default()
}

/// この端末の名乗りの出どころ（設定 → OS のホスト名 → 環境変数の順）。
pub(crate) fn pc_candidates() -> crate::identity::Candidates {
    let env_of = |k: &str| std::env::var(k).unwrap_or_default();
    let host = crate::os_names::host();
    let etc = std::fs::read_to_string("/etc/hostname").map(|s| s.trim().to_string()).unwrap_or_default();
    vec![
        ("設定（共通設定のPC名）".into(), json!(pc_override())),
        ("socket.gethostname()".into(), json!(host)),
        ("COMPUTERNAME".into(), json!(env_of("COMPUTERNAME"))),
        ("HOSTNAME".into(), json!(env_of("HOSTNAME"))),
        ("/etc/hostname".into(), json!(etc)),
    ]
}

/// ログイン ID の出どころ（OS が答えるユーザー名 → 環境変数）。権限の照合に使う値なので、設定で名乗り直せるようにはしない（§9.272）。
pub(crate) fn login_values() -> Vec<Value> {
    if let Some(p) = crate::peer::now() {
        return vec![json!(p.login)]; // ブラウザの相手（§9.835）
    }
    let mut v = vec![json!(crate::os_names::user())];
    v.extend(["USERNAME", "USER", "LOGNAME"].iter().map(|k| json!(std::env::var(k).unwrap_or_default())));
    v
}

impl Env for Live<'_> {
    fn shared(&self) -> Option<Connection> {
        let root = env::root()?;
        open_ro(&paths::work_dir(root, &paths::std_env).join(CACHE_NAME))
    }
    fn shared_there(&self) -> bool {
        env::root().is_some_and(|root| paths::work_dir(root, &paths::std_env).join(CACHE_NAME).exists())
    }
    fn master(&self) -> Option<Connection> {
        master::open(&datasource::dbs()?.master_path).ok()
    }
    fn backup_rows(&self) -> Vec<Value> {
        crate::records_read::merged_rows()
    }
    fn records(&self) -> std::sync::Arc<crate::record_facts::Facts> {
        if !self.at_once {
            mirror_service::settled(); // 書く側・数える側は、前回の起動の写しで決めない
        }
        crate::record_facts::live()
    }
    fn records_pending(&self) -> bool {
        self.at_once && mirror_service::settling()
    }
    fn records_note(&self, equipment: &str) -> String {
        crate::records_read::plan_note(equipment)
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
        crate::access_service::mode()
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
    let info = pc_info();
    let login = crate::identity::current_login_id(&login_values);
    let flags = flags_of(&login, info.get("name").unwrap_or(&Value::Null));
    match crate::peer::now() {
        Some(p) if !p.allowed => crate::peer::look_only(flags),
        _ => flags,
    }
}

/// 名乗り（ログイン ID・PC 名）からの権限。書込役が、頼んだ端末の権限を引くのにも使う。
pub(crate) fn flags_of(login: &Value, pc: &Value) -> Value {
    match datasource::dbs().filter(|d| d.master_path.exists()).map(|d| read_only(&d.master_path)) {
        Some(Ok(c)) => access_repo::permission_flags(&c, login, pc),
        Some(Err(e)) => access_repo::unread_flags(&e.to_string()),
        None => crate::roles::default_permission_flags(),
    }
}

/// この端末の名乗り（ログイン ID・PC 名）。
pub(crate) fn me() -> (String, String) {
    let info = pc_info();
    let login = crate::identity::current_login_id(&login_values);
    (crate::pyish::py_str_or_empty(&login), crate::pyish::py_str_or_empty(info.get("name").unwrap_or(&Value::Null)))
}

/// この端末の素性（名前・出どころ・試した順）。共通設定で名乗り直したら、その場で効く（再起動を待たせない）。
pub(crate) fn pc_info() -> Value {
    if let Some(p) = crate::peer::now() {
        return json!({"name": p.pc, "source": "ブラウザの登録", "tried": []});
    }
    names().info(&pc_override, &pc_candidates)
}

/// この端末の PC 名は起動から1つだけ覚える。
fn names() -> &'static crate::identity::PcNames {
    static N: std::sync::OnceLock<crate::identity::PcNames> = std::sync::OnceLock::new();
    N.get_or_init(crate::identity::PcNames::new)
}

/// 本番の材料で答える（`GET /api/schedule/plan`）。
pub fn plan_get(ask: &crate::Ask) -> crate::Reply {
    let resolve = DbsResolve;
    let wk = work_key();
    let live = Live::new(&resolve, &wk).for_screen(ask);
    crate::plan_service::answer(&live, ask)
}
