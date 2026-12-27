//! 測定データ（`records.sqlite3`）を**どのファイルへ書くか・どのファイルが持っているか**の1か所（§9.811）。
//!
//! 共有スペースでは設備ごとに1ファイル（`<置き場>\<設備>\records.sqlite3`・§9.258）。1台の測定端末が担当するのは1設備なので、
//! 「1つのファイルを書くのはいつも1台だけ」が構造として成り立つ（クラウド同期で壊れるのは同じファイルを2台が変えたときだけ）。
//! 置き場が未設定なら、この端末の `records.sqlite3` 1本。
//!
//! 約束:
//!   * フォルダを作れない（共有が不調）ときは**測定を止めない**——手元のファイルへ落とし、理由をログへ残す
//!   * フォルダを作るのは書くときだけ（読む側で作ると、存在しない設備のフォルダが読むたびに増える）
//!   * 持っているファイルだけを開いて消す（無関係な設備のファイルまでこの端末が書いたことにしない）

use crate::mirror_service::app_log;
use crate::mirror_state::Level;
use crate::mirror_targets::{ShareScan, RECORDS_FILE_NAME};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use sha1::{Digest, Sha1};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 設備を名乗らない記録の行き先。**捨てない**（隠すと直しようが無くなる・§9.248）。
pub const UNSET_DIR: &str = "_未設定";
/// Windows がフォルダ名に使えない字。設備名は現場が付けるので、通さないとフォルダごと作れない設備が出る。
const BAD_CHARS: &str = "<>:\"/\\|?*";
/// 1回の問い合わせに並べる記録IDの数（SQLite の変数の上限に当てない）。
const IDS_AT_ONCE: usize = 500;

/// 設備名 → その設備の測定データを置くフォルダ名。使えない字は `_` へ落とし、**落としたときだけ**短い識別子を付ける
/// （落とすだけだと `A/B` と `A:B` が同じフォルダになり、別の設備の測定データが混ざる）。
pub fn dir_name(equipment: &Value) -> String {
    let ident = crate::textnorm::normalize_equipment_name(equipment);
    if ident.is_empty() {
        return UNSET_DIR.into();
    }
    let safe: String = ident.chars().map(|c| if BAD_CHARS.contains(c) || (c as u32) < 32 { '_' } else { c }).collect();
    let safe = safe.trim_end_matches([' ', '.']); // Windows は末尾の空白とピリオドを落とす
    if safe == ident {
        return ident;
    }
    let mark = format!("{:x}", Sha1::digest(ident.as_bytes()));
    format!("{}-{}", if safe.is_empty() { "eq" } else { safe }, &mark[..6])
}

/// どのファイルが、尋ねた記録のどれを持っているか（[`Place::holding`]）。
#[derive(Default)]
pub struct Holding {
    /// 持っているファイルと、そこに在る記録ID。
    pub files: Vec<(PathBuf, Vec<String>)>,
    /// 確かめられなかった所と理由。**ここが空でなければ「どこにも無い」とは言えない**（§9.846）。
    pub unsure: Vec<String>,
}

/// いま効いている置き場。
pub struct Place {
    pub share: Option<PathBuf>,
    pub meas: PathBuf,
    pub export: Option<PathBuf>,
}

/// 設備フォルダの一覧の短い記憶。写す係の物とは別に持つ（写している最中の錠で保存を待たせない）。
static SCAN: Mutex<Option<ShareScan>> = Mutex::new(None);

impl Place {
    pub fn live() -> Option<Place> {
        let (share, export) = crate::mirror_service::records_paths();
        Some(Place { share, meas: crate::storage_layout::active(crate::env::root()?).records.clone(), export })
    }

    /// その設備の測定データを**書き込む**ファイル。設備のフォルダが無ければ作る。
    pub fn target(&self, equipment: &str) -> PathBuf {
        let Some(share) = &self.share else {
            return self.meas.clone();
        };
        let dir = share.join(dir_name(&Value::String(equipment.into())));
        let existed = dir.is_dir();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            app_log(
                Level::Warning,
                &format!("測定データの置き場({})を作れませんでした: {e}。この端末の{}へ保存します。", dir.display(), self.meas.display()),
            );
            return self.meas.clone();
        }
        if !existed {
            forget_scan();
        }
        dir.join(RECORDS_FILE_NAME)
    }

    /// 測定データの在りうるファイルの全部（設備ごと → この端末 → 閲覧用の複製）。同じ物は1回だけ。
    fn all(&self, scan: &mut ShareScan) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = vec![];
        for p in scan.files(self.share.as_deref()).into_iter().chain([self.meas.clone()]).chain(self.export.clone()) {
            if !out.contains(&p) {
                out.push(p);
            }
        }
        out
    }

    /// 記録を持ち得るファイルの全部と、一覧できなかった理由。
    pub(crate) fn files(&self) -> (Vec<PathBuf>, Option<String>) {
        let mut g = SCAN.lock().unwrap_or_else(|e| e.into_inner());
        let scan = g.get_or_insert_with(ShareScan::default);
        let files = self.all(scan);
        let trouble = scan.trouble().zip(self.share.as_ref());
        (files, trouble.map(|(why, share)| format!("測定データの置き場({})を一覧できませんでした: {why}", share.display())))
    }

    /// その記録IDを実際に持っているファイルと、そこに在る記録ID。確かめられない所は理由を記録へ残し、`unsure` で言う。
    pub fn holding(&self, ids: &[String]) -> Holding {
        let mut out = Holding::default();
        if ids.is_empty() {
            return out;
        }
        let (files, trouble) = self.files();
        let mut unsure = |why: String| {
            app_log(Level::Warning, &why);
            out.unsure.push(why);
        };
        trouble.into_iter().for_each(&mut unsure);
        for path in files {
            if matches!(path.try_exists(), Ok(false)) {
                continue;
            }
            match ids_in(&path, ids) {
                Ok(hit) if !hit.is_empty() => out.files.push((path, hit)),
                Ok(_) => {}
                Err(e) => unsure(format!("測定データ({})を確かめられませんでした: {e}", path.display())),
            }
        }
        out
    }
}

