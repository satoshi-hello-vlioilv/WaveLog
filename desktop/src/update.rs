//! 更新（§9.555）——共有の置き場で「配る版」を読み、手元のアプリのフォルダをその版にそろえる。
//!
//! 置き場（`update_dir()`・既定は利用者の指定した共有フォルダ）:
//!   `release.json`          … 配る版（`{"version": "2.442.0", …}`）。決めるのはメンテナンス者（`wavelog_core::app_update`）
//!   `versions\<版>\`         … 版ごとの中身と `manifest.json`（全ファイルの道・大きさ・sha256・入れ替える項目 `payload`）
//!
//! 窓が起動画面の中で、**業務を始める前に**行う（動いている物が掴んでいるファイルを入れ替えない）:
//!   1. `release.json` を読む（届かなければ `REACH` で打ち切ってそのまま起動・共有が無い日も開ける）
//!   2. 手元の版（[`local_version`]）と同じなら何もしない
//!   3. 違えば `<アプリ>\.update\<版>.stage\` へ写して **大きさと sha256 を全部確かめる**
//!   4. `payload` の項目ごとに入れ替える（今の物は `<アプリ>\.update\<前の版>.old\` へ）。途中で失敗したら**戻す**
//!
//! **データ（`db`・`config`）は `payload` に入らないので触らない**。前の版へ戻すのも同じ道（配る版を選び直すだけ）。
//! 開発の作業ツリー（`.git` が在る）は入れ替えない。

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

/// 置き場の既定・置き場を変える鍵・共有の設定の控え・版の字と道の欠片の決まりは、版を置く側と同じ物を読む（§9.800）。
/// 控え（`config/update.json`）は共有の設定（パス設定マスタの `update_dir`）の写し。窓は起動のとき、マスタを開く前に
/// 置き場を知る必要があるので、動いている間に書いておく（`app_update_http::remember()`・§9.557）。
use wavelog_core::app_update::plain_name;
pub use wavelog_core::app_update::{safe_version, CONFIG_KEY, DEFAULT_DIR, MIRROR};
/// 共有に届くのを待つ長さ。届かない UNC は OS が数十秒待たせることがある（起動を待たせない）。
pub const REACH: Duration = Duration::from_secs(3);
/// 手元の作業場所（`<アプリ>\.update`）。
pub const WORK: &str = ".update";

/// 入れ替えの進み具合（起動画面へ・§9.606）。字は起動画面（`desktop/splash`）が1箇所で決める。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// 写して確かめた数（全部で `total`）
    Copy { done: usize, total: usize },
    /// 入れ替えている
    Swap,
}

/// 版の向き（§9.606・利用者の指示「版を戻すときと版をアップデートするときでメッセージを変えたり」）。
/// 配る版が手元より新しければ "up"、古ければ "down"。数で比べる（`2.10.0` は `2.9.0` より新しい）。読めない字は "up"。
pub fn direction(have: &str, want: &str) -> &'static str {
    let parse = |v: &str| v.split('.').map(|p| p.parse::<u64>()).collect::<Result<Vec<_>, _>>();
    match (parse(have), parse(want)) {
        (Ok(h), Ok(w)) if w < h => "down",
        _ => "up",
    }
}

/// 何が起きたか（起動画面と記録が言う）。
#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// 配る版と同じ（何もしない）
    UpToDate(String),
    /// 確かめなかった・そろえなかった理由（届かない・配る版が無い・開発の作業ツリー）
    Skipped(String),
    /// そろえた。exe も変わったか（変わったら新しい exe で開き直す）
    Applied { from: String, to: String, exe_changed: bool },
    /// そろえられなかった（前の版のまま起動する）
    Failed(String),
}

/// 置き場。`config/local.json` の `update_dir`（この PC だけの上書き）→ `config/update.json`（共有の設定か、入れた元の控え）→ 既定。
/// 順は版を置く側（`app_update_http::dir_choice()`）と同じ。`%VAR%` は展開する。
pub fn update_dir(app_root: &Path) -> PathBuf {
    let conf = app_root.join("config");
    let given = ["local.json", MIRROR].iter().map(|f| config_value(&conf.join(f))).find(|s| !s.is_empty()).unwrap_or_default();
    PathBuf::from(if given.is_empty() { DEFAULT_DIR.to_string() } else { given })
}

