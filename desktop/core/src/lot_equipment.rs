//! ロットの設計設備と、入れようとする予定の設備が合っているか（`backend/lot_equipment.py`・P5(ab)・§9.711）。
//!
//! 設計設備は**いまの仕掛の行**が先（仕掛に無いときだけ予定の明細の写し）。**分からないことを止める理由にしない**。
//! 比べ方は書き方のゆれ（全角・半角・大小・空白）を同じと読み、設計設備の字に予定の設備名が含まれるか。
//! 仕掛の行の引き方は呼び手が渡す（[`Rows`]）。**まだ誰も呼ばない**。答えの正は Python で、試験表（`lot_equipment`）で突き合わせる。

use crate::pyish::{is_py_space, py_str, truthy};
use serde_json::{json, Map, Value};
use unicode_normalization::UnicodeNormalization;

/// 仕掛の設計設備の列。
pub const DESIGN_COLUMNS: [&str; 2] = ["BOX設計_設備名", "設備"];
/// 予定の明細で設計設備を持つ鍵。
pub const DETAIL_KEYS: [&str; 3] = ["BOX設計_設備名", "equipment", "設備"];
/// ロットを持つ種別。
pub const LOT_KINDS: [&str; 1] = ["作業"];

/// 仕掛の行を引く道（呼び手が渡す）。
pub trait Rows {
    /// 予定の行から引いた仕掛の行（`actual_match.work_row`）。
    fn work_row(&self, detail: &Value, plan_row: &Value) -> Option<Map<String, Value>>;
    /// ロット番号だけで引いた仕掛の行（`actual_match.lot_row`）。
    fn lot_row(&self, lot_no: &Value) -> Option<Map<String, Value>>;
}

/// 設備名の書き方のゆれを同じと読む（`norm`）。
pub fn norm(v: &Value) -> String {
    let t = (if v.is_null() { String::new() } else { py_str(v) }).nfkc().collect::<String>().to_uppercase();
    t.chars().filter(|c| !is_py_space(*c)).collect()
}

/// 設計設備 `design` が予定の設備 `equipment` を指すか（どちらかが空なら false）。
pub fn matches(equipment: &Value, design: &Value) -> bool {
    let (ne, nd) = (norm(equipment), norm(design));
    !ne.is_empty() && !nd.is_empty() && nd.contains(&ne)
}

fn first(row: Option<&Map<String, Value>>, keys: &[&str]) -> String {
    let Some(row) = row else { return String::new() };
    for k in keys {
        if let Some(v) = row.get(*k) {
            if !v.is_null() && !crate::pyish::py_strip(&py_str(v)).is_empty() {
                return crate::pyish::py_strip(&py_str(v)).to_string();
            }
        }
    }
    String::new()
}

/// ロットの設計設備と出どころ（`work`＝いまの仕掛／`detail`＝予定の明細／空＝分からない）。
pub fn design_of(rows: &dyn Rows, lot_no: &Value, detail: &Value, casting_no: &Value) -> (String, &'static str) {
    let empty = Map::new();
    let det = detail.as_object().unwrap_or(&empty);
    let plan = json!({"lotNo": lot_no, "castingNo": casting_no});
    let row = rows.work_row(&Value::Object(det.clone()), &plan).filter(|m| !m.is_empty()).or_else(|| {
        let lot = if truthy(lot_no) { lot_no.clone() } else { det.get("ロット番号").cloned().unwrap_or(Value::Null) };
        rows.lot_row(&lot)
    });
    let name = first(row.as_ref().filter(|m| !m.is_empty()), &DESIGN_COLUMNS);
    if !name.is_empty() {
        return (name, "work");
    }
    let name = first(Some(det), &DETAIL_KEYS);
    if name.is_empty() {
        (String::new(), "")
    } else {
        (name, "detail")
    }
}

