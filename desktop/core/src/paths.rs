//! 置き場の答え（`backend/paths.py` の写し・§9.647）。Python が正（試験表 `tests/fixtures/parity/paths.json`）。
//!
//! 写したのは**純粋に決まる答え**だけ: `config/local.json` の読み方・環境変数の展開・マスタ／DB の置き場・ログと実行時の置き場。
//! 環境変数は引数の関数で受ける（試験が環境を書き換えずに済む）。窓や HTTP の入口が使うときは `std_env`。
//! 作り直せるファイルの置き場（`work_dir`・ネットワーク／クラウド同期の検出）は Windows の API を使うので P3 で移す。
//!
//! 写し方で変えなかった所（Python と同じ）:
//!   * 設定は「その PC の `local.json` → 共有から渡された `install.json` → 既定」の順（`setting`）。
//!   * 読めなかった理由は黙らず返す（`Config::error`）。**文言は Python の例外の字ではなく serde_json の字**（試験は有無だけ見る）。
//!
//! 分からないこと（試験で確かめられていない）: Windows の `os.path.expandvars` だけが扱う `%%`・`$$` の書き方、
//! `~ユーザー名` の展開（Windows の Python は ホームの最後の階層を置き換える）。どちらも設定に書く物ではないので写していない。

use crate::{env, pyish};
use serde_json::{Map, Value};
use std::path::{Component, Path, PathBuf};

pub const SEED_FILE: &str = "install.json";
pub const SEED_KEYS: [&str; 2] = ["master_db_path", "master_share_mode"];
/// 共有のマスタの既定の置き場（利用者の指定・更新の置き場の既定と同じ共有の下）。
pub const DEFAULT_MASTER_PATH: &str = r"\\nlmsrvngy03\工場内共有\検査データ\Masters\master.sqlite3";
pub const DB_FILE_SUFFIXES: [&str; 3] = [".sqlite3", ".db", ".sqlite"];

/// 環境変数の引き方。
pub type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

pub fn std_env(k: &str) -> Option<String> {
    std::env::var(k).ok()
}

// ---------------------------------------------------------------- 環境変数の展開
fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// 設定に書かれた文字列 → 実際のパス文字列（`%VAR%`・`$VAR`・`${VAR}`・先頭の `~`）。
/// **未定義の変数はそのまま残す**（打ち間違えた変数名が「フォルダ名の一部が抜けたパス」に化けないように）。
pub fn expand_path(raw: &str, env: Env) -> String {
    if raw.is_empty() {
        return String::new();
    }
    // 1) %VAR%（名前は先頭が英字か _、あとは英数字か _）
    let cs: Vec<char> = raw.chars().collect();
    let mut a = String::new();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == '%' && i + 1 < cs.len() && (cs[i + 1].is_ascii_alphabetic() || cs[i + 1] == '_') {
            let mut j = i + 1;
            while j < cs.len() && is_word(cs[j]) {
                j += 1;
            }
            if j < cs.len() && cs[j] == '%' {
                let name: String = cs[i + 1..j].iter().collect();
                match env(&name) {
                    Some(v) => a.push_str(&v),
                    None => a.extend(&cs[i..=j]),
                }
                i = j + 1;
                continue;
            }
        }
        a.push(cs[i]);
        i += 1;
    }
    // 2) $VAR・${VAR}（POSIX の `os.path.expandvars`）
    let cs: Vec<char> = a.chars().collect();
    let mut b = String::new();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == '$' && i + 1 < cs.len() {
            if cs[i + 1] == '{' {
                if let Some(rel) = cs[i + 2..].iter().position(|&c| c == '}') {
                    let name: String = cs[i + 2..i + 2 + rel].iter().collect();
                    match env(&name) {
                        Some(v) => b.push_str(&v),
                        None => b.extend(&cs[i..i + 3 + rel]),
                    }
                    i += 3 + rel;
                    continue;
                }
            } else if cs[i + 1].is_ascii_alphanumeric() || cs[i + 1] == '_' {
                let mut j = i + 1;
                while j < cs.len() && is_word(cs[j]) {
                    j += 1;
                }
                let name: String = cs[i + 1..j].iter().collect();
                match env(&name) {
                    Some(v) => b.push_str(&v),
                    None => b.extend(&cs[i..j]),
                }
                i = j;
                continue;
            }
        }
        b.push(cs[i]);
        i += 1;
    }
    // 3) 先頭の ~（`~` だけ・`~/…`・`~\…`。`~名前` は写していない）。POSIX の `expanduser` と同じく末尾の `/` は畳み、空なら `/`
    if b == "~" || b.starts_with("~/") || (cfg!(windows) && b.starts_with("~\\")) {
        if let Some(home) = env("HOME").or_else(|| env("USERPROFILE")) {
            let out = format!("{}{}", home.trim_end_matches('/'), &b[1..]);
            return if out.is_empty() { "/".to_string() } else { out };
        }
    }
    b
}

