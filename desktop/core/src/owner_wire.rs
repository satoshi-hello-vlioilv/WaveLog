//! 書込役と頼む端末のあいだの小さな HTTP（§9.792）。受け口（聞く側）と、頼む側の1往復だけを持つ。
//!
//! 形は前の版（Python の `http.server`／`urllib`）と同じ——版の違う PC が混ざっているあいだも、互いに頼める。
//! 受け口は LAN に開くので、**合言葉を確かめる前に使わせる物に上限を置く**: 見出し・本文・読み待ちの合計・同時の接続の数。
//! 断るときも本文は読み切ってから答える（読まずに閉じると、頼んだ側には断りでなく通信の失敗に見える）。

use serde_json::Value;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 受け口が受け取る本文の上限（まとめ書込でも数十 KB）。
pub const MAX_BODY: usize = 8 * 1024 * 1024;
const MAX_HEAD: u64 = 64 * 1024;
/// 1つの依頼を読み終えるまでの上限。頼む側の待ち（12秒）より短い——長くしても、もう誰も待っていない。
pub const READ_LIMIT: Duration = Duration::from_secs(10);
/// 同時に相手をする接続の数。繋いで黙る相手が並んでも、ここで止まる（知らせを待つ PC が1台につき1本を握る・§9.841）。
const MAX_OPEN: usize = 128;

/// 残りの時間だけ待つ読み手（1回ごとの待ちでなく、**合計**で切る。1バイトずつ送って居座れないように）。
struct Until {
    s: TcpStream,
    end: Instant,
}

impl Read for Until {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.s.set_read_timeout(Some(left))?;
        self.s.read(buf)
    }
}

fn bad(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.to_string())
}

/// 最初の1行と見出しを読む。
fn read_head<R: BufRead>(r: &mut R) -> io::Result<(String, Vec<(String, String)>)> {
    let mut lines = r.by_ref().take(MAX_HEAD).lines();
    let first = lines.next().ok_or_else(|| bad("何も届きません"))??;
    let mut headers = Vec::new();
    for l in lines {
        let l = l?;
        if l.is_empty() {
            return Ok((first, headers));
        }
        if let Some((k, v)) = l.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    Err(bad("見出しが途中で切れています"))
}

fn header<'a>(h: &'a [(String, String)], name: &str) -> Option<&'a str> {
    h.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

// ---- 受け口 -----------------------------------------------------------------------------------------

/// 届いた依頼。
pub struct Request {
    pub method: String,
    pub path: String,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> &str {
        header(&self.headers, name).unwrap_or("")
    }
}

pub type Handler = Arc<dyn Fn(Request) -> (u16, Value) + Send + Sync>;

/// 開いている受け口。落とすと閉じる。
pub struct Listener {
    pub port: u16,
    stop: Arc<AtomicBool>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // 待っている accept を起こす（起こされた側が旗を見て終わり、ポートを放す）
        let _ = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], self.port)), Duration::from_millis(300));
    }
}

