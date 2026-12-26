//! 設備のサーバー（§9.838、利用者の指示「サーバー役は1設備1台のみ」）。どの設備をどの PC が受け持つかと、ブラウザをその PC へ渡す1か所。
//!
//! 受け持つ設備は、その PC の設定（`config/local.json` の `browser_equipment`）。共有の予定の隣に**設備ごとの目印**を置き、
//! 書込役（[`crate::schedule_owner`]）と同じ作法で決める: 書く → 待つ → 読み直して自分か確かめる・延ばさなければ期限で切れる。
//!
//! 約束:
//!   * 目印が動くのは、受け口（[`crate::lan`]）を開けた PC だけ。開けていない PC は共有を1度も見に行かない
//!   * 動いている2台目は名乗れない。誰が受け持っているかと行き先を言う
//!   * 終わるときは目印を消さず「止まっている」と書く（`stopped`）。**サーバーを決めていない設備**と、**決めた PC が止まっている設備**は別の話
//!   * サーバーの決まった設備の予定を、ブラウザが直せるのはその PC だけ（[`denied`]）。見るのはどのサーバーからでもできる。
//!     窓（WaveLog を入れた PC）の書込は止めない
//!   * 渡すときに URL へ載せるのは1回だけ使える短い札で、ブラウザの札そのものは載せない

use crate::mirror_state::Level;
use crate::pyish::{py_str_or_empty, py_strip};
use crate::textnorm::normalize_equipment_name;
use crate::{atomic_io, browsers, env, error_reply, lan, master_http, mirror_service, owner_wire, paths, peer, plan_prep};
use crate::{schedule_owner, schedule_repo, Ask, Reply};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard, Once};
use std::time::{Duration, Instant};

/// 受け持つ設備を決める設定の名前（この PC だけの物）。
pub const KEY: &str = "browser_equipment";
const FOLDER: &str = "schedule.servers";
const HEADER: &str = "X-Wavelog-Server-Token";
/// 延ばさなければ止まったと見なす長さと、延ばす間隔。
const TTL: f64 = 90.0;
const BEAT: Duration = Duration::from_secs(30);
/// 受け口を開けなかったとき、開け直しに行く間隔。
const AGAIN: Duration = Duration::from_secs(5);
const EXIT_BUDGET: Duration = Duration::from_secs(2);
const CONNECT: Duration = Duration::from_secs(2);
const ANSWER: Duration = Duration::from_secs(8);
/// 渡しの札が使える長さと、持っておく数。
const TICKET_SEC: Duration = Duration::from_secs(60);
const TICKETS: usize = 50;
/// 渡す表示の設定（この端末の見え方・使用設備など）の上限。
const SETTINGS_MAX: usize = 1024 * 1024;

