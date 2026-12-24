//! 完了突合の「仕掛にまだあるか／相手に当たるか」を引く側（消した `backend/actual_match.py` の `_load`・`plan_values`・`_in_work`・
//! `_find_right`・P5(u)・§9.704）。**開いた1ファイルから突合キー→行の索引を作る**所と、**索引を引く所**を Rust にも作る。
//!
//! 読む先の決め方（設備ごとのファイル・版の控え）は呼び手が渡す（[`Cached`]）。
//! 答えは凍結した試験表（`schedule_source`）で見張る。DATETIME の列を `datetime` へ直していた Python と違い、ここは字のまま読む
//! （試験表には日時の列を入れない・突合キーに日時の列が来たときの字の違いは見ていない）。

use crate::actual_lookup::{Why, CODE_AMBIGUOUS, CODE_KEYS, CODE_READ};
use crate::pyish::{py_str, py_str_or_none_empty, py_strip, truthy};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::btree_map::Entry;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use unicode_normalization::UnicodeNormalization;

/// 同じ鍵が2行以上あった印（相手の行の索引の中・`first` の側で外して返す）。
pub const DUP: &str = "\0重なり";
/// 同じ鍵が2行以上あるとき「どれとも決めない」（仕掛の行を引くとき）。
pub const UNIQUE_ROWS: &str = "unique";

/// 索引の1件。`Present`＝あるだけ（仕掛の見張り）・`Row`＝中身つき・`Ambiguous`＝1行に決まらない（Python の `None`）。
/// `Stored`＝中身はまだ読んでいない（読むのは当たった1行だけ・§9.829。仕掛は数千行×200列あり、全部組むと突合のほとんどの時間を使う）。
#[derive(Clone)]
pub enum Slot {
    Present,
    Row(Map<String, Value>),
    Stored { table: Arc<Stored>, rowid: i64, dup: bool },
    Ambiguous,
}

impl Slot {
    /// 行の中身（全列）。同じ鍵が2行以上あった印（[`DUP`]）も付ける。
    pub fn row(&self) -> Option<Map<String, Value>> {
        match self {
            Slot::Row(m) => Some(m.clone()),
            Slot::Stored { table, rowid, dup } => table.row(*rowid).map(|mut m| {
                if *dup {
                    m.insert(DUP.to_string(), json!(true));
                }
                m
            }),
            Slot::Present | Slot::Ambiguous => None,
        }
    }
}

/// 開いたままの相手の表（索引を使うあいだだけ）。
pub struct Stored {
    conn: Mutex<Connection>,
    sql: String,
    columns: Vec<String>,
}

impl Stored {
    fn row(&self, rowid: i64) -> Option<Map<String, Value>> {
        let c = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut st = c.prepare_cached(&self.sql).ok()?;
        let cells = |r: &rusqlite::Row| {
            let one = |(i, n): (usize, &String)| Ok((n.clone(), crate::master::cell_value(r.get_ref(i)?)));
            self.columns.iter().enumerate().map(one).collect::<rusqlite::Result<_>>()
        };
        st.query_row([rowid], cells).ok()
    }
}

/// 行番号の列の呼び名（同じ名前の列を自分で持つ表では、持っていないほうを使う）。
fn rowid_name(columns: &[String]) -> &'static str {
    ["rowid", "_rowid_", "oid"].into_iter().find(|n| !columns.iter().any(|c| c.eq_ignore_ascii_case(n))).unwrap_or("rowid")
}
pub type Index = BTreeMap<Vec<String>, Slot>;

/// 読めない・当てられない理由。`why` は Python の `Why`（種類つき）、`plain` は字だけ（種類は呼ぶ側が「読めない」にする）。
#[derive(Clone, Debug, PartialEq)]
pub enum Err {
    Why(Why),
    Plain(String),
}

impl Err {
    pub fn truthy(&self) -> bool {
        match self {
            Err::Why(w) => !w.text.is_empty(),
            Err::Plain(s) => !s.is_empty(),
        }
    }
}

/// 読んだ結果（索引・使えた列名の並び・理由）。
pub type Loaded = (Index, Vec<String>, Option<Err>);

/// 版が同じなら読み直さない控え（呼び手の仕事）。引数は（データソースの鍵・表・突合キーの列名・中身も残すか・設備）。
pub trait Cached {
    fn cached(&self, key: &str, table: &Value, key_names: &[String], want_rows: bool, equipment: &str) -> Arc<Loaded>;
}