/// JSON ファイルの `update_dir`（BOM は外す・無い／読めない／空なら空文字）。
fn config_value(path: &Path) -> String {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)).ok())
        .and_then(|v| v[CONFIG_KEY].as_str().map(str::to_owned))
        .map(|s| expand_vars(s.trim()))
        .unwrap_or_default()
}

/// `%NAME%` を環境変数で展開する（無ければそのまま残す）。
fn expand_vars(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        match tail.find('%') {
            Some(j) => {
                let name = &tail[..j];
                match std::env::var(name) {
                    Ok(v) if !name.is_empty() => out.push_str(&v),
                    _ => out.push_str(&rest[i..i + j + 2]),
                }
                rest = &tail[j + 1..];
            }
            None => {
                out.push_str(&rest[i..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// 手元の版（読み方は業務の側と同じ1箇所・§9.832）。読めなければ None。
pub fn local_version(app_root: &Path) -> Option<String> {
    wavelog_core::changelog::version_in(app_root)
}

/// `f` を別の糸で動かし、`wait` で打ち切る（届かない共有で起動を止めない）。
fn within<T: Send + 'static>(wait: Duration, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(wait).ok()
}

/// 配る版を読む。`Ok(None)`＝決めていない、`Err`＝届かない・読めない。
/// 「無い」は**置き場のフォルダが在るときだけ**「決めていない」と読む——届かない UNC（WinError 53）も「無い」と答えるので、
/// フォルダごと見えないなら「置き場が見つかりません」と言う（前は「配る版が決まっていません」と取り違えていた・§9.561）。
pub fn release_version(dir: &Path, wait: Duration) -> Result<Option<String>, String> {
    let file = dir.join("release.json");
    let shown = file.display().to_string();
    let (folder, folder_shown) = (dir.to_path_buf(), dir.display().to_string());
    match within(wait, move || std::fs::read(&file).map_err(|e| (e.kind() == std::io::ErrorKind::NotFound && !folder.is_dir(), e))) {
        None => Err(format!("{} 秒待っても置き場に届きません（{shown}）", wait.as_secs())),
        Some(Err((true, e))) => Err(format!("置き場が見つかりません（{folder_shown}）: {e}")),
        Some(Err((_, e))) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Some(Err((_, e))) => Err(format!("配る版を読めません（{shown}）: {e}")),
        Some(Ok(b)) => {
            let v: Value = serde_json::from_slice(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b))
                .map_err(|e| format!("配る版の形が違います（{shown}）: {e}"))?;
            Ok(v["version"].as_str().map(str::to_owned).filter(|s| !s.is_empty()))
        }
    }
}

fn sha256_of(p: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    std::io::copy(&mut f, &mut h)?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// 入れ替えない置き場（データ・設定）。Windows の名前は大文字小文字を区別しないので、比べるときも区別しない（§9.629）。
const KEEP: [&str; 2] = ["db", "config"];

/// 版のフォルダを `stage` へ写し、manifest どおりか（大きさ・sha256）を全部確かめる。戻り値は入れ替える項目。
pub fn stage(src: &Path, stage: &Path, progress: &dyn Fn(Step)) -> Result<Vec<String>, String> {
    let man: Value = serde_json::from_slice(
        &std::fs::read(src.join("manifest.json")).map_err(|e| format!("版の目録（manifest.json）を読めません: {e}"))?,
    )
    .map_err(|e| format!("版の目録の形が違います: {e}"))?;
    let payload: Vec<String> = man["payload"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect();
    let files = man["files"].as_array().ok_or("版の目録にファイルの並びがありません")?;
    if payload.is_empty() || payload.iter().any(|p| !plain_name(p) || KEEP.iter().any(|k| p.eq_ignore_ascii_case(k))) {
        return Err(format!("入れ替える項目が正しくありません: {payload:?}"));
    }
    let _ = std::fs::remove_dir_all(stage);
    let total = files.len();
    for (i, f) in files.iter().enumerate() {
        let rel = f["path"].as_str().unwrap_or("");
        let parts: Vec<&str> = rel.split('/').collect();
        if rel.is_empty() || !parts.iter().all(|p| plain_name(p)) || !payload.iter().any(|p| p == parts[0]) {
            return Err(format!("目録に正しくない道があります: {rel}"));
        }
        let (from, to) = (parts.iter().fold(src.to_path_buf(), |a, p| a.join(p)), parts.iter().fold(stage.to_path_buf(), |a, p| a.join(p)));
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("写す先を作れません（{}）: {e}", d.display()))?;
        }
        std::fs::copy(&from, &to).map_err(|e| format!("写せません（{rel}）: {e}"))?;
        let size = std::fs::metadata(&to).map(|m| m.len()).unwrap_or(u64::MAX);
        let sum = sha256_of(&to).map_err(|e| format!("確かめられません（{rel}）: {e}"))?;
        if Some(size) != f["size"].as_u64() || Some(sum.as_str()) != f["sha256"].as_str() {
            return Err(format!("写した物が目録と合いません（{rel}）。置き場の版が壊れているか、写す途中で切れました"));
        }
        if i % 25 == 0 || i + 1 == total {
            progress(Step::Copy { done: i + 1, total });
        }
    }
    Ok(payload)
}

/// 「使用中」で断られた名前の付け替えを待つ長さ（合計）。Windows はファイルを使い終わった直後にもフォルダを掴んだままのことがある
/// （ウイルス対策の検査・終わる途中の前の窓。§9.568 の追補で実際に os error 32 で断られた）。断りが続くなら本当に使われているので、待つのはこの長さまで。
const BUSY_WAIT: Duration = Duration::from_millis(3000);
const BUSY_STEP: Duration = Duration::from_millis(150);

/// 名前の付け替え。「使用中」（32・33）と「拒否」（5）だけは`BUSY_WAIT`まで待ってやり直す。待った回数を返す。
fn rename_patiently(from: &Path, to: &Path) -> std::io::Result<u32> {
    let mut tries = 0u32;
    loop {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(tries),
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33)) && BUSY_STEP * (tries + 1) <= BUSY_WAIT => {
                tries += 1;
                std::thread::sleep(BUSY_STEP);
            }
            Err(e) => return Err(e),
        }
    }
}

