//! 帳票ブロックマスタ（帳票へ足す「自分で作った塊」と、既定の塊の設定）を書く側（P4・§9.753）。
//!
//! **この表を書くのはここの1か所**（表の用意・種・登録・更新・削除と、項目名の変更を`[内容]`へ追従させる書き）。
//!
//! 「掃除」（保存する値の整え方）もここが持つ: 幅・行数を規格の数へ寄せる・種別／繰り返し／向き／最大表示／欄のラベル位置／欄の揃えを
//! 呼び名でも受けて知らない値は既定へ倒す・列数を 0〜12 へ丸める・渡していない設定は今の値のまま・既定の塊と同じ名前の自作を断る。
//! 読んで画面へ答える側は[`crate::report_block_read`]。
//!
//! 種（組み込みの塊・既定セル）は`report_block_seeds.json`を読み込む。

use crate::flags::{flag_of, text_or, OFF_WORDS};
use crate::master_http::{blank, body_of, int_of, reply, tx, user_id, write};
use crate::pyish::{py_str_or_empty, py_strip, truthy};
use crate::table_def::{Fail, TableDef};
use crate::{Ask, Reply};
use rusqlite::{params, Connection};
use serde_json::{json, Map, Value};

pub(crate) const TABLE: &str = "帳票ブロックマスタ";
pub(crate) const SPANS: [i64; 5] = [3, 4, 6, 8, 12];
pub(crate) const ROWS: [i64; 7] = [2, 3, 4, 5, 6, 8, 12];
pub(crate) const CONTENT_COLS_MAX: i64 = 12;
pub(crate) const AREA_KIND: &str = "エリア";
const REPEAT_CHILD: &str = "子ロット";
const REPEAT_DIR_ROW: &str = "横";
const FULL_MAX: &str = "最大";
const FULL_ACTUAL: &str = "データなり";
const SIDE: &str = "横";
const STACK: &str = "上下";
const SEEDED_KEY: &str = "__rb_default_cells_seeded__";
const SEEDS_JSON: &str = include_str!("report_block_seeds.json");

/// 呼び名 → 保存形（画面の汎用フォームは文字列の選択欄しか持たないので、呼び名でも受ける）。
pub(crate) const KIND_LABELS: [(&str, &str); 2] = [("項目の並び", ""), ("エリア（枠と文字）", AREA_KIND)];
pub(crate) const REPEAT_LABELS: [(&str, &str); 2] = [("このロット全体（1回だけ）", ""), ("分割後の子ロットごと", REPEAT_CHILD)];
pub(crate) const REPEAT_DIR_LABELS: [(&str, &str); 2] = [("縦に積む（既定）", ""), ("横に並べる", REPEAT_DIR_ROW)];
pub(crate) const FULL_LABELS: [(&str, &str); 3] =
    [("この塊のふつうの出し方（既定）", ""), ("いつも最大数で出す（足りないぶんは空欄）", FULL_MAX), ("記録された数だけ出す", FULL_ACTUAL)];
pub(crate) const FACT_LABELS: [(&str, &str); 3] =
    [("器の幅に合わせる（既定）", ""), ("ラベルは左・値は右", SIDE), ("ラベルは上・値は下", STACK)];
pub(crate) const ALIGN_LABELS: [(&str, &str); 4] = [("自動", ""), ("左", "left"), ("中央", "center"), ("右", "right")];
pub(crate) const ALIGNS: [&str; 3] = ["left", "center", "right"];

pub fn table() -> TableDef {
    TableDef::new(
        TABLE,
        "ブロックID",
        &[
            ("設備名", "TEXT"),
            ("ブロック名", "TEXT"),
            ("表示順", "INTEGER"),
            ("幅", "INTEGER"),
            ("行数", "INTEGER"),
            ("内容", "TEXT"),
            ("備考", "TEXT"),
            ("有効", "INTEGER"),
            ("組み込みキー", "TEXT"),
            ("内訳列数", "INTEGER"),
            ("種別", "TEXT"),
            ("文字", "TEXT"),
            ("繰返", "TEXT"),
            ("繰返方向", "TEXT"),
            ("最大表示", "TEXT"),
            ("欄のラベル位置", "TEXT"),
            ("欄の揃え", "TEXT"),
        ],
        "[表示順],[ブロックID]",
    )
    .expect("帳票ブロックマスタの列定義")
}

