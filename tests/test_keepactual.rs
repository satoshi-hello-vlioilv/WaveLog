//! 当たった実績を裏の見回りが予定へ残す（`schedule_keep.rs`・§9.730・§9.793）。画面と同じ口だけで端から端まで見る。
//!
//!  K1. 完了突合で当たった行の値・時刻・定義・条件が、共有の予定の [実績JSON] に残る（誰も「保存」を押さない）
//!  K2. 残す前の応答は`keepPending`で数を言い、残したあとは 0・行は「保存済み」
//!  K3. 実績のデータから消えても、完了のまま同じ値を返す（残した意味）／残した行は上書きしない
//!  K4. 残した回だけ共有の改訂番号が進む（書込サイクルを通っている・残す物が無い回は進まない）
//!  K5. 閲覧モードの端末は残さない（起こす口は通る）
//!  K6. 完了突合の定義が無ければ何もしない
//!
//! 決まりの細部（空白・無い行・起こす間隔・回る設備の選び方）は Rust の単体試験が見る。

use crate::app::App;
use crate::kit::{until, until_for, Net};
use crate::share::{plan, Share, PLAN};
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

const EQ: &str = "実績保持試験設備";

/// 仕掛・実績のファイルを、その中身だけにする（抽出が丸ごと作り直すのと同じ）。
fn source(path: &Path, heads: &[&str], rows: &[&[&str]]) {
    let c = Connection::open(path).expect("元のファイル");
    c.execute_batch(&format!("DROP TABLE IF EXISTS [仕掛]; CREATE TABLE [仕掛] ([{}])", heads.join("],["))).expect("元の表");
    let add = format!("INSERT INTO [仕掛] VALUES ({})", vec!["?"; heads.len()].join(","));
    rows.iter().for_each(|r| assert!(c.execute(&add, params_from_iter(*r)).is_ok(), "行 {r:?}"));
}

/// その1本が、この重さで実績に載っている。
fn actual(share: &Share, lot: &str, weight: &str) {
    let row: &[&str] = &[lot, "2026-10-01 08:00", "2026-10-01 09:30", weight];
    source(&share.at("act.sqlite3"), &["ロット番号", "開始", "終了", "重量"], &[row]);
}

fn terminal(share: &Share, name: &str, mode: &str, joined: bool) -> App {
    let [wip, act] = ["wip.sqlite3", "act.sqlite3"].map(|f| share.at(f).to_string_lossy().into_owned());
    let conf = [("sikalotnow_path", &*wip), ("sikalotdef_path", &*act), ("schedule_owner_enabled", "off"), ("schedule_watch_interval_sec", "1")];
    let mut app = share.pc(name, &conf);
    if joined {
        app.mode("edit");
        let (code, j) = app.post(
            "/api/query-join-master",
            json!({"name": "実績の突合", "left": "SIKALOTNOW", "right": "SIKALOTDEF", "purpose": "完了突合",
                   "keys": [{"left": "ロット番号", "right": "ロット番号"}], "columns": [], "startColumn": "開始", "finishColumn": "終了",
                   "finishWhen": "hit", "take": "all"}),
        );
        assert!(code == 200, "完了突合の定義: {j}");
    }
    app.mode(mode);
    app
}

/// その端末に見える1本。
fn of(app: &mut App, lot: &str) -> Value {
    let all = plan(app, EQ);
    all["entries"].as_array().into_iter().flatten().find(|e| e["lotNo"] == lot).cloned().unwrap_or(Value::Null)
}

/// 共有に残っている、その1本の [実績JSON]（無ければ空）。
fn kept(share: &Share, lot: &str) -> String {
    share.column(&format!("SELECT [実績JSON] FROM [作業予定] WHERE [ロット番号]='{lot}'")).concat()
}

fn revision(share: &Share) -> i64 {
    share.column("SELECT [改訂番号] FROM [スケジュールメタ]").concat().parse().unwrap_or(-1)
}

/// 見回りを起こす（直前に起こしていれば30秒は早まらないので、起きるまで頼む）。
fn wake(app: &mut App) -> bool {
    until_for(40, || app.post("/api/schedule/keep/wake", json!({})).1["woke"] == true)
}

