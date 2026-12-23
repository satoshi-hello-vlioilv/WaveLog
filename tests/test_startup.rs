//! 起動のときにマスタへ書くこと（`startup.rs`・§9.806）。1台ぶんのアプリを起こし、マスタのファイルに残った物で確かめる。
//!
//! 固定すること: まっさらな PC でも2回目の起動から「仕掛」「品質」が決まっている／旧い `config/local.json` の運用設定は一度だけ移し、
//! 画面で消した値を次の起動で戻さない／昔は共有の予定に在った設定系の行を一度だけ写す／実績の置き場と、その完了突合が1つずつ入る／
//! **共有のマスタ**に役割の無い前の版の種が在れば、共有の側へ届く形で直す（写しへ書くだけだと次の取り込みで消える）／共有の錠を
//! ほかの PC が持っていても起動は止まらず、共有は変えない。

use crate::app::App;
use crate::kit::{head, until, Net, Temp};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

type Map = BTreeMap<String, String>;
const LAST: &str = "__box_actual_join_registered__"; // 裏の糸の最後の仕事の目印

/// 2列を読む（鍵 → 値）。まだ表が無ければ空。
fn pairs(path: &Path, sql: &str) -> Map {
    let read = || -> rusqlite::Result<Map> {
        let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut st = c.prepare(sql)?;
        let cell = |r: &rusqlite::Row, i| -> rusqlite::Result<String> { Ok(r.get::<_, Option<rusqlite::types::Value>>(i)?.map_or(String::new(), text)) };
        let rows = st.query_map([], |r| Ok((cell(r, 0)?, cell(r, 1)?)))?.collect();
        rows
    };
    read().unwrap_or_default()
}

fn text(v: rusqlite::types::Value) -> String {
    match v {
        rusqlite::types::Value::Text(s) => s,
        rusqlite::types::Value::Integer(n) => n.to_string(),
        _ => String::new(),
    }
}

fn settings(path: &Path) -> Map {
    pairs(path, "SELECT [設定キー],[設定値] FROM [パス設定マスタ]")
}

fn roles(path: &Path) -> Map {
    pairs(path, "SELECT [キー],[役割] FROM [データソースマスタ]")
}

fn calendar(path: &Path) -> Map {
    pairs(path, "SELECT [カレンダーID],[設備名] || ' ' || [曜日] FROM [稼働カレンダーマスタ]")
}

fn joins(path: &Path) -> Map {
    pairs(path, "SELECT [結合ID],[結合名] FROM [クエリ結合マスタ]")
}

fn map(of: [(&str, &str); 3]) -> Map {
    of.map(|(k, v)| (k.to_string(), v.to_string())).into()
}

/// 前の版の `config/local.json` が在る置き場。
fn home_with(home: PathBuf, local: Value) -> PathBuf {
    std::fs::create_dir_all(home.join("config")).expect("設定の置き場");
    std::fs::write(home.join("config/local.json"), local.to_string()).expect("local.json");
    home
}

