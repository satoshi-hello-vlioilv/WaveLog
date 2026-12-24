//! アプリの更新（§9.555）——共有に版を残し、配る版を決める。
//!
//! 利用者の指示「更新の仕組みを作りたいです。…バージョンごとのデータをこの場所に保存し、アップデートを行う機能を組み込みたいです」
//! （選んだ形: ①手元へ写して動かす ②ZIP を選んで置く ③配る版を指定→起動時に自動）。
//!
//! 一時の置き場で確かめる（本物の共有へは書かない・§9.504）。固定すること:
//!  1. ZIP から置くのは**`PAYLOAD`の項目だけ**——db・config・tests は入らない（各PCのデータを上書きしない）
//!  2. 危ない道（`..`）は入れない・アプリの物でない ZIP・欠かせない物の無い ZIP・**同じ版の置き直し**は断る
//!  3. 目録（manifest.json）の大きさと sha256 は置いた中身と合う（窓がこれで写した物を確かめる）
//!  4. 配る版は**置いてある版だけ**・前の版を控える（戻すのは選び直すだけ）
//!  5. 置く側（core の app_update.rs）と窓（update.rs・install.rs）が同じ定義を読む（字の写しを持たない）
//!  6. 置く・配るのは開発者・メンテナンス者だけ
//!  7. 置いている間の進み具合（§9.556）: 確かめる→写す n/N（量）→仕上げ を順に言う・途中で終わった書きかけは**1時間より古い物だけ**片付ける
//!  8. 置き場を変える（§9.557）: この PC の local.json → 共有の設定（パス設定マスタ）→ 入れた元 → 既定 の順。共有の設定は窓の読む控え
//!     （config/update.json）へ**変わったときだけ**写す。窓も同じ順・同じ控えの名を読む
//!  9. 新しい PC へ渡すもの（§9.559）・初回起動でマスタを掴む（§9.568） ・ 10. 版をそろえてから業務を始める（§9.812）
//!  11. 版を消す（§9.584）: **配っている版は消せない**
//!  12. 推奨の更新の札（§9.609）: 置いてある版だけに付く・一言は短く切る・一覧に載る・外せる・版を消すと札も消える。知らせ（`notice_of()`）は
//!      配る版に札があり、この PC が違う版のときだけ・開発の作業ツリーでは出さない
//!  13. 前の版の窓のための Python 2つが無い ZIP も置ける（§9.832）
//!
//! 同時に2本は置かない・消している間に配る版に選ばれた・中身を消し切れなかった、は Rust の単体試験が見る。

use crate::kit::{files, read, root, Net, Temp};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use wavelog_core::app_update::{self as au, NOTE_MAX, PAYLOAD};
use wavelog_core::app_update_http::{dir_choice, reachable, remember, seed_values};
use wavelog_core::{paths, roles, xlsx};

