//! マスタを共有に置くための書込サイクル（§9.263→§9.807）。
//!
//! 書込サイクルの1手ずつ（錠・取り込み・送り直し・押し出し・控え）は凍結した場面の表（`fixtures/parity/master_cycle.json`）が見張る。
//! ここで固定するのは、**本物のアプリを起こして、画面が使う口からマスタを書いたとき**の約束:
//!  1. 共有に置いていなければ何も変わらない（写しも錠も作らない）
//!  2. 共有に置くと、開くのは手元の写し（起動のときに取り込む）
//!  3. 書くと共有へ押し出し、改訂番号を1つ上げ、錠を返す。当てる前に取り直す（ほかの PC の変更を消さない）
//!  4. ほかの人の錠があれば待たせず理由を返す（誰が・あと何秒）・自分の錠は引き継ぐ（§9.384）
//!  5. 断った書込・何も書かない書込は共有のファイルに触らない
//!  6. 共有が消えても読みは続く
//!  8. 書き出せなかった変更を次の取り直しで消さない（§9.576）。画面へは応答の頭（`X-WL-Master-Notice`）で言う
//!  9. 共有へ届かないまま起動しても、書き出せていない変更を消さない
//!  10. 手元の写しが壊れたら、脇へ逃がして共有から作り直す（書き出せていない印を残して、種だけの写しを共有へ送らない）・
//!      共有のファイルが壊れたら、直し方を言う・作り直せない物は動かさずに言う（§9.903）
//!  11. 起動の瞬間に開けなければ少し待つ。待っても駄目なら言う（§9.906）
//!  12. 動いている途中で一瞬開けなくても、読めていた設定のまま動く（§9.907）
//!  14. 自分では何も書かない PC にも、ほかの PC が直したマスタが届く（§9.930）
//!  13. 書いている最中に停電・強制終了しても、次の起動でふだんどおり読める（§9.908）

use crate::app::App;
use crate::kit::{files, rx, until, until_for, Net, Temp};
use chrono::{Duration, Local};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Instant;

const KEY: &str = "rne_extract_interval_sec";
/// もう1つの設定（ほかの PC が書く側）。
const OTHER: &str = "rne_assets_dir";
const DOOR: &str = "/api/path-config-master";

fn open(path: &Path) -> Connection {
    let c = Connection::open(path).expect("マスタ");
    c.busy_timeout(std::time::Duration::from_secs(10)).expect("待ち");
    c
}

fn one(path: &Path, sql: &str, args: &[&str]) -> Option<String> {
    let text = |r: &rusqlite::Row| r.get::<_, Option<String>>(0);
    open(path).query_row(sql, rusqlite::params_from_iter(args), text).ok().flatten()
}

fn value_of(path: &Path, key: &str) -> Option<String> {
    one(path, "SELECT [設定値] FROM [パス設定マスタ] WHERE [設定キー]=?", &[key])
}

fn value(path: &Path) -> String {
    value_of(path, KEY).unwrap_or_default()
}

fn rev(path: &Path) -> i64 {
    one(path, "SELECT CAST([値] AS TEXT) FROM [共有メタ] WHERE [キー]='master_revision'", &[]).and_then(|v| v.parse().ok()).unwrap_or(0)
}

/// 別の端末が共有へ書いた、の代わり（中身と改訂番号を進める）。
fn other_pc_writes(path: &Path, val: &str) {
    let next = (rev(path) + 1).to_string();
    let c = open(path);
    c.execute("UPDATE [パス設定マスタ] SET [設定値]=? WHERE [設定キー]=?", [val, KEY]).expect("別の端末の書込");
    c.execute("INSERT OR REPLACE INTO [共有メタ] ([キー],[値]) VALUES ('master_revision',?)", [&next]).expect("改訂番号");
}

/// 画面が使う口で1つ書いた結果。
struct Wrote {
    code: i64,
    said: Value,
    notice: String,
}

impl Wrote {
    fn show(&self) -> String {
        format!("{} {} {}", self.code, self.said, self.notice)
    }
}

