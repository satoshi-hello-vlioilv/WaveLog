//! ロールマスタ（設備ごとのロールの諸元）の読み書き（P4 の2つ目の群・§9.747・読む口と Excel の書き出しは§9.782）。
//!
//! **この表を書くのはここの1か所**（画面へ答える一覧と Excel の書き出しもここ・§9.782）。Python の `roll_repo.py` の書く側
//! （`roll_upsert`・`roll_delete`・`delete_all`・`import_rows`・表の作成と移行）と、`routes/masters/roll.py` の書く5つの POST
//! の写し。約束は Python と同じ（`docs/decisions/9.747.md`）:
//!
//!   * **1ロール1設備**。設備は設備マスタに登録済みの名前ちょうど1つ（`'*'`・カンマ区切りは断る）。綴りは設備マスタへ寄せる
//!   * 1本を見分ける鍵は **(設備名・ロール名・接触面・ロール径MAX・ロール径MIN・備考)**（[`roll_key`]）。引き当ての規則は
//!     [`RollIndex`] の1箇所（下見が数えたものと保存で起きることを同じ規則に決めさせる）
//!   * **渡していない項目は今の値のまま**。空欄は空欄という値（径を0で埋めない）
//!   * 取り込みは既定が下見（`apply` のときだけ書く）。飛ばした行は理由つきで返す
//!
//!   * 読む側は表を作らない（表が無ければ空）。設備を渡した一覧は**その設備の有効なロールだけ**
//!     （別の設備のロールが混ざると、欠陥のピッチからの判定が嘘になる）
//!
//! 読む側の道具（`roll_rows`・`equipments`）は、画面の形（camelCase）の行を返す。

use crate::master_http::{blank, body_of, int_of, reply, tx, user_id, write};
use crate::pyish::{py_float, py_float_repr, py_str, py_str_or_empty, py_strip, truthy};
use crate::table_def::{Fail, TableDef};
use crate::textnorm::normalize_equipment_name;
use crate::{Ask, Reply};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

pub const TABLE: &str = "ロールマスタ";
const ALL_EQUIPMENTS: &str = "*";
/// 列の並び（Python の `COLUMNS` と同じ。新しい列は末尾へ）。
const COLUMNS: [(&str, &str); 16] = [
    ("設備名", "TEXT"),
    ("入出位置", "TEXT"),
    ("接触面", "TEXT"),
    ("ロール径MAX", "REAL"),
    ("ロール径MIN", "REAL"),
    ("ロール面長", "REAL"),
    ("材質", "TEXT"),
    ("硬度", "TEXT"),
    ("本数", "INTEGER"),
    ("ロール名", "TEXT"),
    ("ロール使用条件", "TEXT"),
    ("駆動方式", "TEXT"),
    ("基準番号", "TEXT"),
    ("備考", "TEXT"),
    ("表示順", "INTEGER"),
    ("有効", "INTEGER"),
];
/// 鍵の中身の呼び名（断り文・取り込みの説明が読む。呼び名はここだけが持つ）。
pub const KEY_LABELS: [&str; 6] = ["設備名", "ロール名", "接触面", "ロール径MAX", "ロール径MIN", "備考"];
const MIGRATE_KEY: &str = "__roll_single_equipment_split__";
const MIGRATE_NOTE: &str =
    "【移行】以前は「すべての設備」でしたが、ロールは設備ごとに1本ずつ持つ形に変わりました。設備を選び直してから「有効」に戻してください。";
/// 下見・確認で名前を挙げる件数（全部は挙げない・挙げなかった件数は必ず言う）。
const NAME_SAMPLE: usize = 30;

fn def() -> TableDef {
    TableDef::new(TABLE, "ロールID", &COLUMNS, "[設備名],[表示順],[ロールID]").expect("ロールマスタの列定義")
}

fn refuse<T>(text: impl Into<String>) -> Result<T, Fail> {
    Err(Fail::Value(text.into()))
}

// ---------------------------------------------------------------- 値の読み方（Python の `_num`・`_int` ほか）

/// 空欄は `None` のまま（**0にしない**）。数として読めない値も `None`。
fn num_of(v: &Value) -> Option<f64> {
    let n = match v {
        Value::Null => return None,
        Value::String(s) if s.is_empty() => return None,
        Value::String(s) => py_float(s)?,
        Value::Number(n) => n.as_f64()?,
        Value::Bool(b) => f64::from(u8::from(*b)),
        _ => return None,
    };
    (!n.is_nan()).then_some(n)
}

fn int_value(v: &Value) -> Option<i64> {
    num_of(v).map(|n| n as i64)
}

fn num_json(n: Option<f64>) -> Value {
    n.map_or(Value::Null, |f| json!(f))
}

fn norm_eq(v: &str) -> String {
    normalize_equipment_name(&Value::String(v.to_string()))
}

fn same_eq(a: &str, b: &str) -> bool {
    let na = norm_eq(a);
    !na.is_empty() && na == norm_eq(b)
}

/// 径を鍵に使うための正規化（6桁で丸める・空欄は `None` のまま）。
fn norm_dia(n: Option<f64>) -> Option<i64> {
    n.map(|f| (f * 1e6).round() as i64)
}

fn dia_f(m: Option<i64>) -> Option<f64> {
    m.map(|m| m as f64 / 1e6)
}

/// 備考を鍵に使うための正規化（落とすのは前後の空白と改行コードのゆれだけ）。
fn norm_note(v: &str) -> String {
    py_strip(&v.replace("\r\n", "\n").replace('\r', "\n")).to_string()
}

fn fmt_num(f: f64) -> String {
    if f == f.trunc() && f.abs() < 1e15 {
        format!("{}", f as i64)
    } else {
        py_float_repr(f)
    }
}

/// 断り文句のための「その行の見分け方」。空欄は「未設定」と書く。
fn key_desc(face: &str, dmax: Option<f64>, dmin: Option<f64>, note: &str) -> String {
    let show = |label: &str, v: Option<String>| format!("{label} {}", v.filter(|s| !s.is_empty()).unwrap_or_else(|| "未設定".into()));
    [
        show(KEY_LABELS[2], Some(norm_eq(face))),
        show(KEY_LABELS[3], dia_f(norm_dia(dmax)).map(fmt_num)),
        show(KEY_LABELS[4], dia_f(norm_dia(dmin)).map(fmt_num)),
        show(KEY_LABELS[5], Some(norm_note(note))),
    ]
    .join("／")
}

// ---------------------------------------------------------------- 鍵と索引

/// 鍵: (設備名・ロール名・接触面・径MAX・径MIN・備考)。
pub type Key = (String, String, String, Option<i64>, Option<i64>, String);

pub fn roll_key(equipment: &str, name: &str, face: &str, dmax: Option<f64>, dmin: Option<f64>, note: &str) -> Key {
    (norm_eq(equipment), py_strip(name).to_string(), norm_eq(face), norm_dia(dmax), norm_dia(dmin), norm_note(note))
}

/// 索引へ渡す1行。
#[derive(Clone, Debug)]
pub struct IndexRow {
    pub id: i64,
    pub equipment: String,
    pub name: String,
    pub face: String,
    pub dmax: Option<f64>,
    pub dmin: Option<f64>,
    pub note: String,
}

/// 「言われた列」。`None` は言われていない（Excel にその列が無い・セルが空＝触らない）。空文字は「空欄という値」。
#[derive(Clone, Debug, Default)]
pub struct Told<'a> {
    pub equipment: &'a str,
    pub name: &'a str,
    pub face: Option<&'a str>,
    pub dmax: Option<f64>,
    pub dmin: Option<f64>,
    pub note: Option<&'a str>,
}

impl Told<'_> {
    fn key(&self) -> Key {
        roll_key(self.equipment, self.name, self.face.unwrap_or(""), self.dmax, self.dmin, self.note.unwrap_or(""))
    }
    /// 言われた鍵の位置（2＝接触面・3＝径MAX・4＝径MIN・5＝備考）。
    fn told_at(&self) -> Vec<usize> {
        [(2, self.face.is_some()), (3, self.dmax.is_some()), (4, self.dmin.is_some()), (5, self.note.is_some())]
            .into_iter()
            .filter_map(|(i, t)| t.then_some(i))
            .collect()
    }
}

/// 引き当ての理由。
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Why {
    Exact,
    Blank,
    Loose,
    Ambiguous,
}

fn key_at(k: &Key, i: usize) -> (Option<i64>, &str) {
    match i {
        2 => (None, &k.2),
        3 => (k.3, ""),
        4 => (k.4, ""),
        _ => (None, &k.5),
    }
}

/// 在るロールを自然キーで引く索引。**引き当ての規則はここだけが持つ**。
pub struct RollIndex {
    loose: HashMap<(String, String), Vec<i64>>,
    exact: HashMap<Key, i64>,
    keys: HashMap<i64, Key>,
    rows: Vec<IndexRow>,
    taken: HashSet<i64>,
}

impl RollIndex {
    pub fn new(rows: Vec<IndexRow>) -> Self {
        let mut ix =
            RollIndex { loose: HashMap::new(), exact: HashMap::new(), keys: HashMap::new(), rows: Vec::new(), taken: HashSet::new() };
        for r in rows {
            let k = roll_key(&r.equipment, &r.name, &r.face, r.dmax, r.dmin, &r.note);
            ix.keys.insert(r.id, k.clone());
            ix.exact.entry(k.clone()).or_insert(r.id);
            ix.loose.entry((k.0.clone(), k.1.clone())).or_default().push(r.id);
            ix.rows.push(r);
        }
        ix
    }

