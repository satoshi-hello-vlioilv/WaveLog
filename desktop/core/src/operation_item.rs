//! 操業データ項目マスタ（`操業データ項目マスタ`）の「項目の登録・更新・削除」を書く側（P4・§9.761）。
//!
//! **この3口（登録・更新・削除）を書くのはここの1か所**。Python の `repositories/operation_repo.py` の
//! `item_upsert`／`item_delete`・値の整え方（`normalize_*`）と、`routes/masters/operation.py` の書く POST 3本の写し。
//! 並び・群・記録配置を書く口（`layout`／`record-layout`／`group`）と、表の用意・最初の種はまだ Python（続きの単位で移す）。
//!
//! 保存する値の整え方（「掃除」）はここが持つ: 語彙に無い値は既定へ丸める（置き場・列幅・入力方法・並べ方・単位位置・文字寄せ・
//! 表示書式・意匠・役割・選択肢の並び・未入力配色・丸め方・上下限の出どころ・添え書きの置き場）・名前・群・単位・選択肢名は前後の空白を
//! 落とす・渡していない欄（`_KEEP_WHEN_UNSENT` の12個）は今の行の値を残す・自然キーは（設備名，項目名）・
//! 名前を変えたら帳票ブロックの `settings.opData.<項目名>` も付け替える。
//!
//! 表の用意（作る・種を入れる・列を足す）はまだ Python が持つので、ここは**表と全部の列が揃っているときだけ**書く
//! （揃っていなければ画面を開き直すよう断る。画面は先に項目を読むので、その読みが揃える）。

use crate::flags::{flag_of, text_or, OFF_WORDS};
use crate::master_http::{blank, body_of, reply, tx, user_id, write};
use crate::pyish::{py_float, py_int_str, py_str_or_empty, py_strip, truthy};
use crate::table_def::{Fail, TableDef};
use crate::{Ask, Reply};
use rusqlite::Connection;
use serde_json::{json, Map, Value};

pub const TABLE: &str = "操業データ項目マスタ";

// ---- 語彙（Python の `operation_repo` の定数と同じ。`vocab` の口で並べて試験が突き合わせる） ------------------------

pub const PLACES: [&str; 4] = ["準備", "入力内容", "母材", "品質情報の下"];
pub const SPANS: [i64; 12] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
pub const DEFAULT_SPAN: i64 = 4;
pub const GRID_COLS: i64 = 12;
pub const WIDGET_SELECT: &str = "プルダウン";
pub const WIDGETS: [&str; 27] = [
    "プルダウン",
    "ラジオ",
    "セグメント",
    "タブ",
    "ボタン群",
    "一覧",
    "カード",
    "トグル",
    "段階",
    "入切",
    "メニュー",
    "切替",
    "パネル",
    "索引",
    "ダイヤル",
    "ステッパー",
    "スピナー",
    "スライダー",
    "キーパッド",
    "早見ボタン",
    "メーター",
    "メモ",
    "1行",
    "定型文",
    "サジェスト",
    "文字だけ",
    "強調",
];
pub const LAYOUT_AUTO: &str = "自動";
pub const LAYOUTS: [&str; 6] = [LAYOUT_AUTO, "横1行", "折り返し", "縦", "2列", "3列"];
pub const UNIT_PLACE_DEFAULT: &str = "外下左";
pub const UNIT_PLACES: [&str; 8] = ["外上左", "外上中央", "外上右", "内部", "外下左", "外下中央", "外下右", "出さない"];
pub const ALIGNS: [&str; 4] = ["自動", "左", "中央", "右"];
pub const VALUE_FORMAT_PLAIN: &str = "そのまま";
pub const VALUE_FORMATS: [&str; 3] = [VALUE_FORMAT_PLAIN, "3桁区切り", "ゼロ埋め"];
pub const LOOK_COLORS: [&str; 14] = ["既定", "主色", "青", "水", "藍", "緑", "黄緑", "黄", "橙", "茶", "赤", "桃", "紫", "灰"];
pub const LOOK_SHAPES: [&str; 3] = ["控えめ", "標準", "大きめ"];
pub const LOOK_SIZES: [&str; 3] = ["小", "中", "大"];
pub const LOOK_SHAPE_ALIASES: [(&str, &str); 3] = [("角丸", "標準"), ("角", "控えめ"), ("丸", "大きめ")];
pub const LOOK_DEFAULT: (&str, &str, &str) = ("既定", "標準", "中");
pub const ROLE_KEYS: [&str; 14] = [
    "operator",
    "inspector",
    "crewSize",
    "verticalCount",
    "horizontalCount",
    "innerDiameter",
    "spool",
    "thicknessGauge",
    "widthGauge",
    "unwind",
    "burr",
    "coilStop",
    "widthOrder",
    "widthDirection",
];
pub const CHOICE_ORDERS: [&str; 2] = ["", "よく使う順"];
pub const BLANK_TINTS: [&str; 16] =
    ["", "なし", "gray", "slate", "teal", "cyan", "blue", "indigo", "green", "lime", "yellow", "amber", "brown", "red", "pink", "purple"];
