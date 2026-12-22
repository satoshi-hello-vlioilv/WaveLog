//! 作り直せるファイルの掃除（§9.249・§9.789）: 数える（[`survey`]）・消す（[`run`]）・定期の掃除（[`start`]）と画面の口2つ。
//!
//! 約束:
//!   * **触ってよいのは「消えても取り直せるもの」だけ**。マスタ・測定データ・共有の予定・元データはどの種別にも出てこない
//!   * 判定はここの1か所。画面は[`survey`]の答えをそのまま並べる（要る・要らないの規則を画面に持たない）
//!   * **消せなかったは失敗にしない**——Windows では開いているファイルを消せないが、待てば消せる。件数と、次に消える手を言う
//!   * Microsoft Store 版の Python が`AppData`に作った物は、本来の場所ではなく**そのパッケージ専用の写し**に在る。
//!     Rust からは見えないまま溜まるので、専用の写しの側の`WaveLog`も同じ決まりで数える（[`Places::twins`]）

use crate::master_cycle::Share;
use crate::master_http::{body_of, denied};
use crate::mirror_service::app_log;
use crate::mirror_state::Level;
use crate::{mirror, paths, Ask, Reply};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const INTERVAL_DEFAULT_SEC: i64 = 21_600; // 6時間。溜まる速さに対して十分な粗さ
const INTERVAL_MIN_SEC: i64 = 300;
const KEEP_DAYS_DEFAULT: i64 = 14;
const KEEP_GENERATIONS_DEFAULT: i64 = 3;
/// **若い一時ファイルは触らない。** 書いている最中のものを消すと、書き手が「書けたはずのものが無い」という壊れ方をする。
const TMP_MIN_AGE_SEC: f64 = 3600.0;
const DAY_SEC: f64 = 86_400.0;

// ---------------------------------------------------------------- 決まり（パス設定マスタ。読めなければ既定）
#[derive(Clone, Debug, PartialEq)]
pub struct Policy {
    pub auto: bool,
    pub interval_sec: i64,
    pub keep_days: i64,
    pub keep_generations: i64,
}

pub fn policy_of(cfg: &Map<String, Value>) -> Policy {
    let get = |k: &str| crate::master::path_config_value(cfg, k);
    let int = |k: &str, default: i64, min: i64| get(k).and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(default).max(min);
    Policy {
        auto: get("cleanup_auto_enabled").is_none_or(|v| v.trim().to_lowercase() != "off"),
        interval_sec: int("cleanup_interval_sec", INTERVAL_DEFAULT_SEC, INTERVAL_MIN_SEC),
        keep_days: int("cleanup_keep_days", KEEP_DAYS_DEFAULT, 1),
        keep_generations: int("cleanup_keep_generations", KEEP_GENERATIONS_DEFAULT, 1),
    }
}

// ---------------------------------------------------------------- 置き場
/// どこを見るか。
#[derive(Clone, Debug)]
pub struct Places {
    /// この PC の作業場所（`%LOCALAPPDATA%\WaveLog`）。
    pub local: PathBuf,
    /// [`Places::local`] と同じ形の、Store 版のアプリ専用の写し（[`twins_of`]）。
    pub twins: Vec<PathBuf>,
    pub work: PathBuf,
    pub db: PathBuf,
    pub app: PathBuf,
    /// 起動の部品の置き場（`runtime`）のほかの候補（ほかのプログラムからも見える置き場・§9.496）。
    pub visible: Vec<PathBuf>,
}

/// `%LOCALAPPDATA%\Packages\<パッケージ>\LocalCache\Local\WaveLog`（在るものだけ）。
pub fn twins_of(local: &Path) -> Vec<PathBuf> {
    let (Some(base), Some(name)) = (local.parent(), local.file_name()) else {
        return Vec::new();
    };
    children(&base.join("Packages"), true)
        .into_iter()
        .map(|p| p.join("LocalCache").join("Local").join(name))
        .filter(|p| p.is_dir())
        .collect()
}

impl Places {
    /// その置き場と、専用の写しの側の同じ場所（作業場所の外なら置き場だけ）。同じ物を2度数えない。
    fn both(&self, dir: &Path) -> Vec<PathBuf> {
        let mut out = vec![dir.to_path_buf()];
        if let Ok(rel) = dir.strip_prefix(&self.local) {
            out.extend(self.twins.iter().map(|t| t.join(rel)));
        }
        out
    }