// ---- 整え方（掃除） ------------------------------------------------------------------------------------------------

/// `str(v or '').strip()`。
fn s_of(v: &Value) -> String {
    if truthy(v) {
        py_strip(&py_str_or_empty(v)).to_string()
    } else {
        String::new()
    }
}

fn opt_s(v: Option<&Value>) -> String {
    v.map(s_of).unwrap_or_default()
}

/// Python の `int(v)`（真偽値は 0/1・数でない字と null は失敗）。
fn py_int(v: &Value) -> Option<i64> {
    match v {
        Value::Bool(b) => Some(i64::from(*b)),
        Value::Null => None,
        other => int_of(other).ok(),
    }
}

/// 規格の数のうち、いちばん近いもの（同じ近さなら並びの先）。
fn nearest(set: &[i64], n: i64) -> i64 {
    *set.iter().min_by_key(|s| (**s - n).abs()).unwrap_or(&set[0])
}

pub fn normalize_span(v: &Value) -> i64 {
    py_int(v).map(|n| nearest(&SPANS, n)).unwrap_or(6)
}

pub fn normalize_rows(v: &Value) -> i64 {
    match py_int(v) {
        None => 0,
        Some(n) if n <= 0 => 0,
        Some(n) => nearest(&ROWS, n),
    }
}

/// 呼び名でも受けて、`accept`に入るものだけ通す（知らない値は既定の`''`へ倒す）。
fn vocab(v: Option<&Value>, labels: &[(&str, &str)], accept: &[&str]) -> String {
    let mut s = opt_s(v);
    if let Some((_, to)) = labels.iter().find(|(l, _)| *l == s) {
        s = (*to).to_string();
    }
    if accept.contains(&s.as_str()) {
        s
    } else {
        String::new()
    }
}

pub fn normalize_kind(v: Option<&Value>) -> String {
    vocab(v, &KIND_LABELS, &[AREA_KIND])
}
pub fn normalize_repeat(v: Option<&Value>) -> String {
    vocab(v, &REPEAT_LABELS, &[REPEAT_CHILD])
}
pub fn normalize_repeat_dir(v: Option<&Value>) -> String {
    vocab(v, &REPEAT_DIR_LABELS, &[REPEAT_DIR_ROW])
}
pub fn normalize_full(v: Option<&Value>) -> String {
    vocab(v, &FULL_LABELS, &[FULL_MAX, FULL_ACTUAL])
}
pub fn normalize_fact_label(v: Option<&Value>) -> String {
    vocab(v, &FACT_LABELS, &[SIDE, STACK])
}
pub fn normalize_fact_align(v: Option<&Value>) -> String {
    vocab(v, &ALIGN_LABELS, &ALIGNS)
}

// ---- 種 --------------------------------------------------------------------------------------------------------------

pub(crate) struct Seed {
    pub key: String,
    span: i64,
    rows: i64,
    cols: i64,
    pub content: String,
    kind: String,
    text: String,
}

pub(crate) struct Seeds {
    pub builtins: Vec<Seed>,
    pub cells: Map<String, Value>,
    pub auto: Vec<String>,
}

pub(crate) fn seeds() -> Seeds {
    let v: Value = serde_json::from_str(SEEDS_JSON).expect("report_block_seeds.json");
    let text = |a: &Value, i: usize| a.get(i).map(py_str_or_empty).unwrap_or_default();
    let num = |a: &Value, i: usize| a.get(i).and_then(Value::as_i64).unwrap_or(0);
    Seeds {
        builtins: v["seeds"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|a| Seed {
                key: text(a, 0),
                span: num(a, 1),
                rows: num(a, 2),
                cols: num(a, 3),
                content: text(a, 4),
                kind: text(a, 5),
                text: text(a, 6),
            })
            .collect(),
        cells: v["defaultCells"].as_object().cloned().unwrap_or_default(),
        auto: v["autoSeedCells"].as_array().cloned().unwrap_or_default().iter().map(py_str_or_empty).collect(),
    }
}

fn builtin_keys() -> Vec<String> {
    seeds().builtins.into_iter().map(|s| s.key).collect()
}

// ---- 表の用意 ----------------------------------------------------------------------------------------------------------

