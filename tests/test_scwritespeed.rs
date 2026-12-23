//! 書込の待ちは「1回の操作に1つ」（§9.11・§9.267）。
//!
//! 共有のファイルを取り合わないための確かめの待ち（`schedule_lock_verify_delay_ms`）を1秒にして測る。待つ所と待たない所が桁で分かれるので、
//! 遅い機械でも取り違えない: 新しく編集権を取るときは待つ／自分の分を延ばすときは待たない／12件をまとめて書いても待ちは1回／
//! 1件ずつなら1件ごとに待つ（錠を通っている）。

use crate::app::App;
use crate::kit::Net;
use crate::share::{Share, PLAN};
use serde_json::{json, Value};
use std::time::Instant;

const EQ: &str = "SL1";

fn timed(a: &mut App, path: &str, body: Value) -> (f64, Value) {
    let from = Instant::now();
    let (code, j) = a.post(path, body);
    assert!(code == 200, "{path}: {j}");
    (from.elapsed().as_secs_f64(), j)
}

fn work(n: usize) -> Value {
    json!({"op": "add", "equipment": EQ, "kind": "作業", "position": "end", "lotNo": format!("B{n:04}"), "detail": {"lotNo": format!("B{n:04}")}})
}

pub fn run(t: &mut Net) {
    let share = Share::new("scwritespeed");
    let mut a = share.pc("PC-A", &[("schedule_owner_enabled", "off")]);
    a.mode("schedule");
    a.conf("schedule_lock_verify_delay_ms", Some("1000"));
    // 編集権の確かめの待ちは決まった0.3秒。延ばすときは5回のうちいちばん速い回で見る（機械の遅さは待ちではない）
    let mut session = |op: &str| timed(&mut a, &format!("/api/schedule/session/{op}"), json!({"equipment": EQ})).0;
    let first = session("acquire");
    let mut quick = |op: &str| (0..5).map(|_| session(op)).fold(f64::MAX, f64::min);
    let (again, beat) = (quick("acquire"), quick("heartbeat"));
    t.rec("新しく編集権を取るときは、確かめの待ちを通る", first >= 0.29, format!("{first:.2}秒"));
    t.rec("自分の分を延ばすときは待たない", again < 0.2 && beat < 0.2, format!("{again:.2}秒・{beat:.2}秒"));

    let (sec, j) = timed(&mut a, &format!("{PLAN}/batch"), json!({"ops": (1..=12).map(work).collect::<Vec<_>>()}));
    let done = j["results"].as_array().is_some_and(|r| r.len() == 12 && r.iter().all(|x| x["ok"] == true));
    t.rec("12件をまとめて書いて、全部入る", done, j["results"].to_string());
    t.rec("まとめて書けば、待ちは1回ぶん（12件で12回待たない）", (0.9..5.0).contains(&sec), format!("{sec:.2}秒"));
    let each: Vec<f64> = (13..=14).map(|n| timed(&mut a, &format!("{PLAN}/add"), work(n)).0).collect();
    t.rec("1件ずつなら、1件ごとに待つ（錠を通っている）", each.iter().all(|s| *s >= 0.9), format!("{each:.2?}"));
}
