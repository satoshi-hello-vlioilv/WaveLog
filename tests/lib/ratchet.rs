//! 「いまの件数より増やさない」上限の表（`tests/fixtures/*_baseline.json`）。下げる方向だけ動かせる。

use crate::kit::{read, root, Net};
use std::collections::{BTreeMap, BTreeSet};

/// ファイル → 数える物 → 件数。0件は載せない。
pub type Counts = BTreeMap<String, BTreeMap<String, u64>>;

/// 上限より増えた物・減った物（`ファイル 数える物 前→今`）。
fn compare(limit: &Counts, now: &Counts) -> [Vec<String>; 2] {
    let of = |c: &Counts, f: &str, k: &str| c.get(f).and_then(|m| m.get(k)).copied().unwrap_or(0);
    let keys: BTreeSet<(&str, &str)> =
        [limit, now].iter().flat_map(|c| c.iter()).flat_map(|(f, m)| m.keys().map(|k| (f.as_str(), k.as_str()))).collect();
    let moved = |up: bool| {
        let pairs = keys.iter().map(|&(f, k)| (f, k, of(limit, f, k), of(now, f, k)));
        pairs.filter(|(.., a, b)| if up { b > a } else { b < a }).map(|(f, k, a, b)| format!("{f} {k} {a}→{b}")).collect()
    };
    [moved(true), moved(false)]
}

impl Net {
    /// 上限の表と比べる。増えていれば落とす。減っていれば下げ方を言い、`--update` のときは書き直す（**増えた側は断る**）。
    /// 増えた物（`ファイル 数える物 前→今`）を返すので、呼ぶ側は中身を並べて見せられる。
    pub fn ratchet(&mut self, name: &str, net: &str, fixture: &str, now: &Counts) -> Vec<String> {
        let rel = format!("tests/fixtures/{fixture}");
        let [over, under] = compare(&serde_json::from_str(&read(&rel)).unwrap_or_else(|e| panic!("{rel}: {e}")), now);
        let total: u64 = now.values().flat_map(|m| m.values()).sum();
        if over.is_empty() {
            self.rec(name, true, format!("いま 合計{total} / {}ファイル", now.len()));
        } else {
            self.none(name, &over, 12);
        }
        if self.update && over.is_empty() {
            std::fs::write(root().join(&rel), serde_json::to_string_pretty(now).expect("数の表") + "\n")
                .unwrap_or_else(|e| panic!("{rel}: {e}"));
            println!("上限を書き直しました: {rel}（{}ファイル）", now.len());
        } else if self.update {
            println!("!! 上限を上げる更新はしません");
        } else if !under.is_empty() {
            println!(
                "   注: 上限を下げられます（tests/run_all.sh --net {net} --update）: {}",
                under.iter().take(10).cloned().collect::<Vec<_>>().join(" / ")
            );
        }
        let of = |n: u64| Counts::from([("a.js".into(), BTreeMap::from([("x".into(), n)]))]);
        let caught = compare(&of(2), &of(3))[0] == ["a.js x 2→3"]
            && compare(&Counts::new(), &of(1))[0].len() == 1
            && compare(&of(2), &Counts::new())[0].is_empty();
        self.rec("網は、増えた数・表に無いファイルの数を捕まえる（減ったのは落とさない）", caught, "");
        over
    }
}
