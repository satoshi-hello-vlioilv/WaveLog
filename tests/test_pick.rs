//! `--changed` の対応表（`tests/pick.txt`）が腐っていないこと（§9.103・§9.827）。
//!
//! 1. 消えた網を名指ししたまま → 選んでも何も走らない。
//! 2. 網を足して表へ書き忘れる → `--changed` では永久に選ばれない。
//! 3. ソースを足して書き忘れる → 「全部回す」に倒れるので実害は無いが、絞り込みが名ばかりになる。

use crate::kit::{files, root, Net};
use crate::pick::{all_nets, Table, ALL};
use std::collections::BTreeSet;

fn is_all(t: &Table, path: &str) -> bool {
    t.pick(&[path.to_string()]).nets.is_none()
}

/// 選ばれた網（「全部」なら落とす）。
fn some(t: &Table, path: &str) -> BTreeSet<String> {
    t.pick(&[path.to_string()]).nets.unwrap_or_else(|| panic!("{path} が「全部」に倒れた"))
}

pub fn run(t: &mut Net) {
    let table = Table::load();
    let (nets, named) = (all_nets(), table.named());
    t.none("対応表が名指しする網は、すべて実在する", &named.difference(&nets).cloned().collect::<Vec<_>>(), 10);
    t.none("すべての網が、どこかの行から呼ばれる", &nets.difference(&named).cloned().collect::<Vec<_>>(), 10);
    let gone: Vec<String> = table.rules.iter().map(|(p, _)| p).filter(|p| !p.ends_with('-') && !root().join(p).exists()).cloned().collect();
    t.none("対応表の道は、すべて実在する", &gone, 10);

    let under = |dir: &str, ext: &str| files(&root().join(dir)).into_iter().filter(|p| p.extension().is_some_and(|x| x == ext)).collect::<Vec<_>>();
    let watched = [("static/js", "js"), ("static/css", "css"), ("templates", "html"), ("desktop/core/src", "rs"), ("backend", "py"), ("program", "py")];
    let watched: Vec<String> = watched.iter().flat_map(|(d, x)| under(d, x)).map(|p| p.strip_prefix(root()).expect("根の下").display().to_string()).collect();
    let miss: Vec<String> = watched.iter().filter(|w| table.pick(&[w.to_string()]).why.iter().any(|(_, p, _)| p == "当たる行なし")).cloned().collect();
    t.rec("前提: 見張るソースが在る", watched.len() > 200, format!("{}ファイル", watched.len()));
    t.none("製品のソースは、すべてどれかの行に当たる", &miss, 6);

    t.rec("表に無いファイルは「全部」に倒れる（黙って0件にしない）", is_all(&table, "config/なにか新しいもの.json"), "");
    let base = ["static/js/core/base.js", "templates/index.html", "tests/lib/server.sh", "tests/run_all.sh", "tests/lib/home.rs", "tests/lib/harness.js"];
    t.none("土台を触ったら全部回す", &base.iter().filter(|p| !is_all(&table, p)).map(|p| p.to_string()).collect::<Vec<_>>(), 6);
    let always: BTreeSet<String> = table.always().into_iter().collect();
    t.rec("安い静的検査は、いつも入る", always.len() > 10 && always.is_subset(&some(&table, "docs/ARCHITECTURE.md")), format!("{}本", always.len()));

    // 数ではなく名前で見る（本数だけだと、中身が入れ替わっても気づけない）
    let cases: [(&str, &[&str]); 12] = [
        ("desktop/core/src/logs.rs", &["test_logs", "test_logview"]),
        ("static/js/core/log-view.js", &["test_logview", "test_logs"]),
        ("desktop/core/src/life.rs", &["test_appquit", "test_faststart"]),
        ("desktop/core/src/schedule_expand.rs", &["test_sccat", "test_scbalance", "test_scsplit"]),
        ("static/css/70-schedule.css", &["test_fit", "test_sccols"]),
        ("desktop/core/src/measure_context.rs", &["test_srcread", "test_parity"]),
        ("static/js/list/list-columns.js", &["test_collayout", "test_lcpanel", "test_colsort"]),
        ("desktop/core/src/access_calc.rs", &["test_modeguard", "test_parity"]),
        ("tests/lib/dash_lab.rs", &["test_dashapi", "test_dashperf"]),
        ("tests/lib/source_lab.rs", &["test_dashapi", "test_qjoin"]), // 道具を通して使う網も
        ("tests/lib/script.rs", &["test_listprefs", "test_columnlayout"]), // `use crate::script;` の形
        (".claude/rules/list.md", &["test_docindex"]),
    ];
    let lack = cases.iter().flat_map(|(path, want)| {
        let got = some(&table, path);
        want.iter().filter(|w| !got.contains(**w)).map(|w| format!("{path} → {w}")).collect::<Vec<_>>()
    });
    t.none("代表的な変更で、関係する網が選ばれる", &lack.collect::<Vec<_>>(), 6);
    t.rec("網そのものを直したら、その網が選ばれる", some(&table, "tests/test_sccat.js").contains("test_sccat"), "");

    let logs = some(&table, "desktop/core/src/logs.rs");
    t.rec("絞り込みが効いている（全部の1/3より少ない）", logs.len() * 3 < nets.len(), format!("{}/{}本", logs.len(), nets.len()));
    let fallback = table.expand(&table.fallbacks[0].1);
    let screen = some(&table, "static/js/zz-new.js");
    t.rec("受け皿は、ほかに当たる行が無いときだけ使う", fallback.iter().all(|n| screen.contains(n)) && !some(&table, "static/js/core/log-view.js").contains("test_nav"), "");

    let probe = Table::parse("[常に] a\n    b\n[束] c\n[規則]\nx/: @束 d\n    e\ny: *\n[受け皿]\nz/: f\n");
    let got = probe.pick(&["x/1".to_string()]).nets.map(|n| n.into_iter().collect::<Vec<_>>().join(" "));
    t.rec("注入: 折り返し・束ね・受け皿・全部を、書いたとおりに読む", got.as_deref() == Some("a b c d e") && probe.rules[1].1 == [ALL] && probe.fallbacks.len() == 1, format!("{got:?}"));
}