/// 入れ替えを断られた理由。**誰が掴んでいるか**を Windows に聞いて添える（§9.571・推して埋めない）。
fn busy_message(name: &str, cur: &Path, e: &std::io::Error) -> String {
    let who = crate::proc::holders(&crate::proc::files_under(cur, 500));
    let who = if who.is_empty() {
        "掴んでいるプロセスは分かりませんでした".to_string()
    } else {
        format!("掴んでいるプロセス: {}", who.join("・"))
    };
    format!("入れ替えられません（{name} が使用中・{}秒待ちました・{who}）: {e}", BUSY_WAIT.as_secs())
}

/// `payload` の項目を `stage` の物へ入れ替える。今の物は `old` へ。**途中で失敗したら全部戻す**。
/// 返すのは「使用中」で待った回数（記録に残し、待ちが本当に効いているかを後から読めるように）。
pub fn swap(app_root: &Path, stage: &Path, old: &Path, payload: &[String]) -> Result<u32, String> {
    let _ = std::fs::remove_dir_all(old);
    std::fs::create_dir_all(old).map_err(|e| format!("前の版の控えを作れません: {e}"))?;
    let mut done: Vec<(&String, bool)> = Vec::new(); // (項目, 前の物が在ったか)
    let mut waited = 0u32;
    let result = (|| {
        for name in payload {
            let (cur, new, keep) = (app_root.join(name), stage.join(name), old.join(name));
            let had = cur.exists();
            if had {
                waited += rename_patiently(&cur, &keep).map_err(|e| busy_message(name, &cur, &e))?;
            }
            done.push((name, had));
            if new.exists() {
                waited += rename_patiently(&new, &cur).map_err(|e| format!("新しい {name} を置けません: {e}"))?;
            }
        }
        Ok(())
    })();
    if let Err(e) = result {
        for (name, had) in done.iter().rev() {
            let (cur, new, keep) = (app_root.join(name), stage.join(name), old.join(name));
            if cur.exists() && !new.exists() {
                let _ = std::fs::rename(&cur, &new);
            }
            if *had {
                let _ = std::fs::rename(&keep, &cur);
            }
        }
        return Err(e);
    }
    Ok(waited)
}

