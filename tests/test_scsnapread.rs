//! 作業予定を「読む側」は写しに書かない（§9.325）。
//!
//! 予定の読みは共有の**写し**（`schedule_cache.sqlite3`）を開く。写しは別の要求が同時に写し直して差し替えるので、開いたままのファイルへ
//! 書くと SQLite は「attempt to write a readonly database」で断る。以前は読む前に後から足した列を **ALTER しており**、写しが
//! 差し替わった瞬間の読みが500になっていた（画面では作業スケジュールが開けず、完了の行だけ消えた）。固定するのは3つ:
//!  1. 後から足した列が無い写しを**読み取り専用の接続**で読める（無い列は空・列は足さない・ファイルは1バイトも変わらない）
//!  2. 表そのものが無い写しは空で返す
//!  3. 予定の行を書く側（`schedule_plan_write.rs`）は表と列を用意してから書く

use crate::desk;
use crate::kit::{Net, Temp};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::path::Path;

/// 後から足した列（親予定ID・登録端末名・更新端末名など）を持たない写し。
fn old_snapshot(path: &Path) {
    let sql = "CREATE TABLE [作業予定] ([予定ID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [表示順] INTEGER, [種別] TEXT, \
               [ロット番号] TEXT, [検査番号] TEXT, [鋳造番号] TEXT, [予定名称] TEXT, [明細JSON] TEXT, [固定開始日時] DATETIME, [見積分] INTEGER, \
               [状態] TEXT, [実績測定ID] TEXT, [備考] TEXT, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME);
               INSERT INTO [作業予定]([設備名],[表示順],[種別],[ロット番号],[有効]) VALUES ('EQ1',1,'作業','L0001',1),('EQ1',2,'作業','L0002',0);";
    Connection::open(path).and_then(|c| c.execute_batch(sql)).expect("古い写し");
}

fn ask(fun: &str, path: &Path, rest: &[Value]) -> Value {
    desk::plan(fun, &[&[json!(path)], rest].concat()).unwrap_or_else(|e| json!({"error": e}))
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("snapread");
    // 1. 後から足した列が無い写し
    let p = dir.at("schedule_cache.sqlite3");
    old_snapshot(&p);
    let bytes = |p: &Path| std::fs::read(p).expect("写し");
    let before = bytes(&p);
    let rows = ask("rows", &p, &[json!("EQ1")]);
    let count = |v: &Value| v.as_array().map_or(0, Vec::len);
    t.rec("後から足した列が無い写しを読み取り専用で読める", count(&rows) == 1 && rows[0][4] == "L0001", rows.to_string());
    let late = [18, 20, 21].map(|i| rows[0].get(i).cloned());
    t.rec("無い列は空で来る（親予定ID・端末名）", late.iter().all(|v| *v == Some(Value::Null)), format!("{late:?}"));
    t.rec("無効の行も頼めば来る", count(&ask("rows", &p, &[json!("EQ1"), json!(true)])) == 2, "");
    let one = ask("row", &p, &[rows[0][0].clone()]);
    t.rec("1行だけも読める", one[4] == "L0001", one.to_string());
    t.rec("読んだだけでは写しが1バイトも変わらない", bytes(&p) == before, "");

    // 2. 表そのものが無い写し
    let empty = dir.at("empty.sqlite3");
    std::fs::write(&empty, "").expect("空の写し");
    t.rec("表が無い写しは空", ask("rows", &empty, &[json!("EQ1")]) == json!([]) && ask("row", &empty, &[json!(1)]).is_null(), "");

    // 3. 書く側は表と列を用意する
    let p = dir.at("written.sqlite3");
    old_snapshot(&p);
    let id = ask("add", &p, &[json!({"equipment": "EQ1", "kind": "コメント", "title": "あとから足した行"})]);
    let c = Connection::open(&p).expect("書いたファイル");
    let sql = "SELECT [予定名称],[状態],[有効] FROM [作業予定] WHERE [予定ID]=?";
    let row: Result<(String, String, i64), _> = c.query_row(sql, [id.as_i64()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)));
    let has = |col: &str| {
        let n: i64 = c.query_row("SELECT COUNT(*) FROM pragma_table_info('作業予定') WHERE name=?", [col], |r| r.get(0)).expect("列");
        n == 1
    };
    let wrote = row.as_ref().is_ok_and(|r| *r == ("あとから足した行".into(), "予定".into(), -1));
    t.rec(
        "書く側は後から足した列を用意してから書く",
        wrote && ["親予定ID", "登録端末名", "操作ID", "手入力実績JSON"].into_iter().all(has),
        format!("{id} {row:?}"),
    );
}
