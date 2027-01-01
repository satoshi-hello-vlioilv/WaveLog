//! 置き場を1箇所で答える／`config/local.json` を画面から直す（§9.267・§9.805）。
//!
//! 置き場の設定は**2つの保存先**に分かれている——`local.json`（マスタDB 自身の置き場を決める4つ）とパス設定マスタ（それ以外）。
//! 利用者には同じ「置き場の設定」なのに、前者は画面に一切出ていなかった（「local.jsonの扱いがわからない」）。純粋な判定は試験表
//! （`storage_calc`）が見るので、ここは1台ぶんのアプリに聞いて本物の `local.json` を書かせる。固定すること:
//! 置き場は1つの答え／保存値と「効いている値」を混ぜない（§9.250 ⑩）／`local.json` は4つの鍵だけ・相対パスは断る・空文字は鍵ごと
//! 消す・送っていない鍵は触らない・書く前に控える・読めなかったことを黙らない（§9.271）／作るのは下見 → apply の2段／置き場は
//! フォルダでも環境変数でも書ける／共通設定で保存した値が全部読み出せる（§9.258）。

use crate::app::App;
use crate::kit::{head, rx, tree, Net, Src, Temp};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::path::Path;
use wavelog_core::paths::resolve_db_file;

struct Pc(App);

impl Pc {
    fn layout(&mut self) -> Value {
        self.0.get("/api/storage-layout")
    }

    fn item(&mut self, key: &str) -> Value {
        find(&self.layout()["items"], key)
    }

    /// `local.json` を書き換える口。
    fn local(&mut self, values: Value) -> (i64, Value) {
        self.0.post("/api/storage-layout/local-config", values)
    }

    /// 置き場を用意する口（`apply` が偽なら下見だけ）→ 計画。断られたら理由の字。
    fn prepare(&mut self, path: &str, mode: &str, apply: bool) -> Result<Value, String> {
        let (code, x) = self.0.post("/api/storage-layout/prepare", json!({"path": path, "mode": mode, "apply": apply}));
        if code == 200 { Ok(x["plan"].clone()) } else { Err(format!("{code} {}", x["error"].as_str().unwrap_or(""))) }
    }

    fn master(&mut self) -> Value {
        self.0.get("/api/path-config-master")
    }
}

fn find(items: &Value, key: &str) -> Value {
    items.as_array().into_iter().flatten().find(|x| x["key"] == key).cloned().unwrap_or(Value::Null)
}

fn text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn read_json(p: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).unwrap_or_default()).unwrap_or(Value::Null)
}

/// 置き場は1つの答え（判定を画面へ写さない）。
fn one_answer(t: &mut Net, a: &mut Pc) {
    let l = a.layout();
    let items = l["items"].as_array().expect("置き場");
    let missing: Vec<String> =
        ["master", "schedule", "recordsShare", "recordsLocal", "work"].iter().filter(|k| find(&l["items"], k).is_null()).map(|k| k.to_string()).collect();
    t.none("本体（マスタ・作業予定・測定データ）も作り直せるファイルも同じ答えに載る", &missing, 5);
    let odd = |key: &str, of: &[&str]| -> Vec<String> {
        items.iter().filter(|x| !of.contains(&x[key].as_str().unwrap_or("無い"))).map(|x| format!("{} {}", x["key"], x[key])).collect()
    };
    t.none("群は3つ（この端末の中／みんなで使う／読むだけ）", &odd("group", &["terminal", "share", "read"]), 5);
    t.none("置き場の種類は文字で返る（画面で判定しない）", &odd("kind", &["network", "cloud", "local", ""]), 5);
    let keys: Vec<&Value> = l["localConfig"].as_array().expect("local.json").iter().map(|f| &f["key"]).collect();
    t.rec("local.json の4つも同じ答えに載る", keys == ["db_dir", "master_db_path", "records_db_path", "master_share_mode"], format!("{keys:?}"));
    let from = ["master", "recordsLocal", "schedule"].iter().all(|k| find(&l["items"], k)["from"].as_str().is_some_and(|s| !s.is_empty()));
    t.rec("優先順位はサーバーが言う（出どころが名前で入る）", from, "");
    t.rec("直せないものは直せないと返る（作り直せるファイル）", find(&l["items"], "work")["editable"] == false, "");
    let m = find(&l["items"], "master");
    let real = text(&a.0.at("db/master.sqlite3"));
    t.rec("保存していない置き場の saved は空（効いている値を入れない）", m["saved"] == "" && m["path"] == *real, m["path"].to_string());
}

