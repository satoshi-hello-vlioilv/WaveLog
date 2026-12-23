//! マスタ1表の列定義を1箇所で持つ（`backend/repositories/table_def.py` の写し・§9.742）。
//!
//! 列の並びを1つの並びで持ち、CREATE・足す・SELECT・辞書化・UPDATE・INSERT を全部そこから作る。
//! 約束は Python の`TableDef`と同じ:
//!   * `columns` は（列名, 型）の並びで、鍵と監査列は含めない（鍵は`key`、監査列は`AUDIT`）
//!   * `fetch()` は**在る列だけで読む**（無い列は`null`で埋める・表が無ければ空）
//!   * `insert()`／`update()` は渡した鍵だけを書き、**知らない列は断る**。監査列はここが書く
//!   * `Now()` を呼ぶので、接続には`sqlfn::register()`が要る
//!
//! コミットは呼び手のもの（書込サイクルの1つの取引の中で複数の表を書くため。Python の`commit=False`と同じ使い方）。

use crate::sqlfn::{json_of, sql_of};
use rusqlite::Connection;
use serde_json::{Map, Value};

/// 監査列（鍵・業務の列のあとに必ず付く）。
pub const AUDIT: [(&str, &str); 4] = [("登録者ID", "TEXT"), ("更新者ID", "TEXT"), ("登録日時", "DATETIME"), ("更新日時", "DATETIME")];

#[derive(Debug, PartialEq)]
pub enum Fail {
    Db(String),
    Value(String),
}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fail::Db(m) | Fail::Value(m) => f.write_str(m),
        }
    }
}

impl From<rusqlite::Error> for Fail {
    fn from(e: rusqlite::Error) -> Self {
        Fail::Db(e.to_string())
    }
}

/// `[名前]`（`]` は `]]` へ）。
pub fn q(name: &str) -> String {
    format!("[{}]", name.replace(']', "]]"))
}

