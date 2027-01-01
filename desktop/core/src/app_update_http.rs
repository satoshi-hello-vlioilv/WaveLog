//! アプリの更新の口（§9.555〜§9.610・§9.800）: 置き場を決める・届くかを見る・進み具合・知らせ・画面の6本とハートビートの1本。
//! 置き場の中を読む・書くのは [`crate::app_update`]。
//!
//! 約束:
//!   * 版を置く・配る・消す・札を付けるのは**開発者・メンテナンス者だけ**（`role_can('app:release')`）——全 PC の中身が入れ替わる操作
//!   * **デモモードの間は書かない**（置き場は本物の共有。デモの操作が全 PC に届かないようにする）
//!   * ハートビートは共有を待たない。裏で読んだ前の答えを返し、古ければ裏で読み直す

use crate::app_update::{self as au, CONFIG_KEY, MIRROR, ORIGIN_INSTALL, ORIGIN_KEY};
use crate::master_http::{body_of, denied, known_only};
use crate::mirror_state::Level;
use crate::roles::{role_can, DEFAULT};
use crate::{paths, Ask, Reply};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

/// 共有に届くかを確かめる長さ。届かない UNC は OS が数十秒待たせることがある（画面を止めない）。
const REACH: Duration = Duration::from_secs(3);
/// 控えを確かめ直す間隔（マスタを開くのはこの間隔に1回だけ）。
const REMEMBER_EVERY: Duration = Duration::from_secs(600);
/// 知らせを読み直す間隔（ハートビートごとに共有を読みに行かない）。
const NOTICE_EVERY: Duration = Duration::from_secs(60);

fn held<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------- 置き場を決める

/// 窓の読む控え。
pub fn mirror_path(root: &Path) -> PathBuf {
    root.join("config").join(MIRROR)
}

fn mirror(root: &Path) -> Value {
    std::fs::read(mirror_path(root))
        .ok()
        .and_then(|b| serde_json::from_slice(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)).ok())
        .unwrap_or_default()
}

fn dir_in(v: Option<&Value>) -> String {
    v.map(crate::pyish::py_str_or_empty).unwrap_or_default().trim().to_string()
}

/// 控えが持つ「この PC を入れた元」の置き場（印 `from=install` があるときだけ・無ければ空）。
fn origin(root: &Path) -> String {
    let m = mirror(root);
    if m[ORIGIN_KEY] == json!(ORIGIN_INSTALL) {
        dir_in(m.get(CONFIG_KEY))
    } else {
        String::new()
    }
}

/// 共有の設定（パス設定マスタの `update_dir`）。デモモードの間はデモのマスタしか見えないので、控えの値を使う。
fn shared_value(root: &Path) -> String {
    if paths::demo_active() {
        let m = mirror(root);
        return if m[ORIGIN_KEY].is_null() { dir_in(m.get(CONFIG_KEY)) } else { String::new() };
    }
    dir_in(crate::master::path_config(root, &paths::std_env).get(CONFIG_KEY))
}

/// → (置き場, 出どころ)。順は この PC の `config/local.json`（`local`）→ 共有の設定（`shared`）→ この PC を入れた元（`install`）→
/// 既定（`default`）。窓の `update.rs` も同じ順（共有の設定は控えから読む）。
pub fn dir_choice(root: &Path, shared: &str) -> (PathBuf, &'static str) {
    let local = dir_in(paths::load_local_config(root).values.get(CONFIG_KEY));
    for (v, from) in [(local, "local"), (shared.to_string(), "shared"), (origin(root), "install")] {
        if !v.is_empty() {
            return (paths::normal(&paths::expand_path(&v, &paths::std_env)), from);
        }
    }
    (PathBuf::from(au::DEFAULT_DIR), "default")
}

