//! 書込役（§9.192・§9.301・§9.792）: 共有の予定へ書くのを1台に絞る。ほかの端末は書き込みだけをその1台へ頼む。
//!
//! 共有のフォルダに目印（`schedule.owner.json`）を置き、**書く→待つ→読み直して自分か確かめる**。書込役になった端末だけが
//! 小さな受け口（[`crate::owner_wire`]）を LAN へ開き、頼まれた書込を [`crate::plan_change`] の同じ関数へ通す。
//! 目印と受け口の形は前の版（Python）と同じ——版の違う PC が混ざっているあいだも互いに頼める。
//!
//! 約束:
//!   * **書込役が居なくても仕事は止まらない**。頼めなければ自分で書く（錠と改訂番号の守りはどちらの道でも同じ）
//!   * 目印を読めないのは「居ない」ではない（共有越しでは読みだけ失敗することがある）。分からないときは何もしない
//!   * 頼むのは共有の予定を書く道だけ（`plan_change::DOORS`）。読み・マスタ・編集セッションは各端末が自分で行う
//!   * 応答しない書込役だけ引き取れる。誰から引き取ったかは目印に残す
//!   * **アプリが落ちた書込役は、頼めなかった端末がその場で引き継ぐ**（§9.840）。PC は応えるのに受け口が閉じているか、届かないうえに
//!     目印の延ばしも途切れたときだけ。届かないだけの相手からは引き継がない（自分の側が塞がれているだけのことがある）
//!   * **書込役でない PC は、受け口に1本つないで変わるのを待つ**（§9.841）。書かれたらすぐ取り込み、つないだ線が切れたら落ちたと分かる
//!   * 目印を書く前に受け口を開ける（目印だけ見えて受け口が無い時間を作ると、頼みに来た端末に「落ちた」と見える）

use crate::owner_wire::{self, Listener, Miss, Request};
use crate::plan_change::{self, Caller};
use crate::plan_prep::{self, int_of};
use crate::{atomic_io, master, master_service, mirror_state::Level, plan_live, schedule_watch, schedule_watcher, Ask, Reply};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Once, OnceLock};
use std::time::{Duration, Instant};

pub const MARKER: &str = "schedule.owner.json";
const TOKEN_HEADER: &str = "X-Wavelog-Owner-Token";
const APP_ID: &str = "wavelog";
const PORT_DEFAULT: i64 = 5030;
const TTL_DEFAULT: i64 = 90;
/// 名乗ってから読み直すまで。結果整合の共有では、書いた直後は他の端末の書込が見えていないことがある。
pub(crate) const CLAIM_WAIT: Duration = Duration::from_millis(1500);
/// 繋がるまでの上限。落ちている PC は数秒で分かる（前の版は答えの待ちと同じ12秒だった）。
const CONNECT: Duration = Duration::from_secs(3);
/// 頼んでから答えを待つ上限（書込サイクルは共有の遅さで数秒かかる）。
const ANSWER: Duration = Duration::from_secs(12);
/// 届かなかった書込役を信じない長さ。目印の期限より短くする（相手が戻ったらまた頼めるように）。
const DOWN_SEC: f64 = 30.0;
/// 切ってあるときに設定を見に来る間隔（共有には触らない。入れたら再起動なしで効く）。
const OFF_WAIT_SEC: u64 = 60;
/// 頼む相手が替わったとき、追いかける回数。
const FOLLOW: usize = 4;
const FIRST_WAIT: Duration = Duration::from_secs(2);
/// 自分の行き先を覚えておく長さ（名前引きは網の調子で待たされ、状態は10秒ごとに聞かれる）。
const URLS_KEEP: Duration = Duration::from_secs(60);
/// 「変わるまで待つ」の長さ（受け口の側）と、頼む側がそれに足す余り。
const NEWS_HOLD: Duration = Duration::from_secs(20);
const NEWS_SPARE: Duration = Duration::from_secs(8);
/// 同時に待たせる数（受け口の接続の上限より少なくし、書込と生存確認の席を残す）。
const NEWS_SEATS: usize = 96;
/// 知らせを受けてから次に待ち始めるまで（書込が続くとき、共有を読み続けない）。
const NEWS_GAP: Duration = Duration::from_secs(1);
/// 取り込みに時間のかかる共有では、かかった長さの何倍か休む（どんなに書込が続いても、読んでいるのは時間の2割まで）。
const NEWS_EASE: u32 = 4;
/// 知らせをもらえない相手（前の版・席が無い）へ、もう一度聞くまで。
const NEWS_RETRY: Duration = Duration::from_secs(30);
/// 書いたと聞いたのに共有の写しがまだ届かないとき、見に行き直す間（クラウド同期の遅れ）。
const NEWS_LATE: [u64; 5] = [1, 2, 3, 5, 8];
const EXIT_BUDGET: Duration = Duration::from_secs(2);
const BAD_TOKEN: &str = "合言葉が違います";

pub(crate) fn now() -> f64 {
    crate::schedule_watch::clock()
}

