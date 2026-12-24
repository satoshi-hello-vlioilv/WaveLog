//! 開発と網のための HTTP の入口（§9.633・計画 §3.4）。**利用者の起動には使わない**（利用者は窓だけ・§9.548）。
//!
//! 窓と同じ答えを HTTP で返す: `/static/` はディスクから（`wavelog_core::statics`）、残りは [`wavelog_core::answer`]。
//! JS の網はこの入口を叩けば、窓と同じ道を通る。止めるのは `POST /api/shutdown`（窓を閉じたときと同じ片付けを通る。窓には無い口）。
//!
//! 1つの接続に1本のスレッドを付ける（§9.831）。ブラウザは接続を使い回したまま黙るので、スレッドの数を決めて待ち行列へ積む作りだと、
//! 黙っている接続の後ろに並んだ接続へいつまでも答えが返らない（前に使っていた部品で、JS が1〜2本届かず画面が起きなかった）。
//!
//! 使い方: wavelog-serve --port 5029 --static ../static

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use wavelog_core::routes::{self, Route};
use wavelog_core::{answer, error_reply, statics::static_file, Ask, Reply};

/// 網だけが使う口（製品の表 [`routes::ROUTES`] には無い・§9.813）。画面の口では作れない場面
/// （写しの作り直し・終わるときの片付けだけ）を、起動しているアプリの中で起こす。
static TEST_DOORS: &[Route] = &[
    Route { method: "POST", path: "/__core/dashboard/material", handler: wavelog_core::dash_material::material_post },
    Route { method: "POST", path: "/__core/schedule/leave", handler: wavelog_core::life::leave_post },
];

struct Args {
    port: u16,
    static_dir: PathBuf,
}

fn args() -> Result<Args, String> {
    let mut a = Args { port: 5029, static_dir: PathBuf::from("static") };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut v = || it.next().ok_or(format!("{k} の値がありません"));
        match k.as_str() {
            "--port" => a.port = v()?.parse().map_err(|_| "--port は数")?,
            "--static" => a.static_dir = PathBuf::from(v()?),
            _ => return Err(format!("知らない引数: {k}")),
        }
    }
    Ok(a)
}

/// 答えを返してから終わる（返す前に終わると、止めた側には「届かなかった」としか見えない）。
fn shutdown() -> Reply {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(300));
        wavelog_core::life::end("明示停止の要求を受け付けた（/api/shutdown）");
        std::process::exit(0);
    });
    Reply::json(200, &serde_json::json!({"ok": true, "stopping": true}))
}

