//! 網の回し方が崩れていないこと（§9.337・§9.356・§9.825）。
//!
//! - **どの網もちょうど1つの一覧に載っている**: 載せ忘れると、書いたのに一度も回らない。名前の打ち間違いは「静かに1本減る」形で効く。
//! - **サーバーの要らない網は、ランナーのサーバーへ聞かない**: 手元では動いたままのアプリが答えるので、CI でだけ赤になる（§9.805）。
//! - **緑に見えている壊れた網を出さない**（§9.200）: 途中で止まった本・無い名前・1本も回っていない、をどれも赤にする。
//! - **画面の網は手元のデータに触らない**: 置き場はリポジトリの外で、1本ごとに出来たばかりの中身へ戻す。

use crate::kit::{files, names, read, root, rx, Net, Temp};
use std::process::Command;

fn list(sh: &str, name: &str) -> Vec<String> {
    let body = rx(&format!(r#"(?s)\n{name}="([^"]*)""#)).first(sh).map(|m| m.g(1).replace("\\\n", " ")).unwrap_or_default();
    body.split_whitespace().map(String::from).collect()
}

/// `server.sh` の「1本ごとに戻す」を、作り物の置き場で実際に動かす。→ 残っている物（道の順）
fn put_back(dir: &Temp) -> Vec<String> {
    let home = dir.at("home");
    let put = |rel: &str, body: &str| {
        let p = home.join(rel);
        std::fs::create_dir_all(p.parent().expect("置き場")).expect("置き場");
        std::fs::write(p, body).expect("置く");
    };
    for (rel, body) in [("keep/master.sqlite3", "初め"), ("keep/schedule.sqlite3", "初め"), ("db/master.sqlite3", "汚れ"), ("db/master.sqlite3-journal", "汚れ")] {
        put(rel, body);
    }
    for rel in ["share/schedule.sqlite3", "share/schedule.sessions.json", "db/records.sqlite3", "local/WaveLog/terminal/a.json", "local/WaveLog/runtime/pc.json"] {
        put(rel, "汚れ");
    }
    let sh = ". tests/lib/server.sh; WAVELOG_HOME=\"$1\"; server_up(){ true; }; mode(){ echo \"$1\" >\"$WAVELOG_HOME/mode\"; }; reset_home schedule";
    let run = Command::new("bash").args(["-c", sh, "-", &home.to_string_lossy()]).env("ROOT", root()).current_dir(root()).output().expect("bash");
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    let left = files(&home).into_iter().filter(|p| !p.starts_with(home.join("keep")));
    left.map(|p| format!("{}={}", p.strip_prefix(&home).expect("下").display(), std::fs::read_to_string(&p).expect("読む").trim())).collect()
}

/// `run_all.sh` の1本ぶんの数え方（`report()`）を、実際に動かす。→（全部の数, 落ちた数）
fn counted(dir: &Temp, log: &str, exit: i32) -> String {
    std::fs::write(dir.at("log"), log).expect("生ログ");
    let sh = "eval \"$(sed -n '/^report(){/,/^}/p; /^why(){/p' tests/run_all.sh)\"; TOT=0; NG=0; report x \"$1\" \"$2\" 0 >/dev/null; echo $TOT $NG";
    let out = Command::new("bash").args(["-c", sh, "-", &dir.at("log").to_string_lossy(), &exit.to_string()]).current_dir(root()).output();
    String::from_utf8_lossy(&out.expect("bash").stdout).trim().to_string()
}

pub fn run(t: &mut Net) {
    let sh = read("tests/run_all.sh");
    let [pure, edit, schedule, smoke] = ["PURE_TESTS", "EDIT_TESTS", "SCHEDULE_TESTS", "SMOKE_TESTS"].map(|n| list(&sh, n));
    let show = format!("{}・{}・{}・{}", pure.len(), edit.len(), schedule.len(), smoke.len());
    t.rec("前提: 4つの一覧を読める", pure.len() > 50 && edit.len() > 100 && !schedule.is_empty() && !smoke.is_empty(), show);

    let there = names("tests");
    let of = |ext: &str| -> Vec<String> {
        there.iter().filter(|n| n.starts_with("test_")).filter_map(|n| n.strip_suffix(ext)).map(String::from).collect()
    };
    let (js, rs, py) = (of(".js"), of(".rs"), of(".py"));
    let both: Vec<String> = rs.iter().filter(|n| py.contains(n)).cloned().collect();
    t.none("同じ網を .rs と .py の両方に持たない（ランナーは .rs だけを回す）", &both, 6);
    let pages: Vec<&String> = edit.iter().chain(&schedule).collect();
    let lost = |have: &[&Vec<String>], listed: &[&String]| -> Vec<String> {
        have.iter().flat_map(|l| l.iter()).filter(|n| listed.iter().filter(|x| x == &n).count() != 1).cloned().collect()
    };
    t.none("画面の網は、どれも画面の一覧に1回だけ載っている", &lost(&[&js], &pages), 6);
    t.none("ほかの網は、どれもサーバーの要らない網の一覧に1回だけ載っている", &lost(&[&rs, &py], &pure.iter().collect::<Vec<_>>()), 6);
    let ghost: Vec<String> = pages.iter().filter(|n| !js.contains(n)).chain(&pure.iter().filter(|n| !rs.contains(n) && !py.contains(n)).collect::<Vec<_>>()).map(|n| n.to_string()).collect();
    t.none("一覧に、実体の無い名前が無い", &ghost, 6);
    let stray: Vec<String> = smoke.iter().filter(|n| !pages.contains(n) && !pure.contains(n)).cloned().collect();
    t.none("煙テストは、どちらかの一覧の網", &stray, 6);

    let server = rx(r"http://127\.0\.0\.1:50(28|29)|WAVELOG_HOME");
    let me = "layers";
    let asks: Vec<String> = pure
        .iter()
        .filter(|n| !n.ends_with(me))
        .filter(|n| [".rs", ".py"].iter().any(|x| there.contains(&format!("{n}{x}")) && server.hit(&read(&format!("tests/{n}{x}")))))
        .cloned()
        .collect();
    t.none("サーバーの要らない網は、ランナーのサーバーへ聞かない（要るなら App で自分の1台を起こす）", &asks, 6);

    let dir = Temp::new("layers");
    let cases = [("PASS: a\nFAIL: b\n", 1, "2 1"), ("PASS: a\n", 1, "1 1"), ("PASS: a\n", 0, "1 0"), ("", 124, "0 1"), ("", 0, "0 1"), ("  PASS: a\n  FAIL: b\n", 1, "2 1")];
    let wrong: Vec<String> = cases.iter().map(|(log, code, want)| (counted(&dir, log, *code), want)).filter(|(g, w)| g != *w).map(|x| format!("{x:?}")).collect();
    t.none("途中で止まった網・1件も確かめていない網を「全部 PASS」と数えない", &wrong, 4);
    let listed = Command::new("bash").args(["tests/run_all.sh", "--pure", "--list"]).current_dir(root()).output().expect("bash");
    let listed: Vec<String> = String::from_utf8_lossy(&listed.stdout).lines().map(String::from).collect();
    let pages_in: Vec<String> = listed.iter().filter(|n| n.ends_with(".js")).cloned().collect();
    t.none("--pure は、同じ名前の画面の網を連れて来ない（CI の1段目にはブラウザが無い）", &pages_in, 6);
    t.rec("--pure は、一覧の網を全部選ぶ", listed.len() == pure.len(), format!("{} / {}", listed.len(), pure.len()));
    let miss = Command::new("bash").args(["tests/run_all.sh", "test_no_such_net"]).current_dir(root()).output().expect("bash");
    let said = String::from_utf8_lossy(&miss.stderr).into_owned();
    t.rec("一覧に無い名前を渡したら、黙って飛ばさず止まる", !miss.status.success() && said.contains("test_no_such_net"), said);

    let lib = read("tests/lib/server.sh");
    let home = rx(r"(?m)^export WAVELOG_HOME=(\S+)").first(&lib).map(|m| m.g(1).to_string()).unwrap_or_default();
    t.rec("画面の網のサーバーの置き場は、リポジトリの外", home.starts_with("/tmp/"), &home);
    let ours: Vec<String> = rx(r#"\$ROOT"?/(db|config)\b"#).all(&(sh.clone() + &lib)).iter().map(|m| m.g(0).to_string()).collect();
    t.none("ランナーは、手元の db/・config/ に触らない", &ours, 4);

    let left = put_back(&dir);
    let want = ["db/master.sqlite3=初め", "local/WaveLog/runtime/pc.json=汚れ", "mode=schedule", "share/schedule.sqlite3=初め"];
    t.rec("1本ごとに、マスタと予定を出来たばかりの中身へ戻し、記録・端末の控え・編集セッションを消す", left == want, format!("{left:?}"));

    let ci = read(".github/workflows/nets.yml");
    t.rec("CI が、サーバーの要らない網と煙テストを回す", ci.contains("run_all.sh --pure") && ci.contains("run_all.sh --smoke"), "");
    t.rec("CI は全部は回さない（約39分）", !rx(r"(?m)run_all\.sh\s*$").hit(&ci), "");
}