    /// `told` の位置だけを突き合わせて当たった行 ID。`fill_blank` は「相手の接触面が未記入なら当たったことにする」。
    fn hits(&self, k: &Key, told: &[usize], fill_blank: bool) -> Vec<i64> {
        let mut out = Vec::new();
        for rid in self.loose.get(&(k.0.clone(), k.1.clone())).into_iter().flatten() {
            let Some(rk) = self.keys.get(rid) else { continue };
            let ok = told.iter().all(|&i| {
                let (a, b) = (key_at(rk, i), key_at(k, i));
                a == b || (fill_blank && i == 2 && rk.2.is_empty())
            });
            if ok {
                out.push(*rid);
            }
        }
        out
    }

    /// `(行ID, 理由)`。無ければ `(None, None)`。ほかの行が使い済みにした行には当てない（当たる行がどれも使い済みなら、その行は新しい）。
    pub fn find(&self, t: &Told) -> (Option<i64>, Option<Why>) {
        let (k, told) = (t.key(), t.told_at());
        for fill in [false, true] {
            let hits = self.hits(&k, &told, fill);
            if hits.iter().all(|id| self.taken.contains(id)) {
                continue;
            }
            let why = match (fill, told.is_empty()) {
                (true, _) => Why::Blank,
                (_, true) => Why::Loose,
                _ => Why::Exact,
            };
            return if hits.len() == 1 { (Some(hits[0]), Some(why)) } else { (None, Some(Why::Ambiguous)) };
        }
        (None, None)
    }

    /// **6つとも同じ行**の ID だけ（`find` は「どの行を直すか」・こちらは「もう同じ行が在るか」＝別の問い）。
    pub fn same(&self, k: &Key) -> Option<i64> {
        self.exact.get(k).copied()
    }

    /// `find` と同じ規則で引き、拾った行を使い済みにする。
    pub fn take(&mut self, t: &Told) -> (Option<i64>, Option<Why>) {
        let hit = self.find(t);
        self.taken.extend(hit.0);
        hit
    }

    /// `at` の鍵が全部同じ行（空欄は「空欄という値」）がちょうど1つなら、その行を使い済みにして返す。同じ鍵で2度は呼ばれない
    /// （シートの同じ行の2つ目は [`io_read`] が飛ばす）。
    fn claim(&mut self, k: &Key, at: &[usize]) -> Option<i64> {
        let hits = self.hits(k, at, false);
        let id = (hits.len() == 1).then(|| hits[0])?;
        self.taken.insert(id);
        Some(id)
    }

    /// **どの行にも当たらなかった行**（完全入替で消える候補そのもの）。
    pub fn rest(&self) -> Vec<&IndexRow> {
        self.rows.iter().filter(|r| !self.taken.contains(&r.id)).collect()
    }
}

// ---------------------------------------------------------------- 設備の解決

fn split_eq(raw: &str) -> Vec<String> {
    raw.replace('、', ",").split(',').map(|x| py_strip(x).to_string()).filter(|x| !x.is_empty()).collect()
}

/// 有効な設備マスタの設備名（設備マスタの綴り・機能で絞らない）。表が無ければ空。
fn registered_equipments(c: &Connection) -> Result<Vec<String>, Fail> {
    if !crate::master::has_table(c, "設備マスタ")? {
        return Ok(Vec::new());
    }
    let mut st = c.prepare("SELECT [設備名],[有効] FROM [設備マスタ] ORDER BY [表示順],[設備名]")?;
    let rows = st.query_map([], |r| Ok((crate::sqlfn::json_of(r.get_ref(0)?), crate::sqlfn::json_of(r.get_ref(1)?))))?;
    let mut out = Vec::new();
    for r in rows {
        let (name, on) = r?;
        let active = on.is_null() || truthy(&on);
        let name = py_strip(&py_str_or_empty(&name)).to_string();
        if active && !name.is_empty() {
            out.push(name);
        }
    }
    Ok(out)
}

/// ちょうど1つの**登録済み**設備名へ解決する。断る理由は名指しで返す。戻すのは設備マスタの綴り。
fn canonical_eq(c: &Connection, raw: &str) -> Result<String, Fail> {
    let raw = py_strip(raw);
    if raw.is_empty() {
        return refuse("設備を選んでください。ロールは設備ごとに管理します（同じロール名でも設備が違えば別のロールです）。");
    }
    if norm_eq(raw) == ALL_EQUIPMENTS {
        return refuse("「すべての設備」は指定できません。ロールは設備ごとに実物が違うので、設備を1つだけ選んでください。");
    }
    let parts = split_eq(raw);
    if parts.len() > 1 {
        return refuse(format!(
            "設備は1つだけ選んでください（「{raw}」のように複数は指定できません）。同じロールが複数の設備にあるときは、設備ごとに1本ずつ登録してください。"
        ));
    }
    let Some(want) = parts.first() else {
        return refuse("設備を選んでください。ロールは設備ごとに管理します（同じロール名でも設備が違えば別のロールです）。");
    };
    let known = registered_equipments(c)?;
    if let Some(name) = known.iter().find(|n| same_eq(n, want)) {
        return Ok(name.clone());
    }
    if known.is_empty() {
        return refuse("設備マスタに1件も登録がありません。先に「設備」タブで設備を登録してから、そのロールを足してください。");
    }
    refuse(format!("設備マスタに「{want}」がありません。先に「設備」タブで登録するか、登録済みの設備から選んでください。"))
}

// ---------------------------------------------------------------- 表の用意と移行

/// 表を作る・無い列を足す・1度きりの移行を試す。**書く側だけが呼ぶ**（読む側は表を作らない）。
pub fn ensure(c: &Connection) -> Result<(), Fail> {
    let d = def();
    if !d.exists(c)? {
        return d.create(c);
    }
    d.add_missing(c)?;
    static MIGRATED: AtomicBool = AtomicBool::new(false);
    if !MIGRATED.swap(true, Ordering::SeqCst) {
        // 移行に失敗してもロールマスタは開けること（fail-open・割れなかった行は「設備なし」として画面に出る）
        if let Err(e) = migrate_single_equipment(c, "migrate:roll") {
            eprintln!("[roll] 1度きりの移行を試せない（次に開いたときに試す）: {e}");
            MIGRATED.store(false, Ordering::SeqCst);
        }
    }
    Ok(())
}

fn cell(r: &rusqlite::Row, i: usize) -> rusqlite::Result<Value> {
    Ok(crate::sqlfn::json_of(r.get_ref(i)?))
}

/// `'A,B'` / `'*'` の行を、1ロール1設備の形へ直す。戻り値は (割った元の行数, 作った行数, 保留にした行数, 衝突で飛ばした行数)。
///
/// 前の版は終わりに目印（パス設定マスタ）を書いたが、パス設定マスタは別の書き手の表なので書かない。
/// 割り残しが無くなれば次からは何もしない（走査だけ）ので、目印が無くても同じ答えになる。前の版が書いた目印があれば従う。
pub fn migrate_single_equipment(c: &Connection, uid: &str) -> Result<(usize, usize, usize, usize), Fail> {
    if crate::master::path_config_rows(c).ok().is_some_and(|m| m.get(MIGRATE_KEY).is_some_and(truthy)) {
        return Ok((0, 0, 0, 0));
    }
    let mut st = c.prepare("SELECT [ロールID],[設備名],[ロール名],[接触面],[ロール径MAX],[ロール径MIN],[備考] FROM [ロールマスタ]")?;
    let rows: Vec<Vec<Value>> =
        st.query_map([], |r| (0..7).map(|i| cell(r, i)).collect::<rusqlite::Result<Vec<_>>>())?.collect::<Result<_, _>>()?;
    drop(st);
    let k_of = |r: &[Value], eq: &str| {
        roll_key(eq, &py_str_or_empty(&r[2]), &py_str_or_empty(&r[3]), num_of(&r[4]), num_of(&r[5]), &py_str_or_empty(&r[6]))
    };
    let mut seen: HashSet<Key> = rows.iter().map(|r| k_of(r, &py_str_or_empty(&r[1]))).collect();
    let d = def();
    let (mut split_from, mut made, mut held, mut clash) = (0, 0, 0, 0);
    for r in &rows {
        let raw = py_strip(&py_str_or_empty(&r[1])).to_string();
        if norm_eq(&raw) == ALL_EQUIPMENTS {
            let note: String = c
                .query_row("SELECT [備考] FROM [ロールマスタ] WHERE [ロールID]=?", [crate::sqlfn::sql_of(&r[0])], |x| cell(x, 0))
                .map(|v| py_str_or_empty(&v))?;
            let text = py_strip(&format!("{MIGRATE_NOTE}\n{note}")).to_string();
            c.execute(
                "UPDATE [ロールマスタ] SET [設備名]=?,[有効]=0,[備考]=?,[更新者ID]=?,[更新日時]=Now() WHERE [ロールID]=?",
                rusqlite::params!["", text, uid, crate::sqlfn::sql_of(&r[0])],
            )?;
            held += 1;
            continue;
        }
        let targets = split_eq(&raw);
        if targets.len() <= 1 {
            continue;
        }
        let Some(base) = d.get(c, &r[0])? else { continue };
        c.execute(
            "UPDATE [ロールマスタ] SET [設備名]=?,[更新者ID]=?,[更新日時]=Now() WHERE [ロールID]=?",
            rusqlite::params![targets[0], uid, crate::sqlfn::sql_of(&r[0])],
        )?;
        seen.remove(&k_of(r, &raw));
        seen.insert(k_of(r, &targets[0]));
        split_from += 1;
        for eq in &targets[1..] {
            let key = k_of(r, eq);
            if seen.contains(&key) {
                clash += 1;
                continue;
            }
            let mut vals: Map<String, Value> =
                base.iter().filter(|(k, _)| k.as_str() != "ロールID").map(|(k, v)| (k.clone(), v.clone())).collect();
            vals.insert("設備名".into(), json!(eq));
            vals.insert("更新者ID".into(), json!(uid));
            let keys: Vec<String> = vals.keys().map(|k| crate::table_def::q(k)).collect();
            let sql = format!("INSERT INTO [ロールマスタ] ({}) VALUES ({})", keys.join(","), vec!["?"; keys.len()].join(","));
            c.execute(&sql, rusqlite::params_from_iter(vals.values().map(crate::sqlfn::sql_of)))?;
            seen.insert(key);
            made += 1;
        }
    }
    Ok((split_from, made, held, clash))
}