pub const ROUND_MODES: [&str; 3] = ["切り上げ", "切り捨て", "四捨五入"];
pub const SOURCE_NOTE_BELOW: &str = "欄の下";
pub const SOURCE_NOTE_PLACES: [&str; 3] = [SOURCE_NOTE_BELOW, "名前の横", "出さない"];
pub const ITEM_TYPES: [&str; 6] = ["整数", "正の整数", "数値", "正の数", "選択", "文字"];
pub const LIMIT_SOURCE_KEYS: [&str; 2] = ["equipment.maxLineSpeed", "equipment.maxStrips"];

pub fn def() -> TableDef {
    TableDef::new(
        TABLE,
        "項目ID",
        &[
            ("設備名", "TEXT"),
            ("群", "TEXT"),
            ("項目名", "TEXT"),
            ("表示順", "INTEGER"),
            ("型", "TEXT"),
            ("小数桁", "INTEGER"),
            ("最小値", "REAL"),
            ("最大値", "REAL"),
            ("選択肢名", "TEXT"),
            ("単位", "TEXT"),
            ("必須", "INTEGER"),
            ("備考", "TEXT"),
            ("有効", "INTEGER"),
            ("組み込みキー", "TEXT"),
            ("置き場", "TEXT"),
            ("列幅", "INTEGER"),
            ("群折りたたみ", "INTEGER"),
            ("表示条件", "TEXT"),
            ("入力方法", "TEXT"),
            ("初期値", "TEXT"),
            ("手打ち可", "INTEGER"),
            ("ステップ量", "REAL"),
            ("単位位置", "TEXT"),
            ("文字寄せ", "TEXT"),
            ("表示書式", "TEXT"),
            ("表示桁数", "INTEGER"),
            ("役割", "TEXT"),
            ("意匠", "TEXT"),
            ("並べ方", "TEXT"),
            ("群幅", "INTEGER"),
            ("未入力配色", "TEXT"),
            ("丸め方", "TEXT"),
            ("ダミー", "INTEGER"),
            ("空欄なし", "INTEGER"),
            ("最小の出どころ", "TEXT"),
            ("最大の出どころ", "TEXT"),
            ("出どころ表示", "TEXT"),
            ("自動値", "TEXT"),
            ("自動計算式", "TEXT"),
            ("設備別レイアウト", "TEXT"),
            ("記録表示", "INTEGER"),
            ("記録群", "TEXT"),
            ("記録順", "INTEGER"),
            ("選択肢の並び", "TEXT"),
            ("手打ちを登録", "INTEGER"),
        ],
        "[表示順],[項目ID]",
    )
    .expect("操業データ項目マスタの列定義")
}

