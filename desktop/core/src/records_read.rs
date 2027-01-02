//! 測定記録（`[Web測定バックアップ]`）を読んで画面へ答える（§9.790）: 一覧の見出し・1件・全部・閲覧モードの一覧・実績のある設備・
//! ファイルごとの読み方・「写し直す」・帳票の左の木の日付と直。
//!
//! 約束:
//!   * **どのファイルを読むか**は[`crate::records_plan`]、行の読み方と合わせ方は[`crate::schedule_repo`]。ここは「いま」の材料を渡して答えの形にするだけ
//!   * 作業スケジュール（[`crate::plan_live`]）もここの[`merged_rows`]を読む。実績の答えを2つ持たない
//!   * 一覧を開く口は、答える前にほかの端末の元を確かめる（変わったファイルだけ写し直す・§9.618）
//!   * **読めなかったのを「記録が無い」と答えない**（§9.864）: 前に読めた分を使い、読めていない設備と理由を`unread`で添える
//!   * 変わっていないファイルは読み直さない（1件に測定値の全部が入っていて重い）。覚えるのは**いま読んでいるファイルの分だけ**

use crate::master_http::body_of;
use crate::pyish::{py_str_or_empty, py_strip};
use crate::schedule_calendar::{resolve_shift_info, Row};
use crate::{env, master, mirror, mirror_service, paths, records_plan, schedule_repo, Ask, Reply};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// 1回の問い合わせで日付を引く記録の数の上限。
const DATES_MAX: usize = 20_000;

// ---------------------------------------------------------------- どこに在るか
/// 測定データの置き場（道は字のまま。比べるのも答えるのも字なので）。
#[derive(Clone, Debug, Default)]
pub struct Where {
    /// 共有の置き場（設備ごとのフォルダの親）。決めていなければ `None`。
    pub share: Option<String>,
    /// 共有の設備ごとのファイル（置き場を決めていなければ空）。
    pub files: Vec<String>,
    /// この端末の測定データと、閲覧用の複製。
    pub meas: String,
    pub export: Option<String>,
    /// 写す対象（鍵・元）と、この端末が書いた（写さない）ファイル。
    pub targets: Vec<(String, String)>,
    pub written: HashSet<String>,
}

/// 鍵と元 → 読む写し（まだ無ければ `None`）。
pub type ReadCopy<'a> = &'a dyn Fn(&str, &str) -> Option<String>;

impl Where {
    pub fn paths(&self) -> Vec<String> {
        records_plan::paths_all(&self.files, Some(&self.meas), self.export.as_deref())
    }

    pub fn plan(&self, read: ReadCopy) -> Vec<(String, Option<String>)> {
        records_plan::read_plan(&self.paths(), &self.targets, &self.written, read)
    }
}

fn text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn live() -> Option<Where> {
    let root = env::root()?;
    let (share, export) = mirror_service::records_paths();
    let (files, targets, written) = mirror_service::service().records_inputs();
    Some(Where {
        share: share.as_deref().map(text),
        files: files.iter().map(|p| text(p)).collect(),
        meas: text(&crate::storage_layout::active(root).records),
        export: export.as_deref().map(text),
        targets: targets.iter().map(|(k, p)| (k.clone(), text(p))).collect(),
        written,
    })
}

fn live_copy() -> impl Fn(&str, &str) -> Option<String> {
    let view = mirror_service::read_view();
    move |key, remote| match &view {
        Some((cache, true)) => mirror::copied(cache, key, remote).map(|p| text(&p)),
        _ => Some(remote.to_string()),
    }
}

// ---------------------------------------------------------------- 行
pub(crate) type Rows = Arc<Vec<Value>>;
type Mark = (std::time::SystemTime, u64);

static SEEN: Mutex<Option<HashMap<String, (Mark, Rows)>>> = Mutex::new(None);
/// いま中身を読めていないファイル（道 → 理由）。読めたら消す。
static FAILED: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

fn failed() -> std::sync::MutexGuard<'static, BTreeMap<String, String>> {
    FAILED.lock().unwrap_or_else(|e| e.into_inner())
}