/// 突合のための正規化（`norm_value`・全角半角・大小・前後の空白）。
pub fn norm_value(v: &Value) -> String {
    let s = py_str_or_none_empty(v);
    py_strip(&s.nfkc().collect::<String>()).to_uppercase()
}

/// 列名の正規化（`norm_name`）。
pub fn norm_name(s: &str) -> String {
    py_strip(&s.nfkc().collect::<String>()).to_lowercase()
}

/// 列名を1つ引く（`_pick_column`・完全一致 → 正規化一致。部分一致はしない）。
fn pick_column(columns: &[String], name: &str) -> Option<String> {
    if columns.iter().any(|c| c == name) {
        return Some(name.to_string());
    }
    let mut m: BTreeMap<String, &String> = BTreeMap::new();
    for c in columns {
        m.insert(norm_name(c), c); // 同じ名前は後が前を置き換える（辞書の作り方と同じ）
    }
    m.get(&norm_name(name)).map(|c| (*c).clone())
}

/// 読む表を決める（`_table_of`）。書いてあればそれ（無ければ空）・無ければ既定の表→先頭（表の名前は大小を無視した並び）。
fn table_of(preferred: &Value, want: &Value, c: &Connection) -> String {
    let Ok(mut st) = c.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'") else {
        return String::new();
    };
    let Ok(rows) = st.query_map([], |r| r.get::<_, String>(0)) else { return String::new() };
    let mut names: Vec<String> = rows.filter_map(Result::ok).filter(|n| !n.is_empty()).collect();
    names.sort_by_key(|n| caseless::default_case_fold_str(n));
    names.dedup();
    if names.is_empty() {
        return String::new();
    }
    let want = py_strip(&if truthy(want) { py_str(want) } else { String::new() }).to_string();
    if !want.is_empty() {
        return if names.contains(&want) { want } else { String::new() };
    }
    let pref = if truthy(preferred) { py_str(preferred) } else { String::new() };
    if names.contains(&pref) {
        pref
    } else {
        names[0].clone()
    }
}

/// 開いた1ファイルから突合キー→行の索引を作る（`_load` の本体）。`preferred` は既定の表・`table` は定義に書いた表。
/// `want_rows` が無ければ「あるか」だけ。読むのは鍵の列だけで、行の中身は [`Slot::row`] が当たった行だけ読む。
/// 読めない（開けない・失敗）理由の字は Python の例外の言葉なので呼び手が決める（ここは表と列の理由だけ）。
pub fn load_index(c: Connection, preferred: &Value, table: &Value, key_names: &[String], want_rows: Option<&str>) -> Loaded {
    let failed = |text: String| (Index::new(), Vec::new(), Some(Err::Plain(text)));
    let t = table_of(preferred, table, &c);
    if t.is_empty() {
        return failed(if truthy(table) {
            format!("表「{}」がありません。", py_str(table))
        } else {
            "ファイルは開けましたが、表が1つもありません。".to_string()
        });
    }
    let columns = crate::master::columns(&c, &t).unwrap_or_default();
    let used: Vec<(String, String)> = key_names.iter().filter_map(|n| pick_column(&columns, n).map(|col| (n.clone(), col))).collect();
    if used.is_empty() {
        return failed(format!("突合キーの列が1つも見つかりません（探した名前: {}）。", key_names.join("／")));
    }
    let q = |n: &str| format!("[{}]", n.replace(']', "]]"));
    let list = |names: &mut dyn Iterator<Item = &String>| names.map(|n| q(n)).collect::<Vec<_>>().join(",");
    let (id, from, n) = (rowid_name(&columns), q(&t), used.len());
    // 同じ鍵の「最初の1行」は表の並びで決まる
    let sql = format!("SELECT {},{id} FROM {from} ORDER BY {id}", list(&mut used.iter().map(|(_, col)| col)));
    let read = || -> rusqlite::Result<Vec<(Vec<String>, i64)>> {
        let mut st = c.prepare(&sql)?;
        let key = |r: &rusqlite::Row, i: usize| Ok(norm_value(&crate::master::cell_value(r.get_ref(i)?)));
        let rows = st.query_map([], |r| Ok(((0..n).map(|i| key(r, i)).collect::<rusqlite::Result<_>>()?, r.get(n)?)))?;
        Ok(rows.flatten().collect())
    };
    let Ok(keys) = read() else { return failed("読み込みに失敗しました".into()) };
    let sql = format!("SELECT {} FROM {from} WHERE {id}=?", list(&mut columns.iter()));
    let table = Arc::new(Stored { conn: Mutex::new(c), sql, columns });
    let mut index = Index::new();
    for (k, rowid) in keys.into_iter().filter(|(k, _)| !k.iter().any(String::is_empty)) {
        let new = match want_rows {
            None => Slot::Present,
            Some(_) => Slot::Stored { table: table.clone(), rowid, dup: false },
        };
        match index.entry(k) {
            Entry::Vacant(e) => drop(e.insert(new)),
            Entry::Occupied(mut e) => match (want_rows, e.get_mut()) {
                (Some(UNIQUE_ROWS), slot) => *slot = Slot::Ambiguous,
                (Some(_), Slot::Stored { dup, .. }) => *dup = true,
                _ => {}
            },
        }
    }
    (index, used.into_iter().map(|(n, _c)| n).collect(), None)
}