/// GitHub の「Download ZIP」と同じ形（頭に`WaveLog-main/`）の小さな ZIP。`extra` は足す・差し替える物、`drop` は入れない物。
fn make_zip(version: &str, extra: &[(&str, &str)], drop: &[&str]) -> Vec<u8> {
    let ver = format!("# x\nAPP_VERSION='{version}'\n");
    let mut all: Vec<(&str, &str)> = vec![
        ("backend/changelog_data.py", &ver),
        ("backend/a.py", "print(1)\n"),
        ("backend/__pycache__/a.cpython-312.pyc", "junk"),
        ("static/js/core/base.js", "//\n"),
        ("templates/index.html", "<html></html>"),
        ("program/sidecar.py", "#\n"),
        ("program/WaveLog.exe", "MZexe"),
        ("program/WaveLog.build.json", r#"{"commit": "abcdef1234"}"#),
        ("Start.vbs", "' x"),
        ("README.md", "# r"),
        ("db/master.sqlite3", "DATA"),
        ("config/local.json", r#"{"x":1}"#),
        ("tests/test_x.py", "#"),
        ("docs/a.md", "#"),
    ];
    all.retain(|(p, _)| !drop.contains(p) && !extra.iter().any(|(q, _)| q == p));
    all.extend(extra);
    zip_of(&all, "WaveLog-main/")
}

fn zip_of(all: &[(&str, &str)], head: &str) -> Vec<u8> {
    let named: Vec<(String, Vec<u8>)> = all.iter().map(|(p, text)| (format!("{head}{p}"), text.as_bytes().to_vec())).collect();
    let parts: Vec<(&str, Vec<u8>)> = named.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
    xlsx::zip(&parts).expect("ZIP")
}

/// 一時の「共有の置き場」。
struct Base {
    dir: Temp,
}

impl Base {
    fn new() -> Base {
        Base { dir: Temp::new("appupdate") }
    }

    /// その版だけを置いた置き場。
    fn with(versions: &[&str]) -> Base {
        let b = Base::new();
        versions.iter().for_each(|v| assert!(b.put(&make_zip(v, &[], &[]))["ok"] == true, "{v} を置く"));
        b
    }

    fn at(&self) -> PathBuf {
        self.dir.at("share")
    }

    fn put(&self, data: &[u8]) -> Value {
        au::publish_zip(data, "WaveLog-main.zip", "tester", &self.at(), &mut |_| {})
    }

    /// 配る版にする（設定を何も持たない PC から）。
    fn release(&self, version: &str) -> Value {
        au::set_release(version, "tester", &Map::new(), &self.at())
    }

    /// いま配っている版。
    fn now(&self) -> String {
        au::release(&self.at()).map(|r| text(&r["version"])).unwrap_or_default()
    }

    /// 置いてある版の並び。
    fn versions(&self) -> Vec<String> {
        au::versions(&self.at()).iter().map(|v| text(&v["version"])).collect()
    }

    /// `versions` の中のフォルダの名前。
    fn folders(&self) -> Vec<String> {
        let all = std::fs::read_dir(self.at().join("versions")).into_iter().flatten().flatten();
        let mut out: Vec<String> = all.map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        out.sort();
        out
    }
}

/// config の中身だけを持つアプリの場所（その PC の設定・控え）。
fn app_with(files: &[(&str, Value)]) -> Temp {
    let dir = Temp::new("app");
    std::fs::create_dir(dir.at("config")).expect("config");
    files.iter().for_each(|(n, v)| std::fs::write(dir.at("config").join(n), v.to_string()).expect("設定"));
    dir
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

fn json_at(p: &Path) -> Value {
    std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
}

/// 断った（理由にその字が在る）。
fn refused(r: &Value, word: &str) -> bool {
    r["ok"] != true && text(&r["error"]).contains(word)
}

pub fn run(t: &mut Net) {
    let b = placing(t);
    refusing(t, &b);
    without_python(t);
    manifest(t, &b);
    releasing(t, &b);
    shared_words(t);
    progress(t);
    places(t);
    came_from_share(t);
    entry(t);
    first_master(t);
    order(t);
    deleting(t);
    recommending(t);
    notices(t);
}

/// 1. 置くのは PAYLOAD の項目だけ。→ 9.1.0 を置いた置き場
fn placing(t: &mut Net) -> Base {
    let b = Base::new();
    let out = b.put(&make_zip("9.1.0", &[("../evil.txt", "x"), ("backend/../../evil2.txt", "x")], &[]));
    let ok = out["ok"] == true && out["version"] == "9.1.0";
    t.rec("ZIP から版を置ける（頭の WaveLog-main/ を外す）", ok, out.to_string());
    let v = b.at().join("versions/9.1.0");
    let mut tops: Vec<String> =
        std::fs::read_dir(&v).expect("置いた版").map(|e| e.expect("1件").file_name().to_string_lossy().into_owned()).collect();
    tops.sort();
    let mut want: Vec<&str> = PAYLOAD.into_iter().chain(["manifest.json"]).collect();
    want.sort();
    t.rec("置いたのは PAYLOAD の項目と目録だけ（db・config・tests・docs は入らない）", tops == want, format!("{tops:?}"));
    let none = ["db", "config", "Start.vbs"].iter().all(|k| !PAYLOAD.contains(k));
    t.rec("PAYLOAD に db・config・Start.vbs は無い（各PCのデータを上書きしない・§9.559）", none, format!("{PAYLOAD:?}"));
    let all = files(&b.dir.at(""));
    let named = |w: &str| all.iter().any(|p| p.to_string_lossy().contains(w));
    t.rec("__pycache__ は入れない（版ごとに作り直せる物）", !named("__pycache__"), "");
    t.rec("危ない道（..）は置き場の外へ書かない", !named("evil"), "");
    // 版に入れる道の欠片は窓（update::plain_name）と同じ決まり（§9.629）。入れた物を各 PC が断ると、版ごと配れなくなる
    let odd = [".DS_Store", "backend/.x.py", "backend/a\\b.py", "backend/c:x", "backend/./a.py", "backend//a.py", "backend/../x"];
    let bad: Vec<&str> = odd.into_iter().filter(|p| au::payload_name(p)).collect();
    t.rec("版に入れない道（.で始まる・\\・:・空の欠片・..）", bad.is_empty(), format!("{bad:?}"));
    let ok = ["backend/a.py", "README.md", "static/js/core/base.js"].iter().all(|p| au::payload_name(p));
    t.rec("ふつうの道は入れる", ok, "");
    b
}

/// 2. 断るもの
fn refusing(t: &mut Net, b: &Base) {
    let r = b.put(&make_zip("9.1.0", &[], &[]));
    t.rec("同じ版はもう一度置けない（置いた PC と中身が食い違う）", refused(&r, "もう置いて"), r["error"].to_string());
    let r = b.put(b"not a zip");
    t.rec("ZIP でない物は理由を言って断る", refused(&r, "ZIP"), r["error"].to_string());
    let r = b.put(&zip_of(&[("other/readme.txt", "x")], ""));
    t.rec("アプリの物でない ZIP は断る", refused(&r, "changelog.json"), r["error"].to_string());
    let r = b.put(&make_zip("9.2.0", &[], &["program/WaveLog.exe"]));
    t.rec("欠かせない物（exe）が無い ZIP は断る", refused(&r, "WaveLog.exe"), r["error"].to_string());
    let r = b.put(&make_zip("9.2.0", &[], &["templates/index.html"]));
    t.rec("窓がアプリの印に見るファイルの無い ZIP は断る（置いても各 PC で開けない）", refused(&r, "templates/index.html"), r["error"].to_string());
    let r = b.put(&make_zip("../9", &[], &[]));
    t.rec("版の字が道に使えない物は断る", refused(&r, ""), r["error"].to_string());
    t.rec("断ったあとに書きかけのフォルダを残さない", b.folders() == ["9.1.0"], format!("{:?}", b.folders()));
}

/// 13. 前の版の窓のための Python 2つが無い ZIP も置ける（§9.832）。版は更新履歴の先頭から読む
fn without_python(t: &mut Net) {
    let gone = ["backend/changelog_data.py", "program/sidecar.py"];
    let log = |v: &str| format!(r#"[{{"version":"{v}","notes":[]}},{{"version":"9.0.0","notes":[]}}]"#);
    let b = Base::new();
    let r = b.put(&make_zip("", &[("backend/changelog.json", &log("9.3.0"))], &gone));
    t.rec("2つの Python が無くても置ける", r["ok"] == true && r["version"] == "9.3.0", r.to_string());
    let r = b.put(&make_zip("9.4.0", &[("backend/changelog.json", &log("9.9.9"))], &[]));
    t.rec("1行のファイルが在る版（前の版へ戻すとき）は、その字を版と読む", r["version"] == "9.4.0", r.to_string());
    let r = b.put(&make_zip("", &[("backend/changelog.json", &log("../9"))], &gone));
    t.rec("版の字が道に使えない物は、更新履歴から読んでも断る", refused(&r, "changelog.json"), r["error"].to_string());
    t.rec("置いたのは2つだけ", b.folders() == ["9.3.0", "9.4.0"], format!("{:?}", b.folders()));
}

/// 3. 目録は中身と合う
fn manifest(t: &mut Net, b: &Base) {
    let dir = b.at().join("versions/9.1.0");
    let man = json_at(&dir.join("manifest.json"));
    let list = man["files"].as_array().cloned().unwrap_or_default();
    let differs = |f: &&Value| {
        let body = std::fs::read(dir.join(text(&f["path"]))).expect("置いた物");
        f["size"] != body.len() || f["sha256"] != format!("{:x}", Sha256::digest(&body))
    };
    let bad: Vec<String> = list.iter().filter(differs).map(|f| text(&f["path"])).collect();
    let ok = list.len() + 1 == files(&dir).len() && bad.is_empty();
    t.rec("目録の大きさと sha256 が置いた中身と合う（全部載っている）", ok, format!("{}件 {bad:?}", list.len()));
    let got = ["placedBy", "source", "commit"].map(|k| text(&man[k]));
    let ok = man["payload"] == json!(PAYLOAD) && got == ["tester", "WaveLog-main.zip", "abcdef1234"];
    t.rec("目録は入れ替える項目・置いた人・元の ZIP・コミットを持つ", ok, format!("{got:?}"));
}

/// 4. 配る版
fn releasing(t: &mut Net, b: &Base) {
    t.rec("配る版を決める前は「決めていない」", au::release(&b.at()).is_none(), "");
    let r = b.release("9.9.9");
    t.rec("置いていない版は配れない", refused(&r, "置き場にありません"), r["error"].to_string());
    let r = b.release("9.1.0");
    t.rec("置いた版を配る版にできる", r["ok"] == true && b.now() == "9.1.0", r.to_string());
    b.put(&make_zip("9.10.0", &[], &[]));
    b.release("9.10.0");
    let prev = au::release(&b.at()).map(|r| text(&r["previous"])).unwrap_or_default();
    t.rec("前に配った版を控える（戻すときの手がかり）", prev == "9.1.0", &prev);
    t.rec("版は数として新しい順（9.10.0 > 9.1.0）", b.versions() == ["9.10.0", "9.1.0"], format!("{:?}", b.versions()));
    let r = b.release("9.1.0");
    t.rec("前の版へ戻すのは選び直すだけ", r["ok"] == true && b.now() == "9.1.0", r.to_string());
}

/// 5・6. 置く側と窓は同じ定義を読む（§9.800。前は字の写しを突き合わせていた）・権限
fn shared_words(t: &mut Net) {
    let (rs, ins) = (read("desktop/src/update.rs"), read("desktop/src/install.rs"));
    let want = r"\\nlmsrvngy03\工場内共有\検査データ\Apps\WaveLog";
    t.rec("既定の置き場は利用者の指定した共有", au::DEFAULT_DIR == want, au::DEFAULT_DIR);
    let one = rs.contains("pub use wavelog_core::app_update::{safe_version, CONFIG_KEY, DEFAULT_DIR, MIRROR};")
        && rs.contains("use wavelog_core::app_update::plain_name;")
        && !rs.contains("const DEFAULT_DIR")
        && ins.contains("pub use wavelog_core::app_update::ENTRY_EXE as ENTRY;")
        && ins.contains("SEED_FILE as SEED, SEED_KEYS");
    t.rec("窓は置き場の既定・鍵・控えの名・版の字・道の決まりの写しを持たない", one, "");
    let only = rs.contains("man[\"payload\"]") && rs.contains("const KEEP: [&str; 2] = [\"db\", \"config\"];") && rs.contains("eq_ignore_ascii_case");
    t.rec("窓は目録の項目だけを入れ替え、db・config を項目として受けない（大文字の DB・Config も・§9.629）", only, "");
    // 届かない置き場では待たせない（窓は3秒・こちらも同じ長さで打ち切る）
    let dir = Temp::new("reach");
    let probe = dir.at("x");
    let why = |p: &Path| reachable(p, Duration::from_secs(1)).err().unwrap_or_default();
    t.rec("届く置き場は届くと言う（まだ無くても親に届けば届く）", why(&probe).is_empty(), why(&probe));
    let deep = why(&probe.join("y/z"));
    t.rec("親も無ければ届かないと言う", deep.contains("見つかりません"), deep);
    t.rec("届くかを見るだけで置き場を作らない（Windows 以外では UNC の字がフォルダ名になる・§9.557）", !probe.exists(), "");
    let can = ["開発者", "メンテナンス者", "一般ユーザー", "設備作業者"].map(|r| roles::role_can(&json!(r), "app:release", &Value::Null));
    t.rec("置く・配るのは開発者・メンテナンス者だけ", can == [true, true, false, false], format!("{can:?}"));
}

/// 7. 置いている間の進み具合・書きかけの片付け（§9.556）
fn progress(t: &mut Net) {
    let b = Base::new();
    let mut ticks = Vec::new();
    let out = au::publish_zip(&make_zip("9.3.0", &[], &[]), "p.zip", "tester", &b.at(), &mut |v| ticks.push(v));
    let mut stages: Vec<String> = ticks.iter().map(|v| text(&v["stage"])).collect();
    stages.dedup();
    let ok = out["ok"] == true && stages == ["check", "copy", "finish"];
    t.rec("進み具合は 確かめる→写す→仕上げ の順に言う", ok, format!("{stages:?}"));
    let done = |v: &&Value| v["stage"] == "copy" && v["done"].as_i64().is_some_and(|n| n > 0);
    let copies: Vec<&Value> = ticks.iter().filter(done).collect();
    let steps: Vec<i64> = copies.iter().filter_map(|c| c["done"].as_i64()).collect();
    let last = copies.last().map(|v| (*v).clone()).unwrap_or(Value::Null);
    let whole = last["done"] == last["total"] && last["done"] == out["files"] && last["bytes"] == last["totalBytes"] && last["bytes"] == out["bytes"];
    let ok = !steps.is_empty() && whole && steps == (1..=steps.len() as i64).collect::<Vec<_>>();
    t.rec("写す段は1ファイルごとに n/N と量を言い、最後は全部", ok, last.to_string());
    let [old, new] = [".8.0.0.111.tmp", ".8.0.1.222.tmp"].map(|n| b.at().join("versions").join(n));
    [&old, &new].iter().for_each(|d| std::fs::create_dir_all(d.join("backend")).expect("書きかけ"));
    let past = SystemTime::now() - Duration::from_secs(2 * 3600);
    std::fs::File::open(&old).and_then(|f| f.set_modified(past)).expect("2時間前の書きかけ");
    let gone = au::sweep_partial(&b.at(), au::STALE);
    let ok = gone == 1 && !old.exists() && new.exists();
    t.rec("途中で終わった書きかけは片付ける（古い物だけ・いま置いている物は残す）", ok, format!("{:?}", b.folders()));
    t.rec("書きかけは配る版の候補に数えない", b.versions() == ["9.3.0"], format!("{:?}", b.versions()));
}

/// 置き場の答え（置き場, 出どころ）。
fn choice(app: &Temp, shared: &str) -> (String, &'static str) {
    let (dir, from) = dir_choice(&app.at(""), shared);
    (dir.to_string_lossy().into_owned(), from)
}

const SHARED: &str = r"\\srv\Apps2\WaveLog";

/// 8. 置き場を変える（§9.557）
fn places(t: &mut Net) {
    let own = app_with(&[("local.json", json!({"update_dir": r"D:\local\share"}))]);
    let pc = app_with(&[]);
    let got = [choice(&pc, ""), choice(&pc, SHARED), choice(&own, SHARED)];
    let want = [(au::DEFAULT_DIR, "default"), (SHARED, "shared"), (r"D:\local\share", "local")].map(|(d, f)| (d.to_string(), f));
    t.rec("置き場の順は この PC の local.json → 共有の設定 → 既定", got == want, format!("{got:?}"));
    let root = pc.at("");
    let wrote = [SHARED, SHARED, ""].map(|v| remember(&root, v));
    let now = json_at(&pc.at("config/update.json"));
    let ok = wrote == [true, false, true] && now == json!({"update_dir": ""});
    t.rec("共有の設定を窓の控えへ写す（変わったときだけ書く・空に戻せば空）", ok, format!("{wrote:?} {now}"));
    let none = app_with(&[]);
    let ok = !remember(&none.at(""), "") && !none.at("config/update.json").exists();
    t.rec("覚えることが無ければ控えを作らない（窓は既定を読む）", ok, "");
    t.rec("窓は同じ順で読む（local.json → 控え → 既定）", read("desktop/src/update.rs").contains("[\"local.json\", MIRROR]"), "");
    let texts = |f: &str| {
        let s = read(&format!("desktop/core/src/path_config_{f}.rs"));
        s.split_once("const TEXTS").and_then(|(_, r)| r.split_once("];")).map(|(l, _)| l.to_string()).unwrap_or_default()
    };
    let both = ["write", "read"].iter().all(|f| texts(f).contains("\"update_dir\""));
    t.rec("置き場は共通設定の保存に載る（書く鍵・画面へ返す鍵）", both, "");
    let stray: Vec<String> = [root_dir(""), root_dir("tests")]
        .iter()
        .flat_map(|d| std::fs::read_dir(d).expect("作業フォルダ").flatten())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(r"\\"))
        .collect();
    t.rec("この網を回しても、UNC の字のフォルダが作業フォルダに生まれない", stray.is_empty(), format!("{stray:?}"));
}

fn root_dir(name: &str) -> PathBuf {
    root().join(name)
}

/// 共有の入口から入れた PC（§9.559）は、窓が「どこから来たか」を控えに書く（印 from=install）。共有の設定が空でもこれを消さない
/// ——消すと次の起動で既定の置き場を見に行き、配る版へそろわない（CI の4回目で見つけた・§9.561）。
fn came_from_share(t: &mut Net) {
    let from = json!({"update_dir": r"D:\share\WaveLog", "from": "install"});
    let pc = app_with(&[("update.json", from.clone())]);
    let file = pc.at("config/update.json");
    let (wrote, kept, at) = (remember(&pc.at(""), ""), json_at(&file), choice(&pc, ""));
    let ok = !wrote && kept == from && at == (r"D:\share\WaveLog".to_string(), "install");
    t.rec("入れた元の置き場は、共有の設定が空でも消さない（窓と同じ置き場を答える）", ok, format!("{at:?} {kept}"));
    let (wrote, over, at) = (remember(&pc.at(""), SHARED), json_at(&file), choice(&pc, SHARED));
    let ok = wrote && at.1 == "shared" && over == json!({"update_dir": SHARED});
    t.rec("共有の設定が決まれば、そちらが勝つ（入れた元の控えを上書きする）", ok, format!("{at:?} {over}"));
    let mark = read("desktop/src/install.rs").contains("ORIGIN_KEY: ORIGIN_INSTALL");
    t.rec("窓は入れた元の置き場に印（from=install）を付けて控える", mark, "");
}

/// 9. 新しい PC へ渡すもの（§9.559、利用者の指示「初回に配布する際に、ショットカット(アドレス)だけ渡す」）
fn entry(t: &mut Net) {
    let b = Base::new();
    for v in ["9.20.0", "9.21.0"] {
        b.put(&make_zip(v, &[("program/WaveLog.exe", &format!("MZ {v}"))], &[]));
    }
    let own = app_with(&[(
        "local.json",
        json!({"master_db_path": r"\\srv\Records\master.sqlite3", "master_share_mode": "auto", "db_dir": r"D:\mine", "records_db_path": r"D:\mine\r.sqlite3"}),
    )]);
    let (exe, seed) = (b.at().join(au::ENTRY_EXE), b.at().join("install.json"));
    let now = || std::fs::read_to_string(&exe).unwrap_or_default();
    let r = b.release("9.20.0");
    let ok = r["ok"] == true && now() == "MZ 9.20.0";
    t.rec("配る版を決めると、置き場の直下にその版の exe（配る入口）を置く", ok, now());
    let notes = |r: &Value, w: &str| r["notes"].as_array().is_some_and(|n| n.iter().any(|x| text(x).contains(w)));
    let ok = !seed.exists() && notes(&r, "master_db_path");
    t.rec("この PC が共有のマスタの置き場を持たないときは、渡す設定を書かずに理由を言う", ok, r["notes"].to_string());
    let r = au::set_release("9.21.0", "t", &seed_values(&own.at("")), &b.at());
    t.rec("配る版を選び直すと入口もその版になる", now() == "MZ 9.21.0", now());
    let gave = json!({"master_db_path": r"\\srv\Records\master.sqlite3", "master_share_mode": "auto"});
    let got = json_at(&seed);
    t.rec("渡す設定は共有のマスタの置き場だけ（db_dir・records_db_path はその PC の物）", got == gave, got.to_string());
    t.rec("置けたら注意は無い", r["notes"] == json!([]), r["notes"].to_string());
    let r = b.release("9.20.0");
    let ok = json_at(&seed) == gave && notes(&r, "前の控えのまま");
    t.rec("共有のマスタの置き場を持たない PC が配っても、前の控えを空で消さない（そう言う）", ok, r["notes"].to_string());
    let i = au::entry_info(&b.at());
    let ok = i["exists"] == true && i["path"] == json!(exe) && i["seed"] == gave;
    t.rec("画面へ渡す形: 入口のアドレスと渡す設定", ok, i.to_string());
}

/// 初回起動でマスタを掴む（§9.568、利用者の報告「初回起動時にマスタをつかみに行ってくれないので、まっさらな状態になってしまいます」）。
fn first_master(t: &mut Net) {
    let shared = r"\\nlmsrvngy03\工場内共有\検査データ\Masters\master.sqlite3";
    t.rec("既定の共有のマスタの置き場は利用者の指定どおり", paths::DEFAULT_MASTER_PATH == shared, paths::DEFAULT_MASTER_PATH);
    // local=その PC の local.json・seed=窓が写した install.json（無い＝共有から入れていない）
    let master = |local: Option<Value>, seed: Option<Value>| {
        let all: Vec<(&str, Value)> = [("local.json", local), ("install.json", seed)].into_iter().filter_map(|(n, v)| Some((n, v?))).collect();
        let (v, from) = paths::setting(&app_with(&all).at(""), "master_db_path");
        format!("{}|{}", v.unwrap_or_default(), from.word())
    };
    let gave = || Some(json!({"master_db_path": r"\\srv\m.sqlite3"}));
    let cases = [
        ("共有から入れた PC: 置き場から渡された値を使う", master(None, gave()), r"\\srv\m.sqlite3|seed".to_string()),
        ("配る人が渡す設定を置き忘れても、既定の共有の置き場を使う（まっさらで始めない）", master(None, Some(json!({}))), format!("{shared}|default")),
        (
            "local.json があってもマスタの置き場が無ければ、渡された値を使う（前は local.json が在ると写さなかった）",
            master(Some(json!({"db_dir": "C:\\x"})), gave()),
            r"\\srv\m.sqlite3|seed".into(),
        ),
        ("その PC で決めた置き場が先", master(Some(json!({"master_db_path": "D:\\own.sqlite3"})), gave()), r"D:\own.sqlite3|local".into()),
        ("共有から入れていない（開発・網）PC は既定へ倒さない（手元の db のまま）", master(None, None), "|".into()),
    ];
    for (name, got, want) in cases {
        t.rec(name, got == want, got);
    }
    let app = app_with(&[("install.json", json!({"master_share_mode": "on"}))]);
    let got = paths::setting(&app.at(""), "master_share_mode");
    t.rec("書込サイクルも渡された値を読む", got == (Some("on".into()), paths::Source::Seed), format!("{got:?}"));
    let ins = read("desktop/src/install.rs");
    let body = ins.split("#[cfg(test)]").next().unwrap_or("");
    t.rec("窓は local.json を書かない（渡す設定は config/install.json へ写す）", !body.contains("join(\"local.json\")"), "");
    let ok = read("desktop/src/update.rs").contains("install::mirror_seed(") && ins.contains("mirror_seed(&app.join(\"config\"), from)");
    t.rec("置き場に届いた起動のたびに写し直す（update::peek）・共有の入口からは起動の前に写す", ok, "");
}

/// 10. 版をそろえてから業務を始める（§9.812。業務が掴むファイルを入れ替えない）
fn order(t: &mut Net) {
    let main = read("desktop/src/main.rs");
    let start = main.split_once("fn start(").map_or("", |(_, r)| r);
    let steps = ["settle_update(", "launch::refresh_entry(", "wavelog_core::env::init(", "wavelog_core::start"].map(|w| start.find(w));
    let ok = steps.iter().all(Option::is_some) && steps.is_sorted();
    t.rec("版をそろえ → 入口をそろえ → 業務を始める（この順）", ok, format!("{steps:?}"));
    t.rec("窓を閉じたら片付けを1回通す（書込役・編集セッション・在席）", main.contains("wavelog_core::life::end("), "");
    let upd = read("desktop/src/update.rs");
    let ok = ["peek", "apply", "check_and_apply"].iter().all(|f| upd.contains(&format!("pub fn {f}(")));
    t.rec("更新は「読むだけ」と「入れ替える」に分かれ、続けて呼ぶ口も残る", ok, "");
}

/// 11. 版を消す（§9.584、利用者の指示「版を消すこともできるように」）
fn deleting(t: &mut Net) {
    let b = Base::with(&["9.20.0", "9.21.0", "9.22.0"]);
    b.release("9.21.0");
    b.release("9.22.0"); // 配る版 9.22.0・前に配った版 9.21.0
    let drop = |v: &str| au::delete_version(v, &b.at());
    let r = drop("9.22.0");
    let there = b.at().join("versions/9.22.0/manifest.json").is_file();
    let ok = refused(&r, "配っている版") && refused(&r, "この版を配る") && there;
    t.rec("配っている版は消せない（全 PC の更新が止まる）・次の一手を言う", ok, r.to_string());
    let r = drop("9.21.0");
    let some = |k: &str| r[k].as_i64().is_some_and(|n| n > 0);
    let ok = r["ok"] == true && some("files") && some("bytes") && r["notes"] == json!([]);
    t.rec("前に配った版は消せる（消した量を返す）", ok, r.to_string());
    let ok = b.versions() == ["9.22.0", "9.20.0"] && b.folders() == ["9.20.0", "9.22.0"];
    t.rec("消した版は置き場からも一覧からも無くなる・消しかけも残さない", ok, format!("{:?}", b.folders()));
    t.rec("配る版（release.json）は消しても変わらない", b.now() == "9.22.0", b.now());
    let r = drop("9.21.0");
    t.rec("無い版は理由を言って断る", refused(&r, "置き場にありません"), r.to_string());
    let r = drop("../share");
    t.rec("置いてある版でない字（道）は断り、置き場の外を消さない", refused(&r, "") && b.at().is_dir(), r.to_string());
    let r = b.release("9.21.0");
    t.rec("消した版は配れない（もう置いていない）", refused(&r, ""), r.to_string());
}

fn mark(b: &Base, version: &str, on: bool, note: &str) -> Value {
    au::set_recommend(version, on, note, "tester", &b.at())
}

/// 12. 推奨の更新の札（§9.609）
fn recommending(t: &mut Net) {
    let b = Base::with(&["9.30.0", "9.31.0"]);
    b.release("9.31.0");
    let marks = || au::versions(&b.at()).iter().map(|v| v["recommend"].clone()).collect::<Vec<_>>();
    t.rec("札が無い置き場では、どの版にも札が無い", marks() == [Value::Null, Value::Null], "");
    let r = mark(&b, "9.99.0", true, "x");
    t.rec("置いていない版には札を付けられない", refused(&r, "置き場にありません"), r.to_string());
    let r = mark(&b, "9.31.0", true, &format!("公差の図の\nずれを直しました{}", "あ".repeat(200)));
    let got = marks()[0].clone();
    let ok = r["ok"] == true && got["setBy"] == "tester" && !text(&got["setAt"]).is_empty() && marks()[1].is_null();
    t.rec("札を付けると一覧に載る（一言・付けた日時・人）", ok, got.to_string());
    let note = text(&got["note"]);
    let ok = !note.contains('\n') && note.chars().count() == NOTE_MAX;
    t.rec("一言は改行を空白にし、決めた字数で切る", ok, note.chars().count().to_string());
    let apart = json_at(&b.at().join(au::RELEASE)).get("recommend").is_none() && b.at().join(au::RECOMMEND).is_file();
    t.rec("札は配る版を決める release.json とは別のファイル（窓の読む物を変えない）", apart, "");
    let r = mark(&b, "9.31.0", false, "");
    let none = |b: &Base| au::recommendations(&b.at()).is_empty();
    t.rec("札を外すと一覧から消える", r["ok"] == true && none(&b), r.to_string());
    mark(&b, "9.30.0", true, "前の版");
    let before = !none(&b);
    let r = au::delete_version("9.30.0", &b.at());
    t.rec("版を消すと、その版の札も消える", before && r["ok"] == true && none(&b), r.to_string());
    std::fs::write(b.at().join(au::RECOMMEND), "{壊れた").expect("札のファイル");
    let ok = none(&b) && b.versions() == ["9.31.0"];
    t.rec("札のファイルが壊れていても一覧は開く（札が無いとして読む）", ok, "");
}

/// 12. 知らせ（`notice_of()`）
fn notices(t: &mut Net) {
    let marks = json!({"9.31.0": {"note": "公差の図", "setBy": "t", "setAt": "2026-10-19T10:00:00"}}).as_object().cloned().expect("札");
    let says = |rel: Option<&str>, mine: &str, dev: bool| {
        let rel = rel.map(|v| json!({"version": v}));
        au::notice_of(rel.as_ref(), &marks, mine, dev).unwrap_or(Value::Null)
    };
    let n = says(Some("9.31.0"), "9.30.0", false);
    let ok = n["release"] == "9.31.0" && n["mine"] == "9.30.0" && n["note"] == "公差の図" && n["direction"] == "up";
    t.rec("配る版に札があり、この PC が古い版なら知らせる（版・この PC・一言・向き）", ok, n.to_string());
    t.rec("この PC が配る版と同じなら知らせない", says(Some("9.31.0"), "9.31.0", false).is_null(), "");
    t.rec("開発の作業ツリーでは知らせない（開き直してもそろわない）", says(Some("9.31.0"), "9.30.0", true).is_null(), "");
    t.rec("札が無い版を配っているなら知らせない", says(Some("9.30.0"), "9.29.0", false).is_null(), "");
    let down = says(Some("9.31.0"), "9.32.0", false)["direction"] == "down";
    t.rec("配る版を前の版へ戻した推奨なら、向きは down", down, "");
    t.rec("配る版が決まっていなければ知らせない", says(None, "9.30.0", false).is_null(), "");
}
