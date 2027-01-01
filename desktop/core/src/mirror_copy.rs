//! 共有の読み取り専用 DB を手元へ**写す側**（`backend/db_mirror.py` の写し取りの写し・§9.650）。読む側は [`crate::mirror`]。
//!
//! 共有の写し方の約束（`docs/SHARED_READ.md`・R3〜R6）: 書き手の作業中の印があれば写さない → 置き換えを許す開き方で休まず丸ごと1回で写す →
//! 写し終えたら元の印をもう一度見る → 採用する前に `PRAGMA quick_check` → **採用は置き換えの1手**（世代名の新しいファイルなので読み手とぶつからない）。
//!
//! **状態（直近の結果・続けて届かない回数・次の周回の時刻）と周回はここに無い**（P3 の (c)）。[`refresh_core`] は
//! 「何を見て何をしたか」だけを返し、届かなかった・見送った理由の飾り付け（`fails`・次の周回の案内）は呼ぶ側が足す。

use crate::mirror::{entry, ledger_path, legacy_path, load_ledger, mirror_path, safe_key};
use crate::{atomic_io, pyish};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 元が届かないときに待って取り直す間（合計 2.5 秒・§9.495）。
pub const STAT_RETRY_SEC: [f64; 3] = [0.3, 0.7, 1.5];
/// 測定データの `-journal` が同じ形のまま残っていたら書き手は作業中でないとみる秒数（§9.619）。
pub const STALE_MARK_SEC: f64 = 60.0;
pub const RECORDS_KEY_PREFIX: &str = "records:";
const COPY_CHUNK: usize = 4 * 1024 * 1024;

// ---------------------------------------------------------------- 失敗の字（Python の `str(OSError)` と同じ形）
fn strerror(e: &std::io::Error) -> String {
    let s = e.to_string();
    match (e.raw_os_error(), s.rfind(" (os error ")) {
        (Some(_), Some(i)) => s[..i].to_string(),
        _ => s,
    }
}

/// Python の `repr(str)`（引用符の選び方とバックスラッシュ・制御文字の逃がし方）。
fn py_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::from(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// `str(OSError)`: `[Errno 21] Is a directory: '/x'`（Windows は `[WinError 5] …`）。ファイル名が無い失敗は `: …` を付けない。
pub fn py_oserror(e: &std::io::Error, file: Option<&Path>) -> String {
    let label = if cfg!(windows) { "WinError" } else { "Errno" };
    let Some(n) = e.raw_os_error() else {
        return e.to_string();
    };
    let head = format!("[{label} {n}] {}", strerror(e));
    match file {
        Some(p) => format!("{head}: {}", py_repr(&p.to_string_lossy())),
        None => head,
    }
}

/// OS の答えを1行で（`WinError 2 指定されたファイルが見つかりません。`）。
pub fn os_error_text(e: Option<&std::io::Error>) -> String {
    let Some(e) = e else {
        return String::new();
    };
    let code = match e.raw_os_error() {
        Some(n) if n != 0 => format!("{} {n}", if cfg!(windows) { "WinError" } else { "Errno" }),
        _ => String::new(),
    };
    format!("{code} {}", strerror(e)).trim().to_string()
}

// ---------------------------------------------------------------- 元ファイルの印
/// 元ファイルの「変わったか」を見分ける印。**元のパスも含める**（パス設定を変えたとき前の元から作った写しを読み続けない）。
#[derive(Clone, Debug, PartialEq)]
pub struct Signature {
    pub source: String,
    pub size: u64,
    pub mtime_ns: i128,
}

impl Signature {
    pub fn to_value(&self) -> Value {
        json!({"source": self.source, "size": self.size, "mtime_ns": self.mtime_ns as i64})
    }
}

fn mtime_ns(m: &std::fs::Metadata) -> Option<i128> {
    let t = m.modified().ok()?;
    Some(match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_nanos() as i128,
        Err(e) => -(e.duration().as_nanos() as i128),
    })
}

