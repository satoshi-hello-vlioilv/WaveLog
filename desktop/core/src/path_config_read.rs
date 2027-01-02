//! パス設定マスタとデータソースマスタを画面へ答える側（§9.805。前は `backend/routes/path_config.py` の GET と下見）。**読むだけ**。
//!
//!   * `GET /api/path-config-master` … 保存した値・既定・いま効いている値（3つを混ぜない）
//!   * `GET /api/data-source-master` … 1行ごとの「できること」（[`crate::source_capability`]）と、今／次の起動での読み先
//!   * `POST /api/data-source-master/probe` … 保存する前の下書きで確かめる
//!   * `GET /api/browse-path` … パスの欄から使うフォルダの一覧（ブラウザのファイル選択は完全なパスを返さないため）
//!
//! 読み先は起動のときに1回だけ決まる（`datasource::dbs()`）。**今マスタにある行**から組み立て、まだ効いていないものはそう言う。

use crate::datasource::{self, Ctx, Dbs, Source, PURPOSE_ACTUAL, PURPOSE_QUALITY, PURPOSE_SCHEDULE, PURPOSE_WORK, TABLE};
use crate::master_http::body_of;
use crate::mirror_service::app_log;
use crate::mirror_state::Level;
use crate::paths::{self, std_env};
use crate::pyish::{py_str_or_empty, py_strip};
use crate::storage_layout::{active, text};
use crate::{env, master, plan_live, source_capability, Ask, Reply};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// 画面へ返す設定と、その既定。データソースごとの読み先（`<キー>_path`）は登録された行のぶんだけ足す。
const SETTINGS: [(&str, &str); 29] = [
    ("sikalot_source", "network"),
    ("sikalotnow_path", ""),
    ("sikalotdef_path", ""),
    ("records_backup_export_path", ""),
    ("schedule_share_path", ""),
    ("records_share_dir", ""),
    ("rne_extract_interval_sec", "900"),
    ("rne_extract_enabled", "auto"),
    ("schedule_lock_ttl_sec", "30"),
    ("schedule_lock_verify_delay_ms", "1500"),
    ("rne_assets_dir", ""),
    ("rne_conf_path", ""),
    ("db_mirror_enabled", "auto"),
    ("db_mirror_interval_sec", "60"),
    ("db_mirror_update", "auto"),
    ("schedule_watch_enabled", "auto"),
    ("schedule_watch_interval_sec", "15"),
    ("schedule_watch_pause_sec", "30"),
    ("schedule_owner_enabled", "on"),
    ("schedule_owner_port", "5030"),
    ("schedule_owner_ttl_sec", "90"),
    ("schedule_session_block", "off"),
    ("schedule_source_sync", "auto"),
    ("records_backup_export_interval_sec", "600"),
    // 既定を画面が言わない設定（空欄のとき何になるかは、使う側が決める）
    ("builtin_quality_join", NO_DEFAULT),
    ("cleanup_auto_enabled", NO_DEFAULT),
    ("cleanup_interval_sec", NO_DEFAULT),
    ("cleanup_keep_days", NO_DEFAULT),
    ("cleanup_keep_generations", NO_DEFAULT),
];
const NO_DEFAULT: &str = "\0";
/// 既定を返さず、値だけ返す字の設定。
const TEXTS: [&str; 4] = ["shortcut_name", "shortcut_icon", "update_dir", "pc_name"];
/// 呼び出しのたびに読み直す設定（保存した次の回から効くので「いまの値」も今のマスタから答える）。
const LIVE: [&str; 9] = [
    "rne_extract_enabled",
    "rne_extract_interval_sec",
    "records_backup_export_interval_sec",
    "db_mirror_enabled",
    "db_mirror_interval_sec",
    "db_mirror_update",
    "schedule_lock_ttl_sec",
    "schedule_lock_verify_delay_ms",
    "rne_assets_dir",
];
const BROWSE_MAX: usize = 2000;

fn default_of(key: &str) -> &'static str {
    SETTINGS.iter().find(|(k, d)| *k == key && *d != NO_DEFAULT).map_or("", |(_, d)| d)
}

/// 画面へ値を返す設定か（保存できる物は全部ここに在ること。`path_config_write` の単体試験が見張る）。
#[cfg(test)]
pub(crate) fn is_shown(key: &str) -> bool {
    SETTINGS.iter().any(|(k, _)| *k == key) || TEXTS.contains(&key)
}

