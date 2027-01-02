//! 網の土台: 結果の記録・ファイルの読み方・正規表現。

use fancy_regex::Regex;
use std::path::{Path, PathBuf};

/// 1本の網の結果。途中で止まれば（panic）終わりの字が出ず、終了コードも 0 にならない——件数を偽らない（§9.244）。
pub struct Net {
    /// 上限の表を書き直す（`--update`）
    pub update: bool,
    passed: usize,
    failed: Vec<String>,
}

impl Net {
    pub fn new(update: bool) -> Self {
        Net { update, passed: 0, failed: Vec::new() }
    }

    pub fn rec(&mut self, name: &str, ok: bool, detail: impl AsRef<str>) {
        let detail = detail.as_ref();
        let tail = if detail.is_empty() { String::new() } else { format!(" -- {detail}") };
        println!("{}: {name}{tail}", if ok { "PASS" } else { "FAIL" });
        match ok {
            true => self.passed += 1,
            false => self.failed.push(name.to_string()),
        }
    }

    /// 見つけた欠陥が 0件であること。落ちたときは頭の `show` 件と総数を言う。
    pub fn none(&mut self, name: &str, found: &[String], show: usize) {
        let more = if found.len() > show { format!(" … 計{}件", found.len()) } else { String::new() };
        self.rec(name, found.is_empty(), format!("{}{more}", found.iter().take(show).cloned().collect::<Vec<_>>().join(" / ")));
    }

    /// 終了コード。1件も確かめていない網は緑にしない。
    pub fn finish(self) -> i32 {
        println!("\n{} PASS / {} FAIL", self.passed, self.failed.len());
        i32::from(!self.failed.is_empty() || self.passed == 0)
    }
}

/// リポジトリの根。
pub fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("tests/ の上が根")
}

/// 根からの道のファイルの中身。読めなければその場で止まる（「無い」を「問題なし」と読まない）。
pub fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel} を読めません: {e}"))
}

/// 読んだファイル1つ。
pub struct Src {
    /// 根からの道（区切りは `/`）
    pub rel: String,
    pub text: String,
}

impl Src {
    /// ファイルに書かずに網へ食わせる試しの1本（本物の置き場を汚さない・§9.504）。
    pub fn probe(text: &str) -> Src {
        Src { rel: "probe.js".into(), text: text.into() }
    }

    pub fn name(&self) -> &str {
        self.rel.rsplit('/').next().unwrap_or(&self.rel)
    }
}

fn walk(dir: &Path, ext: &str, deep: bool, out: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{} を読めません: {e}", dir.display()));
    for p in entries.map(|e| e.expect("置き場の1件").path()) {
        if p.is_dir() {
            if deep {
                walk(&p, ext, deep, out);
            }
        } else if p.extension().is_some_and(|x| x == ext) {
            out.push(p);
        }
    }
}

fn load(rel_dir: &str, ext: &str, deep: bool) -> Vec<Src> {
    let mut paths = Vec::new();
    walk(&root().join(rel_dir), ext, deep, &mut paths);
    paths.sort();
    let rel_of = |p: &Path| {
        p.strip_prefix(root()).expect("根の下").components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
    };
    paths.iter().map(|p| rel_of(p)).map(|rel| Src { text: read(&rel), rel }).collect()
}

/// 置き場の下（入れ子も）のファイル全部の道。無い置き場は空。
pub fn files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for p in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()) {
        if p.is_dir() {
            out.extend(files(&p));
        } else {
            out.push(p);
        }
    }
    out.sort();
    out
}

/// 置き場の下（入れ子も）の、その拡張子のファイル全部。道の順。
pub fn tree(rel_dir: &str, ext: &str) -> Vec<Src> {
    load(rel_dir, ext, true)
}

/// 置き場のすぐ下だけ。
pub fn dir(rel_dir: &str, ext: &str) -> Vec<Src> {
    load(rel_dir, ext, false)
}

