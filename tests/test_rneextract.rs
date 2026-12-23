//! RNE 抽出を、口から押して出力ができるまで通す（§9.810）。
//!
//! 本物の Navigator（`SymNaviA.dll`）は Windows の現場の PC にしか無い。同じ名前の関数を持つ代役（`desktop/core/examples/fake_navi.rs`・
//! ランナーが網と一緒に作る）を本物と同じ置き場所に置き、製品の道——口 → 働き手（別のプロセス）→ 部品を読む → 中間の CSV → SQLite3 →
//! 公開——をそのまま走らせる。呼ぶ順番と渡す値は `desktop/core/tests/rne.rs` が見る。

use crate::app::App;
use crate::kit::{files, until_for, Net, Temp};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

const RUN: &str = "/api/rne-extract/run";

/// 代役の Navigator（網の実行ファイルの隣の `examples/`）。
fn fake() -> PathBuf {
    let exe = std::env::current_exe().expect("自分の道");
    exe.parent().expect("置き場").join("examples/libfake_navi.so")
}

fn status(a: &mut App) -> Value {
    a.get("/api/rne-extract/status")
}

/// 抽出が終わるまで待って、その様子を返す。
fn done(a: &mut App) -> Value {
    let mut s = Value::Null;
    until_for(30, || {
        s = status(a);
        s["finishedAt"].is_string() && s["running"] == false
    });
    s
}

/// 1本の RNE（代役は、頭の行の数と時間・残りの行の中身をそのまま返す）を cp932 で置く。
fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("置き場")).expect("置き場");
    std::fs::write(path, encoding_rs::SHIFT_JIS.encode(text).0).expect("RNE");
}

fn rows(path: &Path) -> Vec<String> {
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).expect("出力");
    let mut st = c.prepare("SELECT * FROM [仕掛]").expect("出力の表");
    let n = st.column_count();
    let one = |r: &rusqlite::Row| Ok((0..n).map(|i| r.get::<_, String>(i)).collect::<rusqlite::Result<Vec<_>>>()?.join(" "));
    let got = st.query_map([], one).expect("出力の行");
    got.map(|r| r.expect("出力の行")).collect()
}

/// 名前で引く（`jobs`・`outputs` の1件）。
fn named(list: &Value, name: &str) -> Value {
    list.as_array().into_iter().flatten().find(|x| x["name"] == name).cloned().unwrap_or(Value::Null)
}

fn says(v: &Value, word: &str) -> bool {
    v["error"].as_str().is_some_and(|e| e.contains(word))
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("rne");
    let mut a = App::new(dir.at("a"), &[]);
    let assets = a.at("config/rne_extract");
    missing(t, &mut a, &assets);
    let out = pressed(t, &mut a, &assets);
    around(t, &mut a, &assets, &out);
    late(t, &dir, &a, &assets);
}

/// 資材が足りないあいだ
fn missing(t: &mut Net, a: &mut App, assets: &Path) {
    let s = status(a);
    let lack = s["assets"]["rneMissing"] == json!(["SIKALOTNOW.RNE", "SIKALOTDEF.RNE"]) && s["assets"]["symnavimConf"] == false;
    t.rec("資材が無いあいだは、足りない物を言う", s["canRun"] == false && lack, s["assets"].to_string());
    let (code, j) = a.post(RUN, json!({}));
    let ok = code == 400 && says(&j, "SIKALOTNOW.RNE") && says(&j, &assets.join("rne").to_string_lossy());
    t.rec("資材が無いまま押したら、置く場所つきで断る", ok, j.to_string());
    put(&assets.join("rne/SIKALOTNOW.RNE"), "2 2 700\nロット番号,板厚\r\nA1,0.5\r\nA2,①\r\n");
    put(&assets.join("rne/SIKALOTDEF.RNE"), "9 1\nロット番号\r\nA1\r\n"); // 件数の合わない答え＝失敗
    let (code, j) = a.post(RUN, json!({}));
    let ok = code == 400 && says(&j, &assets.join("symnavim.conf").to_string_lossy());
    t.rec("接続の設定が無ければ、その場所を言って断る", ok, j.to_string());
    put(&assets.join("symnavim.conf"), "[Default]\nSymNaviUSERID=u\nSymNaviPASSWD=p\nSymNaviServer=srv\n");
    let (code, _) = a.post(RUN, json!({}));
    let s = done(a);
    let jobs = s["jobs"].as_array().cloned().unwrap_or_default();
    let ok = code == 200 && jobs.len() == 2 && jobs.iter().all(|x| says(x, "SymNaviA.dllを読み込めません"));
    t.rec("部品（SymNaviA.dll）が無ければ、失敗の理由にそう出る", ok, s["jobs"].to_string());
}