/// 起動のときに決まったパス（パス設定マスタの起動時の写し）。
pub(crate) fn static_path(d: &Dbs, key: &str) -> String {
    master::path_config_value(&d.cfg, key).map(|v| text(&paths::normal(&v))).unwrap_or_default()
}

// ---------------------------------------------------------------- RNE 資材（抽出の材料）の置き場
/// RNE ファイルと `symnavim.conf` の置き場。共有に1式だけ置いて全端末から見る運用があるので、設定で変えられる。
pub(crate) fn assets_dir(root: &Path, cfg: &Map<String, Value>) -> PathBuf {
    master::path_config_value(cfg, "rne_assets_dir").map_or_else(|| root.join("config").join("rne_extract"), |v| paths::normal(&v))
}

pub(crate) fn conf_path(root: &Path, cfg: &Map<String, Value>) -> PathBuf {
    master::path_config_value(cfg, "rne_conf_path").map_or_else(|| assets_dir(root, cfg).join("symnavim.conf"), |v| paths::normal(&v))
}

/// 抽出の出力ファイル（名前だけなら DB フォルダの下）。
pub(crate) fn output_path(root: &Path, s: &Source) -> PathBuf {
    let name = if s.output.is_empty() { format!("{}.sqlite3", s.key.to_lowercase()) } else { s.output.clone() };
    paths::db_dir(root, &std_env).join(paths::normal(&name))
}

// ---------------------------------------------------------------- 口の土台
fn no(error: String, master: &Path) -> Reply {
    Reply::json(500, &json!({"error": error, "master_path": text(master)}))
}

fn ground() -> Result<(&'static Path, &'static Dbs), Reply> {
    env::root().zip(datasource::dbs()).ok_or_else(|| Reply::json(503, &json!({"error": "アプリの置き場がまだ決まっていません。"})))
}

/// 今マスタにある行と、保存した値。
fn saved_rows(d: &Dbs, all: bool) -> rusqlite::Result<(Vec<Source>, Map<String, Value>, rusqlite::Connection)> {
    let c = master::open(&d.master_path)?;
    Ok((datasource::data_source_rows(&c, all)?, master::path_config_rows(&c)?, c))
}

// ---------------------------------------------------------------- パス設定
fn sources_doc(root: &Path, d: &Dbs, rows: &[Source], cfg: &Map<String, Value>) -> Vec<Value> {
    let (db_dir, sika) = (paths::db_dir(root, &std_env), datasource::sika_dir());
    let ctx = Ctx { db_dir: &db_dir, sika_dir: &sika, sikalot_local: d.sikalot_local };
    let doc = |s: &Source| {
        let (vk, live) = (datasource::override_key(&s.key), d.entry(&s.key));
        json!({"key": s.key, "label": s.label, "valueKey": vk, "saved": cfg.get(&vk).map(py_str_or_empty).unwrap_or_default(),
               "loaded": live.is_some(), "active": live.map(|e| py_str_or_empty(&e["path"])).unwrap_or_default(),
               "planned": text(&datasource::source_path(s, cfg, &ctx)), "output": text(&output_path(root, s)),
               "share": s.share, "rne": s.rne})
    };
    rows.iter().map(doc).collect()
}

/// いま効いている値。読み先・置き場は起動のときの値、間隔などは今のマスタの値。
fn active_doc(root: &Path, d: &Dbs, cfg: &Map<String, Value>) -> Map<String, Value> {
    let a = active(root);
    let master_file = a.mirror.as_ref().unwrap_or(&a.master);
    let place = crate::plan_prep::place().and_then(|p| p.shared).map(|p| text(&p)).unwrap_or_default();
    let info = plan_live::pc_info();
    let db_dir = paths::db_dir(root, &std_env);
    let mut out = Map::new();
    for k in LIVE {
        out.insert(k.into(), json!(master::path_config_value(cfg, k).unwrap_or_else(|| default_of(k).to_string())));
    }
    for (k, v) in [
        ("sikalot_source", if d.sikalot_local { "local" } else { "network" }.to_string()),
        ("rne_assets_dir", text(&assets_dir(root, cfg))),
        ("rne_conf_path", text(&conf_path(root, cfg))),
        ("records_backup_export_path", static_path(d, "records_backup_export_path")),
        // 解決したあとの値（フォルダで書けるので、保存した値のままでは「どのファイルか」が分からない）
        ("schedule_share_path", place),
        ("records_share_dir", static_path(d, "records_share_dir")),
        ("pc_name", py_str_or_empty(&info["name"])),
        ("pc_name_source", py_str_or_empty(&info["source"])),
        ("work_dir", text(&paths::work_dir(root, &std_env))),
        ("work_dir_reason", paths::work_dir_reason(root, &std_env)),
        // 同期フォルダの中に置いたまま複数の PC で動かすと、全員が同じ master.sqlite3 へ書くことになる
        ("master_cloud", paths::cloud_sync_hint(&text(&db_dir)).to_string()),
        ("db_dir", text(&db_dir)),
        ("master_db_path", text(master_file)),
        ("records_db_path", text(&a.records)),
    ] {
        out.insert(k.into(), json!(v));
    }
    out
}

