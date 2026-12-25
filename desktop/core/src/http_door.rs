//! ブラウザが叩く HTTP の入口（§9.836）。開発と網の `wavelog-serve` と、LAN へ開くサーバーの受け口が同じ1つを使う。
//!
//! ここが知っているのは HTTP の読み書きだけ。誰に何を答えるかは、渡された関数が決める。
//!
//! 1つの接続に1本のスレッドを付ける（§9.831）。ブラウザは接続を使い回したまま黙るので、スレッドの数を決めて待ち行列へ積む作りだと、
//! 黙っている接続の後ろに並んだ接続へいつまでも答えが返らない。その代わり、**相手が誰か分かる前に使わせる物に上限を置く**
//! （見出し・本文の大きさ・1つの依頼を読み終えるまでの長さ・黙っている長さ・同時の接続の数）。

use crate::{error_reply, Reply};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_HEAD: usize = 64 * 1024;

/// 1つの受け口の上限。
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub body: u64,
    /// 依頼の最初の1字から読み終えるまで。1字ずつ送って居座れないように、**合計**で切る。
    pub read: Duration,
    /// 次の依頼が来るまで黙っていてよい長さ。
    pub idle: Duration,
    pub connections: usize,
    /// 本文を読む**前に**、大きい物（[`WIDE`]）を受けてよいと認める関数。無ければいつも `body` まで。
    pub wide: Option<Judge>,
}

/// 認めた相手の大きい本文の上限と、読み終えるまでの長さ。
const WIDE: (u64, Duration) = (128 << 20, Duration::from_secs(300));

/// この PC の中からだけ（開発と網）。
pub const HERE: Limits =
    Limits { body: 256 << 20, read: Duration::from_secs(120), idle: Duration::from_secs(3600), connections: 4096, wide: None };
/// LAN から（ブラウザ）。取り込む Excel が数 MB あるので、本文は 32MB まで。
pub const LAN: Limits =
    Limits { body: 32 << 20, read: Duration::from_secs(30), idle: Duration::from_secs(75), connections: 256, wide: None };

/// 見出しだけを見て決める関数（道・見出し）。
pub type Judge = fn(&str, &[(String, String)]) -> bool;

/// 届いた依頼。
pub struct Request {
    pub method: String,
    /// `?` の後ろも含む道。
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub from: IpAddr,
}

impl Request {
    pub fn header(&self, name: &str) -> &str {
        header(&self.headers, name)
    }
}

pub type Handler = Arc<dyn Fn(Request) -> Reply + Send + Sync>;

/// 開いている入口。落とすと閉じる（話している最中の接続は、いまの答えを返し終えてから切れる）。
pub struct Door {
    at: SocketAddr,
    stop: Arc<AtomicBool>,
}

impl Door {
    pub fn port(&self) -> u16 {
        self.at.port()
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // 待っている accept を起こす（起こされた側が旗を見て終わり、ポートを放す）
        let _ = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], self.at.port())), Duration::from_millis(300));
    }
}

/// 残りの時間だけ待つ読み手。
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
    io::Error::new(io::ErrorKind::InvalidData, why)
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> &'a str {
    headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map_or("", |(_, v)| v)
}

/// 最初の1行と見出し。
type Head = (String, Vec<(String, String)>);

/// 相手が接続を閉じたら `None`。
fn read_head(r: &mut impl BufRead) -> io::Result<Option<Head>> {
    let mut left = MAX_HEAD;
    let mut line = || {
        let mut l = Vec::new();
        let n = r.by_ref().take(left as u64).read_until(b'\n', &mut l)?;
        left -= n;
        match l.last() {
            None if left > 0 => Ok(None),
            Some(b'\n') => String::from_utf8(l).map(|l| Some(l.trim_end().to_string())).map_err(|_| bad("見出しの字を読めません")),
            _ => Err(bad("見出しが長すぎるか、途中で切れています")),
        }
    };
    let Some(first) = line()? else { return Ok(None) };
    let mut headers = Vec::new();
    while let Some(l) = line()? {
        match l.split_once(':') {
            _ if l.is_empty() => return Ok(Some((first, headers))),
            Some((k, v)) => headers.push((k.trim().to_string(), v.trim().to_string())),
            None => return Err(bad("見出しを読めません")),
        }
    }
    Err(bad("見出しが途中で切れています"))
}