// ---------------------------------------------------------------- config/local.json
/// `config/local.json`。読めなかったときは空の設定と理由（**「無い」と「読めない」は別のこと**）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Config {
    pub values: Map<String, Value>,
    pub error: Option<String>,
}

/// UTF-8（BOM があってもなくても）→ CP932 の順に読む。どちらでも読めなければ `None`。
pub fn decode_config(raw: &[u8]) -> Option<String> {
    if let Ok(s) = std::str::from_utf8(raw) {
        return Some(s.strip_prefix('\u{feff}').unwrap_or(s).to_string());
    }
    let (s, _, bad) = encoding_rs::SHIFT_JIS.decode(raw);
    (!bad).then(|| s.into_owned())
}

pub fn load_local_config(root: &Path) -> Config {
    let path = root.join("config").join("local.json");
    if !path.exists() {
        return Config::default();
    }
    let fail = |m: String| Config { values: Map::new(), error: Some(m) };
    let raw = match std::fs::read(&path) {
        Ok(r) => r,
        Err(e) => return fail(format!("{} を開けませんでした（{e}）。", path.display())),
    };
    let Some(text) = decode_config(&raw) else {
        return fail(format!("{} の文字コードを判別できませんでした。UTF-8 で保存し直してください。", path.display()));
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(m)) => Config { values: m, error: None },
        Ok(_) => fail(format!("{} は {{ }} で囲んだ設定の並びである必要があります。", path.display())),
        Err(e) => fail(format!(
            "{} の書き方に誤りがあります（{e}）。カンマの打ち過ぎ・引用符の閉じ忘れ・`\\` の重ね忘れがよくある原因です。直すまで、このファイルに書いた設定は1つも効きません。",
            path.display()
        )),
    }
}

/// 窓が写した「共有の置き場から渡す設定」。写しが無い（共有の置き場から入れた PC ではない）・読めなければ `None`。
pub fn seed_config(root: &Path) -> Option<Map<String, Value>> {
    let path = root.join("config").join(SEED_FILE);
    if !path.is_file() {
        return None;
    }
    let raw = std::fs::read(&path).ok()?;
    let text = std::str::from_utf8(&raw).ok()?;
    match serde_json::from_str::<Value>(text.strip_prefix('\u{feff}').unwrap_or(text)).ok()? {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

/// 値の出どころ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Local,
    Seed,
    Default,
    None,
}

impl Source {
    pub fn word(self) -> &'static str {
        match self {
            Source::Local => "local",
            Source::Seed => "seed",
            Source::Default => "default",
            Source::None => "",
        }
    }
}

/// 起動の設定1つ → (書いた値, 出どころ)。**答えはここ1か所**。その PC で決めた値が先、無ければ共有の置き場から渡された値。
/// 共有から入れた PC でどちらも無ければ、マスタの置き場は既定の共有の場所。
pub fn setting(root: &Path, key: &str) -> (Option<String>, Source) {
    let cfg = load_local_config(root);
    if let Some(v) = cfg.values.get(key).filter(|v| pyish::truthy(v)) {
        return (Some(pyish::py_str(v)), Source::Local);
    }
    if !SEED_KEYS.contains(&key) {
        return (None, Source::None);
    }
    let Some(seed) = seed_config(root) else { return (None, Source::None) };
    if let Some(v) = seed.get(key).filter(|v| !pyish::py_str_or_empty(v).trim().is_empty()) {
        return (Some(pyish::py_str(v).trim().to_string()), Source::Seed);
    }
    if key == "master_db_path" {
        return (Some(DEFAULT_MASTER_PATH.to_string()), Source::Default);
    }
    (None, Source::None)
}

