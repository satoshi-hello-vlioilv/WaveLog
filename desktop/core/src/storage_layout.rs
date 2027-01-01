//! 「何がどこに置かれるか」（§9.267・§9.805。前は `backend/storage_layout.py`）。**画面はこの答えをそのまま並べる**。
//!
//! 置き場の設定の保存先は2つある: `config/local.json`（マスタ DB 自身の置き場を決める4つ。マスタの中には書けない）と、
//! パス設定マスタ（それ以外）。利用者から見れば同じ「置き場の設定」なので、1つの表で答え、どちらに保存するかは行（`store`）が言う。
//!
//! 守ること:
//!   * 保存した値（`saved`）と効いている値（`active`）を混ぜない。混ぜると、画面の往復だけで値が焼き付く（§9.250）
//!   * `path` は「これから効く値」。直すのも作るのもこちら（再起動しないと作れない、では操作を妨げる）
//!   * 在るか（`exists`）は3値。確かめられなかった（`null`）を「無い」と読まない
//!   * `config/local.json` は受け付ける鍵を限り、書く前に控える。**デモ中は書かない**（読んだ値がデモの置き場なので、
//!     書くと本物の設定がデモを指したまま残る）

use crate::datasource::{self, Dbs, PURPOSE_SCHEDULE};
use crate::master_http::{body_of, denied};
use crate::mirror_service::app_log;
use crate::mirror_state::Level;
use crate::paths::{self, std_env, Source};
use crate::pyish::{py_str_or_empty, py_strip};
use crate::storage_calc::{is_absolute, kind_of, same_root, trim_trailing, validate_local_config, why_not_absolute, PATH_KEYS};
use crate::{atomic_io, env, master, path_config_read as pc, plan_prep, Ask, Reply};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const LOCAL_KEYS: [&str; 4] = [PATH_KEYS[0], PATH_KEYS[1], PATH_KEYS[2], "master_share_mode"];

pub(crate) fn text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

// ---------------------------------------------------------------- いま効いている置き場
/// このプロセスで効いている置き場。設定は起動のときに1回だけ効くので、最初に1回だけ決める（保存しただけの値はまだ効いていない）。
pub struct Active {
    pub master: PathBuf,
    /// 共有に置いたマスタなら、この端末の写し
    pub mirror: Option<PathBuf>,
    pub records: PathBuf,
    /// 起動のときに `config/local.json` を読めなかった理由（既定の置き場で動いている・§9.902）
    pub problem: Option<String>,
}

pub fn active(root: &Path) -> &'static Active {
    static A: OnceLock<Active> = OnceLock::new();
    A.get_or_init(|| {
        let master = paths::master_db_file(root, &std_env);
        Active {
            mirror: master::mirror_of(root, &std_env, &master),
            master,
            records: crate::plan_live::meas_db(root),
            problem: paths::load_local_config(root).error,
        }
    })
}

/// 起動のときに決めておく（あとから `config/local.json` を書き換えても「いま」が動かないように）。
pub fn start() {
    if let Some(why) = env::root().and_then(|root| active(root).problem.as_deref()) {
        app_log(Level::Warning, &format!("この PC の設定を読めないため、既定の置き場で動きます: {why}"));
    }
}

/// 画面が起動のときに1回言う理由。**この PC の人にだけ**答える（ブラウザの人は、ここの設定を直せない）。
pub fn problem() -> Option<&'static str> {
    if crate::peer::now().is_some() {
        return None;
    }
    active(env::root()?).problem.as_deref()
}

/// 在るか。確かめられなければ `None`（共有が応えない等）。
pub(crate) fn exists_of(path: &Path) -> Option<bool> {
    if path.as_os_str().is_empty() {
        return None;
    }
    match path.try_exists() {
        Ok(found) => Some(found),
        Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => Some(false),
        Err(e) => {
            app_log(Level::Warning, &format!("存在確認に失敗しました(共有の応答不良の可能性): {} ({e})", path.display()));
            None
        }
    }
}

// ---------------------------------------------------------------- 表の1行
/// 1行の材料。`path` は**このプロセスで効いている値**。
struct Spec<'a> {
    key: &'a str,
    group: &'a str,
    label: &'a str,
    what: &'a str,
    path: String,
    store: &'a str,
    field: String,
    mode: &'a str,
    when: &'a str,
    editable: bool,
    creatable: bool,
    from: String,
    note: String,
    retired: String,
    jump: &'a str,
    section: &'a str,
}