fn write_reply(out: &mut TcpStream, reply: &Reply, with_body: bool, close: bool) -> io::Result<()> {
    let mut head = format!("HTTP/1.1 {} -\r\nContent-Length: {}\r\n", reply.status, reply.body.len());
    if close {
        head += "Connection: close\r\n";
    }
    for (k, v) in reply.headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("Content-Length")) {
        head += &format!("{k}: {v}\r\n");
    }
    out.write_all((head + "\r\n").as_bytes())?;
    if with_body {
        out.write_all(&reply.body)?;
    }
    Ok(())
}

/// 1つの接続。閉じられるまで、続けて来る依頼に答える。
fn talk(s: TcpStream, lim: Limits, stop: &AtomicBool, handler: &Handler) -> io::Result<()> {
    s.set_nodelay(true)?;
    let (from, mut out) = (s.peer_addr()?.ip(), s.try_clone()?);
    out.set_write_timeout(Some(lim.read))?;
    let mut r = BufReader::new(Until { s, end: Instant::now() });
    loop {
        r.get_mut().end = Instant::now() + lim.idle;
        if r.fill_buf()?.is_empty() {
            return Ok(()); // 相手が閉じた
        }
        r.get_mut().end = Instant::now() + lim.read;
        let Some((first, headers)) = read_head(&mut r)? else { return Ok(()) };
        let mut w = first.split(' ');
        let (method, url) = (w.next().unwrap_or("").to_string(), w.next().unwrap_or("").to_string());
        let n: u64 = header(&headers, "Content-Length").parse().unwrap_or(0);
        let wide = n > lim.body && lim.wide.is_some_and(|ok| ok(&url, &headers));
        let most = if wide { WIDE.0 } else { lim.body };
        if wide {
            r.get_mut().end = Instant::now() + WIDE.1;
        }
        let refuse = if !header(&headers, "Transfer-Encoding").is_empty() {
            Some(error_reply(411, "bad_body", "長さの分からない本文は受け取りません（Content-Length を付ける）"))
        } else if n > most {
            Some(error_reply(413, "bad_body", &format!("送る物が大きすぎます（{}MB まで）", most >> 20)))
        } else {
            None
        };
        if let Some(no) = refuse {
            return write_reply(&mut out, &no, true, true); // 本文を読まずに断ったので、この接続は続けられない
        }
        if header(&headers, "Expect").eq_ignore_ascii_case("100-continue") {
            out.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?; // curl は大きい本文の前にこれを待つ
        }
        let last = header(&headers, "Connection").eq_ignore_ascii_case("close");
        let mut body = Vec::new();
        r.by_ref().take(n).read_to_end(&mut body)?;
        if (body.len() as u64) < n {
            return Err(bad("本文が途中で切れています"));
        }
        let head_only = method == "HEAD";
        let reply = handler(Request { method, url, headers, body, from });
        let last = last || stop.load(Ordering::SeqCst);
        write_reply(&mut out, &reply, !head_only, last)?;
        if last {
            return Ok(());
        }
    }
}

