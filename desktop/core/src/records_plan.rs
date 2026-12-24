//! 測定データを読む順序と合わせ方（P5(ai)・§9.718）。
//!
//! 消した `backend/records_plan.py` と同じ答え。設備フォルダの一覧・写しの場所・ファイルの読みは呼び手が渡す（ここは何も読まない）。
//! 行の合わせ方は `schedule_repo::merge_backup_rows`。呼ぶのは `records_read.rs`。

use serde_json::Value;
use std::collections::HashSet;

/// 読む置き場の全部。同じ物は1回だけ・無い物は飛ばす。
pub fn paths_all(share_files: &[String], meas_db: Option<&str>, export: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in share_files.iter().map(String::as_str).chain(meas_db).chain(export) {
        if !out.iter().any(|o| o == p) {
            out.push(p.to_string());
        }
    }
    out
}

/// 置き場ごとに（実物, 実際に開くファイル）。他の端末が書くファイルは写し（無ければ `None`）、自分が書く物は実物。
pub fn read_plan(
    paths: &[String],
    targets: &[(String, String)],
    mine: &HashSet<String>,
    read: &dyn Fn(&str, &str) -> Option<String>,
) -> Vec<(String, Option<String>)> {
    let mut by_path: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
    for (key, remote) in targets {
        by_path.insert(remote.as_str(), key.as_str()); // 同じ実物が2つあれば後の鍵（辞書の上書き）
    }
    paths
        .iter()
        .map(|real| match by_path.get(real.as_str()) {
            Some(key) if !key.is_empty() && !mine.contains(real) => (real.clone(), read(key, real)),
            _ => (real.clone(), Some(real.clone())),
        })
        .collect()
}

/// 読み先ごとの行（共有の置き場にあるか・行）。同じファイルは1回だけ・まだ写しの無い物は飛ばす。`share`＝共有の置き場（無ければ `None`）。
pub fn sources<R: std::borrow::Borrow<Vec<Value>>>(
    plan: &[(String, Option<String>)],
    share: Option<&str>,
    rows_of: &dyn Fn(&str) -> R,
) -> Vec<(bool, R)> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut sources: Vec<(bool, R)> = Vec::new();
    for (real, used) in plan {
        let Some(used) = used else { continue };
        if !seen.insert(used.as_str()) {
            continue;
        }
        let in_share = share.is_none_or(|s| real.starts_with(s));
        sources.push((in_share, rows_of(used)));
    }
    sources
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule_repo::merge_backup_rows;
    use serde_json::json;

    #[test]
    fn plans_and_merges() {
        let p = paths_all(&["a".into(), "b".into()], Some("a"), None);
        assert_eq!(p, ["a", "b"]);
        let mine: HashSet<String> = ["b".to_string()].into();
        let plan = read_plan(&p, &[("k".into(), "a".into()), ("j".into(), "b".into())], &mine, &|_, _| None);
        assert_eq!(plan, [("a".to_string(), None), ("b".to_string(), Some("b".to_string()))]);
        let m = merge_backup_rows(&sources(&[("b".into(), Some("b".into()))], None, &|_| vec![json!({"id": "x", "updated_at": "1"})]));
        assert_eq!(m[0]["inShare"], json!(true));
    }
}
