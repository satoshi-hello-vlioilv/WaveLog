//! 一覧の道具のサーバー側（§9.591）——スライサーの「どれかと同じ」（`in`）と検索の字。
//!
//! 並びのどれかに当たる・空の字は空欄（NULL も '' も）・読めない並びは何にも当たらない。一覧・スライサー・色付けの数は同じ
//! 絞り込み（`filter_sql::search_filter_where()`）を読む。色付けの決まり・ページの当たり・全件の数は試験表 `tableget`（§9.659）が見る。

use crate::kit::Net;
use crate::list_lab::List;
use serde_json::{json, Value};

pub fn run(t: &mut Net) {
    let list = List::new(
        &["ロット", "材質", "板幅"],
        &[
            json!(["L1", "A5052", "1000"]),
            json!(["L2", "A1100", "1,250"]),
            json!(["L3", null, "900"]),
            json!(["L4", "", "1300"]),
            json!(["L5", "A3004", "12A"]),
        ],
    );
    let slice = |v: Value| list.picked(&json!([{"column": "材質", "op": "in", "value": v}]), "");
    let cases = [
        ("「どれかと同じ」は並びのどれかに当たる", json!(["A5052", "A3004"]), vec!["L1", "L5"]),
        ("空の字は空欄（NULL も '' も）", json!([""]), vec!["L3", "L4"]),
        ("字で来た並び（JSON）も読む", json!("[\"A1100\"]"), vec!["L2"]),
        ("読めない並びは何にも当たらない", json!("A1100"), vec![]),
        ("空の並びも何にも当たらない", json!([]), vec![]),
    ];
    for (name, v, want) in cases {
        let got = slice(v);
        t.rec(name, got == want, got.join(" / "));
    }
    t.rec("検索の字も同じ絞り込みに効く", list.picked(&json!([]), "A11") == ["L2"], "");
}