fn write_to(app: &mut App, key: &str, val: &str) -> Wrote {
    let (code, said) = app.post(DOOR, json!({key: val, "user_id": "tester"}));
    Wrote { code, said, notice: app.notice.clone() }
}

fn write(app: &mut App, val: &str) -> Wrote {
    write_to(app, KEY, val)
}

/// マスタを共有に置いた場面（共有のファイルと、その錠）。
struct Desk {
    dir: Temp,
    share: PathBuf,
    lock: PathBuf,
}

impl Desk {
    /// マスタを共有に置いた1台（共有とみなすかは綴りでなく設定で決める）。
    fn pc(&self, name: &str) -> App {
        let home = self.dir.at(name);
        std::fs::create_dir_all(home.join("config")).expect("設定の置き場");
        let conf = json!({"master_db_path": self.share, "master_share_mode": "on"});
        std::fs::write(home.join("config/local.json"), conf.to_string()).expect("local.json");
        let mut a = App::new(home, &[]);
        a.mode("edit");
        a
    }

    fn put_lock(&self, login: &str, pc: &str, secs: i64) {
        let at = |s: i64| (Local::now() + Duration::seconds(s)).format("%Y-%m-%dT%H:%M:%S").to_string();
        let v = json!({"token": "x", "holder_login": login, "holder_pc": pc, "acquired_at": at(0), "expires_at": at(secs)});
        std::fs::write(&self.lock, v.to_string()).expect("錠");
    }

    /// 当てたあと・押し出す前に共有が書けなくなる、を作る。写しの書込を待たせておき、錠を取って取り直しも済んだところで共有を
    /// 壊してから、書かせる（始める前から壊れていれば、取り直せないので書込そのものを断る＝別の約束）。
    fn unpushed(&self, app: &mut App, mirror: &Path, val: &str) -> Wrote {
        let keep = self.share.with_file_name("broken.keep");
        let hold = open(mirror);
        hold.execute_batch("BEGIN IMMEDIATE").expect("写しを掴む");
        let got = std::thread::scope(|s| {
            let run = s.spawn(|| write(app, val));
            until(|| self.lock.exists());
            std::thread::sleep(std::time::Duration::from_millis(1500)); // 待ち: 錠の確かめ（0.3秒）と取り直しが済み、写しへ書くところで止まるまで（外からは見えない）
            std::fs::rename(&self.share, &keep).expect("共有をどける");
            std::fs::create_dir(&self.share).expect("置き換えられない形");
            hold.execute_batch("ROLLBACK").expect("写しを放す");
            run.join().expect("書込")
        });
        std::fs::remove_dir(&self.share).expect("元へ戻す");
        std::fs::rename(&keep, &self.share).expect("元へ戻す");
        got
    }
}

fn mirrors(app: &App) -> Vec<PathBuf> {
    files(&app.at("")).into_iter().filter(|p| p.file_name().is_some_and(|n| n == "master.local.sqlite3")).collect()
}