/// 表と全部の列が揃っているか。揃っていなければ書かない（作るのは Python・続きの単位で Rust へ）。
pub(crate) fn ready(c: &Connection, t: &TableDef) -> Result<(), Fail> {
    let ok = t.exists(c)? && {
        let have = crate::master::columns(c, TABLE)?;
        t.all_names().iter().all(|n| have.iter().any(|h| h == n))
    };
    if ok {
        Ok(())
    } else {
        Err(Fail::Value(
            "操業データ項目マスタの準備がまだできていません。操業データ項目の画面を開き直してから、もう一度保存してください。".into(),
        ))
    }
}

// ---- 値の整え方 ----------------------------------------------------------------------------------------------------

/// `str(v or '')`。
pub(crate) fn s(v: Option<&Value>) -> String {
    v.map_or_else(String::new, py_str_or_empty)
}

/// `str(v or '').strip()`。
pub(crate) fn st(v: Option<&Value>) -> String {
    py_strip(&s(v)).to_string()
}

/// `int(v)`。読めなければ None（`normalize_*` の `except (TypeError, ValueError)`）。
pub(crate) fn to_int(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().filter(|f| f.is_finite()).map(|f| f as i64)),
        Value::Bool(b) => Some(i64::from(*b)),
        Value::String(t) => py_int_str(t),
        _ => None,
    }
}

/// `float(v)`。読めなければ None。
fn to_float(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::String(t) => py_float(t),
        _ => None,
    }
}

fn pick(v: Option<&Value>, vocab: &[&str], default: &str) -> String {
    let t = st(v);
    if vocab.contains(&t.as_str()) {
        t
    } else {
        default.to_string()
    }
}

pub fn normalize_place(v: Option<&Value>) -> String {
    pick(v, &PLACES, PLACES[0])
}

pub fn normalize_span(v: Option<&Value>) -> i64 {
    match v.and_then(to_int) {
        Some(n) if SPANS.contains(&n) => n,
        _ => DEFAULT_SPAN,
    }
}

pub fn normalize_group_span(v: Option<&Value>) -> i64 {
    match v.and_then(to_int) {
        Some(n) if n > 0 => n.min(GRID_COLS),
        _ => 0,
    }
}

pub fn normalize_layout(v: Option<&Value>) -> String {
    pick(v, &LAYOUTS, LAYOUT_AUTO)
}

pub fn normalize_widget(v: Option<&Value>) -> String {
    pick(v, &WIDGETS, WIDGET_SELECT)
}

pub fn normalize_item_type(v: Option<&Value>) -> String {
    pick(v, &ITEM_TYPES, "文字")
}

/// 刻み。無い・読めない・0以下は None。
pub fn normalize_step(v: Option<&Value>) -> Value {
    let Some(v) = v else { return Value::Null };
    if matches!(v, Value::Null) || v.as_str() == Some("") {
        return Value::Null;
    }
    match to_float(v) {
        Some(n) if n > 0.0 => json!(n),
        _ => Value::Null,
    }
}

pub fn normalize_digits(v: Option<&Value>) -> Value {
    let Some(v) = v else { return Value::Null };
    if matches!(v, Value::Null) || v.as_str() == Some("") {
        return Value::Null;
    }
    match to_float(v) {
        Some(f) if f.is_finite() && (1..=12).contains(&(f as i64)) => json!(f as i64),
        _ => Value::Null,
    }
}

pub fn normalize_unit_place(v: Option<&Value>) -> String {
    pick(v, &UNIT_PLACES, UNIT_PLACE_DEFAULT)
}

pub fn normalize_align(v: Option<&Value>) -> String {
    pick(v, &ALIGNS, ALIGNS[0])
}

pub fn normalize_value_format(v: Option<&Value>) -> String {
    pick(v, &VALUE_FORMATS, VALUE_FORMAT_PLAIN)
}

pub fn normalize_source_note(v: Option<&Value>) -> String {
    pick(v, &SOURCE_NOTE_PLACES, SOURCE_NOTE_BELOW)
}