/// ほかの設備のロットならその設計設備、合っている・分からないなら空。
pub fn mismatch(rows: &dyn Rows, equipment: &Value, lot_no: &Value, detail: &Value, casting_no: &Value) -> String {
    let (design, _src) = design_of(rows, lot_no, detail, casting_no);
    if design.is_empty() || matches(equipment, &Value::String(design.clone())) {
        String::new()
    } else {
        design
    }
}

/// このロットを `equipment` の予定に置いてよいか。よければ空、だめなら理由の1文。
pub fn issue(rows: &dyn Rows, equipment: &Value, lot_no: &Value, detail: &Value, casting_no: &Value) -> String {
    let design = mismatch(rows, equipment, lot_no, detail, casting_no);
    if design.is_empty() {
        return String::new();
    }
    let pick = |v: &Value| if truthy(v) { py_str(v).trim_matches(is_py_space).to_string() } else { String::new() };
    let mut lot = pick(lot_no);
    if lot.is_empty() && truthy(detail) {
        lot = pick(detail.get("lotNo").unwrap_or(&Value::Null));
    }
    if lot.is_empty() {
        lot = "（番号なし）".into();
    }
    let eq = py_str(equipment);
    format!("ロット {lot} の設計設備は「{design}」です。「{eq}」の予定には入れられません（{design}の予定へ入れてください）。")
}

/// 予定へ1件入れる前の関門。親と子ロットを全部見て、だめな物の理由をつないで返す（よければ空）。
pub fn add_issue(
    rows: &dyn Rows,
    equipment: &Value,
    kind: &Value,
    lot_no: &Value,
    detail: &Value,
    casting_no: &Value,
    children: &[Value],
) -> String {
    let kind = if truthy(kind) { py_str(kind) } else { String::new() };
    if !LOT_KINDS.contains(&crate::pyish::py_strip(&kind)) {
        return String::new();
    }
    let mut whys = vec![issue(rows, equipment, lot_no, detail, casting_no)];
    for ch in children {
        let cn = ch.get("castingNo").filter(|v| truthy(v)).cloned().unwrap_or(json!(""));
        whys.push(issue(rows, equipment, ch.get("lotNo").unwrap_or(&Value::Null), ch.get("detail").unwrap_or(&Value::Null), &cn));
    }
    whys.into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join("／")
}

/// 予定の行のうち、ほかの設備のロットに理由を付け（行の `equipmentIssue`）、注意の1文を返す（無ければ空）。
pub fn plan_warning(rows: &dyn Rows, equipment: &Value, entries: &mut [Value]) -> String {
    let mut flagged: Vec<(String, String)> = Vec::new();
    for e in entries.iter_mut() {
        let kind = e.get("kind").and_then(Value::as_str).unwrap_or("");
        let state = e.get("state").and_then(Value::as_str).unwrap_or("");
        if !LOT_KINDS.contains(&kind) || state == "完了" || state == "取消" {
            continue;
        }
        let (lot, detail) = (e.get("lotNo").cloned().unwrap_or(Value::Null), e.get("detail").cloned().unwrap_or(Value::Null));
        let casting = e.get("castingNo").filter(|v| truthy(v)).cloned().unwrap_or(json!(""));
        let design = mismatch(rows, equipment, &lot, &detail, &casting);
        if !design.is_empty() {
            let why = issue(rows, equipment, &lot, &detail, &casting);
            e["equipmentIssue"] = Value::String(why);
            let name = if truthy(&lot) { py_str(&lot) } else { "?".into() };
            flagged.push((name, design));
        }
    }
    if flagged.is_empty() {
        return String::new();
    }
    let names: Vec<String> = flagged.iter().take(5).map(|(l, d)| format!("{l}（設計設備 {d}）")).collect();
    let more = if flagged.len() > 5 { format!(" ほか{}件", flagged.len() - 5) } else { String::new() };
    format!(
        "{}の予定に、ほかの設備のロットが{}件あります: {}{more}。外すか、設計設備の予定へ入れ直してください。",
        py_str(equipment),
        flagged.len(),
        names.join("・")
    )
}
