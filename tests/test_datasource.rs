//! データソースマスタ（1行＝参照データ1つ）と「この設定でできること」（§9.79・§9.82・§9.87・§9.163・§9.193・§9.250）。
//!
//! 参照データは「何を抽出し・どこへ書き・どこを読むか」が3か所に分かれていて、抽出しているのに読まない設定が作れた。1行にまとめたので、
//! 一覧・抽出・パス設定の欄が**同じ行から**出ることを固定する。ほかに: キーは付け替えられる（番号で指す）・使われているキーと壊れた入力は
//! 断る／「読み方」の保存値へ、いま効いている値を焼き付けない／役割は1件ずつ・前の呼び名も読む・列の無かった前の版の表でも仕掛が決まる／
//! 足した直後にパス設定の欄が出て「まだ読んでいない」と言う／できることは、できない理由まで文で言う。

use crate::app::App;
use crate::kit::{read, rx, Net, Temp};
use crate::source_lab::{desk, QUALITY, WORK};
use serde_json::{json, Value};
use wavelog_core::datasource::normalize_purpose;
use wavelog_core::lot_identity::FEATURE_ALIASES;

const SOURCES: &str = "/api/data-source-master";
const PATHS: &str = "/api/path-config-master";

fn items(a: &mut App) -> Vec<Value> {
    a.get(SOURCES)["items"].as_array().cloned().unwrap_or_default()
}

fn one(a: &mut App, key: &str) -> Value {
    items(a).into_iter().find(|x| x["key"] == key).unwrap_or(Value::Null)
}

fn no(r: (i64, Value)) -> (i64, String) {
    (r.0, r.1["error"].as_str().unwrap_or("").to_string())
}

fn probe() -> Value {
    json!({"key": "PROBE", "label": "検証ソース", "rne": "PROBE.RNE", "table": "仕掛", "output": "probe.sqlite3", "share": "PROBE.sqlite3",
           "preferred": "仕掛", "order": 900})
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("datasource");
    let mut a = desk(&dir);
    can(t, &mut a);
    added(t, &mut a);
    mode(t, &mut a);
    renamed(t, &mut a);
    refused(t, &mut a);
    roles(t, &mut a);
    rne_paths(t, &mut a);
    older(t);
    aliases(t);
}

/// できること（仕掛＝測定と予定・品質＝結合）。
fn can(t: &mut Net, a: &mut App) {
    let list = items(a);
    let told = |f: &Value| f["note"].as_str().is_some_and(|n| !n.trim().is_empty());
    let all = |x: &Value| x["capability"]["features"].as_object().is_some_and(|m| !m.is_empty() && m.values().all(told));
    t.rec("どのデータソースも「できること」を理由つきで言う", list.len() >= 2 && list.iter().all(all), format!("{}件", list.len()));
    let mut oks = |key: &str| ["list", "measure", "plan", "quality"].map(|f| one(a, key)["capability"]["features"][f]["ok"] == true);
    let (work, quality) = (oks(WORK), oks(QUALITY));
    t.rec("仕掛は、一覧・測定・予定ができて、品質としては結合しない", work == [true, true, true, false], format!("{work:?}"));
    t.rec("品質は、一覧と結合だけ（測定も予定も始められない）", quality == [true, false, false, true], format!("{quality:?}"));
    let note = one(a, WORK)["capability"]["features"]["measure"]["note"].to_string();
    t.rec("どの列をロット番号として使うかを名指しで言う", note.contains("「ロット番号」"), note);
}