/// 元ファイルの印と、取れなかった理由。**共有へ触るのはここだけ**。取れなければ `waits` だけ待って取り直す。
pub fn remote_stat(remote: &Path, waits: &[f64], sleep: &dyn Fn(f64)) -> (Option<Signature>, String) {
    let mut err = None;
    for (i, wait) in std::iter::once(&0.0).chain(waits).enumerate() {
        if i > 0 {
            sleep(*wait);
        }
        match std::fs::metadata(remote) {
            Ok(m) => {
                let sig = Signature { source: remote.to_string_lossy().into_owned(), size: m.len(), mtime_ns: mtime_ns(&m).unwrap_or(0) };
                return (Some(sig), String::new());
            }
            Err(e) => err = Some(e),
        }
    }
    (None, os_error_text(err.as_ref()))
}

/// 書き手が作業中の印（元ファイルと同じフォルダ）。DataRelay の公開の書きかけ（`.<名前>.<番号>.incoming`）と、SQLite の `-journal`・`-wal`。
pub fn writer_marks(remote: &Path) -> Vec<String> {
    let Some(name) = remote.file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.is_empty()) else {
        return Vec::new();
    };
    let low = name.to_lowercase();
    let folder = match remote.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let Ok(it) = std::fs::read_dir(&folder) else {
        return Vec::new();
    };
    let mut out: Vec<String> = it
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            let l = n.to_lowercase();
            (l.starts_with(&format!(".{low}.")) && l.ends_with(".incoming")) || l == format!("{low}-journal") || l == format!("{low}-wal")
        })
        .collect();
    out.sort();
    out
}

/// 測定データの `-journal` だけが、元ごと同じ形のまま `STALE_MARK_SEC` 以上残っているかを覚える（§9.619）。
/// 測定データ以外・`-wal`・取込の書きかけ（`.incoming`）は見送り続ける（中身が実物に無い）。
/// 印の形（名前・大きさ・更新時刻）・元の印・最初に見た時刻。どれかが動けば書き手は動いている。
type Seen = (Vec<(String, Option<u64>, Option<i128>)>, Signature, f64);

#[derive(Default)]
pub struct MarkTracker {
    seen: HashMap<String, Seen>,
}

impl MarkTracker {
    pub fn check(&mut self, key: &str, remote: &Path, marks: &[String], sig: &Signature, now: f64) -> bool {
        if marks.is_empty() || !key.starts_with(RECORDS_KEY_PREFIX) || !marks.iter().all(|n| n.to_lowercase().ends_with("-journal")) {
            self.seen.remove(key);
            return false;
        }
        let folder = remote.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let shape: Vec<_> = marks
            .iter()
            .map(|n| match std::fs::metadata(folder.join(n)) {
                Ok(m) => (n.clone(), Some(m.len()), mtime_ns(&m)),
                Err(_) => (n.clone(), None, None),
            })
            .collect();
        match self.seen.get(key) {
            Some((s, g, first)) if *s == shape && g == sig => now - first >= STALE_MARK_SEC,
            _ => {
                self.seen.insert(key.to_string(), (shape, sig.clone(), now));
                false
            }
        }
    }
}

pub fn stale_note(marks: &[String]) -> String {
    format!("書き手の印（{}）が{}秒以上同じ形のまま残っているため、書き手は作業中でないとみて写しました", marks[0], STALE_MARK_SEC as u32)
}

// ---------------------------------------------------------------- 写す・見直す・検査する
/// 元をファイルとして丸ごと写す（SQLite として開かない・置き換えを許す開き方・休まない・R4）。失敗は Python の `str(e)` の字で返す。
pub fn copy_shared(remote: &Path, tmp: &Path) -> Result<(), String> {
    let mut src = atomic_io::open_shared_read(remote).map_err(|e| py_oserror(&e, Some(remote)))?;
    // Linux はフォルダも開けてしまう（読むときに初めて失敗する）。Python の `open()` は開くときに断るので、同じ字で断る
    if src.metadata().is_ok_and(|m| m.is_dir()) {
        return Err(py_oserror(&std::io::Error::from_raw_os_error(21), Some(remote)));
    }
    let mut dst = std::fs::File::create(tmp).map_err(|e| py_oserror(&e, Some(tmp)))?;
    let mut buf = vec![0u8; COPY_CHUNK];
    loop {
        let n = src.read(&mut buf).map_err(|e| py_oserror(&e, None))?;
        if n == 0 {
            return Ok(());
        }
        dst.write_all(&buf[..n]).map_err(|e| py_oserror(&e, None))?;
    }
}