/// `GET /api/path-config-master`。
pub fn path_config_get(_ask: &Ask) -> Reply {
    let (root, d) = match ground() {
        Ok(g) => g,
        Err(r) => return r,
    };
    // 読めないのに「保存した値なし」で答えない。画面は出ている欄を全部送るので、空の欄のまま保存すると設定が全部消える（§9.907）
    let (rows, cfg) = match saved_rows(d, false) {
        Ok((r, c, _)) => (r, c),
        Err(e) => {
            app_log(Level::Warning, &format!("パス設定を読めません: {e}"));
            let t = format!(
                "マスタを開けないため、保存してある設定を読めません。少し待ってから開き直してください。\n\n{}\n{e}",
                d.master_path.display()
            );
            return Reply::json(503, &json!({"error": t}));
        }
    };
    let sources = sources_doc(root, d, &rows, &cfg);
    let mut on = active_doc(root, d, &cfg);
    let mut values: Map<String, Value> = SETTINGS
        .iter()
        .map(|(k, _)| *k)
        .chain(TEXTS)
        .map(|k| (k.to_string(), json!(cfg.get(k).map(py_str_or_empty).unwrap_or_default())))
        .collect();
    for s in &sources {
        let k = py_str_or_empty(&s["valueKey"]);
        values.entry(k.clone()).or_insert_with(|| s["saved"].clone());
        on.insert(k, s["active"].clone());
    }
    let defaults: Map<String, Value> = SETTINGS.iter().filter(|(_, d)| *d != NO_DEFAULT).map(|(k, d)| ((*k).into(), json!(d))).collect();
    Reply::json(
        200,
        &json!({"ok": true, "values": values, "defaults": defaults, "active": on, "sources": sources, "master_path": text(&d.master_path)}),
    )
}

// ---------------------------------------------------------------- データソース
/// 1行の答え: 保存した行＋できること＋いま／次の起動での読み先。
fn item(root: &Path, d: &Dbs, s: &Source, cfg: &Map<String, Value>, ctx: &Ctx) -> Value {
    let live = d.entry(&s.key);
    let of = |k: &str| live.map(|e| py_str_or_empty(&e[k])).unwrap_or_default();
    let rne = (!s.rne.is_empty()).then(|| {
        let p = paths::normal(&s.rne);
        if p.is_absolute() {
            p
        } else {
            assets_dir(root, cfg).join("rne").join(p)
        }
    });
    let out = output_path(root, s);
    let mut v = s.to_json();
    for (k, x) in [
        ("capability", source_capability::of_saved(d, s)),
        ("readMode", json!(datasource::source_read_mode(s, cfg, ctx))),
        ("overridePath", json!(cfg.get(&datasource::override_key(&s.key)).map(py_str_or_empty).unwrap_or_default())),
        ("plannedPath", json!(text(&datasource::source_path(s, cfg, ctx)))),
        ("loaded", json!(live.is_some())),
        ("activePath", json!(of("path"))),
        // 名称も読み先と同じく起動のときに決まる（保存した名称と違えば、画面が「再起動待ち」と言う）
        ("activeLabel", json!(of("label"))),
        ("rnePath", json!(rne.as_deref().map(text).unwrap_or_default())),
        ("rneExists", json!(rne.is_some_and(|p| p.exists()))),
        ("outputPath", json!(text(&out))),
        ("outputExists", json!(out.exists())),
        ("enabled", json!(if s.active { "有効" } else { "無効" })),
        ("listedText", json!(if s.listed { "出す" } else { "出さない" })),
        ("activeListed", live.map_or(Value::Null, |e| json!(e["listed"].as_bool().unwrap_or(true)))),
        ("purpose", json!(if s.purpose.is_empty() { "その他" } else { &s.purpose })),
    ] {
        v[k] = x;
    }
    v
}