/// 11. 壊れてはいないが、起動の瞬間だけ開けない（ウイルス対策ソフトや写しの道具が掴んでいる）
fn shut(t: &mut Net) {
    let dir = Temp::new("shut");
    let share = dir.at("share");
    std::fs::create_dir_all(&share).expect("共有");
    let mut a = App::new(dir.at("pc"), &[("records_share_dir", &share.to_string_lossy())]);
    let place = |a: &mut App| {
        let j = a.post("/api/measurement/backup", json!({"id": "R1", "equipment": "LS4", "lotNo": "L1", "status": "編集中", "updatedAt": "2026-10-01T00:00:00Z", "payload": "{}"})).1;
        j["meas_path"].as_str().unwrap_or("").contains("/share/")
    };
    a.mode("edit");
    t.rec("11: 前提: 測定の記録は共有へ入る", place(&mut a), "");
    for ms in [1000, 8000] {
        let (p, kept) = (a.at("db/master.sqlite3"), a.at("db/kept"));
        a.stop();
        std::fs::rename(&p, &kept).expect("隠す");
        std::fs::create_dir(&p).expect("開けない物を置く");
        let back = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(ms));
            std::fs::remove_dir(&p).expect("どける");
            std::fs::rename(&kept, &p).expect("戻す");
        });
        a.restart();
        let said = a.get("/api/access-mode")["masterError"].as_str().unwrap_or("").to_string();
        back.join().expect("戻す糸");
        let (there, n) = (place(&mut a), format!("{}秒: {said}", ms / 1000));
        if ms == 1000 {
            t.rec("11: 1秒だけ開けなくても、待って始まり、測定の記録は共有へ入る", there && said.is_empty(), n);
        } else {
            t.rec("11: 待っても開けなければ、置き場を読めていないことと次の一手を言う", said.contains("この PC にだけ入り") && said.contains("開き直して"), n);
        }
    }
    a.restart();
    let said = a.get("/api/access-mode")["masterError"].as_str().unwrap_or("").to_string();
    t.rec("11: 開き直せば、いつもの置き場に戻る", place(&mut a) && said.is_empty(), said);
}

/// 答えがマスタ次第の口 → （道・状態・答え）。
fn doors(a: &mut App) -> Vec<(String, i64, Value)> {
    let eq = "equipment=LS4";
    let gets = [
        "/api/path-config-master".to_string(),
        format!("/api/schedule/plan?{eq}"),
        "/api/schedule/overview".into(),
        format!("/api/schedule/history?{eq}"),
        "/api/measurement/actuals?from=2026-12-01&to=2026-12-31".into(),
    ];
    let mut out: Vec<(String, i64, Value)> = Vec::new();
    for p in gets {
        let (code, v) = a.call("GET", &p, Value::Null);
        out.push((p, code, v));
    }
    let p = "/api/measurement/record-dates";
    let (code, v) = a.post(p, json!({"items": [{"id": "x", "equipment": "LS4", "at": "2026-12-31T00:30:00"}]}));
    out.push((p.into(), code, v));
    out
}

fn codes(v: &[(String, i64, Value)]) -> String {
    v.iter().map(|x| format!("{} {} {}", x.0, x.1, x.2["error"])).collect::<Vec<_>>().join(" / ")
}

/// 動いている途中で、マスタを一瞬開けない（掴まれている）とき。
fn blink(t: &mut Net) {
    let dir = Temp::new("blink");
    let ups = dir.at("updates").to_string_lossy().into_owned();
    std::fs::create_dir_all(&ups).expect("更新の置き場");
    let mut a = App::new(dir.at("pc"), &[("schedule_share_path", &dir.at("schedule.sqlite3").to_string_lossy())]);
    a.mode("edit");
    for (k, v) in [("update_dir", ups.as_str()), ("cleanup_auto_enabled", "off"), ("cleanup_keep_days", "400"), ("db_mirror_interval_sec", "77")] {
        write_to(&mut a, k, v);
    }
    let look = |a: &mut App| {
        let (up, clean, copy) = (a.get("/api/app/update"), a.get("/api/cleanup"), a.get("/api/db-mirror"));
        json!([up["dir"], clean["policy"]["auto"], clean["policy"]["keepDays"], copy["interval_sec"]])
    };
    let want = json!([ups, false, 400, 77]);
    // 写す係が最初の状態を控えるまでは、写しの口は 503 で断る（起こした直後・§9.910）
    assert!(until(|| a.call("GET", "/api/db-mirror", Value::Null).0 == 200), "写しの状態が控えられない");
    let first = look(&mut a);
    let open = doors(&mut a);
    t.rec("12: 前提: 決めた設定（更新の置き場・掃除の入切と日数・写しの間隔）で動いている", first == want, first.to_string());
    let (p, kept) = (a.at("db/master.sqlite3"), a.at("db/kept"));
    std::fs::rename(&p, &kept).expect("隠す");
    std::fs::create_dir(&p).expect("開けない物を置く");
    let now = look(&mut a);
    let shut = doors(&mut a);
    t.rec("12: マスタを一瞬開けなくても、読めていた設定のまま動く（既定へ変わらない）", now == want, now.to_string());
    let all = |v: &[(String, i64, Value)], code: i64| v.iter().all(|x| x.1 == code);
    t.rec("12: 前提: 共通設定・予定・俯瞰・過去履歴・測定実績・記録の日付は、ふだんは答える", all(&open, 200) && open[1].2["configured"] == json!(true), codes(&open));
    let said = shut.iter().all(|x| x.2["error"].as_str().is_some_and(|e| e.contains("マスタを開け")));
    t.rec("12: 開けないあいだは理由を言って断る（空の設定・「未設定」・ずれた作業日を答えない）", shut.iter().all(|x| x.1 >= 500) && said, codes(&shut));
    std::fs::remove_dir(&p).expect("どける");
    std::fs::rename(&kept, &p).expect("戻す");
    write_to(&mut a, "cleanup_keep_days", "500");
    let back = look(&mut a);
    t.rec("12: 開けるようになれば、変えた設定がすぐ効く", back[2] == json!(500), back.to_string());
}