/// `port` を LAN へ開く（0 なら空いているポート）。
pub fn listen(port: u16, handler: Handler) -> io::Result<Listener> {
    let sock = TcpListener::bind(("0.0.0.0", port))?;
    let port = sock.local_addr()?.port();
    let stop = Arc::new(AtomicBool::new(false));
    let (seen, open) = (stop.clone(), Arc::new(AtomicUsize::new(0)));
    std::thread::spawn(move || {
        for s in sock.incoming() {
            if seen.load(Ordering::SeqCst) {
                return;
            }
            let Ok(s) = s else {
                std::thread::sleep(Duration::from_millis(50)); // 一時の失敗（口の数が尽きた等）で空回りしない
                continue;
            };
            if open.fetch_add(1, Ordering::SeqCst) >= MAX_OPEN {
                open.fetch_sub(1, Ordering::SeqCst);
                continue; // 閉じる。頼んだ側は自分で書く道へ落ちる
            }
            let (handler, open) = (handler.clone(), open.clone());
            std::thread::spawn(move || {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| serve(s, &handler)));
                open.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
    Ok(Listener { port, stop })
}

fn serve(s: TcpStream, handler: &Handler) -> io::Result<()> {
    let mut out = s.try_clone()?;
    out.set_write_timeout(Some(READ_LIMIT))?;
    let mut r = BufReader::new(Until { s, end: Instant::now() + READ_LIMIT });
    let (first, headers) = read_head(&mut r)?;
    let mut w = first.split_whitespace();
    let (method, path) = (w.next().unwrap_or("").to_string(), w.next().unwrap_or("").to_string());
    let n: u64 = header(&headers, "Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut body = Vec::new();
    r.by_ref().take(n.min(MAX_BODY as u64)).read_to_end(&mut body)?;
    let (status, v) = if n > MAX_BODY as u64 {
        (413, serde_json::json!({"error": "依頼が大きすぎます"}))
    } else if (body.len() as u64) < n {
        return Err(bad("本文が途中で切れています"));
    } else {
        handler(Request { method, path, headers, body })
    };
    let raw = serde_json::to_vec(&v).unwrap_or_default();
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        if status < 400 { "OK" } else { "Refused" },
        raw.len()
    );
    out.write_all(head.as_bytes())?;
    out.write_all(&raw)
}

// ---- 頼む側 -----------------------------------------------------------------------------------------

/// 答えをもらえなかった理由。**分けるのは、打つ手が違うものだけ**。
#[derive(Debug, PartialEq)]
pub enum Miss {
    /// 名前が引けない。
    Name(String),
    /// PC は居るが、そのポートで誰も聞いていない。
    Refused(String),
    /// 経路が無い。
    NoRoute(String),
    /// 繋がらないまま時間切れ。
    Timeout(String),
    /// 繋がって頼んだが、答えが返らない・読めない（**書かれたかもしれない**）。
    NoAnswer(String),
    Other(String),
}

impl Miss {
    pub fn text(&self) -> &str {
        match self {
            Miss::Name(t) | Miss::Refused(t) | Miss::NoRoute(t) | Miss::Timeout(t) | Miss::NoAnswer(t) | Miss::Other(t) => t,
        }
    }
}

fn miss_of(e: &io::Error) -> Miss {
    let t = e.to_string();
    // 10051・10065・113・101 は「網か相手へ届く道が無い」（Windows と Linux）
    if matches!(e.raw_os_error(), Some(10051 | 10065 | 113 | 101)) {
        return Miss::NoRoute(t);
    }
    match e.kind() {
        io::ErrorKind::ConnectionRefused => Miss::Refused(t),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => Miss::Timeout("時間切れ".into()),
        _ => Miss::Other(t),
    }
}

/// `http://名前:ポート` → （名前, ポート）。
fn host_of(base: &str) -> Option<(String, u16)> {
    let rest = base.trim().strip_prefix("http://")?.trim_end_matches('/');
    let (h, p) = rest.rsplit_once(':')?;
    Some((h.to_string(), p.parse().ok()?)).filter(|(h, _)| !h.is_empty())
}

/// 名前を引く。受け口は IPv4 だけで聞くので IPv4 だけを返す。名前引きは OS の都合で長く止まるので、待つのは `wait` まで。
fn addrs(host: &str, port: u16, wait: Duration) -> Result<Vec<SocketAddr>, Miss> {
    let (tx, rx) = std::sync::mpsc::channel();
    let host = host.to_string();
    std::thread::spawn(move || {
        let _ = tx.send((host.as_str(), port).to_socket_addrs().map(|a| a.filter(SocketAddr::is_ipv4).collect::<Vec<_>>()));
    });
    match rx.recv_timeout(wait) {
        Ok(Ok(v)) if !v.is_empty() => Ok(v),
        Ok(Ok(_)) => Err(Miss::Name("IPv4 のアドレスがありません".into())),
        Ok(Err(e)) => Err(Miss::Name(e.to_string())),
        Err(_) => Err(Miss::Timeout("名前引きが時間切れ".into())),
    }
}

/// 1往復（`connect`＝繋がるまでの上限・`total`＝頼んでから答えを読み終えるまでの上限）。
pub fn call(
    base: &str,
    method: &str,
    path: &str,
    token: Option<(&str, &str)>,
    body: &[u8],
    connect: Duration,
    total: Duration,
) -> Result<(u16, Vec<u8>), Miss> {
    let (host, port) = host_of(base).ok_or_else(|| Miss::Other(format!("行き先を読めません: {base}")))?;
    let mut last = Miss::Other("行き先がありません".into());
    for a in addrs(&host, port, connect)? {
        match TcpStream::connect_timeout(&a, connect) {
            Ok(s) => {
                return exchange(s, &host, port, method, path, token, body, total).map_err(|e| {
                    let late = matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock);
                    Miss::NoAnswer(if late { format!("{}秒待っても返事がありません", total.as_secs()) } else { e.to_string() })
                })
            }
            Err(e) => last = miss_of(&e),
        }
    }
    Err(last)
}

#[allow(clippy::too_many_arguments)]
fn exchange(
    s: TcpStream,
    host: &str,
    port: u16,
    method: &str,
    path: &str,
    token: Option<(&str, &str)>,
    body: &[u8],
    total: Duration,
) -> io::Result<(u16, Vec<u8>)> {
    let end = Instant::now() + total;
    let mut out = s.try_clone()?;
    out.set_write_timeout(Some(total))?;
    let extra = token.map(|(k, v)| format!("{k}: {v}\r\n")).unwrap_or_default();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    out.write_all(head.as_bytes())?;
    out.write_all(body)?;
    let mut r = BufReader::new(Until { s, end });
    let (first, headers) = read_head(&mut r)?;
    let status = first.split_whitespace().nth(1).and_then(|t| t.parse().ok()).ok_or_else(|| bad("状態の行が読めません"))?;
    let mut got = Vec::new();
    match header(&headers, "Content-Length").and_then(|v| v.parse::<u64>().ok()) {
        Some(n) => {
            r.take(n).read_to_end(&mut got)?;
            if (got.len() as u64) < n {
                return Err(bad("答えが途中で切れています"));
            }
        }
        None => {
            r.read_to_end(&mut got)?;
        }
    }
    Ok((status, got))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const C: Duration = Duration::from_secs(2);

    fn echo() -> Listener {
        listen(
            0,
            Arc::new(|r: Request| {
                (if r.path == "/no" { 403 } else { 200 }, json!({"m": r.method, "t": r.header("x-token"), "n": r.body.len()}))
            }),
        )
        .unwrap()
    }

    fn url(l: &Listener) -> String {
        format!("http://127.0.0.1:{}", l.port)
    }

    #[test]
    fn 往復して_断りも本文つきで届く() {
        let l = echo();
        let (st, b) = call(&url(&l), "POST", "/x", Some(("X-Token", "t")), &vec![b'a'; 300_000], C, C).unwrap();
        assert_eq!((st, serde_json::from_slice::<Value>(&b).unwrap()), (200, json!({"m": "POST", "t": "t", "n": 300_000})));
        assert_eq!(call(&url(&l), "GET", "/no", None, b"", C, C).unwrap().0, 403);
    }

    #[test]
    fn 大きすぎる依頼は読み切ってから断る() {
        let l = echo();
        let mut s = TcpStream::connect(("127.0.0.1", l.port)).unwrap();
        s.write_all(format!("POST /x HTTP/1.1\r\nContent-Length: {}\r\n\r\n", MAX_BODY + 1).as_bytes()).unwrap();
        s.write_all(&vec![b'a'; MAX_BODY]).unwrap();
        let mut t = String::new();
        s.read_to_string(&mut t).unwrap();
        assert!(t.starts_with("HTTP/1.1 413"), "{t}");
    }

    #[test]
    fn 閉じた受け口は断られ_ポートを放す() {
        let l = echo();
        let (u, port) = (url(&l), l.port);
        drop(l);
        // 聞いていないポートでも、Windows は約2秒かけ直してから「断られた」と言う。待ちがそれより短いと「時間切れ」に見える
        let (long, end) = (Duration::from_secs(10), Instant::now() + Duration::from_secs(20));
        let mut got = call(&u, "GET", "/", None, b"", long, C);
        while !matches!(got, Err(Miss::Refused(_))) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
            got = call(&u, "GET", "/", None, b"", long, C);
        }
        assert!(matches!(got, Err(Miss::Refused(_))), "{got:?}");
        assert!(listen(port, Arc::new(|_| (200, Value::Null))).is_ok(), "同じポートを掴み直せる");
    }

    #[test]
    fn 繋がったのに答えが無いのは_届かないとは別に言う() {
        let quiet = TcpListener::bind("127.0.0.1:0").unwrap();
        let u = format!("http://127.0.0.1:{}", quiet.local_addr().unwrap().port());
        let got = call(&u, "POST", "/", None, b"{}", C, Duration::from_millis(200));
        assert!(matches!(got, Err(Miss::NoAnswer(_))), "{got:?}");
    }

    #[test]
    fn 名前が引けない_読めない行き先() {
        assert!(matches!(call("http://no-such-host.invalid:9", "GET", "/", None, b"", C, C), Err(Miss::Name(_) | Miss::Timeout(_))));
        assert!(matches!(call("ftp://x", "GET", "/", None, b"", C, C), Err(Miss::Other(_))));
        assert_eq!(host_of("http://PC-1:5030/"), Some(("PC-1".into(), 5030)));
    }

    #[test]
    fn 少しずつ送って居座る相手は合計の時間で切る() {
        let sock = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut c = TcpStream::connect(sock.local_addr().unwrap()).unwrap();
        let (s, _) = sock.accept().unwrap();
        let t = std::thread::spawn(move || {
            for _ in 0..40 {
                if c.write_all(b"a").is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let start = Instant::now();
        let mut r = BufReader::new(Until { s, end: start + Duration::from_millis(200) });
        assert!(read_head(&mut r).is_err());
        assert!(start.elapsed() < Duration::from_millis(600), "{:?}", start.elapsed());
        drop(r);
        t.join().unwrap();
    }
}
