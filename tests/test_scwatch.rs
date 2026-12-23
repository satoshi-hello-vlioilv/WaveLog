//! 共有スケジュールの見張り（§9.188・§9.791）。
//!
//! 読むたびに共有ファイル全体を写すと、共有越しでは1回が数百msかかり、そのあいだ共有を掴むので他の端末の書込とぶつかる。改訂番号だけを
//! 見て、変わったときだけ写す。見張りは Rust の1か所（`schedule_watcher`・`plan_prep`）。共有のファイルを「ほかの PC」として直に書き換え、
//! 画面が読む口だけで見る。崩れると**古い予定を見せ続ける**か**共有を掴み続ける**ことになる次の点を固定する。
//!  1. 間隔の内側なら共有へ触らない（写しをそのまま使う）
//!  2. **共有ファイルの見かけが変わったら、間隔の内側でも写し直す**（改訂番号を上げない差し替えも）
//!  3. 写した直後は休む。ただし書込役が「ここまで書いた」と答えた番号へ届くまでは休まない（§9.613・`test_scowner`が2台で見る）
//!  4. 見張らない設定では読むたびに写す
//!  5. 共有が読めないときは**写しを使い続け**、理由を言う。読めるようになったら理由は消える
//!  6. 誰も開いていなくても、裏の周回が変化に気づく

use crate::app::App;
use crate::kit::{until, Net};
use crate::share::{titles, Share, SYNC, SYNCING};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::fs::write;
use std::time::Duration;