fn log(level: Level, text: &str) {
    crate::mirror_service::app_log(level, text);
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

fn tenth(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

// ---- 設定 -------------------------------------------------------------------------------------------

/// いまの設定と目印の場所。呼ぶたびに読み直すので、設定を変えたら再起動なしで効く。
#[derive(Clone, Debug)]
pub struct Conf {
    pub enabled: bool,
    pub port: u16,
    pub ttl: i64,
    /// 共有の予定が設定されていなければ `None`。
    pub marker: Option<PathBuf>,
}

impl Conf {
    fn of(cfg: &Map<String, Value>, shared: Option<&Path>) -> Conf {
        let on = master::path_config_value(cfg, "schedule_owner_enabled").unwrap_or_default().trim().to_lowercase();
        let port = int_of(cfg, "schedule_owner_port", PORT_DEFAULT);
        Conf {
            enabled: !matches!(on.as_str(), "off" | "no" | "false" | "0"), // 既定は入
            port: u16::try_from(port).ok().filter(|p| *p > 1024).unwrap_or(PORT_DEFAULT as u16),
            ttl: int_of(cfg, "schedule_owner_ttl_sec", TTL_DEFAULT).max(30),
            marker: shared.map(|p| p.with_file_name(MARKER)),
        }
    }

    fn live() -> Conf {
        Conf::of(&plan_prep::live_config(), plan_prep::place().and_then(|p| p.shared).as_deref())
    }

    /// 使う設定で、共有もあるなら目印の場所。
    fn on(&self) -> Option<&Path> {
        self.marker.as_deref().filter(|_| self.enabled)
    }

    fn beat_sec(&self) -> u64 {
        (self.ttl / 3).max(10) as u64
    }

    /// 延ばしがこれだけ途切れたら、1回は延ばし損ねている。
    fn silence(&self) -> Duration {
        Duration::from_secs(self.beat_sec() * 3 / 2)
    }
}

// ---- 目印 -------------------------------------------------------------------------------------------

/// 目印を読む。無ければ空・**読めなければ理由**。
pub(crate) fn read_marker(path: &Path) -> Result<Value, String> {
    match std::fs::read_to_string(path) {
        Ok(t) => serde_json::from_str(&t).map_err(|e| format!("目印を読めません: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(format!("目印を読めません: {e}")),
    }
}

pub(crate) fn write_marker(path: &Path, v: &Value) -> Result<(), String> {
    let go = || -> std::io::Result<()> {
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
        let tmp = path.with_extension(format!("{}.tmp", master_service::new_token()));
        let done = std::fs::write(&tmp, v.to_string()).and_then(|()| atomic_io::replace(&tmp, path, atomic_io::DEFAULT_BUDGET_SEC));
        if done.is_err() {
            atomic_io::unlink(&tmp, 0.5, true);
        }
        done.map(|_| ())
    };
    go().map_err(|e| format!("目印を書けません: {e}"))
}

fn beat(m: &Value) -> Option<f64> {
    m.get("beat").and_then(Value::as_f64).filter(|b| *b != 0.0)
}

fn alive(m: &Value, ttl: i64) -> bool {
    !s(m, "id").is_empty() && beat(m).is_some_and(|b| now() - b < ttl as f64)
}

pub(crate) fn urls_of(m: &Value) -> Vec<String> {
    m.get("urls")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|u| !u.is_empty())
        .map(str::to_string)
        .collect()
}

/// この PC の名前（`COMPUTERNAME`・ホスト名の順）。
fn host() -> String {
    let win = std::env::var("COMPUTERNAME").unwrap_or_default();
    if !win.is_empty() {
        return win;
    }
    std::fs::read_to_string("/proc/sys/kernel/hostname").map(|t| t.trim().to_string()).unwrap_or_default()
}

/// 他の PC から届きうる自分の行き先。**1つに決めない**（網が複数あると、自分から見える番地と相手から届く番地が違う）。
pub(crate) fn find_urls(port: u16) -> Vec<String> {
    use std::net::{IpAddr, ToSocketAddrs, UdpSocket};
    let host = host();
    let mut out: Vec<String> = Some(&host).filter(|h| !h.is_empty()).map(|h| format!("http://{h}:{port}")).into_iter().collect();
    let mut ips: Vec<IpAddr> = (host.as_str(), 0).to_socket_addrs().map(|a| a.map(|x| x.ip()).collect()).unwrap_or_default();
    // 名前から引けない PC のために、外へ出る道の番地も足す（宛先を決めるだけで何も送らない）
    if let Ok(a) = UdpSocket::bind("0.0.0.0:0").and_then(|u| u.connect("10.255.255.255:9").and_then(|()| u.local_addr())) {
        ips.push(a.ip());
    }
    for ip in ips.into_iter().filter(|i| matches!(i, IpAddr::V4(v) if !v.is_loopback() && !v.is_unspecified())) {
        let u = format!("http://{ip}:{port}");
        if !out.contains(&u) {
            out.push(u);
        }
    }
    if out.is_empty() {
        out.push(format!("http://127.0.0.1:{port}"));
    }
    out
}

fn my_urls(port: u16) -> Vec<String> {
    static KEEP: Mutex<Option<(Instant, u16, Vec<String>)>> = Mutex::new(None);
    if let Some((at, p, u)) = KEEP.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if *p == port && at.elapsed() < URLS_KEEP {
            return u.clone();
        }
    }
    let u = find_urls(port); // 錠の外で引く（遅い名前引きのあいだ、ほかの問い合わせを止めない）
    *KEEP.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), port, u.clone()));
    u
}

// ---- 応答するか --------------------------------------------------------------------------------------

