//! 起動のときにマスタへ書くこと（P4・§9.806・前は `db_access.bootstrap()`・`register_actual_folder()` と `services._masters()`）。
//!
//! 2つに分かれる。
//!   * [`run`] … 読み先（[`crate::datasource::dbs`]）を決める前に済ませる物。**この端末のファイルだけ**を触る
//!     1. パス設定・データソースの表と、既定の2件（1件も無いときだけ・一度きり）
//!     2. 旧い `config/local.json` に書いてあった運用設定をパス設定へ（一度きり）
//!     3. 実績の置き場（設備ごとのファイル）を1件（一度きり・デモでは入れない）
//!     4. 既定の2件に役割が入っていなければ補う（前の版の種は役割を書いていなかった）
//!   * [`settle`] … 裏の糸で続ける物。共有マスタの最初の取り込み → 設定系の表の用意と引き継ぎ → クエリ結合の引き継ぎ
//!
//! どれも何度呼んでも同じで、**失敗しても起動は止めない**（目印は成功したときだけ立ち、次の起動でもう一度試す）。

use crate::datasource::{default_sources, PURPOSE_ACTUAL, TABLE};
use crate::master::path_config_rows;
use crate::master_cycle::{Share, MIRROR};
use crate::master_http::tx;
use crate::mirror_service::app_log;
use crate::mirror_state::Level;
use crate::pyish::{py_str, py_strip};
use crate::report_block::set_path_config;
use crate::table_def::Fail;
use crate::{broken_db, path_config_write, paths};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{Map, Value};
use std::path::Path;
use std::sync::Mutex;

const SEEDED: &str = "__data_sources_seeded__";
const LEGACY_DONE: &str = "__legacy_json_migrated__";
const FOLDER_DONE: &str = "__actual_folder_registered__";
const SEED_BY: &str = "seed";
const LEGACY_BY: &str = "migrate:config/local.json";
const FOLDER_BY: &str = "migrate:actual-folder";
/// 実績の置き場（利用者の指示・§9.595）。登録したあとはほかのデータソースと同じで、画面から直せる。
pub const FOLDER: &str = r"\\Nlmsrvngy03\Read\【New】実績";
const FOLDER_PATTERN: &str = "実績_{設備}.sqlite3";
const FOLDER_KEY: &str = "BOXACT";
const FOLDER_LABEL: &str = "実績（設備ごと）";

/// したこと（起動の記録に書く）。
#[derive(Debug, Default, PartialEq)]
pub struct Seeded {
    pub sources: bool,
    pub legacy: Vec<String>,
    pub folder: Option<String>,
    pub roles: usize,
}

/// 旧い `local.json` から移す設定。取得元は選べる値のときだけ（別の項目の値を書き間違えた端末がある）。
fn legacy_of(local: &Map<String, Value>) -> Vec<(String, String)> {
    let written = |k: &str| local.get(k).filter(|v| !v.is_null()).map(py_str).filter(|v| !py_strip(v).is_empty());
    let mut out = vec![];
    for key in path_config_write::keys().chain(["sikalotnow_path", "sikalotdef_path", "builtin_quality_join"]) {
        let Some(v) = written(key) else { continue };
        if key == "sikalot_source" && !["network", "local"].contains(&v.as_str()) {
            let text = format!(
                "config/local.json の sikalot_source（{v}）は network・local のどちらでもないため移しませんでした。共通設定で選び直してください。"
            );
            app_log(Level::Warning, &text);
            continue;
        }
        out.push((key.to_string(), v));
    }
    out
}

/// 既定の2件に役割を補う。空のままだと、2回目の起動から「仕掛」が決まらず測定も予定も始められない。
/// 触るのは種のままの行（人が保存すると更新者が変わる）で、同じ役割の行がほかに無いときだけ。
fn fill_roles(c: &Connection) -> Result<usize, Fail> {
    let mut n = 0;
    for s in default_sources() {
        n += c.execute(
            &format!(
                "UPDATE [{TABLE}] SET [役割]=?1 WHERE [キー]=?2 AND [役割] IS NULL AND [更新者ID]='{SEED_BY}' \
                 AND NOT EXISTS (SELECT 1 FROM [{TABLE}] WHERE [役割]=?1 AND [有効]<>0)"
            ),
            params![s.purpose, s.key],
        )?;
    }
    Ok(n)
}

