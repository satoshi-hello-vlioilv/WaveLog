//! 網の入口（§9.814）。`wavelog-nets <網の名前> [--update]`。ふだんは `tests/run_all.sh <名前>` から回す。
//!
//! 1本の網＝1つのファイル `tests/test_<名前>.rs` の `run()`。足すときは下の表へ1行。
//! 出す字と終わり方は JS の網と同じ（`PASS: …`／`FAIL: …`・1つでも落ちれば 1）なので、ランナーは言語を知らない。

#[path = "lib/app.rs"]
mod app;
#[path = "lib/cfg_tables.rs"]
mod cfg_tables;
#[path = "lib/css.rs"]
mod css;
#[path = "lib/dash_lab.rs"]
mod dash_lab;
#[path = "lib/desk.rs"]
mod desk;
#[path = "lib/eslint.rs"]
mod eslint;
#[path = "lib/finish_lab.rs"]
mod finish_lab;
#[path = "lib/home.rs"]
mod home;
#[path = "lib/js_text.rs"]
mod js_text;
#[path = "lib/kit.rs"]
mod kit;
#[path = "lib/list_lab.rs"]
mod list_lab;
#[path = "lib/node.rs"]
mod node;
mod pick;
#[path = "lib/plan_lab.rs"]
mod plan_lab;
#[path = "lib/ratchet.rs"]
mod ratchet;
#[path = "lib/records.rs"]
mod records;
#[path = "lib/script.rs"]
mod script;
#[path = "lib/share.rs"]
mod share;
#[path = "lib/source_lab.rs"]
mod source_lab;

/// 名前から `mod` と表の行を作る（`mod` だけ書いて表に載せ忘れる、を作れなくする）。
macro_rules! nets {
    ($($name:ident),+ $(,)?) => {
        $(mod $name;)+
        const NETS: &[(&str, fn(&mut kit::Net))] = &[$((stringify!($name), $name::run)),+];
    };
}

nets!(
    test_accessmaster,
    test_actimes,
    test_actualmatch,
    test_appupdate,
    test_bladelog,
    test_bladeparts,
    test_bladerules,
    test_bladeset,
    test_boot,
    test_boxactual,
    test_cfgmaster,
    test_changelog,
    test_choicelink,
    test_choiceusage,
    test_cleanup,
    test_colsave,
    test_colscope,
    test_columnlayout,
    test_columnprefs,
    test_crudroutes,
    test_csslint,
    test_dashapi,
    test_dashperf,
    test_datasource,
    test_dbopen,
    test_demomode,
    test_demoswitch,
    test_displayrule,
    test_docindex,
    test_doneflow,
    test_donestops,
    test_dskeylint,
    test_eqmaster,
    test_eqstd,
    test_eslint,
    test_faststart,
    test_fieldreorder,
    test_filterpreset,
    test_filtersaved,
    test_finishjoin,
    test_formulaparity,
    test_funclen,
    test_globallint,
    test_hintlint,
    test_keepactual,
    test_layers,
    test_listprefs,
    test_listread,
    test_listtools,
    test_loadorder,
    test_localwork,
    test_logs,
    test_lotident,
    test_mastershare,
    test_modalwords,
    test_modeguard,
    test_opchoicewrite,
    test_opdata,
    test_opitemensure,
    test_opitemlayout,
    test_opitemwrite,
    test_parity,
    test_patchlint,
    test_pcname,
    test_peers,
    test_browsers,
    test_equipservers,
    test_serverupdate,
    test_pick,
    test_planwrite,
    test_presence,
    test_printcore,
    test_qjoin,
    test_quietlint,
    test_rawmaster,
    test_rbcells,
    test_rbmaster,
    test_reckeep,
    test_recshare,
    test_recsplit,
    test_recstore,
    test_rneextract,
    test_roleperm,
    test_rollio,
    test_rowstyle,
    test_rustplan,
    test_saferegex,
    test_savechip,
    test_schedisplay,
    test_scload,
    test_sclock,
    test_scowner,
    test_scsession,
    test_scsnapread,
    test_scwatch,
    test_scwriteback,
    test_scwritespeed,
    test_shortcut,
    test_sortpipe,
    test_srcread,
    test_startup,
    test_stopmaster,
    test_stopmin,
    test_stoprule,
    test_storage,
    test_strictstart,
    test_tablequery,
    test_terminalstore,
    test_tscheck,
    test_waitlint,
    test_workdate,
    test_xlsxexport,
);

fn main() {
    // 網の中のアプリが起こす RNE 抽出の働き手（同じ exe を `--rne-worker` で起こす・§9.810）
    if let Some(code) = wavelog_core::rne_extract::worker_main() {
        std::process::exit(code);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    // ランナーはファイルの名前（`test_x.rs`）で呼ぶ
    let name = args.first().map(|a| a.trim_end_matches(".rs")).unwrap_or_default();
    if name == "--list" {
        NETS.iter().for_each(|(n, _)| println!("{n}"));
        return;
    }
    if name == "--pick" {
        return pick::main(&args[1..]);
    }
    match (name, args.get(1)) {
        ("--app", Some(home)) => return app::serve(home),
        ("--home", Some(home)) => return home::make(home),
        _ => {}
    }
    let Some((_, run)) = NETS.iter().find(|(n, _)| *n == name) else {
        eprintln!("FATAL: {name:?} という網はありません（tests/nets.rs の表・一覧は --list）");
        std::process::exit(2);
    };
    let mut net = kit::Net::new(args.iter().any(|a| a == "--update"));
    run(&mut net);
    std::process::exit(net.finish());
}