/// 書込役の様子。**見分けられるのは繋がるかどうかまで**（電源断かスリープかは分からないので、分からないと書く）。
/// 並びは悪い順（いくつかの行き先を試したとき、いちばん悪い様子を言う。1つでも応答すれば「動いている」）。
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
enum Seen {
    Alive,
    OtherApp,
    /// 繋がったのに答えない（混んでいる・別の物）。**落ちたとは言えない**。
    Mute,
    Refused,
    NoRoute,
    UnknownHost,
    Timeout,
    Error,
    NoUrl,
    Nobody,
    Me,
}

impl Seen {
    /// 綴り・見出し・説明・引き取ってよいか（画面はこのまま出す）。
    fn words(self) -> (&'static str, &'static str, &'static str, bool) {
        match self {
            Seen::Me => ("self", "このPCが書込役です", "引き取る必要はありません", false),
            Seen::Nobody => ("none", "書込役はまだ決まっていません", "", false),
            Seen::Alive => ("ok", "書込役は動いています", "応答があるので引き取れません", false),
            Seen::Refused => (
                "refused",
                "書込役のPCは動いていますが、アプリが終了しています",
                "アプリだけが落ちた（または閉じられた）状態です。引き取れます",
                true,
            ),
            Seen::OtherApp => {
                ("other-app", "書込役の受け口に別のものが応答しています", "WaveLogの受け口ではありません。引き取れます", true)
            }
            Seen::Timeout | Seen::Mute => (
                "timeout",
                "書込役から返事がありません",
                "PCが落ちているか、スリープ中か、ネットワークが届いていません（こちらからは見分けられません）。引き取れます",
                true,
            ),
            Seen::NoRoute => {
                ("unreachable", "書込役への経路がありません", "PCが落ちているか、ネットワークが切れています。引き取れます", true)
            }
            Seen::UnknownHost => ("unknown-host", "書込役の名前が引けません", "その端末がネットワークに居ません。引き取れます", true),
            Seen::Error => ("error", "書込役へ届きません", "理由は下に出ています。引き取れます", true),
            Seen::NoUrl => ("no-url", "書込役の受け口が分かりません", "目印に受け口のURLが入っていません。引き取れます", true),
        }
    }
}

fn knock(base: &str) -> (Seen, String) {
    match owner_wire::call(base, "GET", "/owner/ping", None, b"", CONNECT, CONNECT) {
        Ok((200, b)) if serde_json::from_slice::<Value>(&b).is_ok_and(|v| s(&v, "app_id") == APP_ID) => {
            (Seen::Alive, format!("{base}: 応答あり"))
        }
        Ok(_) => (Seen::OtherApp, format!("{base}: 別のものが応答しました")),
        Err(e) => {
            let seen = match e {
                Miss::Name(_) => Seen::UnknownHost,
                Miss::Refused(_) => Seen::Refused,
                Miss::NoRoute(_) => Seen::NoRoute,
                Miss::Timeout(_) => Seen::Timeout,
                Miss::NoAnswer(_) => Seen::Mute,
                Miss::Other(_) => Seen::Error,
            };
            (seen, format!("{base}: {}", e.text()))
        }
    }
}

// ---- 書込役 -----------------------------------------------------------------------------------------

#[derive(Default)]
struct State {
    owner: bool,
    /// 最後に読んだ（書いた）目印。変えるのは [`State::mark`] だけ。
    marker: Value,
    /// その目印の延ばしを、最後に見たとき（**この PC の時計で**測る。相手の時計とずれていても、途切れたことは分かる）。
    seen: Option<Instant>,
    /// 最後に話せた行き先。
    url: String,
    last_error: String,
    relays: u64,
    relay_fail: u64,
    down_until: f64,
    down_why: String,
    running: bool,
    door: Option<Listener>,
    /// 書込役からの知らせを、いま待てているか。
    news: bool,
}

impl State {
    fn mark(&mut self, v: Value) {
        if s(&v, "id") != s(&self.marker, "id") {
            (self.down_until, self.down_why) = (0.0, String::new()); // 書込役が替わったら、前の人に届かなかったことは忘れる
        }
        if self.seen.is_none() || (s(&v, "id"), beat(&v)) != (s(&self.marker, "id"), beat(&self.marker)) {
            self.seen = Some(Instant::now());
        }
        self.marker = v;
    }
}

pub struct Owner {
    /// このプロセスの札と、受け口の合言葉。
    id: String,
    token: String,
    st: Mutex<State>,
    /// 引き継ぎは1つずつ（同時に頼めなかった書込が、それぞれ名乗らないように）。
    turn: Mutex<()>,
}

impl Owner {
    fn new() -> Owner {
        Owner { id: master_service::new_token(), token: master_service::new_token(), st: Mutex::default(), turn: Mutex::default() }
    }

