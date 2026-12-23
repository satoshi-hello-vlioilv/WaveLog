//! 一時のファイルに予定を作り、製品の計算に展開・開始・終了を聞く（§9.798・§9.815）。
//!
//! 予定の計算を見る網が同じ形の材料を使う。行は直に書く（「もう書いてある」状態を作るだけ。製品の書き手は `schedule_plan_write.rs`）。
//! 答えは JSON のまま返す——無い鍵は `null` として読める。

use crate::desk::{self, sql_value};
use crate::kit::Temp;
use chrono::{Local, NaiveDateTime, TimeDelta, Timelike};
use rusqlite::{params, params_from_iter, Connection};
use serde_json::{json, Map, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use wavelog_core::schedule_state;

pub const BY: &str = "tester";
pub const PC: &str = "PC-T";

/// いま（秒より下は落とす）。
pub fn now() -> NaiveDateTime {
    Local::now().naive_local().with_second(0).and_then(|t| t.with_nanosecond(0)).expect("いま")
}

/// `2026-10-06T09:30`・`…:00` のどちらも読む。
pub fn at(text: &str) -> NaiveDateTime {
    ["%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M"]
        .iter()
        .find_map(|f| NaiveDateTime::parse_from_str(text, f).ok())
        .unwrap_or_else(|| panic!("時刻 {text:?}"))
}

pub fn mins(n: i64) -> TimeDelta {
    TimeDelta::minutes(n)
}

/// 分までの字（実績の時刻の書き方）。
pub fn minute(t: NaiveDateTime) -> String {
    t.format("%Y-%m-%dT%H:%M").to_string()
}

/// 秒までの字（予定の時刻の書き方）。
pub fn iso(t: NaiveDateTime) -> String {
    t.format("%Y-%m-%dT%H:%M:%S").to_string()
}

/// DB の日時の列の書き方。
pub fn stamp(t: NaiveDateTime) -> String {
    t.format("%Y-%m-%d %H:%M:%S").to_string()
}

/// 測定バックアップの1行（鍵は ロット番号・鋳造番号・製造材質）。終わりが無ければ編集中。
pub fn record(id: &str, lot: &str, start: NaiveDateTime, end: Option<NaiveDateTime>, equipment: &str) -> Value {
    let payload = json!({
        "basic": {"lotNo": lot, "castingNo": format!("C{lot}"), "mfgMaterial": "A5052"},
        "settings": {"registeredEquipment": equipment},
        "workTime": {"startAt": iso(start), "endAt": end.map(iso)},
    });
    let status = if end.is_some() { "完了" } else { "編集中" };
    json!({"id": id, "status": status, "updated_at": iso(end.unwrap_or(start)), "equipment": equipment, "payload": payload.to_string()})
}

/// 予定の1行。`key` は網の中の呼び名。
#[derive(Clone)]
pub struct Row {
    key: String,
    kind: &'static str,
    lot: String,
    minutes: Option<i64>,
    more: Vec<(&'static str, Value)>,
}

fn row(key: &str, kind: &'static str, lot: &str, minutes: Option<i64>) -> Row {
    Row { key: key.into(), kind, lot: lot.into(), minutes, more: Vec::new() }
}

/// 作業のロット（見積60分）。
pub fn lot(key: &str, lot: &str) -> Row {
    row(key, "作業", lot, Some(60))
}

pub fn stop(key: &str, minutes: i64) -> Row {
    row(key, "設備停止", "", Some(minutes))
}

/// 日付の枠。
pub fn frame(key: &str, date: &str) -> Row {
    row(key, "枠", "", None).with("明細JSON", json!({"frameDate": date}).to_string())
}

impl Row {
    pub fn takes(mut self, minutes: i64) -> Row {
        self.minutes = Some(minutes);
        self
    }

    /// 列の値を決める（既定より優先）。
    pub fn with(mut self, column: &'static str, value: impl Into<Value>) -> Row {
        self.more.push((column, value.into()));
        self
    }
}

/// 1つの設備の一時の置き場。手を離したら消える。
pub struct Lab {
    pub now: NaiveDateTime,
    pub master: Connection,
    equipment: String,
    /// 完了突合の答え（ロット番号 → 答え。無いロットは「仕掛にある」）
    hits: RefCell<Map<String, Value>>,
    /// 展開へ渡す材料の差し替え（`give()`）
    given: RefCell<Map<String, Value>>,
    made: Cell<u32>,
    master_path: PathBuf,
    dir: Temp,
}

fn ask(fun: &str, args: &[Value]) -> Result<Value, String> {
    desk::plan(fun, args)
}

/// 製品と同じ表を持つ空のファイルを作って開く。
fn made(fun: &str, path: &Path) -> Connection {
    ask(fun, &[json!(path)]).expect("空のファイル");
    Connection::open(path).expect("作ったファイル")
}

impl Lab {
    pub fn new(equipment: &str, now: NaiveDateTime, mode: &str) -> Lab {
        let dir = Temp::new("plan");
        let master_path = dir.at("master.sqlite3");
        let lab = Lab {
            now,
            master: made("make_master", &master_path),
            equipment: equipment.into(),
            hits: RefCell::default(),
            given: RefCell::default(),
            made: Cell::new(0),
            master_path,
            dir,
        };
        lab.add_equipment(equipment, mode);
        lab
    }

    pub fn add_equipment(&self, name: &str, mode: &str) {
        let sql = "INSERT INTO [設備マスタ] ([設備名],[表示順],[有効],[運用モード]) VALUES (?,10,-1,?)";
        self.master.execute(sql, [name, mode]).expect("設備マスタの1行");
    }

    pub fn hit(&self, lot: &str, answer: Value) {
        self.hits.borrow_mut().insert(lot.into(), answer);
    }

    /// 展開へ渡す材料を決める: `defs`（完了突合の定義）、`sources`・`work`（本物のファイルで突き合わせるときの読み先と、仕掛の鍵）。
    pub fn give(&self, key: &str, value: Value) {
        self.given.borrow_mut().insert(key.into(), value);
    }

    pub fn plan(&self, name: &str, rows: &[Row]) -> Plan<'_> {
        self.made.set(self.made.get() + 1); // 同じ名前で何度作っても別の表
        let path = self.dir.at(&format!("{name}-{}.sqlite3", self.made.get()));
        let mut p = Plan { lab: self, db: made("make_shared", &path), path, ids: HashMap::new() };
        rows.iter().for_each(|r| p.add(r));
        p
    }
}

/// 展開した予定。
pub struct Out {
    /// 応答の材料ぜんぶ
    pub all: Value,
    rows: HashMap<String, Value>,
}

impl std::ops::Index<&str> for Out {
    type Output = Value;
    /// 網の中の呼び名で引く（応答に無い行は `null`）。
    fn index(&self, key: &str) -> &Value {
        self.rows.get(key).unwrap_or(&Value::Null)
    }
}

impl Out {
    pub fn state(&self, key: &str) -> &str {
        self[key]["state"].as_str().unwrap_or("")
    }

    /// 実際にかかった分（答えの数は 30 とも 30.0 とも来る）。無ければ `None`。
    pub fn minutes(&self, key: &str) -> Option<f64> {
        self[key]["actual"]["minutes"].as_f64()
    }

    /// 実際の開始が入っている行だけ残す。
    pub fn timed<'k>(&self, keys: &[&'k str]) -> Vec<&'k str> {
        keys.iter().copied().filter(|k| self[k]["actual"]["startAt"].is_string()).collect()
    }
}