fn log(level: Level, text: &str) {
    mirror_service::app_log(level, text);
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn digest(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// 目印に書く、この PC の印。**PC 名では見分けない**——マスタを共有に置くと、共通設定で決めた PC 名はどの PC でも同じになる。
pub(crate) fn my_id() -> String {
    digest(&format!("{}|{}", crate::os_names::host(), env::root().unwrap_or(Path::new("")).display()))
}

pub(crate) fn is_mine(m: &Value) -> bool {
    s(m, "id") == my_id()
}

fn same(a: &str, b: &str) -> bool {
    normalize_equipment_name(&json!(a)) == normalize_equipment_name(&json!(b))
}

// ---- 目印 -------------------------------------------------------------------------------------------

fn folder() -> Option<PathBuf> {
    plan_prep::place()?.shared.map(|p| p.with_file_name(FOLDER))
}

fn file_of(dir: &Path, equipment: &str) -> PathBuf {
    dir.join(format!("{}.json", digest(&normalize_equipment_name(&json!(equipment)))))
}

/// 目印の延ばしを、最後に変わったのを見た時刻（**この PC の時計で**測る。相手の PC の時計はずれていることがある・§9.850）。
struct Pulse {
    beat: f64,
    at: Instant,
    /// 延ばすのを、この目で見たか。見るまでは、相手の書いた時刻を信じるしかない。
    moved: bool,
}

type Pulses = BTreeMap<String, Pulse>;
static PULSES: Mutex<Pulses> = Mutex::new(BTreeMap::new());

fn pulses() -> MutexGuard<'static, Pulses> {
    PULSES.lock().unwrap_or_else(|e| e.into_inner())
}

fn pulse_key(m: &Value) -> String {
    format!("{}|{}", s(m, "id"), s(m, "equipment"))
}

/// 目印を1つ読んだ。
fn saw(all: &mut Pulses, m: &Value, at: Instant) {
    let Some(beat) = m["beat"].as_f64() else { return };
    match all.get_mut(&pulse_key(m)) {
        Some(p) if p.beat == beat => {}
        Some(p) => *p = Pulse { beat, at, moved: true },
        None => drop(all.insert(pulse_key(m), Pulse { beat, at, moved: false })),
    }
}

/// 延ばしが続いているか。`clock` は、相手の書いた時刻と比べる、この PC の時刻。
fn beating(all: &Pulses, m: &Value, at: Instant, clock: f64) -> bool {
    let fresh = m["beat"].as_f64().is_some_and(|b| clock - b < TTL);
    all.get(&pulse_key(m)).map_or(fresh, |p| at.saturating_duration_since(p.at).as_secs_f64() < TTL && (p.moved || fresh))
}

/// 名乗った PC が動いているか。
fn running(m: &Value) -> bool {
    m["stopped"] != true && beating(&pulses(), m, Instant::now(), schedule_owner::now())
}

/// 目印を1つ読む（読むのは全部ここを通す。通さないと、延ばしたのを見落とす）。
fn read_mark(path: &Path) -> Result<Value, String> {
    let m = schedule_owner::read_marker(path)?;
    saw(&mut pulses(), &m, Instant::now());
    Ok(m)
}

/// 相手の受け口が、いま応えるか。初めて見る目印では、時計の遅れた PC の物も期限切れに見えるため。
fn answers(m: &Value) -> bool {
    let knock = |u: &String| owner_wire::call(u, "GET", "/api/browsers/me", None, b"", CONNECT, CONNECT).is_ok();
    m["stopped"] != true && schedule_owner::urls_of(m).iter().any(knock)
}

/// 目印に書く、名乗る側の物。
struct Me {
    id: String,
    pc: String,
    urls: Vec<String>,
    token: String,
}

/// 名乗れない訳。
enum No {
    /// 別の PC が受け持っている（その目印）。
    Taken(Value),
    Failed(String),
}

/// 受け持つと名乗る・延ばす。待つのは**新しく名乗るとき**だけ（延ばすときは取り合いが起きない）。
fn claim(dir: &Path, equipment: &str, me: &Me, wait: &dyn Fn()) -> Result<Value, No> {
    let path = file_of(dir, equipment);
    let cur = read_mark(&path).map_err(No::Failed)?;
    let mine = s(&cur, "id") == me.id;
    let new = cur.get("id").is_none();
    if !mine && !new && (running(&cur) || answers(&cur)) {
        return Err(No::Taken(cur));
    }
    let now = schedule_owner::now();
    let mut v = json!({"equipment": equipment, "id": me.id, "pc": me.pc, "urls": me.urls, "token": me.token, "beat": now,
                       "since": if mine { cur["since"].clone() } else { json!(now) }});
    // 誰から引き継いだかは、延ばすたびに消さない
    let from = if mine { cur.get("taken_from").cloned() } else { cur.get("pc").cloned() };
    if let Some(f) = from {
        v["taken_from"] = f;
    }
    schedule_owner::write_marker(&path, &v).map_err(No::Failed)?;
    if !mine {
        wait();
        let again = read_mark(&path).map_err(No::Failed)?;
        if s(&again, "id") != me.id {
            return Err(No::Taken(again));
        }
    }
    Ok(v)
}

/// 自分の目印を片付ける。`gone` なら消す（受け持つのをやめた）、でなければ「止まっている」と書く（アプリを終わる）。
fn put_down(dir: &Path, equipment: &str, id: &str, gone: bool) {
    let path = file_of(dir, equipment);
    let Ok(mut m) = read_mark(&path) else { return };
    if s(&m, "id") != id {
        return;
    }
    if gone {
        atomic_io::unlink(&path, atomic_io::DEFAULT_BUDGET_SEC, true);
    } else {
        m["stopped"] = json!(true);
        if let Err(e) = schedule_owner::write_marker(&path, &m) {
            log(Level::Warning, &format!("設備のサーバー: 止まったことを書けません（{TTL:.0}秒で期限が切れます）: {e}"));
        }
    }
}

/// 全部の目印。フォルダがまだ無ければ空、読めなければ理由（読めないことを「サーバーは無い」と言わない）。
fn read_all(dir: &Path) -> Result<Vec<Value>, String> {
    let files = match std::fs::read_dir(dir) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("設備のサーバーの目印を読めません: {e}")),
    };
    let mut out = Vec::new();
    for f in files {
        let p = f.map_err(|e| format!("設備のサーバーの目印を読めません: {e}"))?.path();
        if p.extension().is_some_and(|x| x == "json") {
            out.push(read_mark(&p)?);
        }
    }
    out.retain(|m| !s(m, "equipment").is_empty());
    out.sort_by_key(|m| s(m, "equipment"));
    Ok(out)
}

