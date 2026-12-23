//! 入れた位置が共有で書き戻されない・狙った位置からずれない（§9.638）。
//!
//! 利用者の報告: 「スケジュールにロットや設備停止など登録する際に位置が狙い通りに入らずズレたり一番下に入る」
//! 「D&Dで入れるので、一回入った位置が共有で書き戻しされる原因を疑ってほしいです」。
//!
//! 物差し（**直す前にも同じ物差しで測った**・前の値は §9.638 の決定記録）:
//!  W1. 共有ファイルが一時的に読めないとき、書込は古い手元の写しへ書いて共有へ戻すか（＝書き戻し）
//!  W12. 共有のファイルが0バイトのとき、空の予定で手元の写し・共有を上書きしないか（§9.791。前は上書きした）
//!  W2. 反映の直前に共有の版の番号が読めないとき、確かめないまま共有へ戻すか（単体試験 `schedule_cycle` が見る）
//!  W3. 状態欄が空の予定の行（前の版の行）を狙うと、その前に入るか（前は一番下）
//!  W4. 狙った行が書く前に始まっていたら、その次の予定の前に入るか（前は一番下）
//!  W5. 狙った行が書く前に完了していても同じ（次の予定の前）。次の予定が無ければ一番下
//!  W6・W7・W8. 入れた設備停止を、並びだけで（入れた時刻によらず）終わった・まだと読み分ける（§9.638・§9.643）
//!  W9. 手元の写しが古いまま残っていても、書込は通り（共有へ届く）、読みも新しい中身を返すか（§9.639）
//!  W10. 済んだ行が並びの途中にあるとき「この行の前へ」入れても、表示順が重ならない（§9.643）
//!  W11. 同じとき「先頭へ」入れても、表示順が重ならない・ほかの行の前後が変わらない（§9.643）

use crate::app::App;
use crate::desk;
use crate::kit::Net;
use crate::plan_lab::{iso, minute, mins, now};
use crate::share::{plan, titles, Share, PLAN, SYNCING};
use chrono::NaiveDateTime;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use wavelog_core::schedule_settle::{settle_passed_stops, settle_stop_times};

const EQ: &str = "書き戻し試験設備";

pub fn run(t: &mut Net) {
    let share = Share::new("writeback");
    sharing(t, &share);
    aiming(t, &share);
    crowded(t, &share);
    stops(t);
}

/// 画面の口で1行足す。
fn write(app: &mut App, title: &str) -> (i64, Value) {
    app.post(&format!("{PLAN}/add"), json!({"equipment": EQ, "kind": "コメント", "title": title, "position": "end"}))
}

/// 写しが古いと画面へ言っているか。
fn stale(app: &mut App) -> bool {
    let j = plan(app, EQ);
    j["warnings"].as_array().into_iter().flatten().any(|w| w.as_str().unwrap_or("").contains("ローカルキャッシュ"))
}

/// W1・W9・W12: 2台が同じ共有へ書く。
fn sharing(t: &mut Net, share: &Share) {
    // 書込役は立てず、どちらも自分で書く。見張りは休ませず、読むたびに確かめる
    let pc = |name| {
        let mut a = share.pc(name, &[("schedule_owner_enabled", "off"), ("schedule_watch_enabled", "off")]);
        a.mode("schedule");
        a
    };
    let (mut a, mut b) = (pc("PC-A"), pc("PC-B"));
    let there = || share.column("SELECT [予定名称] FROM [作業予定] WHERE [有効] IS NULL OR [有効]<>0 ORDER BY [表示順],[予定ID]").concat();
    let put = |bytes: &[u8]| std::fs::write(share.plan(), bytes).expect("共有のファイル");
    let raw = || std::fs::read(share.plan()).expect("共有のファイル");
    ["A", "B", "C"].iter().for_each(|n| drop(write(&mut a, n)));
    t.rec("材料: 予定が3行", titles(&mut a, EQ) == ["A", "B", "C"] && there() == "ABC", there());

    // 別の PC が D を足した後、こちらの手元の写しは古いまま・共有が一時的に読めない（Box の同期中に中身が壊れて見える）
    write(&mut b, "D");
    let good = raw();
    put(SYNCING);
    let (code, j) = write(&mut a, "E");
    let kept = raw() == SYNCING;
    put(&good);
    let ok = code == 503 && j["error"].is_string() && kept && there() == "ABCD";
    t.rec("W1 共有が読めないときは書かない（古い写しで別の PC の D を消さない）", ok, format!("{code} {j} {}", there()));

    // 0バイト（同期・書き換えの途中）。SQLite には「空の正しい DB」に見える（§9.791）
    put(b"");
    let (code, j) = write(&mut a, "Z");
    let (size, names, old) = (raw().len(), titles(&mut a, EQ), stale(&mut a));
    put(&good);
    t.rec("W12 共有が0バイトのときは書かない（空の予定で共有を上書きしない）", code == 503 && size == 0, format!("{code} {j} {size}"));
    t.rec("W12 読みは前の写しのまま（予定が消えて見えない・古いと言う）", names.len() >= 3 && old, format!("{names:?} {old}"));

    // Windows で手元の写しを置き換えられないときの写し込みは Rust の試験（schedule_fetch の settle）が見る
    write(&mut b, "G");
    let (code, j) = write(&mut a, "H");
    t.rec("W9 手元の写しが古くても書込は通る（別の PC の D・G も残る）", code == 200 && there() == "ABCDGH", format!("{code} {j} {}", there()));
    let (names, old) = (titles(&mut b, EQ).concat(), stale(&mut b));
    t.rec("W9 読みも新しい中身を返す（古い写しと言わない）", names == "ABCDGH" && !old, format!("{names} {old}"));
}