impl Default for Spec<'_> {
    fn default() -> Self {
        Spec {
            key: "",
            group: "",
            label: "",
            what: "",
            path: String::new(),
            store: "path-master",
            field: String::new(),
            mode: "dir",
            when: "restart",
            editable: true,
            creatable: true,
            from: String::new(),
            note: String::new(),
            retired: String::new(),
            jump: "",
            section: "",
        }
    }
}

/// 表を組み立てる材料（保存した値の2つの置き場）。マスタは1回だけ読む。
struct Saved {
    local: Map<String, Value>,
    cfg: Map<String, Value>,
}

impl Saved {
    fn of(&self, field: &str, store: &str) -> String {
        let from = if store == "local-json" { &self.local } else { &self.cfg };
        from.get(field).map(py_str_or_empty).unwrap_or_default()
    }

    /// 保存した値から解決した「これから効く置き場」。綴りの解釈は本体と同じ道を通す（フォルダで書いてよい・環境変数は展開する）。
    fn planned(&self, key: &str, saved: &str, active: &str) -> String {
        if saved.is_empty() {
            return active.to_string();
        }
        let raw = paths::expand_path(saved, &std_env);
        let file = match key {
            "schedule" => "schedule.sqlite3",
            "master" => "master.sqlite3",
            "recordsLocal" => "records.sqlite3",
            _ if raw.is_empty() => return saved.to_string(),
            _ => return raw,
        };
        paths::resolve_db_file(&raw, file).map(|p| text(&p)).unwrap_or_default()
    }

    fn row(&self, s: Spec) -> Value {
        let saved = self.of(&s.field, s.store);
        let path = self.planned(s.key, &saved, &s.path);
        let shown = if path.is_empty() { &s.path } else { &path };
        json!({"key": s.key, "group": s.group, "label": s.label, "what": s.what, "path": path, "active": s.path,
               "pending": path != s.path, "kind": kind_of(shown), "exists": exists_of(Path::new(shown)), "store": s.store,
               "field": s.field, "saved": saved, "mode": s.mode, "when": s.when, "editable": s.editable, "creatable": s.creatable,
               "from": s.from, "note": s.note, "retired": s.retired, "jump": s.jump, "section": s.section})
    }
}

fn some(v: &str) -> bool {
    !v.is_empty()
}

/// この端末の中（マスタ・この端末の測定データ・作り直せるファイル）。
fn terminal_rows(root: &Path, s: &Saved) -> Vec<Value> {
    let a = active(root);
    let by_dir = if some(&s.of("db_dir", "local-json")) { "db_dir" } else { "既定" };
    let from = match paths::setting(root, "master_db_path").1 {
        Source::Local => "master_db_path",
        Source::Seed => "共有の置き場から渡された設定（install.json）",
        Source::Default => "既定の共有の置き場",
        Source::None => by_dir,
    };
    let note = if a.mirror.is_some() {
        "共有で動いています。書くときは順番待ち（ロック→取り直し→反映）を通り、読むのはこの端末の写しからです。"
    } else {
        "この端末の中だけです。共有フォルダへ移すと、書き込みが重ならないよう順番待ちを通る形で動きます。"
    };
    let mut master = s.row(Spec {
        key: "master",
        group: "terminal",
        label: "マスタ",
        what: "設定・マスタの全部（master.sqlite3）",
        path: text(&a.master),
        store: "local-json",
        field: "master_db_path".into(),
        mode: "file",
        from: from.into(),
        note: note.into(),
        ..Spec::default()
    });
    master["shared"] = json!(a.mirror.is_some());
    if let Some(m) = &a.mirror {
        master["mirror"] = json!(text(m));
    }
    let records = s.row(Spec {
        key: "recordsLocal",
        group: "terminal",
        label: "測定データ（この端末）",
        what: "この端末で測ったぶんの控え（records.sqlite3）",
        path: text(&a.records),
        store: "local-json",
        field: "records_db_path".into(),
        mode: "file",
        from: if some(&s.of("records_db_path", "local-json")) { "records_db_path" } else { by_dir }.into(),
        note: "共有の置き場を決めても、書けなかったときの逃げ場としてここは残ります。".into(),
        ..Spec::default()
    });
    let why = paths::work_dir_reason(root, &std_env);
    let work = s.row(Spec {
        key: "work",
        group: "terminal",
        label: "作り直せるファイル",
        what: "共有からの写し・作業コピー・バイトコード",
        path: text(&paths::work_dir(root, &std_env)),
        store: "auto",
        editable: false,
        creatable: false,
        when: "live",
        note: if why.is_empty() {
            "データの置き場がそのまま使われています（手元なので逃がす必要がありません）。".into()
        } else {
            why
        },
        ..Spec::default()
    });
    vec![master, records, work]
}

