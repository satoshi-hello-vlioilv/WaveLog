//! デモモード（§9.736）の起動の設定と、デモの置き場の中身。
//!
//!  1. 印が無い／壊れている／offなら通常の運用（`local.json`をそのまま読む）
//!  2. 印がonなら、マスタの置き場を決める3つ（db_dir・master_db_path・records_db_path）が全部デモ用の置き場の下になる
//!  3. デモ中は`local.json`の置き場も、共有から渡された設定（install.json）も見ない
//!  4. 印を書くのは`paths::set_demo()`の1か所・効くのは開き直したあと（動いている間は変わらない）
//!  5. 入れるのは開発者・メンテナンス者だけ（`demo:use`）
//!  6. 中身（仮データ・実データの写し）は`demo_seed.rs`が**デモの置き場の中にだけ**作る（§9.803）。7. は実データの写し

use crate::app::App;
use crate::kit::{files, Net, Temp};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use wavelog_core::demo_seed::{lots, Place, Real};
use wavelog_core::{paths, roles};

const EQUIPMENTS: [&str; 2] = ["デモ設備A", "デモ設備B"];
const LOTS: i64 = 24;
const PLANS: i64 = 6;

pub fn run(t: &mut Net) {
    startup(t);
    who(t);
    sample(t);
    real(t);
}

/// 1行を、列ごとの字で。
fn rows(path: &Path, sql: &str) -> Vec<Vec<String>> {
    let c = Connection::open(path).expect("開く");
    let mut st = c.prepare(sql).unwrap_or_else(|e| panic!("{sql}: {e}"));
    let n = st.column_count();
    let one = |r: &rusqlite::Row| (0..n).map(|i| Ok(word(r.get(i)?))).collect::<rusqlite::Result<Vec<_>>>();
    let got = st.query_map([], one).expect("行");
    got.map(|r| r.expect("行")).collect()
}

fn word(v: rusqlite::types::Value) -> String {
    match v {
        rusqlite::types::Value::Null => String::new(),
        rusqlite::types::Value::Text(t) => t,
        rusqlite::types::Value::Integer(n) => n.to_string(),
        other => format!("{other:?}"),
    }
}

fn column(path: &Path, sql: &str) -> Vec<String> {
    rows(path, sql).into_iter().flatten().collect()
}

/// パス設定マスタの全部。
fn conf(master: &Path) -> Vec<(String, String)> {
    let all = rows(master, "SELECT [設定キー],[設定値] FROM [パス設定マスタ]");
    all.into_iter().map(|r| (r[0].clone(), r[1].clone())).collect()
}

// ---- 1〜4. 起動の設定 ----------------------------------------------------------------------------------------------

/// いま開いているマスタ・デモの印の状態・置き場の表。
fn seen(a: &mut App) -> (String, Value, String) {
    let master = a.get("/api/equipment-master")["master_path"].as_str().unwrap_or("").to_string();
    (master, a.get("/api/demo"), a.get("/api/storage-layout").to_string())
}