/// exe が変わったかは**中身**で見る（大きさ＋更新時刻だと、同じ大きさの exe が同じ秒に置かれたときに見落とす）。
fn exe_stamp(app_root: &Path) -> Option<String> {
    sha256_of(&app_root.join("program").join(crate::launch::EXE)).ok()
}

/// 配る版と手元の版を比べた答え（入れ替える前・読むだけ）。
#[derive(Debug, PartialEq)]
pub enum Peek {
    /// 配る版と同じ
    Same(String),
    /// 確かめなかった理由（届かない・配る版が無い・開発の作業ツリー）
    Skip(String),
    /// 配る版の字が正しくない
    Bad(String),
    /// 違う（そろえる）
    Differs { have: String, want: String, dir: PathBuf },
}

/// 配る版を読んで手元と比べる（入れ替えない）。届かなければ `REACH` で打ち切る。
pub fn peek(app_root: &Path) -> Peek {
    if app_root.join(".git").exists() && std::env::var_os("WAVELOG_UPDATE_FORCE").is_none() {
        return Peek::Skip("開発の作業ツリーなので更新しません".into());
    }
    // デモ中は共有へ触れない・紹介の最中に版が替わって開き直さない（§9.736）。
    if wavelog_core::paths::demo_active() {
        return Peek::Skip("デモモードなので更新しません".into());
    }
    let dir = update_dir(app_root);
    let read = release_version(&dir, REACH);
    if read.is_ok() {
        // 置き場に届いたら、新しい PC へ渡す設定の写しも新しくする（マスタの置き場を共有から渡す・§9.568）
        let _ = crate::install::mirror_seed(&app_root.join("config"), &dir);
    }
    let want = match read {
        Ok(Some(v)) => v,
        Ok(None) => return Peek::Skip("配る版が決まっていません".into()),
        Err(e) => return Peek::Skip(e),
    };
    if !safe_version(&want) {
        return Peek::Bad(format!("配る版の字が正しくありません: {want:?}"));
    }
    let have = local_version(app_root).unwrap_or_default();
    if have == want {
        Peek::Same(have)
    } else {
        Peek::Differs { have, want, dir }
    }
}