/// みんなで使う（作業予定・測定データ・役目を終えた閲覧用の複製）。
fn share_rows(d: &Dbs, s: &Saved) -> Vec<Value> {
    let live = |k: &str| pc::static_path(d, k);
    // 一言は「これから効く値」で書く（保存した直後に「まだ設定されていません」と出して、いま入れた値を否定しない）
    let place = plan_prep::place().and_then(|p| p.shared).map(|p| text(&p)).unwrap_or_default();
    let saved = some(&s.of("schedule_share_path", "path-master"));
    let by_setting = saved || some(&live("schedule_share_path"));
    let schedule = s.row(Spec {
        key: "schedule",
        group: "share",
        label: "作業予定",
        what: "みんなで使う予定表（schedule.sqlite3）",
        field: "schedule_share_path".into(),
        from: match (by_setting, place.is_empty()) {
            (true, _) => "パス設定",
            (_, false) => "データソースの役割「スケジュール」",
            _ => "未設定",
        }
        .into(),
        note: if saved || some(&place) { "" } else { "まだ設定されていません（スケジュール機能は無効です）。" }.into(),
        path: place,
        ..Spec::default()
    });
    let share = live("records_share_dir");
    let saved = some(&s.of("records_share_dir", "path-master"));
    let mut records = s.row(Spec {
        key: "recordsShare",
        group: "share",
        label: "測定データ（共有）",
        what: "設備ごとのフォルダ（<設備>\\records.sqlite3）",
        field: "records_share_dir".into(),
        from: if saved { "パス設定" } else { "未設定" }.into(),
        note: if saved || some(&share) {
            ""
        } else {
            "まだこの端末の中だけです。置き場を決めると設備ごとに分けて置けます。"
        }
        .into(),
        path: share.clone(),
        ..Spec::default()
    });
    // 写せないファイルは一覧に入らないので、どれがなぜかを行が言う（§9.619）
    records["files"] = json!(crate::records_read::live_report());
    // 測定データを共有へ置く設定なら、閲覧用の複製は要らない（写す側の `records_export` も同じ条件で写さない）
    let retired = if share.is_empty() {
        String::new()
    } else {
        format!(
            "測定データは設備ごとに共有へ置く設定になっているため、閲覧用の複製は使いません（{share}）。閲覧端末はそちらを直接読みます。"
        )
    };
    let export = s.row(Spec {
        key: "export",
        group: "share",
        label: "閲覧用の複製",
        what: "測定データを丸ごと写す先（役目を終えました）",
        path: live("records_backup_export_path"),
        field: "records_backup_export_path".into(),
        editable: retired.is_empty(),
        creatable: retired.is_empty(),
        note: if retired.is_empty() {
            "測定データの共有の置き場を決めると、この複製は要らなくなります。".into()
        } else {
            retired.clone()
        },
        retired,
        ..Spec::default()
    });
    vec![schedule, records, export]
}

/// 読むだけ（参照データと RNE 資材）。直す欄は別の画面が持つ（同じ設定を2画面に置かない）。
fn read_rows(root: &Path, d: &Dbs, s: &Saved) -> Vec<Value> {
    let sources = d.entries.iter().filter(|(_, e)| e["role"] == "readonly" && e["purpose"] != PURPOSE_SCHEDULE).map(|(key, e)| {
        let label = Some(py_str_or_empty(&e["label"])).filter(|l| !l.is_empty()).unwrap_or_else(|| key.clone());
        s.row(Spec {
            key: &format!("src:{key}"),
            group: "read",
            label: &label,
            what: "読むだけの参照データ",
            path: py_str_or_empty(&e["path"]),
            field: datasource::override_key(key),
            mode: "file",
            editable: false,
            creatable: false,
            jump: "dataSource",
            note: "読み込み先は「データ接続」のカードから直します（同じ設定を2画面に置かないため）。".into(),
            ..Spec::default()
        })
    });
    let mut out: Vec<Value> = sources.collect();
    out.push(s.row(Spec {
        key: "rneAssets",
        group: "read",
        label: "RNE資材",
        what: "RNEファイルと symnavim.conf の置き場",
        path: text(&pc::assets_dir(root, &s.cfg)),
        field: "rne_assets_dir".into(),
        when: "live",
        editable: false,
        creatable: false,
        section: "rne",
        note: "読み込み先は「RNE抽出」の節で直します。".into(),
        ..Spec::default()
    }));
    out
}

