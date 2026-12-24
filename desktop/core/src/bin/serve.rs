//! 開発と網のための HTTP の入口（§9.633・計画 §3.4）。**利用者の起動には使わない**（利用者は窓だけ・§9.548）。
//!
//! 窓と同じ答えを HTTP で返す: `/static/` はディスクから（`wavelog_core::statics`）、残りは [`wavelog_core::answer`]。
//! JS の網はこの入口を叩けば、窓と同じ道を通る。止めるのは `POST /api/shutdown`（窓を閉じたときと同じ片付けを通る。窓には無い口）。
//!
//! HTTP の読み書きは [`wavelog_core::http_door`]（LAN へ開く受け口と同じ1つ・§9.836）。
//!
//! 使い方: wavelog-serve --port 5029 --static ../static

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use wavelog_core::http_door::{self, Request};
use wavelog_core::routes::{self, Lan, Route};
use wavelog_core::{answer, statics::static_file, Ask, Reply};

/// 網だけが使う口（製品の表 [`routes::ROUTES`] には無い・§9.813）。画面の口では作れない場面
/// （写しの作り直し・終わるときの片付けだけ）を、起動しているアプリの中で起こす。
static TEST_DOORS: &[Route] = &[
    Route { method: "POST", path: "/__core/dashboard/material", lan: Lan::No, handler: wavelog_core::dash_material::material_post },
    Route { method: "POST", path: "/__core/schedule/leave", lan: Lan::No, handler: wavelog_core::life::leave_post },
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

fn reply_to(r: &Request, static_dir: &Path) -> (Reply, &'static str) {
    let (method, (path, query)) = (r.method.as_str(), r.url.split_once('?').unwrap_or((&r.url, "")));
    if let (true, Some(rest)) = (method == "GET" || method == "HEAD", path.strip_prefix("/static/")) {
        return (static_file(static_dir, rest, query), "shell");
    }
    if method == "POST" && path == "/api/shutdown" {
        return (shutdown(), "shell");
    }
    let ask = Ask { method, path, query, headers: r.headers.clone(), body: &r.body };
    match routes::find(TEST_DOORS, method, path) {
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
    // 口を掴めなければ、業務を始めずに終わる（もう1つ動いているのに、同じ置き場へ手を出さない）
    let taken = |e: std::io::Error| -> TcpListener {
        eprintln!("wavelog-serve: 127.0.0.1:{} を開けません: {e}", a.port);
        std::process::exit(1);
    };
    let sock = TcpListener::bind(("127.0.0.1", a.port)).unwrap_or_else(taken);
    // アプリの根＝static/ の親（置き場の答えは env の1箇所・§9.644）
    let root = a.static_dir.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
    wavelog_core::env::init(root);
    wavelog_core::start();
    let say = move |r: Request| {
        let (mut reply, by) = reply_to(&r, &a.static_dir);
        reply.headers.push(("X-WaveLog-By".into(), by.into()));
        reply
    };
    let door = http_door::open(sock, http_door::HERE, Arc::new(say)).expect("掴んだ口で聞く");
    eprintln!("wavelog-serve: 127.0.0.1:{}", door.port());
    loop {
        std::thread::park(); // 終わるのは /api/shutdown（か、止められたとき）
    }
}