/// 掴んだ口（`sock`）で聞き始め、来た接続ごとにスレッドを起こして答える。
pub fn open(sock: TcpListener, lim: Limits, handler: Handler) -> io::Result<Door> {
    let at = sock.local_addr()?;
    let stop = Arc::new(AtomicBool::new(false));
    let (seen, count) = (stop.clone(), Arc::new(AtomicUsize::new(0)));
    std::thread::spawn(move || {
        for s in sock.incoming() {
            if seen.load(Ordering::SeqCst) {
                return;
            }
            let Ok(mut s) = s else {
                std::thread::sleep(Duration::from_millis(50)); // 一時の失敗（口の数が尽きた等）で空回りしない
                continue;
            };
            if count.fetch_add(1, Ordering::SeqCst) >= lim.connections {
                count.fetch_sub(1, Ordering::SeqCst);
                let _ = s.set_write_timeout(Some(Duration::from_millis(200)));
                let busy = error_reply(503, "busy", "いまつないでいる人が多すぎます。少し待ってからもう一度どうぞ。");
                let _ = write_reply(&mut s, &busy, true, true); // 受け取れない相手なら、閉じるだけ
                continue;
            }
            let (handler, seen, count) = (handler.clone(), seen.clone(), count.clone());
            std::thread::spawn(move || {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| talk(s, lim, &seen, &handler)));
                count.fetch_sub(1, Ordering::SeqCst); // 相手が途中で閉じただけなら、答える相手がもう居ない
            });
        }
    });
    Ok(Door { at, stop })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn door(lim: Limits) -> Door {
        let echo = |r: Request| Reply {
            status: 200,
            headers: vec![("X-Path".into(), r.url.clone())],
            body: if r.url == "/fall" { panic!("落ちる（この字は試験の一部）") } else { r.body },
        };
        open(TcpListener::bind("127.0.0.1:0").unwrap(), lim, Arc::new(echo)).unwrap()
    }

    fn dial(d: &Door) -> TcpStream {
        let s = TcpStream::connect(("127.0.0.1", d.port())).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        s
    }

    /// 送って、相手が閉じるまで（か黙るまで）読む。
    fn say(d: &Door, text: &str) -> String {
        let mut s = dial(d);
        let _ = s.write_all(text.as_bytes());
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        String::from_utf8_lossy(&out).into_owned()
    }

    const SMALL: Limits =
        Limits { body: 10, read: Duration::from_millis(400), idle: Duration::from_millis(400), connections: 4, wide: None };

    /// 接続を使い回したまま黙る相手が何本並んでも、後から来た接続に答える（ブラウザが起動直後に6本を一斉に開く形・§9.831）。
    #[test]
    fn idle_connections_do_not_block_the_next_one() {
        let d = door(HERE);
        let mut quiet: Vec<TcpStream> = (0..40).map(|_| dial(&d)).collect();
        for s in &mut quiet {
            s.write_all(b"GET /a HTTP/1.1\r\n\r\n").unwrap();
            let mut b = [0; 12];
            s.read_exact(&mut b).unwrap();
            assert_eq!(&b, b"HTTP/1.1 200");
        }
        assert!(say(&d, "POST /b HTTP/1.1\r\nConnection: close\r\nContent-Length: 2\r\n\r\nhi").ends_with("\r\n\r\nhi"));
    }

    #[test]
    fn limits_are_put_on_strangers() {
        let d = door(SMALL);
        let code = |t: &str| say(&d, t).split(' ').nth(1).unwrap_or("").to_string();
        assert_eq!(code("POST /a HTTP/1.1\r\nContent-Length: 11\r\n\r\n"), "413");
        assert_eq!(code("POST /a HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n"), "411");
        assert_eq!(code(&format!("GET /a HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(MAX_HEAD))), "", "長すぎる見出しは答えずに切る");
        let t = Instant::now();
        assert_eq!(code("GET /a HT"), "", "途中で黙る相手は切る");
        assert!(t.elapsed() < Duration::from_secs(3));
        // 本文の無い答えでも、続けて話せる・落ちた1件は次の人に響かない
        assert_eq!(say(&d, "GET /fall HTTP/1.1\r\n\r\n"), "");
        assert_eq!(say(&d, "HEAD /a HTTP/1.1\r\n\r\nGET /b HTTP/1.1\r\nConnection: close\r\n\r\n").matches("HTTP/1.1 200").count(), 2);
    }

    #[test]
    fn too_many_connections_are_told_so_and_closing_frees_the_port() {
        let d = door(Limits { idle: Duration::from_secs(5), ..SMALL });
        let keep: Vec<TcpStream> = (0..4)
            .map(|_| {
                let mut s = dial(&d);
                s.write_all(b"GET /a HTTP/1.1\r\n\r\n").unwrap();
                s.read_exact(&mut [0; 12]).unwrap();
                s
            })
            .collect();
        assert!(say(&d, "").starts_with("HTTP/1.1 503"));
        drop(keep);
        let at = d.at;
        drop(d);
        let end = Instant::now() + Duration::from_secs(5);
        while TcpListener::bind(at).is_err() {
            assert!(Instant::now() < end, "閉じたらポートを放す");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
