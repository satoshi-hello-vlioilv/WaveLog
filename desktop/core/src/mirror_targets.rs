//! 写す対象の数え上げ（`db_mirror.targets()`・`records_targets()`・`db_access.records_share_files()` の写し・§9.662）。
//!
//! 周回（c2 の後の段）が「いま何を写すか」を決める答え。**答えは `targets()` の1箇所**。
//! - 読み取り専用のデータソース（役割「スケジュール」は自分が書くので外す）
//! - 設備ごとのファイルの型を持つデータソースは、フォルダの中の型に合う1ファイルずつ（鍵は `<鍵>@<正規化した設備名>`）
//! - 他の端末が書く測定データ（設備ごとのフォルダの `records.sqlite3`）。**この端末が書いたファイルは写さない**
//!
//! 状態（直近の結果・周回）は持たない。置き場の一覧の短い記憶（20秒・読めなかったら前の一覧）だけ [`ShareScan`] が持つ。

use crate::{datasource, pyish, textnorm};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// 測定データの鍵の頭（`records:<設備のフォルダ名>`・書き出しの複製は `records:_export`）。
pub const RECORDS_KEY_PREFIX: &str = "records:";
/// 設備のフォルダに置く測定データのファイル名。
pub const RECORDS_FILE_NAME: &str = "records.sqlite3";
/// 置き場の一覧を覚えておく長さ（共有越しの走査を増やさない）。
pub const SCAN_TTL: Duration = Duration::from_secs(20);

/// 写す1件: `(鍵, 元のパス)`。
pub type Target = (String, PathBuf);

/// 設備のフォルダの一覧の短い記憶。**読めなかったことを「1件も無い」と同じに扱わない**——前に読めた一覧があればそれを使い続ける。
#[derive(Default)]
pub struct ShareScan {
    cached: Option<(Vec<PathBuf>, Instant)>,
    trouble: Option<String>,
}

impl ShareScan {
    pub fn forget(&mut self) {
        self.cached = None;
    }

    /// 直近の一覧を読めなかった理由（読めたら `None`）。
    pub fn trouble(&self) -> Option<&str> {
        self.trouble.as_deref()
    }

    /// 共有に置かれた設備ごとの測定データのファイル（フォルダ名の並び順）。
    pub fn files(&mut self, dir: Option<&Path>) -> Vec<PathBuf> {
        let Some(dir) = dir else {
            return vec![];
        };
        if let Some((v, at)) = &self.cached {
            if at.elapsed() < SCAN_TTL {
                return v.clone();
            }
        }
        let rd = match std::fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(e) => {
                self.trouble = Some(e.to_string());
                return self.cached.as_ref().map(|(v, _)| v.clone()).unwrap_or_default();
            }
        };
        self.trouble = None;
        let mut names: Vec<(String, PathBuf)> = rd.flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.path())).collect();
        names.sort_by(|a, b| a.0.cmp(&b.0));
        let found: Vec<PathBuf> = names
            .into_iter()
            .filter(|(_, p)| std::fs::metadata(p).map(|m| m.is_dir()).unwrap_or(false) && holds_records(p))
            .map(|(_, p)| p.join(RECORDS_FILE_NAME))
            .collect();
        self.cached = Some((found.clone(), Instant::now()));
        found
    }
}