/// 書いている最中に停電・強制終了したときの形にする（途中まで書いた本体と、元へ戻すための書きかけの控え `-journal`）。
fn cut_off(p: &Path) {
    let side = |p: &Path, tail: &str| PathBuf::from(format!("{}{tail}", p.display()));
    let (aside, journal) = (side(p, ".cut"), side(p, "-journal"));
    let c = open(p);
    c.execute_batch("PRAGMA cache_size=2; BEGIN IMMEDIATE; CREATE TABLE zz_cut(a);").expect("書き始める");
    for _ in 0..400 {
        c.execute("INSERT INTO zz_cut VALUES (?)", ["x".repeat(900)]).expect("途中まで書く");
    }
    std::fs::copy(p, &aside).expect("本体");
    std::fs::copy(&journal, side(&aside, "-journal")).expect("控え");
    c.execute_batch("ROLLBACK").expect("写しだけ残す");
    drop(c);
    std::fs::rename(side(&aside, "-journal"), &journal).expect("控えを置く");
    std::fs::rename(&aside, p).expect("本体を置く");
}

fn found_dbs(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            found_dbs(&p, out);
        } else if p.extension().is_some_and(|x| x == "sqlite3") {
            out.push(p);
        }
    }
}

/// 書いている最中に電源が落ちた次の起動（この PC が書くファイルの全部）。
fn power_loss(t: &mut Net) {
    let dir = Temp::new("power");
    let share = dir.at("share");
    std::fs::create_dir_all(&share).expect("共有");
    let conf = [("records_share_dir", share.to_string_lossy().into_owned()), ("schedule_share_path", share.join("schedule.sqlite3").to_string_lossy().into_owned())];
    let conf: Vec<(&str, &str)> = conf.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let mut a = App::new(dir.at("pc"), &conf);
    a.mode("edit");
    let rec = json!({"id": "R1", "equipment": "LS4", "lotNo": "L1", "status": "編集中", "updatedAt": "2026-10-01T00:00:00Z", "payload": "{\"id\":\"R1\"}"});
    a.post("/api/measurement/backup", rec.clone());
    a.post("/api/terminal/records/put", json!({"origin": "x", "records": [{"id": "R1", "updatedAt": "2026-10-01T00:00:00Z"}]}));
    a.get("/api/schedule/plan?equipment=LS4");
    // ふだんどおりか: 知らせが無い・記録と端末の控えが読める・次の保存も共有へ入る
    let look = |a: &mut App| {
        let said = a.get("/api/access-mode")["masterError"].as_str().unwrap_or("").to_string();
        // 共有の記録を戻すのは裏の糸（画面は写し終えたら読み直す）
        let list = until(|| a.get("/api/measurement/backup/list-view")["count"] == json!(1));
        let plan = a.get("/api/schedule/plan?equipment=LS4")["configured"].clone();
        let kept = a.get("/api/terminal/records")["items"].as_array().map_or(0, Vec::len);
        let save = a.post("/api/measurement/backup", rec.clone()).1["meas_path"].as_str().unwrap_or("").contains("/share/");
        (said.is_empty() && list && plan == json!(true) && kept == 1 && save, format!("知らせ=「{said}」 一覧={list} 予定={plan} 端末の控え={kept} 保存は共有へ={save}"))
    };
    let (ok, n) = look(&mut a);
    t.rec("13: 前提: 記録・端末の控え・予定がふだんどおり読める", ok, n);
    let mut dbs = Vec::new();
    found_dbs(&dir.at(""), &mut dbs);
    t.rec("13: 前提: この PC が書くファイルが4本ある（マスタ・記録・端末の控え・予定の写し）", dbs.len() == 4, format!("{dbs:?}"));
    for p in dbs {
        a.stop();
        cut_off(&p);
        a.restart();
        let (ok, n) = look(&mut a);
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        t.rec(&format!("13: {name} を書いている最中に電源が落ちても、次の起動はふだんどおり"), ok, n);
    }
}

