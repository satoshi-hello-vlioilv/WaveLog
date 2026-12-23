//! デモモードの入切（`/api/demo`・§9.803）を、1台ぶんのアプリで通して見る。
//!
//! `test_demomode` は中身（仮データ・写し）を作る道具を直に見る。ここは画面が押す口から、開き直した後までを見る:
//!  1. 入れない端末（一般ユーザー）は理由つきで断られ、印も置き場も作らない
//!  2. 実データの写しで入る: 手元の写し・マスタ・共有の予定がデモの置き場へ入り、**共有のファイルは1バイトも変わらない**
//!  3. 開き直すとデモで動き、写した予定が見え、書いても共有へ届かない。デモ中は取り込めない
//!  4. **どのモードからでも終われる**（前は編集モードだけ・§9.803）。開き直すと元の共有を読む

use crate::app::App;
use crate::kit::{files, until, Net};
use crate::share::{titles, Share, PLAN};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const EQ: &str = "デモ切替試験設備";
const REAL_TITLE: &str = "実運用の申し送り";

/// 共有のフォルダの中身ぜんぶ（1バイトも変わらないことを見る）。
fn bytes(share: &Share) -> Vec<(PathBuf, Vec<u8>)> {
    files(&share.at("share")).into_iter().map(|p| (p.clone(), std::fs::read(&p).expect("共有のファイル"))).collect()
}

fn make(path: &Path, sql: &str) {
    Connection::open(path).and_then(|c| c.execute_batch(sql)).expect("元のファイル");
}

/// この端末の区分をマスタへ置く（どのモードにも入れる）。
fn role(app: &mut App, name: &str) {
    let on = || rusqlite::types::Value::Integer(-1);
    app.row(&[("編集可否", on()), ("スケジュール可否", on()), ("権限区分", rusqlite::types::Value::Text(name.into()))]);
}

fn demo(app: &mut App, body: Value) -> (i64, Value) {
    app.post("/api/demo", body)
}

fn says(j: &Value, word: &str) -> bool {
    j["error"].as_str().is_some_and(|e| e.contains(word))
}

fn note(app: &mut App, title: &str) -> (i64, Value) {
    app.post(&format!("{PLAN}/add"), json!({"equipment": EQ, "kind": "コメント", "title": title}))
}

pub fn run(t: &mut Net) {
    let share = Share::new("demoswitch");
    make(&share.file("now.sqlite3"), "CREATE TABLE 仕掛([ロット番号] text); INSERT INTO 仕掛 VALUES ('R001')");
    make(&share.file("def.sqlite3"), "CREATE TABLE 仕掛([ロット番号] text)");
    let [now, def] = ["now", "def"].map(|n| share.file(&format!("{n}.sqlite3")).to_string_lossy().into_owned());
    let conf = [("sikalotnow_path", &*now), ("sikalotdef_path", &*def), ("schedule_owner_enabled", "off")];
    let mut a = share.pc("PC-DEMO", &conf);
    refused(t, &mut a);
    let before = entered(t, &mut a, &share);
    inside(t, &mut a, &share, &before);
    left(t, &mut a);
}

/// 1. 入れない端末
fn refused(t: &mut Net, a: &mut App) {
    role(a, "一般ユーザー");
    a.mode("edit");
    let j = a.get("/api/demo");
    let plain = j["active"] == false && j["pending"] == false && j["canUse"] == false && j["role"] == "一般ユーザー" && j["kind"].is_null();
    t.rec("1: 状態は通常・この端末は入れない", plain, j.to_string());
    let (code, j) = demo(a, json!({"on": true}));
    t.rec("1: 入ろうとすると理由つきで断る", code == 403 && says(&j, "一般ユーザー"), format!("{code} {j}"));
    let [flag, place] = ["runtime/demo.json", "demo"].map(|p| a.at("local/WaveLog").join(p).exists());
    t.rec("1: 断ったら印も置き場も作らない", !flag && !place, format!("印 {flag} 置き場 {place}"));
    let (code, j) = demo(a, json!({"on": true, "soruce": "real"}));
    t.rec("1: 知らない鍵は断る", code == 400, format!("{code} {j}"));
}

