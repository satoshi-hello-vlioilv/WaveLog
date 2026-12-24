//! 測定の記録（実績）の索引と、予定の行への配り方（P5(b)・§9.685）。
//!
//! 消した `backend/schedule_calc.py` の「実績突合」のうち、**記録の行と予定の行だけで決まる部分**
//! （`normalize_match_key`・`_build_actual_index`・`record_finished`・`_record_at`／`_record_end`・`assign_actuals`・`match_actual`）を
//! 同じ手順で答える。ファイル・共有・「いま」を読まない。
//!
//! 索引は「鍵 → 最新の記録（＋時刻順の全記録 `history`）」。JSON には**鍵の初出の順に並べた配列**で出す（Python の dict の並びと同じ）。
//! 鍵は（ロット番号・鋳造番号・製造材質）を `normalize_match_key` で畳んだ3つの字。

use crate::pyish::{py_str_or_empty, py_strip, take_chars, truthy};
use crate::record_facts::payload_of;
use serde_json::{json, Map, Value};
use std::cmp::Ordering;
use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;

pub type Key = [String; 3];

/// 完了とみなす記録の状態（`RECORD_FINISHED_STATUSES`）。
pub const RECORD_FINISHED_STATUSES: [&str; 2] = ["完了", "測定値NG"];

/// 突合の鍵の1項目（NFKC → 前後の空白を除く → 大文字）。
pub fn normalize_match_key(value: &Value) -> String {
    let s: String = py_str_or_empty(value).nfkc().collect();
    py_strip(&s).to_uppercase()
}

/// 索引の1件（鍵・最新の記録・時刻順の全記録）。
pub struct Entry {
    pub key: Key,
    pub latest: Value,
    pub history: Vec<Value>,
}

/// 索引。並びは鍵の初出の順（`Deref` で並びとして読める）、1件を引くのは [`Index::find`]。
#[derive(Default)]
pub struct Index {
    entries: Vec<Entry>,
    at: HashMap<Key, usize>,
}

impl Index {
    pub fn find(&self, key: &Key) -> Option<&Entry> {
        self.at.get(key).map(|&i| &self.entries[i])
    }
}

impl std::ops::Deref for Index {
    type Target = [Entry];
    fn deref(&self) -> &[Entry] {
        &self.entries
    }
}

fn get<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(&Value::Null)
}

/// `str(a or b or c or '')`（最初の真の値の字）。
fn first_text(vs: &[&Value]) -> String {
    vs.iter().find(|v| truthy(v)).map_or(String::new(), |v| crate::pyish::py_str(v))
}

fn strip_text(vs: &[&Value]) -> String {
    py_strip(&first_text(vs)).to_string()
}

fn or_empty_obj(v: &Value) -> Value {
    if truthy(v) {
        v.clone()
    } else {
        json!({})
    }
}

fn or_none(v: &Value) -> Value {
    if truthy(v) {
        v.clone()
    } else {
        Value::Null
    }
}

/// 記録の始まり（開始の打刻 → 入力を始めた時刻 → 更新）。比べるのは字の並び（ISO）。
pub fn record_at(a: &Value) -> String {
    take_chars(&first_text(&[get(a, "startAt"), get(a, "createdAt"), get(a, "updatedAt")]), 19).replace(' ', "T")
}

/// この記録はもう終わっているか。終了時刻が無くても状態が完了なら終わり。
pub fn record_finished(a: &Value) -> bool {
    if !truthy(a) {
        return false;
    }
    if truthy(get(a, "endAt")) {
        return true;
    }
    let st = py_str_or_empty(get(a, "status"));
    RECORD_FINISHED_STATUSES.contains(&py_strip(&st))
}

/// 記録の終わり（終わっていなければ ''）。
pub fn record_end(a: &Value) -> String {
    if !record_finished(a) {
        return String::new();
    }
    take_chars(&first_text(&[get(a, "endAt"), get(a, "updatedAt")]), 19).replace(' ', "T")
}

/// 測定データの行（`payload` は JSON の字）から索引を作る。読めない行・3項目が欠けた行は突合の対象にしない。
pub fn build_actual_index(rows: &[Value]) -> Index {
    index_of(rows, &rows.iter().map(payload_of).collect::<Vec<_>>())
}