/// 覚えを捨てる。書いた直後は見かけ（更新時刻・大きさ）が同じことがあるので、書き手が呼ぶ。
pub fn forget(path: &Path) {
    WRITES.fetch_add(1, Ordering::Relaxed);
    *VERSION.lock().unwrap_or_else(|e| e.into_inner()) = None; // 数えてから捨てる（逆だと前の回数で覚え直されることがある）
    if let Some(m) = SEEN.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        m.remove(&text(path));
    }
}

/// この端末が書いた回数（見かけの同じ書込を見落とさない）。
static WRITES: AtomicU64 = AtomicU64::new(0);
/// 読めなかった回数（読めないあいだは、聞かれるたびに読み直す）。
static MISSES: AtomicU64 = AtomicU64::new(0);
static VERSION: Mutex<Option<(Instant, String)>> = Mutex::new(None);
/// 記録の版を覚えておく長さ（置き場を数え上げるのは、画面のパネルの数だけでなくこの間に1回）。
const VERSION_TTL: Duration = Duration::from_secs(20);

/// 記録の読みの版: 読むファイルの顔ぶれと見かけ・この端末の書いた回数。全件を比べずに「記録が変わったか」を知る。
/// ほかの端末の記録は最長[`VERSION_TTL`]遅れて気づく（この端末の書込はすぐ）。
pub fn version() -> String {
    let mut g = VERSION.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, v)) = g.as_ref().filter(|(at, _)| at.elapsed() < VERSION_TTL) {
        return v.clone();
    }
    let v = version_now();
    *g = Some((Instant::now(), v.clone()));
    v
}

/// [`version`] の、いま数え上げる版（一覧を開くときに使う）。
pub fn version_now() -> String {
    let mut v = WRITES.load(Ordering::Relaxed).to_string();
    for p in live().map(|w| w.plan(&live_copy())).unwrap_or_default().into_iter().filter_map(|(_, used)| used) {
        let m = std::fs::metadata(&p).ok();
        let t = m.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
        v.push_str(&format!("\n{p}|{}|{}", t.map_or(0, |t| t.as_nanos()), m.map_or(0, |m| m.len())));
    }
    if !failed().is_empty() {
        // 読めなかった答えを、ファイルの見かけが同じだからと使い回さない
        v.push_str(&format!("\n?{}", MISSES.load(Ordering::Relaxed)));
    }
    v
}

fn read_file(path: &str) -> Result<Vec<Value>, String> {
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI).map_err(|e| e.to_string())?;
    schedule_repo::backup_file_rows(&c)
}

/// 1ファイルの行。見かけが前と同じなら読み直さない（見かけが取れないときは覚えない）。
/// 無いファイルはいつも同じ空（自分では測らない端末に手元の記録は無い。毎回新しい空を返すと「変わった」と読まれる・§9.829）。
/// 読めなければ前に読めた分を返して[`FAILED`]へ控える（読めなかった空は覚えない）。
fn file_rows(path: &str) -> Rows {
    static NOTHING: OnceLock<Rows> = OnceLock::new();
    let nothing = || NOTHING.get_or_init(Rows::default).clone();
    let lock = || SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let before = lock().as_ref().and_then(|m| m.get(path)).cloned();
    let miss = |why: String| {
        MISSES.fetch_add(1, Ordering::Relaxed);
        failed().insert(path.to_string(), why);
        before.as_ref().map_or_else(nothing, |(_, rows)| rows.clone())
    };
    let mark = match std::fs::metadata(path) {
        Ok(m) => m.modified().ok().map(|t| (t, m.len())),
        // 共有が切れたときも OS は「無い」と答える。前に読めていて、フォルダごと見えないなら「無くなった」とは言えない
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if before.is_some() && !Path::new(path).parent().is_some_and(Path::exists) {
                return miss(e.to_string());
            }
            failed().remove(path);
            return nothing();
        }
        Err(_) => None,
    };
    if let Some((_, rows)) = before.as_ref().filter(|(old, _)| mark.as_ref() == Some(old)) {
        failed().remove(path);
        return rows.clone();
    }
    match read_file(path) {
        Ok(rows) => {
            let rows = Arc::new(rows);
            if let Some(k) = mark {
                lock().get_or_insert_with(HashMap::new).insert(path.to_string(), (k, rows.clone()));
            }
            failed().remove(path);
            rows
        }
        Err(why) => miss(why),
    }
}

