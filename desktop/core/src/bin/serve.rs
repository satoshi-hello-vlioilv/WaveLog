//! 開発と網のための HTTP の入口（§9.633・計画 §3.4）。**利用者の起動には使わない**（利用者は窓だけ・§9.548）。
//!
//! 窓と同じ答えを HTTP で返す: `/static/` はディスクから（`wavelog_core::statics`）、残りは [`wavelog_core::answer`]。
//! JS の網はこの入口を叩けば、窓と同じ道を通る。止めるのは `POST /api/shutdown`（窓を閉じたときと同じ片付けを通る。窓には無い口）。
//!
//! 使い方: wavelog-serve --port 5029 --static ../static

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use wavelog_core::routes::{self, Route};
use wavelog_core::{answer, error_reply, statics::static_file, Ask, Reply};

/// 同時に答える本数。長い問い合わせ（RNE の抽出・共有の書込サイクル）のあいだも、ほかの問い合わせに答える。
const WORKERS: usize = 16;

/// 網だけが使う口（製品の表 [`routes::ROUTES`] には無い・§9.813）。画面の口では作れない場面
/// （前の版のマスタの用意・写しの作り直し・終わるときの片付けだけ）を、起動しているアプリの中で起こす。
static TEST_DOORS: &[Route] = &[
    Route { method: "POST", path: "/__core/operation/item", handler: wavelog_core::operation_item::op_post },
    Route { method: "POST", path: "/__core/report-block/op", handler: wavelog_core::report_block::op_post },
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

fn reply_to(req: &mut tiny_http::Request, static_dir: &std::path::Path) -> (Reply, &'static str) {
    let method = req.method().as_str().to_string();
    let url = req.url().to_string();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    if let (true, Some(rest)) = (method == "GET" || method == "HEAD", path.strip_prefix("/static/")) {
        return (static_file(static_dir, rest, query), "shell");
    }
    if method == "POST" && path == "/api/shutdown" {
        return (shutdown(), "shell");
    }
    let headers: Vec<(String, String)> =
        req.headers().iter().map(|h| (h.field.as_str().as_str().to_string(), h.value.as_str().to_string())).collect();
    let mut body = Vec::new();
    if let Err(e) = req.as_reader().read_to_end(&mut body) {
        return (error_reply(400, "bad_body", &format!("本文を読めません: {e}")), "shell");
    }
    let ask = Ask { method: &method, path, query, headers, body: &body };
    match routes::find(TEST_DOORS, &method, path) {
        Some(door) => (routes::run(door, &ask), "test"),
        None => (answer(&ask), "rust"),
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
    let server = match tiny_http::Server::http(("127.0.0.1", a.port)) {
        Ok(s) => Arc::new(s),
        Err(e) => {
            eprintln!("wavelog-serve: 127.0.0.1:{} を開けません: {e}", a.port);
            std::process::exit(1);
        }
    };
    // アプリの根＝static/ の親（置き場の答えは env の1箇所・§9.644）
    let root = a.static_dir.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
    wavelog_core::env::init(root);
    wavelog_core::start();
    let static_dir = Arc::new(a.static_dir);
    eprintln!("wavelog-serve: 127.0.0.1:{}", a.port);
    let workers: Vec<_> = (0..WORKERS)
        .map(|_| {
            let (server, static_dir) = (server.clone(), static_dir.clone());
            std::thread::spawn(move || {
                while let Ok(mut req) = server.recv() {
                    let (r, by) = reply_to(&mut req, &static_dir);
                    let mut resp = tiny_http::Response::from_data(r.body).with_status_code(r.status);
                    for (k, v) in r.headers.iter().chain([("X-WaveLog-By".to_string(), by.to_string())].iter()) {
                        if let Ok(h) = tiny_http::Header::from_bytes(k.as_bytes(), v.as_bytes()) {
                            resp.add_header(h);
                        }
                    }
                    let _ = req.respond(resp);
                }
            })
        })
        .collect();
    for w in workers {
        let _ = w.join();
    }
}