// ---------------------------------------------------------------- config/local.json の4つの欄
/// 値と説明と優先順位（個別の指定 → db_dir → 既定）。**優先順位はここが言う**。
fn local_fields(root: &Path, s: &Saved) -> Vec<Value> {
    let a = active(root);
    let app_db = root.join("db");
    let field = |key: &str, label: &str, mode: &str, effective: String, default: String, what: &str, hint: &str| {
        let value = s.of(key, "local-json");
        let mut f = json!({"key": key, "label": label, "mode": mode, "value": value, "effective": effective, "default": default,
                           "what": what, "hint": hint});
        if mode != "choice" {
            // 変数で書いてあるときは展開した姿も出す（書いた物と効く物が違う）
            let got = paths::expand_path(&value, &std_env);
            f["expanded"] = json!(if got == value { String::new() } else { got });
        }
        f
    };
    let mut mode = field(
        "master_share_mode",
        "マスタの書込サイクル",
        "choice",
        master::share_mode(root).into(),
        "auto".into(),
        "マスタを共有に置いたときの守り方",
        "auto は「置き場がUNC／クラウド同期フォルダなら順番待ちを通す」です。手元に置いている端末では何も起きません。",
    );
    mode["choices"] = json!([
        ["", "（既定）auto: 置き場の綴りで決める"],
        ["auto", "auto: 置き場の綴りで決める"],
        ["on", "on: 常に順番待ちを通す"],
        ["off", "off: 常に直に書く"]
    ]);
    vec![
        field(
            "db_dir",
            "この端末のDBフォルダ（まとめて指定）",
            "dir",
            text(&paths::db_dir(root, &std_env)),
            text(&app_db),
            "この端末が持つ2つのDBファイル（master.sqlite3 / records.sqlite3）を置くフォルダ",
            "**作業用のコピー置き場ではありません**——写しや作業コピーの置き場は「作り直せるファイル」で、アプリが決めます（設定は要りません）。空欄ならアプリの中の db フォルダ。「マスタ」「測定データ（この端末）」で個別に指定した側が優先されます。`%LOCALAPPDATA%\\WaveLog` のように環境変数でも書けます。",
        ),
        field(
            "master_db_path",
            "マスタDBだけ別の場所へ",
            "file",
            text(&a.master),
            text(&app_db.join("master.sqlite3")),
            "master.sqlite3（設定・マスタの全部）",
            "**ファイル名まで**指定します（フォルダではありません）。共有フォルダを指定すると、書込は順番待ちを通り、読みはこの端末の写しからになります。",
        ),
        field(
            "records_db_path",
            "records.sqlite3 だけ別の場所へ",
            "file",
            text(&a.records),
            text(&app_db.join("records.sqlite3")),
            "records.sqlite3（この端末で測ったぶんの控え）",
            "**ファイル名まで**指定します（フォルダではありません）。みんなで見る測定データの置き場は**これではありません**——「みんなで使う」の群の「測定データ（共有）」のほうです。**ふつうは空欄でかまいません。**",
        ),
        mode,
    ]
}

pub fn local_config_path(root: &Path) -> PathBuf {
    root.join("config").join("local.json")
}

fn layout(root: &Path, d: &Dbs) -> Value {
    let read = paths::load_local_config(root);
    let s = Saved { local: read.values, cfg: master::path_config_at(&d.master_path) };
    let mut items = terminal_rows(root, &s);
    items.extend(share_rows(d, &s));
    items.extend(read_rows(root, d, &s));
    let on_share: Vec<&Value> = items.iter().filter(|x| x["kind"] == "network" || x["kind"] == "cloud").map(|x| &x["key"]).collect();
    let kept = Some(beside(&local_config_path(root), KEPT)).filter(|p| read.error.is_some() && p.is_file());
    json!({"sameRoot": same_root(&items), "localConfig": local_fields(root, &s), "localConfigPath": text(&local_config_path(root)),
           // 読めなかったことを黙らない（書いた設定が1つも効いていないのに「既定のまま」に見える・§9.271）
           "localConfigError": read.error.unwrap_or_default(), "localConfigBackup": kept.map(|p| text(&p)).unwrap_or_default(), "onShare": on_share, "items": items})
}

