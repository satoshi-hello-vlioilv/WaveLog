//! 画面（WebView）からの問い合わせの振り分け（§9.544・§9.633・§9.812）:
//!   - 窓そのものの操作      … 窓（閉じる・開き直す・自己診断。main.rs が native として渡す）
//!   - /static/…           … ディスクから直接返す（`wavelog_core::statics`・HTTP の入口と同じ答え）
//!   - それ以外（画面・API） … 業務（`wavelog_core::answer`）
//!
//! 画面の JS は fetch("/api/...") のまま（同じ置き場への問い合わせ）で、ポートも CORS も要らない。

use std::path::PathBuf;
use tauri::http::{Request, Response};
use wavelog_core::{answer, statics::static_file, Ask, Reply};

/// 窓そのものが答える問い合わせ（method, path, 本文）→ 答え。None ならほかへ回す。
pub type Native = Box<dyn Fn(&str, &str, &[u8]) -> Option<Reply> + Send + Sync>;

pub struct Router {
    pub static_dir: PathBuf,
    pub native: Native,
}

impl Router {
    pub fn handle(&self, req: &Request<Vec<u8>>) -> Response<Vec<u8>> {
        let uri = req.uri();
        let path = uri.path();
        let query = uri.query().unwrap_or("");
        let method = req.method().as_str();
        if let Some(r) = (self.native)(method, path, req.body()) {
            return to_response(r, "shell");
        }
        if let (true, Some(rest)) = (method == "GET" || method == "HEAD", path.strip_prefix("/static/")) {
            return to_response(static_file(&self.static_dir, rest, query), "shell");
        }
        let headers = req.headers().iter().filter_map(|(k, v)| Some((k.as_str().to_string(), v.to_str().ok()?.to_string()))).collect();
        to_response(answer(&Ask { method, path, query, headers, body: req.body() }), "rust")
    }
}

fn to_response(r: Reply, by: &str) -> Response<Vec<u8>> {
    let mut b = Response::builder().status(r.status);
    for (k, v) in &r.headers {
        b = b.header(k.as_str(), v.as_str());
    }
    // 窓（shell）と業務（rust）のどちらが答えたか（自己診断・不具合の切り分けに使う）
    b = b.header("X-WaveLog-By", by);
    b.body(r.body).unwrap_or_else(|_| Response::builder().status(500).body(Vec::new()).unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavelog_core::error_reply;

    fn req(method: &str, uri: &str, body: &[u8]) -> Request<Vec<u8>> {
        Request::builder().method(method).uri(uri).body(body.to_vec()).unwrap()
    }

    #[test]
    fn each_kind_goes_to_its_place() {
        let dir = std::env::temp_dir().join(format!("wl-router-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("js")).unwrap();
        std::fs::write(dir.join("js").join("app.js"), "x=1").unwrap();
        std::fs::write(dir.join("js").join("日本.css"), "a{}").unwrap();
        let r = Router {
            static_dir: dir.clone(),
            native: Box::new(|m, p, _| (m == "GET" && p == "/__desktop/info").then(|| error_reply(200, "info", "窓"))),
        };

        let s = r.handle(&req("GET", "wavelog://localhost/static/js/app.js?t=123", b""));
        assert_eq!((s.status().as_u16(), s.body().as_slice()), (200, b"x=1".as_slice()));
        assert_eq!(s.headers()["content-type"], "text/javascript; charset=utf-8");
        assert_eq!(s.headers()["x-wavelog-by"], "shell", "静的ファイルは窓");
        assert!(s.headers()["cache-control"].to_str().unwrap().contains("immutable"), "版付きは使い回す");
        assert_eq!(r.handle(&req("GET", "wavelog://localhost/static/js/app.js", b"")).headers()["cache-control"], "no-cache");
        assert_eq!(r.handle(&req("GET", "wavelog://localhost/static/js/%E6%97%A5%E6%9C%AC.css", b"")).status(), 200, "日本語の名前");

        for bad in ["/static/../secret.txt", "/static/js/%2e%2e/%2e%2e/x", "/static//etc/passwd", "/static/js/none.js"] {
            assert_eq!(r.handle(&req("GET", &format!("wavelog://localhost{bad}"), b"")).status(), 404, "{bad}");
        }
        let by = |m: &str, p: &str| {
            let r = r.handle(&req(m, &format!("wavelog://localhost{p}"), b""));
            (r.headers()["x-wavelog-by"].to_str().unwrap().to_string(), r.status().as_u16())
        };
        assert_eq!(by("GET", "/__desktop/info"), ("shell".into(), 200), "窓のことは窓");
        assert_eq!(by("GET", "/").0, "rust", "画面の本体は業務（根が決まっていない試験では失敗だが、答えたのは業務）");
        assert_eq!(by("GET", "/__core/ping"), ("rust".into(), 200));
        assert_eq!(by("POST", "/api/not-here"), ("rust".into(), 404), "表に無い道は 404");
        assert_eq!(by("POST", "/static/js/app.js"), ("rust".into(), 404), "/static でも GET・HEAD 以外は業務へ");
        assert_eq!(by("POST", "/api/shutdown"), ("rust".into(), 404), "開発の入口を止める口は、窓には無い");
        std::fs::remove_dir_all(&dir).ok();
    }
}
