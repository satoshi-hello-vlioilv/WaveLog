//! 測定実績の一覧（`GET /api/measurement/actuals`・§9.794）と、その行をダッシュボードの写し（[`crate::dash_material`]）へ渡す側。
//!
//! 約束:
//!   * 行は[`crate::records_read::merged_rows`]。端末の中（IndexedDB）の途中経過は混ぜない（保存していない値が実績として紙に出る）
//!   * 現場日と直は[`crate::records_read::date_shift`]。代表時刻は作業開始 → 作業終了 → 更新時刻の順で、どれで決めたかを`workDateFrom`で言う
//!   * 記録に無い作業開始・作業終了は、その記録が当たった予定の行の実績で補い、出どころ（`timeFrom`）を言う（§9.631）
//!   * 測定値の本体は持たない（1件で数百KB）。読めない1件があっても一覧は出す（`readable`）
//!
//! 消した Python の`backend/actuals.py`の写しで、答えは凍結した試験表（`actuals`）で見張る。

use crate::load_factor::round_to;
use crate::pyish::{py_int_str, py_str, py_str_or_empty, py_strip, truthy};
use crate::schedule_calendar::Row;
use crate::schedule_state::parse_dt;
use crate::textnorm::normalize_equipment_name;
use crate::{datasource, master, mirror_service, query, records_read, report_block_read, schedule_repo, Ask, Reply};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const LIMIT_DEFAULT: i64 = 2000;
const LIMIT_MAX: i64 = 20_000;
/// 1回に頼める項目の数（全部返すと一覧1回で数MBになる）。
const FIELDS_MAX: usize = 400;
/// 一覧にも紙にも出さない、重い設定。
const HEAVY_SETTINGS: [&str; 3] = ["splitSourcesCache", "splitGroups", "measureScope"];
const TIME_FROM_RECORD: &str = "測定画面";
const TIME_FROM_PLAN: &str = "予定の実績";

pub type Item = Map<String, Value>;

pub(crate) fn get<'a>(m: &'a Item, k: &str) -> &'a Value {
    m.get(k).unwrap_or(&Value::Null)
}

fn sub<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(&Value::Null)
}

/// 最初の「在る」値（空の字・0・無しは飛ばす）。どれも無ければ空の字。
pub(crate) fn first(vs: &[&Value]) -> Value {
    vs.iter().find(|v| truthy(v)).map_or(json!(""), |v| (*v).clone())
}

fn nested(v: &Value) -> bool {
    v.is_object() || v.is_array()
}

/// 1階の辞書だけ写す（値が辞書・並びの物は落とす）。
fn flat(v: &Value) -> Item {
    v.as_object().into_iter().flatten().filter(|(_, x)| !nested(x)).map(|(k, x)| (k.clone(), x.clone())).collect()
}

fn dict(v: &Value) -> Value {
    if v.is_object() {
        v.clone()
    } else {
        json!({})
    }
}