// ---- 状態 -------------------------------------------------------------------------------------------

struct State {
    /// 受け持っている設備（名乗れていなければ空）。
    serving: String,
    /// 名乗れない訳（別の PC が受け持っている・共有へ書けない）。
    why: String,
    /// 最後に読んだ、全部の設備の目印。
    all: Vec<Value>,
}

static STATE: Mutex<State> = Mutex::new(State { serving: String::new(), why: String::new(), all: Vec::new() });
/// 目印を動かす番。見張りの周回と画面の入切が重なると、やめたばかりの設備をもう一度名乗ってしまう。
static WORK: Mutex<()> = Mutex::new(());

fn st() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn work() -> MutexGuard<'static, ()> {
    WORK.lock().unwrap_or_else(|e| e.into_inner())
}

/// ほかのサーバーがこの PC へブラウザを渡すときの合言葉（起動ごとに変わる・共有のフォルダを見られる PC だけが知る）。
fn token() -> Result<String, String> {
    static T: Mutex<String> = Mutex::new(String::new());
    let mut t = T.lock().unwrap_or_else(|e| e.into_inner());
    if t.is_empty() {
        *t = browsers::new_token()?;
    }
    Ok(t.clone())
}

/// この PC が受け持つと決めた設備（決めていなければ空）。
pub fn chosen() -> String {
    let raw = env::root().and_then(|r| paths::setting(r, KEY).0).unwrap_or_default();
    py_strip(&raw).to_string()
}

fn taken_text(equipment: &str, m: &Value) -> String {
    format!("「{equipment}」のサーバーは {} です。1つの設備のサーバーは1台だけなので、この PC では受け持てません。", s(m, "pc"))
}

/// 決めた設備を名乗る（呼ぶ側が番を持つ）。
fn name_it(equipment: &str, port: u16) -> Result<(), No> {
    let got = match folder() {
        // 共有が無ければ、取り合う相手も居ない
        None => Ok(Value::Null),
        Some(dir) => {
            let me =
                Me { id: my_id(), pc: peer::server_name(), urls: schedule_owner::find_urls(port), token: token().map_err(No::Failed)? };
            claim(&dir, equipment, &me, &|| std::thread::sleep(schedule_owner::CLAIM_WAIT))
        }
    };
    let (serving, why) = match &got {
        Ok(_) => (equipment.to_string(), String::new()),
        Err(No::Taken(m)) => (String::new(), taken_text(equipment, m)),
        Err(No::Failed(e)) => (st().serving.clone(), e.clone()), // 共有が一時的に読めないだけでは降りない
    };
    let was = {
        let mut st = st();
        (std::mem::replace(&mut st.serving, serving.clone()), std::mem::replace(&mut st.why, why.clone()))
    };
    if was != (serving, why.clone()) {
        match why.as_str() {
            "" => log(Level::Info, &format!("設備のサーバー: 「{equipment}」を受け持ちます")),
            why => log(Level::Warning, &format!("設備のサーバー: {why}")),
        }
    }
    got.map(|_| ())
}

