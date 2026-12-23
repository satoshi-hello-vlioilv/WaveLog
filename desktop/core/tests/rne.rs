//! RNE 抽出を代役の Navigator（`examples/fake_navi.rs`）で最後まで通す（§9.810）。
//! Windows の CI では本物の `LoadLibraryExW`・ANSI の字への変換・`extern "system"` の呼び方がここで動く。

use std::path::{Path, PathBuf};
use wavelog_core::rne_extract::{extract, Order};

/// `cargo test` が一緒に作った代役の場所（`target/debug/examples`）。試験の exe の置き場は cargo の版で変わる
/// （1.100 から `debug/build/<名前>/<印>/out`）ので、自分から上へたどって探す。
fn fake() -> PathBuf {
    let me = std::env::current_exe().unwrap();
    me.ancestors()
        .flat_map(|d| ["fake_navi.dll", "libfake_navi.so", "libfake_navi.dylib"].map(|n| d.join("examples").join(n)))
        .find(|p| p.is_file())
        .expect("代役の DLL がありません")
}

/// ファイルの名前は英字にする（CI の Windows は日本語の「ANSI」でないので、和字の道は渡せない）。
fn order(d: &Path, server: &str) -> Order {
    let conf = d.join("symnavim.conf");
    std::fs::write(
        &conf,
        format!("[Default]\r\nSymNaviUSERID=nu\r\nSymNaviPASSWD=np\r\nSymNaviServer={server}\r\n[ApiPostgres]\r\nuser=pu\r\npassword=pp\r\nopt=po\r\n[ApiResource]\r\nresource=res\r\nresource_kind=4\r\n"),
    )
    .unwrap();
    Order {
        name: "SIKALOTNOW".into(),
        rne: d.join("rne").join("now.RNE"),
        rne_name: "仕掛.RNE".into(),
        table: "仕掛".into(),
        output: d.join("db").join("now.sqlite3"),
        conf,
        backup: d.join("bak"),
        base: d.to_path_buf(),
        work: d.join("work"),
        timeout_sec: 60,
    }
}

/// 作業フォルダ（`cwd`）を動かすので、この1本に全部まとめる。
#[test]
fn whole_way() {
    let d = std::env::temp_dir().join(format!("wl-rne-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let dll = d.join("config/rne_extract/NAVIAP/dllVC14x64/SymNaviA.dll");
    for p in [dll.parent().unwrap(), &d.join("rne")] {
        std::fs::create_dir_all(p).unwrap();
    }
    std::fs::copy(fake(), &dll).unwrap();
    let (csv, _, bad) = encoding_rs::SHIFT_JIS.encode("2 3\nロット番号,板厚,板厚\r\nA1,\"0.5\",①\r\nA2,\"改\r\n行\",\r\n");
    assert!(!bad);
    std::fs::write(d.join("rne/now.RNE"), &csv).unwrap();

    // 部品が無い。**ほかの確かめより先に見る**——Windows は、同じプロセスで一度読んだ部品を名前だけで返す
    // （製品は1件ごとに別のプロセスなので、そうはならない）
    let mut bare = order(&d, "srv");
    bare.base = d.join("nothing");
    let e = extract(&bare).unwrap_err();
    assert!(e.starts_with("SymNaviA.dllを読み込めません"), "{e}");

    let o = order(&d, "srv");
    let home = std::env::current_dir().unwrap();
    assert_eq!(extract(&o), Ok((2, 3, true)));
    assert_eq!(std::env::current_dir().unwrap(), home, "作業フォルダは元へ戻す");
    let c = rusqlite::Connection::open(&o.output).unwrap();
    let rows: Vec<[String; 3]> = c
        .prepare("SELECT * FROM 仕掛")
        .unwrap()
        .query_map([], |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?]))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(rows, [["A1", "0.5", "①"], ["A2", "改\r\n行", ""]].map(|r| r.map(str::to_string)));
    let info: String =
        c.query_row("SELECT group_concat(項目 || '=' || 値) FROM _更新情報 WHERE 項目<>'作成日時'", [], |r| r.get(0)).unwrap();
    assert_eq!(info, "RNE=仕掛.RNE,件数=2");
    drop(c);
    // 呼ぶ順番と渡す値（Oracle の設定が無いので、Navigator の ID が最初に1回使われる）
    let log = std::fs::read(d.join("rne/now.RNE.log")).unwrap();
    let log = String::from_utf8_lossy(&log).into_owned();
    let calls: Vec<&str> = log.lines().filter(|l| !l.starts_with("open_catalog")).collect();
    assert_eq!(
        calls,
        [
            "open_session nu np srv",
            "oracle nu np",
            "dbms 8 pu pp po",
            "resource res 4   ",
            "execute 7 0 0",
            "save 7 1 8",
            "close_catalog 7",
            "close_session"
        ]
    );

    // 件数が合わなければ公開しない（前の物が残る）
    std::fs::write(d.join("rne/now.RNE"), "9 1\na\r\n1\r\n").unwrap();
    let before = std::fs::read(&o.output).unwrap();
    let e = extract(&o).unwrap_err();
    assert!(e.contains("expected=9x1 actual=1x1"), "{e}");
    assert_eq!(std::fs::read(&o.output).unwrap(), before);
    // ログオンを断られたら、サーバーの言い分まで伝える
    let e = extract(&order(&d, "NG")).unwrap_err();
    assert!(e.contains("NaviOpenSession") && e.contains("NAVI_ERROR_LOGON") && e.contains("logon denied"), "{e}");
    // 定義が無い
    let mut gone = order(&d, "srv");
    gone.rne = d.join("rne/none.RNE");
    let e = extract(&gone).unwrap_err();
    assert!(e.starts_with("RNEがありません"), "{e}");
    let _ = std::fs::remove_dir_all(&d);
}