/// 予定の表1つへ、製品の書き手（`schedule_plan_write.rs`）で足していく。
struct Table {
    path: PathBuf,
    ids: HashMap<String, i64>,
}

impl Table {
    fn new(path: PathBuf, names: &[&str]) -> Table {
        let mut x = Table { path, ids: HashMap::new() };
        names.iter().for_each(|n| x.add(n, "end"));
        x
    }

    fn add(&mut self, title: &str, position: &str) {
        let op = json!({"equipment": EQ, "kind": "コメント", "title": title, "position": position});
        let id = desk::plan("add", &[json!(self.path), op]).expect("1行足す");
        self.ids.insert(title.into(), id.as_i64().expect("予定ID"));
    }

    fn before(&mut self, title: &str, target: &str) {
        self.add(title, &format!("before:{}", self.ids[target]));
    }

    fn state(&self, name: &str, state: Option<&str>) {
        let c = Connection::open(&self.path).expect("予定の表");
        c.execute("UPDATE [作業予定] SET [状態]=? WHERE [予定ID]=?", rusqlite::params![state, self.ids[name]]).expect("状態");
    }

    /// 並びの順の（名前, 表示順）。
    fn rows(&self) -> Vec<(String, i64)> {
        let c = Connection::open(&self.path).expect("予定の表");
        let mut st = c.prepare("SELECT [予定名称],[表示順] FROM [作業予定] WHERE [有効] IS NULL OR [有効]<>0 ORDER BY [表示順],[予定ID]").expect("予定の表");
        let got = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).expect("予定の行");
        got.collect::<Result<_, _>>().expect("予定の行")
    }

    fn names(&self) -> Vec<String> {
        self.rows().into_iter().map(|r| r.0).collect()
    }

    /// 表示順が重なっている行の数。
    fn doubled(&self) -> usize {
        let rows = self.rows();
        rows.len() - rows.iter().map(|r| r.1).collect::<BTreeSet<_>>().len()
    }
}

/// W3〜W5: 狙った行の前へ（サーバーの位置の決め方）。
fn aiming(t: &mut Net, share: &Share) {
    let mut c = Table::new(share.at("pos.sqlite3"), &["P", "Q", "R", "S", "T"]);
    c.state("R", None); // 前の版の行。画面と並べ替えは「予定」と読む
    c.before("w3", "R");
    let s = c.names();
    t.rec("W3 状態欄が空の予定の行を狙うと、その行の前に入る", s == ["P", "Q", "w3", "R", "S", "T"], format!("{s:?}"));
    c.state("S", Some("着手"));
    c.before("w4", "S");
    let s = c.names();
    let ok = s == ["P", "Q", "w3", "R", "S", "w4", "T"];
    t.rec("W4 狙った行が始まっていたら、その次の予定の前に入る（一番下へ落とさない）", ok, format!("{s:?}"));
    c.state("T", Some("完了"));
    c.before("w5", "T");
    let s = c.names();
    t.rec("W5 狙った行の後ろに予定が無ければ一番下", s.last().is_some_and(|x| x == "w5"), format!("{s:?}"));
}