/// 足りない既定の塊の行だけ入れる。初回（組み込みの行が1つも無い）だけ、既にある自作の塊を後ろへ送る。
fn seed_builtins(c: &Connection) -> Result<bool, Fail> {
    let mut st = c.prepare("SELECT [組み込みキー] FROM [帳票ブロックマスタ] WHERE [組み込みキー] IS NOT NULL AND [組み込みキー]<>''")?;
    let have: Vec<String> =
        st.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?.iter().map(|s| py_strip(s).to_string()).collect();
    drop(st);
    let all = seeds();
    let todo: Vec<&Seed> = all.builtins.iter().filter(|s| !have.contains(&s.key)).collect();
    if todo.is_empty() {
        return Ok(false);
    }
    let base = if have.is_empty() {
        c.execute("UPDATE [帳票ブロックマスタ] SET [表示順]=COALESCE([表示順],0)+1000", [])?;
        0
    } else {
        c.query_row("SELECT MAX([表示順]) FROM [帳票ブロックマスタ]", [], |r| r.get::<_, Option<i64>>(0))?.unwrap_or(0)
    };
    for (i, s) in todo.iter().enumerate() {
        c.execute(
            "INSERT INTO [帳票ブロックマスタ] ([設備名],[ブロック名],[表示順],[幅],[行数],[内容],[備考],[有効],[組み込みキー],[内訳列数],[種別],[文字],\
             [登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,?,?,'',-1,?,?,?,?,?,?,Now(),Now())",
            params!["*", s.key, base + (i as i64 + 1) * 10, s.span, s.rows, s.content, s.key, s.cols, s.kind, s.text, "migrate:seed", "migrate:seed"],
        )?;
    }
    Ok(true)
}

/// パス設定マスタへ1項目を書く（`db_access.set_path_config`の写し。空なら行を消す）。
pub(crate) fn set_path_config(c: &Connection, key: &str, value: &str, uid: &str) -> Result<(), Fail> {
    if !crate::master::has_table(c, "パス設定マスタ")? {
        c.execute(
            "CREATE TABLE [パス設定マスタ] ([設定キー] TEXT PRIMARY KEY, [設定値] TEXT, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)",
            [],
        )?;
    }
    crate::table_def::add_columns(c, "パス設定マスタ", crate::table_def::AUDIT)?;
    let value = value.trim();
    if value.is_empty() {
        c.execute("DELETE FROM [パス設定マスタ] WHERE [設定キー]=?", [key])?;
    } else if c
        .execute("UPDATE [パス設定マスタ] SET [設定値]=?,[更新者ID]=?,[更新日時]=Now() WHERE [設定キー]=?", params![value, uid, key])?
        == 0
    {
        c.execute(
            "INSERT INTO [パス設定マスタ] ([設定キー],[設定値],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,Now(),Now())",
            params![key, value, uid, uid],
        )?;
    }
    Ok(())
}