/// 1件の抜粋（直・現場日はまだ入れない。設備ごとの勤務が要るため）。
fn extract(row: &Value) -> Item {
    let p = sub(row, "payload").as_str().and_then(|t| serde_json::from_str::<Value>(t).ok()).filter(Value::is_object);
    let p = p.unwrap_or_else(|| json!({}));
    let (basic, all) = (dict(sub(&p, "basic")), dict(sub(&p, "settings")));
    let mut settings = flat(&all);
    settings.retain(|k, _| k != "opData" && !HEAVY_SETTINGS.contains(&k.as_str()));
    let source = Some(flat(sub(&p, "source"))).filter(|m| !m.is_empty()).unwrap_or_else(|| flat(sub(sub(&p, "snapshot"), "source")));
    // 設備は使用設備（測定した端末の登録設備）を先に見る。共有の[設備]列も同じ意味なので、行の値がいちばん先
    let equipment =
        [sub(row, "equipment"), get(&settings, "registeredEquipment"), sub(&p, "registeredEquipment"), sub(&basic, "equipment")]
            .iter()
            .map(|v| py_strip(&py_str_or_empty(v)).to_string())
            .find(|s| !s.is_empty())
            .unwrap_or_default();
    let of = |k: &str| first(&[sub(row, k)]);
    let time = |k: &str| py_str_or_empty(sub(sub(&p, "workTime"), k));
    let v = json!({
        "id": of("id"), "equipment": equipment,
        "lotNo": first(&[sub(row, "lotNo"), sub(&basic, "lotNo")]),
        "inspectionNo": first(&[sub(row, "inspectionNo"), sub(&basic, "inspectionNo")]),
        "castingNo": first(&[sub(row, "castingNo"), sub(&basic, "castingNo")]),
        "status": first(&[sub(row, "status"), sub(&p, "status")]),
        "updatedAt": of("record_updated_at"), "updatedAtDb": of("updated_at"), "createdAt": of("created_at"),
        "createdBy": of("created_by"), "createdPc": of("created_pc"), "updatedBy": of("updated_by"), "updatedPc": of("updated_pc"),
        "workStart": time("startAt"), "workEnd": time("endAt"),
        "opData": dict(sub(&all, "opData")), "basic": basic, "settings": settings,
        // 記録に残っている値ぜんぶ。候補の一覧は帳票と同じ1か所（`report_block_read`）なので、ここは道が指す入れ物を足すだけ
        "mother": flat(sub(&p, "mother")), "product": flat(sub(&p, "product")), "qualityGrades": flat(sub(&p, "qualityGrades")),
        "source": source,
        // 「操業データが無い」と「読めなかった」を混ぜない
        "readable": truthy(&p),
    });
    v.as_object().cloned().unwrap_or_default()
}

/// 解いた抜粋の覚え（記録ID → 見かけ・抜粋）。更新日時かレコードの更新時刻が動いたら解き直す。
type Seen = HashMap<String, ((String, String), Arc<Item>)>;
static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

/// 記録の行 → 抜粋（記録IDの無い行は数えない）。
pub fn extract_all(records: &[Value]) -> Vec<Arc<Item>> {
    records.iter().filter(|r| truthy(sub(r, "id"))).map(extracted).collect()
}

/// いま見えている記録の抜粋。記録が変わっていなければ前の物（記録の中身は数十MBになるので、一覧を開くたびに運び直さない）。
fn current() -> Arc<Vec<Arc<Item>>> {
    type All = Option<(String, Arc<Vec<Arc<Item>>>)>;
    static ALL: Mutex<All> = Mutex::new(None);
    let mark = records_read::version_now();
    let mut g = ALL.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, items)) = g.as_ref().filter(|(old, _)| *old == mark) {
        return items.clone();
    }
    let items = Arc::new(extract_all(&records_read::merged_rows()));
    *g = Some((mark, items.clone()));
    items
}

fn extracted(row: &Value) -> Arc<Item> {
    let id = py_str_or_empty(sub(row, "id"));
    let mark = (py_str_or_empty(sub(row, "updated_at")), py_str_or_empty(sub(row, "record_updated_at")));
    let lock = || SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, item)) = lock().as_ref().and_then(|m| m.get(&id)).filter(|(old, _)| *old == mark) {
        return item.clone();
    }
    let item = Arc::new(extract(row));
    lock().get_or_insert_with(HashMap::new).insert(id, (mark, item.clone()));
    item
}

fn duration_min(start: &Value, end: &Value) -> Option<f64> {
    let at = |v: &Value| parse_dt(&py_str_or_empty(v)).ok().flatten(); // 読めない時刻は「分からない」（一覧ごと止めない）
    let us = (at(end)? - at(start)?).num_microseconds()?;
    (us >= 0).then(|| round_to(us as f64 / 60e6, 1))
}