pub fn normalize_choice_order(v: Option<&Value>) -> String {
    pick(v, &CHOICE_ORDERS, "")
}

pub fn normalize_blank_tint(v: Option<&Value>) -> String {
    pick(v, &BLANK_TINTS, "")
}

pub fn normalize_round_mode(v: Option<&Value>) -> String {
    pick(v, &ROUND_MODES, "")
}

pub fn normalize_limit_source(v: Option<&Value>) -> String {
    pick(v, &LIMIT_SOURCE_KEYS, "")
}

pub fn normalize_role(v: Option<&Value>) -> String {
    pick(v, &ROLE_KEYS, "")
}

/// 保存する役割。**組み込みキーと同じ役割は保存しない**（組み込みの欄を開いて保存しただけで暫定が明示に化けない）。
pub fn stored_role(role: Option<&Value>, builtin: &str) -> String {
    let r = normalize_role(role);
    let b = py_strip(builtin);
    if !r.is_empty() && !b.is_empty() && r == b {
        String::new()
    } else {
        r
    }
}

fn normalize_shape(v: &str) -> String {
    let t = py_strip(v);
    let t = LOOK_SHAPE_ALIASES.iter().find(|(a, _)| *a == t).map_or(t, |(_, b)| *b);
    if LOOK_SHAPES.contains(&t) {
        t.to_string()
    } else {
        LOOK_DEFAULT.1.to_string()
    }
}

/// 意匠の保存形（既定なら空文字・そうでなければ `色:青|形:標準|大きさ:中`）。
/// 文字は `色:…|形:…|大きさ:…` を読む。辞書（`{color,shape,size}`）も受ける。
pub fn look_text(v: Option<&Value>) -> String {
    let (mut color, mut shape, mut size) = (LOOK_DEFAULT.0.to_string(), LOOK_DEFAULT.1.to_string(), LOOK_DEFAULT.2.to_string());
    match v {
        Some(Value::Object(o)) => {
            // 辞書は `normalize_look` を通らず、各値を確かめるだけ（`look_text` の dict の道）
            let g = |k: &str| o.get(k).map(py_str_or_empty);
            if let Some(c) = g("color").filter(|c| LOOK_COLORS.contains(&c.as_str())) {
                color = c;
            }
            shape = normalize_shape(&g("shape").unwrap_or_default());
            if let Some(z) = g("size").filter(|z| LOOK_SIZES.contains(&z.as_str())) {
                size = z;
            }
        }
        other => {
            for part in s(other).replace('、', "|").split('|') {
                let Some((k, val)) = part.split_once(':') else { continue };
                let (k, val) = (py_strip(k), py_strip(val));
                if k == "色" && LOOK_COLORS.contains(&val) {
                    color = val.to_string();
                } else if k == "形" && !val.is_empty() {
                    shape = normalize_shape(val);
                } else if (k == "大きさ" || k == "大") && LOOK_SIZES.contains(&val) {
                    size = val.to_string();
                }
            }
        }
    }
    if (color.as_str(), shape.as_str(), size.as_str()) == LOOK_DEFAULT {
        String::new()
    } else {
        format!("色:{color}|形:{shape}|大きさ:{size}")
    }
}

/// 各語彙を並べて返す（試験が Python の定数と突き合わせる）。
fn vocab() -> Value {
    json!({
        "PLACES": PLACES, "SPANS": SPANS, "DEFAULT_SPAN": DEFAULT_SPAN, "GRID_COLS": GRID_COLS, "WIDGETS": WIDGETS,
        "LAYOUTS": LAYOUTS, "UNIT_PLACES": UNIT_PLACES, "ALIGNS": ALIGNS, "VALUE_FORMATS": VALUE_FORMATS,
        "LOOK_COLORS": LOOK_COLORS, "LOOK_SHAPES": LOOK_SHAPES, "LOOK_SIZES": LOOK_SIZES,
        "LOOK_SHAPE_ALIASES": LOOK_SHAPE_ALIASES.iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>(),
        "LOOK_DEFAULT": [LOOK_DEFAULT.0, LOOK_DEFAULT.1, LOOK_DEFAULT.2], "ROLE_KEYS": ROLE_KEYS,
        "CHOICE_ORDERS": CHOICE_ORDERS, "BLANK_TINTS": BLANK_TINTS, "ROUND_MODES": ROUND_MODES,
        "SOURCE_NOTE_PLACES": SOURCE_NOTE_PLACES, "ITEM_TYPES": ITEM_TYPES, "LIMIT_SOURCE_KEYS": LIMIT_SOURCE_KEYS,
        "columns": def().all_names(),
    })
}