/// 配る版へそろえる（`peek()`が Differs と答えたとき・**業務を始める前に**呼ぶ）。
pub fn apply(app_root: &Path, dir: &Path, have: &str, want: &str, log: &dyn Fn(&str), progress: &dyn Fn(Step)) -> Outcome {
    let work = app_root.join(WORK);
    let stage_dir = work.join(format!("{want}.stage"));
    let old = work.join(format!("{}.old", if safe_version(have) { have } else { "unknown" }));
    let before = exe_stamp(app_root);
    let payload = match stage(&dir.join("versions").join(want), &stage_dir, progress) {
        Ok(p) => p,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&stage_dir);
            return Outcome::Failed(e);
        }
    };
    progress(Step::Swap);
    match swap(app_root, &stage_dir, &old, &payload) {
        Ok(0) => {}
        Ok(n) => log(&format!("UPDATE 使用中で {n} 回待ってから入れ替えました（{}ms ごと）", BUSY_STEP.as_millis())),
        Err(e) => {
            let _ = std::fs::remove_dir_all(&stage_dir);
            return Outcome::Failed(e);
        }
    }
    let _ = std::fs::remove_dir_all(&stage_dir);
    // 前の版の控えは1つだけ残す（直前の版。それより古い控えは消す）
    for e in std::fs::read_dir(&work).into_iter().flatten().flatten() {
        if e.path() != old && e.file_name().to_string_lossy().ends_with(".old") {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    log(&format!("UPDATE {have} → {want}（{}）", dir.display()));
    Outcome::Applied { from: have.to_string(), to: want.to_string(), exe_changed: exe_stamp(app_root) != before }
}

/// 配る版を読み、違えばそろえる（`peek()`→`apply()`を続けて・初回のインストールと網が使う）。
pub fn check_and_apply(app_root: &Path, log: &dyn Fn(&str), progress: &dyn Fn(Step)) -> Outcome {
    match peek(app_root) {
        Peek::Same(v) => Outcome::UpToDate(v),
        Peek::Skip(why) => Outcome::Skipped(why),
        Peek::Bad(why) => Outcome::Failed(why),
        Peek::Differs { have, want, dir } => apply(app_root, &dir, &have, &want, log, progress),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;

    /// 版の向きは数で比べる（§9.606・起動画面が「新しい版へ更新」「前の版へ戻す」を言い分ける）。
    #[test]
    fn direction_compares_numbers() {
        assert_eq!(direction("2.497.0", "2.498.0"), "up");
        assert_eq!(direction("2.498.0", "2.497.0"), "down");
        assert_eq!(direction("2.9.0", "2.10.0"), "up", "字ではなく数で比べる");
        assert_eq!(direction("2.10.0", "2.9.0"), "down");
        assert_eq!(direction("", "2.498.0"), "up", "手元の版が読めなければ更新と言う");
    }

    #[test]
    fn missing_folder_is_not_an_undecided_release() {
        let d = tmp("rv");
        assert_eq!(release_version(&d, REACH), Ok(None), "置き場は在り配る版が無い＝決めていない");
        let gone = d.join("nowhere");
        let e = release_version(&gone, REACH).unwrap_err();
        assert!(e.contains("置き場が見つかりません"), "置き場ごと無い・届かない UNC は「決めていない」と取り違えない: {e}");
        fs::remove_dir_all(&d).ok();
    }

    /// 目録の入れ替える項目と道は、アプリのフォルダの中の決まった所だけ（§9.629）。悪い目録は写す前に1つ残らず断る。
    /// 前は `/` で切った欠片の中の `\\`（Windows では区切り）と、大文字の `DB`・`Config`・`.` を通した。
    #[test]
    fn stage_refuses_every_bad_manifest() {
        let bad: Vec<(Vec<&str>, &str)> = vec![
            (vec!["DB"], "DB/master.sqlite3"),
            (vec!["Config"], "Config/local.json"),
            (vec!["."], "./x"),
            (vec![".update"], ".update/x"),
            (vec!["backend"], "backend/..\\..\\x"),
            (vec!["backend"], "backend/\\x"),
            (vec!["backend"], "backend/./x"),
            (vec!["backend"], "backend/a\\b"),
            (vec!["backend"], "backend/c:x"),
            (vec!["backend"], "backend/../x"),
        ];
        let mut passed = vec![];
        for (i, (payload, path)) in bad.iter().enumerate() {
            let src = tmp(&format!("bad{i}"));
            fs::write(
                src.join("manifest.json"),
                serde_json::json!({"version": "9.9.9", "payload": payload,
                "files": [{"path": path, "size": 0, "sha256": ""}]})
                .to_string(),
            )
            .unwrap();
            let st = src.join("stage");
            if stage(&src, &st, &|_| {}).map_err(|e| e.contains("正しくない") || e.contains("正しくありません")) != Err(true) {
                passed.push(format!("{payload:?} {path}"));
            }
            fs::remove_dir_all(&src).ok();
        }
        assert!(passed.is_empty(), "断らなかった悪い目録 {} / {}: {passed:?}", passed.len(), bad.len());
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wl-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// 版のフォルダと目録を作る（`wavelog_core::app_update` が作る物と同じ形）。
    pub(crate) fn version(share: &Path, v: &str, body: &str) {
        version_as(share, v, body, ("backend/changelog_data.py", format!("APP_VERSION='{v}'\n")));
    }

    /// 版の字の持ち方（`stamp`）を選んで作る。
    fn version_as(share: &Path, v: &str, body: &str, stamp: (&str, String)) {
        let root = share.join("versions").join(v);
        let files = [stamp, ("backend/a.py", body.to_string()), ("program/WaveLog.exe", format!("exe {v}"))];
        let mut list = vec![];
        for (p, text) in &files {
            let f = root.join(p);
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(&f, text).unwrap();
            list.push(serde_json::json!({"path": p, "size": text.len(), "sha256": sha256_of(&f).unwrap()}));
        }
        let man = serde_json::json!({"version": v, "payload": ["backend", "program"], "files": list});
        fs::write(root.join("manifest.json"), man.to_string()).unwrap();
    }

    fn app(root: &Path, v: &str) {
        fs::create_dir_all(root.join("backend")).unwrap();
        fs::create_dir_all(root.join("program")).unwrap();
        fs::create_dir_all(root.join("db")).unwrap();
        fs::write(root.join("backend/changelog_data.py"), format!("# x\nAPP_VERSION='{v}'\n")).unwrap();
        fs::write(root.join("backend/old_only.py"), "old").unwrap();
        fs::write(root.join("program/WaveLog.exe"), format!("exe {v}")).unwrap();
        fs::write(root.join("db/master.sqlite3"), "data").unwrap();
    }

    fn config(root: &Path, share: &Path) {
        fs::create_dir_all(root.join("config")).unwrap();
        fs::write(root.join("config/local.json"), serde_json::json!({CONFIG_KEY: share}).to_string()).unwrap();
    }

    #[test]
    fn reads_version_and_place() {
        let t = tmp("read");
        app(&t, "2.441.0");
        assert_eq!(local_version(&t).as_deref(), Some("2.441.0"));
        assert_eq!(update_dir(&t), PathBuf::from(DEFAULT_DIR), "どちらも無ければ既定（利用者の指定した共有）");
        fs::create_dir_all(t.join("config")).unwrap();
        fs::write(t.join("config").join(MIRROR), r#"{"update_dir":"/x/shared"}"#).unwrap();
        assert_eq!(update_dir(&t), PathBuf::from("/x/shared"), "共有の設定の控え（動いている間に業務が写す）");
        config(&t, Path::new("/x/share"));
        assert_eq!(update_dir(&t), PathBuf::from("/x/share"), "この PC の local.json が控えより先");
        fs::write(t.join("config").join(MIRROR), r#"{"update_dir":""}"#).unwrap();
        fs::remove_file(t.join("config").join("local.json")).unwrap();
        assert_eq!(update_dir(&t), PathBuf::from(DEFAULT_DIR), "控えが空なら既定");
        assert!(safe_version("2.442.0") && !safe_version("../x") && !safe_version(""));
        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn applies_the_release_and_keeps_data() {
        let t = tmp("apply");
        let (root, share) = (t.join("app"), t.join("share"));
        app(&root, "2.441.0");
        config(&root, &share);
        version(&share, "2.442.0", "new");
        fs::write(share.join("release.json"), r#"{"version":"2.442.0"}"#).unwrap();
        let out = check_and_apply(&root, &|_| {}, &|_| {});
        assert_eq!(out, Outcome::Applied { from: "2.441.0".into(), to: "2.442.0".into(), exe_changed: true });
        assert_eq!(local_version(&root).as_deref(), Some("2.442.0"));
        assert_eq!(fs::read_to_string(root.join("backend/a.py")).unwrap(), "new");
        assert!(!root.join("backend/old_only.py").exists(), "前の版だけに在った物は残らない（項目ごと入れ替える）");
        assert_eq!(fs::read_to_string(root.join("db/master.sqlite3")).unwrap(), "data", "データは触らない");
        assert!(root.join(".update/2.441.0.old/backend/old_only.py").exists(), "前の版は控えに残る");
        assert_eq!(check_and_apply(&root, &|_| {}, &|_| {}), Outcome::UpToDate("2.442.0".into()));
        // 前の版へ戻す＝配る版を選び直すだけ
        version(&share, "2.441.0", "old");
        fs::write(share.join("release.json"), r#"{"version":"2.441.0"}"#).unwrap();
        assert!(matches!(check_and_apply(&root, &|_| {}, &|_| {}), Outcome::Applied { .. }));
        assert_eq!(fs::read_to_string(root.join("backend/a.py")).unwrap(), "old");
        let _ = fs::remove_dir_all(&t);
    }

    /// 版の1行（`changelog_data.py`）の無い版へ上げても、版を読めて、くり返し入れ替えない。前の版へも戻せる（§9.832）。
    #[test]
    fn moves_to_a_version_without_the_python_line_and_back() {
        let t = tmp("nopy");
        let (root, share) = (t.join("app"), t.join("share"));
        app(&root, "2.721.0");
        config(&root, &share);
        let log = r#"[{"version":"2.723.0","notes":[]},{"version":"2.721.0","notes":[]}]"#;
        version_as(&share, "2.723.0", "new", ("backend/changelog.json", log.into()));
        version(&share, "2.721.0", "old");
        let release = |v: &str| fs::write(share.join("release.json"), serde_json::json!({"version": v}).to_string()).unwrap();
        release("2.723.0");
        assert!(matches!(check_and_apply(&root, &|_| {}, &|_| {}), Outcome::Applied { .. }));
        assert!(!root.join("backend/changelog_data.py").exists(), "前の版の1行は残らない");
        assert_eq!(check_and_apply(&root, &|_| {}, &|_| {}), Outcome::UpToDate("2.723.0".into()));
        release("2.721.0");
        assert!(matches!(check_and_apply(&root, &|_| {}, &|_| {}), Outcome::Applied { .. }));
        assert_eq!(check_and_apply(&root, &|_| {}, &|_| {}), Outcome::UpToDate("2.721.0".into()));
        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn a_broken_version_changes_nothing() {
        let t = tmp("broken");
        let (root, share) = (t.join("app"), t.join("share"));
        app(&root, "2.441.0");
        config(&root, &share);
        version(&share, "2.442.0", "new");
        fs::write(share.join("versions/2.442.0/backend/a.py"), "tampered").unwrap();
        fs::write(share.join("release.json"), r#"{"version":"2.442.0"}"#).unwrap();
        let out = check_and_apply(&root, &|_| {}, &|_| {});
        assert!(matches!(&out, Outcome::Failed(e) if e.contains("合いません")), "{out:?}");
        assert_eq!(local_version(&root).as_deref(), Some("2.441.0"), "確かめられなければ1つも入れ替えない");
        assert!(root.join("backend/old_only.py").exists());
        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn unreachable_or_undecided_is_skipped() {
        let t = tmp("skip");
        let root = t.join("app");
        app(&root, "2.441.0");
        config(&root, &t.join("nowhere"));
        assert!(matches!(check_and_apply(&root, &|_| {}, &|_| {}), Outcome::Skipped(_)), "配る版が無ければそのまま起動");
        fs::create_dir_all(root.join(".git")).unwrap();
        assert!(matches!(check_and_apply(&root, &|_| {}, &|_| {}), Outcome::Skipped(e) if e.contains("開発")));
        assert!(within(Duration::from_millis(50), || std::thread::sleep(Duration::from_secs(2))).is_none(), "待ちは打ち切る");
        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn rename_waits_only_for_busy() {
        // 使用中でない失敗（元が無い）は待たずにすぐ返す——待つのは「使用中」「拒否」だけ
        let t = tmp("busy");
        let t0 = std::time::Instant::now();
        assert!(rename_patiently(&t.join("none"), &t.join("x")).is_err());
        assert!(t0.elapsed() < BUSY_STEP, "使用中でない失敗で待っている");
        fs::create_dir_all(t.join("a")).unwrap();
        assert_eq!(rename_patiently(&t.join("a"), &t.join("b")).unwrap(), 0);
        assert!(t.join("b").exists());
        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn swap_rolls_back_when_a_step_fails() {
        let t = tmp("swap");
        let (root, st, old) = (t.join("app"), t.join("stage"), t.join("old"));
        app(&root, "2.441.0");
        fs::create_dir_all(st.join("backend")).unwrap();
        fs::write(st.join("backend/changelog_data.py"), "APP_VERSION='9'\n").unwrap();
        // 2つ目の項目は控えへ移せない形（控えの中に親が無い道）にして、途中で失敗させる
        fs::create_dir_all(root.join("a/b")).unwrap();
        let payload = vec!["backend".to_string(), "a/b".to_string()];
        assert!(swap(&root, &st, &old, &payload).is_err());
        assert_eq!(local_version(&root).as_deref(), Some("2.441.0"), "1つ目に入れ替えた物も元へ戻す");
        assert!(root.join("backend/old_only.py").exists() && root.join("a/b").exists());
        assert!(st.join("backend/changelog_data.py").exists(), "新しい物は写した先へ戻る（半端に混ざらない）");
        let _ = fs::remove_dir_all(&t);
    }
}
