//! 端末の控え（§9.545・§9.665）: 測定の記録と画面の設定を、ブラウザの中だけでなくこの端末のファイルへも写す。
//!
//! 固定すること: 置き場は端末の作業場所（共有・Box に入る `db/` の下ではない）／記録は新しいほうだけを採り、消した印より古い物は戻さない／
//! 設定は通し番号の後の分だけ返す／閲覧モードでも書ける（マスタではない・端末の控え）／どの画面が使ったかを言う。
//!
//! 書き込みの細かい決まりは `terminal.rs` の単体の試験と凍結した試験表が、画面との突き合わせは `test_terminal.js` が見る。

use crate::app::App;
use crate::kit::{files, Net, Temp};
use serde_json::{json, Value};

const RECORDS: &str = "/api/terminal/records";

fn record(id: &str, at: &str, note: &str) -> Value {
    json!({"id": id, "updatedAt": at, "note": note})
}

fn note(a: &mut App, id: &str) -> Value {
    a.post(&format!("{RECORDS}/get"), json!({"ids": [id]})).1["items"].to_string().into()
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("terminalstore");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("view");
    let put = |a: &mut App, r: Value| a.post(&format!("{RECORDS}/put"), json!({"records": [r], "origin": "http://net"}));
    let (code, j) = put(&mut a, record("R1", "2026-10-10T10:00:00Z", "はじめ"));
    t.rec("閲覧モードでも、端末の控えへ記録を写せる", code == 200 && j["stored"] == 1, j.to_string());
    let held: Vec<String> = files(&dir.at("a")).iter().filter(|p| p.ends_with("terminal.sqlite3")).map(|p| p.to_string_lossy().replace('\\', "/")).collect();
    let place = held.len() == 1 && held[0].contains("/local/WaveLog/terminal/") && !held[0].contains("/db/");
    t.rec("置き場は端末の作業場所だけ（共有に入る db の下に置かない）", place, held.join(" "));

    let (_, old) = put(&mut a, record("R1", "2026-10-10T09:00:00Z", "古い"));
    let kept = note(&mut a, "R1").to_string();
    let (_, new) = put(&mut a, record("R1", "2026-10-10T11:00:00Z", "新しい"));
    let now = note(&mut a, "R1").to_string();
    let ok = old["stored"] == 0 && kept.contains("はじめ") && new["stored"] == 1 && now.contains("新しい");
    t.rec("記録は、更新の新しいほうだけを採る", ok, format!("{old} {new}"));
    let (code, _) = a.post(&format!("{RECORDS}/delete"), json!({"ids": ["R1"], "deletedAt": "2026-10-10T12:00:00Z"}));
    let (_, back) = put(&mut a, record("R1", "2026-10-10T11:30:00Z", "消した後に届いた古い物"));
    let gone = note(&mut a, "R1").to_string();
    t.rec("消した印より古い記録は、後から届いても戻さない", code == 200 && back["stored"] == 0 && !gone.contains("消した後"), gone);

    let (_, one) = a.post("/api/terminal/settings", json!({"values": {"a": "1", "b": "2"}, "origin": "http://net"}));
    let (_, two) = a.post("/api/terminal/settings", json!({"values": {"b": "3"}}));
    let all = a.get("/api/terminal/settings");
    let since = a.get(&format!("/api/terminal/settings?since={}", one["rev"]));
    let text = (all.to_string(), since.to_string());
    let ok = two["rev"].as_i64() > one["rev"].as_i64() && text.0.contains("\"a\"") && !text.1.contains("\"a\"") && text.1.contains("\"b\"");
    t.rec("設定は、控えた番号の後に変わった分だけ返す", ok, text.1);
    let st = a.get("/api/terminal/status").to_string();
    t.rec("どの画面が使ったかを答える", st.contains("http://net"), st);
    let bad = [
        a.post(&format!("{RECORDS}/put"), json!({"records": 1})),
        a.post(&format!("{RECORDS}/get"), json!({})),
        a.post("/api/terminal/settings", json!({"values": []})),
    ];
    t.rec("形の違う本文は、理由を言って断る", bad.iter().all(|(c, j)| *c == 400 && j["error"].is_string()), format!("{bad:?}"));
    a.restart();
    t.rec("起こし直しても残っている", a.get("/api/terminal/settings").to_string().contains("\"a\""), "");
    // 壊れたら脇へ逃がして空から始める（中身は画面が送り直す・§9.903）。壊れたままだと、控えが黙って増えなくなる
    std::fs::write(&held[0], vec![0u8; 8192]).expect("壊す");
    let (code, j) = put(&mut a, record("R9", "2026-10-11T10:00:00Z", "壊れた後"));
    let back = note(&mut a, "R9").to_string();
    t.rec("控えが壊れていても、作り直して書ける", code == 200 && back.contains("壊れた後"), format!("{code} {j}"));
    t.rec("壊れた控えは捨てずに残す", std::path::Path::new(&format!("{}.broken", held[0])).exists(), "");
}