// ---- 項目を書く ------------------------------------------------------------------------------------------------------

/// `int(v)` の失敗の文（`ValueError` の字）。
fn int_err(v: &Value) -> String {
    match v {
        Value::String(t) => format!("invalid literal for int() with base 10: '{t}'"),
        other => format!("int() argument must be a string or a number, not '{}'", py_str_or_empty(other)),
    }
}

/// `iv`（空は None・それ以外は `int()`）。
fn iv(v: Option<&Value>) -> Result<Option<i64>, Fail> {
    if blank(v) {
        return Ok(None);
    }
    let v = v.expect("blank でない");
    to_int(v).map(Some).ok_or_else(|| Fail::Value(int_err(v)))
}

/// `num`（空は None・それ以外は `float()`）。
fn num(v: Option<&Value>) -> Result<Option<f64>, Fail> {
    if blank(v) {
        return Ok(None);
    }
    let v = v.expect("blank でない");
    to_float(v).map(Some).ok_or_else(|| {
        Fail::Value(match v {
            Value::String(t) => format!("could not convert string to float: '{t}'"),
            other => format!("float() argument must be a string or a real number, not '{}'", py_str_or_empty(other)),
        })
    })
}

fn nonnull(v: Option<&Value>) -> Option<&Value> {
    v.filter(|v| !v.is_null())
}

/// `bool(行の値)`（NULL は偽）。
fn on(v: Option<&Value>) -> bool {
    v.is_some_and(truthy)
}

fn flag(b: bool) -> Value {
    json!(if b { -1 } else { 0 })
}

/// 項目名を変えたとき帳票ブロックの参照も付け替える（読めなかったら 0 を返して黙って続ける）。
fn rename_references(c: &Connection, old: &str, new: &str, uid: &str) -> i64 {
    let (old, new) = (py_strip(old), py_strip(new));
    if old.is_empty() || new.is_empty() || old == new {
        return 0;
    }
    crate::report_block::rename_references(c, old, new, uid).unwrap_or(0)
}