/// その役割がいまどの行に付いているか（仕掛・品質・実績・スケジュールは各1件）。無ければ空。
fn holder(c: &rusqlite::Connection, purpose: &str) -> rusqlite::Result<String> {
    let sql = format!("SELECT [キー] FROM [{TABLE}] WHERE [役割]=?1 AND [有効]<>0");
    match c.query_row(&sql, [purpose], |r| r.get::<_, Option<String>>(0)) {
        Ok(k) => Ok(k.unwrap_or_default()),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(String::new()),
        Err(e) => Err(e),
    }
}

/// `GET /api/data-source-master`。
pub fn data_source_get(_ask: &Ask) -> Reply {
    const PURPOSES: [&str; 4] = [PURPOSE_WORK, PURPOSE_QUALITY, PURPOSE_ACTUAL, PURPOSE_SCHEDULE];
    let (root, d) = match ground() {
        Ok(g) => g,
        Err(r) => return r,
    };
    let (rows, cfg, c) = match saved_rows(d, true) {
        Ok(v) => v,
        Err(e) => return no(format!("データソース読込失敗: {e}"), &d.master_path),
    };
    let (db_dir, sika) = (paths::db_dir(root, &std_env), datasource::sika_dir());
    let ctx = Ctx { db_dir: &db_dir, sika_dir: &sika, sikalot_local: d.sikalot_local };
    let items: Vec<Value> = rows.iter().map(|s| item(root, d, s, &cfg, &ctx)).collect();
    let mut holders = Map::new();
    for p in PURPOSES {
        match holder(&c, p) {
            Ok(k) => holders.insert(p.into(), json!(k)),
            Err(e) => {
                app_log(Level::Warning, &format!("役割の割り当てを確かめられませんでした: {e}"));
                break;
            }
        };
    }
    let conf = conf_path(root, &cfg);
    Reply::json(
        200,
        &json!({"ok": true, "items": items, "master_path": text(&d.master_path), "purposes": PURPOSES, "purposeHolders": holders,
                "assetsDir": text(&assets_dir(root, &cfg)), "confPath": text(&conf), "confExists": conf.exists()}),
    )
}

/// `POST /api/data-source-master/probe`。編集中の下書きのまま実際に開いて確かめる（**何も書かない**ので、どのモードからも通す）。
pub fn probe_post(ask: &Ask) -> Reply {
    let (x, (root, d)) = match body_of(ask).and_then(|x| Ok((x, ground()?))) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let of = |k: &str| x.get(k).map(py_str_or_empty).map(|s| py_strip(&s).to_string()).unwrap_or_default();
    let or = |v: String, other: &str| if v.is_empty() { other.to_string() } else { v };
    let key = or(of("key").to_uppercase(), "PROBE");
    // 画面が送る「いま効いている読み方」（readMode）のうち、明に選べる2つだけを読み方として受ける
    let mode = match (x.contains_key("mode"), of("readMode").as_str()) {
        (true, _) => datasource::read_mode_value(&of("mode")),
        (_, m @ ("share" | "rne")) => datasource::read_mode_value(m),
        _ => datasource::MODE_AUTO,
    };
    let draft = Source {
        id: Value::Null,
        label: or(of("label"), &key),
        rne: of("rne"),
        table: or(of("table"), "仕掛"),
        output: of("output"),
        share: of("share"),
        preferred: of("preferred"),
        order: 0,
        active: true,
        purpose: of("purpose"),
        mode: mode.into(),
        listed: true,
        match_keys: String::new(),
        file_pattern: datasource::normalize_file_pattern(&of("filePattern")),
        key,
    };
    // 直接の指定は、保存した値でなく**いま欄に入っている値**で確かめる
    let cfg = Map::from_iter([(datasource::override_key(&draft.key), json!(of("overridePath")))]);
    let (db_dir, sika) = (paths::db_dir(root, &std_env), datasource::sika_dir());
    let ctx = Ctx { db_dir: &db_dir, sika_dir: &sika, sikalot_local: d.sikalot_local };
    let path = datasource::source_path(&draft, &cfg, &ctx);
    Reply::json(
        200,
        &json!({"ok": true, "key": draft.key, "readMode": datasource::source_read_mode(&draft, &cfg, &ctx), "path": text(&path),
                "capability": source_capability::of_draft(&draft, &path)}),
    )
}

// ---------------------------------------------------------------- フォルダの一覧
fn size_text(n: u64) -> String {
    let mut v = n as f64;
    for unit in ["B", "KB", "MB", "GB"] {
        if v < 1024.0 {
            return if unit == "B" { format!("{n}B") } else { format!("{v:.1}{unit}") };
        }
        v /= 1024.0;
    }
    format!("{v:.1}TB")
}