/// 足すと、一覧・抽出・パス設定に出る。
fn added(t: &mut Net, a: &mut App) {
    let before = items(a).len();
    let (code, j) = a.post(SOURCES, probe());
    let row = one(a, "PROBE");
    t.rec("足した行が一覧に出る", code == 200 && j["registered"] == true && row["label"] == "検証ソース" && items(a).len() == before + 1, j.to_string());
    let out = row["outputPath"].as_str().unwrap_or("").replace('\\', "/");
    let seen = row["loaded"] == false && row["rneExists"] == false && row["outputExists"] == false && out.ends_with("db/probe.sqlite3");
    t.rec("読んでいるか・資材と出力が在るか・出力の置き場（db の下）を一覧で言う", seen && one(a, WORK)["loaded"] == true, out);
    let cap = row["capability"].clone();
    let shut = cap["features"].as_object().is_some_and(|m| m.values().all(|f| f["ok"] == false));
    t.rec("まだ読んでいない行の「できること」は、その旨が理由", shut && cap["error"].as_str().is_some_and(|e| !e.is_empty()), cap["error"].to_string());

    let pc = a.get(PATHS);
    let src = pc["sources"].as_array().into_iter().flatten().find(|x| x["key"] == "PROBE").cloned().unwrap_or_default();
    let planned = src["planned"].as_str().is_some_and(|p| p.ends_with("PROBE.sqlite3"));
    t.rec("足した直後に、パス設定へ読み先の欄が出る（まだ読んでいない・次に読む先つき）", src["loaded"] == false && planned, src.to_string());
    let key = src["valueKey"].as_str().unwrap_or("").to_string();
    t.rec("「いま効いている値」にも、その欄の行がある", key == "probe_path" && pc["active"].get(&key).is_some(), key);
    let (code, _) = a.post(PATHS, json!({"probe_path": "C:/probe/cap.sqlite3"}));
    let was = a.get(PATHS)["values"].clone();
    a.post(PATHS, json!({}));
    let now = a.get(PATHS)["values"].clone();
    t.rec("足したばかりの行の読み先も保存できる", code == 200 && was["probe_path"] == "C:/probe/cap.sqlite3", was["probe_path"].to_string());
    t.rec("何も送らない保存で、ほかの設定が消えない", now == was && now["sikalotnow_path"] != "", now["sikalotnow_path"].to_string());

    a.restart();
    let st = a.get("/api/rne-extract/status");
    let mut jobs: Vec<String> = st["outputs"].as_array().into_iter().flatten().map(|o| o["name"].as_str().unwrap_or("").to_string()).collect();
    jobs.sort();
    let list = items(a);
    let mut want: Vec<String> = list.iter().filter(|x| x["rne"] != "").map(|x| x["key"].as_str().unwrap_or("").to_string()).collect();
    want.sort();
    t.rec("抽出の対象は、RNE のファイルを名乗る行だけ（一覧と同じ行から）", jobs == want && jobs.len() < list.len(), format!("{jobs:?} {want:?}"));
}

/// 読み方の保存値と、いま効いている値を混ぜない（§9.250）。
fn mode(t: &mut Net, a: &mut App) {
    a.post(PATHS, json!({"probe_path": ""})); // 個別の読み先を外す（在ると、選べない「直接」が効く）
    let blank = one(a, "PROBE");
    t.rec("前提: 読み方が空欄の行に、いま効いている値（選べる値）が添えてある", blank["mode"] == "" && blank["readMode"] == "share", blank["readMode"].to_string());
    a.post(&format!("{SOURCES}/update"), blank.clone());
    t.rec("一覧の行をそのまま送り返しても、読み方は空欄のまま", one(a, "PROBE")["mode"] == "", "");
    let mut pick = blank.clone();
    pick["mode"] = json!("rne");
    a.post(&format!("{SOURCES}/update"), pick);
    let picked = one(a, "PROBE")["mode"].clone();
    a.post(&format!("{SOURCES}/update"), json!({"id": blank["id"], "key": "PROBE", "label": "検証ソース"}));
    t.rec("選んだ読み方は保存され、送らない保存では残る", picked == "rne" && one(a, "PROBE")["mode"] == "rne", picked.to_string());
    a.post(&format!("{SOURCES}/update"), blank);
    t.rec("空欄を選び直せば、空欄に戻る", one(a, "PROBE")["mode"] == "", "");
}