    fn st(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn read(&self, path: &Path) -> Option<Value> {
        read_marker(path).map_err(|e| self.st().last_error = e).ok()
    }

    fn save(&self, path: &Path, v: &Value) -> bool {
        write_marker(path, v).map_err(|e| self.st().last_error = e).is_ok()
    }

    fn yield_to(&self, marker: Value) -> bool {
        let mut st = self.st();
        st.owner = false;
        st.mark(marker);
        false
    }

    /// 書込役になる・延ばす。待つのは**新しく名乗るとき**だけ（延ばすときは取り合いが起きない）。
    /// `over` は引き取ってよい相手の札。生きている目印でも、**その相手のときだけ**上書きする（先に引き継いだ別の端末を消さない）。
    fn claim(self: &Arc<Self>, c: &Conf, over: Option<&str>, taken: Option<Value>, me: &(String, String), wait: &dyn Fn()) -> bool {
        let Some(path) = c.on() else { return false };
        let theirs = |m: &Value| s(m, "id") != self.id && alive(m, c.ttl) && over != Some(&s(m, "id"));
        let Some(mut cur) = self.read(path) else { return false };
        if theirs(&cur) {
            return self.yield_to(cur);
        }
        let mine = s(&cur, "id") == self.id;
        if !mine {
            self.open_door(c);
        }
        let urls = my_urls(c.port);
        if !mine {
            // 受け口と行き先の支度は数秒かかることがある。そのあいだに名乗った端末を消さないよう、書く直前にもう一度見る
            let Some(again) = self.read(path) else { return false };
            if theirs(&again) {
                return self.yield_to(again);
            }
            cur = again;
        }
        let t = now();
        let mut v = json!({"id": self.id, "app_id": APP_ID, "token": self.token, "urls": urls, "port": c.port, "login": me.0, "pc": me.1,
                           "beat": t, "since": if mine { cur["since"].clone() } else { json!(t) }});
        // 誰から引き取ったかは、延ばすたびに消さない
        if let Some(from) = taken.or_else(|| cur.get("taken_from").filter(|_| mine).cloned()) {
            v["taken_from"] = from;
        }
        if !self.save(path, &v) {
            return false;
        }
        if !mine {
            wait();
            match self.read(path) {
                Some(again) if s(&again, "id") == self.id => {}
                got => return self.yield_to(got.unwrap_or(Value::Null)),
            }
        }
        let mut st = self.st();
        st.owner = true;
        st.url = urls.first().cloned().unwrap_or_default();
        st.mark(v);
        drop(st);
        if !mine {
            log(Level::Info, &format!("共有スケジュールの書込役になりました（受け口 {}）", urls.join(", ")));
        }
        true
    }

    /// 書込役をやめる（自分の目印だけ消す）。
    fn resign(&self, path: &Path) {
        if self.read(path).is_some_and(|m| s(&m, "id") == self.id) {
            atomic_io::unlink(path, atomic_io::DEFAULT_BUDGET_SEC, true);
        }
        self.st().owner = false;
    }

    /// 書込を頼むべきか（生きている書込役が別に居て、最近届かなかったのでなければ）。
    fn should_relay(&self, c: &Conf) -> bool {
        let st = self.st();
        c.on().is_some() && !st.owner && now() >= st.down_until && !s(&st.marker, "token").is_empty() && alive(&st.marker, c.ttl)
    }

    /// 書込役へ頼む。戻りは相手の答え、頼めなければ理由。
    fn relay(&self, path: &Path, door: &str, body: &Value, w: &Caller) -> Result<(u16, Value), Lost> {
        let mut marker = self.st().marker.clone();
        let mut got = self.ask_owner(&marker, door, body, w);
        if got == Err(Ask1::BadToken) {
            // 書込役が入れ替わった直後は手元の目印が古い。読み直して、合言葉が変わっていれば1回だけやり直す
            if let Some(fresh) = self.read(path).filter(|f| !s(f, "token").is_empty() && s(f, "token") != s(&marker, "token")) {
                self.st().mark(fresh.clone());
                got = self.ask_owner(&fresh, door, body, w);
                marker = fresh;
            }
        }
        let mut st = self.st();
        match got {
            Ok((url, status, v)) => {
                st.relays += 1;
                st.url = url;
                Ok((status, v))
            }
            Err(e) => {
                let (gone, why) = match e {
                    Ask1::BadToken => (None, "持ち主の合言葉が合いません".to_string()),
                    Ask1::Denied(t) => (None, format!("書込役が受け付けませんでした: {t}")),
                    // 相手は**頼むときに使った目印**から（待つあいだに別の端末が引き継いでいると、手元の目印はもうその端末の物）
                    Ask1::Missed(t, shut) => (Some(Gone { id: s(&marker, "id"), shut }), t),
                };
                st.relay_fail += 1;
                st.last_error = why.clone();
                Err(Lost { gone, why })
            }
        }
    }

    /// 目印の行き先（前に話せた所から）。
    fn urls_from(&self, marker: &Value) -> Vec<String> {
        let mut urls = urls_of(marker);
        let last = self.st().url.clone();
        urls.sort_by_key(|u| *u != last);
        urls
    }

    fn ask_owner(&self, marker: &Value, door: &str, body: &Value, w: &Caller) -> Result<(String, u16, Value), Ask1> {
        let urls = self.urls_from(marker);
        let raw = json!({"path": door, "body": body, "login": w.login, "pc": w.pc, "mode": w.mode}).to_string();
        let (mut why, mut shut) = ("書込役の受け口が分かりません".to_string(), !urls.is_empty());
        for u in urls {
            let r =
                owner_wire::call(&u, "POST", "/owner/relay", Some((TOKEN_HEADER, &s(marker, "token"))), raw.as_bytes(), CONNECT, ANSWER);
            match r {
                Ok((status, b)) => {
                    let v = serde_json::from_slice(&b).ok().filter(Value::is_object).unwrap_or_else(|| json!({}));
                    return match status {
                        // 断りは画面へ出さない。自分で書く道が同じ決まりで確かめ直す（前の版の書込役は自分のモードで断ることがある）
                        403 if s(&v, "error") == BAD_TOKEN => Err(Ask1::BadToken),
                        403 => Err(Ask1::Denied(s(&v, "error"))),
                        _ => Ok((u, status, v)),
                    };
                }
                // 頼みは届いた（書かれたかもしれない）。別の行き先へ同じ頼みを重ねない
                Err(Miss::NoAnswer(t)) => return Err(Ask1::Missed(format!("{u}: {t}"), false)),
                Err(e) => {
                    shut &= matches!(e, Miss::Refused(_));
                    why = format!("{u}: {}", e.text());
                }
            }
        }
        Err(Ask1::Missed(why, shut))
    }

    /// 書込役が応答するか、しないならなぜか。確かめるだけ（共有へ書かない）。
    fn probe(&self, c: &Conf) -> (Seen, Value) {
        let Some(path) = c.on() else {
            return (
                Seen::Nobody,
                json!({"state": "none", "label": "書込役を使わない設定です", "note": "マスタ管理 > 共通設定で入れられます", "canTake": false, "tried": []}),
            );
        };
        let say = |seen: Seen, tried: Vec<Value>, m: &Value| {
            let (state, label, note, take) = seen.words();
            let nobody = format!("次の巡回（最大{}秒）でどれかの端末が名乗り出ます", c.beat_sec());
            let v = json!({"state": state, "label": label, "note": if seen == Seen::Nobody { &nobody } else { note }, "canTake": take,
                           "ownerPc": s(m, "pc"), "ownerLogin": s(m, "login"), "aliveSec": beat(m).map(|b| tenth(now() - b)),
                           "ttlSec": c.ttl, "tried": tried});
            (seen, v)
        };
        let known = {
            let st = self.st();
            if st.owner {
                return say(Seen::Me, vec![], &st.marker);
            }
            st.marker.clone()
        };
        // 目印を読めないあいだは、決めつけて引き取らせない
        let Some(marker) = self.read(path).filter(|m| !s(m, "id").is_empty()) else { return say(Seen::Nobody, vec![], &known) };
        self.st().mark(marker.clone());
        let (mut worst, mut tried) = (None, Vec::new());
        for u in urls_of(&marker) {
            let (seen, detail) = knock(&u);
            tried.push(json!({"url": u, "state": seen.words().0, "detail": detail}));
            if seen == Seen::Alive {
                return say(seen, tried, &marker);
            }
            worst = worst.filter(|w| *w >= seen).or(Some(seen));
        }
        say(worst.unwrap_or(Seen::NoUrl), tried, &marker)
    }

    /// 書込役を引き取る。**応答しないときだけ**（生きている相手から奪うと、二重に書ける状態を作る）。
    fn take_over(self: &Arc<Self>, c: &Conf, me: &(String, String), wait: &dyn Fn()) -> (bool, bool, Value) {
        let (seen, probe) = self.probe(c);
        if !seen.words().3 {
            return (false, false, probe);
        }
        let ok = self.take_from(c, &probe, me, false, wait);
        (true, ok, probe)
    }

    /// 応答しないと分かった相手（手元の目印）から引き取る。`auto` は人が押したのでなく、頼めなかった端末が自分で引き継いだか。
    fn take_from(self: &Arc<Self>, c: &Conf, probe: &Value, me: &(String, String), auto: bool, wait: &dyn Fn()) -> bool {
        let prev = self.st().marker.clone();
        let from = json!({"pc": s(&prev, "pc"), "login": s(&prev, "login"), "state": probe["state"], "auto": auto,
                          "by_login": me.0, "by_pc": me.1, "at": now()});
        let ok = self.claim(c, Some(&s(&prev, "id")), Some(from), me, wait);
        if ok {
            let who = Some(s(&prev, "pc")).filter(|p| !p.is_empty()).unwrap_or_else(|| "不明".into());
            log(Level::Info, &format!("書込役を引き取りました（{who} → このPC / 理由: {}）", s(probe, "state")));
        }
        ok
    }

    /// 届かず、引き継ぎもしなかった。次の書込は待たせない（目印は期限まで生きて見えるので、覚えないと書くたびに待つ）。
    fn rest(&self, gone: &str, why: &str) {
        let mut st = self.st();
        if s(&st.marker, "id") != gone {
            return; // もう別の端末に替わっている
        }
        (st.down_until, st.down_why) = (now() + DOWN_SEC, why.to_string());
    }

    /// 目印の延ばしが途切れてから、どれだけ経ったか（この PC が見ていた長さ）。
    fn silent_for(&self) -> Duration {
        self.st().seen.map_or(Duration::ZERO, |at| at.elapsed())
    }

    /// 頼めなかった書込役が落ちていれば、引き継ぐ（§9.840）。戻りは「頼む相手が替わったか」（自分になった・ほかの端末が先になった）。
    /// アプリだけが落ちた（`shut`）ならその場で。届かないだけなら、目印の延ばしも途切れるまで待つ（待たずに `false`）。
    fn succeed(self: &Arc<Self>, gone: &Gone, c: &Conf, me: &(String, String), wait: &dyn Fn()) -> bool {
        let _one = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let replaced = || {
            let st = self.st();
            st.owner || s(&st.marker, "id") != gone.id
        };
        if replaced() {
            return true;
        }
        // 叩き直す前に目印を見る（ほかの端末が先に引き継いだ・片付けて終わったのなら、それで分かる）
        let Some(cur) = c.on().and_then(|p| self.read(p)) else { return false };
        if s(&cur, "id").is_empty() {
            self.claim(c, None, None, me, wait);
        } else {
            self.st().mark(cur);
            if replaced() {
                return true;
            }
            if !gone.shut && self.silent_for() < c.silence() {
                return false;
            }
            let (seen, probe) = self.probe(c);
            if replaced() {
                return true;
            }
            let sure = seen != Seen::Mute || self.silent_for() >= c.silence();
            if !sure || !seen.words().3 || !self.open_door(c) {
                return false;
            }
            self.take_from(c, &probe, me, true, wait);
        }
        self.fit_door(c);
        replaced()
    }

    /// 書込役の受け口につないで、誰かが書くのを待つ（1回ぶん・§9.841）。書かれたらすぐ取り込む。戻りは次に待ち始めるまでの長さ。
    fn follow(self: &Arc<Self>, c: &Conf) -> Duration {
        let sit = |on: bool| self.st().news = on;
        if !self.should_relay(c) {
            sit(false);
            return NEWS_GAP; // 自分が書込役・まだ居ない・休んでいる
        }
        let marker = self.st().marker.clone();
        // 待ち始める番号は、知っているいちばん新しい物（写しがまだ届いていない番号で、すぐ起こされ続けない）
        let after = schedule_watch::with(|w| w.revision.max(Some(w.expect).filter(|e| *e > 0)));
        let (body, token) = (json!({"after": after}).to_string(), s(&marker, "token"));
        for u in self.urls_from(&marker) {
            sit(true);
            let at = Instant::now();
            let total = NEWS_HOLD + NEWS_SPARE;
            match owner_wire::call(&u, "POST", "/owner/news", Some((TOKEN_HEADER, &token)), body.as_bytes(), CONNECT, total) {
                Ok((200, b)) => {
                    let rev = serde_json::from_slice::<Value>(&b).ok().and_then(|v| v["revision"].as_i64());
                    if rev <= after {
                        return Duration::ZERO; // 変わらないまま待ちの上限が来た
                    }
                    let at = Instant::now();
                    self.catch_up(rev);
                    return NEWS_GAP.max(at.elapsed() * NEWS_EASE);
                }
                Ok(_) => break, // 前の版（この口が無い）・合言葉が替わった・席が無い
                // 待っているあいだに線が切れた。書込役のアプリが終わった（PC が落ちたのなら、切れずに黙る）
                Err(Miss::NoAnswer(_)) if at.elapsed() < total => {
                    sit(false);
                    let gone = Gone { id: s(&marker, "id"), shut: true };
                    let next = self.succeed(&gone, c, &plan_live::me(), &sleep_claim);
                    return if next { Duration::ZERO } else { NEWS_GAP };
                }
                Err(_) => {}
            }
        }
        sit(false);
        NEWS_RETRY
    }

    /// 番号 `rev` まで書かれたと聞いた。共有の写しがそこへ届くまで、少しずつ間を広げて見に行く。
    fn catch_up(&self, rev: Option<i64>) {
        schedule_watcher::caught(rev);
        for sec in NEWS_LATE {
            if schedule_watch::with(|w| w.revision) >= rev {
                return;
            }
            std::thread::sleep(Duration::from_secs(sec));
            schedule_watcher::caught(rev);
        }
    }

    /// 画面へ出す状態。
    fn status(&self, c: &Conf) -> Map<String, Value> {
        // 切ってあるときは名前を引きに行かない（使っていない機能のために定期的に待たせない）
        let mine = if c.enabled { my_urls(c.port) } else { vec![] };
        let st = self.st();
        let (m, t) = (&st.marker, now());
        let v = json!({
            "enabled": c.enabled, "configured": c.marker.is_some(), "running": st.running, "isOwner": st.owner,
            "ownerPc": s(m, "pc"), "ownerLogin": s(m, "login"), "ownerUrl": st.url, "ownerAliveSec": beat(m).map(|b| tenth(t - b)),
            "ttlSec": c.ttl, "port": c.port, "relays": st.relays, "relayFail": st.relay_fail, "lastError": st.last_error,
            // 中継を休んでいるあいだは自分で書く。その理由を画面が言えるように
            "relayDownSec": tenth((st.down_until - t).max(0.0)), "relayDownWhy": st.down_why,
            "news": st.owner || st.news, "takenFrom": m.get("taken_from").filter(|v| !v.is_null()), "myUrls": mine,
        });
        v.as_object().cloned().unwrap_or_default()
    }

    // ---- 受け口 ------------------------------------------------------------------------------------

    fn answer(&self, r: Request) -> (u16, Value) {
        let no = |status: u16, t: String| (status, json!({"error": t}));
        match (r.method.as_str(), r.path.as_str()) {
            // 誰でも叩けるので、名前だけ返す
            ("GET", "/owner/ping") => (200, json!({"ok": true, "app_id": APP_ID, "id": self.id, "pc": s(&self.st().marker, "pc")})),
            ("POST", "/owner/relay") if r.header(TOKEN_HEADER) != self.token => no(403, BAD_TOKEN.into()),
            ("POST", "/owner/relay") => {
                let v: Value = match serde_json::from_slice(&r.body) {
                    Ok(v) => v,
                    Err(e) => return no(400, format!("読めません: {e}")),
                };
                let (door, empty) = (s(&v, "path"), Map::new());
                let who = Caller { login: s(&v, "login"), pc: s(&v, "pc"), mode: s(&v, "mode"), relayed: true };
                let body = v.get("body").and_then(Value::as_object).unwrap_or(&empty);
                match plan_change::relayed(&door, body, who) {
                    None => no(403, format!("この操作は受け付けません: {door}")),
                    Some(a) => (a.status, serde_json::from_slice(&a.body).unwrap_or(Value::Null)),
                }
            }
            ("POST", "/owner/news") if r.header(TOKEN_HEADER) != self.token => no(403, BAD_TOKEN.into()),
            ("POST", "/owner/news") => {
                static SEATS: AtomicUsize = AtomicUsize::new(0);
                let _seat = Seat::take(&SEATS);
                if SEATS.load(Ordering::SeqCst) > NEWS_SEATS {
                    return no(503, "待っている PC が多すぎます".into());
                }
                let after = serde_json::from_slice::<Value>(&r.body).ok().and_then(|v| v.get("after").and_then(Value::as_i64));
                // 頼んだ側の番号より進むまで（こちらが遅れているときに、すぐ答えて回し続けない）
                (200, json!({"ok": true, "revision": schedule_watch::wait_news(NEWS_HOLD, |rev| rev > after)}))
            }
            _ => no(404, "not found".into()),
        }
    }

    /// 受け口を、いまの役と設定に合わせる（書込役のときだけ開く・ポートを変えたら掴み直す）。
    fn fit_door(self: &Arc<Self>, c: &Conf) {
        if self.st().owner && c.on().is_some() {
            self.open_door(c);
            return;
        }
        let old = self.st().door.take();
        drop(old); // 閉じるのは錠の外で（起こす接続を1つ張る）
    }

    /// 受け口を開ける（開いていればそのまま）。戻りは開いているか。
    fn open_door(self: &Arc<Self>, c: &Conf) -> bool {
        let old = {
            let mut st = self.st();
            if st.door.as_ref().is_some_and(|d| d.port == c.port) {
                return true;
            }
            st.door.take()
        };
        drop(old);
        let me = self.clone();
        match owner_wire::listen(c.port, Arc::new(move |r| me.answer(r))) {
            Ok(d) => {
                self.st().door = Some(d);
                true
            }
            Err(e) => {
                let why = format!("受け口を開けません({}): {e}", c.port);
                log(Level::Warning, &format!("書込役の{why}"));
                self.st().last_error = why;
                false
            }
        }
    }
}

/// 頼めなかった理由。
#[derive(Debug, PartialEq)]
enum Ask1 {
    BadToken,
    Denied(String),
    /// 届かなかった理由と、どの行き先も「PC は応えるのに受け口が閉じている」だったか。
    Missed(String, bool),
}

/// 届かなかった書込役（目印の札）。`shut` は、PC は応えるのに受け口が閉じている（アプリが落ちた）と分かったか。
#[derive(Debug)]
struct Gone {
    id: String,
    shut: bool,
}

/// 頼めなかった書込。届いて断られたのなら `gone` は `None`。
#[derive(Debug)]
struct Lost {
    gone: Option<Gone>,
    why: String,
}

/// 知らせを待つ席（離れたら空ける）。
struct Seat<'a>(&'a AtomicUsize);