fn register_folder(c: &Connection) -> Result<Option<String>, Fail> {
    let has = |sql: &str, v: &str| c.query_row(sql, [v], |_| Ok(())).optional().map(|r| r.is_some());
    // 型を持つ行が既に在れば作らない（利用者が自分で入れた行が正）
    let own = has(&format!("SELECT 1 FROM [{TABLE}] WHERE Trim(Coalesce([ファイル名の型],''))<>?1 LIMIT 1"), "")?;
    let mut key = None;
    if !own {
        let free = (1..).map(|n| if n == 1 { FOLDER_KEY.to_string() } else { format!("{FOLDER_KEY}{n}") });
        for k in free {
            if !has(&format!("SELECT 1 FROM [{TABLE}] WHERE [キー]=?1"), &k)? {
                key = Some(k);
                break;
            }
        }
        // 役割は1件だけ（§9.193）。「実績」が埋まっていれば「その他」
        let taken = has(&format!("SELECT 1 FROM [{TABLE}] WHERE [役割]=?1 AND [有効]<>0"), PURPOSE_ACTUAL)?;
        c.execute(
            &format!(
                "INSERT INTO [{TABLE}] ([キー],[表示名],[RNEファイル],[抽出テーブル],[出力ファイル],[共有パス],[既定テーブル],[表示順],[有効],\
                 [役割],[一覧表示],[ファイル名の型],[登録者ID],[更新者ID],[登録日時],[更新日時]) \
                 VALUES (?1,?2,'','','',?3,'',(SELECT Coalesce(Max([表示順]),0)+10 FROM [{TABLE}]),-1,?4,0,?5,?6,?6,Now(),Now())"
            ),
            params![key, FOLDER_LABEL, FOLDER, if taken { "" } else { PURPOSE_ACTUAL }, FOLDER_PATTERN, FOLDER_BY],
        )?;
    }
    set_path_config(c, FOLDER_DONE, "done", FOLDER_BY)?;
    Ok(key)
}

/// 起動の種まき（1つの取引で全部）。`local` は `config/local.json` の中身。
pub fn seed(c: &Connection, local: &Map<String, Value>, demo: bool) -> Result<Seeded, Fail> {
    tx(c, || {
        path_config_write::ensure(c)?;
        let marks = if crate::master::has_table(c, crate::master::PATH_CONFIG_TABLE)? { path_config_rows(c)? } else { Map::new() };
        let mut out = Seeded::default();
        if !marks.contains_key(SEEDED) {
            // 目印で判断する（「0件なら入れる」だけだと、利用者が全部消した状態を起動のたびに戻してしまう）
            let n: i64 = c.query_row(&format!("SELECT COUNT(*) FROM [{TABLE}]"), [], |r| r.get(0))?;
            for s in default_sources().iter().filter(|_| n == 0) {
                c.execute(
                    &format!(
                        "INSERT INTO [{TABLE}] ([キー],[表示名],[RNEファイル],[抽出テーブル],[出力ファイル],[共有パス],[既定テーブル],\
                         [表示順],[有効],[役割],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,-1,?9,?10,?10,Now(),Now())"
                    ),
                    params![s.key, s.label, s.rne, s.table, s.output, s.share, s.preferred, s.order, s.purpose, SEED_BY],
                )?;
            }
            set_path_config(c, SEEDED, "done", SEED_BY)?;
            out.sources = true;
        }
        if !marks.contains_key(LEGACY_DONE) {
            for (k, v) in legacy_of(local) {
                set_path_config(c, &k, &v, LEGACY_BY)?;
                out.legacy.push(k);
            }
            set_path_config(c, LEGACY_DONE, "done", LEGACY_BY)?;
        }
        out.roles = fill_roles(c)?;
        if !demo && !marks.contains_key(FOLDER_DONE) {
            out.folder = register_folder(c)?;
        }
        Ok(out)
    })
}