// ---------------------------------------------------------------- config/local.json を書く
/// `config/local.json` を書き換える → (書いた内容, 控えのパス)。送られなかった鍵は触らず、空文字は鍵ごと消す（既定へ戻す）。
pub fn save_local_config(path: &Path, current: Map<String, Value>, updates: &[(String, Value)]) -> Result<(Value, String), Stop> {
    let values = validate_local_config(updates, &std_env).map_err(Stop::Refused)?;
    let mut next = current;
    for (k, v) in values {
        if v.as_str().is_some_and(|s| !s.is_empty()) {
            next.insert(k, v);
        } else {
            next.shift_remove(&k);
        }
    }
    write_local(path, next)
}

/// この PC だけの設定を1つ書く（空文字は鍵ごと消す）。値の確かめは、その設定の持ち主がしてから呼ぶ。
pub fn put_local(root: &Path, key: &str, value: Value) -> Result<(), Stop> {
    let read = paths::load_local_config(root);
    if let Some(e) = read.error {
        return Err(Stop::Failed(format!("config/local.json を読めないので、書き換えません: {e}")));
    }
    let mut next = read.values;
    if value == "" {
        next.shift_remove(key);
    } else {
        next.insert(key.into(), value);
    }
    write_local(&local_config_path(root), next).map(|_| ())
}

/// 読める中身の控え（1つ前）の名前の終わり。
const KEPT: &str = ".bak";

fn beside(path: &Path, tail: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(tail);
    name.into()
}

fn write_local(path: &Path, next: Map<String, Value>) -> Result<(Value, String), Stop> {
    let next = Value::Object(next);
    // 書く前に控える。壊れた local.json は起動を止めうるので、1つ前へ戻す道を残す（控えられなくても保存は続ける）。
    // いまの中身が読めないときは別の名前へ。読める控えを、読めない中身で消さない（§9.902）
    let backup = beside(path, if paths::read_config(path).error.is_none() { KEPT } else { ".broken" });
    let kept = path.exists() && std::fs::copy(path, &backup).is_ok();
    let write = || -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        atomic_io::put(path, format!("{}\n", serde_json::to_string_pretty(&next)?))
    };
    write().map_err(|e| Stop::Failed(format!("config/local.json を書けませんでした: {e}")))?;
    Ok((next, if kept { text(&backup) } else { String::new() }))
}

// ---------------------------------------------------------------- 無ければ作る（作る前に下見を返す）
/// 断り（400）と失敗（500）。
#[derive(Debug)]
pub enum Stop {
    Refused(String),
    Failed(String),
}

/// 作ることになるフォルダを上から順に（在る物・確かめられない物で止まる）。
fn missing_chain(path: &Path) -> Vec<String> {
    let mut out: Vec<String> = path.ancestors().take(64).take_while(|p| exists_of(p) == Some(false)).map(text).collect();
    out.reverse();
    out
}

/// 空の SQLite を作る。**ヘッダまで書かせる**（0バイトのファイルは、写し損ねた残骸と見分けが付かない）。表は作らない。
fn blank_sqlite(path: &Path) -> rusqlite::Result<()> {
    rusqlite::Connection::open(path)?.execute_batch("PRAGMA user_version=0")
}

/// 置き場を用意する。`apply` が偽なら**下見だけ**（1つも作らない）。`mode` が `file` ならフォルダと空のファイル。
pub fn prepare_path(raw: &str, mode: &str, apply: bool) -> Result<Value, Stop> {
    let written = py_strip(raw);
    if written.is_empty() {
        return Err(Stop::Refused("先に置き場を決めてください（空欄です）。".into()));
    }
    // 先に環境変数を展開する（変数で書いた端末でも作れるように・§9.271）
    let shown = paths::expand_path(written, &std_env);
    if !is_absolute(&shown) {
        return Err(Stop::Refused(format!("絶対パスで指定してください{}。", why_not_absolute(written, &shown))));
    }
    let target = paths::normal(trim_trailing(&shown));
    let file = mode == "file";
    let folder = if file { target.parent().unwrap_or(Path::new("")).to_path_buf() } else { target.clone() };
    let dirs = missing_chain(&folder);
    let have = file && exists_of(&target) == Some(true);
    let mut plan = json!({"path": text(&target), "mode": mode, "dirs": dirs, "file": if file && !have { text(&target) } else { String::new() },
                          "already": dirs.is_empty() && (!file || have), "kind": kind_of(&text(&target)), "apply": apply});
    if !apply {
        return Ok(plan);
    }
    let failed = |what: &str, p: &Path, e: String| Stop::Refused(format!("{what}を作れませんでした: {}\n{e}", p.display()));
    std::fs::create_dir_all(&folder).map_err(|e| failed("フォルダ", &folder, e.to_string()))?;
    if file && !have {
        let low = text(&target).to_lowercase();
        let made = if paths::DB_FILE_SUFFIXES.iter().any(|s| low.ends_with(s)) {
            blank_sqlite(&target).map_err(|e| e.to_string())
        } else {
            std::fs::OpenOptions::new().create(true).append(true).open(&target).map(|_| ()).map_err(|e| e.to_string())
        };
        made.map_err(|e| failed("ファイル", &target, e))?;
    }
    // 作れても書けない共有があるので、書けるかまで確かめる
    let probe = folder.join(".wavelog-write-test");
    match std::fs::write(&probe, b"") {
        Ok(()) => {
            atomic_io::unlink(&probe, 0.0, true);
            plan["writable"] = json!(true);
        }
        Err(e) => {
            plan["writable"] = json!(false);
            plan["writeError"] = json!(e.to_string());
        }
    }
    plan["done"] = json!(true);
    Ok(plan)
}