/// 共有の設定を窓の読む控えへ写す。**変わったときだけ書く**。窓は次の起動からこの値を読む。→ 書いたか。
pub fn remember(root: &Path, shared: &str) -> bool {
    if shared.is_empty() && !origin(root).is_empty() {
        return false; // 入れた元の控えは、共有の設定が決まるまで残す
    }
    let at = mirror_path(root);
    let want = json!({ CONFIG_KEY: shared });
    if at.exists() && mirror(root) == want {
        return false;
    }
    if shared.is_empty() && !at.exists() {
        return false; // 覚えることが無い（窓は既定を読む）——空の控えを作らない
    }
    let done = std::fs::create_dir_all(root.join("config")).and_then(|()| crate::atomic_io::put(&at, want.to_string()));
    if let Err(e) = &done {
        crate::mirror_service::app_log(Level::Warning, &format!("置き場の控えを書けません（窓は前の控えか既定を読みます）: {e}"));
    }
    done.is_ok()
}

/// マスタを**読めたときだけ** [`remember`] する（読めないのを「設定が空」と取り違えて控えを消すと、窓が既定の置き場を見に行く）。
fn remember_live(root: &Path) {
    if paths::demo_active() {
        return;
    }
    if let Some(cfg) = crate::master::path_config_known(root, &paths::std_env) {
        remember(root, &dir_in(cfg.get(CONFIG_KEY)));
    }
}

/// 置き場に届くか（`wait` で打ち切る）→ 届かない理由。**作らない**（見るだけ）。まだ無ければ、親に届くなら「届く」と答える
/// ——見るだけで作ると、Windows 以外では UNC の字がただのフォルダ名になり、字のとおりのフォルダが生まれる（§9.557）。
pub fn reachable(path: &Path, wait: Duration) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    let at = path.to_path_buf();
    std::thread::spawn(move || {
        let up = at.parent().map(|p| if p.as_os_str().is_empty() { Path::new(".") } else { p });
        let _ = tx.send(at.is_dir() || up.is_some_and(Path::is_dir));
    });
    match rx.recv_timeout(wait) {
        Ok(true) => Ok(()),
        Ok(false) => Err(format!("置き場を開けません（{}）: 置き場もその親のフォルダも見つかりません", path.display())),
        Err(_) => Err(format!("{}秒待っても置き場に届きません（{}）", wait.as_secs(), path.display())),
    }
}

/// 新しい PC へ渡す値（書いたまま・環境変数も展開しない）。**この PC で効いている値**を渡す（[`paths::setting`]・§9.568）。
pub fn seed_values(root: &Path) -> Map<String, Value> {
    let of = |k: &str| paths::setting(root, k).0.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    paths::SEED_KEYS.iter().filter_map(|k| of(k).map(|v| (k.to_string(), json!(v)))).collect()
}

/// 開発の作業ツリーか（窓の `update::peek()` と同じ見分け方）。起動しても配る版へそろえないので「開き直して更新」とは言わない。
fn dev_tree(root: &Path) -> bool {
    root.join(".git").exists() && std::env::var_os("WAVELOG_UPDATE_FORCE").is_none_or(|v| v.is_empty())
}

// ---------------------------------------------------------------- 進み具合（この PC の1本だけ・画面が問い合わせて描く）

static RUN: Mutex<()> = Mutex::new(());
static PROGRESS: Mutex<Option<Run>> = Mutex::new(None);

struct Run {
    said: Map<String, Value>,
    from: Instant,
    /// 終わったら、かかった秒。
    took: Option<f64>,
}

fn note(v: Value) {
    if let (Some(run), Value::Object(x)) = (held(&PROGRESS).as_mut(), v) {
        run.said.extend(x);
    }
}

/// いま置いている版の進み具合（`state`: idle／running／done／failed）。経過秒も添える。
pub fn progress() -> Value {
    match held(&PROGRESS).as_ref() {
        None => json!({"state": "idle"}),
        Some(run) => {
            let mut m = run.said.clone();
            let sec = run.took.unwrap_or_else(|| run.from.elapsed().as_secs_f64());
            m.insert("elapsed".into(), json!((sec * 10.0).round() / 10.0));
            Value::Object(m)
        }
    }
}