fn forget_scan() {
    *SCAN.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// そのファイルに在る記録ID（読み取り専用で開く。表が無ければ空）。
fn ids_in(path: &Path, ids: &[String]) -> rusqlite::Result<Vec<String>> {
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    c.busy_timeout(std::time::Duration::from_secs(10))?;
    if !crate::master::has_table(&c, crate::records_store::TABLE)? {
        return Ok(vec![]);
    }
    let mut out: Vec<String> = vec![];
    for part in ids.chunks(IDS_AT_ONCE) {
        let marks = vec!["?"; part.len()].join(",");
        let mut st = c.prepare(&format!("SELECT DISTINCT [記録ID] FROM [{}] WHERE [記録ID] IN ({marks})", crate::records_store::TABLE))?;
        for id in st.query_map(rusqlite::params_from_iter(part), |r| r.get::<_, String>(0))? {
            let id = id?;
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 試験ごとの一時の置き場（終わったら消す）。
    struct Dir(PathBuf);
    impl Dir {
        fn new(tag: &str) -> Dir {
            let d = std::env::temp_dir().join(format!("wl-place-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn put(path: &Path, id: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let c = Connection::open(path).unwrap();
        crate::records_store::ensure(&c).unwrap();
        c.execute("INSERT INTO [Web測定バックアップ] ([記録ID]) VALUES (?)", [id]).unwrap();
    }

    #[test]
    fn target_follows_the_equipment_and_falls_back_when_the_share_cannot_be_made() {
        let d = Dir::new("target");
        let meas = d.path().join("db").join("records.sqlite3");
        let alone = Place { share: None, meas: meas.clone(), export: None };
        assert_eq!(alone.target("LS4"), meas, "置き場が未設定なら手元の1本");
        let share = d.path().join("share");
        let p = Place { share: Some(share.clone()), meas: meas.clone(), export: None };
        assert_eq!(p.target("ＬＳ４"), share.join("LS4").join(RECORDS_FILE_NAME));
        assert!(share.join("LS4").is_dir(), "書くときはフォルダを作る");
        assert_eq!(p.target(""), share.join(UNSET_DIR).join(RECORDS_FILE_NAME), "設備を名乗らない記録も捨てない");
        // 置き場の所にファイルが居座っていて作れない → 手元へ落とす
        let blocked = d.path().join("file");
        std::fs::write(&blocked, b"x").unwrap();
        assert_eq!(Place { share: Some(blocked), meas: meas.clone(), export: None }.target("LS4"), meas);
    }

    #[test]
    fn holding_names_only_the_files_that_have_the_record() {
        let d = Dir::new("holding");
        let (share, meas) = (d.path().join("share"), d.path().join("db").join("records.sqlite3"));
        let p = Place { share: Some(share.clone()), meas: meas.clone(), export: Some(d.path().join("無い.sqlite3")) };
        let (a, b) = (share.join("A").join(RECORDS_FILE_NAME), share.join("B").join(RECORDS_FILE_NAME));
        put(&a, "r1");
        put(&b, "r2");
        put(&meas, "r1");
        forget_scan();
        let ids: Vec<String> = ["r1", "none"].map(String::from).to_vec();
        assert_eq!(p.holding(&ids).files, vec![(a, vec!["r1".to_string()]), (meas, vec!["r1".to_string()])]);
        assert!(p.holding(&[]).files.is_empty() && p.holding(&["none".into()]).files.is_empty());
        assert!(p.holding(&ids).unsure.is_empty(), "全部確かめられた");
        // 記録IDがいくつあっても一度に尋ねられる
        let many: Vec<String> = (0..1200).map(|i| format!("x{i}")).chain(["r2".to_string()]).collect();
        assert_eq!(p.holding(&many).files, vec![(b, vec!["r2".to_string()])]);
        forget_scan();
    }
}