/// 押して、1本はでき・1本は失敗する。→ できた出力の道
fn pressed(t: &mut Net, a: &mut App, assets: &Path) -> PathBuf {
    let dll = assets.join("NAVIAP/dllVC14x64/SymNaviA.dll");
    std::fs::create_dir_all(dll.parent().expect("部品の置き場")).expect("部品の置き場");
    std::fs::copy(fake(), &dll).unwrap_or_else(|e| panic!("代役の Navigator（{}）: {e}", fake().display()));
    let (code, j) = a.post(RUN, json!({}));
    let s = status(a);
    let again = a.post(RUN, json!({}));
    let two = s["jobs"].as_array().is_some_and(|v| v.len() == 2);
    let ok = code == 200 && j["started"] == true && s["running"] == true && two;
    t.rec("押すとすぐ返り、動いているあいだは件ごとの様子が見える", ok, s["jobs"].to_string());
    let ok = again.0 == 409 && says(&again.1, "実行中");
    t.rec("動いているあいだにもう一度押したら断る（重ねない）", ok, format!("{again:?}"));
    let s = done(a);
    let (now, bad) = (named(&s["jobs"], "SIKALOTNOW"), named(&s["jobs"], "SIKALOTDEF"));
    let ok = now["ok"] == true && now["rows"] == 2 && now["columns"] == 2 && now["elapsed"].as_f64().is_some_and(|e| e > 0.6);
    t.rec("できた物は行数・列数・かかった時間が出る", ok, now.to_string());
    let ok = bad["ok"] == false && says(&bad, "expected=9x1 actual=1x1");
    t.rec("件数の合わない答えは失敗にする", ok, bad.to_string());
    let (good, none) = (named(&s["outputs"], "SIKALOTNOW"), named(&s["outputs"], "SIKALOTDEF"));
    let out = PathBuf::from(good["path"].as_str().expect("出力の道"));
    let ok = good["exists"] == true && rows(&out) == ["A1 0.5", "A2 ①"];
    t.rec("出力ができ、中身が読める（機種依存の字も）", ok, good.to_string());
    t.rec("失敗したほうの出力は作らない", none["exists"] == false, none.to_string());
    let left: Vec<PathBuf> = files(&a.at("local")).into_iter().filter(|p| p.to_string_lossy().contains("/work/rne_extract/")).collect();
    t.rec("作業のファイルを残さない", left.is_empty(), format!("{left:?}"));
    let log = a.log();
    let ok = log.contains("RNE抽出成功: SIKALOTNOW (2行 2列") && log.contains("RNE抽出失敗: SIKALOTDEF");
    t.rec("成否がログに残る", ok, "");
    out
}

/// 定期の周回: 設定を「回す」にして開き直すと、押さなくても1回動く
fn around(t: &mut Net, a: &mut App, assets: &Path, out: &Path) {
    put(&assets.join("rne/SIKALOTNOW.RNE"), "1 1\nロット番号\r\nB1\r\n");
    a.conf("rne_extract_enabled", Some("on"));
    a.conf("rne_extract_interval_sec", Some("5"));
    a.restart();
    let s = done(a);
    let ok = s["trigger"] == "schedule" && s["enabled"] == true && rows(out) == ["B1"];
    t.rec("「回す」なら開いたときに自分で動く", ok, s["trigger"].to_string());
    t.rec("間隔は60秒より短くしない", s["intervalSec"] == 60, s["intervalSec"].to_string());
    let old = |p: &PathBuf| p.to_string_lossy().contains("/backup/rne_extract/sikalotnow/");
    let kept: Vec<PathBuf> = files(&a.at("local")).into_iter().filter(old).collect();
    let ok = kept.len() == 1 && rows(&kept[0]) == ["A1 0.5", "A2 ①"];
    t.rec("置き換える前の出力を控える", ok, format!("{kept:?}"));
}

/// 働き手: Navigator が返事をしないまま止まっても、時間で自分から終わる
fn late(t: &mut Net, dir: &Temp, a: &App, assets: &Path) {
    let slow = assets.join("rne/SLOW.RNE");
    put(&slow, "1 1 60000\na\r\n1\r\n");
    let (order, result) = (dir.at("o.json"), dir.at("r.json"));
    let o = json!({"name": "SLOW", "rne": slow, "rne_name": "SLOW.RNE", "table": "仕掛", "output": dir.at("slow.sqlite3"),
                   "conf": assets.join("symnavim.conf"), "backup": dir.at("b"), "base": a.at(""), "work": dir.at("w"), "timeout_sec": 1});
    std::fs::write(&order, o.to_string()).expect("頼む内容");
    let exe = std::env::current_exe().expect("自分の道");
    let mut worker = Command::new(exe).arg("--rne-worker").arg(&order).arg(&result).spawn().expect("働き手");
    let mut end = None;
    until_for(10, || {
        end = worker.try_wait().expect("働き手の様子");
        end.is_some()
    });
    if end.is_none() {
        worker.kill().expect("終わらない働き手を止める"); // 網の側で待ち続けない（終わらなかったことは下の判定が言う）
        worker.wait().expect("止めた働き手");
    }
    let code = end.and_then(|e| e.code());
    let j: Value = std::fs::read(&result).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    let ok = code == Some(3) && says(&j, "時間切れ");
    t.rec("返事が来ないときは、時間で自分から終わり、理由を残す", ok, format!("{code:?} {j}"));
}