/// そのフォルダが測定データのファイルを持つか。**無いと分かったフォルダだけ外す**（接続の記録など別の役目のフォルダが並ぶ）。
/// 確かめられない（権限・ネットワーク）なら外さない（写しの係が理由を言う）。
fn holds_records(folder: &Path) -> bool {
    match std::fs::metadata(folder.join(RECORDS_FILE_NAME)) {
        Ok(_) => true,
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

fn text(e: &Value, k: &str) -> String {
    e.get(k).map(pyish::py_str_or_empty).unwrap_or_default()
}

/// 他の端末が書く測定データ（この端末が書くファイルは写さない）。
pub fn records_targets(scan: &mut ShareScan, share_dir: Option<&Path>, export: Option<&Path>, written: &HashSet<String>) -> Vec<Target> {
    if share_dir.is_none() && export.is_none() {
        return vec![];
    }
    let mut out = vec![];
    for path in scan.files(share_dir) {
        if written.contains(&path.to_string_lossy().into_owned()) {
            continue;
        }
        // 鍵はフォルダ名から作る（設備名から直に作ると、使えない文字を落としたとき別の設備の写しが1つの鍵へ潰れうる）
        let folder = path.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        out.push((format!("{RECORDS_KEY_PREFIX}{folder}"), path));
    }
    if let Some(x) = export {
        if !written.contains(&x.to_string_lossy().into_owned()) {
            out.push((format!("{RECORDS_KEY_PREFIX}_export"), x.to_path_buf()));
        }
    }
    out
}

/// 写す対象。`sources` は `Dbs::entries`（鍵と設定の並び）。マスタDB（自分が書く）・役割「スケジュール」は対象外。
pub fn targets(
    sources: &[(String, Value)],
    scan: &mut ShareScan,
    share_dir: Option<&Path>,
    export: Option<&Path>,
    written: &HashSet<String>,
) -> Vec<Target> {
    let mut out: Vec<Target> = vec![];
    for (key, cfg) in sources {
        if text(cfg, "role") != "readonly" || text(cfg, "purpose") == datasource::PURPOSE_SCHEDULE {
            continue;
        }
        let pattern = text(cfg, "pattern");
        let path = text(cfg, "path");
        if !pattern.is_empty() {
            // 設備ごとのファイル。**フォルダそのものは写さない**——型に合う1ファイルずつを設備名の鍵で写す
            for (norm, _equip, p) in crate::tables::pattern_files(key, &path, &pattern) {
                out.push((pattern_mirror_key(key, &norm), p));
            }
            continue;
        }
        out.push((key.clone(), PathBuf::from(path)));
    }
    out.extend(records_targets(scan, share_dir, export, written));
    out
}

/// 設備ごとのファイルの写しの鍵。設備名は正規化して入れる（綴りのゆれで写しが2つに割れない）。
pub fn pattern_mirror_key(key: &str, equipment: &str) -> String {
    format!("{key}@{}", textnorm::normalize_equipment_name(&Value::String(equipment.to_string())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wl-mt-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn schedule_and_master_are_not_copied() {
        let src = vec![
            ("A".to_string(), json!({"role": "readonly", "path": "/x/a.sqlite3", "purpose": "仕掛"})),
            ("S".to_string(), json!({"role": "readonly", "path": "/x/s.sqlite3", "purpose": "スケジュール"})),
            ("M".to_string(), json!({"role": "master", "path": "/x/m.sqlite3"})),
        ];
        let t = targets(&src, &mut ShareScan::default(), None, None, &HashSet::new());
        assert_eq!(t, vec![("A".to_string(), PathBuf::from("/x/a.sqlite3"))]);
    }

    #[test]
    fn last_good_list_survives_an_unreadable_folder() {
        let d = temp("lastgood");
        std::fs::create_dir_all(d.join("L1")).unwrap();
        std::fs::write(d.join("L1").join(RECORDS_FILE_NAME), b"x").unwrap();
        std::fs::create_dir_all(d.join("presence")).unwrap(); // 測定データを持たない別の役目のフォルダ
        let mut scan = ShareScan::default();
        assert_eq!(scan.files(Some(&d)), vec![d.join("L1").join(RECORDS_FILE_NAME)], "持たないフォルダは外す");
        scan.cached.as_mut().unwrap().1 = Instant::now() - SCAN_TTL * 2; // 記憶を古くして、読み直しに行かせる
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(scan.files(Some(&d)).len(), 1, "読めなかったことを「1件も無い」にしない");
    }

    #[test]
    fn files_this_terminal_writes_are_skipped() {
        let d = temp("mine");
        for n in ["A", "B"] {
            std::fs::create_dir_all(d.join(n)).unwrap();
            std::fs::write(d.join(n).join(RECORDS_FILE_NAME), b"x").unwrap();
        }
        let mine: HashSet<String> = [d.join("A").join(RECORDS_FILE_NAME).to_string_lossy().into_owned()].into();
        let t = records_targets(&mut ShareScan::default(), Some(&d), None, &mine);
        assert_eq!(t.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), vec!["records:B"]);
    }
}