pub fn run(t: &mut Net) {
    let share = Share::new("keepactual");
    source(&share.at("wip.sqlite3"), &["ロット番号"], &[&["L1"], &["L2"], &["L3"]]);
    actual(&share, "L1", "500");
    let mut a = terminal(&share, "PC-A", "schedule", true);
    for lot in ["L1", "L2", "L3"] {
        let body = json!({"equipment": EQ, "kind": "作業", "lotNo": lot, "position": "end", "detail": {"lotNo": lot}});
        let (code, j) = a.post(&format!("{PLAN}/add"), body);
        assert!(code == 200, "予定 {lot}: {j}");
    }
    until(|| of(&mut a, "L1")["actualSource"].is_object());
    let (l1, l2) = (of(&mut a, "L1"), of(&mut a, "L2"));
    t.rec("材料: L1 が実績に当たって完了・L2 は予定", l1["state"] == "完了" && l2["state"] == "予定", format!("{} {}", l1["state"], l2["state"]));
    let pending = plan(&mut a, EQ)["keepPending"].clone();
    t.rec("K2 残す前の応答は「まだ残していない」数を言う", pending == 1 && l1["actualSourceSaved"] != true, pending.to_string());

    // K5・K6: 閲覧モードの端末・定義の無い端末が見回っても残さない
    let before = revision(&share);
    let mut v = terminal(&share, "PC-V", "view", true);
    until(|| of(&mut v, "L1")["actualSource"].is_object());
    let mut n = terminal(&share, "PC-N", "schedule", false);
    plan(&mut n, EQ);
    let (woke_v, woke_n) = (wake(&mut v), wake(&mut n));
    std::thread::sleep(Duration::from_secs(3)); // 待ち: 「書かない」ことを見る（見回り1回は1秒かからない。すぐ下で書く端末が書けることも見る）
    let same = kept(&share, "L1").is_empty() && revision(&share) == before;
    t.rec("K5 閲覧モードの端末は残さない（起こす口は通る）", woke_v && same, format!("{woke_v} {before} → {}", revision(&share)));
    t.rec("K6 完了突合の定義が無ければ何もしない", woke_n && same, format!("{woke_n} {before} → {}", revision(&share)));

    // K1・K2・K4: 書く端末
    t.rec("材料: 見回りを起こせる", wake(&mut a), "");
    until(|| !kept(&share, "L1").is_empty());
    let saved = kept(&share, "L1");
    let pay: Value = serde_json::from_str(&saved).unwrap_or(Value::Null);
    let at = |k: &str| pay[k].as_str().unwrap_or("");
    t.rec(
        "K1 値・時刻・定義・条件が共有に残る",
        pay["values"]["重量"] == "500"
            && at("startedAt").starts_with("2026-10-01T08:00")
            && at("finishedAt").starts_with("2026-10-01T09:30")
            && at("joinName") == "実績の突合"
            && at("finishWhen") == "hit"
            && !at("savedAt").is_empty(),
        &saved,
    );
    let rest = kept(&share, "L2") + &kept(&share, "L3");
    t.rec("K1 当たっていない行は空のまま", rest.is_empty(), rest);
    t.rec("K4 残した回は改訂番号が1つ進む", revision(&share) == before + 1, format!("{before} → {}", revision(&share)));
    let marked = until(|| of(&mut a, "L1")["actualSourceSaved"] == true);
    let pending = plan(&mut a, EQ)["keepPending"].clone();
    t.rec("K2 残したあとの応答は 0・行は保存済み", marked && pending == 0, pending.to_string());

    // K3: 実績から L1 が消え、L2 が増える
    actual(&share, "L2", "700");
    a.post("/api/db-mirror/refresh", json!({})); // 「再読込」（写し直しの周回を待たない）
    until(|| of(&mut a, "L2")["actualSource"].is_object());
    until_for(45, || {
        wake(&mut a);
        !kept(&share, "L2").is_empty()
    });
    let l1 = of(&mut a, "L1");
    t.rec("K3 消えたロットは完了のまま・同じ値", l1["state"] == "完了" && l1["actualSource"]["重量"] == "500", l1.to_string());
    let l2 = kept(&share, "L2");
    t.rec("K3 残してある行は書き直さない・新しく当たった行は残る", kept(&share, "L1") == saved && l2.contains("700"), l2);
}
