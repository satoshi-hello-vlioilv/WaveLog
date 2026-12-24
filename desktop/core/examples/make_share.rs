//! 作業ツリーから「共有の置き場」を作る（CI の自己診断の3〜5回目・§9.559）。**配らない**。
//!
//! 引数: 置き場のフォルダ。作業ツリーの版を ZIP（GitHub の「Download ZIP」と同じ頭 `WaveLog-main/`）にして、製品の道（`app_update`）で
//! 置いて配る版にする——**本物の道で**置くので、配る入口（`<置き場>\WaveLog.exe`）と目録（sha256）も本物と同じにできる。exe は作業ツリーの
//! `program/WaveLog.exe`（CI が作った物を先に置いておく）。`--bump` を付けると、版の字へ `-ci` を足し、**前の版の窓のための Python
//! 2つを外した**版を置いて配る（4回目＝起動のときに配る版へそろえる道・5回目＝前の版の窓から上がる道・§9.832）。

use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use wavelog_core::changelog::{HISTORY, VERSION_LINE};
use wavelog_core::{app_update, xlsx};

/// 前の版の窓のための物（`--bump` の版には入れない）。
const FOR_OLD_WINDOWS: [&str; 2] = [VERSION_LINE, "program/sidecar.py"];

/// その下のファイル全部（ファイルならそれ自身）。
fn files(at: PathBuf) -> Vec<PathBuf> {
    if !at.is_dir() {
        return vec![at];
    }
    let all = std::fs::read_dir(&at).expect("作業ツリー").map(|e| e.expect("作業ツリー").path());
    all.flat_map(files).collect()
}

/// 配る項目だけの ZIP。`bump` なら更新履歴の先頭の版へ `-ci` を足し、[`FOR_OLD_WINDOWS`] を外す。
fn package(root: &Path, bump: bool) -> Vec<u8> {
    let one = |p: PathBuf| -> Option<(String, Vec<u8>)> {
        let rel = p.strip_prefix(root).expect("作業ツリーの中").to_string_lossy().replace('\\', "/");
        if bump && FOR_OLD_WINDOWS.contains(&rel.as_str()) {
            return None;
        }
        let mut body = std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        if bump && rel == HISTORY {
            let text = String::from_utf8(body).expect("更新履歴");
            let (head, rest) = text.split_once("\"version\":\"").expect("先頭の版");
            body = format!("{head}\"version\":\"{}", rest.replacen('"', "-ci\"", 1)).into_bytes();
        }
        Some((format!("WaveLog-main/{rel}"), body))
    };
    let all: Vec<(String, Vec<u8>)> = app_update::PAYLOAD.iter().flat_map(|top| files(root.join(top))).filter_map(one).collect();
    let parts: Vec<(&str, Vec<u8>)> = all.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
    xlsx::zip(&parts).unwrap_or_else(|_| panic!("ZIP にできません"))
}

fn ok(what: &str, r: &Value) {
    println!("{what}: {r}");
    if r["ok"] != true {
        std::process::exit(1);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let base = PathBuf::from(args.first().expect("置き場のフォルダを渡してください"));
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("作業ツリー");
    let zip = package(&root, args.iter().any(|a| a == "--bump"));
    let out = app_update::publish_zip(&zip, "ci.zip", "ci", &base, &mut |_| {});
    ok("publish", &out);
    let version = out["version"].as_str().unwrap_or("");
    // 新しい PC へ渡す設定（共有のマスタの置き場・§9.568）。CI の PC は工場の共有に届かないので、試しの置き場の中のマスタを渡す
    // ——置き忘れると既定の共有の場所を見に行く（それ自体は正しい振る舞い）
    std::fs::create_dir_all(base.join("Masters")).expect("マスタの置き場");
    let master = json!(base.join("Masters").join("master.sqlite3"));
    let seed: Map<String, Value> = [("master_db_path".to_string(), master)].into_iter().collect();
    let rel = app_update::set_release(version, "ci", &seed, &base);
    ok("release", &rel);
    let info = app_update::entry_info(&base);
    ok("entry", &json!({"ok": info["exists"], "info": info}));
}