/// W10・W11: 済んだ行が並びの途中にあるときに入れる（§9.643）。次の1本は現場が選ぶ（§9.339）ので、並びの途中のロットが先に済む。
/// 前は予定の行だけを +1 しており、済んだ行と同じ番号になって（同じ番号は ID 順）済んだ行が予定の行の前へ割り込んだ。
fn crowded(t: &mut Net, share: &Share) {
    let mut c = Table::new(share.at("dup.sqlite3"), &["A", "B", "C", "D"]);
    c.state("C", Some("完了")); // 3本目が先に済んだ
    c.before("x", "A");
    let (s, n) = (c.names().concat(), c.doubled());
    t.rec("W10 「この行の前へ」: 表示順の重なり 0・組んだ前後（x A B C D）のまま", n == 0 && s == "xABCD", format!("{s} {n}"));
    c.add("y", "start");
    let (s, n) = (c.names().concat(), c.doubled());
    t.rec("W11 「先頭へ」: 表示順の重なり 0・ほかの行の前後は変わらない", n == 0 && s.replace('y', "") == "xABCD", format!("{s} {n}"));
}

/// 表示順: 停止（1）・予定のロット（2）・停止（3）・もう動いたロット（4）。`stop`＝停止を入れた時刻。
fn row4(stop: NaiveDateTime, last: Value) -> Vec<Value> {
    let mut rows = vec![
        json!({"id": 1, "kind": "設備停止", "state": "予定", "createdAt": iso(stop)}),
        json!({"id": 2, "kind": "作業", "state": "予定", "lotNo": "P"}),
        json!({"id": 3, "kind": "設備停止", "state": "予定", "createdAt": iso(stop)}),
        last,
    ];
    rows.iter_mut().zip(1..).for_each(|(r, n)| r["order"] = json!(n));
    rows
}

/// W6〜W8: 予定の先頭の前へ入れた設備停止は、表示順の後ろで作業が始まっていても完了にしない。見分けるのは登録日時ではなく並び:
/// 終わったと読むのは**すぐ後ろの作業ロットが始まった**停止だけ（§9.643）。
fn stops(t: &mut Net) {
    let (now, none) = (now(), |_: &Value| 0.0);
    let started = now - mins(60);
    let running = |made: &str| json!({"id": 4, "kind": "作業", "state": "着手", "lotNo": "R", "createdAt": made, "actual": {"startAt": iso(started)}});
    let passed = |mut rows: Vec<Value>| {
        settle_passed_stops(&mut rows, now, &none);
        rows
    };
    let late = passed(row4(now, running("")));
    let early = passed(row4(now - mins(120), running("")));
    // 作業の行が後から入って、開始をさかのぼって登録した
    let retro = passed(row4(now - mins(5), running(&iso(now))));
    let at = |i: usize| [&late, &early, &retro].map(|x| x[i]["state"].as_str().unwrap_or("").to_string());
    let got = at(0);
    let ok = got.iter().all(|s| s == "予定");
    t.rec("W6 予定のロットの前の停止は、後ろで別のロットが始まっていても予定のまま（入れた時刻によらない）", ok, format!("{got:?}"));
    let got = at(2);
    let ok = got.iter().all(|s| s == "完了");
    t.rec("W8 すぐ後ろのロットが始まった停止は完了（入れた時刻が開始より後でも・作業の行が後から入っても）", ok, format!("{got:?}"));
    let got = &late[2]["passedAt"];
    t.rec("W8 終わった停止は、すぐ後ろのロットの始まりを控える（時刻の候補と完了の側の席）", *got == minute(started), got.to_string());

    // 完了したロットの上の停止へ時刻を入れる決まり（§9.605）も、並びだけで決まる
    let ended = json!({"startAt": iso(started), "endAt": iso(now - mins(30))});
    let mut rows = passed(row4(now, json!({"id": 4, "kind": "作業", "state": "完了", "lotNo": "L1", "actual": ended})));
    settle_stop_times(&mut rows, &none, None);
    let first = &rows[0];
    let ok = first["state"] == "予定" && first.get("stopTimesToSave").is_none();
    t.rec("W7 予定のロットの前の停止は、完了で自動の時刻を入れない（共有へ書き戻さない）", ok, first.to_string());
}