/// 実績の1行: 抜粋（写さずに持つ）と、この問い合わせで決めた値（補った時刻・現場日・直…）。中身を写すのは出す行だけ（[`Found::full`]）。
pub struct Found {
    base: Arc<Item>,
    own: Item,
}

impl Found {
    fn get(&self, k: &str) -> &Value {
        self.own.get(k).unwrap_or_else(|| get(&self.base, k))
    }

    fn set(&mut self, k: &str, v: Value) {
        self.own.insert(k.into(), v);
    }

    pub fn full(&self) -> Item {
        let mut m = (*self.base).clone();
        m.extend(self.own.clone());
        m
    }
}

/// 記録に無い作業開始・作業終了を、当たった予定の行の実績で補う。
fn with_plan_times(item: &mut Found, times: &Map<String, Value>) {
    let t = times.get(&py_str_or_empty(item.get("id"))).unwrap_or(&Value::Null);
    let had = truthy(item.get("workStart")) || truthy(item.get("workEnd"));
    let mut filled = false;
    for (mine, theirs) in [("workStart", "start"), ("workEnd", "end")] {
        if !truthy(item.get(mine)) && truthy(sub(t, theirs)) {
            item.set(mine, sub(t, theirs).clone());
            filled = true;
        }
    }
    let from = first(&[sub(t, "from"), &json!(TIME_FROM_PLAN)]);
    let text = match (filled, had) {
        (true, false) => from,
        (true, true) => json!(format!("{TIME_FROM_RECORD}・{}", py_str(&from))),
        (false, true) => json!(TIME_FROM_RECORD),
        (false, false) => json!(""),
    };
    item.set("timeFrom", text);
}

fn with_shift(item: &mut Found, own: &[Row], global: &[Row]) -> Result<(), String> {
    let updated = first(&[item.get("updatedAt"), item.get("updatedAtDb")]);
    let cands = [(item.get("workStart").clone(), "start"), (item.get("workEnd").clone(), "end"), (updated, "updated")];
    let (at, from) = cands.into_iter().find(|(v, _)| truthy(v)).unwrap_or((json!(""), ""));
    let ds = records_read::date_shift(own, global, &py_str_or_empty(&at))?;
    item.set("durationMin", json!(duration_min(item.get("workStart"), item.get("workEnd"))));
    for k in ["workDate", "calDate", "shift", "shiftDayOffset"] {
        item.set(k, ds[k].clone());
    }
    let known = !ds["calDate"].is_null();
    item.set("workDateFrom", json!(if known { from } else { "" }));
    if known {
        item.set("refAt", at);
    }
    Ok(())
}

/// 絞り込み（空は制限なし）。
#[derive(Default)]
pub struct Query<'a> {
    pub equipment: &'a str,
    pub from: &'a str,
    pub to: &'a str,
    /// 太陽暦の日で切る（既定は現場歴の日）。
    pub calendar: bool,
    /// 記録ID → 予定の行の実績（[`crate::dash_material::plan_times`]）。渡すと記録に無い時刻を補う。
    pub times: Option<&'a Map<String, Value>>,
}

/// 記録の抜粋 → 実績の行（新しい順）。`shifts` は設備の勤務の行（空の名前＝全設備の既定）。
pub fn rows_from(records: &[Arc<Item>], shifts: &dyn Fn(&str) -> Vec<Row>, q: &Query) -> Result<Vec<Found>, String> {
    let want = Some(py_strip(q.equipment)).filter(|e| !e.is_empty()).map(|e| normalize_equipment_name(&json!(e)));
    let global = shifts("");
    let mut memo: HashMap<String, Vec<Row>> = HashMap::new();
    let mut out: Vec<Found> = Vec::new();
    for seen in records {
        if want.as_ref().is_some_and(|w| normalize_equipment_name(get(seen, "equipment")) != *w) {
            continue;
        }
        let mut item = Found { base: seen.clone(), own: Item::new() };
        if let Some(t) = q.times {
            with_plan_times(&mut item, t);
        }
        let eq = py_str_or_empty(item.get("equipment"));
        let own = memo.entry(eq.clone()).or_insert_with(|| shifts(&eq));
        with_shift(&mut item, own, &global)?;
        let day = py_str_or_empty(item.get(if q.calendar { "calDate" } else { "workDate" }));
        // 日の分からない行は、期間を決めたら出さない
        if (!q.from.is_empty() && (day.is_empty() || *day < *q.from)) || (!q.to.is_empty() && (day.is_empty() || *day > *q.to)) {
            continue;
        }
        out.push(item);
    }
    out.sort_by_cached_key(|x| std::cmp::Reverse((py_str_or_empty(x.get("refAt")), py_str_or_empty(x.get("id")))));
    Ok(out)
}