/// キーの付け替え・上書き・無効化。
fn renamed(t: &mut Net, a: &mut App) {
    let (was, n) = (one(a, "PROBE"), items(a).len());
    let (code, j) = a.post(SOURCES, json!({"key": "probe", "label": "検証ソース2"}));
    let same = j["registered"] == false && one(a, "PROBE")["label"] == "検証ソース2" && items(a).len() == n;
    t.rec("同じキー（小文字でも）の登録は更新になる", code == 200 && same, j.to_string());
    let mut body = probe();
    (body["id"], body["key"]) = (was["id"].clone(), json!("PROBE2"));
    let (code, _) = a.post(&format!("{SOURCES}/update"), body);
    let moved = one(a, "PROBE2")["id"] == was["id"] && one(a, "PROBE").is_null() && items(a).len() == n;
    t.rec("番号で指した更新は、キーを付け替えられる（行は増えない）", code == 200 && moved, "");
    let (code, _) = a.post(&format!("{SOURCES}/delete"), json!({"id": was["id"]}));
    t.rec("番号で消せる（無効にして、行は残す）", code == 200 && one(a, "PROBE2")["active"] == false, "");
    a.post(SOURCES, json!({"key": "PROBE3", "label": "x"}));
    let (code, _) = a.post(&format!("{SOURCES}/delete"), json!({"key": "PROBE3"}));
    t.rec("キーでも消せる", code == 200 && one(a, "PROBE3")["active"] == false, "");
}

/// 断る。
fn refused(t: &mut Net, a: &mut App) {
    let id = one(a, "PROBE2")["id"].clone();
    let update = format!("{SOURCES}/update");
    let cases = [
        ("ほかの行が使っているキーへの付け替え", &*update, json!({"id": id, "key": WORK, "label": "x"}), "別のデータソースが使っています"),
        ("番号の無い更新", &*update, json!({"key": "PROBE2", "label": "x"}), "ID"),
        ("使えない字のキー", SOURCES, json!({"key": "bad key!", "label": "x"}), "半角英数"),
        ("予約してあるキー", SOURCES, json!({"key": "MASTER", "label": "x"}), "予約"),
    ];
    for (what, path, body, word) in cases {
        let (code, why) = no(a.post(path, body));
        t.rec(&format!("{what}は、理由を言って断る"), code == 400 && why.contains(word), why);
    }
    let why = a.call("GET", "/api/tables?db=NO_SUCH_KEY", Value::Null).1["error"].as_str().unwrap_or("").to_string();
    t.rec("無いキーを読みに行くと、そのキーと選べるキーを言う", why.contains("NO_SUCH_KEY") && why.contains(WORK), why);
}

/// 役割（どれが仕掛で、どれが品質か・§9.87・§9.193）。
fn roles(t: &mut Net, a: &mut App) {
    let words = ["作業", "仕掛", "品質", "実績", "スケジュール", "しらない"].map(normalize_purpose);
    t.rec("前の呼び名「作業」は仕掛・知らない役割は「その他」と読む", words == ["仕掛", "仕掛", "品質", "実績", "スケジュール", ""], format!("{words:?}"));
    let cat = a.get("/api/catalog");
    t.rec("カタログが、仕掛と品質のキーを答える", cat["workKey"] == WORK && cat["qualityKey"] == QUALITY && cat.get("scheduleKey").is_some(), cat["workKey"].to_string());
    let j = a.get(SOURCES);
    t.rec("どの役割がどの行に付いているかを答える", j["purposeHolders"]["仕掛"] == WORK && j["purposeHolders"]["品質"] == QUALITY, j["purposeHolders"].to_string());
    for (word, holder) in [("作業", WORK), ("品質", QUALITY)] {
        let (code, why) = no(a.post(SOURCES, json!({"key": "ROLE", "label": "役割かぶり", "purpose": word})));
        let said = why.contains(holder) && why.contains("1つの役割は1件だけ");
        t.rec(&format!("埋まっている役割（{word}）は、付いている行を名指して断る"), code == 400 && said, why);
    }
    a.post(SOURCES, json!({"key": "ROLE", "label": "相手だけ", "purpose": "その他", "listed": false}));
    let mut work = one(a, WORK);
    work["listed"] = json!(false);
    a.post(&format!("{SOURCES}/update"), work);
    let shown = (one(a, "ROLE")["listed"].clone(), one(a, WORK)["listed"].clone());
    t.rec("一覧に出さない印は残り、仕掛だけは隠せない", shown == (json!(false), json!(true)), format!("{shown:?}"));
    a.restart();
    let cat = a.get("/api/catalog");
    let keys: Vec<&str> = cat["databases"].as_array().into_iter().flatten().filter_map(|x| x["key"].as_str()).collect();
    t.rec("一覧に出さない行は、カタログから消える", keys.contains(&WORK) && !keys.contains(&"ROLE"), format!("{keys:?}"));
}