/// 1件を書く（Python の `item_upsert`）。戻り値は（行の ID・更新のときの（前の名前，付け替えた数））。
pub fn upsert(c: &Connection, uid: &str, x: &Map<String, Value>) -> Result<(i64, Option<(String, i64)>), Fail> {
    let t = def();
    ready(c, &t)?;
    // 呼び出しの引数と同じ順に読む（最初に読めなかった値の断りが答えになる）
    let equipment = {
        let e = x.get("equipment");
        let e = if truthy_opt(e) { e.cloned() } else { Some(json!("*")) };
        let e = st(e.as_ref());
        if e.is_empty() {
            "*".to_string()
        } else {
            e
        }
    };
    let name = st(x.get("name"));
    let order = iv(x.get("order"))?;
    let decimals = iv(x.get("decimals"))?;
    let vmin = num(x.get("min"))?;
    let vmax = num(x.get("max"))?;
    let item_id = iv(x.get("id"))?;
    if name.is_empty() {
        return Err(Fail::Value("項目名を入力してください。".into()));
    }
    let kind_in = if truthy_opt(x.get("type")) { x.get("type").cloned() } else { Some(json!("文字")) };
    let kind = normalize_item_type(kind_in.as_ref());

    // 既存行（IDを渡したときだけ読む）。組み込みの行は付け替えられない。
    let hit = match item_id {
        Some(id) => t.get(c, &json!(id))?,
        None => None,
    };
    let h = |k: &str| hit.as_ref().and_then(|m| m.get(k));
    let cur_builtin = st(h("組み込みキー"));
    let prev_name = st(h("項目名"));
    // 組み込みキーは画面からは変えられない（既存の行のキーをそのまま残す）
    let builtin = cur_builtin;

    // 渡されなかったら今の値を保つ列（新しい行はそのまま）
    let kept_bool = |arg: &str, col: &str| -> bool {
        match nonnull(x.get(arg)) {
            Some(v) => truthy(v),
            None => hit.as_ref().is_some_and(|_| on(h(col))),
        }
    };
    let kept_raw = |arg: &str, col: &str| -> Option<Value> {
        match nonnull(x.get(arg)) {
            Some(v) => Some(v.clone()),
            None => h(col).filter(|_| hit.is_some()).cloned(),
        }
    };
    let inline_add = match flag_of(&text_or(x, "inlineAdd"), OFF_WORDS) {
        Some(b) => b,
        None => hit.as_ref().is_some_and(|_| on(h("手打ちを登録"))),
    };
    let record_show = match nonnull(x.get("recordShow")) {
        Some(v) => *v != Value::Bool(false),
        None => hit.is_none() || h("記録表示").is_none_or(|v| v.is_null() || truthy(v)),
    };
    let dummy = kept_bool("dummy", "ダミー");
    let no_blank = kept_bool("noBlank", "空欄なし");
    let min_from = kept_raw("minFrom", "最小の出どころ");
    let max_from = kept_raw("maxFrom", "最大の出どころ");
    let source_note = kept_raw("sourceNote", "出どころ表示");
    let auto_value = kept_raw("autoValue", "自動値");
    let choice_order = kept_raw("choiceOrder", "選択肢の並び");
    let auto_formula = kept_raw("autoFormula", "自動計算式");
    let blank_tint = kept_raw("blankTint", "未入力配色");
    let round_mode = kept_raw("roundMode", "丸め方");

    // 並びを渡していないときの今の値
    let order_v: Option<Value> = match order {
        Some(n) => Some(json!(n)),
        None => match item_id {
            Some(_) => h("表示順").filter(|v| !v.is_null()).cloned(),
            None => {
                let mut stm = c.prepare(&format!("SELECT [表示順] FROM [{TABLE}] WHERE [設備名]=? AND [項目名]=?"))?;
                let mut rows = stm.query(rusqlite::params![equipment, name])?;
                match rows.next()? {
                    Some(r) => {
                        let n: Option<i64> = r.get(0)?;
                        n.map(|n| json!(n))
                    }
                    None => None,
                }
            }
        },
    };

    let show_when = match x.get("showWhen") {
        Some(Value::Array(a)) => {
            a.iter().map(|v| py_strip(&py_str_or_empty(v)).to_string()).filter(|v| !v.is_empty()).collect::<Vec<_>>().join(",")
        }
        other => s(other),
    };
    let mut vals = Map::new();
    let mut put = |k: &str, v: Value| {
        vals.insert(k.to_string(), v);
    };
    put("設備名", json!(equipment));
    put("群", json!(st(x.get("group"))));
    put("項目名", json!(name));
    put("表示順", order_v.clone().unwrap_or(Value::Null));
    put("型", json!(kind));
    put("小数桁", decimals.map_or(Value::Null, |n| json!(n)));
    put("最小値", vmin.map_or(Value::Null, |n| json!(n)));
    put("最大値", vmax.map_or(Value::Null, |n| json!(n)));
    put("選択肢名", json!(st(x.get("choice"))));
    put("単位", json!(st(x.get("unit"))));
    put("必須", flag(x.get("required").is_some_and(truthy)));
    put("備考", json!(s(x.get("note"))));
    put("有効", flag(nonnull(x.get("enabled")).is_none_or(truthy)));
    put("組み込みキー", json!(builtin));
    put("置き場", json!(normalize_place(x.get("place"))));
    put("列幅", json!(normalize_span(x.get("span"))));
    put("群折りたたみ", flag(x.get("fold").is_some_and(truthy)));
    put("表示条件", json!(show_when));
    put("入力方法", json!(normalize_widget(x.get("widget"))));
    put("初期値", json!(s(x.get("initial"))));
    put("手打ち可", flag(x.get("freeText").is_some_and(truthy)));
    put("ステップ量", normalize_step(x.get("step")));
    put("単位位置", json!(normalize_unit_place(x.get("unitPlace"))));
    put("文字寄せ", json!(normalize_align(x.get("align"))));
    put("表示書式", json!(normalize_value_format(x.get("valueFormat"))));
    put("表示桁数", normalize_digits(x.get("digits")));
    put("役割", json!(stored_role(x.get("role"), &builtin)));
    put("意匠", json!(look_text(x.get("look"))));
    put("並べ方", json!(normalize_layout(x.get("layout"))));
    put("群幅", json!(normalize_group_span(x.get("groupSpan"))));
    put("ダミー", flag(dummy));
    put("空欄なし", flag(no_blank));
    put("最小の出どころ", json!(normalize_limit_source(min_from.as_ref())));
    put("最大の出どころ", json!(normalize_limit_source(max_from.as_ref())));
    put("出どころ表示", json!(normalize_source_note(source_note.as_ref())));
    put("自動値", json!(st(auto_value.as_ref())));
    put("記録表示", json!(if record_show { -1 } else { 0 }));
    put("選択肢の並び", json!(normalize_choice_order(choice_order.as_ref())));
    put("自動計算式", json!(st(auto_formula.as_ref())));
    put("未入力配色", json!(normalize_blank_tint(blank_tint.as_ref())));
    put("丸め方", json!(normalize_round_mode(round_mode.as_ref())));
    put("手打ちを登録", flag(inline_add));

    let Some(id) = item_id else {
        // IDを持たない保存。自然キーは（設備名，項目名）——同じ設備に同じ名前を2つ置かない。
        let same: Option<i64> = match c.query_row(
            &format!("SELECT [項目ID] FROM [{TABLE}] WHERE [設備名]=? AND [項目名]=?"),
            rusqlite::params![equipment, name],
            |r| r.get(0),
        ) {
            Ok(n) => Some(n),
            Err(rusqlite::Error::QueryReturnedNoRows) => None,
            Err(e) => return Err(e.into()),
        };
        if let Some(sid) = same {
            // 鍵そのもの（設備名・項目名）は書き換えない。
            vals.remove("設備名");
            vals.remove("項目名");
            t.update(c, &json!(sid), &vals, uid)?;
            return Ok((sid, None));
        }
        if order_v.is_none() {
            let top: Option<i64> = c.query_row(&format!("SELECT MAX([表示順]) FROM [{TABLE}]"), [], |r| r.get(0))?;
            vals.insert("表示順".into(), json!(top.unwrap_or(0) + 10));
        }
        return Ok((t.insert(c, &vals, uid)?, None));
    };
    t.update(c, &json!(id), &vals, uid)?;
    // 名前で結び付いている設定も付け替える。
    let moved = rename_references(c, &prev_name, &name, uid);
    Ok((id, Some((prev_name, moved))))
}