// ---------------------------------------------------------------- 読む（画面の形の行）

/// `DEF.fetch()` の1行を画面の形へ（位置では読まない）。
fn row_of(d: &Map<String, Value>) -> Map<String, Value> {
    let s = |k: &str| json!(py_strip(&py_str_or_empty(&d[k])));
    let mut m = Map::new();
    m.insert("id".into(), d["ロールID"].clone());
    m.insert("equipment".into(), s("設備名"));
    m.insert("entryPos".into(), s("入出位置"));
    m.insert("contactFace".into(), s("接触面"));
    m.insert("diaMax".into(), num_json(num_of(&d["ロール径MAX"])));
    m.insert("diaMin".into(), num_json(num_of(&d["ロール径MIN"])));
    m.insert("faceLen".into(), num_json(num_of(&d["ロール面長"])));
    m.insert("material".into(), s("材質"));
    m.insert("hardness".into(), s("硬度"));
    m.insert("count".into(), int_value(&d["本数"]).map_or(Value::Null, |n| json!(n)));
    m.insert("name".into(), s("ロール名"));
    m.insert("useCond".into(), s("ロール使用条件"));
    m.insert("driveKind".into(), s("駆動方式"));
    m.insert("refNo".into(), s("基準番号"));
    m.insert("note".into(), json!(py_str_or_empty(&d["備考"])));
    m.insert("order".into(), d["表示順"].clone());
    m.insert("enabled".into(), json!(d["有効"].is_null() || truthy(&d["有効"])));
    m
}

pub fn roll_rows(c: &Connection, include_disabled: bool) -> Result<Vec<Map<String, Value>>, Fail> {
    Ok(def().fetch(c, "", &[], None)?.iter().map(row_of).filter(|x| include_disabled || x["enabled"] == json!(true)).collect())
}

/// 入出位置・接触面・駆動方式の呼び名。**候補として出すだけ**（ここに無い値も保存できる。現場の呼び名は数え切れない）。
const ENTRY_POSITIONS: [&str; 6] = ["入側", "出側", "中間", "ルーパー", "巻取", "巻出"];
const CONTACT_FACES: [&str; 5] = ["上", "下", "上下", "端面", "非接触"];
const DRIVE_KINDS: [&str; 4] = ["駆動", "従動", "フリー", "ブレーキ"];

/// `GET /api/roll-master` の本文。設備を渡さなければ、無効の行も含めた全部（マスタ管理の一覧）。
pub fn list(c: &Connection, equipment: &str) -> Result<Value, Fail> {
    let all = roll_rows(c, true)?;
    // 登録のある設備名（初めて出た順）。空の設備も隠さない（移行し損ねた行。隠すと直せない）
    let mut equipments: Vec<&Value> = Vec::new();
    for x in &all {
        if !equipments.contains(&&x["equipment"]) {
            equipments.push(&x["equipment"]);
        }
    }
    let of = |x: &&Map<String, Value>| equipment.is_empty() || (x["enabled"] == json!(true) && same_eq(&str_of(x, "equipment"), equipment));
    let items: Vec<&Map<String, Value>> = all.iter().filter(of).collect();
    Ok(json!({
        "ok": true, "equipment": equipment, "items": items, "equipments": equipments, "keyLabels": KEY_LABELS,
        "entryPositions": ENTRY_POSITIONS, "contactFaces": CONTACT_FACES, "driveKinds": DRIVE_KINDS,
    }))
}

/// `GET /api/roll-master`。
pub fn list_get(ask: &Ask) -> Reply {
    let eq = equipment_of(ask);
    match crate::master_http::open_master().and_then(|c| list(&c, &eq)) {
        Ok(b) => Reply::json(200, &b),
        Err(e) => Reply::json(500, &json!({"error": format!("ロールマスタの読込に失敗しました: {e}")})),
    }
}

fn equipment_of(ask: &Ask) -> String {
    py_strip(&crate::query::get(ask.query, "equipment").unwrap_or_default()).to_string()
}

/// 書き出す .xlsx の部品（zip へ詰める前）と保存名。**無効の行も出す**（書き出して直して取り込む往復で消えないように）。
pub fn export_parts(c: &Connection, equipment: &str, stamp: &str) -> Result<(String, crate::xlsx::Parts), Fail> {
    let line = |x: Map<String, Value>| {
        let cell = |k: &str| match k {
            "enabledText" => json!(if x["enabled"] == json!(true) { "有効" } else { "無効" }),
            _ if x[k].is_null() => json!(""),
            _ => x[k].clone(),
        };
        IO_COLUMNS.iter().map(|(_, k, _, _)| cell(k)).collect::<Vec<Value>>()
    };
    let rows = roll_rows(c, true)?;
    let rows = rows.into_iter().filter(|x| equipment.is_empty() || same_eq(&str_of(x, "equipment"), equipment)).map(line);
    let header: Vec<Value> = IO_COLUMNS.iter().map(|(label, _, _, _)| json!(label)).collect();
    let widths: Vec<Option<f64>> = IO_COLUMNS.iter().map(|(_, _, _, w)| Some(*w)).collect();
    let (sheet, file) = match equipment {
        "" => ("ロール".to_string(), format!("ロールマスタ_{stamp}.xlsx")),
        eq => (format!("ロール_{eq}"), format!("ロールマスタ_{eq}_{stamp}.xlsx")),
    };
    let parts = crate::xlsx::parts(&header, &rows.collect::<Vec<_>>(), Some(&widths), &sheet).map_err(|e| Fail::Value(e.0))?;
    Ok((file, parts))
}

/// `GET /api/roll-master/export`（読むだけなので、どのモードの端末でも出せる）。
pub fn export_get(ask: &Ask) -> Reply {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let run = || -> Result<(String, Vec<u8>), Fail> {
        let (file, parts) = export_parts(&crate::master_http::open_master()?, &equipment_of(ask), &stamp)?;
        let entries: Vec<(&str, Vec<u8>)> = parts.into_iter().map(|(n, t)| (n, t.into_bytes())).collect();
        Ok((file, crate::xlsx::zip(&entries).map_err(|e| Fail::Value(e.0))?))
    };
    match run() {
        Ok((file, data)) => crate::xlsx::download(&file, data),
        Err(e) => Reply::json(500, &json!({"error": format!("ロールマスタの書き出しに失敗しました: {e}")})),
    }
}

fn str_of(x: &Map<String, Value>, k: &str) -> String {
    py_str_or_empty(x.get(k).unwrap_or(&Value::Null))
}

fn index_rows(rows: &[Map<String, Value>]) -> Vec<IndexRow> {
    rows.iter()
        .map(|x| IndexRow {
            id: x["id"].as_i64().unwrap_or(0),
            equipment: str_of(x, "equipment"),
            name: str_of(x, "name"),
            face: str_of(x, "contactFace"),
            dmax: x.get("diaMax").and_then(num_of),
            dmin: x.get("diaMin").and_then(num_of),
            note: str_of(x, "note"),
        })
        .collect()
}

// ---------------------------------------------------------------- 書く（1行）

/// 引数の値（`null` は言われていない）。
fn told<'a>(x: &'a Map<String, Value>, k: &str) -> Option<&'a Value> {
    x.get(k).filter(|v| !v.is_null())
}

/// どの行へ書くか。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    /// 鍵で引き当てる（在れば上書き・無ければ追加）。
    Find,
    /// この番号の行を直す。
    Row(i64),
    /// 新しい行（取り込みの下見が、どの行でもないと決めた）。
    New,
}