/// 「ZIP から版を置く」の1本。**この PC で同時に置けるのは1本だけ**（2本目は理由を返す）。
fn run_publish(source: &str, job: impl FnOnce(au::Tick) -> Value) -> Value {
    let _one = match RUN.try_lock() {
        Ok(g) => g,
        Err(TryLockError::Poisoned(e)) => e.into_inner(), // 前の1本が途中で落ちた（置き場には半端な版を残さない）
        Err(TryLockError::WouldBlock) => {
            return json!({"ok": false, "busy": true, "error": "いま別の版を置いています。置き終わってから選んでください。"});
        }
    };
    let said = json!({"state": "running", "stage": "check", "source": source}).as_object().cloned().unwrap_or_default();
    *held(&PROGRESS) = Some(Run { said, from: Instant::now(), took: None });
    let out = job(&mut note);
    let ok = out["ok"] == json!(true);
    note(json!({"state": if ok { "done" } else { "failed" }, "error": out["error"].as_str().unwrap_or(""), "result": out}));
    if let Some(run) = held(&PROGRESS).as_mut() {
        run.took = Some(run.from.elapsed().as_secs_f64());
    }
    out
}

// ---------------------------------------------------------------- 知らせ（ハートビートから）

struct Notice {
    at: Option<Instant>,
    busy: bool,
    value: Value,
}
static NOTICE: Mutex<Notice> = Mutex::new(Notice { at: None, busy: false, value: Value::Null });
static REMEMBERED: Mutex<Option<Instant>> = Mutex::new(None);

fn old(at: Option<Instant>, every: Duration) -> bool {
    at.is_none_or(|t| t.elapsed() >= every)
}

fn refresh_notice(root: &Path) {
    let (base, _) = dir_choice(root, &shared_value(root));
    // 届かない間は前の答えのまま（消えたり出たりしない）
    let got = reachable(&base, REACH).ok().map(|()| {
        let mine = crate::presence_admin::running_version();
        au::notice_of(au::release(&base).as_ref(), &au::recommendations(&base), mine, dev_tree(root)).unwrap_or(Value::Null)
    });
    let mut n = held(&NOTICE);
    if let Some(v) = got {
        n.value = v;
    }
    n.busy = false;
}

/// 裏で読んである知らせを返し、[`NOTICE_EVERY`] より古ければ裏で読み直す（ここは待たない）。
fn notice_soon(root: &'static Path) -> Value {
    let mut n = held(&NOTICE);
    if old(n.at, NOTICE_EVERY) && !n.busy {
        n.at = Some(Instant::now());
        n.busy = std::thread::Builder::new().name("update-notice".into()).spawn(|| refresh_notice(root)).is_ok();
    }
    n.value.clone()
}

/// 開いたままの PC も共有の設定の変更を拾い、次の起動から新しい置き場を見る。
fn remember_soon(root: &'static Path) {
    let mut at = held(&REMEMBERED);
    if old(*at, REMEMBER_EVERY) {
        *at = Some(Instant::now());
        let _ = std::thread::Builder::new().name("update-remember".into()).spawn(|| remember_live(root));
    }
}

/// 札を書いた直後は、この PC の知らせもすぐ変わるように次のハートビートで読み直す。
fn notice_again() {
    held(&NOTICE).at = None;
}

// ---------------------------------------------------------------- 口

fn no(status: u16, error: &str) -> Reply {
    Reply::json(status, &json!({"error": error}))
}

fn root() -> Result<&'static Path, Reply> {
    crate::env::root().ok_or_else(|| no(503, "アプリの置き場がまだ決まっていません。"))
}

fn role() -> (String, bool) {
    let flags = crate::plan_live::live_flags();
    let role = flags["role"].as_str().filter(|s| !s.is_empty()).unwrap_or(DEFAULT).to_string();
    let can = role_can(&json!(role), "app:release", &json!(""));
    (role, can)
}

/// いま答えている相手が、版を配れる区分か。
pub(crate) fn can_release() -> bool {
    role().1
}