fn startup(t: &mut Net) {
    let dir = Temp::new("demomode");
    let home = dir.at("pc");
    let there = |n: &str| dir.at(n).to_string_lossy().into_owned();
    std::fs::create_dir_all(home.join("config")).expect("設定の置き場");
    let local = json!({"master_db_path": there("local-db/master.sqlite3"), "db_dir": there("local-db"), "update_dir": there("local-upd")});
    let seed = json!({"master_db_path": there("seed-m/master.sqlite3"), "update_dir": there("seed-upd")});
    std::fs::write(home.join("config/local.json"), local.to_string()).expect("local.json");
    std::fs::write(home.join("config/install.json"), seed.to_string()).expect("install.json");
    let mut a = App::new(home, &[]);

    // 1. 通常
    let (master, j, storage) = seen(&mut a);
    let plain = |master: &str, j: &Value| master.contains("local-db") && j["active"] == false && j["pending"] == false;
    t.rec("1: 印が無ければ通常（local.json を読む）", plain(&master, &j) && storage.contains("local-db"), format!("{master} {j}"));
    let flag = a.at("local/WaveLog/runtime/demo.json");
    for bad in ["{", "", "[true]", "{\"on\":false}", "{\"on\":1}"] {
        std::fs::write(&flag, bad).expect("印");
        a.restart();
        let (master, j, _) = seen(&mut a);
        t.rec(&format!("1: 印が {bad:?} なら通常"), plain(&master, &j), format!("{master} {j}"));
    }

    // 4. 書き手と効くタイミング
    a.row(&[("編集可否", 1.into()), ("権限区分", "開発者".to_string().into())]); // 1行めはデモに入る前のマスタへ
    share_role(&a, &dir.at("local-db/master.sqlite3"));
    a.mode("edit");
    let (code, j) = a.post("/api/demo", json!({"on": true}));
    let (master, now, _) = seen(&mut a);
    let same = code == 200 && j["pending"] == true && now["active"] == false && master.contains("local-db");
    t.rec("4: 印を書いても動いている間は変わらない（開き直すと入る）", same, format!("{code} {j} {master}"));
    let (code, j) = a.post("/api/demo", json!({"on": false}));
    let off = std::fs::read_to_string(&flag).unwrap_or_default();
    let off = serde_json::from_str::<Value>(&off).unwrap_or(Value::Null) == json!({"on": false});
    t.rec("4: 取り消せば、開き直しても通常のまま", code == 200 && j["pending"] == false && off, format!("{code} {j}"));
    a.post("/api/demo", json!({"on": true}));
    a.restart();

    // 2・3. デモ中
    let place = a.at("local/WaveLog/demo");
    let (master, j, storage) = seen(&mut a);
    t.rec("4: 開き直すとデモ", j["active"] == true && j["pending"] == false, j.to_string());
    t.rec("2: マスタの置き場がデモ用", Path::new(&master) == place.join("db/master.sqlite3"), &master);
    let outside: Vec<&str> = ["local-db", "local-upd", "seed-m", "seed-upd"].into_iter().filter(|w| storage.contains(w)).collect();
    t.rec("3: 置き場の答えに、local.json・共有から渡された設定の置き場が1つも出ない", outside.is_empty(), format!("{outside:?}"));
    let made = files(&a.at("local/WaveLog/demo"));
    let work = made.iter().any(|p| p.starts_with(place.join("db")));
    t.rec("2: 作業の置き場もデモ用（共有の写しを混ぜない）", work && storage.contains(&*place.to_string_lossy()), format!("{}つ", made.len()));
    let (root, cfg) = (paths::demo_root(), paths::demo_config());
    let mut keys: Vec<&str> = cfg.keys().map(String::as_str).collect();
    keys.sort();
    let under = cfg.values().all(|v| v.as_str().is_some_and(|v| Path::new(v).starts_with(root.join("db"))));
    t.rec("2: 3つだけ・全部デモ用の置き場の下", keys == ["db_dir", "master_db_path", "records_db_path"] && under, format!("{cfg:?}"));
}

/// `App::row` は `db/master.sqlite3` へ書く。`local.json` が別のマスタを指しているので、そちらへ同じ行を写す。
fn share_role(a: &App, master: &Path) {
    let from = a.at("db/master.sqlite3");
    let c = Connection::open(master).expect("local.json のマスタ");
    wavelog_core::sqlfn::register(&c).expect("SQL の関数");
    wavelog_core::access_master::ensure(&c).expect("権限の表");
    c.execute("ATTACH DATABASE ? AS f", [from.to_string_lossy()]).expect("つなぐ");
    let cols = "[ログインID],[PC名],[編集可否],[表示順],[有効],[権限区分]";
    c.execute_batch(&format!("INSERT INTO [アクセス権限マスタ] ({cols}) SELECT {cols} FROM f.[アクセス権限マスタ]")).expect("写す");
}

// ---- 5. 権限 -------------------------------------------------------------------------------------------------------

fn who(t: &mut Net) {
    for (role, want) in [("開発者", true), ("メンテナンス者", true), ("一般ユーザー", false), ("設備作業者", false)] {
        let got = roles::role_can(&json!(role), "demo:use", &Value::Null);
        t.rec(&format!("5: 入れるのは開発者・メンテナンス者だけ（{role}）"), got == want, "");
    }
}

// ---- 6. 仮データ（§9.737） -----------------------------------------------------------------------------------------