/// `local.json` が受ける鍵と値・控え。
fn local_json(t: &mut Net, a: &mut Pc) {
    let lc = a.0.at("config/local.json");
    for (name, body, word) in [
        ("知らない鍵は書かない", json!({"sikalot_source": "local"}), ""),
        ("相対パスは断る", json!({"db_dir": "rel/ative"}), "絶対パス"),
        ("選択肢に無い値は断る", json!({"master_share_mode": "yes"}), "master_share_mode"),
        ("中身が空の変数は断る（理由を言い分ける）", json!({"db_dir": "%WL_NO_SUCH_VAR%\\x"}), "環境変数"),
    ] {
        let (code, x) = a.local(body);
        let why = x["error"].as_str().unwrap_or("");
        t.rec(name, code == 400 && why.contains(word) && !lc.exists(), why);
    }
    let active = |a: &mut Pc| [a.item("master")["active"].clone(), a.item("recordsLocal")["active"].clone()];
    let before = active(a);
    let want = json!({"db_dir": "C:\\WaveLogData", "master_share_mode": "on"});
    let (code, x) = a.local(want.clone());
    let kept = code == 200 && x["values"] == want && read_json(&lc) == want;
    t.rec("書いた値がそのまま入り、ファイルからも読み返せる（Windowsの綴りは絶対パスと読む）", kept, x["values"].to_string());
    t.rec("効くのは次の起動からだと言う", x["restartRequired"] == true && x["path"] == *text(&lc), "");
    t.rec("保存しても「いま効いている値」は変わらない（決まるのは起動のとき）", active(a) == before, "");
    let (_, x) = a.local(json!({"records_db_path": "D:\\r.sqlite3"}));
    let all = json!({"db_dir": "C:\\WaveLogData", "master_share_mode": "on", "records_db_path": "D:\\r.sqlite3"});
    t.rec("送っていない鍵は触らない（§9.212 ②）", x["values"] == all, x["values"].to_string());
    let (_, x) = a.local(json!({"db_dir": ""}));
    t.rec("空文字は「既定へ戻す」＝鍵ごと消える", x["values"].get("db_dir").is_none(), x["values"].to_string());
    let backup = read_json(Path::new(x["backup"].as_str().unwrap_or("")));
    t.rec("書く前に控える（戻せる道を残す）", backup.get("db_dir").is_some(), x["backup"].to_string());
    // 展開して保存すると端末ごとに違う字になり、同じ local.json を全端末へ配れない
    let (_, x) = a.local(json!({"db_dir": "%WL_TEST_ROOT%\\WaveLog"}));
    t.rec("保存するのは書いたまま（同じlocal.jsonを全端末へ配れる）", x["values"]["db_dir"] == "%WL_TEST_ROOT%\\WaveLog", "");
}