/// `v or ...` の真偽（無い・空・0・偽は偽）。
fn truthy_opt(v: Option<&Value>) -> bool {
    v.is_some_and(truthy)
}

/// 1件を消す（Python の `item_delete`）。戻り値は消した行数。
pub fn delete(c: &Connection, id: i64) -> Result<usize, Fail> {
    let t = def();
    ready(c, &t)?;
    t.delete(c, &json!(id))
}

// ---- 口（POST） -----------------------------------------------------------------------------------------------------

fn save(ask: &Ask, endpoint: &str, need_id: bool) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if need_id && blank(x.get("id")) {
        return Reply::json(400, &json!({"error": "更新対象IDがありません。"}));
    }
    if st(x.get("name")).is_empty() {
        return Reply::json(400, &json!({"error": "項目名を入力してください。"}));
    }
    let uid = user_id(&x);
    let r = write(endpoint, &uid, |c| {
        tx(c, || upsert(c, &uid, &x)).map(|(id, renamed)| {
            // 付け替えたことは黙って済ませない。名前を変えると帳票の参照も動くので、何件動いたかを言う。
            let mut msg = "操業データの項目を保存しました。".to_string();
            let mut moved = 0;
            if let Some((old, n)) = renamed {
                moved = n;
                if n > 0 {
                    msg.push_str(&format!("「{old}」を参照していた帳票ブロック{n}件も新しい名前へ付け替えました。"));
                }
            }
            json!({"ok": true, "id": id, "message": msg, "renamedRefs": moved})
        })
    });
    reply(r, "操業データ項目マスタの保存に失敗しました")
}