impl<'a> Seat<'a> {
    fn take(n: &'a AtomicUsize) -> Seat<'a> {
        n.fetch_add(1, Ordering::SeqCst);
        Seat(n)
    }
}

impl Drop for Seat<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn owner() -> &'static Arc<Owner> {
    static O: OnceLock<Arc<Owner>> = OnceLock::new();
    O.get_or_init(|| Arc::new(Owner::new()))
}

fn sleep_claim() {
    std::thread::sleep(CLAIM_WAIT);
}

// ---- 周回 -------------------------------------------------------------------------------------------

static WAKE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

fn wake() {
    *WAKE.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
    WAKE.1.notify_all();
}

fn wait(d: Duration) {
    let g = WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
    let (mut g, _) = WAKE.1.wait_timeout_while(g, d, |w| !*w).unwrap_or_else(|e| e.into_inner());
    *g = false;
}

/// 書込役の見張りを始める（窓の exe と HTTP の入口が起動時に呼ぶ。2回目以降は何もしない）。
pub fn start() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(|| loop {
            let (o, from) = (owner(), Instant::now());
            let (rest, to) = (o.follow(&Conf::live()), s(&o.st().marker, "id"));
            // 休んでいるあいだに書込役が替わったら、すぐそちらへつなぐ
            while from.elapsed() < rest && s(&o.st().marker, "id") == to {
                std::thread::sleep(NEWS_GAP.min(rest));
            }
        });
        std::thread::spawn(|| {
            let o = owner();
            o.st().running = true;
            if !Conf::live().enabled {
                log(Level::Info, "共有スケジュールの書込役: 使わない設定（各端末が自分で共有へ書きます）");
            }
            wait(FIRST_WAIT);
            loop {
                let c = Conf::live();
                if c.on().is_some() {
                    let me = plan_live::me();
                    if !o.claim(&c, None, None, &me, &sleep_claim) && o.silent_for() >= c.silence() {
                        let gone = Gone { id: s(&o.st().marker, "id"), shut: false };
                        o.succeed(&gone, &c, &me, &sleep_claim);
                    }
                } else {
                    o.st().owner = false;
                }
                o.fit_door(&c);
                wait(Duration::from_secs(if c.on().is_some() { c.beat_sec() } else { OFF_WAIT_SEC }));
            }
        });
    });
}