pub fn run(t: &mut Net) {
    power_loss(t);
    blink(t);
    shut(t);
    let dir = Temp::new("mshare");
    let share = dir.at("share/master.sqlite3");
    std::fs::create_dir_all(dir.at("share")).expect("共有");
    plain(t, &dir, &share);
    let d = Desk { lock: dir.at("share/master.lock.json"), dir, share };
    let mut a = d.pc("pc-a");
    // 最初の取り込みは裏の糸。ファイルは中身より先にできるので、「在る」でなく中身で待つ
    let same = until(|| mirrors(&a).first().is_some_and(|m| value(m) == "601"));
    let found = mirrors(&a);
    t.rec("2: 起動のときに手元の写しができ、中身は共有と同じ", same && found.len() == 1, format!("{found:?}"));
    let mirror = found[0].clone();
    t.rec("2: 済んだマスタなら、起動だけでは共有を変えない", rev(&d.share) == 0 && !d.lock.exists(), "");
    cycle(t, &d, &mut a, &mirror);
    arrives(t, &d, &mut a, &mirror);
    locks(t, &d, &mut a, &mirror);
    untouched(t, &d, &mut a, &mirror);
    unpushed(t, &d, &mut a, &mirror);
    unreachable(t, &d, &mut a, &mirror);
    broken(t, &d, &mut a, &mirror);
}

/// 14. 見張り（30秒ごと）。この PC は何も書かない
fn arrives(t: &mut Net, d: &Desk, a: &mut App, mirror: &Path) {
    let mut beat = || a.post("/api/heartbeat", json!({})).1["masters"].as_str().unwrap_or_default().to_string();
    let (before, still) = (beat(), beat());
    other_pc_writes(&d.share, "1401");
    let got = until_for(75, || value(mirror) == "1401");
    t.rec("14: 自分では何も書かない PC にも、ほかの PC が直したマスタが届く", got, value(mirror));
    let after = beat();
    t.rec("14: 画面は「生きている」の答えで、変わったことが分かる", !before.is_empty() && before == still && after != before, format!("{before} → {after}"));
    t.rec("14: 取り込むだけで、共有は変えない・錠も作らない", rev(&d.share) == rev(mirror) && !d.lock.exists(), "");
    // 行を保存する直前の画面は、見張りの30秒を待たずに取り込ませる（§9.932）
    other_pc_writes(&d.share, "1402");
    let said = a.get("/api/masters/fresh");
    t.rec("14: 頼めば、その場で取り込む", said["ok"] == json!(true) && value(mirror) == "1402", format!("{said} {}", value(mirror)));
    write(a, "603"); // 次の節の前提へ戻す
}

/// 中身を 0 の並びにする（書いた直後の停電でこうなる）。
fn ruin(p: &Path) {
    let n = p.metadata().expect("大きさ").len() as usize;
    std::fs::write(p, vec![0u8; n]).expect("壊す");
}