const EQ: &str = "見張り試験設備";
const TABLES: &str = "
    CREATE TABLE IF NOT EXISTS [スケジュールメタ] ([改訂番号] INTEGER, [最終更新者ID] TEXT, [最終更新日時] DATETIME);
    CREATE TABLE IF NOT EXISTS [作業予定] ([予定ID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [表示順] INTEGER, [種別] TEXT,
        [予定名称] TEXT, [状態] TEXT, [有効] INTEGER, [ロット番号] TEXT, [検査番号] TEXT, [鋳造番号] TEXT, [明細JSON] TEXT, [固定開始日時] TEXT,
        [見積分] REAL, [実績測定ID] TEXT, [備考] TEXT, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME);
    INSERT INTO [スケジュールメタ] SELECT 0,'','' WHERE NOT EXISTS (SELECT 1 FROM [スケジュールメタ]);";

/// ほかの PC が予定を1行足す → いまの改訂番号（`bump` が偽なら、改訂番号を上げない差し替え）。
fn other(share: &Share, title: &str, bump: bool) -> i64 {
    std::thread::sleep(Duration::from_millis(20)); // 待ち: ファイルの更新時刻が前と違う値になるまで
    let c = Connection::open(share.plan()).expect("共有のファイル");
    c.execute_batch(TABLES).expect("前の版の表");
    let add = "INSERT INTO [作業予定] ([設備名],[表示順],[種別],[予定名称],[状態],[有効]) \
               SELECT ?1, COUNT(*)+1, 'コメント', ?2, '予定', 1 FROM [作業予定]";
    c.execute(add, [EQ, title]).expect("予定の1行");
    c.execute("UPDATE [スケジュールメタ] SET [改訂番号]=[改訂番号]+?", [i64::from(bump)]).expect("改訂番号");
    c.query_row("SELECT [改訂番号] FROM [スケジュールメタ]", [], |r| r.get(0)).expect("改訂番号")
}

fn status(a: &mut App) -> Value {
    a.get(SYNC)
}

fn count(a: &mut App, key: &str) -> i64 {
    status(a)[key].as_i64().unwrap_or(-1)
}

/// 「いま取り込む」。
fn take(a: &mut App) -> Value {
    a.post("/api/schedule/sync-now", json!({})).1
}

pub fn run(t: &mut Net) {
    let share = Share::new("scwatch");
    other(&share, "A", true);
    let mut a = share.pc("PC-A", &[("schedule_watch_interval_sec", "60"), ("schedule_watch_pause_sec", "0")]);
    quiet(t, &mut a);
    changes(t, &share, &mut a);
    broken(t, &share, &mut a);
    round(t, &share);
    places(t, &share, &mut a);
}

/// 1: 間隔の内側では写さない。
fn quiet(t: &mut Net, a: &mut App) {
    let first = titles(a, EQ);
    let st = status(a);
    t.rec("最初の読みは共有から写す", first == ["A"] && st["fetches"] == 1 && st["revision"] == 1, format!("{first:?} {st}"));
    (0..5).for_each(|_| drop(titles(a, EQ)));
    let n = count(a, "fetches");
    t.rec("間隔の内側では写さない", n == 1, n.to_string());
    until(|| count(a, "checks") >= 1); // 起動の後の1周目が済むまで（次は60秒後なので、この後に増えたら起こされた分）
    std::thread::sleep(Duration::from_millis(300)); // 待ち: 「写した時刻」と「確かめた時刻」が別の値になるまで
    let before = count(a, "checks");
    let r = take(a);
    let fresher = r["verifiedAgeSec"].as_f64() < r["snapshotAgeSec"].as_f64();
    t.rec("変わっていなければ「いま取り込む」も写さず、確かめた時刻だけ新しくなる", r["result"] == "same" && r["fetches"] == 1 && fresher, r.to_string());
    // 頼んだ分と、起こされた裏の周の分で2つ増える（答えの `checks` を元に数えない: 裏の周が答えより先に済んでいることがある）
    t.rec("「いま取り込む」は裏の周回も起こす", until(|| count(a, "checks") >= before + 2), status(a).to_string());
    let st = status(a); // 裏の周回が始まった後の答えで見る（起動直後の答えはまだ「見張り中」でない）
    let on = ["enabled", "running", "configured"].iter().all(|k| st[k] == true);
    t.rec(
        "確かめた時刻・設定・見張りの有無を答える",
        on && st["intervalSec"] == 60 && st["pauseSec"] == 0 && !st["verifiedAgeSec"].is_null() && st["lastChangeAgeSec"].is_null(),
        st.to_string(),
    );
}

/// 2〜4: 見かけが変わったとき・写した直後・見張らない設定。
fn changes(t: &mut Net, share: &Share, a: &mut App) {
    other(share, "B", true);
    let got = titles(a, EQ);
    let ok = got == ["A", "B"] && count(a, "revision") == 2;
    t.rec("ほかの PC の変更は、間隔の内側の読みでも出る", ok, format!("{got:?}"));
    other(share, "C", false);
    let r = take(a);
    let ok = r["result"] == "fetched" && !r["lastChangeAgeSec"].is_null() && titles(a, EQ) == ["A", "B", "C"];
    t.rec("改訂番号が同じでも、中身が差し替わったら取り込む", ok, r.to_string());

    a.conf("schedule_watch_pause_sec", Some("30"));
    other(share, "D", true);
    let r = take(a);
    let rest = r["pausedForSec"].as_f64().unwrap_or(0.0);
    t.rec("取り込んだら休みに入る（設定は開き直さずに効く）", r["result"] == "fetched" && 25.0 < rest && rest <= 30.0, r.to_string());
    let r = take(a);
    t.rec("休みのあいだは確かめに行かない", r["result"] == "paused", r.to_string());
    a.conf("schedule_watch_pause_sec", Some("0"));

    a.conf("schedule_watch_enabled", Some("off"));
    let n = count(a, "fetches");
    (0..2).for_each(|_| drop(titles(a, EQ)));
    let m = count(a, "fetches");
    t.rec("見張らない設定では読むたびに写す", m == n + 2, format!("{n} → {m}"));
    let r = take(a);
    t.rec("見張らない設定は「見張っていない」と答える", r["result"] == "off" && r["enabled"] == false, r.to_string());
    a.conf("schedule_watch_enabled", None);
}

/// 5: 共有が読めない。
fn broken(t: &mut Net, share: &Share, a: &mut App) {
    let put = |bytes: &[u8]| write(share.plan(), bytes).expect("共有のファイル");
    let why = |r: &Value| r["lastError"].as_str().unwrap_or("").to_string();
    let good = std::fs::read(share.plan()).expect("共有のファイル");
    let all = ["A", "B", "C", "D"];
    put(SYNCING);
    let r = take(a);
    t.rec("共有が読めないときの「いま取り込む」は「分からない」と理由を答える", r["result"] == "unknown" && !why(&r).is_empty(), r.to_string());
    put(b"");
    let ok = take(a)["result"] == "unknown" && titles(a, EQ) == all;
    t.rec("共有が0バイト（同期の途中）でも、予定が消えて見えない", ok, format!("{:?}", titles(a, EQ)));
    // 途中まで届いたファイル（版の番号は読めるが、中の表が壊れている）
    put(&[&good[..good.len() - 4096], &[0xff; 4096]].concat());
    let r = take(a);
    t.rec("中身が壊れて届いた共有は、写したことにしない", r["result"] == "unknown" && why(&r).contains("壊れて"), r.to_string());
    let seen = titles(a, EQ);
    t.rec("共有が読めなくても前の写しで出す", seen == all, format!("{seen:?}"));
    let said = why(&status(a));
    t.rec("読めない理由を答える", !said.is_empty(), said);
    put(&good);
    other(share, "F", true);
    let (seen, said) = (titles(a, EQ), why(&status(a)));
    t.rec("読めるようになったら新しい中身が出て、理由は消える", seen.last().is_some_and(|x| x == "F") && said.is_empty(), format!("{seen:?} {said}"));
}

/// 6: 裏の周回（この台では誰も予定を開かない）。
fn round(t: &mut Net, share: &Share) {
    let mut b = share.pc("PC-B", &[("schedule_watch_interval_sec", "5"), ("schedule_watch_pause_sec", "0")]);
    until(|| count(&mut b, "fetches") >= 1);
    let rev = other(share, "G", true);
    let came = until(|| count(&mut b, "revision") == rev);
    t.rec("誰も開いていなくても、裏の周回が変化を取り込む", came && status(&mut b)["running"] == true, status(&mut b).to_string());
}

/// 置き場が未設定・書込の錠・間隔の下限。
fn places(t: &mut Net, share: &Share, a: &mut App) {
    a.conf("schedule_watch_interval_sec", Some("1"));
    let n = count(a, "intervalSec");
    t.rec("短すぎる間隔は5秒へ丸める", n == 5, n.to_string());

    let mut c = App::new(share.at("alone"), &[]);
    let st = status(&mut c);
    t.rec("置き場が未設定なら、見張っていないと答える", st["configured"] == false && st["running"] == false, st.to_string());
    let r = take(&mut c);
    t.rec("置き場が未設定の「いま取り込む」は何もしない", r["result"] == "off", r.to_string());
    let lock = |x: &mut App| x.get("/api/schedule/lock-status");
    let got = lock(&mut c);
    t.rec("置き場が未設定の錠は「未設定」", got == json!({"ok": true, "configured": false}), got.to_string());
    let got = lock(a);
    t.rec("錠が無ければ空き", got == json!({"ok": true, "configured": true, "locked": false}), got.to_string());
    let hold = |x: Value| write(share.file("schedule.lock.json"), x.to_string()).expect("錠");
    hold(json!({"token": "t", "holder_login": "u", "holder_pc": "OTHER", "expires_at": "2099-01-01T00:00:00"}));
    let j = lock(a);
    let who = (&j["locked"], &j["holderLogin"], &j["holderPc"]) == (&json!(true), &json!("u"), &json!("OTHER"));
    t.rec("ほかの PC が書いている最中なら、誰かを答える", who, j.to_string());
    hold(json!({"holder_pc": "OTHER", "expires_at": "2020-01-01T00:00:00"}));
    let j = lock(a);
    t.rec("期限の切れた錠は空き", j["locked"] == false, j.to_string());
}