/// 終わるとき: 書込役をやめ（次の端末が期限を待たずに引き継げる）、編集セッションを手放す。共有が遅くても閉じるのを待たせない。
/// 戻りは（書込役だったか, 手放した設備）。
pub fn leave() -> (bool, Vec<String>) {
    let sessions = std::thread::spawn(crate::schedule_sessions::release_at_exit);
    let was = resign_at_exit();
    (was, sessions.join().unwrap_or_default())
}

fn resign_at_exit() -> bool {
    let o = owner();
    let was = {
        let mut st = o.st();
        st.door.take(); // もう頼みを受けない
        std::mem::take(&mut st.owner)
    };
    let Some(path) = Conf::live().marker.filter(|_| was) else { return false };
    let (done, end) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        o.resign(&path);
        let _ = done.send(());
    });
    end.recv_timeout(EXIT_BUDGET).is_ok()
}

// ---- 書く側が使う -------------------------------------------------------------------------------------

/// 頼んだ結果。
pub enum Relayed {
    /// 頼まない（自分が書込役・居ない・休んでいる）。
    No,
    /// 書込役の答えそのまま（423 の編集中・409 の食い違いも同じ言葉で画面へ届く）。
    Done(Reply),
    /// 頼めなかった。自分で書き、その理由を画面へ言う。
    Failed(String),
}