/// 1行を書く。**渡していない項目は今の値をそのまま残す**。`x` は画面の形（camelCase）の本文。
pub fn upsert(c: &Connection, uid: &str, x: &Map<String, Value>, enabled: Option<bool>, aim: Aim) -> Result<i64, Fail> {
    ensure(c)?;
    let d = def();
    let mut roll_id = if let Aim::Row(id) = aim { Some(id) } else { None };
    let name_told: Option<String> = told(x, "name").map(|v| py_strip(&py_str_or_empty(v)).to_string());
    let equipment: Option<String> = told(x, "equipment").map(|v| py_strip(&py_str_or_empty(v)).to_string());
    let index = RollIndex::new(index_rows(&roll_rows(c, true)?));
    let mut prev: Option<Map<String, Value>> = None;
    if let Some(id) = roll_id {
        prev = d.get(c, &json!(id))?;
        if prev.is_none() {
            return refuse("更新対象のロールが見つかりません。");
        }
    }
    let (face_t, note_t) = (told(x, "contactFace").map(py_str), told(x, "note").map(py_str));
    let (dmax_t, dmin_t) = (told(x, "diaMax").and_then(num_of), told(x, "diaMin").and_then(num_of));
    // 自然キーで引き当てるのは prev を読む前（IDを渡さない経路でも「渡していない項目は今の値」を守る）
    if aim == Aim::Find {
        if let (Some(name), Some(eq)) = (name_told.as_deref().filter(|n| !n.is_empty()), equipment.as_deref()) {
            if !norm_eq(eq).is_empty() {
                let t = Told { equipment: eq, name, face: face_t.as_deref(), dmax: dmax_t, dmin: dmin_t, note: note_t.as_deref() };
                let (hit, why) = index.find(&t);
                if why == Some(Why::Ambiguous) {
                    return refuse(format!(
                        "{eq} の「{name}」は {} のどれかが違う行が複数登録されています。どれを直すか決められないので、そこまで指定してください。",
                        KEY_LABELS[2..].join("・")
                    ));
                }
                roll_id = hit;
                if let Some(h) = hit {
                    prev = d.get(c, &json!(h))?;
                }
            }
        }
    }
    let keep = |col: &str, v: Option<Value>| -> Value {
        v.unwrap_or_else(|| prev.as_ref().and_then(|p| p.get(col).cloned()).unwrap_or(Value::Null))
    };
    let strip_of = |k: &str| told(x, k).map(|v| json!(py_strip(&py_str(v))));

    // 設備は**ちょうど1つの登録済み設備**。触っていないときは確かめ直さない（消えた設備のロールも直せる）
    let (eq, name): (String, String);
    match &prev {
        None => {
            eq = canonical_eq(c, equipment.as_deref().unwrap_or(""))?;
            let Some(n) = name_told.clone().filter(|n| !n.is_empty()) else { return refuse("ロール名を入力してください。") };
            name = n;
        }
        Some(p) => {
            let prev_eq = py_str_or_empty(&p["設備名"]);
            eq = match &equipment {
                Some(e) if !same_eq(e, &prev_eq) => canonical_eq(c, e)?,
                _ => prev_eq,
            };
            name = py_str_or_empty(&keep("ロール名", name_told.clone().map(Value::String)));
            if py_strip(&name).is_empty() {
                return refuse("ロール名を入力してください。");
            }
        }
    }
    let dmax = num_of(&keep("ロール径MAX", dmax_t.map(|n| json!(n))));
    let dmin = num_of(&keep("ロール径MIN", dmin_t.map(|n| json!(n))));
    // 入れ替えない。断る（どちらが正か決められない）
    if let (Some(a), Some(b)) = (dmax, dmin) {
        if b > a {
            return refuse("ロール径MINがMAXより大きくなっています。値を確かめてください。");
        }
    }
    let mut vals = Map::new();
    vals.insert("設備名".into(), json!(eq));
    vals.insert("入出位置".into(), keep("入出位置", strip_of("entryPos")));
    vals.insert("接触面".into(), keep("接触面", strip_of("contactFace")));
    vals.insert("ロール径MAX".into(), num_json(dmax));
    vals.insert("ロール径MIN".into(), num_json(dmin));
    vals.insert("ロール面長".into(), keep("ロール面長", told(x, "faceLen").and_then(num_of).map(|n| json!(n))));
    vals.insert("材質".into(), keep("材質", strip_of("material")));
    vals.insert("硬度".into(), keep("硬度", strip_of("hardness")));
    vals.insert("本数".into(), keep("本数", told(x, "count").and_then(int_value).map(|n| json!(n))));
    vals.insert("ロール名".into(), json!(name));
    vals.insert("ロール使用条件".into(), keep("ロール使用条件", strip_of("useCond")));
    vals.insert("駆動方式".into(), keep("駆動方式", strip_of("driveKind")));
    vals.insert("基準番号".into(), keep("基準番号", strip_of("refNo")));
    vals.insert("備考".into(), keep("備考", told(x, "note").map(|v| json!(py_str(v)))));
    vals.insert("表示順".into(), keep("表示順", told(x, "order").and_then(int_value).map(|n| json!(n))));
    let on = keep("有効", enabled.map(|e| json!(if e { -1 } else { 0 })));
    vals.insert("有効".into(), if on.is_null() { json!(-1) } else { on });

    // 同じ設備に（接触面・径・備考まで）同じロールを2本置かない。**6つとも**見る
    let face_now = py_str_or_empty(&vals["接触面"]);
    let note_now = py_str_or_empty(&vals["備考"]);
    let hit_id = index.same(&roll_key(&eq, &name, &face_now, dmax, dmin, &note_now));
    if prev.is_none() {
        if hit_id.is_some() {
            roll_id = hit_id; // 同じ組み合わせ＝上書き（取り込みもここを通る）
        }
    } else if hit_id.is_some() && hit_id != roll_id {
        return refuse(format!(
            "「{name}」（{}）は {eq} に登録済みです。同じ設備に{}がすべて同じロールを2つ置けません（どちらの径で判定するか決まりません）。別のロールなら、接触面・ロール径・備考のどれかを分けてください。",
            key_desc(&face_now, dmax, dmin, &note_now),
            KEY_LABELS.join("・")
        ));
    }
    match roll_id {
        None => Ok(d.insert(c, &vals, uid)?),
        Some(id) => {
            d.update(c, &json!(id), &vals, uid)?;
            Ok(id)
        }
    }
}

pub fn delete(c: &Connection, id: &Value) -> Result<usize, Fail> {
    ensure(c)?;
    def().delete(c, id)
}

// ---------------------------------------------------------------- まとめて消す

fn delete_ids(c: &Connection, ids: &[i64]) -> Result<usize, Fail> {
    let mut n = 0;
    for part in ids.chunks(400) {
        let marks = vec!["?"; part.len()].join(",");
        n += c.execute(&format!("DELETE FROM [ロールマスタ] WHERE [ロールID] IN ({marks})"), rusqlite::params_from_iter(part.iter()))?;
    }
    Ok(n)
}

/// 設備ごとの件数（出てくる順を保つ・設備が空の行も落とさない）。
fn count_by_equipment(rows: &[Map<String, Value>]) -> Value {
    let mut out: Vec<(String, i64)> = Vec::new();
    for x in rows {
        let eq = str_of(x, "equipment");
        match out.iter_mut().find(|(e, _)| *e == eq) {
            Some(e) => e.1 += 1,
            None => out.push((eq, 1)),
        }
    }
    Value::Array(out.into_iter().map(|(e, n)| json!({"equipment": e, "count": n})).collect())
}

/// 消す範囲を決めて数える。**消す側もここを通る**（下見と実際に消えるものを別々に決めさせない）。
pub fn delete_plan(c: &Connection, scope: &str, equipment: Option<&str>) -> Result<Map<String, Value>, Fail> {
    ensure(c)?;
    let scope = py_strip(scope);
    if scope != "all" && scope != "equipment" {
        return refuse("消す範囲を選んでください（「すべての設備」か、設備を1つ選ぶかのどちらかです）。");
    }
    let rows = roll_rows(c, true)?;
    let (hit, label): (Vec<&Map<String, Value>>, String) = if scope == "all" {
        (rows.iter().collect(), "すべての設備".into())
    } else {
        let Some(eq) = equipment else { return refuse("どの設備のロールを消すのかを選んでください。") };
        let want = norm_eq(eq);
        let hit = rows.iter().filter(|x| norm_eq(&str_of(x, "equipment")) == want).collect();
        let label = py_strip(eq);
        (hit, if label.is_empty() { "設備の入っていない行".into() } else { label.to_string() })
    };
    let names: Vec<String> = hit
        .iter()
        .take(NAME_SAMPLE)
        .map(|x| {
            let eq = str_of(x, "equipment");
            let face = str_of(x, "contactFace");
            format!(
                "{}／{}{}",
                if eq.is_empty() { "（設備なし）".to_string() } else { eq },
                str_of(x, "name"),
                if face.is_empty() { String::new() } else { format!("（{face}）") }
            )
        })
        .collect();
    let mut m = Map::new();
    m.insert("scope".into(), json!(scope));
    m.insert("equipment".into(), json!(if scope == "all" { String::new() } else { py_str_or_empty(&json!(equipment)) }));
    m.insert("label".into(), json!(label));
    m.insert("count".into(), json!(hit.len()));
    m.insert("total".into(), json!(rows.len()));
    m.insert("byEquipment".into(), count_by_equipment(&rows));
    m.insert("more".into(), json!(hit.len().saturating_sub(names.len())));
    m.insert("names".into(), json!(names));
    m.insert("ids".into(), Value::Array(hit.iter().map(|x| x["id"].clone()).collect()));
    Ok(m)
}

/// 範囲を決めてまとめて消す。**既定は下見**。
pub fn delete_all(c: &Connection, scope: &str, equipment: Option<&str>, dry_run: bool) -> Result<Map<String, Value>, Fail> {
    let mut plan = delete_plan(c, scope, equipment)?;
    let ids: Vec<i64> =
        plan.remove("ids").and_then(|v| v.as_array().map(|a| a.iter().filter_map(Value::as_i64).collect())).unwrap_or_default();
    plan.insert("dryRun".into(), json!(dry_run));
    if !dry_run {
        let n = if ids.is_empty() { 0 } else { delete_ids(c, &ids)? };
        plan.insert("deleted".into(), json!(n));
    }
    Ok(plan)
}