/// よく使う場所（1押しで飛べる）。同じ場所は1つだけ。
fn places(root: &Path, d: &Dbs) -> Vec<Value> {
    let up = |p: &str| Path::new(p).parent().map(text).unwrap_or_default();
    let mut all = vec![("アプリの場所".to_string(), text(root)), ("データ(db)".to_string(), text(&root.join("db")))];
    for (k, e) in d.entries.iter().filter(|(_, e)| e["role"] == "readonly") {
        let label = Some(py_str_or_empty(&e["label"])).filter(|l| !l.is_empty()).unwrap_or_else(|| k.clone());
        all.push((format!("{label}の場所"), up(e["path"].as_str().unwrap_or(""))));
    }
    if let Some(p) = crate::plan_prep::place().and_then(|p| p.shared) {
        all.push(("共有スケジュール".to_string(), up(&text(&p))));
    }
    let mut seen = std::collections::HashSet::new();
    all.retain(|(_, p)| !p.is_empty() && seen.insert(p.clone()));
    all.into_iter().map(|(label, path)| json!({"label": label, "path": path})).collect()
}

/// フォルダの中身（フォルダが先・名前の順）。ファイルの中身は返さない。
fn entries(dir: &Path) -> std::io::Result<Vec<Value>> {
    let mut found: Vec<(bool, String, String, PathBuf)> = std::fs::read_dir(dir)?
        .flatten()
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (!e.path().is_dir(), name.to_lowercase(), name, e.path())
        })
        .collect();
    found.sort();
    let row = |(file, _, name, path): (bool, String, String, PathBuf)| {
        let size = file.then(|| std::fs::metadata(&path).ok()).flatten().map(|m| size_text(m.len())).unwrap_or_default();
        json!({"name": name, "path": text(&path), "isDir": !file, "sizeText": size})
    };
    Ok(found.into_iter().take(BROWSE_MAX).map(row).collect())
}

/// `GET /api/browse-path?path=…`。空・開けない道は、理由を添えてアプリの場所を見せる。
pub fn browse_get(ask: &Ask) -> Reply {
    let (root, d) = match ground() {
        Ok(g) => g,
        Err(r) => return r,
    };
    let raw = crate::query::get(ask.query, "path").unwrap_or_default();
    let raw = py_strip(&raw);
    let wanted = if raw.is_empty() { root.to_path_buf() } else { paths::normal(&text(&root.join(raw))) }; // 相対はアプリの場所から
    let up = || wanted.parent().map(Path::to_path_buf).unwrap_or_else(|| wanted.clone());
    let (dir, mut error) = match std::fs::metadata(&wanted) {
        Ok(m) if m.is_file() => (up(), String::new()),
        Ok(_) => (wanted.clone(), String::new()),
        Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => {
            (root.to_path_buf(), format!("見つかりません: {}", wanted.display()))
        }
        Err(e) => (root.to_path_buf(), format!("開けません: {e}")),
    };
    let list = entries(&dir).unwrap_or_else(|e| {
        if error.is_empty() {
            error = format!("一覧を取得できません: {e}");
        }
        vec![]
    });
    let parent = dir.parent().filter(|p| !p.as_os_str().is_empty()).map(text).unwrap_or_default();
    Reply::json(200, &json!({"ok": true, "path": text(&dir), "parent": parent, "entries": list, "places": places(root, d), "error": error}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 大きさの字と_既定は1つの表から() {
        assert_eq!([size_text(0), size_text(1023), size_text(1536), size_text(5 << 20)], ["0B", "1023B", "1.5KB", "5.0MB"]);
        assert_eq!((default_of("rne_extract_interval_sec"), default_of("cleanup_keep_days"), default_of("無い")), ("900", "", ""));
        assert!(LIVE.iter().all(|k| SETTINGS.iter().any(|(s, _)| s == k)), "いまの値を答える設定は、値も既定も持つ");
    }

    #[test]
    fn フォルダが先_名前の順() {
        let d = std::env::temp_dir().join(format!("wl-browse-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for n in ["b", "A"] {
            std::fs::create_dir_all(d.join(n)).unwrap();
        }
        std::fs::write(d.join("a.txt"), b"x").unwrap();
        let got: Vec<String> =
            entries(&d).unwrap().iter().map(|e| format!("{}{}", py_str_or_empty(&e["name"]), py_str_or_empty(&e["sizeText"]))).collect();
        assert_eq!(got, ["A", "b", "a.txt1B"]);
        std::fs::remove_dir_all(&d).ok();
    }
}