/// 既定セルを持つ塊のうち自動で種をまくものだけ、`[内容]`が空なら**1度だけ**入れる（目印はパス設定マスタ）。
fn seed_default_cells(c: &Connection) -> Result<i64, Fail> {
    if crate::master::path_config_rows(c)?.contains_key(SEEDED_KEY) {
        return Ok(0);
    }
    let all = seeds();
    let mut made = 0;
    for key in &all.auto {
        let Some(d) = all.cells.get(key) else { continue };
        let content = d["content"].as_str().unwrap_or_default();
        let dcols = d["cols"].as_i64().unwrap_or(0);
        let mut st = c.prepare("SELECT [ブロックID],[内容],[内訳列数] FROM [帳票ブロックマスタ] WHERE [組み込みキー]=?")?;
        let rows: Vec<(i64, Option<String>, Option<i64>)> =
            st.query_map([key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
        drop(st);
        for (bid, cur, cols) in rows {
            if !py_strip(&cur.unwrap_or_default()).is_empty() {
                continue;
            }
            let cols = cols.unwrap_or(0);
            c.execute(
                "UPDATE [帳票ブロックマスタ] SET [内容]=?,[内訳列数]=?,[更新者ID]=?,[更新日時]=Now() WHERE [ブロックID]=?",
                params![content, if cols != 0 { cols } else { dcols }, "migrate:cells", bid],
            )?;
            made += 1;
        }
    }
    set_path_config(c, SEEDED_KEY, "done", "migrate:cells")?;
    Ok(made)
}

/// 用意が要らないか（表も列も既定の塊も既定セルの目印も揃っている）。**読むだけ**なので、読み出しのたびに呼んでも錠を取らない。
pub(crate) fn is_ready(c: &Connection) -> Result<bool, Fail> {
    let t = table();
    if !t.exists(c)? {
        return Ok(false);
    }
    let have = crate::master::columns(c, TABLE)?;
    if !t.all_names().iter().all(|n| have.contains(n)) {
        return Ok(false);
    }
    let mut st = c.prepare("SELECT [組み込みキー] FROM [帳票ブロックマスタ] WHERE [組み込みキー] IS NOT NULL AND [組み込みキー]<>''")?;
    let keys: Vec<String> = st.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<_, _>>()?;
    drop(st);
    let keys: Vec<String> = keys.iter().map(|k| py_strip(k).to_string()).collect();
    Ok(builtin_keys().iter().all(|k| keys.contains(k)) && crate::master::path_config_rows(c)?.contains_key(SEEDED_KEY))
}

/// 表を用意する（無ければ作る・足りない列を足す・足りない既定の塊と既定セルを入れる）。作ったときだけ true。
pub fn ensure(c: &Connection) -> Result<bool, Fail> {
    let t = table();
    if !t.exists(c)? {
        t.create(c)?;
        seed_builtins(c)?;
        seed_default_cells(c)?;
        return Ok(true);
    }
    let had_kind = crate::master::columns(c, TABLE)?.iter().any(|h| h == "種別");
    t.add_missing(c)?;
    // `[種別]`を足したその場だけ、既にあるラベル貼付スペースの行をエリアへ移す
    if !had_kind {
        c.execute(
            "UPDATE [帳票ブロックマスタ] SET [種別]=?,[文字]=COALESCE(NULLIF([文字],''),[ブロック名]) WHERE [組み込みキー]='ラベル貼付スペース'",
            [AREA_KIND],
        )?;
    }
    seed_builtins(c)?;
    seed_default_cells(c)?;
    Ok(false)
}

// ---- 書く -------------------------------------------------------------------------------------------------------------

/// 保存する1件（画面の本文の鍵のうち、書く物。`None`＝渡していない＝今の値のまま）。
#[derive(Default)]
pub struct Input {
    pub id: Option<i64>,
    pub equipment: Value,
    pub name: String,
    pub order: Option<i64>,
    pub span: Option<Value>,
    pub rows: Option<Value>,
    pub content: Option<Value>,
    pub note: Option<Value>,
    pub enabled: Option<bool>,
    pub cols: Option<Value>,
    pub kind: Option<Value>,
    pub text: Option<Value>,
    pub repeat: Option<Value>,
    pub repeat_dir: Option<Value>,
    pub full: Option<Value>,
    pub label_place: Option<Value>,
    pub fact_align: Option<Value>,
}

fn s(m: &Map<String, Value>, k: &str) -> String {
    m.get(k).map(py_str_or_empty).unwrap_or_default()
}

/// 作る・直す。→ 行ID。**渡していない設定は今の値のまま**（全置換の書き込みなので、渡し忘れで黙って消えない）。
pub fn upsert(c: &Connection, uid: &str, i: &Input) -> Result<i64, Fail> {
    ensure(c)?;
    let t = table();
    let name = py_strip(&i.name).to_string();
    if name.is_empty() {
        return Err(Fail::Value("ブロック名を入力してください。".into()));
    }
    let hit: Map<String, Value> = match i.id {
        Some(id) => t.get(c, &json!(id))?.unwrap_or_default(),
        None => Map::new(),
    };
    let g = |k: &str| hit.get(k).filter(|v| !v.is_null());
    let cur_builtin = s_of(&hit.get("組み込みキー").cloned().unwrap_or(Value::Null));
    let cur_cols = g("内訳列数").and_then(py_int).unwrap_or(0);
    let cur_enabled = g("有効").map(truthy).unwrap_or(true);
    let equipment = {
        let given = s_of(&i.equipment);
        if !given.is_empty() {
            given
        } else {
            let cur = opt_s(hit.get("設備名"));
            if cur.is_empty() {
                "*".to_string()
            } else {
                cur
            }
        }
    };
    let pick = |new: &Option<Value>, key: &str| -> String {
        new.as_ref().map(|v| if truthy(v) { py_str_or_empty(v) } else { String::new() }).unwrap_or_else(|| s(&hit, key))
    };
    let content = pick(&i.content, "内容");
    let note = pick(&i.note, "備考");
    let span = i.span.clone().or_else(|| g("幅").cloned()).unwrap_or(json!(6));
    let rows = i.rows.clone().or_else(|| g("行数").cloned()).unwrap_or(json!(0));
    let enabled = i.enabled.unwrap_or(cur_enabled);
    let builtin = cur_builtin;
    if builtin.is_empty() && builtin_keys().contains(&name) {
        return Err(Fail::Value(format!(
            "「{name}」は画面がもともと持っている塊の名前です。同じ名前の塊を2つ置くと、紙がどちらを出すか決められません\
             （並び・幅・高さは名前を鍵に覚えるため）。既定の塊を直したいならその行を編集し、別の塊なら違う名前を付けてください。"
        )));
    }
    let kind_of = |new: &Option<Value>, key: &str, f: fn(Option<&Value>) -> String| match new {
        Some(v) => f(Some(v)),
        None => f(hit.get(key)),
    };
    let kind = kind_of(&i.kind, "種別", normalize_kind);
    let repeat = kind_of(&i.repeat, "繰返", normalize_repeat);
    let repeat_dir = kind_of(&i.repeat_dir, "繰返方向", normalize_repeat_dir);
    let full = kind_of(&i.full, "最大表示", normalize_full);
    let label_place = kind_of(&i.label_place, "欄のラベル位置", normalize_fact_label);
    let fact_align = kind_of(&i.fact_align, "欄の揃え", normalize_fact_align);
    let text = pick(&i.text, "文字");
    let cols = match &i.cols {
        None => cur_cols,
        Some(v) if !truthy(v) => 0,
        Some(v) => py_int(v).unwrap_or(0),
    }
    .clamp(0, CONTENT_COLS_MAX);
    // 並び順を渡していないときは今の値を残す（id で当たらなければ設備名＋ブロック名で探す）
    let order = match i.order {
        Some(o) => Some(o),
        None => match i.id {
            Some(_) => g("表示順").and_then(Value::as_i64),
            None => c
                .query_row(
                    "SELECT [表示順] FROM [帳票ブロックマスタ] WHERE [設備名]=? AND [ブロック名]=?",
                    params![equipment, name],
                    |r| r.get::<_, Option<i64>>(0),
                )
                .ok()
                .flatten(),
        },
    };
    let mut vals = Map::new();
    vals.insert("設備名".into(), json!(equipment));
    vals.insert("ブロック名".into(), json!(name));
    vals.insert("表示順".into(), order.map_or(Value::Null, |o| json!(o)));
    vals.insert("幅".into(), json!(normalize_span(&span)));
    vals.insert("行数".into(), json!(normalize_rows(&rows)));
    vals.insert("内容".into(), json!(content));
    vals.insert("備考".into(), json!(note));
    vals.insert("有効".into(), json!(if enabled { -1 } else { 0 }));
    vals.insert("組み込みキー".into(), json!(builtin));
    vals.insert("内訳列数".into(), json!(cols));
    vals.insert("種別".into(), json!(kind));
    vals.insert("文字".into(), json!(text));
    vals.insert("繰返".into(), json!(repeat));
    vals.insert("繰返方向".into(), json!(repeat_dir));
    vals.insert("最大表示".into(), json!(full));
    vals.insert("欄のラベル位置".into(), json!(label_place));
    vals.insert("欄の揃え".into(), json!(fact_align));
    if let Some(id) = i.id {
        t.update(c, &json!(id), &vals, uid)?;
        return Ok(id);
    }
    // 自然キーは（設備名, ブロック名）。同じ設備に同じ名前を2つ置かない
    let same: Option<i64> = c
        .query_row(
            "SELECT [ブロックID] FROM [帳票ブロックマスタ] WHERE [設備名]=? AND [ブロック名]=?",
            params![equipment, name],
            |r| r.get(0),
        )
        .ok();
    if let Some(id) = same {
        vals.remove("設備名");
        vals.remove("ブロック名");
        t.update(c, &json!(id), &vals, uid)?;
        return Ok(id);
    }
    if order.is_none() {
        let top: Option<i64> = c.query_row("SELECT MAX([表示順]) FROM [帳票ブロックマスタ]", [], |r| r.get(0))?;
        vals.insert("表示順".into(), json!(top.unwrap_or(0) + 10));
    }
    t.insert(c, &vals, uid)
}

/// 消す。**既定の塊は消せない**。→ 消した行数
pub fn delete(c: &Connection, id: i64) -> Result<usize, Fail> {
    ensure(c)?;
    let builtin: Option<String> = c
        .query_row("SELECT [組み込みキー] FROM [帳票ブロックマスタ] WHERE [ブロックID]=?", [id], |r| {
            r.get::<_, Option<String>>(0)
        })
        .ok()
        .flatten();
    if builtin.is_some_and(|b| !py_strip(&b).is_empty()) {
        return Err(Fail::Value(
            "既定の帳票ブロックは消せません。紙へ出したくないときは「有効」を外してください（中身の作り方は画面側にあるため、行を消しても塊そのものは無くなりません）。".into(),
        ));
    }
    Ok(c.execute("DELETE FROM [帳票ブロックマスタ] WHERE [ブロックID]=?", [id])?)
}

/// `[内容]` の中の、道が `from` ちょうどのマスだけを `to` へ付け替える（変わらなければ `None`）。読み方は [`crate::report_block_read::parse_content`]
/// と同じ2つ（並びの JSON・`ラベル=道|幅x行` の行）。前方一致で置き換えると「外径」の改名で「外径2」まで壊れる（§9.821）。
fn repoint(text: &str, from: &str, to: &str) -> Option<String> {
    let json = py_strip(text).starts_with('[') && serde_json::from_str::<Vec<Value>>(py_strip(text)).is_ok();
    let new = if json {
        text.replace(&json!(from).to_string(), &json!(to).to_string())
    } else {
        let cell = |line: &str| {
            let body = line.split(['|', '、', ',', '\r', '\n']).next().unwrap_or("");
            let start = body.find('=').map_or(0, |i| i + 1);
            match py_strip(&body[start..]) == from {
                true => format!("{}{}", &line[..start], line[start..].replacen(from, to, 1)),
                false => line.to_string(),
            }
        };
        text.split_inclusive(['、', ',', '\r', '\n']).map(cell).collect()
    };
    (new != text).then_some(new)
}

/// 操業データの項目名を変えたとき、`[内容]`の`settings.opData.<旧>`を`<新>`へ付け替える。→ 付け替えた行数
pub fn rename_references(c: &Connection, old: &str, new: &str, uid: &str) -> Result<i64, Fail> {
    let (old, new) = (py_strip(old), py_strip(new));
    if old.is_empty() || new.is_empty() || old == new {
        return Ok(0);
    }
    ensure(c)?;
    let mut st = c.prepare("SELECT [ブロックID],[内容] FROM [帳票ブロックマスタ]")?;
    let rows: Vec<(i64, Option<String>)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    drop(st);
    let (from, to) = (format!("settings.opData.{old}"), format!("settings.opData.{new}"));
    let mut n = 0;
    for (id, content) in rows {
        let Some(text) = repoint(&content.unwrap_or_default(), &from, &to) else { continue };
        c.execute("UPDATE [帳票ブロックマスタ] SET [内容]=?,[更新者ID]=?,[更新日時]=Now() WHERE [ブロックID]=?", params![text, uid, id])?;
        n += 1;
    }
    Ok(n)
}

// ---- 口と POST ---------------------------------------------------------------------------------------------------------

/// 網だけの口 `POST /__core/report-block/op`（`{op: ensure|rename, …}`・`bin/serve.rs`）。
pub fn op_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let Some(path) = crate::datasource::dbs().map(|d| d.master_path.clone()) else {
        return crate::error_reply(503, "unavailable", "マスタの置き場がまだ決まっていません。");
    };
    let run = || -> Result<Value, Fail> {
        let c = Connection::open(&path)?;
        c.busy_timeout(std::time::Duration::from_secs(10))?;
        crate::sqlfn::register(&c)?;
        // 用意済みなら錠を取らずに答える（読み出しのたびに呼ばれる）
        if s(&x, "op") == "ensure" && is_ready(&c)? {
            return Ok(json!({"ok": true, "created": false}));
        }
        tx(&c, || match s(&x, "op").as_str() {
            "ensure" => ensure(&c).map(|made| json!({"ok": true, "created": made})),
            "rename" => rename_references(&c, &s(&x, "old"), &s(&x, "new"), &s(&x, "uid")).map(|n| json!({"ok": true, "moved": n})),
            other => Err(Fail::Value(format!("知らない操作です: {other}"))),
        })
    };
    match run() {
        Ok(v) => Reply::json(200, &v),
        Err(Fail::Value(m)) => Reply::json(400, &json!({"ok": false, "error": m})),
        Err(e) => Reply::json(500, &json!({"ok": false, "error": e.to_string()})),
    }
}

fn input_of(x: &Map<String, Value>) -> Result<Input, Fail> {
    let given = |k: &str| x.get(k).filter(|v| !v.is_null()).cloned();
    let iv = |k: &str| -> Result<Option<i64>, Fail> {
        match x.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(v) if v.as_str() == Some("") => Ok(None),
            Some(v) => int_of(v).map(Some).map_err(Fail::Value),
        }
    };
    let named = |k: &str| {
        let v = text_or(x, k);
        if v.is_null() {
            None
        } else {
            Some(v)
        }
    };
    Ok(Input {
        id: iv("id")?,
        equipment: x.get("equipment").cloned().unwrap_or(Value::Null),
        name: opt_s(x.get("name")),
        order: iv("order")?,
        span: given("span"),
        rows: given("rows"),
        content: given("content"),
        note: given("note"),
        enabled: flag_of(&text_or(x, "enabled"), OFF_WORDS),
        cols: given("cols"),
        kind: named("kind"),
        text: given("text"),
        repeat: named("repeat"),
        repeat_dir: named("repeatDir"),
        full: named("full"),
        label_place: named("labelPlace"),
        fact_align: named("factAlign"),
    })
}