/// いま見えている記録の実績の行。勤務体系を引けないときは直を当てずに出す。
pub fn rows(q: &Query) -> Result<Vec<Found>, String> {
    let c = datasource::dbs().and_then(|d| master::open(&d.master_path).ok());
    let shifts = |eq: &str| c.as_ref().and_then(|c| schedule_repo::shift_rows(c, &json!(eq)).ok()).unwrap_or_default();
    rows_from(&current(), &shifts, q)
}

// ---- 記録した値の候補と、その値 ----------------------------------------------------------------------------------------

/// 測定値の本体や分割の控えから**作る**値の群。作り方は測定画面にしか無いので一覧では扱わない（落としたことは注記が言う）。
const DERIVED_MARKS: [&str; 2] = ["測定した値の統計", "子ロット"];
/// 群の使い方（§9.630）: input＝測定画面で入れた値／calc＝それから作った値／どれでもなければ joined＝仕掛・品質から写しただけの値。
/// 並びと既定で出すかは画面がこれで決める。
const GROUP_USE: [(&str, &str); 4] = [("準備で決めた値", "input"), ("操業データ", "input"), ("作業時間", "input"), ("計算した値", "calc")];

fn group_use(name: &str) -> &'static str {
    GROUP_USE.iter().find(|(mark, _)| name.starts_with(mark)).map_or("joined", |(_, u)| u)
}

/// 帳票の候補（`doc`）→ 実績の一覧に出せる候補（群ごと）・仕掛の列の呼び名・落とした群の注記。
pub fn catalog_from(doc: &Value) -> Value {
    let (mut groups, mut dropped) = (Vec::new(), Vec::new());
    for g in sub(doc, "groups").as_array().into_iter().flatten() {
        let name = py_str_or_empty(sub(g, "group"));
        if DERIVED_MARKS.iter().any(|m| name.contains(m)) {
            dropped.push(name);
            continue;
        }
        let mut g = g.clone();
        g["use"] = json!(group_use(&name));
        groups.push(g);
    }
    let note = "は測定値そのものから**その場で計算する値**なので、一覧では扱いません（帳票では出せます）。";
    let note = if dropped.is_empty() { String::new() } else { format!("{} {note}", dropped.join("・")) };
    let lot = Some(sub(doc, "lotFields")).filter(|v| truthy(v)).cloned().unwrap_or_else(|| json!([]));
    json!({"groups": groups, "dropped": dropped, "lotFields": lot, "droppedNote": note})
}

/// いまの候補。読めなければ候補が減るだけ（一覧は出す）。
pub fn catalog(equipment: &str) -> Value {
    let doc = report_block_read::catalog_doc(equipment).unwrap_or_else(|e| {
        eprintln!("実績の列の候補を取れません（候補が減るだけ）: {e:?}");
        json!({})
    });
    catalog_from(&doc)
}

/// 「頭を落とした残り全部で1つの鍵」の道 → 抜粋の中の入れ物（列の名前に`.`があっても割らない・§9.285）。
const FLAT_BOXES: [(&str, &str); 3] = [("source.", "source"), ("qualityGrades.", "qualityGrades"), ("settings.opData.", "opData")];