/// 生きている書込役が別に居れば、この書込を頼む。
pub fn relay(door: &str, body: &Map<String, Value>, w: &Caller) -> Relayed {
    let (o, c) = (owner(), Conf::live());
    let Some(path) = c.on().filter(|_| o.should_relay(&c)) else { return Relayed::No };
    let body = Value::Object(body.clone());
    let mut got = o.relay(path, door, &body, w);
    // 落ちていれば引き継ぐ。自分がなれば自分で書き、ほかの端末がなっていれば、そちらへ頼み直す（何台もが同時に名乗ると、
    // 頼み直した相手がもう次の端末へ譲っていることがあるので、数回まで追いかける）
    for _ in 0..FOLLOW {
        let Err(Lost { gone: Some(gone), .. }) = &got else { break };
        if !o.succeed(gone, &c, &plan_live::me(), &sleep_claim) {
            break;
        }
        if !o.should_relay(&c) {
            return Relayed::No;
        }
        got = o.relay(path, door, &body, w);
    }
    match got {
        Err(Lost { gone, why }) => {
            if let Some(g) = gone {
                o.rest(&g.id, &why);
            }
            log(Level::Warning, &format!("書込役へ頼めなかったので自分で書きます({door}): {why}"));
            wake();
            Relayed::Failed(why)
        }
        Ok((status, mut v)) => {
            if status < 400 {
                schedule_watcher::caught(v.get("revision").and_then(Value::as_i64));
                // 書いた本人の写しだけが古いまま、にしない
            }
            v["relayedTo"] = json!(s(&o.st().marker, "pc"));
            Relayed::Done(Reply::json(status, &v))
        }
    }
}