/// 置き場のすぐ下のファイルの名前（名前の順・拡張子は問わない）。
pub fn names(rel_dir: &str) -> Vec<String> {
    let entries = std::fs::read_dir(root().join(rel_dir)).unwrap_or_else(|e| panic!("{rel_dir} を読めません: {e}"));
    let files = entries.map(|e| e.expect("置き場の1件")).filter(|e| e.path().is_file());
    let mut out: Vec<String> = files.map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    out.sort();
    out
}

/// 画面の JS 全部。
pub fn screen_js() -> Vec<Src> {
    tree("static/js", "js")
}

/// 後で開ける番号を1つ。OS に空きを聞いて手を離すと、開けるまでのあいだに、並んで走る網の接続がその番号を使うことがある
/// （39917番を取られて落ちた・§9.922）。OS が自動で配らない範囲から、網ごとに離れた所を順に取る。
pub fn free_port() -> u16 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let base = std::process::id() % 300 * 40;
    (0..12_000)
        .map(|_| 20_000 + ((base + NEXT.fetch_add(1, Ordering::Relaxed)) % 12_000) as u16)
        .find(|p| std::net::TcpListener::bind(("127.0.0.1", *p)).is_ok())
        .expect("空いた番号")
}

/// 一時の置き場。手を離したら消える（途中で止まっても残さない）。
pub struct Temp(PathBuf);

impl Temp {
    pub fn new(what: &str) -> Temp {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!("wl_{what}_{}_{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir(&dir).unwrap_or_else(|e| panic!("{} を作れません: {e}", dir.display()));
        Temp(dir)
    }

    pub fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0); // 消せなくても網の答えは変わらない（OS の一時の置き場）
    }
}

/// `at`（バイト位置）の行番号（1から）。
pub fn line_at(text: &str, at: usize) -> usize {
    text[..at].matches('\n').count() + 1
}

/// 字の頭から `n` 文字（報告に載せる切れ端）。
pub fn head(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// 正規表現。後読み・後方参照も書ける。書き間違いはその場で止まる。
pub struct Rx(Regex);

/// 当たった1つ。`g(0)` が全体、`g(1)` から組。
pub struct Hit<'a> {
    text: &'a str,
    groups: Vec<Option<(usize, usize)>>,
}

impl<'a> Hit<'a> {
    pub fn g(&self, i: usize) -> &'a str {
        self.groups[i].map_or("", |(a, b)| &self.text[a..b])
    }

    pub fn start(&self) -> usize {
        self.groups[0].expect("全体は必ず在る").0
    }

    pub fn end(&self) -> usize {
        self.groups[0].expect("全体は必ず在る").1
    }
}

pub fn rx(pattern: &str) -> Rx {
    Rx(Regex::new(pattern).unwrap_or_else(|e| panic!("正規表現 {pattern}: {e}")))
}

impl Rx {
    fn hits<'r, 'a: 'r>(&'r self, text: &'a str) -> impl Iterator<Item = Hit<'a>> + 'r {
        let hits = self.0.captures_iter(text).map(|c| c.expect("照合"));
        hits.map(|c| Hit { text, groups: (0..c.len()).map(|i| c.get(i).map(|m| (m.start(), m.end()))).collect() })
    }

    pub fn hit(&self, text: &str) -> bool {
        self.0.is_match(text).expect("照合")
    }

    pub fn all<'a>(&self, text: &'a str) -> Vec<Hit<'a>> {
        self.hits(text).collect()
    }

    pub fn first<'a>(&self, text: &'a str) -> Option<Hit<'a>> {
        self.hits(text).next()
    }
}

/// 裏の糸の仕事が済むのを、結果そのもので待つ（上限20秒）。
pub fn until(done: impl FnMut() -> bool) -> bool {
    until_for(20, done)
}

/// 上限の秒を決めて待つ（製品の側に、それより長い間隔が在るとき）。
pub fn until_for(sec: u64, mut done: impl FnMut() -> bool) -> bool {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(sec);
    while !done() {
        if std::time::Instant::now() > end {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    true
}