/// 2. 実データの写しで入る。→ 入る前の共有の中身
fn entered(t: &mut Net, a: &mut App, share: &Share) -> Vec<(PathBuf, Vec<u8>)> {
    role(a, "開発者");
    a.mode("schedule");
    let (code, j) = note(a, REAL_TITLE);
    t.rec("材料: 共有の予定に1行", code == 200 && titles(a, EQ) == [REAL_TITLE], format!("{code} {j}"));
    // 写す係が元データを手元へ写し終えるまで（写しの無い元は、取り込みが「写せなかった」と数える）
    until(|| a.call("GET", "/api/table?db=SIKALOTDEF&table=仕掛", Value::Null).0 == 200);
    let before = bytes(share);
    let (code, j) = demo(a, json!({"on": true, "source": "real"}));
    let on = |k: &str| j[k] == true;
    let ok = code == 200 && on("restartNeeded") && on("seeded") && on("pending") && j["active"] == false && j["kind"] == "real";
    t.rec("2: 開発者は入れる（スケジュールモードからでも）", ok, format!("{code} {j}"));
    let got = &j["imported"];
    t.rec("2: 仕掛・品質・予定を全部写せた", got["skipped"] == json!([]) && got["schedule"] == "ok", got.to_string());
    t.rec("2: 共有のファイルは1バイトも変わらない", bytes(share) == before, "");
    before
}

/// 3. 開き直すとデモ
fn inside(t: &mut Net, a: &mut App, share: &Share, before: &[(PathBuf, Vec<u8>)]) {
    a.restart();
    let j = a.get("/api/demo");
    t.rec("3: 開き直すとデモで動く", j["active"] == true && j["pending"] == false && j["canUse"] == true, j.to_string());
    a.mode("schedule");
    let seen = titles(a, EQ);
    t.rec("3: 写した予定が見える", seen == [REAL_TITLE], format!("{seen:?}"));
    let mut lots = (0, Value::Null);
    until(|| {
        lots = a.call("GET", "/api/table?db=SIKALOTNOW&table=仕掛", Value::Null);
        lots.0 == 200
    });
    t.rec("3: 仕掛も写しで読める", lots.1["rows"].to_string().contains("R001"), format!("{} {}", lots.0, lots.1["rows"]));
    let (code, _) = note(a, "デモの中で書いた");
    let seen = titles(a, EQ);
    t.rec("3: デモで書いた予定は共有へ届かない", code == 200 && seen.len() == 2 && bytes(share) == before, format!("{code} {seen:?}"));
    let (code, j) = demo(a, json!({"on": true, "source": "real"}));
    t.rec("3: デモ中は取り込めない（実データではないので）", code == 409 && says(&j, "デモを終わって"), format!("{code} {j}"));

    a.mode("edit");
    let local = a.at("config/local.json");
    let was = std::fs::read(&local).ok();
    let there = a.at("local/WaveLog/demo/db").to_string_lossy().into_owned();
    let (code, j) = a.post("/api/storage-layout/local-config", json!({"db_dir": there}));
    t.rec(
        "3: デモ中はこの PC の置き場を変えられない（終わったあともデモの置き場を開き続ける事故を防ぐ・§9.805）",
        code == 400 && says(&j, "デモを終わって") && std::fs::read(&local).ok() == was,
        format!("{code} {j}"),
    );
}

/// 4. どのモードからでも終われる
fn left(t: &mut Net, a: &mut App) {
    a.mode("view");
    let (code, j) = demo(a, json!({"on": false}));
    t.rec("4: 閲覧モードからでも終われる", code == 200 && j["pending"] == true && j["restartNeeded"] == true, format!("{code} {j}"));
    a.restart();
    let j = a.get("/api/demo");
    let seen = titles(a, EQ);
    t.rec("4: 開き直すと通常へ戻り、共有の予定がそのまま見える", j["active"] == false && seen == [REAL_TITLE], format!("{j} {seen:?}"));
    let j = a.get("/api/build");
    let unknown = j.get("restartNeeded").is_some_and(Value::is_null) && j["shell"] == "";
    t.rec("4: 版の答え: 窓の外では「分からない」（開き直し不要と言わない）", unknown, j.to_string());
}