/// 10. 壊れたファイル
fn broken(t: &mut Net, d: &Desk, a: &mut App, mirror: &Path) {
    let problem = |a: &mut App| a.get("/api/access-mode")["masterError"].as_str().unwrap_or("").to_string();
    a.stop();
    ruin(mirror);
    let mark = mirror.with_file_name("master.local.sqlite3.unpushed.json");
    std::fs::write(&mark, json!({"base": rev(&d.share)}).to_string()).expect("書き出せていない印");
    let was = (value(&d.share), rev(&d.share));
    a.restart();
    a.mode("edit");
    let ok = value(mirror) == "901" && problem(a).is_empty();
    t.rec("10: 手元の写しが壊れていても、起動で共有から作り直す", ok, format!("{} {}", value(mirror), problem(a)));
    let kept = mirror.with_file_name("master.local.sqlite3.broken").exists();
    t.rec("10: 壊れた物は捨てずに脇へ残す", kept, "");
    until(|| !d.lock.exists());
    let same = (value(&d.share), rev(&d.share)) == was && !mark.exists();
    t.rec("10: 書き出せていない印が残っていても、共有を種で上書きしない", same, value(&d.share));
    ruin(mirror);
    let got = write(a, "1001");
    t.rec("10: 動いている間に壊れても、次の書込で作り直して書ける", got.code == 200 && value(&d.share) == "1001", got.show());

    let good = std::fs::read(&d.share).expect("共有");
    ruin(&d.share);
    let got = write(a, "1002");
    let said = got.said["error"].as_str().unwrap_or("").to_string();
    let ok = got.code >= 500 && said.contains("壊れていて読めません") && said.contains("名前を変えて") && !said.contains("  ") && value(mirror) == "1001";
    t.rec("10: 共有のファイルが壊れていたら、直し方を言って断る", ok, got.show());
    std::fs::rename(&d.share, d.share.with_file_name("master.sqlite3.old")).expect("言われたとおりに名前を変える");
    let got = write(a, "1003");
    let both = (value(&d.share), value_of(&d.share, OTHER));
    t.rec("10: 言ったとおりにすると、手元の写しから作り直せる", got.code == 200 && both == ("1003".into(), Some("D".into())), format!("{both:?}"));
    std::fs::write(&d.share, good).expect("戻す");

    a.stop();
    ruin(mirror);
    std::fs::rename(&d.share, d.share.with_file_name("keep.sqlite3")).expect("共有をどける");
    std::os::unix::fs::symlink(d.share.file_name().expect("名前"), &d.share).expect("共有の応答不良のかわり");
    a.restart();
    let why = problem(a);
    t.rec("10: 作り直せない（共有に届かない）ときは、画面へ言う", why.contains("取り込めていません") && why.contains("開き直して"), &why);

    a.stop();
    std::fs::remove_file(&d.share).expect("道を片付ける");
    ruin(mirror);
    a.restart();
    let why = problem(a);
    t.rec("10: 写しが壊れ、共有にも無いときも言う（空のマスタで黙って始めない）", why.contains("マスタのファイルがありません"), &why);

    let mut solo = App::new(d.dir.at("solo"), &[]);
    solo.settled();
    solo.stop();
    let m = solo.at("db/master.sqlite3");
    ruin(&m);
    let was = std::fs::read(&m).expect("マスタ");
    solo.restart();
    let why = problem(&mut solo);
    let ok = why.contains("壊れています") && why.contains("master.sqlite3") && std::fs::read(&m).expect("マスタ") == was;
    t.rec("10: 共有に置いていないマスタは、動かさずに言う", ok, &why);
}