/// 作るのは下見 → apply の2段。
fn prepare(t: &mut Net, a: &mut Pc, dir: &Temp) {
    let deep = dir.at("a/b/c");
    let plan = a.prepare(&text(&deep), "dir", false).expect("下見");
    let want = json!([text(&dir.at("a")), text(&dir.at("a/b")), text(&deep)]);
    t.rec("下見は「何を作るか」を上から順に返し、1つも作らない", plan["dirs"] == want && !dir.at("a").exists(), plan["dirs"].to_string());
    let done = a.prepare(&text(&deep), "dir", true).expect("作る");
    let empty = std::fs::read_dir(&deep).is_ok_and(|mut d| d.next().is_none());
    t.rec("applyで作り、書けるかまで見る（試しの跡は残さない）", done["done"] == true && done["writable"] == true && empty, done.to_string());
    let again = a.prepare(&text(&deep), "dir", false).expect("下見");
    t.rec("作ったあとの下見は「もうあります」", again["already"] == true, "");
    // 開けたことで終わらせない——開くのは遅延なので、0バイトのファイルでも失敗しない
    let db = dir.at("x/records.sqlite3");
    a.prepare(&text(&db), "file", true).expect("作る");
    let real = Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY).and_then(|c| c.query_row("PRAGMA schema_version", [], |r| r.get::<_, i64>(0)));
    let size = db.metadata().map_or(0, |m| m.len());
    t.rec(".sqlite3 は空のDBとして作る（0バイトのファイルは読めない）", real.is_ok() && size > 0, format!("{size}バイト"));
    let no = a.prepare("", "dir", false).unwrap_err();
    t.rec("置き場が空なら断る", no.starts_with("400"), no);
    let plan = a.prepare("%WL_TEST_ROOT%/WaveLog/master.sqlite3", "file", false).expect("下見");
    let at = dir.at("expand/WaveLog/master.sqlite3");
    t.rec("「無いので作る」も環境変数を展開してから答える", plan["path"] == *text(&at) && !dir.at("expand").exists(), plan["path"].to_string());
    let no = a.prepare("%WL_NOT_DEFINED_VAR%/x", "dir", false).unwrap_err();
    t.rec("未定義の変数は理由を言い分ける", no.starts_with("400") && no.contains("空でした"), no);

    a.0.mode("schedule");
    let lc = a.0.at("config/local.json");
    let was = std::fs::read(&lc).expect("local.json");
    let shut = a.local(json!({"db_dir": "/other"})).0 == 403 && a.prepare(&text(&dir.at("nope")), "dir", true).is_err_and(|e| e.starts_with("403"));
    let same = std::fs::read(&lc).is_ok_and(|x| x == was) && !dir.at("nope").exists();
    t.rec("編集モードでなければ local.json も置き場も書かない", shut && same, "");
    a.0.mode("edit");
}

/// 読めなかったことを黙らない（§9.271）。「1つも書かれていない」のとまったく同じ結果になり、どこにも何も出なかった（実機の報告）。
fn unreadable(t: &mut Net, a: &mut Pc, dir: &Temp) {
    let good = json!({"master_db_path": text(&dir.at("m"))}).to_string();
    // 「_説明」「置き場」の CP932（Windows のメモ帳が ANSI で保存した形）
    let mut ansi = b"{\"_\x90\xe0\x96\xbe\": \"\x92\x75\x82\xab\x8f\xea\", ".to_vec();
    ansi.extend_from_slice(&good.as_bytes()[1..]);
    let bom = [b"\xef\xbb\xbf".as_slice(), good.as_bytes()].concat();
    let cases = [("ふつうのUTF-8", good.clone().into_bytes(), true), ("BOM付き", bom, true), ("ANSI(CP932)", ansi, true), ("カンマの打ち過ぎ", b"{\"master_db_path\": \"x\",}".to_vec(), false)];
    for (name, bytes, ok) in cases {
        std::fs::write(a.0.at("config/local.json"), bytes).expect("local.json");
        let l = a.layout();
        let (why, saved) = (l["localConfigError"].as_str().unwrap_or("?").to_string(), find(&l["items"], "master")["saved"].clone());
        if ok {
            t.rec(&format!("{name}: 読める（理由は空）"), why.is_empty() && saved != "", format!("{why} {saved}"));
        } else {
            t.rec(&format!("{name}: 読めない理由が画面の答えに入る"), why.contains("local.json") && saved == "", head(&why, 100));
        }
    }
}