/// 写し終えた後も、元が写す前と同じで書き手の印も無いか（R5）。駄目なら見送る理由。`stale` は写す前から同じ形のまま残っていた印。
pub fn settled(remote: &Path, sig: &Signature, stale: &[String], sleep: &dyn Fn(f64)) -> Option<String> {
    let (after, _) = remote_stat(remote, &[], sleep);
    if after.as_ref() != Some(sig) {
        return Some("写しているあいだに元ファイルが入れ替わったため、見送りました。少し空けて写し直します".into());
    }
    let marks: Vec<String> = writer_marks(remote).into_iter().filter(|n| !stale.contains(n)).collect();
    marks.first().map(|m| format!("写しているあいだに書き手が書き始めたため、見送りました（{m}）。少し空けて写し直します"))
}

/// 採用してよい写しか。駄目なら理由（良ければ None）。
pub fn verify(tmp: &Path) -> Option<String> {
    let c = match Connection::open_with_flags(tmp, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI) {
        Ok(c) => c,
        Err(e) => return Some(format!("開けません: {e}")),
    };
    let _ = c.busy_timeout(Duration::from_secs(10));
    let read = || -> Result<Option<String>, rusqlite::Error> {
        // quick_check は integrity_check より軽く、壊れたページを見つけるには十分
        let row: Option<String> = c.query_row("PRAGMA quick_check(1)", [], |r| r.get::<_, String>(0)).optional()?;
        match row {
            Some(r) if r.to_lowercase() == "ok" => {}
            Some(r) => return Ok(Some(format!("整合性検査に通りません: {r}"))),
            None => return Ok(Some("整合性検査に通りません: (応答なし)".into())),
        }
        let n: i64 = c.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='table'", [], |r| r.get(0))?;
        Ok((n == 0).then(|| "テーブルが1つもありません(まだ書き込み中の可能性)".to_string()))
    };
    match read() {
        Ok(r) => r,
        Err(e) => Some(format!("読めません: {e}")),
    }
}

// ---------------------------------------------------------------- 世代
fn generation_prefix(key: &str) -> String {
    format!("{}.g", safe_key(key))
}

fn generation_names(cache: &Path, key: &str) -> Vec<String> {
    let prefix = generation_prefix(key);
    let Ok(it) = std::fs::read_dir(cache) else {
        return Vec::new();
    };
    it.filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(&prefix) && n.ends_with(".sqlite3") && n.len() >= prefix.len() + ".sqlite3".len())
        .collect()
}

/// 次の世代番号。今ある世代の最大＋1（台帳が消えても衝突しない）。
pub fn next_generation(cache: &Path, key: &str) -> i64 {
    let prefix = generation_prefix(key);
    let top = generation_names(cache, key)
        .iter()
        .filter_map(|n| pyish::py_int_str(&n[prefix.len()..n.len() - ".sqlite3".len()]))
        .fold(0, i64::max);
    top + 1
}

/// 今の世代以外を片付ける。**消せなくてよい**（読み手が開いている間は Windows で消せない。次の周回でまた試す）。
pub fn sweep_old_generations(cache: &Path, key: &str, keep: &Path) {
    let keep = keep.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut olds: Vec<PathBuf> = generation_names(cache, key).into_iter().filter(|n| *n != keep).map(|n| cache.join(n)).collect();
    let legacy = legacy_path(cache, key);
    if legacy.file_name().is_some_and(|n| n.to_string_lossy() != keep) && legacy.exists() {
        olds.push(legacy); // 世代を入れる前の決まった名前も、もう誰も読まない
    }
    for p in olds {
        atomic_io::unlink(&p, 0.2, true);
    }
}

