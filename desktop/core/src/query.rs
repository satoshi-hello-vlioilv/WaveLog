//! 問い合わせ文字列（`?a=1&b=...`）の読み方。Flask の `request.args.get()`（最初の1つ・`+` は空白・`%XX` は UTF-8）と同じ。

use crate::statics::percent_decode;

pub fn get(query: &str, key: &str) -> Option<String> {
    query.split('&').filter(|kv| !kv.is_empty()).find_map(|kv| {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        (percent_decode(&k.replace('+', " ")) == key).then(|| percent_decode(&v.replace('+', " ")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_like_flask() {
        assert_eq!(get("a=1&b=%E6%97%A5+x", "b").as_deref(), Some("日 x"));
        assert_eq!(get("a=1&a=2", "a").as_deref(), Some("1"), "最初の1つ");
        assert_eq!(get("a=%2B", "a").as_deref(), Some("+"));
        assert_eq!(get("a", "a").as_deref(), Some(""));
        assert_eq!(get("", "a"), None);
        assert_eq!(get("x=1", "a"), None);
    }
}