/// 見張りの1周: 目印を延ばし、ほかの設備の目印を読み、共有のマスタの変更（ほかのサーバーで許可した・取り消したブラウザなど）を取り込む。
fn tick(port: u16) {
    let _turn = work();
    let equipment = chosen();
    if !equipment.is_empty() {
        let _ = name_it(&equipment, port); // 名乗れない訳は状態と記録に残してある
    }
    read_marks();
    if let Err(e) = crate::master_write::catch_up() {
        log(Level::Warning, &format!("設備のサーバー: 共有のマスタを確かめられません（次の周回でまた確かめます）: {e}"));
    }
}

fn read_marks() {
    let Some(dir) = folder() else { return };
    match read_all(&dir) {
        Ok(v) => st().all = v,
        Err(e) => st().why = e,
    }
}

// ---- 受け口の入切が使う --------------------------------------------------------------------------------

/// `equipment` を受け持てるか確かめて名乗る。別の PC が受け持っていれば 409（誰か・行き先つき）。
pub fn take(equipment: &str, port: u16) -> Result<(), Reply> {
    let _turn = work();
    let old = st().serving.clone();
    match name_it(equipment, port) {
        Ok(()) => {}
        Err(No::Taken(m)) => {
            st().serving = old; // いま受け持っている設備はそのまま
            let v = json!({"error": taken_text(equipment, &m), "kind": "taken", "server": shown(&m)});
            return Err(Reply::json(409, &v));
        }
        Err(No::Failed(e)) => return Err(error_reply(503, "unavailable", &format!("設備のサーバーを名乗れません: {e}"))),
    }
    if let Some(dir) = folder().filter(|_| !old.is_empty() && !same(&old, equipment)) {
        put_down(&dir, &old, &my_id(), true);
    }
    read_marks();
    Ok(())
}

/// 受け持つのをやめる（受け口を閉じた）。
pub fn quit() {
    let _turn = work();
    let old = std::mem::take(&mut st().serving);
    if let Some(dir) = folder().filter(|_| !old.is_empty()) {
        put_down(&dir, &old, &my_id(), true);
    }
    read_marks();
}

/// いまの受け持ち（受け口の画面が読む）。
pub fn mine() -> Value {
    let st = st();
    json!({"equipment": chosen(), "serving": !st.serving.is_empty(), "why": st.why})
}

// ---- ほかのサーバーへ話しかける --------------------------------------------------------------------------

/// いまの全部の目印（共有を読む）。共有が無ければ空。
pub(crate) fn everyone() -> Result<Vec<Value>, String> {
    folder().map_or(Ok(Vec::new()), |d| read_all(&d))
}

/// 合言葉を付けて1往復する。行き先が2つあれば、つながったほうの答え。
pub(crate) fn tell(m: &Value, method: &str, path: &str, body: &[u8]) -> Result<(u16, Value), String> {
    let mut why = "行き先が分かりません".to_string();
    for u in schedule_owner::urls_of(m) {
        match owner_wire::call(&u, method, path, Some((HEADER, &s(m, "token"))), body, CONNECT, ANSWER) {
            Ok((n, b)) => return Ok((n, serde_json::from_slice(&b).unwrap_or_default())),
            Err(e) => why = e.text().to_string(),
        }
    }
    Err(why)
}

/// 設備のサーバーどうしの口に、サーバーでない相手が来たときの断り。
pub(crate) fn not_server(ask: &Ask) -> Option<Reply> {
    let good = token().is_ok_and(|t| browsers::same_secret(&t, ask.header(HEADER)));
    (!good || lan::port().is_none()).then(|| error_reply(403, "not_server", "これは、設備のサーバーどうしが使う口です。"))
}

static WAKE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

/// 見張りをすぐ1周させる（受け口を開けた）。
pub fn wake() {
    *WAKE.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
    WAKE.1.notify_all();
}

