//! データベースを開くまでの手順が、余計なファイルアクセスで失敗しないこと（§9.75）。
//!
//! ある端末でだけ「仕掛一覧」が `[WinError 59] 予期しないネットワーク エラー` で開けなくなった。その端末ではエクスプローラでも
//! 開けたし、SQLite で直に開けた。失敗していたのは**開く前の存在確認**——別のファイルアクセスなので、共有越しでは「開けるのに確認だけ
//! 失敗する」ことがある。だから、まず開き、失敗したときだけ理由を切り分ける（`tables::open_ro()` の1か所）。

use crate::kit::{read, rx, Net, Temp};
use rusqlite::Connection;
use wavelog_core::tables::{open_ro, table_names};

pub fn run(t: &mut Net) {
    let dir = Temp::new("dbopen");
    // 道の字に、URI として読むと意味を持つ字（`#`・`?`・`%`）と日本語を混ぜる
    let db = dir.at("【New】仕掛 #1 50%?.sqlite3");
    let c = Connection::open(&db).expect("見本の DB");
    c.execute_batch("CREATE TABLE [仕掛] ([ロット番号] TEXT); INSERT INTO [仕掛] VALUES ('L0001');").expect("見本の表");
    drop(c);

    let c = open_ro(&db).map_err(|e| e.msg.clone());
    let names = c.as_ref().map(|c| table_names(c).unwrap_or_default());
    t.rec("読み取り専用で開いて表の一覧を取れる（道に記号や日本語があっても）", names == Ok(vec!["仕掛".into()]), format!("{names:?}"));
    let wrote = c.expect("開けた物").execute("INSERT INTO [仕掛] VALUES ('L0002')", []);
    t.rec("読み取り専用で開いた物へは書けない", wrote.is_err(), "");

    // 開く前に在るかを確かめない: 確かめる呼び出しは、開けなかった後にだけ在る
    let src = read("desktop/core/src/tables.rs");
    let body = rx(r"(?s)pub fn open_ro\(.*?\n\}").first(&src).map_or("", |m| m.g(0));
    let (open, check) = (body.find("master::open("), rx(r"exists\(|metadata\(|canonicalize\(").first(body).map(|m| m.start()));
    t.rec("開く前に存在を確かめない（確かめるのは失敗した後だけ）", open.is_some() && open < check, "");

    let gone = dir.at("not-exist.sqlite3");
    let why = open_ro(&gone).err().map(|e| e.msg.clone()).unwrap_or_default();
    t.rec("在りもしないファイルは、理由の分かる言葉で断る", why.contains("データベースが見つかりません") && why.contains("not-exist"), &why);
    t.rec("断ったあとに空のファイルを作らない", !gone.exists(), "");
}