/// 1. 共有に置いていない PC。終わったら、そのマスタを共有へ置く（種も引き継ぎも済んでいて、起動のときに書く物が無い）。
fn plain(t: &mut Net, dir: &Temp, share: &Path) {
    let mut a = App::new(dir.at("plain"), &[("pc_name", "PC1")]);
    a.mode("edit");
    let m = a.at("db/master.sqlite3");
    until(|| value_of(&m, "__box_actual_join_registered__").is_some()); // 起動の裏の仕事が書き終わるまで
    let got = write(&mut a, "601");
    t.rec("1: 共有でなければ、手元のマスタへそのまま書く", got.code == 200 && value(&m) == "601" && got.notice.is_empty(), got.show());
    let nothing = mirrors(&a).is_empty() && !a.at("db/master.lock.json").exists() && rev(&m) == 0;
    t.rec("1: 写しも錠も作らない・改訂番号も付けない", nothing, "");
    drop(a);
    std::fs::copy(&m, share).expect("共有へ置く");
}

/// 3. 書込サイクル
fn cycle(t: &mut Net, d: &Desk, a: &mut App, mirror: &Path) {
    let got = write(a, "602");
    t.rec("3: 書くと共有へ押し出す", got.code == 200 && value(&d.share) == "602", got.show());
    let both = (rev(&d.share), rev(mirror));
    t.rec("3: 改訂番号が1つ上がる（共有も写しも）", both == (1, 1), format!("{both:?}"));
    t.rec("3: 終わったら錠を返す", !d.lock.exists(), "");
    let mut b = d.pc("pc-b");
    let got = write_to(&mut b, OTHER, "B");
    t.rec("3: もう1台が書いた物も共有に入る", got.code == 200 && value_of(&d.share, OTHER).as_deref() == Some("B"), got.show());
    t.rec("3: 前提: 1台目の写しはまだ古い", value_of(mirror, OTHER).as_deref() != Some("B"), "");
    let got = write(a, "603");
    let now = (value(&d.share), value_of(&d.share, OTHER));
    let ok = got.code == 200 && now == ("603".into(), Some("B".into()));
    t.rec("3: 当てる前に取り直すので、ほかの PC の変更を消さない", ok, format!("{now:?}"));
    let who = one(&d.share, "SELECT [更新者ID] FROM [パス設定マスタ] WHERE [設定キー]=?", &[OTHER]);
    t.rec("3: 本文の更新者を残す", who.as_deref() == Some("tester"), format!("{who:?}"));
}

/// 4. 錠
fn locks(t: &mut Net, d: &Desk, a: &mut App, mirror: &Path) {
    let (login, pc) = a.me();
    t.rec("4: 前提: 端末の名前は写したマスタの`pc_name`", pc == "PC1", &pc);
    let bytes = || std::fs::read(&d.share).expect("共有");
    d.put_lock("other", "PC2", 20);
    let (was, at) = (bytes(), Instant::now());
    let got = write(a, "604");
    let said = got.said["error"].as_str().unwrap_or("").to_string();
    let ok = got.code == 409 && said.contains("other") && said.contains("PC2") && rx(r"約\d+秒").hit(&said);
    t.rec("4: ほかの人が更新中なら 409 で断る（誰が・あと何秒）", ok, got.show());
    let quick = at.elapsed().as_secs() < 5 && bytes() == was && value(mirror) == "603";
    t.rec("4: 待たせない・共有も写しも変えない", quick, format!("{:?}", at.elapsed()));
    t.rec("4: 人の錠を消さない", d.lock.exists(), "");
    d.put_lock("other", "PC2", -5);
    let ok = write(a, "605").code == 200 && value(&d.share) == "605" && !d.lock.exists();
    t.rec("4: 期限の切れた錠は引き取って書ける", ok, "");
    d.put_lock(&login, &pc, 20);
    let ok = write(a, "606").code == 200 && value(&d.share) == "606";
    t.rec("4: 自分の錠が残っていても、自分は書ける（§9.384）", ok, "");
    d.put_lock(&login, "PC-OTHER", 20);
    let code = write(a, "607").code;
    t.rec("4: 名前が同じでも端末が違えば断る", code == 409, code.to_string());
    std::fs::remove_file(&d.lock).expect("錠を片付ける");
}