/// 表に無い列だけ足す。戻り値は実際に足した列名。**後から列を足す窓口はここの1つ**（`tests/test_rustplan.rs` が見る）。
/// 読んでから足すまでのあいだに、別の端末や別の問い合わせが同じ列を足すことがある。「列が重複」で断られたら、もう在るので続ける（§9.315）。
/// ほかの失敗はそのまま返す（列が無いまま進むと、離れた所で「そんな列は無い」と落ちる）。
pub fn add_columns<'a>(c: &Connection, table: &str, wanted: impl IntoIterator<Item = (&'a str, &'a str)>) -> Result<Vec<String>, Fail> {
    let have = crate::master::columns(c, table)?;
    let mut added = Vec::new();
    for (name, ty) in wanted {
        if have.iter().any(|h| h == name) {
            continue;
        }
        match c.execute(&format!("ALTER TABLE {} ADD COLUMN {} {ty}", q(table), q(name)), []) {
            Ok(_) => added.push(name.to_string()),
            Err(e) if e.to_string().to_lowercase().contains("duplicate column name") => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(added)
}

#[derive(Debug, Clone)]
pub struct TableDef {
    pub table: String,
    pub key: String,
    pub columns: Vec<(String, String)>,
    pub order_by: String,
}

impl TableDef {
    pub fn new(table: &str, key: &str, columns: &[(&str, &str)], order_by: &str) -> Result<TableDef, Fail> {
        let names: Vec<&str> = columns.iter().map(|c| c.0).collect();
        let mut dup: Vec<&str> = names.iter().filter(|n| names.iter().filter(|m| m == n).count() > 1).copied().collect();
        dup.sort_unstable();
        dup.dedup();
        if !dup.is_empty() || names.contains(&key) || names.iter().any(|n| AUDIT.iter().any(|a| a.0 == *n)) {
            return Err(Fail::Value(format!("{table}: 列名が重なっています: {dup:?}")));
        }
        Ok(TableDef {
            table: table.to_string(),
            key: key.to_string(),
            columns: columns.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect(),
            order_by: order_by.to_string(),
        })
    }

    fn names(&self) -> Vec<&str> {
        self.columns.iter().map(|c| c.0.as_str()).collect()
    }

    /// 鍵 → 業務の列 → 監査列。
    pub fn all_names(&self) -> Vec<String> {
        let mut v = vec![self.key.clone()];
        v.extend(self.columns.iter().map(|c| c.0.clone()));
        v.extend(AUDIT.iter().map(|a| a.0.to_string()));
        v
    }

    // ---- 作る・足す ------------------------------------------------------------------------------
    pub fn create_sql(&self) -> String {
        let mut parts = vec![format!("{} INTEGER PRIMARY KEY AUTOINCREMENT", q(&self.key))];
        parts.extend(self.columns.iter().map(|(n, t)| format!("{} {t}", q(n))));
        parts.extend(AUDIT.iter().map(|(n, t)| format!("{} {t}", q(n))));
        format!("CREATE TABLE {} ({})", q(&self.table), parts.join(", "))
    }

    pub fn exists(&self, c: &Connection) -> Result<bool, Fail> {
        Ok(crate::master::has_table(c, &self.table)?)
    }

    /// 表が在り、列が全部そろっているか（読み出しのたびに聞かれるので、錠を取らずに答える）。
    pub fn is_ready(&self, c: &Connection) -> Result<bool, Fail> {
        if !self.exists(c)? {
            return Ok(false);
        }
        let have = crate::master::columns(c, &self.table)?;
        Ok(self.all_names().iter().all(|n| have.contains(n)))
    }

    pub fn create(&self, c: &Connection) -> Result<(), Fail> {
        c.execute(&self.create_sql(), [])?;
        Ok(())
    }

    /// 無い列だけ足す。戻り値は実際に足した列名。
    pub fn add_missing(&self, c: &Connection) -> Result<Vec<String>, Fail> {
        add_columns(c, &self.table, self.columns.iter().map(|(n, t)| (n.as_str(), t.as_str())).chain(AUDIT))
    }

    /// 表が無ければ作り、在れば足りない列を足す。
    pub fn ensure(&self, c: &Connection) -> Result<(), Fail> {
        if self.exists(c)? {
            self.add_missing(c)?;
        } else {
            self.create(c)?;
        }
        Ok(())
    }

    // ---- 読む ------------------------------------------------------------------------------------
    pub fn select_sql(&self, filter: &str, order_by: Option<&str>, names: &[String]) -> String {
        let mut sql = format!("SELECT {} FROM {}", names.iter().map(|n| q(n)).collect::<Vec<_>>().join(","), q(&self.table));
        if !filter.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(filter);
        }
        let ob = order_by.unwrap_or(&self.order_by);
        if !ob.is_empty() {
            sql.push_str(" ORDER BY ");
            sql.push_str(ob);
        }
        sql
    }

    /// 行を列名を鍵にした辞書で返す。在る列だけで読み、無い列は`null`（読み取り専用の接続では列を足せないため）。表が無ければ空。
    pub fn fetch(&self, c: &Connection, filter: &str, args: &[Value], order_by: Option<&str>) -> Result<Vec<Map<String, Value>>, Fail> {
        if !self.exists(c)? {
            return Ok(Vec::new());
        }
        let have = crate::master::columns(c, &self.table)?;
        let all = self.all_names();
        let names: Vec<String> = all.iter().filter(|n| have.contains(n)).cloned().collect();
        let missing: Vec<&String> = all.iter().filter(|n| !have.contains(n)).collect();
        // 並びの鍵も在る列だけ（古い表に無い列で並べようとして落ちない）。
        let ob = order_by.unwrap_or(&self.order_by);
        let kept: Vec<&str> = ob.split(',').filter(|t| !missing.iter().any(|n| t.contains(&format!("[{n}]")))).collect();
        let ob = kept.join(",");
        let sql = self.select_sql(filter, Some(&ob), &names);
        let mut st = c.prepare(&sql)?;
        let params: Vec<rusqlite::types::Value> = args.iter().map(sql_of).collect();
        let mut rows = st.query(rusqlite::params_from_iter(params))?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            let mut d = Map::new();
            for (i, n) in names.iter().enumerate() {
                d.insert(n.clone(), json_of(r.get_ref(i)?));
            }
            for n in &missing {
                d.insert((*n).clone(), Value::Null);
            }
            out.push(d);
        }
        Ok(out)
    }

    pub fn get(&self, c: &Connection, key_value: &Value) -> Result<Option<Map<String, Value>>, Fail> {
        let f = format!("{}=?", q(&self.key));
        Ok(self.fetch(c, &f, std::slice::from_ref(key_value), Some(""))?.into_iter().next())
    }

    // ---- 書く ------------------------------------------------------------------------------------
    fn check(&self, vals: &Map<String, Value>) -> Result<(), Fail> {
        let names = self.names();
        let bad: Vec<&String> = vals.keys().filter(|k| !names.contains(&k.as_str())).collect();
        if bad.is_empty() {
            Ok(())
        } else {
            Err(Fail::Value(format!("{}: 知らない列です: {bad:?}", self.table)))
        }
    }

    /// `vals`の鍵だけを書き、監査列はここが書く。戻り値は新しい鍵。
    pub fn insert(&self, c: &Connection, vals: &Map<String, Value>, uid: &str) -> Result<i64, Fail> {
        self.check(vals)?;
        let keys: Vec<&String> = vals.keys().collect();
        let sql = format!(
            "INSERT INTO {} ({}{}[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES ({}{}?,?,Now(),Now())",
            q(&self.table),
            keys.iter().map(|k| q(k)).collect::<Vec<_>>().join(","),
            if keys.is_empty() { "" } else { "," },
            keys.iter().map(|_| "?").collect::<Vec<_>>().join(","),
            if keys.is_empty() { "" } else { "," },
        );
        let mut params: Vec<rusqlite::types::Value> = keys.iter().map(|k| sql_of(&vals[*k])).collect();
        params.push(rusqlite::types::Value::Text(uid.to_string()));
        params.push(rusqlite::types::Value::Text(uid.to_string()));
        c.execute(&sql, rusqlite::params_from_iter(params))?;
        Ok(c.last_insert_rowid())
    }

    /// `vals`の鍵だけを書く（渡していない列は今の値のまま）。戻り値は書いた行数。
    pub fn update(&self, c: &Connection, key_value: &Value, vals: &Map<String, Value>, uid: &str) -> Result<usize, Fail> {
        self.check(vals)?;
        let keys: Vec<&String> = vals.keys().collect();
        let sql = format!(
            "UPDATE {} SET {}{}[更新者ID]=?,[更新日時]=Now() WHERE {}=?",
            q(&self.table),
            keys.iter().map(|k| format!("{}=?", q(k))).collect::<Vec<_>>().join(","),
            if keys.is_empty() { "" } else { "," },
            q(&self.key),
        );
        let mut params: Vec<rusqlite::types::Value> = keys.iter().map(|k| sql_of(&vals[*k])).collect();
        params.push(rusqlite::types::Value::Text(uid.to_string()));
        params.push(sql_of(key_value));
        Ok(c.execute(&sql, rusqlite::params_from_iter(params))?)
    }

    /// 鍵で1行消す。戻り値は消した行数。
    pub fn delete(&self, c: &Connection, key_value: &Value) -> Result<usize, Fail> {
        Ok(c.execute(&format!("DELETE FROM {} WHERE {}=?", q(&self.table), q(&self.key)), [sql_of(key_value)])?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::sqlfn::register(&c).unwrap();
        c
    }

    fn def() -> TableDef {
        TableDef::new("試験マスタ", "試験ID", &[("名前", "TEXT"), ("順", "INTEGER")], "[順],[試験ID]").unwrap()
    }

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn 作って書いて読める() {
        let c = conn();
        let t = def();
        assert!(!t.exists(&c).unwrap());
        t.ensure(&c).unwrap();
        let id = t.insert(&c, &obj(json!({"名前": "b", "順": 2})), "u1").unwrap();
        t.insert(&c, &obj(json!({"名前": "a", "順": 1})), "u1").unwrap();
        assert_eq!(id, 1);
        assert_eq!(t.update(&c, &json!(id), &obj(json!({"名前": "B"})), "u2").unwrap(), 1);
        let rows = t.fetch(&c, "", &[], None).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["名前"], json!("a")); // 並びは [順]
        assert_eq!(rows[1]["名前"], json!("B"));
        assert_eq!(rows[1]["順"], json!(2)); // 渡していない列は今の値のまま
        assert_eq!(rows[1]["登録者ID"], json!("u1"));
        assert_eq!(rows[1]["更新者ID"], json!("u2"));
        assert!(rows[1]["更新日時"].as_str().unwrap().len() >= 19);
        assert_eq!(t.get(&c, &json!(2)).unwrap().unwrap()["名前"], json!("a"));
        assert_eq!(t.delete(&c, &json!(2)).unwrap(), 1);
        assert!(t.get(&c, &json!(2)).unwrap().is_none());
    }

    #[test]
    fn 知らない列は断り_重なる列名も断る() {
        let c = conn();
        let t = def();
        t.ensure(&c).unwrap();
        assert!(matches!(t.insert(&c, &obj(json!({"綴り違い": 1})), "u"), Err(Fail::Value(_))));
        assert!(matches!(t.update(&c, &json!(1), &obj(json!({"綴り違い": 1})), "u"), Err(Fail::Value(_))));
        assert!(TableDef::new("x", "k", &[("a", "TEXT"), ("a", "TEXT")], "").is_err());
        assert!(TableDef::new("x", "k", &[("k", "TEXT")], "").is_err());
        assert!(TableDef::new("x", "k", &[("更新日時", "TEXT")], "").is_err());
    }

    #[test]
    fn 古い表は足し_読み取りでは無い列を空で返す() {
        let c = conn();
        c.execute("CREATE TABLE [試験マスタ] ([試験ID] INTEGER PRIMARY KEY AUTOINCREMENT, [名前] TEXT)", []).unwrap();
        c.execute("INSERT INTO [試験マスタ] ([名前]) VALUES ('x')", []).unwrap();
        let t = def();
        // 足す前でも読める（無い列は null・並びの鍵も在る列だけ）
        let rows = t.fetch(&c, "", &[], None).unwrap();
        assert_eq!(rows[0]["順"], Value::Null);
        assert_eq!(rows[0]["登録者ID"], Value::Null);
        let added = t.add_missing(&c).unwrap();
        assert_eq!(added, vec!["順", "登録者ID", "更新者ID", "登録日時", "更新日時"]);
        assert!(t.add_missing(&c).unwrap().is_empty());
    }

    #[test]
    fn 作る文は鍵_業務の列_監査列の順() {
        assert_eq!(
            def().create_sql(),
            "CREATE TABLE [試験マスタ] ([試験ID] INTEGER PRIMARY KEY AUTOINCREMENT, [名前] TEXT, [順] INTEGER, \
             [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)"
        );
    }

    /// 同時に足されたとき（調べたときは無く、足すときには在る）は続け、ほかの失敗は返す（§9.315）。
    #[test]
    fn a_column_added_meanwhile_is_not_an_error_but_others_are() {
        let c = Connection::open_in_memory().unwrap();
        c.execute("CREATE TABLE [T] ([id] INTEGER)", []).unwrap();
        // 同じ列を2回望む＝2回目は「調べたあとに誰かが足した」のと同じ形になる
        assert_eq!(add_columns(&c, "T", [("a", "TEXT"), ("a", "TEXT"), ("b", "TEXT")]).unwrap(), ["a", "b"]);
        assert!(add_columns(&c, "T", [("a", "TEXT")]).unwrap().is_empty(), "もう在れば何もしない");
        c.execute_batch("PRAGMA query_only=ON").unwrap();
        assert!(add_columns(&c, "T", [("c", "TEXT")]).is_err(), "書けないときは黙って進まない");
    }
}