/// RNE の資材と接続情報の置き場（保存したその場で効く）。
fn rne_paths(t: &mut Net, a: &mut App) {
    let mut status = |assets: &str, conf: &str| {
        a.post(PATHS, json!({"rne_assets_dir": assets, "rne_conf_path": conf}));
        let j = a.get("/api/rne-extract/status");
        [&j["assetsDir"], &j["confPath"]].map(|v| v.as_str().unwrap_or("").replace('\\', "/"))
    };
    let on = status("/tmp/wl_probe/assets", "/tmp/wl_probe/symnavim.conf");
    t.rec("RNE の資材と接続情報の置き場は、保存したその場で効く", on == ["/tmp/wl_probe/assets", "/tmp/wl_probe/symnavim.conf"], format!("{on:?}"));
    let off = status("", "");
    t.rec("空欄で保存すると、既定の置き場へ戻る", off[0].ends_with("config/rne_extract"), format!("{off:?}"));
}

/// 役割の列が無かった前の版の表（キーを変えてある環境）でも、仕掛が決まる（§9.87）。
fn older(t: &mut Net) {
    let dir = Temp::new("datasource_old");
    let mut a = App::new(dir.at("a"), &[]);
    let old = "DROP TABLE [データソースマスタ]; \
         CREATE TABLE [データソースマスタ] ([ソースID] INTEGER PRIMARY KEY AUTOINCREMENT,[キー] TEXT,[表示名] TEXT,[RNEファイル] TEXT,\
         [抽出テーブル] TEXT,[出力ファイル] TEXT,[共有パス] TEXT,[既定テーブル] TEXT,[表示順] INTEGER,[有効] INTEGER,[登録者ID] TEXT,\
         [更新者ID] TEXT,[登録日時] DATETIME,[更新日時] DATETIME); \
         INSERT INTO [データソースマスタ] ([キー],[表示名],[表示順],[有効]) VALUES ('GENBA_Q','品質',20,-1),('GENBA_W','仕掛',10,-1),\
         ('GENBA_W','同じキー',30,-1);";
    a.settled();
    a.master().execute_batch(old).expect("前の版の表");
    a.mode("edit");
    a.restart();
    let j = a.get(SOURCES);
    let twice = j["items"].as_array().into_iter().flatten().filter(|x| x["key"] == "GENBA_W").count();
    t.rec("役割の無い前の版の表では、並びの先頭を仕掛とみなす", a.get("/api/catalog")["workKey"] == "GENBA_W", j["purposeHolders"].to_string());
    t.rec("同じキーの行が2つあっても、1件として読む", twice == 1, twice.to_string());
}

/// 画面の列の別名は、サーバーの別名の表に全部在る（食い違うと「できると書いてあるのに画面は出さない」になる）。
fn aliases(t: &mut Net) {
    let js = read("static/js/core/base.js");
    let line = js.lines().find(|l| l.starts_with("const aliases={")).unwrap_or("");
    let (groups, word) = (rx(r"(\w+):\[(.*?)\]").all(line), rx("'([^']+)'"));
    let words = |list: &str| word.all(list).iter().map(|w| w.g(1).to_string()).collect::<Vec<_>>();
    let page: Vec<(&str, Vec<String>)> = groups.iter().map(|c| (c.g(1), words(c.g(2)))).collect();
    let lack: Vec<String> = FEATURE_ALIASES
        .iter()
        .flat_map(|(key, server)| match page.iter().find(|(k, _)| k == key) {
            None => vec![format!("{key} が画面に無い")],
            Some((_, names)) => names.iter().filter(|n| !server.contains(&n.as_str())).map(|n| format!("{key}: {n}")).collect(),
        })
        .collect();
    t.none("画面の列の別名は、サーバーの別名の表に全部在る", &lack, 5);
}