// ---------------------------------------------------------------- 口
fn no(status: u16, error: impl Into<String>) -> Reply {
    Reply::json(status, &json!({"error": error.into()}))
}

fn stopped(s: Stop) -> Reply {
    match s {
        Stop::Refused(t) => no(400, t),
        Stop::Failed(t) => {
            app_log(Level::Warning, &t);
            no(500, t)
        }
    }
}

fn ground() -> Result<(&'static Path, &'static Dbs), Reply> {
    env::root().zip(datasource::dbs()).ok_or_else(|| no(503, "アプリの置き場がまだ決まっていません。"))
}

/// `GET /api/storage-layout`。
pub fn layout_get(_ask: &Ask) -> Reply {
    let (root, d) = match ground() {
        Ok(g) => g,
        Err(r) => return r,
    };
    let mut out = layout(root, d);
    out["ok"] = json!(true);
    Reply::json(200, &out)
}

/// `POST /api/storage-layout/local-config`。効くのは次の起動から（起動のときに1回だけ読む値なので、それも答える）。
pub fn local_config_post(ask: &Ask) -> Reply {
    if let Some(r) = denied("path_config", "path_config.storage_layout_local_config") {
        return r;
    }
    let (x, (root, d)) = match body_of(ask).and_then(|x| Ok((x, ground()?))) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let updates: Vec<(String, Value)> = LOCAL_KEYS.iter().filter_map(|k| Some(((*k).to_string(), x.get(*k)?.clone()))).collect();
    if updates.is_empty() {
        return no(400, "変える項目がありません。");
    }
    if paths::demo_active() {
        return no(
            400,
            "デモモード中は、この PC の置き場（config/local.json）を変えられません。デモを終わって実データに戻ってから変えてください。",
        );
    }
    active(root); // 書き換える前に「いま効いている置き場」を決めておく
    let path = local_config_path(root);
    let (values, backup) = match save_local_config(&path, paths::load_local_config(root).values, &updates) {
        Ok(v) => v,
        Err(s) => return stopped(s),
    };
    let names: Vec<&str> = updates.iter().map(|(k, _)| k.as_str()).collect();
    app_log(Level::Info, &format!("config/local.json を更新しました: {}", names.join("・")));
    Reply::json(
        200,
        &json!({"ok": true, "values": values, "backup": backup, "path": text(&path), "restartRequired": true, "layout": layout(root, d)}),
    )
}

/// `POST /api/storage-layout/prepare`。既定は下見で、`apply` を送って初めて作る。
pub fn prepare_post(ask: &Ask) -> Reply {
    if let Some(r) = denied("path_config", "path_config.storage_layout_prepare") {
        return r;
    }
    let x = match body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let of = |k: &str| x.get(k).map(py_str_or_empty).map(|s| py_strip(&s).to_string()).unwrap_or_default();
    let mode = Some(of("mode")).filter(|m| !m.is_empty()).unwrap_or_else(|| "dir".into());
    let apply = x.get("apply").and_then(|v| crate::flags::flag_of(v, crate::flags::OFF_WORDS)).unwrap_or(false);
    match prepare_path(&of("path"), &mode, apply) {
        Ok(plan) => Reply::json(200, &json!({"ok": true, "plan": plan})),
        Err(s) => stopped(s),
    }
}
