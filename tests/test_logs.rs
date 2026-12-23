//! 別の窓が書いている最中でも、記録が欠けず・画面からログを短くできる（§9.99・§9.802）。
//!
//! 書き手は1件ごとに開いて足して閉じる。世代を送る・消すのは `log_file.rs` の1か所で、同じ PC で2つ目の窓（別のプロセス）が足して
//! いる最中にも走る。壊れ方は2つ——消しているあいだに相手が足した1件が**消える**（か、後ろの追記の先頭が NUL で埋まる）、長い
//! 1件が細切れに書かれて**相手の1件が途中に割り込む**。ここは2つ目の窓の役をこの網が受け持つ（`add`＝同じ書き方・製品の錠は取らない）。
//! 畳み方・絞り込み・まとめ・断り方は試験表（`logs`・`logs_routes`・`logs_report`）と Rust の単体の試験が持つ。

use crate::kit::{head, read, rx, Net, Temp};
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use wavelog_core::logs::change_in;
use wavelog_core::routes::ROUTES;

/// 2つ目の窓の1件（1件を1回の書き込みで足して閉じる）。
fn add(dir: &Path, level: &str, text: &str) {
    let at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("app.log")).expect("ログ");
    f.write_all(format!("{at},000 {level:<7} [app] {text}\n").as_bytes()).expect("1件");
}

/// 製品の口（門の後ろ）へ頼む →（状態コード, 答え）。
fn change(dir: &Path, what: &str, body: Value) -> (u16, Value) {
    let r = change_in(dir, what, body.as_object().expect("本文"), chrono::Local::now());
    (r.status, serde_json::from_slice(&r.body).expect("答え"))
}

/// 書いている最中に2回区切る。→（区切れた回数, 書いた件数, 全部の世代をつないだ字）
fn roll_while_writing(dir: &Path, body: &str) -> (u32, usize, String) {
    let enough = AtomicBool::new(false);
    let (mut rolled, end) = (0, Instant::now() + Duration::from_secs(60));
    let wrote = std::thread::scope(|s| {
        // 区切り終えるまで書き続ける（本数で止めると、混んだ PC では区切るより先に書き終わる）
        let writer = s.spawn(|| (0..).take_while(|i| !enough.load(Ordering::Relaxed) && [add(dir, "INFO", &format!("通し{i:04} {body}"))].len() == 1).count());
        while rolled < 2 && Instant::now() < end {
            // 残す世代は3つなので、2回までなら全部残る
            if std::fs::metadata(dir.join("app.log")).is_ok_and(|m| m.len() > 500_000) {
                rolled += u32::from(change(dir, "rotate", json!({"file": "app.log"})).0 == 200);
            }
        }
        enough.store(true, Ordering::Relaxed);
        writer.join().expect("書き手")
    });
    let whole = ["app.log.3", "app.log.2", "app.log.1", "app.log"].iter().filter_map(|n| std::fs::read_to_string(dir.join(n)).ok()).collect();
    (rolled, wrote, whole)
}

pub fn run(t: &mut Net) {
    let tmp = Temp::new("logs");
    let dir = tmp.at("");
    let text = || std::fs::read_to_string(dir.join("app.log")).expect("ログ");

    // 1. 件の単位で消せる
    add(&dir, "INFO", "最初の1件");
    add(&dir, "ERROR", "予期しないエラー\nTraceback (most recent call last):\n  File \"x\", line 1\nValueError: 壊れた値");
    add(&dir, "WARNING", "共有が遅い");
    let whole = text();
    let lines: Vec<&str> = whole.lines().skip_while(|l| !l.contains("予期しないエラー")).filter(|l| !l.contains("共有が遅い")).collect();
    let (code, d) = change(&dir, "delete-lines", json!({"file": "app.log", "lines": lines}));
    let left = text();
    let ok = code == 200 && d["removed"] == lines.len() && lines.len() == 4 && !left.contains("ValueError") && left.lines().count() == 2;
    t.rec("トレースバックごと消えて、前後の件は残る", ok, format!("{code} {}行", d["removed"]));
    add(&dir, "INFO", "消した後の1件");
    t.rec("消したあとも追記が続く（NUL で埋まらない）", text().ends_with("消した後の1件\n") && !text().contains('\0'), "");

    // 2. 世代を送る
    let (code, d) = change(&dir, "rotate", json!({"file": "app.log"}));
    add(&dir, "INFO", "次の世代の1件");
    let names: Vec<&str> = d["files"].as_array().into_iter().flatten().filter_map(|f| f["name"].as_str()).collect();
    let before = std::fs::read_to_string(dir.join("app.log.1")).unwrap_or_default();
    let ok = code == 200 && names == ["app.log", "app.log.1"] && text().lines().count() == 1 && text().contains("次の世代の1件");
    t.rec("区切ると前のぶんは1つ古い世代へ、続きは新しい1本へ入る", ok && before.contains("消した後の1件"), names.join(" / "));
    let (code, d) = change(&dir, "rotate", json!({"file": "app.log.1"}));
    t.rec("古い世代は区切らない（理由を返す）", code == 400 && d["error"].to_string().contains("古い世代"), d["error"].to_string());

    // 3. 書きながら区切っても、1件も欠けない・混ざらない
    let body = format!("長い記録 {}\n  続きの行 {}", "あ".repeat(4000), "い".repeat(4000));
    let (rolled, wrote, whole) = roll_while_writing(&dir, &body);
    let whole_ones = rx(&format!(r"\] 通し(\d{{4,}}) {}\n", fancy_regex::escape(&body)));
    let got: Vec<usize> = whole_ones.all(&whole).iter().map(|m| m.g(1).parse().expect("番号")).collect();
    t.rec(
        "書いている最中に区切っても、1件も欠けず・途中に割り込まれない",
        rolled == 2 && got == (0..wrote).collect::<Vec<_>>(),
        format!("区切り{rolled}回・{}/{wrote}件", got.len()),
    );

    // 4. 置き場の外は断る
    for bad in ["../app.py", "master.sqlite3", "/etc/passwd", "app.log/../../x", ""] {
        let (code, _) = change(&dir, "delete-lines", json!({"file": bad, "lines": ["x"]}));
        t.rec(&format!("ログ置き場の外は断る（{}）", if bad.is_empty() { "名前なし" } else { bad }), code == 400, code.to_string());
    }

    // 5. 画面から呼ばれない口を作らない。`/api/logs/clear` を作ったのに画面へボタンを置き忘れ、**一度も動かない実装**だった（§9.96と同じ形）
    let mine = |p: &str| p.starts_with("/api/logs") || ["/api/boot-report", "/api/feedback/context"].contains(&p);
    let routes: Vec<&str> = ROUTES.iter().map(|r| r.path).filter(|p| mine(p)).collect();
    let view = read("static/js/core/log-view.js") + &read("static/js/core/feedback.js");
    let unused: Vec<String> = routes.iter().filter(|p| !view.contains(*p)).map(|p| p.to_string()).collect();
    t.rec("前提: 記録と報告の口を拾えている", routes.len() == 10, head(&routes.join(" "), 200));
    t.none("作った口は画面から呼ばれている（一度も動かない実装を残さない）", &unused, 10);
}