/// 記録IDごとに新しい版を1件ずつ。
pub fn rows_of(w: &Where, read: ReadCopy) -> Vec<Value> {
    schedule_repo::merge_backup_rows(&sources_of(w, read))
}

/// いま読む先ごとの行（合わせる前）。変わっていないファイルは前と同じ物を返すので、同じ物かどうかで「変わったか」が分かる。
pub(crate) fn sources() -> Vec<(bool, Rows)> {
    live().map(|w| sources_of(&w, &live_copy())).unwrap_or_default()
}

/// 読む先のどれかが、まだ1度も写せていないか（前回の起動の写しも無い）。
pub(crate) fn uncopied() -> bool {
    live().is_some_and(|w| w.plan(&live_copy()).iter().any(|(_, used)| used.is_none()))
}

fn sources_of(w: &Where, read: ReadCopy) -> Vec<(bool, Rows)> {
    let plan = w.plan(read);
    let rows = records_plan::sources(&plan, w.share.as_deref(), &file_rows);
    // 写しは写すたびに名前が変わる。読まなくなったファイルの分を抱え続けない
    let using: HashSet<&str> = plan.iter().filter_map(|(_, u)| u.as_deref()).collect();
    if let Some(m) = SEEN.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        m.retain(|k, _| using.contains(k.as_str()));
    }
    failed().retain(|k, _| using.contains(k.as_str()));
    rows
}

/// この端末から見える測定記録の全部（作業スケジュール・換算係数もこれを読む）。
pub fn merged_rows() -> Vec<Value> {
    live().map(|w| rows_of(&w, &live_copy())).unwrap_or_default()
}

// ---------------------------------------------------------------- 答えの形
/// 一覧に添える「どこを読んだか」。
fn about(w: &Where, items: &[Value]) -> Map<String, Value> {
    let v = json!({"ok": true, "count": items.len(), "table_exists": !items.is_empty(), "meas_path": w.meas, "meas_paths": w.paths()});
    v.as_object().cloned().unwrap_or_default()
}

fn with_items(mut m: Map<String, Value>, items: Vec<Value>) -> Value {
    m.insert("items".into(), Value::Array(items));
    Value::Object(m)
}

/// 見出しだけの一覧（中身は開くときに1件ずつ取る。全件の中身を毎回運ぶと数MBになる）。
pub fn summary(w: &Where, mut items: Vec<Value>) -> Value {
    for r in &mut items {
        r.as_object_mut().map(|m| m.shift_remove("payload"));
    }
    let mut m = about(w, &items);
    m.insert("shared".into(), json!(w.share.is_some()));
    with_items(m, items)
}

pub fn list(w: &Where, items: Vec<Value>) -> Value {
    with_items(about(w, &items), items)
}

/// 閲覧・スケジュールモードの一覧。`configured`＝この端末の分のほかに読む先があるか（無ければ画面が置き場の案内を出す）。
pub fn list_view(w: &Where, items: Vec<Value>) -> Value {
    let mut m = about(w, &items);
    m.insert("shared".into(), json!(w.share.is_some()));
    m.insert("configured".into(), json!(w.share.is_some() || w.paths().len() > 1));
    with_items(m, items)
}

pub fn one(w: &Where, items: Vec<Value>, id: &str) -> Value {
    let any = !items.is_empty();
    let hit = items.into_iter().find(|r| r["id"] == id);
    json!({"ok": true, "item": hit, "table_exists": any, "meas_path": w.meas})
}

/// 実績が1件でもある設備と件数。**設備マスタと突き合わせない**——消した設備の実績も見られる必要がある。
pub fn equipments(items: &[Value]) -> Value {
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for name in items.iter().filter_map(|r| r["equipment"].as_str()).map(py_strip).filter(|n| !n.is_empty()) {
        *seen.entry(name).or_default() += 1;
    }
    json!({"ok": true, "items": seen.iter().map(|(n, c)| json!({"name": n, "count": c})).collect::<Vec<_>>()})
}