/// 仮データの設備の並び。
fn equipments(p: &Place) -> Vec<String> {
    column(&p.master_file(), "SELECT [設備名] FROM [設備マスタ] ORDER BY [表示順]")
}

fn sample(t: &mut Net) {
    let dir = Temp::new("demosample");
    let root = dir.at("demo");
    let p = Place::at(root.clone());
    t.rec("6: 作る前は未作成", p.kind().is_none(), "");
    t.rec("6: 作ると真", p.build(false) == Ok(true), "");
    t.rec("6: 印が立つ（仮データ）", p.kind().as_deref() == Some("sample"), "");
    let stamp = || p.master_file().metadata().and_then(|m| m.modified()).expect("時刻");
    let was = stamp();
    t.rec("6: 2回目は何もしない", p.build(false) == Ok(false) && stamp() == was, "");
    let pv = conf(&p.master_file());
    let of = |k: &str| pv.iter().find(|(n, _)| n == k).map_or("", |(_, v)| v);
    let eq = equipments(&p);
    t.rec("6: 設備が入る", eq == EQUIPMENTS, format!("{eq:?}"));
    let roles = column(&p.master_file(), "SELECT [キー]||'='||[役割] FROM [データソースマスタ] ORDER BY 1 DESC");
    let want = roles == ["SIKALOTNOW=仕掛", "SIKALOTDEF=品質"];
    t.rec("6: 仕掛・品質のデータソースに役割がある（無いと仕掛が閲覧のみになる）", want, format!("{roles:?}"));
    t.rec("6: 既定のデータソースの種の目印がある（起動のときに二重に入れない）", of("__data_sources_seeded__") == "done", "");
    let dirs: Vec<&(String, String)> = pv.iter().filter(|(k, _)| k.ends_with("_path")).collect();
    let inside = dirs.len() == 4 && dirs.iter().all(|(_, v)| Path::new(v).starts_with(&root));
    t.rec("6: パス設定が全部デモの置き場の中（共有へ向かう物が無い）", inside, format!("{pv:?}"));
    contents(t, &p, of);
    let sent = |v: Vec<serde_json::Map<String, Value>>| json!(v);
    t.rec("6: 毎回同じ中身", sent(lots()) == sent(lots()), "");
    let extra = root.join("extra.txt");
    std::fs::write(&extra, "x").expect("手で足した物");
    let again = p.build(true) == Ok(true) && !extra.exists() && p.kind().as_deref() == Some("sample");
    t.rec("6: reset で全部作り直す（手で足した物も消える）", again, "");
    std::fs::write(root.join("seed.json"), r#"{"version": 2, "plan": false, "equipment": true}"#).expect("前の版の印");
    t.rec("6: 前の版が予定を入れ残した印なら作り直す", p.build(false) == Ok(true), "");
    let out: Vec<PathBuf> = files(&dir.at("")).into_iter().filter(|f| !f.starts_with(&root)).collect();
    t.rec("6: デモの置き場の外へ何も作らない", out.is_empty(), format!("{out:?}"));
}

/// 仮データの仕掛・品質・実績・予定。
fn contents<'a>(t: &mut Net, p: &Place, of: impl Fn(&str) -> &'a str) {
    let [now, def, act] = ["now", "def", "act"].map(|n| PathBuf::from(of(&format!("sikalot{n}_path"))));
    let n = column(&now, "SELECT COUNT(*) FROM 仕掛 UNION ALL SELECT COUNT(DISTINCT [BOX設計_設備名]) FROM 仕掛");
    t.rec("6: 仕掛に仮のロットが入り、設備はデモ設備だけ", n == [(LOTS * 2).to_string(), "2".into()], format!("{n:?}"));
    let kinds = rows(&now, "SELECT COUNT(DISTINCT [製造材質]),COUNT(DISTINCT [用途名]),COUNT(DISTINCT [取引先]) FROM 仕掛");
    t.rec("6: 材質・用途・取引先が偏らない（一覧の見本になる）", kinds == [["5", "5", "4"]], format!("{kinds:?}"));
    let (q, r) = (column(&def, "SELECT COUNT(*) FROM 品質データ"), column(&act, "SELECT COUNT(*) FROM 実績"));
    t.rec("6: 品質は仕掛と同じロット・実績は空の表", q == [(LOTS * 2).to_string()] && r == ["0"], format!("{q:?} {r:?}"));
    let sql = "SELECT [設備名],COUNT(*),COUNT(DISTINCT [ロット番号]) FROM [作業予定] \
        WHERE [種別]='作業' AND [有効]=-1 GROUP BY [設備名] ORDER BY [設備名]";
    let pl = rows(&p.share_file(), sql);
    let want = EQUIPMENTS.map(|e| vec![e.to_string(), PLANS.to_string(), PLANS.to_string()]);
    let ok = pl == want && Path::new(of("schedule_share_path")) == p.share_file();
    t.rec("6: 共有スケジュール（デモの置き場の中）に仮の予定が設備ごとに入る", ok, format!("{pl:?}"));
}

