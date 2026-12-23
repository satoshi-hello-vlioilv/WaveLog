//! 一覧の Excel 出力（`POST /api/table/export-xlsx`・§9.660）を、口に答えさせたファイルで見る。
//!
//! 固定すること: 出来た物が本物の `.xlsx` として読み戻せる（先頭ゼロの字は字のまま・数は数）／保存名は日本語の名前＋時刻／壊れた本文は
//! 400 と理由で断る。シートの XML・書式の字は凍結した試験表 `xlsxexport` が、どのモードでも出せることは `test_modeguard` が見る。

use crate::kit::Net;
use serde_json::{json, Value};
use wavelog_core::xlsx::export_post;
use wavelog_core::xlsx_read::read_sheet;
use wavelog_core::{Ask, Reply};

fn ask(body: &[u8]) -> Reply {
    export_post(&Ask { method: "POST", path: "/api/table/export-xlsx", query: "", headers: vec![], body })
}

pub fn run(t: &mut Net) {
    let rows = json!([["L007", 1.5, "a&b"], ["L008", 12, ""], ["007", null, "改\n行"]]);
    let body = json!({"name": "仕掛 一覧", "sheet": "仕掛", "header": ["ロット", "板厚", "備考"], "rows": rows, "widths": [12, 8, 20]});
    let r = ask(body.to_string().as_bytes());
    let mime = r.header("Content-Type").unwrap_or("");
    t.rec("Excel のファイルとして返る", r.status == 200 && mime.ends_with("spreadsheetml.sheet") && r.body.starts_with(b"PK"), mime);
    let name = r.header("Content-Disposition").unwrap_or("");
    let ok = name.starts_with("attachment; filename=") && name.contains("filename*=UTF-8''%E4%BB%95%E6%8E%9B%20%E4%B8%80%E8%A6%A7_") && name.ends_with(".xlsx");
    t.rec("保存名は、日本語の名前＋時刻", ok, name);
    let got = read_sheet(&r.body, 100).unwrap_or_else(|e| panic!("読み戻せない: {}", e.0));
    let want: [&[&str]; 4] = [&["ロット", "板厚", "備考"], &["L007", "1.5", "a&b"], &["L008", "12"], &["007", "", "改\n行"]];
    t.rec("読み戻すと、シートの名前も値も同じ（先頭ゼロの字は字のまま）", got.sheet == "仕掛" && got.rows == want, format!("{:?}", got.rows));

    let wide = json!({"header": vec!["a"; 16385]}).to_string();
    let cases: [(&str, &[u8], &str); 5] = [
        ("JSON でない本文", b"{bad", "JSON"),
        ("空の本文", b"", "JSON"),
        ("オブジェクトでない本文", b"[1]", "オブジェクト"),
        ("並びでない行", br#"{"rows": 3}"#, "rows"),
        ("多すぎる列（16385）", wide.as_bytes(), "16385列"),
    ];
    for (what, body, word) in cases {
        let r = ask(body);
        let why = serde_json::from_slice::<Value>(&r.body).ok().and_then(|j| j["error"].as_str().map(String::from)).unwrap_or_default();
        t.rec(&format!("{what}は、理由を言って断る"), r.status == 400 && why.contains(word), why);
    }
}
