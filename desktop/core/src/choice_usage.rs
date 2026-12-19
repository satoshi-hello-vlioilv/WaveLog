//! 選択履歴マスタ（設備ごとに、準備で選んだ値の使用回数）を書く側（P4・§9.771）。
//!
//! **この表を書くのはここの1か所**（読む側は Python の`choice_usage_for`のまま）。Python の
//! `master_repo.ensure_choice_usage_table`・`choice_usage_bump` と `routes/measurement.py` の
//! `POST /api/measurement/choice-usage` の写し。
//!
//! 約束（Python と同じ）:
//!   * 数えるのは「設備・項目・値」の組。設備名は全角/半角ゆれを吸収して同じ設備と見る（NFKC＋大文字）
//!   * **`-`と空は数えない**（「選んでいない」を上位へ押し上げない）
//!   * 失敗しても測定は止めない（画面は結果を待たない）

use crate::table_def::{Fail, TableDef};
use crate::{Ask, Reply};
use rusqlite::{params, Connection};
use serde_json::{json, Map, Value};

const TABLE: &str = "選択履歴マスタ";

fn def() -> Result<TableDef, Fail> {
    TableDef::new(
        TABLE,
        "ID",
        &[("設備名", "TEXT"), ("項目", "TEXT"), ("値", "TEXT"), ("使用回数", "INTEGER"), ("最終使用日時", "DATETIME")],
        "[ID]",
    )
}

/// 表を作る（無ければ）・足りない列を足す。作ったときだけ `true`。
pub fn ensure(c: &Connection) -> Result<bool, Fail> {
    let d = def()?;
    let made = !d.exists(c)?;
    d.ensure(c)?;
    if made {
        c.execute("CREATE INDEX [IX_選択履歴マスタ_設備項目] ON [選択履歴マスタ] ([設備名],[項目])", [])?;
    }
    Ok(made)
}

fn text(v: &Value) -> String {
    crate::pyish::py_strip(&crate::pyish::py_str_or_empty(v)).to_string()
}

/// 選ばれた値の回数を1つずつ増やす。戻り値は数えた件数。
pub fn bump(c: &Connection, equipment: &str, picks: &Map<String, Value>, uid: &str) -> Result<i64, Fail> {
    let equipment = equipment.trim();
    if equipment.is_empty() {
        return Err(Fail::Value("設備名を指定してください。".into()));
    }
    ensure(c)?;
    let target = crate::textnorm::normalize_equipment_name(&json!(equipment));
    let mut n = 0;
    for (field, value) in picks {
        let (f, v) = (text(&json!(field)), text(value));
        if f.is_empty() || v.is_empty() || v == "-" {
            continue;
        }
        let mut st = c.prepare("SELECT [ID],[設備名] FROM [選択履歴マスタ] WHERE [項目]=? AND [値]=?")?;
        let rows = st.query_map(params![f, v], |r| {
            let name: Option<String> = r.get(1)?;
            Ok((r.get::<_, i64>(0)?, name.unwrap_or_default()))
        })?;
        let mut rid = None;
        for row in rows {
            let (id, name) = row?;
            if crate::textnorm::normalize_equipment_name(&json!(name)) == target {
                rid = Some(id);
                break;
            }
        }
        match rid {
            None => c.execute(
                "INSERT INTO [選択履歴マスタ] ([設備名],[項目],[値],[使用回数],[最終使用日時],[登録者ID],[更新者ID],[登録日時],[更新日時]) \
                 VALUES (?,?,?,1,Now(),?,?,Now(),Now())",
                params![equipment, f, v, uid, uid],
            )?,
            Some(id) => c.execute(
                "UPDATE [選択履歴マスタ] SET [使用回数]=Nz([使用回数],0)+1,[最終使用日時]=Now(),[更新者ID]=?,[更新日時]=Now() WHERE [ID]=?",
                params![uid, id],
            )?,
        };
        n += 1;
    }
    Ok(n)
}

/// `POST /api/measurement/choice-usage`。Python は例外を全部 500（`error=str(e)`）で返した。
pub fn post(ask: &Ask) -> Reply {
    let x = match crate::master_http::body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    // Python は`x.text('user_id')`（`request_user_id`ではない・無ければ空）
    let uid = x.get("user_id").map(text).unwrap_or_default();
    let equipment = x.get("equipment").map(text).unwrap_or_default();
    let picks = x.get("picks").cloned().unwrap_or(Value::Null);
    let r = crate::master_http::write_in("measurement", "measurement.measurement_choice_usage", &uid, |c| {
        if equipment.is_empty() {
            return Err(Fail::Value("設備名を指定してください。".into()));
        }
        let picks = match &picks {
            Value::Null => Map::new(),
            Value::Object(m) => m.clone(),
            _ => return Err(Fail::Value("picksはオブジェクトで指定してください。".into())),
        };
        bump(c, &equipment, &picks, &uid).map(|n| json!({"ok": true, "counted": n}))
    });
    crate::master_http::reply(r, "")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::sqlfn::register(&c).unwrap();
        c
    }
    fn picks(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn counts_and_skips_blank_and_dash() {
        let c = mem();
        let p = picks(json!({"operator": "山田", "inspector": "-", "packer": "", " ": "x"}));
        assert_eq!(bump(&c, "設備A", &p, "u").unwrap(), 1);
        assert_eq!(bump(&c, "設備A", &p, "u").unwrap(), 1);
        let n: i64 = c.query_row("SELECT [使用回数] FROM [選択履歴マスタ] WHERE [値]='山田'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 2);
        let rows: i64 = c.query_row("SELECT COUNT(*) FROM [選択履歴マスタ]", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 1);
    }

    #[test]
    fn equipment_name_variants_are_one_equipment() {
        let c = mem();
        let p = picks(json!({"operator": "山田"}));
        bump(&c, "ａｂｃ", &p, "u").unwrap();
        bump(&c, "ABC", &p, "u").unwrap();
        let rows: i64 = c.query_row("SELECT COUNT(*) FROM [選択履歴マスタ]", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 1);
        bump(&c, "XYZ", &p, "u").unwrap();
        let rows: i64 = c.query_row("SELECT COUNT(*) FROM [選択履歴マスタ]", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 2);
    }

    #[test]
    fn empty_equipment_is_refused_and_ensure_is_idempotent() {
        let c = mem();
        assert!(matches!(bump(&c, " ", &Map::new(), "u"), Err(Fail::Value(_))));
        assert!(ensure(&c).unwrap());
        assert!(!ensure(&c).unwrap());
    }
}
