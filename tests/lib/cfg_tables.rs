//! 設定系マスタ（稼働カレンダー・勤務体系）の行を、網の作業用 DB へ素の SQL で置く道具。
//!
//! 表は製品（`config_master::ensure_all`・[`Lab`](crate::plan_lab::Lab) が呼ぶ）が作る。**読む側の網**が材料を置くときだけ使う
//! （本物の書く道は HTTP を通す `test_cfgmaster.rs` が見張る）。

use crate::desk::sql_value;
use rusqlite::{params, Connection};
use serde_json::Value;

/// その設備のカレンダーを全置換する。`entries` は画面が送る形（kind・weekday・date・start・end・active）。
pub fn calendar_set(c: &Connection, equipment: &str, entries: &[Value]) {
    c.execute("DELETE FROM [稼働カレンダーマスタ] WHERE [設備名]=?", [equipment]).expect("カレンダーを空にする");
    let sql = "INSERT INTO [稼働カレンダーマスタ] ([設備名],[区分],[曜日],[日付],[稼働],[開始時刻],[終了時刻],[表示順],[有効]) \
               VALUES (?,?,?,?,?,?,?,?,-1)";
    for (i, e) in entries.iter().enumerate() {
        let v = |k: &str| sql_value(&e[k]);
        let active = e["active"].as_bool().unwrap_or(true);
        c.execute(sql, params![equipment, v("kind"), v("weekday"), v("date"), active, v("start"), v("end"), i as i64 * 10 + 10])
            .expect("カレンダーの1行");
    }
}

/// 勤務の1区分（名前・開始・終了）。日付補正は決めない（既定が当たる）。
pub type Shift = (&'static str, &'static str, &'static str);

/// 勤務体系を1つ置いて、設備へ当てる。
pub fn shift_set(c: &Connection, name: &str, shifts: &[Shift], equipment: &str) {
    c.execute("INSERT INTO [勤務体系マスタ] ([適用設備],[名称],[表示順],[有効]) VALUES ('',?,10,-1)", [name]).expect("勤務体系");
    let id = c.last_insert_rowid();
    c.execute("INSERT INTO [勤務体系設備マスタ] ([勤務体系ID],[設備名]) VALUES (?,?)", params![id, equipment]).expect("勤務体系の設備");
    let sql = "INSERT INTO [勤務区分マスタ] ([勤務体系ID],[名称],[開始時刻],[終了時刻],[表示順],[有効]) VALUES (?,?,?,?,?,-1)";
    for (i, (n, a, b)) in shifts.iter().enumerate() {
        c.execute(sql, params![id, n, a, b, i as i64 * 10 + 10]).expect("勤務区分");
    }
}