/// 区切りの重なり・`.` の階層を畳む（Python の `Path(text)` が文字列に戻るときと同じ）。空は `.`。
fn normal(text: &str) -> PathBuf {
    let p: PathBuf = Path::new(text).components().filter(|c| *c != Component::CurDir).collect();
    if p.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        p
    }
}

/// `Path(基準) / 名前`。基準が `.` だけなら名前だけ（Python の `Path('.') / 'x'` は `x`）。
fn join(base: &Path, name: &str) -> PathBuf {
    if base == Path::new(".") {
        PathBuf::from(name)
    } else {
        base.join(name)
    }
}

/// `config/local.json` でのパス上書き値（`db_dir`／`master_db_path`／`records_db_path`）。未設定は `None`。環境変数は展開して返す。
pub fn configured_path(root: &Path, key: &str, env: Env) -> Option<PathBuf> {
    let (value, _) = setting(root, key);
    let text = expand_path(&value?, env);
    (!text.is_empty()).then(|| normal(&text))
}

pub fn db_dir(root: &Path, env: Env) -> PathBuf {
    configured_path(root, "db_dir", env).unwrap_or_else(|| root.join("db"))
}

/// 設定値 → 実際の DB ファイル。**フォルダを書いてもよい**。判定は綴りだけ（共有越しの `is_dir()` を避ける）。
pub fn resolve_db_file(raw: &str, filename: &str) -> Option<PathBuf> {
    let text = raw.trim().trim_end_matches(['\\', '/']);
    if text.is_empty() {
        return None;
    }
    let p = normal(text);
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase()));
    Some(if ext.is_some_and(|e| DB_FILE_SUFFIXES.contains(&e.as_str())) { p } else { join(&p, filename) })
}

/// `db/` 導入より前の置き場とファイル名からの引き継ぎ（新規環境では使わない）。
pub fn resolve_local_db(root: &Path, env: Env, name: &str, legacy_names: &[&str]) -> PathBuf {
    let path = join(&db_dir(root, env), name);
    if path.exists() {
        return path;
    }
    for base in [root.join("data"), root.to_path_buf()] {
        for old in legacy_names {
            let p = base.join(old);
            if p.exists() {
                return p;
            }
        }
    }
    join(&db_dir(root, env), name)
}

/// マスタ DB の設定どおりの置き場。**答えはここ1箇所**。
pub fn master_db_file(root: &Path, env: Env) -> PathBuf {
    configured_path(root, "master_db_path", env)
        .and_then(|p| resolve_db_file(&p.to_string_lossy(), "master.sqlite3"))
        .unwrap_or_else(|| resolve_local_db(root, env, "master.sqlite3", &["マスタ.sqlite3", "マスタデータ.sqlite3", "Master.sqlite3"]))
}

// ---------------------------------------------------------------- ローカル領域の下
fn sub_dir(name: &str) -> PathBuf {
    let p = env::local_root().join(name);
    let _ = std::fs::create_dir_all(&p); // 作れなくてもパスを返す（起動を止めない）
    p
}

pub fn logs_dir() -> PathBuf {
    sub_dir("logs")
}