/// 置き場はフォルダでも環境変数でも書ける。
fn folders(t: &mut Net, a: &mut Pc, dir: &Temp) {
    a.local(json!({"db_dir": "", "records_db_path": "", "master_share_mode": "", "master_db_path": "%WL_TEST_ROOT%"}));
    let (m, l) = (a.item("master"), a.layout());
    let will = m["path"] == *text(&dir.at("expand/master.sqlite3")) && m["saved"] == "%WL_TEST_ROOT%";
    t.rec("「これから効く値」は、フォルダで書いても変数で書いてもファイルまで答える", will, m["path"].to_string());
    let f = find(&l["localConfig"], "master_db_path");
    t.rec("変数で書いてあるときは展開した姿も出す", f["value"] == "%WL_TEST_ROOT%" && f["expanded"] == *text(&dir.at("expand")), f["expanded"].to_string());
    unreadable(t, a, dir);

    let folder = "\\\\srv\\共有\\Records";
    let bad = ["master.sqlite3", "records.sqlite3", "schedule.sqlite3"].iter().filter(|n| !resolve_db_file(folder, n).is_some_and(|p| text(&p).ends_with(*n)));
    t.none("フォルダを書いたら、決まった名前を足す（マスタ・測定データ・作業予定）", &bad.map(|n| n.to_string()).collect::<Vec<_>>(), 3);
    let whole = resolve_db_file(&format!("{folder}\\master.sqlite3"), "master.sqlite3").map(|p| text(&p)).unwrap_or_default();
    t.rec("ファイル名まで書いてあればそのまま", whole.matches("master.sqlite3").count() == 1, whole);
    t.rec("空欄は「無い」（既定へ落とす）", resolve_db_file("", "master.sqlite3").is_none(), "");
    // 本体が実際にそこを開くことまで見る（§9.268）。起動のときに1回だけ決まるので、開き直して確かめる
    let placed = dir.at("folderstyle/master.sqlite3");
    std::fs::create_dir_all(dir.at("folderstyle")).expect("フォルダ");
    std::fs::copy(a.0.at("db/master.sqlite3"), &placed).expect("マスタ");
    std::fs::write(a.0.at("config/local.json"), json!({"master_db_path": dir.at("folderstyle"), "master_share_mode": "off"}).to_string()).expect("local.json");
    a.0.restart();
    a.0.mode("edit");
    let opened = a.item("master")["active"] == *text(&placed) && a.master()["master_path"] == *text(&placed);
    t.rec("フォルダで指定したら、その中の master.sqlite3 を本当に開く", opened, "");
}

/// 読めないまま始まったら、ログにも画面にも言う。読める控えは、読めない中身で消さない（§9.902）。
fn started_unreadable(t: &mut Net, a: &mut Pc) {
    let (lc, why) = (a.0.at("config/local.json"), |a: &mut Pc| a.0.get("/api/access-mode")["configError"].as_str().unwrap_or("?").to_string());
    t.rec("ふつうに始まったら、画面へ言うことは無い", why(a).is_empty(), why(a));
    a.local(json!({"db_dir": "C:\\Kept"})); // 控え（1つ前＝master_db_path を持つ中身）ができる
    let bak = a.0.at("config/local.json.bak");
    let good = std::fs::read(&bak).expect("控え");
    std::fs::write(&lc, "{\"master_db_path\": \"\\\\srv\\").expect("途中で切れた形");
    a.0.restart();
    a.0.mode("edit");
    let said = why(a);
    t.rec("読めないまま始まったら、理由を画面へ答える", said.contains("local.json"), head(&said, 80));
    t.rec("ログにも残る", a.0.log().contains("この PC の設定を読めないため、既定の置き場で動きます"), "");
    t.rec("前に保存した内容の控えの場所も言う", a.layout()["localConfigBackup"] == *text(&bak), "");
    let (code, x) = a.local(json!({"master_share_mode": "off"}));
    let apart = std::fs::read(&bak).is_ok_and(|b| b == good) && x["backup"].as_str().is_some_and(|b| b.ends_with(".broken"));
    t.rec("保存し直しても、読める控えはそのまま（読めない中身は別の名前へ）", code == 200 && apart, x["backup"].to_string());
    t.rec("直したら、開き直すまでは「既定で動いている」と言い続ける", !why(a).is_empty() && a.layout()["localConfigError"] == "", "");
    a.0.restart();
    a.0.mode("edit");
    t.rec("開き直すと、もう言わない", why(a).is_empty(), why(a));
}

/// 保存した設定は全部読み出せる（§9.258。保存はできるのに欄が空のまま、を作らない）。
fn round_trip(t: &mut Net, a: &mut Pc, dir: &Temp) {
    let place = text(&dir.at("rec"));
    let want = json!({
        "records_share_dir": place, "schedule_share_path": text(&dir.at("sched")), "db_mirror_update": "manual",
        "pc_name": "PC-新しい名前", "cleanup_keep_days": "9", "update_dir": "/srv/app",
    });
    let mut body = want.clone();
    body["user_id"] = json!("t");
    let (code, _) = a.0.post("/api/path-config-master", body);
    let pc = a.master();
    let lost: Vec<String> = want.as_object().expect("設定").iter().filter(|(k, v)| pc["values"][*k] != **v).map(|(k, _)| k.clone()).collect();
    t.none("保存した設定が全部、画面へ返る", &lost, 6);
    t.rec("PC 名は保存したらすぐ効く（再起動を待たせない）", code == 200 && pc["active"]["pc_name"] == "PC-新しい名前", "");
    let row = a.item("recordsShare");
    let apart = row["saved"] == *place && row["active"] == "" && pc["active"]["records_share_dir"] == "";
    t.rec("置き場は「保存した値」と「いま効いている値」を分けて言う（効くのは再起動のあと）", apart, row["active"].to_string());
    a.0.restart();
    t.rec("開き直すと、その置き場が効く", a.item("recordsShare")["active"] == *place, "");
}

