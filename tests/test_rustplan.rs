//! 製品は Rust だけで動く（§9.633・§9.812・計画 `docs/RUST_MIGRATION_PLAN.md`）。
//!
//! 業務を Python から Rust へ移し終え、窓は Python を起こさなくなった。戻り方は黙って起きる——口を1本だけ別の言語で足す、
//! 外の道具を起こして済ませる、使う PC に入っていない部品を当てにする。どれも手元（Python のある PC）では動いてしまい、
//! 使う PC で初めて「開かない」になる。だから機械で止める。約束:
//! - 製品のコード（`desktop/` の Rust・窓の画面・`templates`・`static`）は Python を起こさない（`Command::new` の行き先）
//! - `desktop/`・`templates`・`static` に Python は無い。`program/`・`backend/` に残るのは前の版の窓が読む2つだけ
//! - 業務の口は1つの表（`routes.rs` の `ROUTES`）で、同じ口が2行に無い

use crate::kit::{read, rx, tree, Net, Src};
use std::collections::{BTreeMap, BTreeSet};
use wavelog_core::routes::ROUTES;

/// 製品に入る字（単体の試験＝`#[cfg(test)] mod tests` から終わりまでは入らない）。
fn shipped(src: &str) -> &str {
    src.split("#[cfg(test)]\nmod tests").next().unwrap_or(src)
}

/// 起こすプロセス（`Command::new(…)` の中身）。
fn spawns(src: &str) -> Vec<String> {
    rx(r"Command::new\(\s*([^)]*)").all(shipped(src)).iter().map(|m| m.g(1).trim().to_string()).collect()
}

fn python_in(dirs: &[&str]) -> Vec<String> {
    dirs.iter().flat_map(|d| tree(d, "py")).map(|f| f.rel).collect()
}

fn twice(rows: &[(&str, &str)]) -> Vec<String> {
    let mut n = BTreeMap::new();
    rows.iter().for_each(|r| *n.entry(r).or_insert(0) += 1);
    n.into_iter().filter(|(_, n)| *n > 1).map(|((m, p), _)| format!("{m} {p}")).collect()
}

pub fn run(t: &mut Net) {
    let rust: Vec<Src> = ["desktop/core/src", "desktop/src"].iter().flat_map(|d| tree(d, "rs")).collect();
    let started: BTreeSet<String> = rust.iter().flat_map(|f| spawns(&f.text).into_iter().map(|a| format!("{} {a}", f.rel))).collect();
    let script = rx(r"(?i)python|\bpy\b|pip|cmd|wscript|cscript|powershell");
    let bad: Vec<String> = started.iter().filter(|a| script.hit(a.split_once(' ').expect("道と中身").1)).cloned().collect();
    t.rec("前提: 起こすプロセスを拾えている", !started.is_empty(), format!("{started:?}"));
    t.none("製品の Rust は Python もスクリプトも起こさない", &bad, 10);
    let one = spawns("fn x() { Command::new(\"pythonw.exe\").spawn(); }");
    t.rec("注入: Python を起こせば見つける", one == ["\"pythonw.exe\""] && script.hit(&one[0]), "");

    t.none("窓と画面の置き場に Python は無い", &python_in(&["desktop/src", "desktop/core", "templates", "static"]), 10);
    let left = python_in(&["backend", "program"]);
    t.rec("配る物に残る Python は、前の版の窓が読む物だけ", left == ["backend/changelog_data.py", "program/sidecar.py"], left.join(" / "));

    t.none("網・道具・CI も Python を持たない（§9.827）", &python_in(&["tests", ".github", "docs"]), 10);
    let calls = rx(r"(?m)^[^#\n]*\b(?:python3?|pip3?) .*$");
    let shells = [".github/workflows/nets.yml", ".github/workflows/desktop.yml", "tests/run_all.sh", "tests/with_fixture.sh", "tests/lib/server.sh"];
    let calls_in: Vec<String> = shells.iter().flat_map(|f| calls.all(&read(f)).iter().map(|m| format!("{f}: {}", m.g(0).trim())).collect::<Vec<_>>()).collect();
    t.none("ランナーと CI は Python を呼ばない", &calls_in, 10);
    t.rec("注入: 呼べば見つける（注意書きは数えない）", calls.hit("  python3 a.py") && calls.hit("x=\"$(python3 -c 1)\"") && !calls.hit("# python3 a.py"), "");
    let version = read("backend/changelog_data.py");
    let code: Vec<&str> = version.lines().filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    t.rec("版のファイルに在るのは、版の1行だけ（前の版の窓も字として読む）", code.len() == 1 && rx(r"^APP_VERSION='\d+\.\d+\.\d+'$").hit(code[0]), code.join(" / "));

    let rows: Vec<(&str, &str)> = ROUTES.iter().map(|r| (r.method, r.path)).collect();
    t.rec("業務の口を1つの表から読めている", rows.len() > 200, format!("{}口", rows.len()));
    t.none("同じ口が2行に無い", &twice(&rows), 10);
    t.rec("注入: 同じ口をもう1行足せば見つける", twice(&[&rows[..], &rows[..1]].concat()).len() == 1, "");
    let odd = |p: &str| p != p.to_lowercase() || (p.ends_with('/') && p != "/") || p.contains(' ');
    let odd: Vec<String> = rows.iter().filter(|(_, p)| odd(p)).map(|(_, p)| p.to_string()).collect();
    t.none("口の道の綴りが1つ（小文字・末尾の / 無し）", &odd, 10);

    // 後から列を足す窓口は1つ（§9.315: 読んでから足すまでに別の端末が足すと「列が重複」で落ちる。備えは窓口が持つ）
    let adds: Vec<&str> = rust.iter().flat_map(|f| shipped(&f.text).matches("ADD COLUMN").map(|_| f.rel.as_str())).collect();
    t.rec("後から列を足す文は table_def.rs の1か所だけ", adds == ["desktop/core/src/table_def.rs"], adds.join(" / "));

    let js = read("desktop/src/selftest.js");
    t.rec(
        "窓の自己診断が Python の答えを待っていない（CI の Windows でしか回らないので、ここで先に見る）",
        !js.contains("by === \"python\"") && js.contains("by === \"rust\""),
        "",
    );
}
