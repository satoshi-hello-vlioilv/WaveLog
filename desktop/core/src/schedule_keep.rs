//! 当たった実績を予定の `[実績JSON]` へ残す書く側（`backend/actual_keep.persist` の `plan_set_actual_json`・§9.730）。
//!
//! **`[実績JSON]` の書き手はここの1か所**（読む側は Python・Rust のどちらでもよい）。呼ぶのは書込サイクルの中だけ
//! （サイクルを開く・閉じるのは呼び手＝Python の `with_write`）。**既に入っている行は上書きしない**——実績は前工程が終わると
//! 次の抽出で消えるので、読み直して「見つからない」で空へ戻すと、残した意味が無くなる。
//! 設備停止の時刻・開始判定（`[手入力実績JSON]`・`[開始判定JSON]`）は他の道からも書かれるので、ここへは移していない。

use crate::{error_reply, sqlfn, Ask, Reply};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::path::Path;

const TABLE: &str = "作業予定";
const COLUMN: &str = "実績JSON";
const PC_COLUMN: &str = "更新端末名";

/// 残す1件ぶん。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: i64,
    pub payload: String,
    pub uid: String,
    pub pc: String,
}

/// 1件書く。書いたら `true`（行が無い・既に入っている行は書かない）。
pub fn save_one(c: &Connection, it: &Item) -> rusqlite::Result<bool> {
    let cur: Option<Option<String>> = c
        .query_row(&format!("SELECT [{COLUMN}] FROM [{TABLE}] WHERE [予定ID]=?"), [it.id], |r| r.get(0))
        .map(Some)
        .or_else(|e| if matches!(e, rusqlite::Error::QueryReturnedNoRows) { Ok(None) } else { Err(e) })?;
    match cur {
        None => Ok(false),
        Some(v) if v.as_deref().is_some_and(|s| !s.trim().is_empty()) => Ok(false),
        Some(_) => {
            c.execute(
                &format!("UPDATE [{TABLE}] SET [{COLUMN}]=?,[更新者ID]=?,[{PC_COLUMN}]=?,[更新日時]=Now() WHERE [予定ID]=?"),
                params![it.payload, it.uid, it.pc, it.id],
            )?;
            Ok(true) // 行の在るのは上の読みで確かめた（同じ取引の中なので 0 件にはならない）
        }
    }
}

/// まとめて書いて確定する。書いた件数を返す（1件でも失敗したら全部やめる）。
pub fn save_all(cache: &Path, items: &[Item]) -> Result<usize, String> {
    let mut c = Connection::open(cache).map_err(|e| e.to_string())?;
    sqlfn::register(&c).map_err(|e| e.to_string())?;
    let tx = c.transaction().map_err(|e| e.to_string())?;
    let mut n = 0;
    for it in items {
        if save_one(&tx, it).map_err(|e| e.to_string())? {
            n += 1;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(n)
}

fn items_of(b: &Value) -> Vec<Item> {
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    b.get("items")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| Some(Item { id: v.get("id")?.as_i64()?, payload: s(v, "payload"), uid: s(v, "uid"), pc: s(v, "pc") }))
                .collect()
        })
        .unwrap_or_default()
}