    fn all(&self, dirs: &[PathBuf]) -> Vec<PathBuf> {
        let mut seen = HashSet::new();
        dirs.iter().flat_map(|d| self.both(d)).filter(|d| seen.insert(d.clone())).collect()
    }

    fn cache(&self) -> PathBuf {
        mirror::cache_dir(&self.work)
    }

    fn logs(&self) -> PathBuf {
        self.local.join("logs")
    }

    fn backup(&self) -> PathBuf {
        self.local.join("backup").join("rne_extract")
    }
}

// ---------------------------------------------------------------- 1件ぶんの見立て
#[derive(Clone, Debug)]
struct Item {
    path: PathBuf,
    name: String,
    size: u64,
    mtime: f64,
    /// 残す理由。空なら消してよい。
    keep: String,
    dir: bool,
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn stat(p: &Path) -> (u64, f64) {
    let Ok(m) = std::fs::metadata(p) else {
        return (0, 0.0);
    };
    let t = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_secs_f64());
    (m.len(), t)
}

fn file_item(path: PathBuf, keep: String) -> Item {
    let (size, mtime) = stat(&path);
    Item { name: name_of(&path), path, size, mtime, keep, dir: false }
}

/// フォルダ1つぶん（中身の合計・いちばん新しい時刻）。
fn dir_item(path: PathBuf, keep: String) -> Item {
    let (mut size, mut mtime) = (0, 0.0f64);
    walk(&path, &mut |p, is_dir| {
        if !is_dir {
            let (s, t) = stat(p);
            size += s;
            mtime = mtime.max(t);
        }
        true
    });
    Item { name: name_of(&path), path, size, mtime, keep, dir: true }
}

/// すぐ下のフォルダ（`dirs`）かファイルを名前の順に。読めなければ空。**リンクの先へは入らない**（置き場の外を消さない）。
fn children(dir: &Path, dirs: bool) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| if dirs { t.is_dir() } else { t.is_file() }))
        .map(|e| e.path())
        .collect();
    out.sort();
    out
}

/// 下を全部たどる。`f(道, フォルダか)`が偽を返したフォルダの中へは入らない。
fn walk(dir: &Path, f: &mut dyn FnMut(&Path, bool) -> bool) {
    for p in children(dir, false) {
        f(&p, false);
    }
    for d in children(dir, true) {
        if f(&d, true) {
            walk(&d, f);
        }
    }
}

// ---------------------------------------------------------------- 種別ごとの見立て
struct Look<'a> {
    at: &'a Places,
    pol: &'a Policy,
    now: f64,
}