/// まだ要ることがあるか（要らなければ錠も取らない）。確かめられなければ「要る」。
fn needed(c: &Connection, demo: bool) -> bool {
    let done = || -> rusqlite::Result<bool> {
        if !crate::master::has_table(c, crate::master::PATH_CONFIG_TABLE)? || !crate::master::has_table(c, TABLE)? {
            return Ok(false);
        }
        let marks = path_config_rows(c)?;
        let bare: i64 =
            c.query_row(&format!("SELECT COUNT(*) FROM [{TABLE}] WHERE [役割] IS NULL AND [更新者ID]='{SEED_BY}'"), [], |r| r.get(0))?;
        let marked = [SEEDED, LEGACY_DONE].iter().all(|k| marks.contains_key(*k)) && (demo || marks.contains_key(FOLDER_DONE));
        Ok(marked && bare == 0)
    };
    !done().unwrap_or(false)
}

fn open(path: &Path) -> Result<Connection, Fail> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| Fail::Value(format!("{} を作れません（{e}）", dir.display())))?;
    }
    let c = Connection::open(path)?;
    c.busy_timeout(std::time::Duration::from_secs(10))?;
    crate::sqlfn::register(&c)?;
    Ok(c)
}

fn seed_file(root: &Path, path: &Path) -> Result<Seeded, Fail> {
    let (c, demo) = (open(path)?, paths::demo_active());
    if !needed(&c, demo) {
        return Ok(Seeded::default());
    }
    seed(&c, &paths::load_local_config(root).values, demo)
}

fn say(r: Result<Seeded, Fail>) {
    let info = |t: String| app_log(Level::Info, &t);
    match r {
        Ok(d) => {
            if !d.legacy.is_empty() {
                info(format!("config/local.json の設定{}件をパス設定へ移しました: {}", d.legacy.len(), d.legacy.join("・")));
            }
            if d.roles > 0 {
                info(format!("既定のデータソース{}件に役割を補いました（空のままだと、測定と予定の一覧が決まりません）。", d.roles));
            }
            if d.folder.is_some() {
                info(format!("実績の置き場「{FOLDER}」を登録しました。マスタ管理 > データ接続から直せます。"));
            }
        }
        Err(e) => app_log(Level::Warning, &format!("起動のときのマスタの用意ができませんでした（次の起動でもう一度試します）: {e}")),
    }
}

/// 起動で、マスタを開けるまで待つ長さ（秒）。ウイルス対策ソフトなどが掴むのは1秒ほど。
const OPEN_WAIT_SEC: u64 = 5;
/// 共有から取り込むのを待つ上限（秒）。届かない共有で窓を待たせない。
const PULL_WAIT_SEC: u64 = 5;

/// マスタを読めないまま始まった理由（画面が最初に1回言う・§9.903）。空なら無事。
static PROBLEM: Mutex<String> = Mutex::new(String::new());