/// [`build_actual_index`] の、読み終えた記録の中身（行と同じ並び）から作る版（中身を読むのは [`crate::record_facts`]）。
pub fn index_of(rows: &[Value], payloads: &[Option<Value>]) -> Index {
    let mut hist: Vec<(Key, Vec<Value>)> = Vec::new();
    let mut at: HashMap<Key, usize> = HashMap::new();
    for (row, payload) in rows.iter().zip(payloads) {
        let Some(payload) = payload else { continue };
        let basic = or_empty_obj(get(payload, "basic"));
        let text = |k: &str| py_strip(&py_str_or_empty(get(&basic, k))).to_string();
        let (lot, casting, material) = (text("lotNo"), text("castingNo"), text("mfgMaterial"));
        if lot.is_empty() || casting.is_empty() || material.is_empty() {
            continue;
        }
        let key: Key = [normalize_match_key(&json!(lot)), normalize_match_key(&json!(casting)), normalize_match_key(&json!(material))];
        let updated_at = {
            let u = get(row, "updated_at");
            if truthy(u) {
                u.clone()
            } else {
                json!("")
            }
        };
        let work_time = or_empty_obj(get(payload, "workTime"));
        let settings = or_empty_obj(get(payload, "settings"));
        let id = row.get("id").cloned().unwrap_or_else(|| json!(""));
        let mut a = Map::new();
        a.insert("id".into(), id);
        a.insert("startAt".into(), or_none(get(&work_time, "startAt")));
        a.insert("endAt".into(), or_none(get(&work_time, "endAt")));
        a.insert("updatedAt".into(), updated_at);
        a.insert(
            "equipment".into(),
            json!(strip_text(&[get(&settings, "registeredEquipment"), get(payload, "registeredEquipment"), get(row, "equipment")])),
        );
        a.insert("status".into(), json!(strip_text(&[get(row, "status"), get(payload, "status")])));
        a.insert("basic".into(), basic.clone());
        a.insert("key".into(), json!(key));
        a.insert("createdBy".into(), json!(strip_text(&[get(payload, "createdBy"), get(row, "created_by")])));
        a.insert("createdPc".into(), json!(strip_text(&[get(payload, "createdPc"), get(row, "created_pc")])));
        a.insert("updatedBy".into(), json!(strip_text(&[get(row, "updated_by")])));
        a.insert("updatedPc".into(), json!(strip_text(&[get(row, "updated_pc")])));
        a.insert("createdAt".into(), json!(strip_text(&[get(payload, "createdAt"), get(row, "created_at")])));
        let a = Value::Object(a);
        match at.get(&key) {
            Some(&i) => hist[i].1.push(a),
            None => {
                at.insert(key.clone(), hist.len());
                hist.push((key, vec![a]));
            }
        }
    }
    let entries = hist
        .into_iter()
        .map(|(key, mut lst)| {
            // 時刻の順（同じ並びのものは入れた順のまま＝安定な並べ替え）
            lst.sort_by(|x, y| {
                record_at(x).cmp(&record_at(y)).then_with(|| text_of(get(x, "updatedAt")).cmp(&text_of(get(y, "updatedAt"))))
            });
            let mut latest = &lst[0];
            for a in &lst[1..] {
                if text_of(get(a, "updatedAt")) > text_of(get(latest, "updatedAt")) {
                    latest = a;
                }
            }
            Entry { key, latest: latest.clone(), history: lst }
        })
        .collect();
    Index { entries, at }
}

fn text_of(v: &Value) -> String {
    py_str_or_empty(v)
}

/// 同じ鍵の予定の行が2本以上・記録が2件以上でも、**1件の記録は1本の予定の行にだけ**当てる（§9.612）。
///
/// `plans`: （予定ID・鍵・入れた時刻 ISO）。戻り値: 予定ID → 記録。
/// その予定の行を入れる前に終わっていた記録は当てない／当てられる行のうち記録の始まりより前に入れた最後の行へ
/// （無ければ当てられる最初の行）／行は当たった記録のうち最新のものを持つ。予定IDは整数（Python の並べ替えは同じ型の中だけ）。
pub fn assign_actuals<'a>(index: &'a Index, plans: &[(i64, Key, String)]) -> Vec<(i64, &'a Value)> {
    let mut by_key: Vec<(&'a Entry, Vec<(String, i64)>)> = Vec::new();
    let mut seen: HashMap<&Key, usize> = HashMap::new();
    for (pid, key, created) in plans {
        let Some(entry) = index.find(key) else { continue };
        let slot = *seen.entry(key).or_insert(by_key.len());
        if slot == by_key.len() {
            by_key.push((entry, Vec::new()));
        }
        by_key[slot].1.push((take_chars(created, 19).replace(' ', "T"), *pid));
    }
    let mut out: Vec<(i64, &'a Value)> = Vec::new();
    for (entry, mut group) in by_key {
        group.sort();
        for a in &entry.history {
            let (end, at) = (record_end(a), record_at(a));
            let ok: Vec<&(String, i64)> = group.iter().filter(|(c, _)| !(!end.is_empty() && !c.is_empty() && end < *c)).collect();
            if ok.is_empty() {
                continue;
            }
            let before: Vec<&&(String, i64)> = ok.iter().filter(|(c, _)| c.is_empty() || *c <= at).collect();
            let pid = before.last().map_or(ok[0].1, |p| p.1);
            match out.iter_mut().find(|(p, _)| *p == pid) {
                Some(slot) => {
                    if text_of(get(a, "updatedAt")).cmp(&text_of(get(slot.1, "updatedAt"))) != Ordering::Less {
                        slot.1 = a;
                    }
                }
                None => out.push((pid, a)),
            }
        }
    }
    out
}

/// 3項目で記録を探す（どれかが空なら無い）。
pub fn match_actual<'a>(index: &'a Index, lot: &Value, casting: &Value, material: &Value) -> Option<&'a Value> {
    let t = |v: &Value| py_strip(&py_str_or_empty(v)).to_string();
    if t(lot).is_empty() || t(casting).is_empty() || t(material).is_empty() {
        return None;
    }
    let key: Key = [normalize_match_key(lot), normalize_match_key(casting), normalize_match_key(material)];
    index.find(&key).map(|e| &e.latest)
}

/// 索引を JSON へ（鍵の初出の順・最新の記録に `history` を足した形＝Python の `dict(latest, history=lst)`）。
pub fn index_json(index: &Index) -> Value {
    Value::Array(
        index
            .iter()
            .map(|e| {
                let mut m = e.latest.as_object().cloned().unwrap_or_default();
                m.insert("history".into(), Value::Array(e.history.clone()));
                Value::Object(m)
            })
            .collect(),
    )
}