/// 開き直せば配る版にそろうか（§9.843）。→ 配る版、そろわないならその訳。窓の `update::peek()` と同じ見分け方。
pub(crate) fn ready_to_update() -> Result<String, String> {
    if let Some(why) = crate::server_update::demo_refusal() {
        return Err(why.into());
    }
    let root = crate::env::root().ok_or("アプリの置き場がまだ決まっていません。")?;
    if dev_tree(root) {
        return Err("この PC は開発の作業ツリーで動いているので、開き直しても配る版にはそろいません。".into());
    }
    remember_live(root); // 窓は控えの置き場を読む。いまの共有の設定を渡しておく
    let (base, _) = dir_choice(root, &shared_value(root));
    reachable(&base, REACH)?;
    let want = au::release(&base).and_then(|r| r["version"].as_str().map(String::from)).ok_or("配る版がまだ決まっていません。")?;
    if want == crate::presence_admin::running_version() {
        return Err(format!("もう配る版（{want}）で動いています。"));
    }
    Ok(want)
}

/// 書く口の入口: 切断・モード → 区分 → デモの順に確かめ、置き場と名乗りを渡す。断りは `Err`。
pub(crate) fn gate(endpoint: &str, what: &str) -> Result<(&'static Path, PathBuf, String), Reply> {
    if let Some(r) = denied("core", endpoint) {
        return Err(r);
    }
    let (role, can) = role();
    if !can {
        let you = if crate::peer::now().is_some() { "あなた" } else { "この端末" };
        return Err(no(403, &format!("{what}のは開発者・メンテナンス者だけです（{you}は「{role}」）。")));
    }
    if paths::demo_active() {
        return Err(no(
            409,
            "デモモードの間はできません（置き場は本物の共有で、全 PC に届く操作です）。デモモードを抜けてから行ってください。",
        ));
    }
    let root = root()?;
    Ok((root, dir_choice(root, &shared_value(root)).0, crate::plan_live::me().0))
}

/// 本文を読む（知らない項目は断る）。
fn said(ask: &Ask, keys: &[&str]) -> Result<Map<String, Value>, Reply> {
    let x = body_of(ask)?;
    known_only(&x, keys).map_err(|e| no(400, &e))?;
    Ok(x)
}

fn word(x: &Map<String, Value>, k: &str) -> String {
    dir_in(x.get(k))
}

fn done(out: Value) -> Reply {
    let status = match (out["ok"] == json!(true), out["busy"] == json!(true)) {
        (true, _) => 200,
        (_, true) => 409,
        _ => 400,
    };
    Reply::json(status, &out)
}

fn either(r: Result<Reply, Reply>) -> Reply {
    r.unwrap_or_else(|e| e)
}

/// `GET /api/app/update`（判定はここ・画面は読むだけ）。
pub fn status_get(_ask: &Ask) -> Reply {
    let root = match root() {
        Ok(r) => r,
        Err(e) => return e,
    };
    let shared = shared_value(root);
    let (base, source) = dir_choice(root, &shared);
    remember_live(root);
    let why = reachable(&base, REACH).err();
    let ok = why.is_none();
    if ok {
        au::sweep_partial(&base, au::STALE);
    }
    let rel = if ok { au::release(&base) } else { None };
    let mine = crate::presence_admin::running_version();
    let (role, can) = role();
    Reply::json(
        200,
        &json!({
            "dir": base.to_string_lossy(), "dirSource": source, "shared": shared, "defaultDir": au::DEFAULT_DIR,
            "reachable": ok, "why": why.unwrap_or_default(), "local": mine,
            "versions": if ok { au::versions(&base) } else { Vec::new() },
            // この PC が次の起動でそろえるか（窓が同じ比べ方をする）
            "pending": rel.as_ref().is_some_and(|r| r["version"] != json!(mine)),
            "release": rel, "payload": au::PAYLOAD, "publishing": progress()["state"] == json!("running"),
            "entry": if ok { au::entry_info(&base) } else { Value::Null }, "role": role, "canRelease": can,
        }),
    )
}