/// 共有の測定データの1ファイルごとの読み方（§9.619・共通設定の「置き場」の行）。`last`＝写す係の直近の結果（鍵→結果）。
/// `mine`＝この端末が書く（実物を読む）／`copied`＝写しを読む／`waiting`＝まだ写せていない（一覧に入らない）。
pub fn copy_report(w: &Where, read: ReadCopy, last: &Map<String, Value>) -> Vec<Value> {
    let plan: HashMap<String, Option<String>> = w.plan(read).into_iter().collect();
    let missed = failed().clone();
    let keys: HashMap<&str, &str> = w.targets.iter().map(|(k, p)| (p.as_str(), k.as_str())).collect();
    let row = |real: &String| {
        let s = keys.get(real.as_str()).and_then(|k| last.get(*k)).cloned().unwrap_or(Value::Null);
        let state = match keys.get(real.as_str()) {
            None => "mine",
            Some(_) if plan.get(real).is_none_or(Option::is_none) => "waiting",
            Some(_) => "copied",
        };
        let why = s.get("why").filter(|v| crate::pyish::truthy(v)).cloned().unwrap_or(Value::Null);
        let miss = plan.get(real).and_then(Option::as_ref).and_then(|used| missed.get(used));
        let (state, why) = miss.map_or((state, why), |m| ("waiting", why_unreadable(m)));
        let folder = Path::new(real).parent().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned());
        json!({"equipment": folder.unwrap_or_default(), "path": real, "state": state, "why": why,
               "reason": why.get("detail").cloned().unwrap_or(json!("")), "note": py_str_or_empty(&s["note"]), "at": s["at"]})
    };
    w.files.iter().map(row).collect()
}

/// 在るのに中身を読めないファイルの言い方（[`crate::mirror::explain`]と同じ形）。
fn why_unreadable(detail: &str) -> Value {
    json!({"kind": "unreadable", "say": "測定データのファイルの中身を読めません", "act": "自動で読み直します", "auto": true,
           "hint": "続くときは、そのファイルを書いた PC で一覧が開けるかを確かめてください。", "detail": detail})
}

/// 答えに入っていない（読めていない）設備と理由。全部読めていれば空。「無い」と答える前に、これが空かを見る。
pub fn unread(w: &Where, read: ReadCopy, last: &Map<String, Value>) -> Vec<Value> {
    let mut out: Vec<Value> = copy_report(w, read, last)
        .into_iter()
        .filter(|f| f["state"] == "waiting")
        .map(|f| match f["why"]["say"].as_str() {
            Some(say) => json!({"equipment": f["equipment"], "say": say}),
            None => json!({"equipment": f["equipment"], "say": "共有から写しています", "copying": true}),
        })
        .collect();
    if !w.files.contains(&w.meas) && failed().contains_key(&w.meas) {
        out.push(json!({"equipment": "この端末", "say": "測定データのファイルの中身を読めません"}));
    }
    out
}

/// いまの[`unread`]。読めているあいだは写しの控えを読みに行かない。
pub(crate) fn live_unread() -> Vec<Value> {
    if failed().is_empty() && !uncopied() {
        return Vec::new();
    }
    live().map(|w| unread(&w, &live_copy(), &last_copies())).unwrap_or_default()
}

/// この設備の数や一覧に入っていない記録（空の名前＝全部の設備）。数を答える口は、少ない数を正しい数に見せないよう必ずこれを添える。
pub(crate) fn missing(equipment: &str) -> Vec<Value> {
    let hit = |u: &Value| equipment.is_empty() || u["equipment"] == equipment || u["equipment"] == "この端末";
    live_unread().into_iter().filter(hit).collect()
}

/// 答えに`unread`を添える（全部読めていれば何も足さない）。画面は`WL.records.unreadText()`の1文で言う。
pub(crate) fn tell_missing(v: &mut Value, equipment: &str) {
    let unread = missing(equipment);
    if !unread.is_empty() {
        v["unread"] = Value::Array(unread);
    }
}

/// この設備の予定に添える注意（測定の記録を読めていなければ、完了・作業中が出ていないことがある）。読めていれば空。
pub(crate) fn plan_note(equipment: &str) -> String {
    missing(equipment).first().map_or(String::new(), |u| {
        format!(
            "測定の記録を読めていません（{}）。完了・作業中が、まだ「予定」のまま見えていることがあります。",
            u["say"].as_str().unwrap_or_default()
        )
    })
}