/// 停電に耐える置き方は `atomic_io::put` の1か所（§9.901）。素の書込を残してよいのは、消えても取り直せる物だけ。
/// 停電そのものは起こせないので、道を通っているかを字で見る。
const RAW_WRITE_OK: [(&str, usize, &str); 15] = [
    ("core/src/app_shortcut.rs", 2, "既定の絵（作り直す）"),
    ("core/src/app_update.rs", 2, "版の中身（各 PC が sha256 で確かめる）"),
    ("core/src/atomic_io.rs", 1, "ここが置く1か所"),
    ("core/src/env.rs", 1, "書けるかの試し"),
    ("core/src/master_cycle.rs", 1, "錠（期限で切れる）"),
    ("core/src/mirror_copy.rs", 2, "元データの写しと台帳（写し直す）"),
    ("core/src/mirror_service.rs", 1, "写しの状態（次の周回で書く）"),
    ("core/src/presence_write.rs", 1, "在席（次の合図で書く）"),
    ("core/src/rne.rs", 2, "働き手への頼みと記録"),
    ("core/src/rne_extract.rs", 1, "抽出の進み具合"),
    ("core/src/schedule_cycle.rs", 1, "錠（期限で切れる）"),
    ("core/src/schedule_owner.rs", 1, "書込役の名乗り（次の合図で書く）"),
    ("core/src/schedule_sessions.rs", 1, "編集の名乗り（次の合図で書く）"),
    ("core/src/storage_layout.rs", 1, "書けるかの試し"),
    ("src/main.rs", 1, "自己診断の結果"),
];

/// (ファイル, 素の書込の数)。試験（ファイルの末尾の `mod tests`）は数えない。
fn raw_writes(files: &[Src]) -> Vec<(String, usize)> {
    let write = rx(r"\bfs::write\(|\bFile::create\(");
    let count = |s: &Src| s.text.lines().take_while(|l| !l.starts_with("#[cfg(test)]") && !l.starts_with("#[cfg(all(test")).filter(|l| !l.trim_start().starts_with("//")).map(|l| write.all(l).len()).sum();
    files.iter().map(|s| (s.rel.trim_start_matches("desktop/").to_owned(), count(s))).filter(|x| x.1 > 0).collect()
}

fn safe_writes(t: &mut Net) {
    let files: Vec<Src> = ["desktop/core/src", "desktop/src"].iter().flat_map(|d| tree(d, "rs")).collect();
    let allowed = |f: &str| RAW_WRITE_OK.iter().find(|x| x.0 == f).map_or(0, |x| x.1);
    let found = raw_writes(&files);
    let over: Vec<String> = found.iter().filter(|(f, n)| *n > allowed(f)).map(|(f, n)| format!("{f} {n}か所（許すのは {}）", allowed(f))).collect();
    t.none("作り直せないファイルを素の書込で置かない（`atomic_io::put`・§9.901）", &over, 10);
    let stale: Vec<String> = RAW_WRITE_OK.iter().filter(|x| !found.contains(&(x.0.to_owned(), x.1))).map(|x| format!("{}（{}）", x.0, x.2)).collect();
    t.none("素の書込を許す表が、いまの数と合っている", &stale, 10);
}

pub fn run(t: &mut Net) {
    safe_writes(t);
    let dir = Temp::new("storage");
    let mut a = Pc(App::with_env(dir.at("pc"), &[("pc_name", "PC-STORAGE")], &[("WL_TEST_ROOT", &text(&dir.at("expand")))]));
    a.0.mode("edit");
    one_answer(t, &mut a);
    local_json(t, &mut a);
    prepare(t, &mut a, &dir);
    folders(t, &mut a, &dir);
    started_unreadable(t, &mut a);
    round_trip(t, &mut a, &dir);
}
