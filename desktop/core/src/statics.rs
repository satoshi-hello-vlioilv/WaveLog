//! 画面の資材（`/static/`）をディスクから返す（窓と HTTP の入口が同じ答えを返す・§9.546・§9.633）。

use crate::{error_reply, Reply};
use std::path::{Component, Path};

/// /static/ の下のファイル。static フォルダの外へは出ない（.. や絶対パスは断る）。
pub fn static_file(root: &Path, rest: &str, query: &str) -> Reply {
    let decoded = percent_decode(rest);
    let rel = Path::new(&decoded);
    if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return error_reply(404, "not_found", "ありません。");
    }
    match std::fs::read(root.join(rel)) {
        Ok(body) => {
            // 版の付いた URL（?t=資材の更新時刻。index.html の起動ローダーが付ける・§9.97）は中身が変わらないので長く使い回す。
            let cache = if query.split('&').any(|kv| kv.starts_with("t=")) { "public, max-age=31536000, immutable" } else { "no-cache" };
            Reply {
                status: 200,
                headers: vec![("Content-Type".into(), mime(&decoded).into()), ("Cache-Control".into(), cache.into())],
                body,
            }
        }
        Err(_) => error_reply(404, "not_found", "ありません。"),
    }
}

pub fn mime(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "html" | "htm" => "text/html; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "wasm" => "application/wasm",
        "txt" | "md" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// Python の `urllib.parse.quote`（`/` は残す・英数字と `_.-~` はそのまま・ほかは UTF-8 の `%XX`）。
pub fn url_quote(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"_.-~/".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn percent_decode(s: &str) -> String {
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h << 4 | l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode() {
        assert_eq!(percent_decode("a%20b%E6%97%A5"), "a b日");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
        assert_eq!(percent_decode("%日本"), "%日本", "% の後ろが文字でも落ちない");
        assert_eq!(percent_decode("a%4"), "a%4");
    }

    /// 起動のたびに 1.4MB を読み直さない（§9.97）。版の付いた URL だけ長く使い回し、版が分からない物は確かめさせる。
    #[test]
    fn only_versioned_urls_are_kept() {
        let d = std::env::temp_dir().join(format!("wl-static-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.js"), "x").unwrap();
        let cache = |q: &str| static_file(&d, "a.js", q).header("Cache-Control").map(str::to_string);
        assert_eq!(cache("t=170").as_deref(), Some("public, max-age=31536000, immutable"));
        assert_eq!(cache("x=1&t=170").as_deref(), Some("public, max-age=31536000, immutable"));
        assert_eq!(cache("").as_deref(), Some("no-cache"));
        assert_eq!(static_file(&d, "../a.js", "").status, 404, "置き場の外へ出ない");
        assert_eq!(static_file(&d, "%2e%2e/a.js", "").status, 404);
        let _ = std::fs::remove_dir_all(&d);
    }
}