/// 見張りを始める（起動のときに1回）。受け口を開けていないあいだは眠ったまま（開けるはずなのに開けなかったときだけ、開け直しに行く）。
pub fn start() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(|| loop {
            let again = lan::retry();
            let port = lan::port();
            if let Some(n) = port {
                tick(n);
            }
            let g = WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
            let long = if again {
                AGAIN
            } else if port.is_some() {
                BEAT
            } else {
                Duration::from_secs(3600)
            };
            let mut g = WAKE.1.wait_timeout_while(g, long, |on| !*on).map_or_else(|e| e.into_inner().0, |x| x.0);
            *g = false;
        });
    });
}

/// 終わるとき: 「止まっている」と書く。共有が遅くても閉じるのを待たせない。
pub fn leave() {
    let old = std::mem::take(&mut st().serving);
    let Some(dir) = folder().filter(|_| !old.is_empty()) else { return };
    let (done, end) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        put_down(&dir, &old, &my_id(), false);
        let _ = done.send(());
    });
    let _ = end.recv_timeout(EXIT_BUDGET);
}

// ---- ブラウザへ答える ----------------------------------------------------------------------------------

/// 画面へ見せる形（合言葉は出さない）。
fn shown(m: &Value) -> Value {
    shown_to(m, false)
}

fn shown_to(m: &Value, by_ip: bool) -> Value {
    json!({"equipment": m["equipment"], "pc": m["pc"], "running": running(m), "here": is_mine(m), "url": ways(m, by_ip).first()})
}

/// 番地で開いている人か。
fn by_ip(ask: &Ask) -> bool {
    ask.header("Host").starts_with(|c: char| c.is_ascii_digit())
}

/// そのサーバーの行き先。番地で開いている人には番地の物から（PC の名前が引けない網のことがある）。
fn ways(m: &Value, by_ip: bool) -> Vec<String> {
    let mut urls = schedule_owner::urls_of(m);
    urls.sort_by_key(|u| u.trim_start_matches("http://").starts_with(|c: char| c.is_ascii_digit()) != by_ip);
    urls
}

/// `GET /api/servers`: この PC の受け持ちと、サーバーの決まっている設備。
pub fn list_get(ask: &Ask) -> Reply {
    let mine = mine();
    let all: Vec<Value> = st().all.iter().map(|m| shown_to(m, by_ip(ask))).collect();
    Reply::json(200, &json!({"ok": true, "pc": peer::server_name(), "mine": mine, "servers": all}))
}

/// ブラウザが、この設備の予定をここで直せない訳（直せるなら `None`）。窓の書込は止めない。
pub fn denied(equipment: &str) -> Option<Reply> {
    peer::now()?;
    let st = st();
    let m = st.all.iter().find(|m| same(&s(m, "equipment"), equipment))?;
    if is_mine(m) {
        return None;
    }
    let pc = s(m, "pc");
    let why = if running(m) {
        format!("「{equipment}」の予定を直せるのは、{pc} のサーバーです。設備を選び直すと、そちらへ移ります。")
    } else {
        format!("「{equipment}」のサーバー（{pc}）が止まっているので、いまは見るだけです。{pc} で WaveLog を開くと直せます。")
    };
    Some(Reply::json(403, &json!({"error": why, "kind": "other_server", "server": shown(m)})))
}

/// 予定を書く本文（まとめ書込の中も）が、ここで直せない設備の物を含むか。更新・削除は番号だけで来るので、手元の写しの行から設備を引く。
pub fn denied_body(x: &Map<String, Value>) -> Option<Reply> {
    peer::now()?;
    let ops = x.get("ops").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object);
    let (mut names, mut ids) = (BTreeSet::new(), BTreeSet::new());
    for one in std::iter::once(x).chain(ops) {
        names.extend(one.get("equipment").map(py_str_or_empty).filter(|n| !n.is_empty()));
        let many = one.get("ids").and_then(Value::as_array).into_iter().flatten();
        ids.extend(one.get("id").into_iter().chain(many).filter_map(|v| master_http::int_of(v).ok()));
    }
    if !ids.is_empty() {
        let c = plan_prep::place()
            .and_then(|p| rusqlite::Connection::open_with_flags(p.cache, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok());
        // 写しに無い番号は、書く側が「その予定はありません」と言う
        names.extend(c.iter().flat_map(|c| ids.iter().filter_map(|id| schedule_repo::plan_row(c, *id))).map(|r| py_str_or_empty(&r[1])));
    }
    names.iter().find_map(|n| denied(n))
}

