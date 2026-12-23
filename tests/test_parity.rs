//! 前の Python と同じ答えか（§9.634・§9.827）。
//!
//! 通す所は `desktop/core/tests/parity.rs` の1つ（`cargo test` は Windows の CI でも回る。ここは押すたびに Linux で回る1段目）。
//! 表は凍結してある: 問いの数が減ること・由来の分からない表が増えることを断る。

#[path = "../desktop/core/tests/parity.rs"]
mod parity;

use crate::kit::{head, read, rx, Net};
use serde_json::json;

/// 凍結したときの問いの数（下げない）。
const ASKED: usize = 60_987;

pub fn run(t: &mut Net) {
    let mut tables = parity::tables();
    let (n, bad) = parity::compare(&tables);
    t.none("どの問いにも、前の Python と同じ答えを返す", &bad.iter().map(|x| head(x, 400)).collect::<Vec<_>>(), 5);
    t.rec("問いが減っていない", n >= ASKED, format!("{n} 問・{} 領域", tables.len()));

    let named: Vec<String> = rx(r"(?m)^\| `(\w+)` \| \S").all(&read("tests/fixtures/parity/README.md")).iter().map(|m| m.g(1).to_string()).collect();
    let areas: Vec<String> = tables.iter().map(|(a, _)| a.clone()).collect();
    t.rec("どの表も、何の答えかが README に書いてある（その逆も）", named == areas, format!("{} / {}", named.len(), areas.len()));

    tables[0].1[0]["want"] = json!("__注入__");
    t.rec("注入: 答えを1つ書き換えた表 → 違うと言う", parity::compare(&tables[..1]).1.len() == 1, &tables[0].0);
}