// ---- 7. 実データの取り込み（§9.760） -------------------------------------------------------------------------------

/// 実データの側（手元の写しに当たる物）。設定は共有を指している。
fn real_files(real: &Path) {
    std::fs::create_dir_all(real.join("act")).expect("実データの置き場");
    let make = |name: &str, sql: &str| Connection::open(real.join(name)).and_then(|c| c.execute_batch(sql)).expect("実データ");
    make(
        "master.sqlite3",
        "CREATE TABLE [設備マスタ]([設備ID] INTEGER PRIMARY KEY,[設備名] TEXT);
         INSERT INTO [設備マスタ]([設備名]) VALUES ('実設備1'),('実設備2');
         CREATE TABLE [パス設定マスタ]([設定キー] TEXT PRIMARY KEY,[設定値] TEXT,[登録者ID] TEXT,[更新者ID] TEXT,[登録日時] DATETIME,[更新日時] DATETIME);
         INSERT INTO [パス設定マスタ]([設定キー],[設定値]) VALUES ('schedule_share_path','\\\\share\\sched'),('update_dir','\\\\share\\upd'),
           ('records_share_dir','\\\\share\\rec'),('rne_extract_enabled','on'),('sikalotnow_path','\\\\share\\now.sqlite3');",
    );
    make("now.sqlite3", "CREATE TABLE 仕掛(ロット番号 text); INSERT INTO 仕掛 VALUES ('R001'),('R002')");
    make("act/実績_実設備1.sqlite3", "CREATE TABLE 実績(ロット番号 text); INSERT INTO 実績 VALUES ('R001')");
    make("sched.sqlite3", "CREATE TABLE 作業予定(ロット番号 text); INSERT INTO 作業予定 VALUES ('R001')");
    std::fs::write(real.join("broken.sqlite3"), "not a database").expect("壊れた写し");
}

fn source(key: &str, label: &str, folder: bool, files: &[(&str, Option<PathBuf>)]) -> Real {
    Real { key: key.into(), label: label.into(), folder, files: files.iter().map(|(n, p)| (n.to_string(), p.clone())).collect() }
}