// ---- 渡す・受け取る ------------------------------------------------------------------------------------

/// 渡されたブラウザ。1回受け取れば消える。
struct Ticket {
    no: String,
    cookie: String,
    from: IpAddr,
    settings: Map<String, Value>,
    until: Instant,
}

static WAITING: Mutex<Vec<Ticket>> = Mutex::new(Vec::new());

/// `settings` を、名前と字の組だけにする（大きすぎれば空）。
fn settings_of(v: Option<&Value>) -> Map<String, Value> {
    let m: Map<String, Value> =
        v.and_then(Value::as_object).into_iter().flatten().filter(|(_, v)| v.is_string()).map(|(k, v)| (k.clone(), v.clone())).collect();
    let size: usize = m.iter().map(|(k, v)| k.len() + v.as_str().map_or(0, str::len)).sum();
    if size > SETTINGS_MAX {
        Map::new()
    } else {
        m
    }
}

/// `POST /api/servers/go`（`{equipment, settings}`）: この設備のサーバーへ移る行き先。動いていなければ `here`（ここで見るだけ）と訳。
/// 決めるのは目印の期限ではなく、**いまつながるか**。
pub fn go_post(ask: &Ask) -> Reply {
    let Some(p) = peer::now() else {
        return error_reply(400, "bad_request", "設備のサーバーへ移るのは、ブラウザだけです。");
    };
    let x = match master_http::body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let equipment = py_strip(&x.get("equipment").map(py_str_or_empty).unwrap_or_default()).to_string();
    if equipment.is_empty() {
        return error_reply(400, "bad_request", "どの設備か指定してください。");
    }
    let here = |state: &str, m: &Value| Reply::json(200, &json!({"ok": true, "here": true, "state": state, "server": shown(m)}));
    let m = match folder().map(|d| read_mark(&file_of(&d, &equipment))) {
        None => return here("none", &Value::Null),
        Some(Err(e)) => return error_reply(503, "unavailable", &e),
        Some(Ok(m)) => m,
    };
    {
        // いま読んだ目印を、直せない訳のほうにも効かせる（周回を待つと、30秒のあいだ2つの答えが食い違う）
        let mut st = st();
        st.all.retain(|x| !same(&s(x, "equipment"), &equipment));
        st.all.extend(Some(&m).filter(|m| m.get("id").is_some()).cloned());
        st.all.sort_by_key(|x| s(x, "equipment"));
    }
    if m.get("id").is_none() || is_mine(&m) {
        return here("none", &m);
    }
    if m["stopped"] == true {
        return here("stopped", &m);
    }
    let no = match browsers::new_token() {
        Ok(t) => t,
        Err(e) => return error_reply(500, "random", &e),
    };
    let cookie = if p.allowed { browsers::token_in(ask.header("Cookie")) } else { String::new() };
    let body = json!({"no": no, "cookie": cookie, "from": p.from.to_string(), "settings": settings_of(x.get("settings"))}).to_string();
    let mut why = "行き先が分かりません".to_string();
    for u in ways(&m, by_ip(ask)) {
        match owner_wire::call(&u, "POST", "/api/servers/hand", Some((HEADER, &s(&m, "token"))), body.as_bytes(), CONNECT, ANSWER) {
            Ok((200, b)) => {
                let v: Value = serde_json::from_slice(&b).unwrap_or_default();
                let to = format!("{u}/arrive?t={no}");
                return Reply::json(200, &json!({"ok": true, "here": false, "url": to, "server": shown(&m), "allowed": v["allowed"]}));
            }
            Ok((n, b)) => why = format!("{u}: {n} {}", s(&serde_json::from_slice(&b).unwrap_or_default(), "error")),
            Err(e) => why = format!("{u}: {}", e.text()),
        }
    }
    log(Level::Warning, &format!("設備のサーバー: 「{equipment}」のサーバー（{}）へ渡せません: {why}", s(&m, "pc")));
    here("unreachable", &m)
}