fn reply_to(method: &str, url: &str, headers: Vec<(String, String)>, body: &[u8], static_dir: &Path) -> (Reply, &'static str) {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    if let (true, Some(rest)) = (method == "GET" || method == "HEAD", path.strip_prefix("/static/")) {
        return (static_file(static_dir, rest, query), "shell");
    }
    if method == "POST" && path == "/api/shutdown" {
        return (shutdown(), "shell");
    }
    let ask = Ask { method, path, query, headers, body };
    match routes::find(TEST_DOORS, method, path) {
        Some(door) => (routes::run(door, &ask), "test"),
        None => (answer(&ask), "rust"),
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
    let mut line = || {
        let mut l = String::new();
        r.read_line(&mut l).map(|n| (n > 0).then(|| l.trim_end().to_string()))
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

/// 1つの接続。閉じられるまで、続けて来る依頼に答える。
fn serve(s: TcpStream, static_dir: &Path) -> io::Result<()> {
    s.set_nodelay(true)?;
    let mut out = s.try_clone()?;
    let mut r = BufReader::new(s);
    while let Some((first, headers)) = read_head(&mut r)? {
        let mut w = first.split(' ');
        let (method, url) = (w.next().unwrap_or("").to_string(), w.next().unwrap_or("").to_string());
        if header(&headers, "Expect").eq_ignore_ascii_case("100-continue") {
            out.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?; // curl は大きい本文の前にこれを待つ
        }
        let last = header(&headers, "Connection").eq_ignore_ascii_case("close");
        let chunked = !header(&headers, "Transfer-Encoding").is_empty();
        let n: u64 = header(&headers, "Content-Length").parse().unwrap_or(0);
        let mut body = Vec::new();
        r.by_ref().take(n).read_to_end(&mut body)?;
        if (body.len() as u64) < n {
            return Err(bad("本文が途中で切れています"));
        }
        let (reply, by) = if chunked {
            (error_reply(411, "bad_body", "長さの分からない本文は受け取りません（Content-Length を付ける）"), "shell")
        } else {
            reply_to(&method, &url, headers, &body, static_dir)
        };
        let mut head = format!("HTTP/1.1 {} -\r\nX-WaveLog-By: {by}\r\nContent-Length: {}\r\n", reply.status, reply.body.len());
        for (k, v) in reply.headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("Content-Length")) {
            head += &format!("{k}: {v}\r\n");
        }
        out.write_all((head + "\r\n").as_bytes())?;
        if method != "HEAD" {
            out.write_all(&reply.body)?;
        }
        if last || chunked {
            break;
        }
    }
    Ok(())
}

/// 来た接続ごとにスレッドを起こして答える（戻らない）。
fn listen(sock: TcpListener, static_dir: PathBuf) {
    let static_dir = Arc::new(static_dir);
    for s in sock.incoming() {
        let Ok(s) = s else {
            std::thread::sleep(Duration::from_millis(50)); // 一時の失敗で空回りしない
            continue;
        };
        let static_dir = static_dir.clone();
        std::thread::spawn(move || {
            let _ = serve(s, &static_dir); // 相手が途中で閉じただけ。答える相手がもう居ない
        });
    }
}

fn main() {
    // RNE 抽出の働き手として起こされていれば、それだけをして終わる（§9.810）
    if let Some(code) = wavelog_core::rne_extract::worker_main() {
        std::process::exit(code);
    }
    let a = match args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("wavelog-serve: {e}");
            std::process::exit(2);
        }
    };
    let sock = match TcpListener::bind(("127.0.0.1", a.port)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("wavelog-serve: 127.0.0.1:{} を開けません: {e}", a.port);
            std::process::exit(1);
        }
    };
    // アプリの根＝static/ の親（置き場の答えは env の1箇所・§9.644）
    let root = a.static_dir.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
    wavelog_core::env::init(root);
    wavelog_core::start();
    eprintln!("wavelog-serve: 127.0.0.1:{}", a.port);
    listen(sock, a.static_dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 接続を使い回したまま黙る相手が何本並んでも、後から来た接続に答える（ブラウザが起動直後に6本を一斉に開く形）。
    #[test]
    fn idle_connections_do_not_block_the_next_one() {
        let dir = std::env::temp_dir().join(format!("wl-serve-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.js"), "1;").unwrap();
        let sock = TcpListener::bind("127.0.0.1:0").unwrap();
        let to = sock.local_addr().unwrap();
        let root = dir.clone();
        std::thread::spawn(move || listen(sock, root));
        let mut held: Vec<BufReader<TcpStream>> = (0..40).map(|_| BufReader::new(TcpStream::connect(to).unwrap())).collect();
        // 1つの接続で2回頼む（使い回しても、本文の長さどおりに次の答えが読める）
        for _ in 0..2 {
            for r in &mut held {
                r.get_mut().set_read_timeout(Some(Duration::from_secs(10))).unwrap();
                r.get_mut().write_all(b"GET /static/a.js HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
                let (first, headers) = read_head(r).expect("答えが来ない").unwrap();
                let mut body = vec![0; header(&headers, "Content-Length").parse().unwrap()];
                r.read_exact(&mut body).unwrap();
                assert_eq!((first.split(' ').nth(1), body.as_slice()), (Some("200"), b"1;".as_slice()));
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