/// 台帳を書き換える。**台帳自体も一時ファイル経由で置き換える**（直接書くと読み手が書きかけの JSON を読んで「写しが無い」と判断する）。
/// 書けなければ理由を返す（呼ぶ側が警告に残す。写し自体は採用済みなので止めない）。
pub fn save_entry(cache: &Path, key: &str, signature: &Signature, filename: &str) -> Result<(), String> {
    let mut led = load_ledger(cache);
    led.insert(key.to_string(), json!({"signature": signature.to_value(), "file": filename}));
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(cache)?;
        let path = ledger_path(cache);
        let tmp = path.with_extension("json.tmp");
        let text = serde_json::to_vec_pretty(&Value::Object(led.clone()))?;
        std::fs::write(&tmp, text)?;
        atomic_io::replace(&tmp, &path, atomic_io::DEFAULT_BUDGET_SEC).map(|_| ())
    };
    write().map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- 1つの元を確かめて、変わっていれば写す
pub struct Opts<'a> {
    /// 届かない元を待って取り直すか（前に届いていた元だけ・§9.495）
    pub retry: bool,
    pub sleep: &'a dyn Fn(f64),
    /// 書き手の印が「写す前から同じ形のまま残っていた」ものか（`MarkTracker::check` を呼ぶ側が包む）
    pub stale: &'a mut dyn FnMut(&[String], &Signature) -> bool,
}