// ---------------------------------------------------------------- Excel の取り込み

/// (見出し, 鍵, 型, 列幅の目安)。**書き出しと取り込みが読む1つの表**（見出しで突き合わせるので、2つ持つと片方だけ空になる）。
/// ID は運ばない（端末ごとの連番なので、別の PC で取り込むと無関係な行を書き換える）。
const IO_COLUMNS: [(&str, &str, &str, f64); 16] = [
    ("設備名", "equipment", "text", 18.0),
    ("ロール名", "name", "text", 22.0),
    ("入出位置", "entryPos", "text", 12.0),
    ("接触面", "contactFace", "text", 10.0),
    ("ロール径MAX", "diaMax", "num", 12.0),
    ("ロール径MIN", "diaMin", "num", 12.0),
    ("ロール面長", "faceLen", "num", 12.0),
    ("材質", "material", "text", 12.0),
    ("硬度", "hardness", "text", 10.0),
    ("本数", "count", "int", 8.0),
    ("ロール使用条件", "useCond", "text", 20.0),
    ("駆動方式", "driveKind", "text", 10.0),
    ("基準番号", "refNo", "text", 14.0),
    ("備考", "note", "text", 30.0),
    ("表示順", "order", "int", 8.0),
    ("有効", "enabledText", "text", 8.0),
];

const REPLACE_BLOCKED: &str = "取り込めない行があるうちは入れ替えられません。「入れ替える」は**このファイルが全部です**という意味なので、読めない行が1行でもあると、その行にあたるロールを**消してよいのか決められません**。下の理由を直してから、もう一度選んでください（いま取り込むだけなら「足す・上書きする」で進められます）。";

/// 取り込みの失敗。`Reason` は人に見せる理由（400）・`Db` は本当の失敗（500）。
pub enum ImportError {
    Reason(String),
    Db(Fail),
}

fn io_cell(r: &[String], pos: &HashMap<&str, Option<usize>>, key: &str) -> String {
    pos[key].and_then(|i| r.get(i)).map(|v| py_strip(v).to_string()).unwrap_or_default()
}

/// 空欄は `None`。数として読めなければ `Err`（0にしない）。
fn num_or_none(v: &str) -> Result<Option<f64>, ()> {
    let v = py_strip(v).replace(',', "");
    if v.is_empty() {
        return Ok(None);
    }
    py_float(&v).map(Some).ok_or(())
}

/// ファイルの1行を読んで検める。`Ok(値)` か、飛ばすときは `Err(理由)`。
fn io_read_row(c: &Connection, r: &[String], i: usize, pos: &HashMap<&str, Option<usize>>) -> Result<Map<String, Value>, Value> {
    let (eq_raw, name) = (io_cell(r, pos, "equipment"), io_cell(r, pos, "name"));
    if name.is_empty() {
        return Err(json!({"row": i, "why": "ロール名が空です"}));
    }
    let eq = match canonical_eq(c, &eq_raw) {
        Ok(e) => e,
        Err(e) => return Err(json!({"row": i, "why": e.to_string(), "name": name})),
    };
    let mut vals = Map::new();
    vals.insert("equipment".into(), json!(eq));
    vals.insert("name".into(), json!(name));
    for (label, key, kind, _) in IO_COLUMNS {
        if key == "equipment" || key == "name" {
            continue;
        }
        let raw = io_cell(r, pos, key);
        if key == "enabledText" {
            // 空欄は「入」（書き出しは無効な行も出すので、往復で空欄になるのは列そのものが無かったときだけ）
            let off: Vec<&str> = crate::flags::OFF_WORDS.iter().copied().filter(|w| !w.is_empty()).collect();
            vals.insert("enabled".into(), json!(crate::flags::flag_of(&Value::String(raw), &off).unwrap_or(true)));
            continue;
        }
        if pos[key].is_none() || raw.is_empty() {
            vals.insert(key.into(), Value::Null); // 列が無い／空欄＝触らない
            continue;
        }
        if kind == "num" || kind == "int" {
            match num_or_none(&raw) {
                Err(()) => return Err(json!({"row": i, "why": format!("{label} が数として読めません（{raw}）"), "name": name})),
                Ok(n) => vals.insert(key.into(), if kind == "int" { n.map_or(Value::Null, |n| json!(n as i64)) } else { num_json(n) }),
            };
        } else {
            vals.insert(key.into(), json!(raw));
        }
    }
    let (dmax, dmin) = (vals.get("diaMax").and_then(Value::as_f64), vals.get("diaMin").and_then(Value::as_f64));
    if let (Some(a), Some(b)) = (dmax, dmin) {
        if b > a {
            return Err(json!({"row": i, "name": name, "why": "ロール径MINがMAXより大きくなっています"}));
        }
    }
    Ok(vals)
}

fn told_of(v: &Map<String, Value>) -> Told<'_> {
    Told {
        equipment: v["equipment"].as_str().unwrap_or(""),
        name: v["name"].as_str().unwrap_or(""),
        face: v.get("contactFace").and_then(Value::as_str),
        dmax: v.get("diaMax").and_then(Value::as_f64),
        dmin: v.get("diaMin").and_then(Value::as_f64),
        note: v.get("note").and_then(Value::as_str),
    }
}

/// 取り込む1行（下見と保存が同じ物を読む）。
struct Plan {
    aim: Aim,
    vals: Map<String, Value>,
}

/// ファイルの行を読み、既存の行と突き合わせる。`(取り込む行, 飛ばす行)`。
///
/// 突き合わせは2巡する。①シートに在る鍵の列が**全部同じ**行（空のセルは「空欄という値」）を、全部の行ぶん先に取る
/// ②残りを「言われた列だけ」で引く（空のセルは「触らない」）。1巡で済ませると、備考が空の行が、ほかの行の名指しした
/// 「予備」の行を取ってしまう（§9.824）。
fn io_plan(c: &Connection, rows: &[Vec<String>], pos: &HashMap<&str, Option<usize>>, index: &mut RollIndex) -> (Vec<Plan>, Vec<Value>) {
    let (mut skipped, read) = io_read(c, rows, pos);
    let at: Vec<usize> =
        [(2, "contactFace"), (3, "diaMax"), (4, "diaMin"), (5, "note")].iter().filter(|(_, k)| pos[k].is_some()).map(|(i, _)| *i).collect();
    let claimed: Vec<Option<i64>> = read.iter().map(|(_, v)| index.claim(&told_of(v).key(), &at)).collect();
    let mut plans = Vec::new();
    for ((i, vals), hit) in read.into_iter().zip(claimed) {
        let (rid, why) = if hit.is_some() { (hit, None) } else { index.take(&told_of(&vals)) };
        if why == Some(Why::Ambiguous) {
            let name = vals["name"].as_str().unwrap_or("");
            skipped.push(json!({"row": i, "name": name, "why": format!(
                "この設備の「{name}」は {} のどれかが違う行が複数登録されています。その列をシートに書いて、どれを直すかを決めてください。",
                KEY_LABELS[2..].join("・")
            )}));
            continue;
        }
        plans.push(Plan { aim: rid.map_or(Aim::New, Aim::Row), vals });
    }
    skipped.sort_by_key(|s| s["row"].as_i64());
    (plans, skipped)
}

/// [`io_read`] の答え: `(飛ばす行, 読めた行)`。
type Read = (Vec<Value>, Vec<(usize, Map<String, Value>)>);

/// ファイルの行を読む。同じ鍵の2行目は飛ばす。
fn io_read(c: &Connection, rows: &[Vec<String>], pos: &HashMap<&str, Option<usize>>) -> Read {
    let mut seen: HashMap<Key, usize> = HashMap::new();
    let (mut skipped, mut out) = (Vec::new(), Vec::new());
    for (n, r) in rows.iter().enumerate().skip(1) {
        let i = n + 1;
        if r.iter().all(|v| py_strip(v).is_empty()) {
            continue; // 空行は黙って飛ばす
        }
        let vals = match io_read_row(c, r, i, pos) {
            Ok(v) => v,
            Err(skip) => {
                skipped.push(skip);
                continue;
            }
        };
        let key = told_of(&vals).key();
        if let Some(first) = seen.get(&key) {
            skipped.push(json!({"row": i, "name": vals["name"], "why": format!(
                "同じ（{}）の行が{first}行目にもあります。どちらの値で保存するか決められないので飛ばしました（接触面・ロール径・備考のどれかを分けるか、片方を消してください）。",
                KEY_LABELS.join("・")
            )}));
            continue;
        }
        seen.insert(key, i);
        out.push((i, vals));
    }
    (skipped, out)
}