// ---- 口 ---------------------------------------------------------------------------------------------

/// `GET /api/schedule/owner-status`（誰が書込役で、どの行き先で話しているか）。
pub fn status_get(_ask: &Ask) -> Reply {
    let mut v = owner().status(&Conf::live());
    v.insert("ok".into(), json!(true));
    Reply::json(200, &Value::Object(v))
}

/// `POST /api/schedule/owner-probe`（確かめるだけなので、どのモードからも通す）。
pub fn probe_post(_ask: &Ask) -> Reply {
    Reply::json(200, &json!({"ok": true, "probe": owner().probe(&Conf::live()).1}))
}

/// `POST /api/schedule/owner-take`。応答する書込役からは引き取らない（409）。
pub fn take_post(_ask: &Ask) -> Reply {
    if let Some(r) = crate::master_http::denied("schedule", "schedule.owner_take") {
        return r;
    }
    let (o, c) = (owner(), Conf::live());
    let (can, ok, probe) = o.take_over(&c, &plan_live::me(), &sleep_claim);
    if !can {
        return Reply::json(409, &json!({"error": probe["label"], "probe": probe}));
    }
    if !ok {
        return Reply::json(503, &json!({"error": "引き取れませんでした（共有の目印を書けません）", "probe": probe}));
    }
    wake(); // すぐ受け口を開く
    let mut v = o.status(&c);
    v.extend([("ok".to_string(), json!(true)), ("probe".to_string(), probe)]);
    Reply::json(200, &Value::Object(v))
}

/// 別の端末が書込役か（この端末は書かずに頼む側か）。裏で実績を残す見回りが、書いてよい端末かを確かめる。
pub fn relaying() -> bool {
    owner().should_relay(&Conf::live())
}