pub fn master_problem() -> String {
    PROBLEM.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn note_problem(text: String) {
    app_log(Level::Warning, &text.replace('\n', " "));
    *PROBLEM.lock().unwrap_or_else(|e| e.into_inner()) = text;
}

/// 手元の写しが壊れていれば逃がし、無ければ**読み先を決める前に**共有から取り込む。後から取り込んでも、この起動の読み先は種のままになる。
fn ready_mirror(share: &Share) {
    let lost = broken_db::set_aside(&share.mirror, MIRROR);
    if share.mirror.exists() {
        return;
    }
    if share.pending().is_some() {
        // 印を残すと、種だけの新しい写しを「書き出せていない変更」として共有へ上書きする
        app_log(Level::Warning, "共有へ書き出せていなかったマスタの変更は、写しが失われたため送れません");
        share.clear_pending();
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || tx.send(crate::master_service::first_pull().map_err(|e| e.to_string())));
    let why = match rx.recv_timeout(std::time::Duration::from_secs(PULL_WAIT_SEC)) {
        Ok(Ok(false)) if lost => format!("共有の置き場に、マスタのファイルがありません: {}", share.src.display()),
        Ok(Ok(_)) => return,
        Ok(Err(e)) => e,
        Err(_) => format!("共有のマスタから{PULL_WAIT_SEC}秒たっても答えがありません: {}", share.src.display()),
    };
    note_problem(format!(
        "共有のマスタを、まだこの PC へ取り込めていません。共有に届くようになったら、WaveLog を開き直してください。\n\n{why}"
    ));
}

/// 起動の最初に1回。**読み先（[`crate::datasource::dbs`]）を決める前**に呼ぶこと。
pub fn run() {
    let Some(root) = crate::env::root() else { return };
    let master = paths::master_db_file(root, &paths::std_env);
    let path = crate::master::local_path_of(root, &paths::std_env, &master);
    crate::master_service::configure(master.clone(), crate::master::mirror_of(root, &paths::std_env, &master));
    if let Some(share) = crate::master_service::current_share() {
        ready_mirror(&share);
    }
    for own in [&path, &crate::terminal::store_path(&crate::env::local_root()), &crate::storage_layout::active(root).records] {
        broken_db::roll_back(own);
    }
    if broken_db::is_broken(&path) {
        // 作り直せる元が無い（共有に置いていない）か、写しを逃がせなかった。動かさずに言う
        return note_problem(format!(
            "このファイルが壊れています: {}\n\n無事だったときの写しがあれば、WaveLog を閉じてから同じ場所へ置くと元に戻ります。",
            path.display()
        ));
    }
    if let Err(e) = wait_open(&path) {
        return note_problem(format!(
            "ほかのプログラムが使っているなどで、このファイルを開けないまま始まりました: {}\n\n共有の置き場の設定も読めていないので、\
             測定の記録はこの PC にだけ入り、ほかの PC からは見えません。WaveLog を閉じて、少し待ってから開き直してください。\n\n{e}",
            path.display()
        ));
    }
    say(seed_file(root, &path));
}

/// マスタを読めるまで待つ（無ければすぐ帰る）。データソースと置き場はこの直後に1回だけ読んで決めるので、ここで一瞬開けないだけで、
/// その起動のあいだずっと既定の置き場になる（§9.906）。
fn wait_open(path: &Path) -> Result<(), String> {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(OPEN_WAIT_SEC);
    loop {
        if !path.exists() {
            return Ok(());
        }
        let read = crate::master::open(path).and_then(|c| crate::master::has_table(&c, crate::master::PATH_CONFIG_TABLE));
        match read {
            Ok(_) => return Ok(()),
            Err(e) if std::time::Instant::now() >= until => return Err(e.to_string()),
            Err(_) if broken_db::roll_back(path) => {}
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(100)),
        }
    }
}

/// 裏の糸で続ける物。
pub fn settle() {
    let warn = |what: &str, e: String| app_log(Level::Warning, &format!("{what}: {e}"));
    if let Err(e) = crate::master_service::first_pull() {
        warn("共有マスタを取り込めませんでした（写しで続けます）", e.to_string());
    }
    // 取り込んだ共有のマスタに目印や役割が無ければ、今度は共有へ届く形で書く（写しへ書くだけだと次の取り込みで消える）
    if let (Some(root), Some(share)) = (crate::env::root(), crate::master_service::current_share()) {
        if crate::master::open(&share.mirror).is_ok_and(|c| needed(&c, paths::demo_active())) {
            let (login, pc) = crate::plan_live::me();
            match crate::master_write::run(&login, &pc, SEED_BY, || seed_file(root, &share.mirror)) {
                Ok(done) => say(done.value),
                Err(e) => warn("共有マスタの用意を見送りました（次の起動でもう一度試します）", e.to_string()),
            }
        }
    }
    if let Err(e) = crate::config_master::prepare() {
        warn("設定系マスタの用意ができませんでした（次の起動でもう一度試します）", e.to_string());
    }
    if let Err(e) = crate::join_write::prepare() {
        warn("クエリ結合の引き継ぎができませんでした（次の起動でもう一度試します）", e.to_string());
    }
    // 共有の測定の記録も。写す係は書きかけの控えがあるあいだ写さないので、この PC が止まったせいなら早く戻す（§9.908）
    for p in crate::records_place::Place::live().map(|w| w.files().0).unwrap_or_default() {
        broken_db::roll_back(&p);
    }
}