/// 完全入替で消える範囲を `result` へ書き、消す行の ID を返す。
fn io_replace_scope(index: &RollIndex, plans: &[Plan], replace: &str, skipped: &[Value], result: &mut Map<String, Value>) -> Vec<i64> {
    let rest = index.rest();
    let mut kept_blank = 0;
    let remove: Vec<&IndexRow> = if replace == "file" {
        let eqs: HashSet<String> = plans.iter().map(|p| norm_eq(p.vals["equipment"].as_str().unwrap_or(""))).collect();
        rest.into_iter().filter(|x| eqs.contains(&norm_eq(&x.equipment))).collect()
    } else {
        let mut out = Vec::new();
        for x in rest {
            if norm_eq(&x.equipment).is_empty() {
                kept_blank += 1; // 設備の入っていない行は残す（ファイルでは表せない）
            } else {
                out.push(x);
            }
        }
        out
    };
    let shown: Vec<Value> = remove
        .iter()
        .take(NAME_SAMPLE)
        .map(|x| json!({"equipment": x.equipment, "name": x.name, "contactFace": x.face, "diaMax": num_json(dia_f(norm_dia(x.dmax))), "diaMin": num_json(dia_f(norm_dia(x.dmin))), "note": norm_note(&x.note)}))
        .collect();
    result.insert("removeMore".into(), json!(remove.len().saturating_sub(shown.len())));
    result.insert("remove".into(), json!(shown));
    result.insert("removeCount".into(), json!(remove.len()));
    result.insert("keptNoEquipment".into(), json!(kept_blank));
    if !skipped.is_empty() {
        result.insert("blocked".into(), json!(REPLACE_BLOCKED));
    }
    remove.iter().map(|x| x.id).collect()
}

/// Excel から取り込む。**下見（`dry_run`）ができる**。`replace` は `''`（足す・上書き）・`'file'`・`'all'`。
pub fn import_rows(c: &Connection, uid: &str, data: &[u8], dry_run: bool, replace: &str) -> Result<Map<String, Value>, ImportError> {
    let bad = ImportError::Db;
    let replace = py_strip(replace);
    if !["", "file", "all"].contains(&replace) {
        return Err(ImportError::Reason("取り込み方が分かりません（「足す・上書きする」か「入れ替える」のどちらかです）。".into()));
    }
    ensure(c).map_err(bad)?;
    let book = crate::xlsx_read::read_sheet(data, 20_000).map_err(|e| ImportError::Reason(e.0))?;
    let rows = &book.rows;
    if rows.is_empty() {
        let head: Vec<&str> = IO_COLUMNS.iter().take(3).map(|x| x.0).collect();
        return Err(ImportError::Reason(format!("シートが空です。1行目に見出し（{} …）を置いてください。", head.join("／"))));
    }
    // 見出しは名前で探す（列の順番を変えても取り込める）
    let head: Vec<String> = rows[0].iter().map(|x| py_strip(x).to_string()).collect();
    let pos: HashMap<&str, Option<usize>> =
        IO_COLUMNS.iter().map(|(label, key, _, _)| (*key, head.iter().position(|h| h == label))).collect();
    let missing: Vec<&str> =
        IO_COLUMNS.iter().filter(|(_, key, _, _)| (*key == "equipment" || *key == "name") && pos[key].is_none()).map(|x| x.0).collect();
    if !missing.is_empty() {
        return Err(ImportError::Reason(format!(
            "見出しに {} がありません。1行目を見出しの行にしてください（書き出したファイルをそのまま直すのが確実です）。",
            missing.join("・")
        )));
    }
    let mut index = RollIndex::new(index_rows(&roll_rows(c, true).map_err(bad)?));
    let (plans, mut skipped) = io_plan(c, rows, &pos, &mut index);
    let add = plans.iter().filter(|p| p.aim == Aim::New).count();
    let mut result = Map::new();
    result.insert("total".into(), json!(rows.len() - 1));
    result.insert("add".into(), json!(add));
    result.insert("update".into(), json!(plans.len() - add));
    result.insert("sheet".into(), json!(book.sheet));
    result.insert("dryRun".into(), json!(dry_run));
    result.insert("replace".into(), json!(replace));
    let remove = if replace.is_empty() { Vec::new() } else { io_replace_scope(&index, &plans, replace, &skipped, &mut result) };
    if dry_run {
        result.insert("skipped".into(), json!(skipped));
        result.insert("sample".into(), json!(plans.iter().take(3).map(|p| &p.vals).collect::<Vec<_>>()));
        return Ok(result);
    }
    if let Some(b) = result.get("blocked").and_then(Value::as_str) {
        // 下見で断った理由は保存でも同じ（画面が押せてしまった場合の最後の砦）
        return Err(ImportError::Reason(b.to_string()));
    }
    // 読めた行を書く。**消すのは書いたあと**（途中で落ちても「余分な行が残る」ほうが直しやすい）
    let mut saved = 0;
    for Plan { aim, vals: v } in &plans {
        match upsert(c, uid, v, v.get("enabled").and_then(Value::as_bool), *aim) {
            Ok(_) => saved += 1,
            Err(Fail::Value(m)) => skipped.push(json!({"row": "-", "name": v["name"], "why": m})),
            Err(e) => return Err(bad(e)),
        }
    }
    let removed = if remove.is_empty() { 0 } else { delete_ids(c, &remove).map_err(bad)? };
    result.insert("removed".into(), json!(removed));
    result.insert("saved".into(), json!(saved));
    result.insert("skipped".into(), json!(skipped));
    Ok(result)
}

// ---------------------------------------------------------------- HTTP の口（`routes/masters/roll.py` の書く5つ）

const SAVE_FAIL: &str = "ロールマスタの保存に失敗しました";
const DELETE_FAIL: &str = "ロールマスタの削除に失敗しました";
const WIPE_FAIL: &str = "ロールマスタの一括削除に失敗しました";

fn save(ask: &Ask, endpoint: &str, need_id: bool) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if need_id && blank(x.get("id")) {
        return Reply::json(400, &json!({"error": "更新対象IDがありません。"}));
    }
    let uid = user_id(&x);
    let enabled = crate::flags::flag_of(&crate::flags::text_or(&x, "enabled"), crate::flags::OFF_WORDS);
    let id = if blank(x.get("id")) { Ok(None) } else { int_of(&x["id"]).map(Some) };
    let id = match id {
        Ok(id) => id,
        Err(m) => return Reply::json(400, &json!({"error": m})),
    };
    let r = write(endpoint, &uid, |c| {
        tx(c, || upsert(c, &uid, &x, enabled, id.map_or(Aim::Find, Aim::Row)))
            .map(|id| json!({"ok": true, "id": id, "message": "ロールを保存しました。"}))
    });
    reply(r, SAVE_FAIL)
}

/// `POST /api/roll-master`（登録）。
pub fn register_post(ask: &Ask) -> Reply {
    save(ask, "masters.roll_master_register", false)
}

/// `POST /api/roll-master/update`。
pub fn update_post(ask: &Ask) -> Reply {
    save(ask, "masters.roll_master_update", true)
}

/// `POST /api/roll-master/delete`。
pub fn delete_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if blank(x.get("id")) {
        return Reply::json(400, &json!({"error": "削除対象IDがありません。"}));
    }
    let uid = user_id(&x);
    let r = write("masters.roll_master_delete", &uid, |c| {
        tx(c, || delete(c, &x["id"])).map(|n| json!({"ok": true, "deleted": n, "message": "ロールを削除しました。"}))
    });
    reply(r, DELETE_FAIL)
}

/// `POST /api/roll-master/delete-all`。範囲の `equipment` は「送ってきたかどうか」で見る（空文字は「設備の入っていない行」）。
pub fn delete_all_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let scope = py_strip(&py_str_or_empty(x.get("scope").unwrap_or(&Value::Null))).to_string();
    let eq = x.get("equipment").filter(|v| !v.is_null()).map(py_str);
    let apply = x.get("apply").is_some_and(truthy);
    let uid = user_id(&x);
    let r = write("masters.roll_master_delete_all", &uid, |c| {
        let r = tx(c, || delete_all(c, &scope, eq.as_deref(), !apply))?;
        let label = str_of(&r, "label");
        let msg = if apply {
            format!("{}件を削除しました（{label}）。", r.get("deleted").and_then(Value::as_i64).unwrap_or(0))
        } else {
            format!("{label}のロール {}件を削除します（全{}件）。", r["count"], r["total"])
        };
        let mut out = r;
        out.insert("ok".into(), json!(true));
        out.insert("message".into(), json!(msg));
        Ok(Value::Object(out))
    });
    reply(r, WIPE_FAIL)
}

/// Python の `base64.b64decode`（アルファベット以外の字は読み捨てる・パディングが足りなければ断る）。
fn b64_decode(s: &str) -> Result<Vec<u8>, ()> {
    let mut acc: Vec<u8> = Vec::new();
    let (mut pads, mut data) = (0, 0);
    for ch in s.bytes() {
        let v = match ch {
            b'A'..=b'Z' => ch - b'A',
            b'a'..=b'z' => ch - b'a' + 26,
            b'0'..=b'9' => ch - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                pads += 1;
                continue;
            }
            _ => continue,
        };
        if pads > 0 {
            continue; // 「=」のあとの字は読み捨てる
        }
        acc.push(v);
        data += 1;
    }
    let need = (4 - data % 4) % 4;
    if data % 4 == 1 || (need > 0 && pads < need) {
        return Err(());
    }
    let mut out = Vec::new();
    for chunk in acc.chunks(4) {
        let n = chunk.iter().fold(0u32, |a, v| (a << 6) | u32::from(*v)) << (6 * (4 - chunk.len()));
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&bytes[..chunk.len() * 6 / 8]);
    }
    Ok(out)
}

