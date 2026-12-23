//! 不要ファイルの掃除（§9.249・§9.789）を、画面と同じ口で実物の置き場に当てる。
//!
//! 何を残すか（世代・日数・若い一時ファイル）の判定は `cleanup.rs` の単体の試験と凍結した試験表が見る。ここは「消す道具」が**口の所で**
//! 守ること: 下見は消さない／押すと古い書きかけだけが消え、若い物・残す物・本物のデータは残る／綴り違い・知らない種別・形の違う指定は
//! **消す前に**断る（黙って「全部」と読まない）／保存した決まりはその場で効く。

use crate::app::App;
use crate::kit::{Net, Temp};
use serde_json::{json, Value};
use std::path::Path;
use std::time::{Duration, SystemTime};

const RUN: &str = "/api/cleanup/run";
const KINDS: [&str; 8] = ["mirror", "tmp", "logs", "rneBackup", "pending", "work", "runtime", "pycache"];

fn put(path: &Path, days: u64) {
    std::fs::create_dir_all(path.parent().expect("置き場")).expect("置き場");
    std::fs::write(path, "x").expect("置いた物");
    let at = SystemTime::now() - Duration::from_secs(days * 86400);
    std::fs::File::options().write(true).open(path).and_then(|f| f.set_modified(at)).expect("古い日付");
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("cleanup");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    let d = a.get("/api/cleanup");
    let list = d["categories"].as_array().cloned().unwrap_or_default();
    let kinds: Vec<&str> = list.iter().filter_map(|c| c["key"].as_str()).collect();
    t.rec("種別の並びは決まった8つ", kinds == KINDS, format!("{kinds:?}"));
    let sum: i64 = list.iter().filter_map(|c| c["files"].as_i64()).sum();
    let whole = d["total"]["files"] == sum && d["policy"].is_object() && d["state"].is_object();
    t.rec("合計・決まり・前の結果を持つ", whole, d["total"].to_string());
    let place = |k: &str| d["places"][k].as_str().unwrap_or("").to_string();
    let inside = ["logs", "work", "cache"].iter().all(|k| Path::new(&place(k)).starts_with(dir.at("a")));
    t.rec("見る置き場は、このアプリの置き場の中", inside, d["places"].to_string());

    let at = dir.at("a/local/WaveLog/runtime");
    let (old, young, stay) = (at.join("net-old.tmp"), at.join("net-young.tmp"), at.join("net-stay.json"));
    for (p, days) in [(&old, 2), (&young, 0), (&stay, 2)] {
        put(p, days);
    }
    let one = json!({"categories": ["runtime"]});
    let (code, dry) = a.post(RUN, json!({"categories": ["runtime"], "dryRun": true}));
    t.rec("下見は数えるだけで消さない", code == 200 && dry["dryRun"] == true && dry["removed"] == 1 && old.exists(), dry.to_string());
    for (what, body) in [
        ("綴り違い（dryrun）", json!({"categories": ["runtime"], "dryrun": true})),
        ("並びでない種別", json!({"categories": "runtime"})),
        ("知らない種別", json!({"categories": ["runtime", "nai"]})),
    ] {
        let (code, j) = a.post(RUN, body);
        let why = j["error"].as_str().unwrap_or("").to_string();
        t.rec(&format!("{what}は、消す前に断る"), code == 400 && !why.is_empty() && old.exists(), why);
    }
    a.mode("view");
    let (no, _) = a.post(RUN, one.clone());
    t.rec("閲覧モードでは消せない（見ることはできる）", no == 403 && old.exists() && a.get("/api/cleanup")["ok"] != false, no.to_string());
    a.mode("edit");

    let rows = |a: &App| crate::app::dump(&a.master());
    let before = rows(&a);
    let (code, got) = a.post(RUN, one);
    let left = !old.exists() && young.exists() && stay.exists();
    t.rec("押すと、古い書きかけだけが消える", code == 200 && got["removed"] == 1 && left, got.to_string());
    let state = a.get("/api/cleanup")["state"].clone();
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).expect("いま").as_secs_f64();
    let fresh = state["lastRunAt"].as_f64().is_some_and(|x| (now - x).abs() < 60.0);
    t.rec("掃除の結果が、続けて読んだ答えに出る", state["lastRemoved"] == 1 && fresh, state.to_string());
    a.post(RUN, json!({}));
    t.rec("全部の種別を押しても、マスタは1字も変わらない", rows(&a) == before, "");

    a.post("/api/path-config-master", json!({"cleanup_keep_days": "9", "cleanup_keep_generations": "2"}));
    let p: Value = a.get("/api/cleanup")["policy"].clone();
    t.rec("保存した決まりは、その場で効く", p["keepDays"] == 9 && p["keepGenerations"] == 2, p.to_string());
}