fn is_blank(v: Option<&Value>) -> bool {
    matches!(v, None | Some(Value::Null)) || v == Some(&json!(""))
}

/// 予定の側の値（`plan_values`）。明細 → 予定の行の列 → いまの仕掛の行（`work_row`・必要になったときに1回だけ呼ぶ）の順。
/// 1つでも空なら None——足りない鍵で突き合わせない。
pub fn plan_values(
    detail: &Value,
    plan_row: &Value,
    key_names: &[String],
    work_row: &mut dyn FnMut() -> Option<Map<String, Value>>,
) -> Option<Vec<String>> {
    let empty = Map::new();
    let detail = detail.as_object().unwrap_or(&empty);
    let prow = if truthy(plan_row) { plan_row.as_object().unwrap_or(&empty) } else { &empty };
    let fallback = |name: &str| match name {
        "ロット番号" => prow.get("lotNo"),
        "検査番号" => prow.get("inspectionNo"),
        "鋳造番号" => prow.get("castingNo"),
        _ => None,
    };
    let norm_detail: BTreeMap<String, &Value> = detail.iter().map(|(k, v)| (norm_name(k), v)).collect();
    let mut work: Option<Map<String, Value>> = None;
    let mut out = Vec::new();
    for name in key_names {
        let mut v: Option<Value> = detail.get(name).cloned();
        if is_blank(v.as_ref()) {
            v = norm_detail.get(&norm_name(name)).map(|x| (*x).clone());
        }
        if is_blank(v.as_ref()) {
            v = fallback(name).cloned();
        }
        if is_blank(v.as_ref()) {
            let w = work.get_or_insert_with(|| work_row().unwrap_or_default());
            v = w.get(name).cloned();
            if is_blank(v.as_ref()) {
                let nw: BTreeMap<String, &Value> = w.iter().map(|(k, x)| (norm_name(k), x)).collect();
                v = nw.get(&norm_name(name)).map(|x| (*x).clone());
            }
        }
        let s = norm_value(&v.unwrap_or(Value::Null));
        if s.is_empty() {
            return None;
        }
        out.push(s);
    }
    Some(out)
}

/// 予定の側で値の無い鍵を名指しする理由（`_keys_why`）。
fn keys_why(detail: &Value, plan_row: &Value, names: &[String], work_row: &mut dyn FnMut() -> Option<Map<String, Value>>) -> Why {
    let lack: Vec<String> =
        names.iter().filter(|n| plan_values(detail, plan_row, std::slice::from_ref(*n), work_row).is_none()).cloned().collect();
    let shown = if lack.is_empty() { names.to_vec() } else { lack.clone() };
    Why {
        text: format!("予定のロットに「{}」の値がありません（予定へ入れたときの写しにも、いまの仕掛の行にも）。", shown.join("」「")),
        code: CODE_KEYS.to_string(),
        names: shown,
    }
}

fn side_keys(d: &Value, side: &str) -> Vec<String> {
    d.get("keys")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter(|k| truthy(k.get(side).unwrap_or(&Value::Null))).map(|k| py_str(&k[side])).collect())
        .unwrap_or_default()
}

/// 理由の決め方（`err if isinstance(err, Why) else Why(err or 既定, READ)`）。`Why` は字が空でもそのまま返す（Python と同じ）。
fn to_why(e: Option<Err>, default: &str) -> Why {
    match e {
        Some(Err::Why(w)) => w,
        Some(Err::Plain(s)) if !s.is_empty() => Why { text: s, code: CODE_READ.to_string(), names: vec![] },
        _ => Why { text: default.to_string(), code: CODE_READ.to_string(), names: vec![] },
    }
}

