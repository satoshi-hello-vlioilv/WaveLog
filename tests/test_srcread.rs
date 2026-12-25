//! 測定画面の材料は、データソースの写しから読む（§9.317・§9.809）。
//!
//! 利用者の報告（実機）: 「測定画面を開けません: [WinError 5] アクセスが拒否されました。」「競合を避けるため、そもそもローカル一次領域に
//! コピーしてから読んでいるはずです。いずれにしても編集モードでの測定作業に影響がないようにしてほしいです。」原因は、測定画面だけが
//! 共有の元のパスを直に開いていたことと、品質情報が読めないだけで画面ごと開けなくなっていたこと。固定すること: 写しから読む／品質が
//! 読めなくても測定は続く（理由とパスを返し、ログにも残る）／写しがまだ無くても測定画面は開く。
//!
//! 写しから読むことは、**写しの中身だけを書き換えて**見分ける（§9.268）。「読む先を答える関数」だけを見る網は、呼ぶ側がその答えを
//! 使っていなくても通る。品質データ分析が写しから読むことは `test_tablequery` が見る。

use crate::app::App;
use crate::kit::{head, until, Net, Temp};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const LOT: &str = "SRCREAD1";

fn seed(path: &Path, comment: &str) {
    std::fs::create_dir_all(path.parent().expect("共有")).expect("共有");
    let c = Connection::open(path).expect("品質データ");
    let table = "CREATE TABLE [品質情報] ([ロット番号] TEXT,[発生設備] TEXT,[登録日時] TEXT,[異常内容] TEXT,[コメント] TEXT,\
        [最終処置] TEXT,[保留設定日] TEXT,[保留解除] TEXT)";
    c.execute_batch(table).expect("品質の表");
    c.execute("INSERT INTO [品質情報] VALUES (?,'EQ','2026-09-03 10:00:00','キズ',?,'','','')", [LOT, comment]).expect("品質の行");
}

/// この端末の写しのうち、品質情報を持つ物（写す係が作った実物）。書いている最中の物は数えない。
fn copies(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for p in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()) {
        let has = |p: &Path| {
            let c = Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            c.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name='品質情報'", [], |r| r.get::<_, i64>(0))
        };
        if p.is_dir() {
            out.extend(copies(&p));
        } else if p.extension().is_some_and(|x| x == "sqlite3") && has(&p).is_ok_and(|n| n > 0) {
            out.push(p);
        }
    }
    out
}