/// `POST /api/servers/hand`: ほかの設備のサーバーから、ブラウザを受け取る。合言葉（目印にある）を知っている PC からだけ。
pub fn hand_post(ask: &Ask) -> Reply {
    if let Some(r) = not_server(ask) {
        return r;
    }
    let x = match master_http::body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let g = |k: &str| x.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let (no, mut cookie) = (g("no"), g("cookie"));
    let Ok(from) = g("from").parse::<IpAddr>() else {
        return error_reply(400, "bad_request", "どこから来たブラウザか分かりません。");
    };
    if no.len() < 32 {
        return error_reply(400, "bad_request", "渡しの札がありません。");
    }
    let known = || browsers::known_token(&cookie);
    // 許可はマスタに在る。ほかのサーバーでいま許可したばかりなら、手元の写しにはまだ無い
    let allowed = !cookie.is_empty() && (known() || (crate::master_write::catch_up().is_ok() && known()));
    if !allowed {
        cookie.clear();
    }
    let mut w = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    w.retain(|t| t.until > Instant::now());
    if w.len() >= TICKETS {
        w.remove(0);
    }
    w.push(Ticket { no, cookie, from, settings: settings_of(x.get("settings")), until: Instant::now() + TICKET_SEC });
    Reply::json(200, &json!({"ok": true, "allowed": allowed}))
}