/// 5. 書かなければ共有に触らない ・ 6. 共有が消えても読みは続く
fn untouched(t: &mut Net, d: &Desk, a: &mut App, mirror: &Path) {
    let state = || (d.share.metadata().and_then(|m| m.modified()).expect("時刻"), rev(&d.share));
    let was = state();
    let got = write_to(a, "rne_extract_enabled", "へん");
    let ok = got.code == 400 && state() == was && !d.lock.exists();
    t.rec("5: 断った書込は共有のファイルに触らず、錠も残さない", ok, got.show());
    let gone = d.share.with_file_name("gone.sqlite3");
    std::fs::rename(&d.share, &gone).expect("共有を消す");
    let (code, j) = a.call("GET", DOOR, Value::Null);
    let ok = code == 200 && value(mirror) == "606" && j.to_string().contains("606");
    t.rec("6: 共有が消えても読みは写しで続く", ok, code.to_string());
    std::fs::rename(&gone, &d.share).expect("共有を戻す");
}

/// 8. 書き出せなかった変更
fn unpushed(t: &mut Net, d: &Desk, a: &mut App, mirror: &Path) {
    let got = d.unpushed(a, mirror, "801");
    t.rec("8: 書き出せなくても保存は通り、画面へ言う", got.code == 200 && got.notice.contains("書き出せません"), got.show());
    t.rec("8: 変更は写しに残り、錠は返す", value(mirror) == "801" && !d.lock.exists(), "");
    let got = write_to(a, OTHER, "C");
    let both = value(&d.share) == "801" && value_of(&d.share, OTHER).as_deref() == Some("C");
    t.rec("8: 次の書込の頭で送り直し、両方が共有へ出る", both, got.show());
    t.rec("8: 送り直したことを言う", got.notice.contains("送り直しました"), &got.notice);
    d.unpushed(a, mirror, "802");
    other_pc_writes(&d.share, "899");
    let got = write_to(a, OTHER, "D");
    let both = (value(&d.share), value(mirror));
    let ok = both == ("899".into(), "899".into());
    t.rec("8: 共有が先に進んでいたら、共有を取り込む（人の変更を踏み潰さない）", ok, format!("{both:?}"));
    let aside: Vec<PathBuf> = files(mirror.parent().expect("置き場"))
        .into_iter()
        .filter(|p| p.file_name().is_some_and(|n| rx(r"^master\.unpushed\..*\.sqlite3$").hit(&n.to_string_lossy())))
        .collect();
    let kept = aside.len() == 1 && value(&aside[0]) == "802" && got.notice.contains(&*aside[0].to_string_lossy());
    t.rec("8: 自分の変更は控えのファイルに残し、場所まで言う", kept, &got.notice);
}

/// 9. 届かないまま起動
fn unreachable(t: &mut Net, d: &Desk, a: &mut App, mirror: &Path) {
    let keep = d.share.with_file_name("keep.sqlite3");
    d.unpushed(a, mirror, "901");
    std::fs::rename(&d.share, &keep).expect("共有をどける");
    std::os::unix::fs::symlink(d.share.file_name().expect("名前"), &d.share).expect("自分を指す道"); // 共有の応答不良のかわり（確かめようとすると「分からない」）
    a.restart();
    a.mode("edit");
    until(|| a.log().contains("取り込めませんでした"));
    t.rec("9: 届かないまま起動しても、写しの変更は消えない", value(mirror) == "901", value(mirror));
    let got = write(a, "902");
    let ok = got.code == 503 && got.said["error"].as_str().is_some_and(|e| e.contains("残っています")) && value(mirror) == "901";
    t.rec("9: 届かない間の書込は理由つきで断る（写しを上書きしない）", ok, got.show());
    std::fs::remove_file(&d.share).expect("道を片付ける");
    std::fs::rename(&keep, &d.share).expect("共有を戻す");
    a.restart();
    let sent = until(|| value(&d.share) == "901") && until(|| !d.lock.exists());
    t.rec("9: 届くようになった起動で送り直す", sent, value(&d.share));
}