impl Look<'_> {
    fn age(&self, i: &Item) -> f64 {
        self.now - i.mtime
    }

    /// 決めた日数より古いか（時刻が読めない物は古いものとして扱う）。
    fn old(&self, i: &Item) -> bool {
        self.age(i) > self.pol.keep_days as f64 * DAY_SEC
    }

    /// 新しい順に並べて、`keep(何番目, 1件)`が返した理由を付ける。
    fn generations(&self, files: Vec<PathBuf>, keep: impl Fn(usize, &Item) -> String) -> Vec<Item> {
        let mut items: Vec<Item> = files.into_iter().map(|p| file_item(p, String::new())).collect();
        items.sort_by(|a, b| b.mtime.total_cmp(&a.mtime));
        for (i, it) in items.iter_mut().enumerate() {
            it.keep = keep(i, it);
        }
        items
    }

    fn in_new(&self) -> String {
        format!("新しい{}世代のうちです", self.pol.keep_generations)
    }

    /// 共有 DB の写し。**今の世代は残す**——読み手が開いている。切り替えた直後の世代も、読み終えていない画面があるので残す。
    fn mirror(&self) -> Vec<Item> {
        let mut out = Vec::new();
        for d in self.at.both(&self.at.cache()) {
            let current = current_files(&d);
            for p in children(&d, false).into_iter().filter(|p| name_of(p).ends_with(".sqlite3")) {
                let mut it = file_item(p, String::new());
                if current.contains(&it.name) {
                    it.keep = "いま読んでいる世代です".into();
                } else if self.age(&it) < TMP_MIN_AGE_SEC {
                    it.keep = "切り替えたばかりです（まだ読んでいる画面があるかもしれません）".into();
                }
                out.push(it);
            }
        }
        out
    }

    /// 書きかけ。`note`は若いものを残す理由。
    fn unfinished(&self, dirs: &[PathBuf], hit: impl Fn(&str) -> bool, note: impl Fn(i64) -> String) -> Vec<Item> {
        let mut out = Vec::new();
        for p in self.at.all(dirs).iter().flat_map(|d| children(d, false)).filter(|p| hit(&name_of(p))) {
            let mut it = file_item(p, String::new());
            if self.age(&it) < TMP_MIN_AGE_SEC {
                it.keep = note((self.age(&it) / 60.0) as i64);
            }
            out.push(it);
        }
        out
    }

    fn tmp(&self) -> Vec<Item> {
        self.unfinished(
            &[self.at.cache(), self.at.work.clone(), self.at.db.clone()],
            |n| n.ends_with(".tmp") || n.contains(".incoming") || n.ends_with(".part"),
            |min| format!("まだ書いている途中かもしれません（{min}分）"),
        )
    }

    /// 起動の部品の置き場の書きかけ。**名前で選ぶ**（起動前確認の刻印・ショートカットの絵が同居している）。
    fn runtime(&self) -> Vec<Item> {
        let mut dirs = vec![self.at.local.join("runtime")];
        dirs.extend(self.at.visible.iter().cloned());
        self.unfinished(&dirs, |n| n.ends_with(".tmp"), |_| "まだ書いている途中かもしれません".into())
    }

    /// 世代送りしたログ。いま書いているログ（`*.log`）は残す。
    fn logs(&self) -> Vec<Item> {
        let mut out = Vec::new();
        for d in self.at.both(&self.at.logs()) {
            let mut groups: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
            for p in children(&d, false) {
                let n = name_of(&p);
                if n.ends_with(".log") {
                    out.push(file_item(p, "いま書いているログです".into()));
                } else if n.contains(".log") {
                    groups.entry(n.rsplit_once('.').map_or(n.clone(), |(s, _)| s.to_string())).or_default().push(p);
                }
            }
            for files in groups.into_values() {
                out.extend(self.generations(files, |i, it| {
                    if (i as i64) < self.pol.keep_generations && !self.old(it) {
                        self.in_new()
                    } else {
                        String::new()
                    }
                }));
            }
        }
        out
    }

    /// RNE 抽出の控え。取り直せない抽出結果の控えなので、世代も日数も両方で残す。
    fn rne_backup(&self) -> Vec<Item> {
        let subs = self.at.both(&self.at.backup()).into_iter().flat_map(|d| children(&d, true));
        subs.flat_map(|sub| {
            self.generations(children(&sub, false), |i, it| {
                if (i as i64) < self.pol.keep_generations {
                    self.in_new()
                } else if !self.old(it) {
                    format!("{}日以内です", self.pol.keep_days)
                } else {
                    String::new()
                }
            })
        })
        .collect()
    }

    /// 公開できずに保留した抽出結果。適用されれば消えるものなので、長く残っているものだけ。
    fn pending(&self) -> Vec<Item> {
        let mut out = Vec::new();
        for d in self.at.all(&[self.at.db.clone(), self.at.work.clone()]) {
            for p in children(&d, false).into_iter().filter(|p| name_of(p).contains(".pending_")) {
                let mut it = file_item(p, String::new());
                if !self.old(&it) {
                    it.keep = format!("{}日以内です（次の抽出で適用されます）", self.pol.keep_days);
                }
                out.push(it);
            }
        }
        out
    }

    /// 別のインストールが残した作業フォルダ。使っているものと、**共有へ届いていないマスタの変更を持つもの**は残す（取り直せない）。
    fn work(&self) -> Vec<Item> {
        let base = self.at.local.join("work");
        let mine = self.at.both(&self.at.work);
        let subs = self.at.both(&base).into_iter().flat_map(|d| children(&d, true));
        subs.map(|s| {
            let keep = if mine.contains(&s) {
                "いま使っている作業フォルダです"
            } else if children(&s, false).iter().any(|p| Share::is_unpushed(&name_of(p))) {
                "まだ共有へ届いていないマスタの変更があります"
            } else {
                ""
            };
            dir_item(s, keep.into())
        })
        .collect()
    }

    /// Python のバイトコード（手元の置き場と、ソースの隣の`__pycache__`）。
    fn pycache(&self) -> Vec<Item> {
        let mut dirs: Vec<PathBuf> = self.at.both(&self.at.local.join("pycache")).iter().flat_map(|d| children(d, true)).collect();
        walk(&self.at.app, &mut |p, is_dir| {
            let hit = is_dir && name_of(p) == "__pycache__";
            if hit {
                dirs.push(p.to_path_buf());
            }
            !hit
        });
        dirs.into_iter().map(|d| dir_item(d, String::new())).collect()
    }
}

