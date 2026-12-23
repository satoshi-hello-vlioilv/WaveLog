//! 測定記録の表（`Web測定バックアップ`）を、前の版・別の PC が書いた物として置く・そのファイルが何を持つかを読む。

use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

/// 1件置く（表が無ければ、監査の列がまだ無い前の版の形で作る）。
pub fn seed(path: &Path, id: &str, equipment: &str, status: &str) {
    std::fs::create_dir_all(path.parent().expect("置き場")).expect("置き場");
    let c = Connection::open(path).expect("測定記録");
    let table = "CREATE TABLE IF NOT EXISTS [Web測定バックアップ] ([記録ID] TEXT,[設備] TEXT,[ロット番号] TEXT,[検査番号] TEXT,\
        [鋳造番号] TEXT,[状態] TEXT,[更新日時] DATETIME,[圧縮形式] TEXT,[ペイロード] TEXT)";
    c.execute_batch(table).expect("測定記録の表");
    let body = json!({"id": id, "status": status, "basic": {"lotNo": "L1"}, "measurements": {}}).to_string();
    let add =
        "INSERT INTO [Web測定バックアップ] ([記録ID],[設備],[ロット番号],[検査番号],[鋳造番号],[状態],[更新日時],[圧縮形式],[ペイロード]) \
        VALUES (?,?,'L1','K1','C1',?,'2026-01-01 09:00:00','json-full-v32',?)";
    c.execute(add, [id, equipment, status, &body]).expect("測定記録");
}

/// 行ぜんぶ（記録ID の順・列の名前 → 値）。ファイルが無ければ空。
pub fn rows(path: &Path) -> Vec<BTreeMap<String, Value>> {
    let Ok(c) = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY) else { return Vec::new() };
    let mut st = c.prepare("SELECT * FROM [Web測定バックアップ] ORDER BY [記録ID]").expect("測定記録");
    let names: Vec<String> = st.column_names().map(|n| n.to_string()).collect();
    let row = |r: &rusqlite::Row| {
        let cell = |(i, n): (usize, &String)| Ok((n.clone(), text(r.get(i)?)));
        names.iter().enumerate().map(cell).collect::<rusqlite::Result<_>>()
    };
    st.query_map([], row).expect("測定記録").collect::<Result<_, _>>().expect("測定記録")
}

fn text(v: Sql) -> Value {
    match v {
        Sql::Text(s) => json!(s),
        Sql::Integer(n) => json!(n),
        Sql::Real(n) => json!(n),
        _ => Value::Null,
    }
}

/// そのファイルが持つ記録 ID。
pub fn held(path: &Path) -> Vec<String> {
    rows(path).iter().map(|r| r["記録ID"].as_str().unwrap_or("").to_string()).collect()
}

/// 口の答えの `items` の記録 ID（順は問わない）。
pub fn ids(answer: &Value) -> Vec<String> {
    let mut v: Vec<String> = answer["items"].as_array().into_iter().flatten().filter_map(|x| x["id"].as_str().map(String::from)).collect();
    v.sort();
    v
}