pub fn register_post(ask: &Ask) -> Reply {
    save(ask, "masters.operation_item_register", false)
}

pub fn update_post(ask: &Ask) -> Reply {
    save(ask, "masters.operation_item_update", true)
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
    let r = write("masters.operation_item_delete", &uid, |c| {
        let id = match x.get("id").and_then(to_int) {
            Some(n) => n,
            None => return Err(Fail::Value(int_err(&x["id"]))),
        };
        tx(c, || delete(c, id)).map(|n| json!({"ok": true, "deleted": n, "message": "操業データの項目を削除しました。"}))
    });
    reply(r, "操業データ項目マスタの削除に失敗しました")
}

/// Python が呼ぶ口（`/__core/operation/item`）。`vocab`＝語彙とテーブルの列（試験が Python の定数と突き合わせる）。
pub fn op_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(m) => m,
        Err(r) => return r,
    };
    match st(x.get("op")).as_str() {
        "vocab" => Reply::json(200, &json!({"ok": true, "vocab": vocab()})),
        _ => Reply::json(400, &json!({"error": "操作が分かりません。"})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 語彙に無い値は既定へ丸める() {
        assert_eq!(normalize_place(Some(&json!("どこか"))), "準備");
        assert_eq!(normalize_place(Some(&json!(" 母材 "))), "母材");
        assert_eq!(normalize_span(Some(&json!("6"))), 6);
        assert_eq!(normalize_span(Some(&json!(13))), 4);
        assert_eq!(normalize_span(Some(&json!("x"))), 4);
        assert_eq!(normalize_group_span(Some(&json!(99))), 12);
        assert_eq!(normalize_group_span(Some(&json!(-3))), 0);
        assert_eq!(normalize_widget(None), "プルダウン");
        assert_eq!(normalize_step(Some(&json!("0.5"))), json!(0.5));
        assert_eq!(normalize_step(Some(&json!(0))), Value::Null);
        assert_eq!(normalize_digits(Some(&json!("3.9"))), json!(3));
        assert_eq!(normalize_digits(Some(&json!(13))), Value::Null);
    }

    #[test]
    fn 意匠は既定なら空文字() {
        assert_eq!(look_text(Some(&json!("色:既定|形:標準|大きさ:中"))), "");
        assert_eq!(look_text(Some(&json!("色:青|形:丸"))), "色:青|形:大きめ|大きさ:中");
        assert_eq!(look_text(Some(&json!({"color": "赤", "shape": "角", "size": "大"}))), "色:赤|形:控えめ|大きさ:大");
    }

    #[test]
    fn 役割は組み込みキーと同じなら保存しない() {
        assert_eq!(stored_role(Some(&json!("operator")), "operator"), "");
        assert_eq!(stored_role(Some(&json!("operator")), ""), "operator");
        assert_eq!(stored_role(Some(&json!("zzz")), ""), "");
    }
}