fn dig(item: &Item, path: &str) -> Value {
    if let Some((rest, bag)) = FLAT_BOXES.iter().find_map(|(head, bag)| Some((path.strip_prefix(head)?, bag))) {
        return sub(get(item, bag), rest).clone();
    }
    let mut parts = path.split('.');
    let top = get(item, parts.next().unwrap_or_default());
    parts.fold(top, |v, k| sub(v, k)).clone()
}

/// `calc.*`（いくつかの値から作る物）。
fn calc(item: &Item, key: &str) -> Value {
    let st = get(item, "settings");
    let with_unit = |v: &Value, unit: &str| {
        if v.is_null() || v == "" {
            json!("")
        } else {
            json!(format!("{}{unit}", py_str(v)))
        }
    };
    match key {
        "coilStop" => first(&[sub(st, "coilStop"), sub(st, "innerTape")]),
        "crewSize" => with_unit(sub(st, "crewSize"), "名班"),
        "workDuration" => with_unit(get(item, "durationMin"), "分"),
        "equipment" | "workStart" | "workEnd" | "status" | "updatedAt" => first(&[get(item, key)]),
        _ => json!(""),
    }
}

/// 1つの道の値（知らない道・入れ子は空の字）。
pub fn field_value(item: &Item, path: &str) -> Value {
    let v = path.strip_prefix("calc.").map_or_else(|| dig(item, path), |k| calc(item, k));
    if v.is_null() || nested(&v) {
        json!("")
    } else {
        v
    }
}

/// 頼まれた道ぶんの値だけ。
pub fn field_values(item: &Item, paths: &[String]) -> Item {
    paths.iter().filter(|p| !p.is_empty()).map(|p| (p.clone(), field_value(item, p))).collect()
}

// ---- 口 --------------------------------------------------------------------------------------------------------------

/// `GET /api/measurement/actuals`。切ったことと件数を必ず返す（画面が「期間を狭めてください」と書く）。
pub fn actuals_get(ask: &Ask) -> Reply {
    let arg = |k: &str| py_strip(&query::get(ask.query, k).unwrap_or_default()).to_string();
    let (eq, from, to) = (arg("equipment"), arg("from"), arg("to"));
    let calendar = arg("basis") == "cal";
    let limit = py_int_str(&arg("limit")).unwrap_or(LIMIT_DEFAULT).clamp(1, LIMIT_MAX);
    let fields: Vec<String> = serde_json::from_str::<Vec<Value>>(&arg("fields"))
        .unwrap_or_default()
        .iter()
        .map(py_str_or_empty)
        .filter(|p| !p.is_empty())
        .take(FIELDS_MAX)
        .collect();
    mirror_service::service().refresh_records(false);
    let times = crate::dash_material::plan_times();
    let found = match rows(&Query { equipment: &eq, from: &from, to: &to, calendar, times: Some(&times) }) {
        Ok(v) => v,
        Err(e) => return Reply::json(500, &json!({"error": format!("実績データを読めませんでした: {e}")})),
    };
    let total = found.len();
    let mut items: Vec<Item> = found.iter().take(limit as usize).map(Found::full).collect();
    if !fields.is_empty() {
        for x in &mut items {
            let v = field_values(x, &fields);
            x.insert("fields".into(), Value::Object(v));
        }
    }
    let cat = catalog(&eq);
    let mut body = json!({"ok": true, "count": items.len(), "total": total, "truncated": total > limit as usize, "limit": limit,
                          "basis": if calendar { "cal" } else { "work" }, "lotFields": cat["lotFields"], "fieldCatalog": cat["groups"],
                          "fieldNote": cat["droppedNote"], "equipment": eq, "from": from, "to": to});
    body["items"] = Value::Array(items.into_iter().map(Value::Object).collect()); // 写さずに渡す（全件で数MB）
    records_read::tell_missing(&mut body, &eq);
    Reply::json(200, &body)
}