/// `POST /api/roll-master/import`。**既定は下見**（`apply` を付けたときだけ書く）。
pub fn import_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let b64 = py_str_or_empty(x.get("fileBase64").unwrap_or(&Value::Null));
    if b64.is_empty() {
        return Reply::json(400, &json!({"error": "ファイルがありません。"}));
    }
    let head: String = b64.chars().take(200).collect();
    let b64 = if head.contains(',') && b64.trim().starts_with("data:") {
        b64.split_once(',').map_or(b64.as_str(), |(_, r)| r).to_string()
    } else {
        b64
    };
    let Ok(data) = b64_decode(&b64) else {
        return Reply::json(400, &json!({"error": "ファイルを読み取れませんでした（送信の途中で壊れた可能性があります）。"}));
    };
    let apply = x.get("apply").is_some_and(truthy);
    let replace = py_strip(&py_str_or_empty(x.get("replace").unwrap_or(&Value::Null))).to_string();
    let uid = user_id(&x);
    // 取り込みの理由つきの断り（Python の `XlsxError`）は 400・本当の失敗は 500
    let r = write("masters.roll_master_import", &uid, |c| {
        tx(c, || match import_rows(c, &uid, &data, !apply, &replace) {
            Ok(r) => Ok(Ok(r)),
            Err(ImportError::Reason(m)) => Ok(Err(m)),
            Err(ImportError::Db(e)) => Err(e),
        })
    });
    let w = match r {
        Err(denied) => return denied,
        Ok(w) => w,
    };
    let mut out = match w.value {
        Ok(Ok(r)) => {
            let n_rm = r.get("removeCount").and_then(Value::as_i64).unwrap_or(0);
            let skipped = r["skipped"].as_array().map_or(0, Vec::len);
            let mut msg = if apply {
                let mut m = format!(
                    "{}件を取り込みました（追加{}・上書き{}",
                    r.get("saved").and_then(Value::as_i64).unwrap_or(0),
                    r["add"],
                    r["update"]
                );
                m += &if replace.is_empty() {
                    "）。".to_string()
                } else {
                    format!("・削除{}）。", r.get("removed").and_then(Value::as_i64).unwrap_or(0))
                };
                m
            } else {
                let mut m = format!("取り込むと 追加{}件・上書き{}件", r["add"], r["update"]);
                m += &if replace.is_empty() { " になります。".to_string() } else { format!("・削除{n_rm}件 になります。") };
                m
            };
            if skipped > 0 {
                msg += &format!(" 取り込めない行が{skipped}件あります。");
            }
            let mut body = r;
            body.insert("ok".into(), json!(true));
            body.insert("message".into(), json!(msg));
            Reply::json(200, &Value::Object(body))
        }
        Ok(Err(m)) => Reply::json(400, &json!({"error": m})),
        Err(e) => Reply::json(500, &json!({"error": format!("ロールマスタの取り込みに失敗しました: {e}")})),
    };
    if !w.notice.is_empty() {
        out.headers.push(("X-WL-Master-Notice".into(), crate::statics::url_quote(&w.notice)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sqlfn;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        sqlfn::register(&c).unwrap();
        c.execute("CREATE TABLE [設備マスタ] ([設備ID] INTEGER PRIMARY KEY, [設備名] TEXT, [表示順] INTEGER, [有効] INTEGER)", []).unwrap();
        for (i, n) in ["設備Ａ", "設備B", "無効設備"].iter().enumerate() {
            c.execute(
                "INSERT INTO [設備マスタ] ([設備名],[表示順],[有効]) VALUES (?,?,?)",
                rusqlite::params![n, i as i64, i64::from(*n != "無効設備")],
            )
            .unwrap();
        }
        c
    }

    fn body(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    fn put(c: &Connection, v: Value) -> Result<i64, Fail> {
        upsert(c, "u", &body(v), None, Aim::Find)
    }

    fn msg<T: std::fmt::Debug>(r: Result<T, Fail>) -> String {
        match r {
            Err(Fail::Value(m)) => m,
            other => panic!("断るはず: {other:?}"),
        }
    }

    fn row(c: &Connection, id: i64) -> Map<String, Value> {
        roll_rows(c, true).unwrap().into_iter().find(|x| x["id"] == json!(id)).unwrap()
    }

    #[test]
    fn 鍵は設備名を寄せ_径は6桁で丸め_備考は空白と改行だけ寄せる() {
        let a = roll_key("設備Ａ ", " R1 ", "上", Some(300.0), Some(290.0), "メモ\r\n");
        assert_eq!(a, roll_key("設備A", "R1", "上", Some(300.000_000_4), Some(290.0), "メモ"));
        assert_ne!(a, roll_key("設備A", "R1", "上", Some(300.1), Some(290.0), "メモ"));
        assert_eq!(roll_key("A", "r", "", None, None, "ﾒﾓ").5, "ﾒﾓ", "備考は全角半角を寄せない");
    }

    #[test]
    fn 索引は言われた列だけで引き_未記入の接触面だけを拾い_絞れなければ断る() {
        let rows = |v: &[(i64, &str, &str, Option<f64>)]| {
            v.iter()
                .map(|(id, f, n, d)| IndexRow {
                    id: *id,
                    equipment: "A".into(),
                    name: (*n).into(),
                    face: (*f).into(),
                    dmax: *d,
                    dmin: None,
                    note: String::new(),
                })
                .collect()
        };
        let ix = RollIndex::new(rows(&[(1, "上", "R", None), (2, "下", "R", None)]));
        let t = |face: Option<&'static str>| Told { equipment: "A", name: "R", face, ..Told::default() };
        assert_eq!(ix.find(&t(Some("上"))), (Some(1), Some(Why::Exact)));
        assert_eq!(ix.find(&t(None)), (None, Some(Why::Ambiguous)), "接触面を言わなければ2本あって絞れない");
        assert_eq!(ix.find(&t(Some("上下"))), (None, None), "無ければ追加");
        let ix = RollIndex::new(rows(&[(7, "", "R", None)]));
        assert_eq!(ix.find(&t(Some("上"))), (Some(7), Some(Why::Blank)), "未記入の接触面は「まだ分類していない」");
        let mut ix = RollIndex::new(rows(&[(1, "上", "R", None), (2, "下", "R", None)]));
        assert_eq!(ix.take(&t(Some("上"))).0, Some(1));
        assert_eq!(ix.rest().iter().map(|r| r.id).collect::<Vec<_>>(), vec![2], "当たらなかった行が残りの候補");
    }

    #[test]
    fn 登録_直す_渡していない項目は残る() {
        let c = conn();
        let id = put(
            &c,
            json!({"equipment": "設備A", "name": "R1", "contactFace": "上", "diaMax": "100", "diaMin": 90, "refNo": "B1", "note": "n"}),
        )
        .unwrap();
        let r = row(&c, id);
        assert_eq!(
            (r["equipment"].as_str(), r["diaMax"].as_f64(), r["refNo"].as_str()),
            (Some("設備Ａ"), Some(100.0), Some("B1")),
            "綴りは設備マスタへ寄る"
        );
        upsert(&c, "u2", &body(json!({"note": "n2"})), None, Aim::Row(id)).unwrap();
        let r = row(&c, id);
        assert_eq!(
            (r["diaMax"].as_f64(), r["diaMin"].as_f64(), r["refNo"].as_str(), r["note"].as_str()),
            (Some(100.0), Some(90.0), Some("B1"), Some("n2"))
        );
        // 鍵に備考が入っているので、備考だけ違う行は別のロール（直すにはIDを渡す）
        let other = put(&c, json!({"equipment": "設備A", "name": "R1", "contactFace": "上", "note": "n3"})).unwrap();
        assert_ne!(other, id);
        let by: String = c.query_row("SELECT [更新者ID] FROM [ロールマスタ] WHERE [ロールID]=?", [id], |x| x.get(0)).unwrap();
        assert_eq!(by, "u2");
    }

    #[test]
    fn 断る理由は名指しで言う() {
        let c = conn();
        assert!(msg(put(&c, json!({"name": "R"}))).contains("設備を選んでください"));
        assert!(msg(put(&c, json!({"equipment": "*", "name": "R"}))).contains("すべての設備"));
        assert!(msg(put(&c, json!({"equipment": "設備A,設備B", "name": "R"}))).contains("1つだけ"));
        assert!(msg(put(&c, json!({"equipment": "ない設備", "name": "R"}))).contains("「ない設備」がありません"));
        assert!(msg(put(&c, json!({"equipment": "無効設備", "name": "R"}))).contains("がありません"), "無効な設備は選べない");
        assert!(msg(put(&c, json!({"equipment": "設備A"}))).contains("ロール名"));
        assert!(msg(put(&c, json!({"equipment": "設備A", "name": "R", "diaMax": 10, "diaMin": 20}))).contains("MINがMAXより大きく"));
        let id = put(&c, json!({"equipment": "設備A", "name": "R", "contactFace": "上"})).unwrap();
        assert_eq!(put(&c, json!({"equipment": "設備A", "name": "R", "contactFace": "上"})).unwrap(), id, "同じ組み合わせは上書き");
        let other = put(&c, json!({"equipment": "設備A", "name": "R", "contactFace": "下"})).unwrap();
        assert_ne!(other, id, "接触面ちがいは別の行");
        let m = msg(upsert(&c, "u", &body(json!({"contactFace": "上"})), None, Aim::Row(other)));
        assert!(m.contains("登録済みです") && m.contains("接触面 上") && m.contains("ロール径MAX 未設定"), "{m}");
        assert!(
            msg(put(&c, json!({"equipment": "設備A", "name": "R"}))).contains("のどれかが違う行が複数"),
            "接触面を言わずに2本へは当てない"
        );
    }

    #[test]
    fn まとめて消す_下見と実際が同じ() {
        let c = conn();
        for (eq, n) in [("設備A", "R1"), ("設備A", "R2"), ("設備B", "R1")] {
            put(&c, json!({"equipment": eq, "name": n})).unwrap();
        }
        let dry = delete_all(&c, "equipment", Some("設備Ａ"), true).unwrap();
        assert_eq!((dry["count"].as_i64(), dry["total"].as_i64(), dry["dryRun"].as_bool()), (Some(2), Some(3), Some(true)));
        assert_eq!(roll_rows(&c, true).unwrap().len(), 3, "下見は消さない");
        let done = delete_all(&c, "equipment", Some("設備A"), false).unwrap();
        assert_eq!(done["deleted"].as_i64(), Some(2));
        assert!(msg(delete_all(&c, "", None, true)).contains("消す範囲"));
        assert!(msg(delete_all(&c, "equipment", None, true)).contains("どの設備"));
        assert_eq!(delete_all(&c, "all", None, false).unwrap()["deleted"].as_i64(), Some(1));
    }

    fn sheet(rows: Vec<Vec<&str>>) -> Vec<u8> {
        let all: Vec<Vec<Value>> = rows.into_iter().map(|r| r.into_iter().map(|v| json!(v)).collect()).collect();
        crate::xlsx::write_sheet(&all[0], &all[1..], None, "ロール").unwrap()
    }

    #[test]
    fn excel_の取り込み_下見_追加と上書き_飛ばした行は理由つき() {
        let c = conn();
        let id = put(&c, json!({"equipment": "設備A", "name": "R1", "contactFace": "上", "entryPos": "入側", "refNo": "B0"})).unwrap();
        let file = sheet(vec![
            vec!["設備名", "ロール名", "接触面", "ロール径MAX", "基準番号", "有効"],
            vec!["設備A", "R1", "上", "", "007", "有効"],
            vec!["設備B", "R2", "下", "300", "", "無効"],
            vec!["ない設備", "R3", "", "", "", ""],
            vec!["設備A", "", "", "", "", ""],
            vec!["設備B", "R4", "", "abc", "", ""],
            vec!["設備B", "R2", "下", "300", "", ""],
        ]);
        let dry = import_rows(&c, "u", &file, true, "").ok().unwrap();
        assert_eq!((dry["add"].as_i64(), dry["update"].as_i64(), dry["dryRun"].as_bool()), (Some(1), Some(1), Some(true)));
        let why: Vec<String> = dry["skipped"].as_array().unwrap().iter().map(|s| s["why"].as_str().unwrap().to_string()).collect();
        assert_eq!(why.len(), 4, "{why:?}");
        assert!(
            why.iter().any(|w| w.contains("ロール名が空"))
                && why.iter().any(|w| w.contains("数として読めません"))
                && why.iter().any(|w| w.contains("行目にもあります"))
        );
        assert_eq!(roll_rows(&c, true).unwrap().len(), 1, "下見は書かない");
        let done = import_rows(&c, "u", &file, false, "").ok().unwrap();
        assert_eq!((done["saved"].as_i64(), done["removed"].as_i64()), (Some(2), Some(0)));
        let r = row(&c, id);
        assert_eq!((r["refNo"].as_str(), r["entryPos"].as_str()), (Some("007"), Some("入側")), "先頭ゼロは残り・触っていない列も残る");
        let rows = roll_rows(&c, true).unwrap();
        let r2 = rows.iter().find(|x| x["name"] == json!("R2")).unwrap();
        assert_eq!((r2["diaMax"].as_f64(), r2["enabled"].as_bool()), (Some(300.0), Some(false)));
    }

    /// 書き出したファイルをそのまま取り込み直しても、1本も増えず・減らず・断られない。空の鍵は「空欄という値」で、ほかの行が名指しした
    /// 行には当てない。
    #[test]
    fn excel_の往復_空の備考と_備考ちがいが並んでも_1本ずつ残る() {
        let all = |c: &Connection| {
            let of = |x: &Map<String, Value>| (x["note"].as_str().unwrap_or("").to_string(), x["refNo"].as_str().unwrap_or("").to_string());
            let mut v: Vec<_> = roll_rows(c, true).unwrap().iter().map(of).collect();
            v.sort();
            v
        };
        let head = vec!["設備名", "ロール名", "接触面", "ロール径MAX", "ロール径MIN", "備考", "基準番号"];
        let line = |note, no| vec!["設備A", "R", "上", "300", "", note, no];
        let want = [("", "1"), ("予備", "2")].map(|(a, b)| (a.to_string(), b.to_string()));
        for rows in [vec![line("", "1"), line("予備", "2")], vec![line("予備", "2"), line("", "1")]] {
            let c = conn();
            let file = sheet(std::iter::once(head.clone()).chain(rows).collect());
            for (what, count) in [("まっさらへ", (2, 0)), ("もう一度", (0, 2))] {
                let got = import_rows(&c, "u", &file, false, "file").ok().expect(what);
                assert_eq!((got["add"].as_i64().unwrap(), got["update"].as_i64().unwrap()), count, "{what} {:?}", got["skipped"]);
                assert_eq!(all(&c), want, "{what}");
            }
        }
        // 片方だけ在る所へ両方を入れる
        let c = conn();
        put(&c, json!({"equipment": "設備A", "name": "R", "contactFace": "上", "diaMax": 300, "note": "予備", "refNo": "旧"})).unwrap();
        let got = import_rows(&c, "u", &sheet(vec![head, line("", "1"), line("予備", "2")]), false, "").ok().unwrap();
        assert_eq!((got["add"].as_i64(), got["update"].as_i64()), (Some(1), Some(1)));
        assert_eq!(all(&c), want, "名指しされた行は、空の行に取られない");
    }

    #[test]
    fn excel_の入れ替え_ファイルの設備だけ_全設備_読めない行があれば断る() {
        let c = conn();
        for (eq, n) in [("設備A", "旧1"), ("設備A", "R1"), ("設備B", "旧2")] {
            put(&c, json!({"equipment": eq, "name": n})).unwrap();
        }
        let file = sheet(vec![vec!["設備名", "ロール名"], vec!["設備A", "R1"]]);
        let dry = import_rows(&c, "u", &file, true, "file").ok().unwrap();
        assert_eq!((dry["removeCount"].as_i64(), dry["keptNoEquipment"].as_i64()), (Some(1), Some(0)), "ファイルに出る設備Aの旧1だけ");
        import_rows(&c, "u", &file, false, "file").ok().unwrap();
        let names: Vec<String> = roll_rows(&c, true).unwrap().iter().map(|x| x["name"].as_str().unwrap().to_string()).collect();
        assert!(names.contains(&"R1".into()) && names.contains(&"旧2".into()) && !names.contains(&"旧1".into()), "{names:?}");
        import_rows(&c, "u", &file, false, "all").ok().unwrap();
        assert_eq!(roll_rows(&c, true).unwrap().len(), 1, "全設備を入れ替える");
        let bad = sheet(vec![vec!["設備名", "ロール名"], vec!["設備A", "R1"], vec!["ない", "X"]]);
        assert!(import_rows(&c, "u", &bad, true, "all").ok().unwrap().contains_key("blocked"));
        match import_rows(&c, "u", &bad, false, "all") {
            Err(ImportError::Reason(m)) => assert!(m.contains("入れ替えられません")),
            _ => panic!("読めない行があれば入れ替えない"),
        }
        match import_rows(&c, "u", &file, true, "ぜんぶ") {
            Err(ImportError::Reason(m)) => assert!(m.contains("取り込み方")),
            _ => panic!(),
        }
        match import_rows(&c, "u", &sheet(vec![vec!["設備名", "備考"]]), true, "") {
            Err(ImportError::Reason(m)) => assert!(m.contains("見出しに ロール名 がありません")),
            _ => panic!(),
        }
    }

    #[test]
    fn 前の版の移行_カンマは割り_全設備は保留にする() {
        let c = conn();
        ensure(&c).unwrap();
        for (eq, n) in [("設備A,設備B", "R1"), ("*", "R2")] {
            c.execute("INSERT INTO [ロールマスタ] ([設備名],[ロール名],[有効],[備考]) VALUES (?,?,-1,'元')", [eq, n]).unwrap();
        }
        let got = migrate_single_equipment(&c, "m").unwrap();
        assert_eq!(got, (1, 1, 1, 0));
        let rows = roll_rows(&c, true).unwrap();
        assert_eq!(rows.iter().filter(|x| x["name"] == json!("R1")).count(), 2);
        let held = rows.iter().find(|x| x["name"] == json!("R2")).unwrap();
        assert_eq!((held["equipment"].as_str(), held["enabled"].as_bool()), (Some(""), Some(false)));
        assert!(held["note"].as_str().unwrap().starts_with("【移行】") && held["note"].as_str().unwrap().ends_with("元"));
        assert_eq!(
            migrate_single_equipment(&c, "m").unwrap(),
            (0, 0, 0, 0),
            "2度目は何もしない（設備名が空になった保留の行は「*」ではない）"
        );
    }

    #[test]
    fn base64_は_python_と同じ読み方() {
        assert_eq!(b64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(b64_decode("aGVs\nbG8=").unwrap(), b"hello", "改行などは読み捨てる");
        assert!(b64_decode("aGVsbG8").is_err(), "パディングが足りなければ断る");
        assert_eq!(b64_decode("YQ==").unwrap(), b"a");
        assert!(b64_decode("A").is_err());
    }
}