fn own_master(t: &mut Net, dir: &Temp) -> PathBuf {
    let plan = dir.at("share/schedule.sqlite3");
    std::fs::create_dir_all(dir.at("share")).expect("共有");
    let old = "CREATE TABLE [作業予定] ([予定ID] INTEGER PRIMARY KEY);\
        CREATE TABLE [稼働カレンダーマスタ] ([カレンダーID] INTEGER PRIMARY KEY,[設備名] TEXT,[区分] TEXT,[曜日] INTEGER,[稼働] INTEGER);\
        INSERT INTO [稼働カレンダーマスタ] ([設備名],[区分],[曜日],[稼働]) VALUES ('昔の設備','曜日',1,-1);";
    Connection::open(&plan).and_then(|c| c.execute_batch(old)).expect("昔の共有の予定");
    let local = json!({"schedule_share_path": plan, "rne_extract_interval_sec": 600, "master_share_mode": "off"});
    let mut a = App::new(home_with(dir.at("pc"), local), &[]);
    let m = a.at("db/master.sqlite3");
    let want = map([("SIKALOTNOW", "仕掛"), ("SIKALOTDEF", "品質"), ("BOXACT", "実績")]);

    a.get("/api/access-mode"); // 起動の仕事（種）は最初の答えより先に済む
    t.rec("まっさらな PC で種がそろう（役割つき）", roles(&m) == want, format!("{:?}", roles(&m)));
    t.rec("裏の仕事が最後まで進む", until(|| settings(&m).contains_key(LAST)), "");
    let got = settings(&m);
    let moved = got.get("rne_extract_interval_sec").is_some_and(|v| v == "600") && got.get("schedule_share_path").is_some_and(|v| v.ends_with("schedule.sqlite3"));
    t.rec("旧い local.json の運用設定を移す（この PC だけの設定は移さない）", moved && !got.contains_key("master_share_mode"), format!("{got:?}"));
    let once = |m: &Path| calendar(m).values().eq(["昔の設備 1"]) && joins(m).values().eq(["BOX実績突合"]);
    t.rec("共有の予定に在った設定系の行を写し、実績の完了突合が1つ入る", once(&m), format!("{:?} {:?}", calendar(&m), joins(&m)));

    a.mode("edit");
    a.post("/api/path-config-master", json!({"rne_extract_interval_sec": "", "user_id": "t"}));
    a.restart();
    let listed = |j: &Value, at: &str| -> Map {
        let rows = j[at].as_array().into_iter().flatten().filter(|x| want.contains_key(x["key"].as_str().unwrap_or("")));
        rows.map(|x| (x["key"].as_str().unwrap_or("").to_string(), x["purpose"].as_str().unwrap_or("").to_string())).collect()
    };
    let got = listed(&a.get("/api/data-source-master"), "items");
    t.rec("2回目の起動でも、仕掛と品質が決まっている", got == want, format!("{got:?}"));
    let got = listed(&a.get("/api/catalog"), "databases");
    let known = |k: &str, v: &str| got.get(k).is_some_and(|x| x == v);
    t.rec("一覧の行き先（カタログ）にも役割が出る", known("SIKALOTNOW", "仕掛") && known("SIKALOTDEF", "品質"), format!("{got:?}"));
    t.rec("画面で消した値は、次の起動で戻らない", !settings(&m).contains_key("rne_extract_interval_sec"), "");
    t.rec("2回目の起動で増えない", once(&m), "");
    m
}

fn shared_master(t: &mut Net, dir: &Temp, m: &Path) {
    // 前の版が作った共有のマスタ（種に役割が無い）
    let make = |name: &str| {
        let p = dir.at(name).join("master.sqlite3");
        std::fs::create_dir_all(dir.at(name)).expect("共有");
        std::fs::copy(m, &p).expect("共有のマスタ");
        Connection::open(&p).and_then(|c| c.execute("UPDATE [データソースマスタ] SET [役割]=NULL WHERE [更新者ID]='seed'", [])).expect("種");
        p
    };
    let start = |share: &Path, name: &str| App::new(home_with(dir.at(name), json!({"master_db_path": share, "master_share_mode": "on"})), &[]);
    let was = map([("SIKALOTNOW", ""), ("SIKALOTDEF", ""), ("BOXACT", "実績")]);
    let want = map([("SIKALOTNOW", "仕掛"), ("SIKALOTDEF", "品質"), ("BOXACT", "実績")]);

    let one = make("share1");
    t.rec("前提: 共有のマスタの種に役割が無い", roles(&one) == was, format!("{:?}", roles(&one)));
    let _a = start(&one, "pc-a");
    t.rec("共有のマスタの側に役割が入る", until(|| roles(&one) == want), format!("{:?}", roles(&one)));
    t.rec("錠は返してある", until(|| !dir.at("share1/master.lock.json").exists()), "");

    let two = make("share2");
    let at = |minutes| (chrono::Local::now() + chrono::Duration::minutes(minutes)).format("%Y-%m-%dT%H:%M:%S").to_string();
    let lock = json!({"token": "x", "holder_login": "other", "holder_pc": "PC-OTHER", "acquired_at": at(0), "expires_at": at(10)});
    std::fs::write(dir.at("share2/master.lock.json"), lock.to_string()).expect("ほかの PC の錠");
    let bytes = std::fs::read(&two).expect("共有のマスタ");
    let mut b = start(&two, "pc-b");
    let said = until(|| b.log().contains("共有マスタの用意を見送りました"));
    let log = b.log();
    t.rec("ほかの PC が錠を持っていれば見送り、理由を記録に残す", said, head(log.lines().find(|l| l.contains("見送りました")).unwrap_or(""), 200));
    let alive = b.call("GET", "/api/access-mode", Value::Null).0 == 200;
    t.rec("起動は止まらず、共有は1バイトも変えない", alive && std::fs::read(&two).is_ok_and(|x| x == bytes), "");
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("startup");
    let m = own_master(t, &dir);
    shared_master(t, &dir, &m);
}