/// 仕掛にまだあるか（`_in_work`）: （ある／無い／分からない・理由）。分からないときは呼ぶ側が状態を動かさない。
pub fn in_work(
    work_key: &str,
    d: &Value,
    detail: &Value,
    plan_row: &Value,
    cached: &dyn Cached,
    work_row: &mut dyn FnMut() -> Option<Map<String, Value>>,
) -> (Option<bool>, Why) {
    let names = side_keys(d, "left");
    if names.is_empty() {
        return (None, Why { text: "突合キーが登録されていません。".into(), code: CODE_KEYS.into(), names: vec![] });
    }
    let loaded = cached.cached(work_key, d.get("leftTable").unwrap_or(&Value::Null), &names, false, "");
    let (index, used, err) = &*loaded;
    if err.as_ref().is_some_and(Err::truthy) || used.is_empty() {
        return (None, to_why(err.clone(), "仕掛に突合キーの列がありません。"));
    }
    match plan_values(detail, plan_row, used, work_row) {
        None => (None, keys_why(detail, plan_row, used, work_row)),
        Some(k) => (Some(index.contains_key(&k)), Why::default()),
    }
}

/// 相手のデータで探す（`_find_right`）: （当たった行・使った列・理由）。同じ鍵が2件以上なら `multi`（`first`＝最初の1行・`blank`＝決めない）に従う。
pub fn find_right(
    d: &Value,
    detail: &Value,
    plan_row: &Value,
    cached: &dyn Cached,
    work_row: &mut dyn FnMut() -> Option<Map<String, Value>>,
) -> (Value, Vec<String>, Why) {
    let right_key = if truthy(d.get("right").unwrap_or(&Value::Null)) { py_str(&d["right"]) } else { String::new() };
    let why = |text: &str, code: &str| Why { text: text.into(), code: code.into(), names: vec![] };
    if right_key.is_empty() {
        return (Value::Null, vec![], why("相手のデータソースが登録されていません。", CODE_READ));
    }
    let names = side_keys(d, "right");
    if names.is_empty() {
        return (Value::Null, vec![], why("突合キーが登録されていません。", CODE_KEYS));
    }
    let equipment = plan_row
        .as_object()
        .filter(|_| truthy(plan_row))
        .and_then(|m| m.get("equipment"))
        .filter(|v| truthy(v))
        .map(py_str)
        .unwrap_or_default();
    let loaded = cached.cached(&right_key, d.get("rightTable").unwrap_or(&Value::Null), &names, true, py_strip(&equipment));
    let (index, used, err) = &*loaded;
    if err.as_ref().is_some_and(Err::truthy) || used.is_empty() {
        return (Value::Null, vec![], to_why(err.clone(), "相手に突合キーの列がありません。"));
    }
    // 予定の側の値は左の列名で取り、右の並びへ直す（左右で名前が違ってよい）。
    let mut pairs: Vec<(String, String)> = Vec::new();
    for k in d.get("keys").and_then(Value::as_array).cloned().unwrap_or_default() {
        let side = |s: &str| if truthy(k.get(s).unwrap_or(&Value::Null)) { py_str(&k[s]) } else { String::new() };
        let (l, r) = (side("left"), side("right"));
        match pairs.iter_mut().find(|(pl, _)| *pl == l) {
            Some(p) => p.1 = r,
            None => pairs.push((l, r)),
        }
    }
    let mut back: Vec<(String, String)> = Vec::new(); // 右 → 左（最初の左を残す）
    for (l, r) in &pairs {
        if !back.iter().any(|(br, _)| br == r) {
            back.push((r.clone(), l.clone()));
        }
    }
    let want_left: Vec<String> = used.iter().map(|n| back.iter().find(|(br, _)| br == n).map_or(n.clone(), |(_, l)| l.clone())).collect();
    let Some(k) = plan_values(detail, plan_row, &want_left, work_row) else {
        let w = keys_why(detail, plan_row, &want_left, work_row);
        return (Value::Null, used.clone(), w);
    };
    let Some(mut hit) = index.get(&k).and_then(Slot::row) else { return (Value::Null, used.clone(), Why::default()) };
    if !hit.is_empty() && hit.contains_key(DUP) {
        let multi = d.get("multi").filter(|v| truthy(v)).map_or("first".to_string(), py_str);
        if multi == "blank" {
            let w = Why {
                text: "相手に同じキーの行が2件以上あるため、どれか決められません（「相手が2件以上あったら」＝空にする）。".into(),
                code: CODE_AMBIGUOUS.into(),
                names: vec![],
            };
            return (Value::Null, used.clone(), w);
        }
        hit.remove(DUP);
    }
    (Value::Object(hit), used.clone(), Why::default())
}