/// `GET /arrive?t=`: 渡されたブラウザが着く所。札と表示の設定を当てて、画面を開き直す。
/// 札が使えなくても画面は開く（前に許可した札を持っていればそのまま、無ければ見るだけ）。
pub fn arrive_get(ask: &Ask) -> Reply {
    let no = ask.query.split('&').find_map(|kv| kv.strip_prefix("t=")).unwrap_or("");
    let got = peer::now().and_then(|p| {
        let mut w = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        w.retain(|t| t.until > Instant::now());
        let i = w.iter().position(|t| browsers::same_secret(&t.no, no) && t.from == p.from)?;
        Some(w.remove(i))
    });
    let settings = got.as_ref().map(|t| Value::Object(t.settings.clone())).unwrap_or_else(|| json!({}));
    // `<` を逃がす（字の中の閉じタグで、続きが HTML として読まれないように）
    let settings = settings.to_string().replace('<', "\\u003c").replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029");
    // 移動の途中では札が送られない（SameSite=Strict）ので、転送ではなく、着いた画面から開き直す
    let page = format!(
        "<!DOCTYPE html><html lang=\"ja\"><meta charset=\"utf-8\"><title>WaveLog</title><script>(function(s){{\
         for(var k in s)try{{localStorage.setItem(k,s[k])}}catch(e){{console.warn('設定を1つ運べません',k,e)}}\
         location.replace('/')}})({settings})</script></html>"
    );
    let mut headers =
        vec![("Content-Type".to_string(), "text/html; charset=utf-8".to_string()), ("Cache-Control".into(), "no-store".into())];
    if let Some(t) = got.filter(|t| !t.cookie.is_empty()) {
        headers.push(("Set-Cookie".into(), browsers::set_cookie(&t.cookie)));
    }
    Reply { status: 200, headers, body: page.into_bytes() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wl-servers-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        d
    }

    fn me(pc: &str) -> Me {
        Me { id: pc.into(), pc: pc.into(), urls: vec!["http://127.0.0.1:1".into()], token: "t".into() }
    }

    fn go(d: &Path, eq: &str, pc: &str) -> Result<Value, No> {
        claim(d, eq, &me(pc), &|| {})
    }

    #[test]
    fn 名乗れるのは1台だけで_止まれば引き継げる() {
        let d = dir("claim");
        assert!(read_all(&d).unwrap().is_empty(), "まだ誰も名乗っていない");
        let a = go(&d, "設備A", "PC-A").ok().unwrap();
        assert!(running(&a) && a.get("taken_from").is_none());
        assert!(matches!(go(&d, " 設備Ａ", "PC-B"), Err(No::Taken(m)) if m["pc"] == "PC-A"), "書き方が違っても同じ設備");
        assert!(go(&d, "設備B", "PC-B").is_ok(), "別の設備は受け持てる");
        let again = go(&d, "設備A", "PC-A").ok().unwrap();
        assert_eq!(again["since"], a["since"], "開き直した自分は、待たずに続けられる");
        put_down(&d, "設備A", "PC-B", true);
        assert!(!read_all(&d).unwrap()[0]["pc"].is_null(), "人の目印は消さない");
        put_down(&d, "設備A", "PC-A", false);
        let all = read_all(&d).unwrap();
        assert_eq!((all.len(), all.iter().filter(|m| running(m)).count()), (2, 1), "止まっても、決めたことは残る");
        assert_eq!(go(&d, "設備A", "PC-C").ok().unwrap()["taken_from"], "PC-A");
        assert!(matches!(go(&d, "設備A", "PC-A"), Err(No::Taken(_))), "引き継がれたあとに開き直しても奪い返さない");
        put_down(&d, "設備A", "PC-C", true);
        assert_eq!(read_all(&d).unwrap().len(), 1);
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn 同時に名乗ったら_後から書いたほうだけが残る() {
        let d = dir("race");
        let late = || {
            drop(schedule_owner::write_marker(
                &file_of(&d, "設備A"),
                &json!({"equipment": "設備A", "id": "PC-B", "pc": "PC-B", "beat": schedule_owner::now()}),
            ))
        };
        let got = claim(&d, "設備A", &me("PC-A"), &late);
        assert!(matches!(got, Err(No::Taken(m)) if m["pc"] == "PC-B"));
        std::fs::write(file_of(&d, "設備A"), "{").unwrap();
        assert!(matches!(go(&d, "設備A", "PC-A"), Err(No::Failed(_))), "読めない目印を「誰も居ない」と読まない");
        assert!(read_all(&d).is_err());
        std::fs::remove_dir_all(&d).ok();
    }

    /// 相手の時計のずれ×動いているか止まったか。30秒ごとに読み、延ばしている相手は毎回時刻が変わる。
    #[test]
    fn 相手の時計がずれていても_動いているかを見誤らない() {
        let (t0, clock) = (Instant::now(), 1_000_000.0);
        let mark = |skew: f64, beat_at: u64| json!({"id": "x", "equipment": "設備A", "beat": clock + beat_at as f64 + skew});
        for skew in [-600.0, -120.0, 0.0, 120.0, 600.0] {
            let mut all = Pulses::new();
            let mut look = |sec: u64, last: u64| {
                let (m, at) = (mark(skew, sec.min(last)), t0 + Duration::from_secs(sec));
                saw(&mut all, &m, at);
                beating(&all, &m, at, clock + sec as f64)
            };
            assert_eq!(look(0, 300), skew > -TTL, "初めて見たときは、相手の書いた時刻から言う（{skew}）");
            assert!((30..=300).step_by(30).all(|sec| look(sec, 300)), "延ばしているあいだは動いている（{skew}）");
            assert!(look(360, 300) && !look(390, 300) && !look(900, 300), "延ばさなくなって90秒で止まった（{skew}）");
            assert!(look(930, 930), "また動き出した（{skew}）");
        }
        // 時計の進んだ PC が、見始める前から止まっている
        let mut all = Pulses::new();
        let dead = mark(600.0, 0);
        saw(&mut all, &dead, t0);
        assert!(!beating(&all, &dead, t0 + Duration::from_secs(90), clock + 90.0), "延ばすのを1度も見なければ、90秒で止まったと言う");
    }

    #[test]
    fn 渡す設定は字だけ_大きすぎれば渡さない() {
        let got = settings_of(Some(&json!({"a": "1", "b": 2, "c": null})));
        assert_eq!(Value::Object(got), json!({"a": "1"}));
        assert!(settings_of(Some(&json!({"a": "x".repeat(SETTINGS_MAX)}))).is_empty());
        assert!(settings_of(None).is_empty());
    }
}
