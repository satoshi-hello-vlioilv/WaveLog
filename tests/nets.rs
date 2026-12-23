//! 網の入口（§9.814）。`wavelog-nets <網の名前> [--update]`。ふだんは `tests/run_all.sh <名前>` から回す。
//!
//! 1本の網＝1つのファイル `tests/test_<名前>.rs` の `run()`。足すときは下の表へ1行。
//! 出す字と終わり方は JS・Python の網と同じ（`PASS: …`／`FAIL: …`・1つでも落ちれば 1）なので、ランナーは言語を知らない。

#[path = "lib/app.rs"]
mod app;
#[path = "lib/cfg_tables.rs"]
mod cfg_tables;
#[path = "lib/css.rs"]
mod css;
#[path = "lib/desk.rs"]
mod desk;
#[path = "lib/eslint.rs"]
mod eslint;
#[path = "lib/js_text.rs"]
mod js_text;
#[path = "lib/kit.rs"]
mod kit;
#[path = "lib/list_lab.rs"]
mod list_lab;
#[path = "lib/node.rs"]
mod node;
#[path = "lib/plan_lab.rs"]
mod plan_lab;
#[path = "lib/ratchet.rs"]
mod ratchet;
#[path = "lib/records.rs"]
mod records;
#[path = "lib/share.rs"]
mod share;

/// 名前から `mod` と表の行を作る（`mod` だけ書いて表に載せ忘れる、を作れなくする）。
macro_rules! nets {
    ($($name:ident),+ $(,)?) => {
        $(mod $name;)+
        const NETS: &[(&str, fn(&mut kit::Net))] = &[$((stringify!($name), $name::run)),+];
    };
}

nets!(
    test_boxactual,
    test_changelog,
    test_csslint,
    test_dbopen,
    test_displayrule,
    test_docindex,
    test_doneflow,
    test_donestops,
    test_dskeylint,
    test_eqstd,
    test_eslint,
    test_faststart,
    test_fieldreorder,
    test_filtersaved,
    test_formulaparity,
    test_funclen,
    test_globallint,
    test_hintlint,
    test_keepactual,
    test_listtools,
    test_loadorder,
    test_localwork,
    test_logs,
    test_lotident,
    test_modalwords,
    test_patchlint,
    test_pcname,
    test_planwrite,
    test_presence,
    test_printcore,
    test_quietlint,
    test_recshare,
    test_recsplit,
    test_recstore,
    test_roleperm,
    test_rustplan,
    test_saferegex,
    test_savechip,
    test_scload,
    test_sclock,
    test_scowner,
    test_scsession,
    test_scsnapread,
    test_scwatch,
    test_scwriteback,
    test_sortpipe,
    test_srcread,
    test_startup,
    test_stoprule,
    test_storage,
    test_strictstart,
    test_tscheck,
    test_waitlint,
    test_workdate,
);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // ランナーはファイルの名前（`test_x.rs`）で呼ぶ
    let name = args.first().map(|a| a.trim_end_matches(".rs")).unwrap_or_default();
    if name == "--list" {
        NETS.iter().for_each(|(n, _)| println!("{n}"));
        return;
    }
    if let ("--app", Some(home)) = (name, args.get(1)) {
        return app::serve(home);
    }
    let Some((_, run)) = NETS.iter().find(|(n, _)| *n == name) else {
        eprintln!("FATAL: {name:?} という網はありません（tests/nets.rs の表・一覧は --list）");
        std::process::exit(2);
    };
    let mut net = kit::Net::new(args.iter().any(|a| a == "--update"));
    run(&mut net);
    std::process::exit(net.finish());
}