/// 予定の表1つ。
pub struct Plan<'a> {
    lab: &'a Lab,
    pub db: Connection,
    path: PathBuf,
    ids: HashMap<String, i64>,
}

impl Plan<'_> {
    fn add(&mut self, r: &Row) {
        let cast = if r.lot.is_empty() { String::new() } else { format!("C{}", r.lot) };
        let detail = if r.lot.is_empty() { json!({}) } else { json!({"lotNo": r.lot, "castingNo": cast, "mfgMaterial": "A5052"}) };
        let mut cols: Map<String, Value> = Map::from_iter([
            ("設備名".into(), json!(self.lab.equipment)),
            ("表示順".into(), json!(self.ids.len() + 1)),
            ("種別".into(), json!(r.kind)),
            ("ロット番号".into(), json!(r.lot)),
            ("鋳造番号".into(), json!(cast)),
            ("予定名称".into(), json!(if r.kind == "設備停止" { "段取り替え" } else { "" })),
            ("明細JSON".into(), json!(detail.to_string())),
            ("見積分".into(), json!(r.minutes)),
            ("状態".into(), json!("予定")),
            ("有効".into(), json!(1)),
        ]);
        cols.extend(r.more.iter().map(|(k, v)| (k.to_string(), v.clone())));
        let names = cols.keys().map(|c| format!("[{c}]")).collect::<Vec<_>>().join(",");
        let sql = format!("INSERT INTO [作業予定] ({names}) VALUES ({})", vec!["?"; cols.len()].join(","));
        self.db.execute(&sql, params_from_iter(cols.values().map(sql_value))).expect("予定の1行");
        self.ids.insert(r.key.clone(), self.db.last_insert_rowid());
    }

    pub fn id(&self, key: &str) -> i64 {
        self.ids[key]
    }

    /// 実際の時刻（`[手入力実績JSON]`）を入れて完了にする。
    pub fn set_times(&self, key: &str, payload: &Value) {
        let sql = "UPDATE [作業予定] SET [手入力実績JSON]=?,[状態]='完了' WHERE [予定ID]=?";
        self.db.execute(sql, params![payload.to_string(), self.id(key)]).expect("実際の時刻");
    }

    /// 人が入れた開始・終了（製品の形にする所は製品の計算）。
    pub fn times(&self, key: &str, start: NaiveDateTime, minutes: i64) {
        let end = start + mins(minutes);
        let made = schedule_state::manual_payload(&json!(iso(start)), &json!(iso(end)), &json!(60), BY, PC, self.lab.now);
        self.set_times(key, &made.expect("時刻の形"));
    }

    /// 「始まった」の印（`[開始判定JSON]`）。もう始まっている行は変えない。
    pub fn set_flag(&self, key: &str, payload: &Value) {
        let sql = "UPDATE [作業予定] SET [開始判定JSON]=? WHERE [予定ID]=? AND ([開始判定JSON] IS NULL OR [開始判定JSON]='')";
        self.db.execute(sql, params![payload.to_string(), self.id(key)]).expect("開始の印");
    }

    pub fn started(&self, key: &str, when: NaiveDateTime) {
        self.set_flag(key, &json!({"at": minute(when), "by": BY, "pc": PC}));
    }

    fn spec(&self, now: NaiveDateTime, records: &[Value], equipment: &str) -> Value {
        let mut spec = json!({"shared": self.path, "master": self.lab.master_path, "equipment": equipment, "now": iso(now), "records": records,
               "hits": *self.lab.hits.borrow(), "conf": null, "defs": []});
        self.lab.given.borrow().iter().for_each(|(k, v)| spec[k] = v.clone());
        spec
    }

    pub fn expand(&self) -> Out {
        self.expand_with(self.lab.now, &[])
    }

    pub fn expand_with(&self, now: NaiveDateTime, records: &[Value]) -> Out {
        self.expand_on(&self.lab.equipment, now, records)
    }

    pub fn expand_on(&self, equipment: &str, now: NaiveDateTime, records: &[Value]) -> Out {
        let all = ask("expand", &[self.spec(now, records, equipment)]).expect("展開");
        let entries = all["entries"].as_array().expect("entries");
        let of = |id: i64| entries.iter().find(|e| e["id"] == json!(id) && e["unplanned"] != json!(true)).cloned();
        let rows = self.ids.iter().filter_map(|(k, id)| of(*id).map(|e| (k.clone(), e))).collect();
        Out { all, rows }
    }

    /// 行の「開始」「終了」で何を書くかを製品の計算に決めさせ、書く。断られたら理由。
    pub fn progress(&self, key: &str, action: &str, now: NaiveDateTime) -> Result<Value, String> {
        let p = ask("progress", &[self.spec(now, &[], &self.lab.equipment), json!({"id": self.id(key), "action": action})])?;
        let key_of = |id: &Value| self.ids.iter().find(|(_, i)| json!(i) == *id).map(|(k, _)| k.as_str()).expect("この表の行");
        let signed = |v: &Value| {
            let mut m = v.as_object().cloned().unwrap_or_default();
            m.extend([("by".into(), json!(BY)), ("pc".into(), json!(PC))]);
            Value::Object(m)
        };
        if p["flag"].is_object() {
            self.set_flag(key_of(&p["id"]), &signed(&p["flag"]));
        }
        if p["manual"].is_object() {
            self.set_times(key_of(&p["id"]), &signed(&p["manual"]));
        }
        if p["next"].is_object() {
            self.set_flag(key_of(&p["next"]["id"]), &signed(&json!({"at": p["next"]["at"]})));
        }
        Ok(p)
    }

    /// 厳密モードの開始を決めるだけ（書かない）。`target`: `id` か `lotNo`・`castingNo`・`mfgMaterial`。
    pub fn start(&self, records: &[Value], target: Value) -> Value {
        ask("start", &[self.spec(self.lab.now, records, &self.lab.equipment), target]).expect("開始の決め")
    }
}