fn save(ask: &Ask, endpoint: &str, need_id: bool) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if need_id && blank(x.get("id")) {
        return Reply::json(400, &json!({"error": "更新対象IDがありません。"}));
    }
    if opt_s(x.get("name")).is_empty() {
        return Reply::json(400, &json!({"error": "ブロック名を入力してください。"}));
    }
    let uid = user_id(&x);
    let r = write(endpoint, &uid, |c| {
        let input = input_of(&x)?;
        tx(c, || upsert(c, &uid, &input)).map(|id| json!({"ok": true, "id": id, "message": "帳票ブロックを保存しました。"}))
    });
    reply(r, "帳票ブロックマスタの保存に失敗しました")
}

pub fn register_post(ask: &Ask) -> Reply {
    save(ask, "masters.report_block_register", false)
}

pub fn update_post(ask: &Ask) -> Reply {
    save(ask, "masters.report_block_update", true)
}

pub fn delete_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if blank(x.get("id")) {
        return Reply::json(400, &json!({"error": "削除対象IDがありません。"}));
    }
    let uid = user_id(&x);
    let r = write("masters.report_block_delete", &uid, |c| {
        let id = int_of(&x["id"]).map_err(Fail::Value)?;
        tx(c, || delete(c, id)).map(|n| json!({"ok": true, "deleted": n, "message": "帳票ブロックを削除しました。"}))
    });
    reply(r, "帳票ブロックマスタの削除に失敗しました")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::sqlfn::register(&c).unwrap();
        c
    }

    fn input(name: &str) -> Input {
        Input { equipment: json!("*"), name: name.into(), ..Default::default() }
    }

    #[test]
    fn normalizers_fall_back_to_default() {
        assert_eq!((normalize_span(&json!(5)), normalize_span(&json!("x")), normalize_span(&json!(100))), (4, 6, 12));
        assert_eq!((normalize_rows(&json!(0)), normalize_rows(&json!(7)), normalize_rows(&json!(null))), (0, 6, 0));
        assert_eq!(normalize_kind(Some(&json!("エリア（枠と文字）"))), "エリア");
        assert_eq!(normalize_kind(Some(&json!("でたらめ"))), "");
        assert_eq!(normalize_full(Some(&json!("記録された数だけ出す"))), "データなり");
        assert_eq!(normalize_fact_align(Some(&json!("中央"))), "center");
        assert_eq!(normalize_fact_label(Some(&json!("ラベルは上・値は下"))), "上下");
    }

    #[test]
    fn ensure_seeds_once_and_keeps_user_blocks_after() {
        let c = db();
        assert!(ensure(&c).unwrap());
        let n: i64 = c.query_row("SELECT COUNT(*) FROM [帳票ブロックマスタ]", [], |r| r.get(0)).unwrap();
        assert_eq!(n as usize, builtin_keys().len());
        assert!(!ensure(&c).unwrap());
        let n2: i64 = c.query_row("SELECT COUNT(*) FROM [帳票ブロックマスタ]", [], |r| r.get(0)).unwrap();
        assert_eq!(n, n2);
        // 既定セルは1度だけ（目印あり）。2回目以降は空の内容を埋め直さない
        let marked = crate::master::path_config_rows(&c).unwrap();
        assert!(marked.contains_key(SEEDED_KEY));
    }

    #[test]
    fn upsert_keeps_unsent_settings_and_refuses_builtin_name() {
        let c = db();
        let mut a = input("自作");
        a.content = Some(json!("ロット=basic.lotNo"));
        a.repeat = Some(json!("分割後の子ロットごと"));
        a.cols = Some(json!(99));
        let id = upsert(&c, "u", &a).unwrap();
        // 内容・繰り返しを渡さず名前だけ直しても消えない・列数は 12 に丸まる
        let mut b = input("自作2");
        b.id = Some(id);
        upsert(&c, "u", &b).unwrap();
        let d = table().get(&c, &json!(id)).unwrap().unwrap();
        assert_eq!(
            (s(&d, "内容"), s(&d, "繰返"), s(&d, "内訳列数"), s(&d, "ブロック名")),
            ("ロット=basic.lotNo".into(), "子ロット".into(), "12".into(), "自作2".into())
        );
        // 既定の塊と同じ名前の自作は断る
        let key = builtin_keys()[1].clone();
        assert!(matches!(upsert(&c, "u", &input(&key)), Err(Fail::Value(m)) if m.contains("もともと持っている")));
        // 同じ（設備,名前）は更新に倒れる（表示順は今のまま）
        let again = upsert(&c, "u", &input("自作2")).unwrap();
        assert_eq!(again, id);
    }

    #[test]
    fn repoint_touches_only_the_exact_path() {
        let go = |t: &str| repoint(t, "settings.opData.外径", "settings.opData.径").unwrap_or_else(|| "そのまま".into());
        assert_eq!(
            go("外径 = settings.opData.外径 |2x1、b=settings.opData.外径2"),
            "外径 = settings.opData.径 |2x1、b=settings.opData.外径2"
        );
        assert_eq!(go("settings.opData.外径\nsettings.opData.外径|3"), "settings.opData.径\nsettings.opData.径|3");
        assert_eq!(go("a=settings.opData.外径2\nb=settings.opData.内外径"), "そのまま");
        let cell = |p: &str| json!([{"label": "外径", "path": p, "span": 2}]).to_string();
        assert_eq!(go(&cell("settings.opData.外径")), cell("settings.opData.径"));
        assert_eq!(go(&cell("settings.opData.外径2")), "そのまま");
        assert_eq!(go(""), "そのまま");
    }

    #[test]
    fn delete_refuses_builtin_and_rename_rewrites_content() {
        let c = db();
        ensure(&c).unwrap();
        let bid: i64 = c
            .query_row("SELECT [ブロックID] FROM [帳票ブロックマスタ] WHERE [組み込みキー]<>'' LIMIT 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(matches!(delete(&c, bid), Err(Fail::Value(m)) if m.contains("消せません")));
        let mut a = input("参照");
        a.content = Some(json!("運転=settings.opData.運転方式"));
        let id = upsert(&c, "u", &a).unwrap();
        assert_eq!(rename_references(&c, "運転方式", "運転モード", "u").unwrap(), 1);
        let d = table().get(&c, &json!(id)).unwrap().unwrap();
        assert_eq!(s(&d, "内容"), "運転=settings.opData.運転モード");
        assert_eq!(delete(&c, id).unwrap(), 1);
    }
}