/// 台帳が今指している写しのファイル名（読めなければ空）。
fn current_files(cache: &Path) -> HashSet<String> {
    let of = |(k, e): (&String, &Value)| {
        let file = e.get("file").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
        file.unwrap_or_else(|| name_of(&mirror::legacy_path(cache, k)))
    };
    mirror::load_ledger(cache).iter().map(of).collect()
}

// ---------------------------------------------------------------- 種別の一覧（**画面はこの並びをそのまま出す**）
struct Category {
    key: &'static str,
    label: &'static str,
    icon: &'static str,
    note: &'static str,
    why: &'static str,
    /// 定期の掃除で消すか（バイトコードのように「消すと次の起動が遅くなる」物は押したときだけ）。
    auto: bool,
    scan: fn(&Look<'_>) -> Vec<Item>,
}

const CATEGORIES: [Category; 8] = [
    Category {
        key: "mirror",
        label: "共有DBの写し（古い世代）",
        icon: "写",
        note: "仕掛・品質データを手元へ写したファイルです。読むたびに作り直せます。",
        why: "いま読んでいる世代と、切り替えたばかりの世代を残します（60分より古いものだけ消します）。",
        auto: true,
        scan: |l| l.mirror(),
    },
    Category {
        key: "tmp",
        label: "置き去りの一時ファイル",
        icon: "仮",
        note: "書き換えの途中で作られる `.tmp` / `.incoming` です。正常に終われば自分で消えます。",
        why: "60分より古いものだけを消します（書いている最中のものには触りません）。",
        auto: true,
        scan: |l| l.tmp(),
    },
    Category {
        key: "logs",
        label: "古いログ（世代送りしたもの）",
        icon: "録",
        note: "app.log / launcher.log の1つ前より古い世代です。いま書いているログは残ります。",
        why: "新しい世代と、決めた日数以内のものを残します。",
        auto: true,
        scan: |l| l.logs(),
    },
    Category {
        key: "rneBackup",
        label: "RNE抽出のバックアップ（古い世代）",
        icon: "控",
        note: "RNEから抽出したデータを差し替える前の控えです。",
        why: "新しい世代と、決めた日数以内のものを残します。",
        auto: true,
        scan: |l| l.rne_backup(),
    },
    Category {
        key: "pending",
        label: "適用されないまま残った抽出結果",
        icon: "保",
        note: "公開先が使用中で保留になったファイルです。次の抽出で適用されると消えます。",
        why: "決めた日数より古いものだけを消します。",
        auto: true,
        scan: |l| l.pending(),
    },
    Category {
        key: "work",
        label: "使われていない作業フォルダ",
        icon: "旧",
        note: "置き場所を変える前のインストールが残した作業用の写しです。",
        why: "いま使っているフォルダと、共有へ届いていないマスタの変更があるフォルダを残します。",
        auto: false,
        scan: |l| l.work(),
    },
    Category {
        key: "runtime",
        label: "起動の部品（書きかけ）",
        icon: "起",
        note: "書いている途中で残ったファイル（.tmp）です。",
        why: "**自動では消しません。** 押したときだけ消します（起動前確認の刻印・ショートカットの絵は残します）。",
        auto: false,
        scan: |l| l.runtime(),
    },
    Category {
        key: "pycache",
        label: "Pythonのバイトコード",
        icon: "速",
        note: "起動を速くするための中間ファイルです（手元の置き場と、ソースの隣の `__pycache__`）。消しても動きますが、次の起動が一度だけ遅くなります。",
        why: "**自動では消しません。** 押したときだけ消します。",
        auto: false,
        scan: |l| l.pycache(),
    },
];

// ---------------------------------------------------------------- 数える
fn summarize(cat: &Category, items: &[Item]) -> Value {
    let (kept, mut gone): (Vec<&Item>, Vec<&Item>) = items.iter().partition(|i| !i.keep.is_empty());
    let sum = |v: &[&Item]| v.iter().map(|i| i.size).sum::<u64>();
    let oldest = gone.iter().map(|i| i.mtime).filter(|t| *t > 0.0).min_by(f64::total_cmp);
    let (count, bytes) = (gone.len(), sum(&gone));
    gone.sort_by_key(|i| std::cmp::Reverse(i.size));
    json!({"key": cat.key, "label": cat.label, "icon": cat.icon, "note": cat.note, "why": cat.why, "auto": cat.auto,
           "files": items.len(), "bytes": bytes + sum(&kept), "removable": count, "removableBytes": bytes,
           "kept": kept.len(), "oldest": oldest,
           // 何が消えるのかを**実物の名前で**見せる（推測させない）
           "examples": gone.iter().take(6).map(|i| json!({"name": i.name, "size": i.size, "mtime": i.mtime, "dir": i.dir})).collect::<Vec<_>>(),
           "keptExamples": kept.iter().take(4).map(|i| json!({"name": i.name, "why": i.keep})).collect::<Vec<_>>()})
}

/// 最後の掃除の結果（この起動のあいだだけ）。
#[derive(Clone, Debug, Default)]
pub struct Last {
    pub at: Option<f64>,
    pub removed: usize,
    pub freed: u64,
    pub error: String,
}

/// いま何がどれだけ溜まっているか。
pub fn survey(at: &Places, pol: &Policy, now: f64, last: &Last) -> Value {
    let look = Look { at, pol, now };
    let cats: Vec<Value> = CATEGORIES.iter().map(|c| summarize(c, &(c.scan)(&look))).collect();
    let total = |k: &str| cats.iter().map(|c| c[k].as_u64().unwrap_or(0)).sum::<u64>();
    let text = |p: PathBuf| p.to_string_lossy().into_owned();
    json!({"total": {"files": total("files"), "bytes": total("bytes"), "removable": total("removable"), "removableBytes": total("removableBytes")},
           "policy": {"auto": pol.auto, "intervalSec": pol.interval_sec, "keepDays": pol.keep_days,
                      "keepGenerations": pol.keep_generations, "tmpMinAgeSec": TMP_MIN_AGE_SEC as i64},
           "state": {"lastRunAt": last.at, "lastRemoved": last.removed, "lastFreed": last.freed, "lastError": last.error},
           "places": {"cache": text(at.cache()), "logs": text(at.logs()), "backup": text(at.backup()), "work": text(at.work.clone())},
           "categories": cats})
}

// ---------------------------------------------------------------- 消す
/// 何を消すか。`keys`が空なら全部の種別。
#[derive(Clone, Debug, Default)]
pub struct Want {
    pub keys: Vec<String>,
    /// 数えるだけ。
    pub dry_run: bool,
    /// 定期の掃除: 自動で消してよい種別だけ。
    pub auto_only: bool,
}

fn remove(i: &Item) -> bool {
    if i.dir {
        return std::fs::remove_dir_all(&i.path).is_ok();
    }
    crate::atomic_io::unlink(&i.path, 0.3, true)
}

/// 掃除する。戻り値は種別ごとの結果。
pub fn run(at: &Places, pol: &Policy, now: f64, want: &Want) -> Value {
    let look = Look { at, pol, now };
    let (mut results, mut removed, mut freed, mut failed) = (Vec::new(), 0usize, 0u64, 0usize);
    for cat in CATEGORIES.iter().filter(|c| (want.keys.is_empty() || want.keys.iter().any(|k| k == c.key)) && (c.auto || !want.auto_only)) {
        let (mut n, mut b, mut ng) = (0usize, 0u64, 0usize);
        for it in (cat.scan)(&look).iter().filter(|i| i.keep.is_empty()) {
            if want.dry_run || remove(it) {
                n += 1;
                b += it.size;
            } else {
                ng += 1;
            }
        }
        removed += n;
        freed += b;
        failed += ng;
        results.push(json!({"key": cat.key, "label": cat.label, "removed": n, "bytes": b, "failed": ng}));
    }
    json!({"results": results, "removed": removed, "bytes": freed, "failed": failed, "dryRun": want.dry_run})
}

/// 消せなかった物の1文（無ければ空）。定期の掃除で消えるのは自動の種別だけなので、ほかを含むなら「次の掃除で消えます」と言わない。
pub fn failed_note(got: &Value) -> String {
    let failed = got["failed"].as_u64().unwrap_or(0);
    if failed == 0 {
        return String::new();
    }
    let auto = |k: &Value| CATEGORIES.iter().any(|c| c.auto && *k == c.key);
    let manual = got["results"].as_array().is_some_and(|rs| rs.iter().any(|r| r["failed"].as_u64().unwrap_or(0) > 0 && !auto(&r["key"])));
    let when = if manual {
        "不要ファイルの掃除の「選んだものを掃除する」で消えます"
    } else {
        "次の掃除で消えます"
    };
    format!("{failed}件は使用中のため消せませんでした（{when}）")
}

pub fn last_of(got: &Value, now: f64) -> Last {
    Last {
        at: Some(now),
        removed: got["removed"].as_u64().unwrap_or(0) as usize,
        freed: got["bytes"].as_u64().unwrap_or(0),
        error: failed_note(got),
    }
}

// ---------------------------------------------------------------- この端末の実物で
static LAST: Mutex<Option<Last>> = Mutex::new(None);

fn last() -> Last {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

fn live() -> Option<(Places, Policy)> {
    let root = crate::env::root()?;
    let local = crate::env::local_root();
    let home = ["HOME", "USERPROFILE"].iter().find_map(|k| std::env::var_os(k).filter(|v| !v.is_empty()));
    let mut visible: Vec<PathBuf> = home.map(|h| PathBuf::from(h).join(".wavelog").join("runtime")).into_iter().collect();
    visible.push(root.join("runtime"));
    let at = Places {
        twins: twins_of(&local),
        local,
        work: paths::work_dir(root, &paths::std_env),
        db: paths::db_dir(root, &paths::std_env),
        app: root.to_path_buf(),
        visible,
    };
    Some((at, policy_of(&crate::master::path_config(root, &paths::std_env))))
}

fn clean(at: &Places, pol: &Policy, want: &Want) -> Value {
    let got = run(at, pol, now(), want);
    if !want.dry_run {
        let l = last_of(&got, now());
        let failed = got["failed"].as_u64().unwrap_or(0);
        if l.removed > 0 || failed > 0 {
            let mb = l.freed as f64 / 1_048_576.0;
            app_log(Level::Info, &format!("不要ファイルの掃除: {}件 {mb:.1}MB を削除（消せなかったもの {failed}件）", l.removed));
        }
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(l);
    }
    got
}

/// 定期の掃除を始める（多重起動しない）。起動直後の忙しい時間は避け、間隔は毎回読み直す（保存した決まりがすぐ効く）。
pub fn start() -> bool {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() {
        return false;
    }
    let tick = || {
        let mut done: Option<f64> = None;
        loop {
            std::thread::sleep(Duration::from_secs(if done.is_none() { 120 } else { 60 }));
            let Some((at, pol)) = live() else { continue };
            if done.is_some_and(|t| now() - t < pol.interval_sec as f64) {
                continue;
            }
            done = Some(now());
            if pol.auto {
                clean(&at, &pol, &Want { auto_only: true, ..Want::default() });
            }
        }
    };
    std::thread::Builder::new().name("file-cleanup".into()).spawn(tick).is_ok()
}

// ---------------------------------------------------------------- 口
fn no(status: u16, error: &str) -> Reply {
    Reply::json(status, &json!({"error": error}))
}

fn answer(f: impl FnOnce(&Places, &Policy) -> Value) -> Reply {
    match live() {
        Some((at, pol)) => Reply::json(200, &f(&at, &pol)),
        None => no(503, "アプリの置き場がまだ決まっていません。"),
    }
}

/// 本文 → 何を消すか。**知らない項目・知らない種別は断る**——`dryRun`の綴り違いを黙って受けると、数えるつもりで消してしまう。
pub fn want_of(x: &Map<String, Value>) -> Result<Want, String> {
    const IDENTITY: [&str; 7] = ["user_id", "userId", "updated_by", "更新者ID", "pc_name", "pcName", "端末名"];
    let mut odd: Vec<&str> =
        x.keys().map(String::as_str).filter(|k| !["categories", "dryRun"].contains(k) && !IDENTITY.contains(k)).collect();
    if !odd.is_empty() {
        odd.sort_unstable();
        return Err(format!("知らない項目です: {}", odd.join("、")));
    }
    let keys: Vec<String> = match x.get("categories") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => a.iter().map(crate::pyish::py_str_or_empty).collect(),
        Some(_) => return Err("categories は並びで指定してください".into()),
    };
    let unknown: Vec<&str> = keys.iter().map(String::as_str).filter(|k| !CATEGORIES.iter().any(|c| c.key == *k)).collect();
    if !unknown.is_empty() {
        return Err(format!("知らない種別です: {}", unknown.join("、")));
    }
    let dry = x.get("dryRun").and_then(|v| crate::flags::flag_of(v, crate::flags::OFF_WORDS)).unwrap_or(false);
    Ok(Want { keys, dry_run: dry, auto_only: false })
}

/// `GET /api/cleanup`。
pub fn survey_get(_ask: &Ask) -> Reply {
    answer(|at, pol| survey(at, pol, now(), &last()))
}

/// `POST /api/cleanup/run`。
pub fn run_post(ask: &Ask) -> Reply {
    if let Some(r) = denied("cleanup", "cleanup.cleanup_run") {
        return r;
    }
    match body_of(ask).map(|x| want_of(&x)) {
        Err(r) => r,
        Ok(Err(e)) => no(400, &e),
        Ok(Ok(want)) => answer(|at, pol| clean(at, pol, &want)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tree(PathBuf);

    impl Tree {
        fn new(tag: &str) -> Tree {
            let d = std::env::temp_dir().join(format!("wl-cleanup-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Tree(d)
        }
        fn put(&self, rel: &str, age_days: f64) {
            let p = self.0.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "x").unwrap();
            let t = SystemTime::now() - Duration::from_secs_f64(age_days * DAY_SEC);
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(t).unwrap();
        }
        fn places(&self) -> Places {
            let local = self.0.join("Local/WaveLog");
            Places {
                twins: twins_of(&local),
                work: local.join("work/cur"),
                db: self.0.join("app/db"),
                app: self.0.join("app"),
                visible: vec![],
                local,
            }
        }
        fn clean(&self, key: &str) -> Value {
            let want = Want { keys: if key.is_empty() { vec![] } else { vec![key.into()] }, ..Want::default() };
            run(&self.places(), &policy_of(&Map::new()), now(), &want)
        }
        fn has(&self, rel: &str) -> bool {
            self.0.join(rel).exists()
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const TWIN: &str = "Local/Packages/PythonSoftwareFoundation.Python.3.12_x/LocalCache/Local/WaveLog";

    #[test]
    fn 専用の写しの側も同じ決まりで掃除する() {
        let t = Tree::new("twin");
        for i in 0..5 {
            t.put(&format!("{TWIN}/backup/rne_extract/s/b{i}"), 20.0 + f64::from(i));
            t.put(&format!("Local/WaveLog/backup/rne_extract/s/b{i}"), 20.0 + f64::from(i));
        }
        t.put(&format!("{TWIN}/logs/app.log.1"), 30.0);
        t.put(&format!("{TWIN}/logs/app.log"), 30.0);
        t.put(&format!("{TWIN}/work/cur/a.db"), 30.0);
        t.put(&format!("{TWIN}/work/gone/a.db"), 30.0);
        t.put(&format!("{TWIN}/work/cur/cache/a.tmp"), 30.0);
        t.put(&format!("{TWIN}/pycache/p/a.pyc"), 30.0);
        t.put(&format!("{TWIN}/runtime/a.tmp"), 30.0);
        t.put("Local/Packages/Other.App_y/LocalCache/Local/Else/logs/app.log.1", 30.0);
        assert_eq!(t.places().twins.len(), 1, "WaveLog を持つパッケージだけ");
        let got = t.clean("");
        assert_eq!(got["removed"], 9, "{got}");
        for i in 0..5 {
            assert_eq!(t.has(&format!("{TWIN}/backup/rne_extract/s/b{i}")), i < 3, "b{i}: 控えは置き場ごとに新しい3世代を残す");
        }
        assert!(
            t.has(&format!("{TWIN}/logs/app.log")) && t.has(&format!("{TWIN}/work/cur/a.db")),
            "書いているログ・使っている作業フォルダ"
        );
        assert!(!t.has(&format!("{TWIN}/work/gone")) && !t.has(&format!("{TWIN}/runtime/a.tmp")));
        assert!(t.has("Local/Packages/Other.App_y/LocalCache/Local/Else/logs/app.log.1"), "ほかのアプリには触らない");
    }

    #[test]
    fn 共有へ届いていないマスタの変更を持つ作業フォルダは消さない() {
        let t = Tree::new("unpushed");
        t.put("Local/WaveLog/work/other/master.local.sqlite3", 90.0);
        t.put("Local/WaveLog/work/other/master.local.sqlite3.unpushed.json", 90.0);
        t.put("Local/WaveLog/work/aside/master.unpushed.20260101-000000.sqlite3", 90.0);
        t.put("Local/WaveLog/work/done/master.local.sqlite3", 90.0);
        assert_eq!(t.clean("work")["removed"], 1);
        assert!(t.has("Local/WaveLog/work/aside/master.unpushed.20260101-000000.sqlite3"), "食い違って逃がした控え");
        assert!(t.has("Local/WaveLog/work/other/master.local.sqlite3") && !t.has("Local/WaveLog/work/done"));
    }

    #[test]
    fn 空のフォルダはいちばん古い日に数えず_残す例は4件まで() {
        let t = Tree::new("empty");
        std::fs::create_dir_all(t.0.join("Local/WaveLog/work/empty")).unwrap();
        for i in 0..6 {
            t.put(&format!("Local/WaveLog/logs/a{i}.log"), 1.0);
        }
        let got = survey(&t.places(), &policy_of(&Map::new()), now(), &Last::default());
        let of = |k: &str| got["categories"].as_array().unwrap().iter().find(|c| c["key"] == k).unwrap().clone();
        assert_eq!((of("work")["removable"].clone(), of("work")["oldest"].clone()), (json!(1), Value::Null), "1970年と言わない");
        assert_eq!((of("logs")["kept"].clone(), of("logs")["keptExamples"].as_array().unwrap().len()), (json!(6), 4));
    }

    #[cfg(unix)]
    #[test]
    fn リンクの先へは入らない() {
        let t = Tree::new("link");
        t.put("outside/keep.db", 90.0);
        t.put("Local/WaveLog/work/cur/a", 1.0);
        std::os::unix::fs::symlink(t.0.join("outside"), t.0.join("Local/WaveLog/work/link")).unwrap();
        std::os::unix::fs::symlink(t.0.join("outside/keep.db"), t.0.join("Local/WaveLog/work/cur/b.tmp")).unwrap();
        assert_eq!(t.clean("")["removed"], 0);
        assert!(t.has("outside/keep.db"));
    }

    #[test]
    fn 本文の綴り違いは消す前に断る() {
        let of = |v: Value| want_of(v.as_object().unwrap()).map(|w| (w.keys, w.dry_run));
        assert_eq!(of(json!({})), Ok((vec![], false)));
        assert_eq!(of(json!({"categories": ["logs"], "dryRun": "しない", "user_id": "u"})), Ok((vec!["logs".into()], false)));
        assert_eq!(of(json!({"dryRun": true})), Ok((vec![], true)));
        assert_eq!(of(json!({"dryrun": true, "a": 1})), Err("知らない項目です: a、dryrun".into()));
        assert_eq!(of(json!({"categories": ["logs", "zz", 3]})), Err("知らない種別です: zz、3".into()));
        assert!(of(json!({"categories": "logs"})).unwrap_err().contains("並びで"), "字のまま受けると「全部」と読んでしまう");
    }
}