/// [`run`] を済ませ、[`settle`] を裏の糸で始める。
pub fn start() {
    run();
    if crate::env::root().is_some() {
        std::thread::spawn(settle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::sqlfn::register(&c).unwrap();
        c
    }

    fn roles(c: &Connection) -> Vec<(String, Option<String>)> {
        let mut st = c.prepare(&format!("SELECT [キー],[役割] FROM [{TABLE}] ORDER BY [表示順]")).unwrap();
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
        v
    }

    fn local(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn まっさらな端末は_2回目の起動でも仕掛が決まる() {
        let c = conn();
        assert!(needed(&c, false));
        let d = seed(&c, &Map::new(), false).unwrap();
        assert_eq!((d.sources, d.folder.as_deref()), (true, Some("BOXACT")));
        let want = [("SIKALOTNOW", "仕掛"), ("SIKALOTDEF", "品質"), ("BOXACT", "実績")].map(|(k, r)| (k.to_string(), Some(r.to_string())));
        assert_eq!(roles(&c), want);
        assert!(!needed(&c, false), "済んだら何もしない");
        assert_eq!(seed(&c, &Map::new(), false).unwrap(), Seeded::default(), "もう一度呼んでも同じ");
    }

    #[test]
    fn 前の版の種に役割を補う_人が決めた行は触らない() {
        let c = conn();
        seed(&c, &Map::new(), false).unwrap();
        let sql = |s: &str| c.execute(&s.replace("T!", &format!("[{TABLE}]")), []).unwrap();
        sql("UPDATE T! SET [役割]=NULL WHERE [キー]<>'BOXACT'");
        assert!(needed(&c, false));
        assert_eq!(seed(&c, &Map::new(), false).unwrap().roles, 2);
        // 人が「その他」にした（空の字・更新者が人）行は補わない
        sql("UPDATE T! SET [役割]='',[更新者ID]='u' WHERE [キー]='SIKALOTDEF'");
        // ほかの行が「仕掛」を持っていれば、種の行へは付けない（役割は1件だけ）
        sql("UPDATE T! SET [役割]=NULL WHERE [キー]='SIKALOTNOW'");
        sql("UPDATE T! SET [役割]='仕掛' WHERE [キー]='BOXACT'");
        assert_eq!(seed(&c, &Map::new(), false).unwrap().roles, 0);
    }

    #[test]
    fn 旧い設定は一度だけ移す_画面で消した値を戻さない() {
        let c = conn();
        let old = local(
            json!({"rne_extract_interval_sec": 600, "schedule_share_path": " Z:/x ", "sikalot_source": "typo", "db_dir": "D:/", "pc_name": ""}),
        );
        let d = seed(&c, &old, true).unwrap();
        assert_eq!(d.legacy, ["rne_extract_interval_sec", "schedule_share_path"], "この PC の置き場（db_dir）・空・選べない値は移さない");
        assert_eq!(d.folder, None, "デモでは実績の置き場を入れない");
        assert_eq!(path_config_rows(&c).unwrap()["schedule_share_path"], json!("Z:/x"));
        set_path_config(&c, "schedule_share_path", "", "u").unwrap();
        assert!(seed(&c, &old, true).unwrap().legacy.is_empty());
        assert!(!path_config_rows(&c).unwrap().contains_key("schedule_share_path"));
    }

    #[test]
    fn 全部消した一覧は起動で戻らない() {
        let c = conn();
        seed(&c, &Map::new(), false).unwrap();
        c.execute(&format!("DELETE FROM [{TABLE}]"), []).unwrap();
        seed(&c, &Map::new(), false).unwrap();
        assert!(roles(&c).is_empty());
    }
}