// ---------------------------------------------------------------- 日付と直
/// 代表時刻 → 太陽暦の日・現場歴の日・直（勤務形態マスタが決める・§9.195）。読めない時刻は全部空（今日で埋めない）。
pub fn date_shift(specific: &[Row], global: &[Row], at: &str) -> Result<Value, String> {
    let Some(t) = crate::schedule_state::parse_dt(at).ok().flatten() else {
        return Ok(json!({"calDate": null, "workDate": null, "shift": "", "shiftDayOffset": 0, "shiftOrder": null}));
    };
    let (name, off) = resolve_shift_info(specific, global, Some(t))?;
    let name = name.map(|n| py_str_or_empty(&n)).unwrap_or_default();
    let rows = if specific.is_empty() { global } else { specific };
    let order = rows.iter().position(|r| !name.is_empty() && r.get(2).is_some_and(|n| *n == name));
    Ok(json!({"calDate": t.date().to_string(), "workDate": (t + chrono::Duration::days(off)).date().to_string(),
              "shift": name, "shiftDayOffset": off, "shiftOrder": order}))
}

/// 帳票の左の木（§9.642）: 記録ごとの `{id, equipment, at}` → `{id: 日付と直}`。記録は端末の中（IndexedDB）にもあるので時刻は画面が送る。
fn dates(items: &[Value], shifts: &dyn Fn(&str) -> Vec<Row>) -> Result<Map<String, Value>, String> {
    let global = shifts("");
    let mut memo: HashMap<String, Vec<Row>> = HashMap::new();
    let mut out = Map::new();
    for it in items.iter().take(DATES_MAX) {
        let of = |k: &str| it.get(k).map(py_str_or_empty).unwrap_or_default();
        let (id, eq) = (of("id"), of("equipment"));
        if !id.is_empty() {
            let own = memo.entry(eq.clone()).or_insert_with(|| shifts(&eq));
            out.insert(id, date_shift(own, &global, &of("at"))?);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- 口
fn no(status: u16, error: impl Into<String>) -> Reply {
    Reply::json(status, &json!({"error": error.into()}))
}

/// 材料を読んで答える。**開いたその時の写しで答える**（ほかの端末の元が変わっていれば、そのファイルだけ写し直してから）。
fn answer(f: impl FnOnce(&Where, Vec<Value>) -> Value) -> Reply {
    if live().is_none() {
        return no(503, "アプリの置き場がまだ決まっていません。");
    }
    mirror_service::service().refresh_records(false);
    let w = live().unwrap_or_default();
    let items = rows_of(&w, &live_copy());
    let mut v = f(&w, items);
    tell_missing(&mut v, "");
    Reply::json(200, &v)
}

/// 1ファイルの「削除」の跡（§9.878・中身は運ばない）。`id`＝その記録だけ。表の無いファイルは空。
fn deleted_rows(path: &str, id: Option<&str>) -> Result<Vec<Value>, String> {
    use crate::records_store::DELETED;
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| e.to_string())?;
    if !master::has_table(&c, DELETED).map_err(|e| e.to_string())? {
        return Ok(Vec::new());
    }
    let sql = format!(
        "SELECT [記録ID],[ロット番号],[更新時刻ISO],[更新日時],[消した日時],[消した者ID],[消した端末],[共有からだけ] FROM [{DELETED}] \
         WHERE ?1 IS NULL OR [記録ID]=?1"
    );
    let row = |r: &rusqlite::Row| {
        let t = |i: usize| r.get::<_, Option<String>>(i).map(Option::unwrap_or_default);
        Ok(json!({"id": t(0)?, "lotNo": t(1)?, "record_updated_at": t(2)?, "updated_at": t(3)?, "at": t(4)?, "by": t(5)?, "pc": t(6)?,
                  "sharedOnly": r.get::<_, Option<i64>>(7)?.unwrap_or(0) != 0}))
    };
    let mut st = c.prepare(&sql).map_err(|e| e.to_string())?;
    let got = st.query_map([id], row).and_then(Iterator::collect).map_err(|e| e.to_string());
    got
}

/// 読む先の全部の「削除」の跡（記録IDごとに、いちばん後に消した1つ）。読めないファイルがあれば `null`（「消していない」と言い切らせない）。
fn deleted(w: &Where, id: Option<&str>) -> Value {
    let mut last: BTreeMap<String, Value> = BTreeMap::new();
    for path in w.plan(&live_copy()).into_iter().filter_map(|(_, used)| used).filter(|p| Path::new(p).exists()) {
        match deleted_rows(&path, id) {
            Ok(rows) => {
                for r in rows {
                    let e = last.entry(r["id"].as_str().unwrap_or_default().to_string()).or_insert(Value::Null);
                    if e["at"].as_str() <= r["at"].as_str() {
                        *e = r;
                    }
                }
            }
            Err(e) => {
                mirror_service::app_log(crate::mirror_state::Level::Warning, &format!("消した測定記録の跡({path})を読めませんでした: {e}"));
                return Value::Null;
            }
        }
    }
    last.into_values().collect()
}

/// `GET /api/measurement/backup/summary`。
pub fn summary_get(_ask: &Ask) -> Reply {
    answer(|w, items| {
        let mut v = summary(w, items);
        v["deleted"] = deleted(w, None);
        v
    })
}

/// `GET /api/measurement/backup/list`（IndexedDB が空の端末へ取り込む）。
pub fn list_get(_ask: &Ask) -> Reply {
    answer(list)
}

/// `GET /api/measurement/backup/list-view`。
pub fn list_view_get(_ask: &Ask) -> Reply {
    answer(list_view)
}

/// `GET /api/measurement/backup/get?id=…`。
pub fn one_get(ask: &Ask) -> Reply {
    let id = crate::query::get(ask.query, "id").unwrap_or_default();
    match py_strip(&id) {
        "" => no(400, "記録IDがありません。"),
        id => answer(|w, items| {
            let mut v = one(w, items, id);
            if v["item"].is_null() {
                v["deleted"] = deleted(w, Some(id));
            }
            v
        }),
    }
}

/// 1ファイルの控え。`table`＝別の PC の版と入れ替わった記録（`KEPT`・§9.867）か、消した記録（`DELETED`・§9.880）。
/// `id` を渡すとその記録の分を中身つきで。表の無いファイルは空。中身の無い行（空の記録を消した跡・§9.881）は、戻す物が無いので出さない。
fn kept_rows(path: &str, table: &str, id: Option<&str>) -> Result<Vec<Value>, String> {
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| e.to_string())?;
    if !master::has_table(&c, table).map_err(|e| e.to_string())? {
        return Ok(Vec::new());
    }
    // 答えの鍵と列。その表に無い列は空（確かめた日時は後から足した列・消した日時などは消した記録だけが持つ）
    const COLS: [(&str, &str); 18] = [
        ("id", "記録ID"),
        ("equipment", "設備"),
        ("lotNo", "ロット番号"),
        ("inspectionNo", "検査番号"),
        ("castingNo", "鋳造番号"),
        ("status", "状態"),
        ("by", "更新者ID"),
        ("pc", "更新端末名"),
        ("at", "更新時刻ISO"),
        ("keptAt", "控えた日時"),
        ("replacedBy", "取って代わった者ID"),
        ("replacedPc", "取って代わった端末"),
        ("settledAt", "確かめた日時"),
        ("deletedAt", "消した日時"),
        ("deletedBy", "消した者ID"),
        ("deletedPc", "消した端末"),
        ("codec", "圧縮形式"),
        ("payload", "ペイロード"),
    ];
    let have = crate::tables::column_names(&c, table).map_err(|f| f.msg)?;
    let cols = if id.is_some() { &COLS[..] } else { &COLS[..COLS.len() - 1] };
    let row = |r: &rusqlite::Row| {
        let of = |i: usize| r.get::<_, Option<String>>(i).map(|v| json!(v.unwrap_or_default()));
        cols.iter().enumerate().map(|(i, (k, _))| Ok((k.to_string(), of(i)?))).collect::<rusqlite::Result<Map<_, _>>>().map(Value::Object)
    };
    let names: Vec<String> = cols.iter().map(|(_, n)| if have.iter().any(|h| h == n) { format!("[{n}]") } else { "NULL".into() }).collect();
    let sql = format!(
        "SELECT {} FROM [{table}] WHERE (?1 IS NULL OR [記録ID]=?1) AND octet_length([ペイロード])>0 ORDER BY [更新時刻ISO] DESC",
        names.join(",")
    );
    let mut st = c.prepare(&sql).map_err(|e| e.to_string())?;
    let got = st.query_map([id], row).and_then(Iterator::collect).map_err(|e| e.to_string());
    got
}

/// `GET /api/measurement/backup/kept[?id=…]`: 控えの一覧（見出しだけ）と、1つの記録の控え（中身つき）。
/// 消した記録も、いまの記録が無いあいだは控えとして答える（§9.880）。読めない所が在れば`partial`（「控えは無い」と言い切らせない）。
pub fn kept_get(ask: &Ask) -> Reply {
    let id = crate::query::get(ask.query, "id").map(|v| py_strip(&v).to_string()).filter(|v| !v.is_empty());
    answer(|w, live| {
        use crate::records_store::{DELETED, KEPT};
        let live: HashSet<&str> = live.iter().filter_map(|x| x["id"].as_str()).collect();
        let (mut items, mut partial, mut seen) = (Vec::new(), false, HashSet::new());
        for path in w.plan(&live_copy()).into_iter().filter_map(|(_, used)| used).filter(|p| Path::new(p).exists()) {
            let gone = |r: &Value| r["deletedAt"] == "" || !r["id"].as_str().is_some_and(|i| live.contains(i));
            let both = kept_rows(&path, KEPT, id.as_deref()).and_then(|k| Ok([k, kept_rows(&path, DELETED, id.as_deref())?].concat()));
            match both {
                // 閲覧用の複製にも同じ控えが在る
                Ok(rows) => items
                    .extend(rows.into_iter().filter(|r| gone(r) && seen.insert(["id", "pc", "at", "deletedAt"].map(|k| r[k].to_string())))),
                Err(e) => {
                    partial = true;
                    mirror_service::app_log(crate::mirror_state::Level::Warning, &format!("測定記録の控え({path})を読めませんでした: {e}"));
                }
            }
        }
        json!({"ok": true, "items": items, "partial": partial})
    })
}

/// `GET /api/measurement/actuals/equipments`。
pub fn equipments_get(_ask: &Ask) -> Reply {
    answer(|_, items| equipments(&items))
}

/// 写す係の直近の結果（鍵 → 結果）。
fn last_copies() -> Map<String, Value> {
    env::root()
        .and_then(|r| mirror::load_state(&mirror::cache_dir(&paths::work_dir(r, &paths::std_env))))
        .and_then(|s| s.get("items").and_then(Value::as_object).cloned())
        .unwrap_or_default()
}

pub(crate) fn live_report() -> Vec<Value> {
    live().map(|w| copy_report(&w, &live_copy(), &last_copies())).unwrap_or_default()
}

/// `POST /api/measurement/records/recopy`（「写し直す」）。**業務データは1行も書かない**のでどのモードからも通す。手動の設定でも写す。
pub fn recopy_post(_ask: &Ask) -> Reply {
    let n = mirror_service::service().refresh_records(true);
    Reply::json(200, &json!({"ok": true, "updated": n, "files": live_report()}))
}

/// `POST /api/measurement/record-dates`。**読むだけ**（記録の数が多いので POST）。
pub fn dates_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let c = crate::datasource::dbs().and_then(|d| master::open(&d.master_path).ok());
    // 勤務体系を引けないときは直を当てずに日付だけ答える
    let shifts = |eq: &str| c.as_ref().and_then(|c| schedule_repo::shift_rows(c, &json!(eq)).ok()).unwrap_or_default();
    match dates(x.get("items").and_then(Value::as_array).map_or(&[], Vec::as_slice), &shifts) {
        Ok(d) => Reply::json(200, &json!({"ok": true, "dates": d})),
        Err(e) => no(500, format!("記録の日付と直を引けませんでした: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 読みの覚えは1つなので、置き場を作る試験は1本ずつ通す。
    static ONE: Mutex<()> = Mutex::new(());

    #[test]
    fn 変わっていないファイルは読み直さず_読まなくなった分は手放す() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("wl-recread-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (a, b) = (d.join("a.sqlite3"), d.join("b.sqlite3"));
        let put = |p: &Path, id: &str| {
            let c = Connection::open(p).unwrap();
            crate::records_store::ensure(&c).unwrap();
            c.execute("INSERT INTO [Web測定バックアップ] ([記録ID],[設備],[更新日時]) VALUES (?1,'LS4','2026-10-01 08:00:00')", [id])
                .unwrap();
        };
        put(&a, "1");
        put(&b, "2");
        let at = |export: Option<&Path>| Where { meas: text(&a), export: export.map(text), ..Where::default() };
        let raw = |_: &str, _: &str| None;
        assert_eq!(rows_of(&at(Some(&b)), &raw).len(), 2);
        let (first, again) = (file_rows(&text(&a)), file_rows(&text(&a)));
        assert!(Arc::ptr_eq(&first, &again), "同じ見かけなら同じ物を返す");
        put(&a, "3");
        assert_eq!(rows_of(&at(None), &raw).len(), 2, "変わったら読み直す（1と3・b は読まない）");
        assert!(!SEEN.lock().unwrap().as_ref().unwrap().contains_key(&text(&b)), "読まなくなったファイルの分は持たない");
        let none = text(&d.join("none.sqlite3"));
        assert!(Arc::ptr_eq(&file_rows(&none), &file_rows(&none)), "無いファイルも「変わっていない」と分かる");
        let held = file_rows(&text(&a));
        forget(&a);
        assert!(!Arc::ptr_eq(&held, &file_rows(&text(&a))), "書き手が知らせたら読み直す");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn 読めなかったのを無いと答えず_前に読めた分を使って名指しする() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("wl-recmiss-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let f = d.join("share/LS4/records.sqlite3");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        let c = Connection::open(&f).unwrap();
        crate::records_store::ensure(&c).unwrap();
        c.execute("INSERT INTO [Web測定バックアップ] ([記録ID],[設備],[更新日時]) VALUES ('1','LS4','2026-10-01 08:00:00')", []).unwrap();
        drop(c);
        let w = Where { files: vec![text(&f)], meas: text(&d.join("db/records.sqlite3")), ..Where::default() };
        let raw = |_: &str, p: &str| Some(p.to_string());
        let said = || unread(&w, &raw, &Map::new());
        assert_eq!((rows_of(&w, &raw).len(), said()), (1, vec![]));
        let good = std::fs::read(&f).unwrap();
        std::fs::write(&f, b"this is not a database at all, not even close").unwrap();
        assert_eq!(rows_of(&w, &raw).len(), 1, "前に読めた分を出す");
        assert_eq!(said()[0]["equipment"], "LS4");
        std::fs::write(&f, good).unwrap();
        assert_eq!((rows_of(&w, &raw).len(), said()), (1, vec![]), "読めたら言わない");
        std::fs::rename(d.join("share"), d.join("away")).unwrap();
        assert_eq!((rows_of(&w, &raw).len(), said().len()), (1, 1), "共有ごと見えないのは「無くなった」ではない");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        assert_eq!((rows_of(&w, &raw).len(), said()), (0, vec![]), "フォルダは在ってファイルだけ無い＝消えた");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn 勤務体系は設備ごとに1回だけ引く() {
        let calls = std::cell::RefCell::new(Vec::new());
        let shifts = |eq: &str| {
            calls.borrow_mut().push(eq.to_string());
            Vec::new()
        };
        let items: Vec<Value> = ["a", "b", "", "c"]
            .iter()
            .map(|i| json!({"id": i, "equipment": if *i == "c" { "LS5" } else { "LS4" }, "at": "2026-10-01T08:00:00"}))
            .chain([json!("字"), Value::Null])
            .collect();
        let got = dates(&items, &shifts).unwrap();
        assert_eq!(got.keys().collect::<Vec<_>>(), ["a", "b", "c"], "IDの無い物・形の違う物は飛ばす");
        assert_eq!(*calls.borrow(), ["", "LS4", "LS5"]);
        assert_eq!(got["a"]["calDate"], "2026-10-01");
    }
}