/// 結果。`result` は Python の `refresh_one` の戻りと同じ鍵（`at`・飾り付けた `reason`・`fails` は呼ぶ側が足す）。
pub struct Refreshed {
    pub result: Map<String, Value>,
    /// 元に届かなかった: (見出し, OS の答え)。飾り付けて `reason` を作るのは呼ぶ側（続けて届かない回数と次の周回の案内を持つため）
    pub unreachable: Option<(&'static str, String)>,
    /// 書き手が作業中・写す間に元が変わった（少し空けて確かめ直す）
    pub busy: bool,
    pub warnings: Vec<String>,
    /// 写せたときの記録（`共有から手元へ写しました(…)`）
    pub info: Vec<String>,
}

fn generation_path(cache: &Path, key: &str, gen: i64) -> PathBuf {
    cache.join(format!("{}.g{gen}.sqlite3", safe_key(key)))
}

/// 写しが、写したときのままか（大きさが元と同じで、SQLite の書き出しで始まる）。写した直後の停電などで空（0の並び）や途中までの物が残ると、
/// 元は変わっていないので写し直されず、その元だけがいつまでも読めなかった（§9.903）。周回のたびに見るので、中身は全部は読まない。
pub fn whole(local: &Path, size: u64) -> bool {
    let mut head = [0u8; 16];
    let Ok(mut f) = std::fs::File::open(local) else { return false };
    f.read_exact(&mut head).is_ok() && &head == b"SQLite format 3\0" && f.metadata().is_ok_and(|m| m.len() == size)
}

/// 1つのデータソースを確かめ、元が変わっていれば写し直す。**例外は投げない**（写せなくても画面は前の写しで動き続ける）。
pub fn refresh_core(cache: &Path, key: &str, remote: &Path, o: &mut Opts) -> Refreshed {
    let local = mirror_path(cache, key);
    let mut r = Map::new();
    r.insert("key".into(), json!(key));
    r.insert("remote".into(), json!(remote.to_string_lossy()));
    r.insert("local".into(), json!(local.to_string_lossy()));
    r.insert("updated".into(), json!(false));
    r.insert("reason".into(), json!(""));
    let mut out = Refreshed { result: r, unreachable: None, busy: false, warnings: vec![], info: vec![] };
    let waits: &[f64] = if o.retry { &STAT_RETRY_SEC } else { &[] };
    let (sig, err) = remote_stat(remote, waits, o.sleep);
    let stored = entry(cache, key).and_then(|e| e.get("signature").cloned());
    let same = sig.as_ref().is_some_and(|s| stored.as_ref() == Some(&s.to_value()));
    // 元に写していない新しい版があるか（§9.463）。写せたら下で false に戻す
    out.result.insert("newer".into(), json!(sig.is_some() && !same));
    let local_exists = local.exists();
    if sig.is_none() && !local_exists {
        out.unreachable = Some(("共有の元ファイルへ到達できず、写しもまだありません", err));
        return out;
    }
    let spoiled = same && local_exists && !sig.as_ref().is_some_and(|s| whole(&local, s.size));
    if spoiled {
        out.warnings.push(format!("{key}: 手元の写しが壊れていたので、写し直します: {}", local.display()));
    }
    if same && local_exists && !spoiled {
        out.result.insert("reason".into(), json!("元ファイルは変わっていません"));
        out.result.insert("skipped".into(), json!(true));
        out.result.insert("newer".into(), json!(false));
        sweep_old_generations(cache, key, &local); // 前に消し損ねた世代があれば片付ける
        return out;
    }
    let Some(sig) = sig else {
        out.unreachable = Some(("共有の元ファイルへ到達できないため、前の写しを使い続けます", err));
        return out;
    };
    let marks = writer_marks(remote);
    let stale = (o.stale)(&marks, &sig);
    let busy = |out: &mut Refreshed, why: String| {
        out.busy = true;
        out.result.insert("busy".into(), json!(true));
        out.result.insert("reason".into(), json!(why));
    };
    if !marks.is_empty() && !stale {
        busy(&mut out, format!("書き手が公開している途中のため、写すのを見送りました（{}）。少し空けて写し直します", marks[0]));
        return out;
    }
    let _ = std::fs::create_dir_all(cache);
    // 今と違う名前へ書く。上書きしないので、読み手が今の写しを開いていてもぶつからない（§9.108）
    let target = generation_path(cache, key, next_generation(cache, key));
    let tmp = PathBuf::from(format!("{}.tmp", target.to_string_lossy()));
    atomic_io::unlink(&tmp, 1.0, true);
    let cleanup = |p: &Path| {
        atomic_io::unlink(p, 1.0, true);
    };
    if let Err(e) = copy_shared(remote, &tmp) {
        out.result.insert("reason".into(), json!(format!("写せませんでした: {e}")));
        cleanup(&tmp);
        return out;
    }
    let kept: &[String] = if stale { &marks } else { &[] };
    if let Some(moved) = settled(remote, &sig, kept, o.sleep) {
        cleanup(&tmp);
        busy(&mut out, moved);
        return out;
    }
    if let Some(bad) = verify(&tmp) {
        // 壊れた写しは採用しない。前の写しをそのまま使い続ける
        out.result.insert("reason".into(), json!(format!("写しが正しくないため見送りました({bad})")));
        cleanup(&tmp);
        return out;
    }
    if let Err(e) = atomic_io::flush(&tmp).and_then(|()| atomic_io::replace(&tmp, &target, atomic_io::DEFAULT_BUDGET_SEC)) {
        let mut why = format!("写しを置き換えられませんでした: {}", py_oserror(&e, None));
        let hint = crate::paths::cloud_sync_hint(&cache.to_string_lossy());
        if !hint.is_empty() {
            why += &format!("（写しの置き場が{hint}の中にあります。同期中は掴まれるため、db_dirを実ローカルへ移してください）");
        }
        out.result.insert("reason".into(), json!(why));
        cleanup(&tmp);
        return out;
    }
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if let Err(e) = save_entry(cache, key, &sig, &name) {
        out.warnings.push(format!("写しの台帳を書けませんでした: {e}"));
    }
    out.result.insert("local".into(), json!(target.to_string_lossy()));
    out.result.insert("updated".into(), json!(true));
    out.result.insert("how".into(), json!("copy"));
    out.result.insert("newer".into(), json!(false));
    out.result.insert("reason".into(), json!("写しを更新しました"));
    if stale {
        out.result.insert("note".into(), json!(stale_note(&marks)));
    }
    out.info.push(format!("{key}: 共有から手元へ写しました({} bytes, {name})", sig.size));
    sweep_old_generations(cache, key, &target);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wl-mcopy-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_spoiled_copy_is_made_again_though_the_source_is_unchanged() {
        let d = temp("spoiled");
        let (cache, remote) = (d.join("cache"), d.join("s.sqlite3"));
        Connection::open(&remote).unwrap().execute_batch("CREATE TABLE t(a); INSERT INTO t VALUES (7)").unwrap();
        let go = || refresh_core(&cache, "K", &remote, &mut Opts { retry: false, sleep: &|_| {}, stale: &mut |_, _| false });
        assert_eq!(go().result["updated"], json!(true));
        assert_eq!(go().result["skipped"], json!(true), "無事なら写し直さない");
        let size = std::fs::metadata(mirror_path(&cache, "K")).unwrap().len() as usize;
        for bad in [vec![0u8; size], std::fs::read(mirror_path(&cache, "K")).unwrap()[..size / 2].to_vec(), vec![]] {
            std::fs::write(mirror_path(&cache, "K"), &bad).unwrap();
            let r = go();
            assert_eq!((&r.result["updated"], r.warnings.len()), (&json!(true), 1), "{} バイト", bad.len());
            let n: i64 = Connection::open(mirror_path(&cache, "K")).unwrap().query_row("SELECT a FROM t", [], |r| r.get(0)).unwrap();
            assert_eq!(n, 7);
            assert_eq!(go().result["skipped"], json!(true));
        }
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn python_style_reprs() {
        assert_eq!(py_repr("/a/b"), "'/a/b'");
        assert_eq!(py_repr("it's"), "\"it's\"");
        assert_eq!(py_repr("C:\\x"), "'C:\\\\x'");
        assert_eq!(py_repr("a\nb"), "'a\\nb'");
        let e = std::io::Error::from_raw_os_error(2);
        assert_eq!(
            os_error_text(Some(&e)),
            if cfg!(windows) {
                "WinError 2 指定されたファイルが見つかりません。"
            } else {
                "Errno 2 No such file or directory"
            }
            .replace("指定されたファイルが見つかりません。", &strerror(&e))
        );
        assert_eq!(os_error_text(None), "");
    }

    #[test]
    fn a_remote_that_changed_while_copying_is_skipped() {
        let d = temp("settled");
        let f = d.join("a.db");
        std::fs::write(&f, b"x").unwrap();
        let (sig, _) = remote_stat(&f, &[], &|_| {});
        let sig = sig.unwrap();
        assert_eq!(settled(&f, &sig, &[], &|_| {}), None);
        std::fs::write(&f, b"xy").unwrap(); // 大きさが変わった＝入れ替わった
        assert!(settled(&f, &sig, &[], &|_| {}).unwrap().contains("入れ替わった"));
        std::fs::write(&f, b"x").unwrap();
        let (now_sig, _) = remote_stat(&f, &[], &|_| {});
        let now_sig = now_sig.unwrap();
        std::fs::write(d.join(".a.db.7.incoming"), b"").unwrap(); // 写している間に書き手が書き始めた
        assert!(settled(&f, &now_sig, &[], &|_| {}).unwrap().contains("書き手が書き始めた"));
        assert_eq!(settled(&f, &now_sig, &[".a.db.7.incoming".to_string()], &|_| {}), None); // 写す前から残っていた印は数えない
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn waits_only_between_tries() {
        let slept = std::cell::RefCell::new(Vec::new());
        let (sig, err) = remote_stat(Path::new("/definitely/not/here"), &STAT_RETRY_SEC, &|s| slept.borrow_mut().push(s));
        assert!(sig.is_none() && !err.is_empty());
        assert_eq!(*slept.borrow(), STAT_RETRY_SEC.to_vec());
    }
}