pub fn runtime_dir() -> PathBuf {
    sub_dir("runtime")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(k: &str) -> Option<String> {
        match k {
            "A" => Some("値A".into()),
            "HOME" => Some("/home/u".into()),
            _ => None,
        }
    }

    #[test]
    fn dot_dir_joins_like_python() {
        assert_eq!(join(Path::new("."), "m.sqlite3"), PathBuf::from("m.sqlite3"));
        assert_eq!(join(Path::new("/a"), "m"), PathBuf::from("/a/m"));
        assert_eq!(normal("./a//b/"), PathBuf::from("a/b"));
        assert_eq!(normal(""), PathBuf::from("."));
    }

    #[test]
    fn expands_both_styles_and_keeps_unknown() {
        assert_eq!(expand_path("%A%\\x", &e), "値A\\x");
        assert_eq!(expand_path("$A/x ${A}", &e), "値A/x 値A");
        assert_eq!(expand_path("%NOPE%/$NOPE/${NOPE}", &e), "%NOPE%/$NOPE/${NOPE}", "未定義は書いたまま");
        assert_eq!(expand_path("~/x", &e), "/home/u/x");
        assert_eq!(expand_path("", &e), "");
        assert_eq!(expand_path("100%", &e), "100%");
        assert_eq!(expand_path("$", &e), "$");
    }

    #[test]
    fn decodes_bom_utf8_and_cp932() {
        assert_eq!(decode_config("\u{feff}{\"a\":1}".as_bytes()).unwrap(), "{\"a\":1}");
        let (sj, _, _) = encoding_rs::SHIFT_JIS.encode("{\"a\":\"日本語\"}");
        assert_eq!(decode_config(&sj).unwrap(), "{\"a\":\"日本語\"}");
        assert!(decode_config(&[0x81]).is_none(), "読めない並びは None");
    }

    fn root(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wl-paths-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("config")).unwrap();
        d
    }

    #[test]
    fn setting_order_local_then_seed_then_default() {
        let r = root("setting");
        assert_eq!(setting(&r, "master_db_path"), (None, Source::None), "共有から入れた PC ではない");
        std::fs::write(r.join("config").join("install.json"), "{\"master_share_mode\":\" x \"}").unwrap();
        assert_eq!(setting(&r, "master_db_path"), (Some(DEFAULT_MASTER_PATH.into()), Source::Default));
        assert_eq!(setting(&r, "master_share_mode"), (Some("x".into()), Source::Seed), "前後の空白は削る");
        assert_eq!(setting(&r, "db_dir"), (None, Source::None), "渡せる鍵は2つだけ");
        std::fs::write(r.join("config").join("local.json"), "{\"master_db_path\":\"D:\\\\m\"}").unwrap();
        assert_eq!(setting(&r, "master_db_path"), (Some("D:\\m".into()), Source::Local));
        std::fs::write(r.join("config").join("local.json"), "{\"master_db_path\":0,\"db_dir\":\"\"}").unwrap();
        assert_eq!(setting(&r, "master_db_path").1, Source::Default, "空・0 は未設定と同じ");
        std::fs::remove_dir_all(&r).ok();
    }

    #[test]
    fn broken_config_says_why_and_settles_nothing() {
        let r = root("broken");
        std::fs::write(r.join("config").join("local.json"), "{\"db_dir\": \"x\",}").unwrap();
        let c = load_local_config(&r);
        assert!(c.values.is_empty() && c.error.as_deref().unwrap().contains("書き方に誤りがあります"));
        std::fs::write(r.join("config").join("local.json"), "[1]").unwrap();
        assert!(load_local_config(&r).error.unwrap().contains("{ } で囲んだ"));
        assert_eq!(load_local_config(&root("none")).error, None, "無いのは問題ではない");
        std::fs::remove_dir_all(&r).ok();
    }

    #[test]
    fn master_file_follows_the_folder_or_file_spelling() {
        assert_eq!(resolve_db_file(" /x/y/ ", "master.sqlite3"), Some(PathBuf::from("/x/y/master.sqlite3")));
        assert_eq!(resolve_db_file("/x/M.DB", "master.sqlite3"), Some(PathBuf::from("/x/M.DB")));
        assert_eq!(resolve_db_file("  ", "master.sqlite3"), None);
        let r = root("master");
        assert_eq!(master_db_file(&r, &e), r.join("db").join("master.sqlite3"));
        std::fs::write(r.join("Master.sqlite3"), b"").unwrap();
        assert_eq!(master_db_file(&r, &e), r.join("Master.sqlite3"), "db/ に無ければ前の置き場から引き継ぐ");
        std::fs::write(r.join("config").join("local.json"), "{\"db_dir\":\"/elsewhere\"}").unwrap();
        assert_eq!(db_dir(&r, &e), PathBuf::from("/elsewhere"));
        std::fs::remove_dir_all(&r).ok();
    }
}