fn comments(j: &Value) -> Vec<&str> {
    j["quality"].as_array().into_iter().flatten().filter_map(|q| q["コメント"].as_str()).collect()
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("srcread");
    let share = dir.at("share/SIKADEF.sqlite3");
    seed(&share, "共有を直接読んだ");
    let mut a = App::new(dir.at("a"), &[("sikalotdef_path", &share.to_string_lossy())]);
    let context = |a: &mut App, lot: &str| a.call("GET", &format!("/api/measurement/context?lot={lot}&equipment="), Value::Null);

    // 1. 写しから読む
    let mut got = Vec::new();
    until(|| {
        got = copies(&a.at("db"));
        !got.is_empty()
    });
    t.rec("前提: 写す係が品質データを写した", !got.is_empty(), format!("{}つ", got.len()));
    for p in &got {
        Connection::open(p).and_then(|c| c.execute("UPDATE [品質情報] SET [コメント]='写しから読んだ'", [])).expect("写しを書き換える");
    }
    let (code, j) = context(&mut a, LOT);
    t.rec("測定画面の材料は写しから読む（共有を直接開かない）", code == 200 && comments(&j) == ["写しから読んだ"], format!("{code} {:?}", comments(&j)));
    let mut keys: Vec<&String> = j["quality"][0].as_object().into_iter().flatten().map(|(k, _)| k).collect();
    keys.sort();
    let mut want = ["発生設備", "登録日時", "異常内容", "コメント", "最終処置", "保留設定日", "保留解除"];
    want.sort();
    t.rec("品質情報は決まった7項目で、無い値は空文字", keys == want.iter().collect::<Vec<_>>() && j["quality"][0]["最終処置"] == "", format!("{keys:?}"));
    let (code, j) = context(&mut a, "NONE");
    t.rec("当たらないロットは空（失敗にしない）", code == 200 && comments(&j).is_empty() && j["diagnostics"].get("quality_error").is_none(), "");

    // 1-2. 同じロット番号でも、鋳造番号の違うコイルの異常は出さない（§9.830）
    for p in &got {
        let more = "ALTER TABLE [品質情報] ADD COLUMN [鋳造番号] TEXT; UPDATE [品質情報] SET [鋳造番号]='C1';\
            INSERT INTO [品質情報] ([ロット番号],[鋳造番号],[コメント]) SELECT [ロット番号],'C2','別のコイル' FROM [品質情報];";
        Connection::open(p).and_then(|c| c.execute_batch(more)).expect("鋳造番号を足す");
    }
    let (_, j) = context(&mut a, &format!("{LOT}&casting=C1"));
    let other = &j["diagnostics"]["quality_other_casting"];
    t.rec("ロット番号と鋳造番号の両方が一致する行だけ出す", comments(&j) == ["写しから読んだ"] && *other == json!(1), format!("{:?} 除いた {other}", comments(&j)));
    let (_, j) = context(&mut a, LOT);
    t.rec("鋳造番号の分からないロットは、ロット番号だけで引く", comments(&j).len() == 2, format!("{:?}", comments(&j)));

    // 1-3. 品質情報の表・ロット番号の列が無いファイルは「0件」と言わない（§9.845）
    for (what, sql) in [("ロット番号の列", "ALTER TABLE [品質情報] RENAME COLUMN [ロット番号] TO [番号]"), ("表", "ALTER TABLE [品質情報] RENAME TO [別の表]")] {
        for p in &got {
            Connection::open(p).and_then(|c| c.execute_batch(sql)).expect("形を変える");
        }
        let (_, j) = context(&mut a, LOT);
        let d = &j["diagnostics"];
        let why = d["quality_error"].as_str().unwrap_or("");
        t.rec(&format!("品質情報の{what}が無ければ、理由を返す"), why.contains(what) && d.get("quality_other_casting").is_none(), head(why, 120));
    }

    // 2. 品質が読めなくても測定は続く（理由は返す）
    for p in &got {
        std::fs::write(p, "broken".repeat(2000)).expect("写しを壊す");
    }
    let (code, j) = context(&mut a, LOT);
    let why = j["diagnostics"]["quality_error"].as_str().unwrap_or("").to_string();
    t.rec("品質が読めなくても 200 で返る（測定を止めない）", code == 200 && comments(&j).is_empty(), code.to_string());
    let path = j["diagnostics"]["quality_path"].as_str().is_some_and(|p| !p.is_empty());
    t.rec("読めなかった理由とパスを返す（黙って0件にしない）", !why.is_empty() && path, head(&why, 120));
    t.rec("読めなかったことをログにも残す", a.log().contains("品質情報を読めませんでした"), "");
    let rest = j["max_strips"] == 40 && j["diagnostics"]["tables"].as_array().is_some_and(|v| !v.is_empty());
    let types = j["burr_types"].as_array().is_some_and(|v| !v.is_empty());
    t.rec("マスタ由来の中身は今までどおり返る（品質の失敗に巻き込まれない）", rest && types && j["diagnostics"].get("operation_choices_error").is_none(), "");

    // 3. まだ写せていない（共有に無い）ときも測定画面は開く
    let mut b = App::new(dir.at("b"), &[("sikalotdef_path", &dir.at("nothing/x.sqlite3").to_string_lossy())]);
    let (code, j) = b.call("GET", &format!("/api/measurement/context?lot={LOT}&equipment=%EF%BC%AC%EF%BC%B3%EF%BC%94"), Value::Null);
    let open = code == 200 && comments(&j).is_empty() && j["burr_types"].is_array();
    t.rec("写しがまだ無くても 200 で開く", open, code.to_string());
    let d = &j["diagnostics"];
    let waiting = d["quality_waiting"].as_str().unwrap_or("");
    t.rec("写し待ちは「異常が無い」と見分けられる（理由を返す）", !waiting.is_empty() && d.get("quality_other_casting").is_none(), head(waiting, 120));
    t.rec("日本語の設備名が化けずに届く", j["diagnostics"]["matches"]["設備マスタ_区分"]["equipment"] == json!("ＬＳ４"), "");
}