fn real(t: &mut Net) {
    let dir = Temp::new("demoreal");
    let (real, root) = (dir.at("real"), dir.at("demo"));
    real_files(&real);
    let p = Place::at(root.clone());
    p.build(false).expect("先に仮データが在る");
    let bytes = || files(&real).into_iter().map(|f| (f.clone(), std::fs::read(&f).expect("実データ"))).collect::<Vec<_>>();
    let before = bytes();
    let act = [("実績_実設備1.sqlite3", Some(real.join("act/実績_実設備1.sqlite3"))), ("実績_実設備2.sqlite3", None)];
    let all = [
        source("SIKALOTNOW", "仕掛", false, &[("now.sqlite3", Some(real.join("now.sqlite3")))]),
        source("ACT", "実績", true, &act),
        source("SIKALOTDEF", "品質", false, &[("def.sqlite3", None)]),
    ];
    let master = real.join("master.sqlite3");
    let rep = p.import(&master, &all, Some(&real.join("sched.sqlite3"))).expect("取り込み");
    t.rec("7: 実データのファイルは1つも変わらない", bytes() == before, "");
    let out: Vec<PathBuf> = files(&dir.at("")).into_iter().filter(|f| !f.starts_with(&root) && !f.starts_with(&real)).collect();
    t.rec("7: デモの置き場の外へ何も作らない", out.is_empty(), format!("{out:?}"));
    t.rec("7: 印は実データの写し（仮データの印ではない）", p.kind().as_deref() == Some("real"), "");
    let eq = column(&p.master_file(), "SELECT [設備名] FROM [設備マスタ] ORDER BY [設備ID]");
    t.rec("7: マスタの中身が実データのまま（設備が食い違わない）", eq == ["実設備1", "実設備2"], format!("{eq:?}"));
    let got = column(&root.join("source/SIKALOTNOW/now.sqlite3"), "SELECT [ロット番号] FROM 仕掛 ORDER BY 1");
    t.rec("7: 元データを写せる", got == ["R001", "R002"], format!("{got:?}"));
    let act = files(&root.join("source/ACT"));
    let one = act == [root.join("source/ACT/実績_実設備1.sqlite3")];
    t.rec("7: 設備ごとのファイルの元はフォルダごと・写せた分だけ入る", one, format!("{act:?}"));
    t.rec("7: 共有スケジュールを写せる", column(&p.share_file(), "SELECT [ロット番号] FROM 作業予定") == ["R001"], "");
    settings(t, &p, &root);
    let ok = rep["skipped"] == json!(["実績: 実績_実設備2.sqlite3", "品質: def.sqlite3"]) && rep["schedule"] == "ok";
    t.rec("7: 写せなかったものを報告に挙げる", ok, rep.to_string());
    let rep = p.import(&master, &all, None).expect("予定なし");
    t.rec("7: 予定が無ければ空から始める（複製を作らない）", rep["schedule"] == "none" && !p.share_file().exists(), rep.to_string());
    let broken = [source("SIKALOTNOW", "仕掛", false, &[("now.sqlite3", Some(real.join("broken.sqlite3")))])];
    let rep = p.import(&master, &broken, None).expect("壊れた写し");
    let ok = rep["skipped"] == json!(["仕掛: now.sqlite3"]) && p.kind().as_deref() == Some("real");
    t.rec("7: 壊れた写しは報告に挙げ、残りは続ける", ok, rep.to_string());
    let failed = p.import(&real.join("無いマスタ.sqlite3"), &all, None);
    t.rec("7: マスタを写せなければ、入れたことにしない", failed.is_err() && p.kind().is_none(), format!("{failed:?}"));
    // 仮データへ戻すと、実データの写しは消えて仮データになる（混ざらない）
    p.import(&master, &all, None).expect("取り込み");
    p.build(false).expect("仮データ");
    let eq = equipments(&p);
    let ok = p.kind().as_deref() == Some("sample") && eq == EQUIPMENTS && !root.join("source/ACT").exists();
    t.rec("7: 仮データで入り直すと実データの写しは消える", ok, format!("{eq:?}"));
}

/// 取り込んだマスタの設定が、共有へ戻る道を1つも持たない。
fn settings(t: &mut Net, p: &Place, root: &Path) {
    let pc = conf(&p.master_file());
    let of = |k: &str| pc.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let dirs: Vec<_> = pc.iter().filter(|(k, _)| k.ends_with("_path") || k.ends_with("_dir")).collect();
    let inside = |v: &str| Path::new(v).starts_with(root);
    let all = !dirs.is_empty() && dirs.iter().all(|(_, v)| inside(v));
    t.rec("7: 読み先の設定が全部デモの置き場の中（共有へ向かう物が無い）", all, format!("{dirs:?}"));
    let share = p.share_file().to_string_lossy().into_owned();
    t.rec("7: 共有スケジュールの置き場はデモの複製", of("schedule_share_path") == Some(&share), "");
    let back = ["sikalotdef_path", "act_path"].iter().all(|k| of(k).is_some_and(inside));
    t.rec("7: 写せなかった元データも読み先はデモの置き場の中（共有へ戻さない）", back, format!("{pc:?}"));
    let cut = of("update_dir").is_none() && of("records_share_dir").is_none() && of("rne_extract_enabled") == Some("off");
    t.rec("7: 外の置き場の設定は空へ戻す・抽出は止める", cut, format!("{pc:?}"));
}