/// `GET /api/app/update/progress`（画面は置き終わるまでこれを問い合わせて描く・§9.556）。
pub fn progress_get(_ask: &Ask) -> Reply {
    Reply::json(200, &progress())
}

/// `POST /api/app/update/publish?name=…`（本文は ZIP そのまま。ファイル名は記録に残すだけ）。
pub fn publish_post(ask: &Ask) -> Reply {
    let (_, base, uid) = match gate("core.app_update_publish", "版を置ける") {
        Ok(g) => g,
        Err(r) => return r,
    };
    if ask.body.is_empty() {
        return no(400, "ZIP ファイルが届いていません。");
    }
    let name = crate::query::get(ask.query, "name").unwrap_or_default();
    done(run_publish(&name, |tick| au::publish_zip(ask.body, &name, &uid, &base, tick)))
}

/// `POST /api/app/update/release`（`{version}`）。
pub fn release_post(ask: &Ask) -> Reply {
    either(gate("core.app_update_release", "配る版を決められる").and_then(|(root, base, uid)| {
        let x = said(ask, &["version"])?;
        let out = au::set_release(&word(&x, "version"), &uid, &seed_values(root), &base);
        notice_again();
        Ok(done(out))
    }))
}

/// `POST /api/app/update/recommend`（`{version, on, note}`）。札のある版を配ると、古い版で使っている PC に知らせが出る。
pub fn recommend_post(ask: &Ask) -> Reply {
    either(gate("core.app_update_recommend", "推奨の札を付けられる").and_then(|(_, base, uid)| {
        let x = said(ask, &["version", "on", "note"])?;
        let on = x.get("on").and_then(|v| crate::flags::flag_of(v, crate::flags::OFF_WORDS)).unwrap_or(false);
        let out = au::set_recommend(&word(&x, "version"), on, &word(&x, "note"), &uid, &base);
        notice_again();
        Ok(done(out))
    }))
}

/// `POST /api/app/update/delete`（`{version}`）。取り消せない操作なので、誰がどの版を消したかをログに残す。
pub fn delete_post(ask: &Ask) -> Reply {
    either(gate("core.app_update_delete", "版を消せる").and_then(|(_, base, uid)| {
        let x = said(ask, &["version"])?;
        let out = au::delete_version(&word(&x, "version"), &base);
        if out["ok"] == json!(true) {
            let who = if uid.is_empty() { "名乗りなし" } else { &uid };
            let text = format!("アプリの版 {} を置き場から消しました（{who}）", word(&x, "version"));
            crate::mirror_service::app_log(Level::Info, &text);
        }
        notice_again();
        Ok(done(out))
    }))
}

/// 画面のハートビートに載せる推奨の更新の知らせ（§9.609）と、更新の置き場の控え（§9.557）。どちらも裏で読み、ここは前に読んだ答えを返す。
pub fn beat() -> Value {
    let Ok(root) = root() else { return Value::Null };
    remember_soon(root);
    notice_soon(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_version_is_placed_at_a_time_and_the_result_stays() {
        let (go, wait) = mpsc::channel::<()>();
        let (started, seen) = mpsc::channel::<()>();
        let first = std::thread::spawn(move || {
            run_publish("a.zip", |tick| {
                tick(json!({"stage": "copy", "done": 1}));
                started.send(()).unwrap();
                wait.recv().unwrap();
                json!({"ok": true, "version": "9.4.0"})
            })
        });
        seen.recv().unwrap();
        let mid = progress();
        assert_eq!((mid["state"].as_str(), mid["stage"].as_str(), mid["source"].as_str()), (Some("running"), Some("copy"), Some("a.zip")));
        let second = run_publish("b.zip", |_| unreachable!("2本目は始めない"));
        assert!(second["busy"] == json!(true) && second["error"].as_str().unwrap().contains("いま別の版"));
        go.send(()).unwrap();
        assert_eq!(first.join().unwrap()["ok"], json!(true));
        let end = progress();
        assert_eq!((end["state"].as_str(), end["result"]["version"].as_str()), (Some("done"), Some("9.4.0")));
        assert!(end["elapsed"].is_number());
    }
}