/// `POST /__core/schedule/keep/actual`（`{cache, items:[{id,payload,uid,pc}]}`）→ `{ok, saved}`。
pub fn actual_post(ask: &Ask) -> Reply {
    let b: Value = serde_json::from_slice(ask.body).unwrap_or(Value::Null);
    let cache = b.get("cache").and_then(Value::as_str).unwrap_or("");
    if cache.is_empty() {
        return error_reply(400, "bad_request", "cache が要ります。");
    }
    match save_all(Path::new(cache), &items_of(&b)) {
        Ok(n) => Reply::json(200, &json!({"ok": true, "saved": n})),
        Err(t) => Reply::json(200, &json!({"ok": false, "text": t})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        sqlfn::register(&c).unwrap();
        c.execute_batch(&format!(
            "CREATE TABLE [{TABLE}]([予定ID] INTEGER, [{COLUMN}] TEXT, [更新者ID] TEXT, [{PC_COLUMN}] TEXT, [更新日時] TEXT);
             INSERT INTO [{TABLE}] VALUES (1,NULL,'a','p','old'),(2,'','a','p','old'),(3,'  ','a','p','old'),(4,'{{\"v\":1}}','a','p','old');"
        ))
        .unwrap();
        c
    }
    fn it(id: i64, payload: &str) -> Item {
        Item { id, payload: payload.into(), uid: "u".into(), pc: "PC".into() }
    }

    #[test]
    fn an_empty_row_gets_the_payload_and_the_writer() {
        let c = db();
        assert!(save_one(&c, &it(1, "{\"x\":1}")).unwrap());
        let (p, u, pc, at): (String, String, String, String) = c
            .query_row(
                &format!("SELECT [{COLUMN}],[更新者ID],[{PC_COLUMN}],[更新日時] FROM [{TABLE}] WHERE [予定ID]=1"),
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!((p.as_str(), u.as_str(), pc.as_str()), ("{\"x\":1}", "u", "PC"));
        assert_ne!(at, "old", "更新日時も進める");
    }

    #[test]
    fn blank_text_counts_as_empty_but_a_filled_row_is_never_overwritten() {
        let c = db();
        assert!(save_one(&c, &it(2, "{}")).unwrap());
        assert!(save_one(&c, &it(3, "{}")).unwrap(), "空白だけは空");
        assert!(!save_one(&c, &it(4, "{\"v\":2}")).unwrap(), "入っている行は書かない");
        let v: String = c.query_row(&format!("SELECT [{COLUMN}] FROM [{TABLE}] WHERE [予定ID]=4"), [], |r| r.get(0)).unwrap();
        assert_eq!(v, "{\"v\":1}");
        let by: String = c.query_row(&format!("SELECT [更新者ID] FROM [{TABLE}] WHERE [予定ID]=4"), [], |r| r.get(0)).unwrap();
        assert_eq!(by, "a", "書かなかった行の更新者も変えない");
    }

    #[test]
    fn a_missing_row_is_not_written_and_not_an_error() {
        assert!(!save_one(&db(), &it(99, "{}")).unwrap());
    }

    #[test]
    fn save_all_counts_only_what_it_wrote_and_commits() {
        let dir = std::env::temp_dir().join(format!("wl-keep-{}", crate::master_service::new_token()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("c.sqlite3");
        {
            let c = Connection::open(&p).unwrap();
            c.execute_batch(&format!("CREATE TABLE [{TABLE}]([予定ID] INTEGER, [{COLUMN}] TEXT, [更新者ID] TEXT, [{PC_COLUMN}] TEXT, [更新日時] TEXT); INSERT INTO [{TABLE}] VALUES (1,NULL,'',' ',''),(2,'x','','','');")).unwrap();
        }
        assert_eq!(save_all(&p, &[it(1, "a"), it(2, "b"), it(3, "c")]).unwrap(), 1);
        let v: String = Connection::open(&p)
            .unwrap()
            .query_row(&format!("SELECT [{COLUMN}] FROM [{TABLE}] WHERE [予定ID]=1"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, "a");
        assert!(save_all(&dir.join("none").join("c.sqlite3"), &[it(1, "a")]).is_err(), "開けなければ失敗");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_table_fails_the_whole_batch() {
        let dir = std::env::temp_dir().join(format!("wl-keep-{}", crate::master_service::new_token()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("c.sqlite3");
        Connection::open(&p)
            .unwrap()
            .execute_batch(&format!("CREATE TABLE [{TABLE}]([予定ID] INTEGER, [{COLUMN}] TEXT); INSERT INTO [{TABLE}] VALUES (1,NULL);"))
            .unwrap();
        assert!(save_all(&p, &[it(1, "a")]).is_err(), "列が無ければ失敗（黙って0件にしない）");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_items_are_read_from_json_and_bad_ones_are_dropped() {
        let b = json!({"items": [{"id": 1, "payload": "p", "uid": "u", "pc": "x"}, {"payload": "no id"}, {"id": "s"}]});
        assert_eq!(items_of(&b), vec![Item { id: 1, payload: "p".into(), uid: "u".into(), pc: "x".into() }]);
        assert!(items_of(&Value::Null).is_empty());
    }
}
