//! アプリの版を共有の置き場に残し、配る版を決める（§9.555〜§9.610・Rust へ移したのは §9.800）。
//!
//! 置き場の中身:
//!   `versions/<版>/`   … 版ごとの中身（[`PAYLOAD`] の項目だけ）と `manifest.json`（全ファイルの大きさと sha256）
//!   `release.json`     … **配る版**（全 PC が起動時にそろえる版・前の版も控える）
//!   `recommend.json`   … **推奨の更新の札**（版ごと・一言つき・§9.609）。窓は読まない
//!   `WaveLog.exe`      … 新しい PC に渡す入口（配る版の exe）／`install.json` … 新しい PC へ渡す設定（§9.559）
//!
//! ここは**置き場の道を受け取って、読む・書く**だけ（置き場を決める・画面の口は [`crate::app_update_http`]）。各 PC の中身を
//! 入れ替えるのは窓（`desktop/src/update.rs`）で、起動画面の中・業務を始める前に行う。名前と決まりは窓もここを読む。
//! **データ（`db`・`config`）は版に入れない**——各 PC のアプリのフォルダに残り、入れ替えで触らない。

use crate::atomic_io;
use crate::changelog::{version_of, HISTORY, VERSION_LINE};
use crate::zip_read::{entries, read_entry, Entry};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// 置き場の既定（利用者の指定・§9.557 で Records\アプリメンテナンス から Apps へ移した）。
pub const DEFAULT_DIR: &str = r"\\nlmsrvngy03\工場内共有\検査データ\Apps\WaveLog";
/// 置き場を変える鍵。この PC の `config/local.json`・共有の設定（パス設定マスタ）・窓の読む控え [`MIRROR`] が持つ。
pub const CONFIG_KEY: &str = "update_dir";
/// 共有の設定の控え（`config/` の中）。窓は起動のとき、マスタを開く前に置き場を知る必要があるので、ここへ写しておく。
pub const MIRROR: &str = "update.json";
/// 控えが「この PC を入れた元」だという印（窓の `install::run()` が書く）。**共有の設定が空のあいだは消さない**（§9.561）。
pub const ORIGIN_KEY: &str = "from";
pub const ORIGIN_INSTALL: &str = "install";
/// 版に入れる物（アプリのフォルダの最上位の名前）。**データと開発の物は入れない**。窓はこの並びを目録から読む。
pub const PAYLOAD: [&str; 5] = ["backend", "static", "templates", "program", "README.md"];
/// アプリのフォルダの印（アプリの根からの道）。窓（`locate.rs`）は、これの在るフォルダをアプリと見る。
pub const APP_MARK: &str = "templates/index.html";
/// 版に欠かせない物（無い ZIP は断る）。前の版の窓のための `program/sidecar.py` は数えない（§9.832）。
const REQUIRED: [&str; 2] = [APP_MARK, "program/WaveLog.exe"];
pub const MANIFEST: &str = "manifest.json";
pub const RELEASE: &str = "release.json";
pub const RECOMMEND: &str = "recommend.json";
pub const VERSIONS: &str = "versions";
/// 配る入口（置き場の直下・新しい PC にはこのアドレスだけを渡す）。
pub const ENTRY_EXE: &str = "WaveLog.exe";
/// 推奨の札の一言の長さ（知らせにそのまま出すので短く切る）。
pub const NOTE_MAX: usize = 80;
/// 置いている最中に終わった書きかけを片付けるまでの長さ（別の PC がいま置いている物を消さない）。
pub const STALE: Duration = Duration::from_secs(3600);
/// 消している版の印（`versions/.<版>.<pid>.del`）。名前を変えてから中身を消す（半端な版を「置いてある版」に数えない）。
const DELETING: &str = ".del";
const BUDGET: f64 = atomic_io::DEFAULT_BUDGET_SEC;

/// 進み具合の受け手（`stage` は check → copy → finish）。
pub type Tick<'a> = &'a mut dyn FnMut(Value);

// ---------------------------------------------------------------- 字の決まり（窓も同じ物を読む）

/// 版の字として使えるか（数字で始まり、英数字・点・ハイフンだけ）。道に混ぜる前に確かめる。
pub fn safe_version(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 41
        && v.starts_with(|c: char| c.is_ascii_digit())
        && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// 目録の道の1つの欠片として使ってよい名前: 空でなく、`.` で始まらず（`.`・`..`・`.update` を断る）、
/// 区切り（`/`・`\`）とドライブの `:` を持たない（§9.629）。
pub fn plain_name(p: &str) -> bool {
    !p.is_empty() && !p.starts_with('.') && !p.contains(['/', '\\', ':'])
}

/// ZIP の中の道（頭を外したもの）が版に入れる物か。
pub fn payload_name(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    parts.iter().all(|p| plain_name(p) && *p != "__pycache__") && PAYLOAD.contains(&parts[0])
}

/// 版を数として比べる鍵（`2.10.0` > `2.9.0`）。数でない欠片は 0。
pub fn version_key(v: &str) -> Vec<u64> {
    v.split(['.', '-']).map(|x| x.parse().unwrap_or(0)).collect()
}

// ---------------------------------------------------------------- 読む

fn read_json(path: &Path) -> Option<Value> {
    let raw = std::fs::read(path).ok()?;
    serde_json::from_slice(raw.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&raw)).ok()
}

fn text(v: &Value, k: &str) -> String {
    v.get(k).map(crate::pyish::py_str_or_empty).unwrap_or_default()
}

/// 置いてある版（新しい順）。目録の無いフォルダ（書きかけ・手で置いた物）は数えない。
pub fn versions(base: &Path) -> Vec<Value> {
    let marks = recommendations(base);
    let Ok(dirs) = std::fs::read_dir(base.join(VERSIONS)) else { return Vec::new() };
    let mut out: Vec<(String, Value)> = Vec::new();
    for d in dirs.flatten() {
        let name = d.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || !d.path().is_dir() {
            continue;
        }
        let Some(m) = read_json(&d.path().join(MANIFEST)).filter(|m| m["version"] == json!(name)) else { continue };
        let row = json!({
            "version": name, "placedAt": text(&m, "placedAt"), "placedBy": text(&m, "placedBy"), "source": text(&m, "source"),
            "commit": text(&m, "commit").chars().take(7).collect::<String>(),
            "files": m["files"].as_array().map_or(0, Vec::len), "bytes": m["bytes"].as_u64().unwrap_or(0),
            "recommend": marks.get(&name).cloned().unwrap_or(Value::Null),
        });
        out.push((name, row));
    }
    out.sort_by_key(|(v, _)| std::cmp::Reverse(version_key(v)));
    out.into_iter().map(|(_, r)| r).collect()
}

fn placed(base: &Path, version: &str) -> Option<Value> {
    versions(base).into_iter().find(|v| v["version"] == json!(version))
}

/// 配る版（`release.json`）。決めていなければ `None`。
pub fn release(base: &Path) -> Option<Value> {
    read_json(&base.join(RELEASE)).filter(|r| r.is_object() && !text(r, "version").is_empty())
}

/// 推奨の更新の札 `{版: {note, setAt, setBy}}`。無い・読めなければ空（札が無い）。
pub fn recommendations(base: &Path) -> Map<String, Value> {
    match read_json(&base.join(RECOMMEND)) {
        Some(Value::Object(m)) => m.into_iter().filter(|(k, v)| v.is_object() && safe_version(k)).collect(),
        _ => Map::new(),
    }
}

/// 使っている PC へ出す推奨の更新の知らせ（§9.609）。**答えはここ1箇所**（画面は出すだけ）。
/// 出すのは、配る版に推奨の札があり、この PC の版がそれと違うときだけ（戻した版の推奨なら向きは down）。
/// 開発の作業ツリー（`dev`）では出さない（開き直してもそろわない）。
pub fn notice_of(rel: Option<&Value>, marks: &Map<String, Value>, mine: &str, dev: bool) -> Option<Value> {
    let rel = rel.filter(|_| !dev)?;
    let want = text(rel, "version");
    let mark = marks.get(&want).filter(|m| m.is_object() && want != mine)?;
    let at = Some(text(mark, "setAt")).filter(|s| !s.is_empty()).unwrap_or_else(|| text(rel, "setAt"));
    let dir = if version_key(&want) < version_key(mine) { "down" } else { "up" };
    Some(json!({"release": want, "mine": mine, "note": text(mark, "note"), "setAt": at, "direction": dir}))
}

/// 新しい PC へ渡すもの（入口のアドレスと、渡す設定）。
pub fn entry_info(base: &Path) -> Value {
    let entry = base.join(ENTRY_EXE);
    let seed = read_json(&base.join(crate::paths::SEED_FILE)).unwrap_or(Value::Null);
    let kept: Map<String, Value> =
        crate::paths::SEED_KEYS.iter().map(|k| (k.to_string(), json!(text(&seed, k)))).filter(|(_, v)| *v != json!("")).collect();
    json!({"path": entry.to_string_lossy(), "exists": entry.is_file(), "seed": kept})
}

// ---------------------------------------------------------------- 書く道具

fn no(error: String) -> Value {
    json!({"ok": false, "error": error})
}

fn stamp() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M").to_string()
}

/// 字下げ1の JSON（人が開いて読むことがある）。
fn pretty(v: &Value) -> Vec<u8> {
    use serde::Serialize;
    let mut out = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(&mut out, serde_json::ser::PrettyFormatter::with_indent(b" "));
    if v.serialize(&mut ser).is_err() {
        out = v.to_string().into_bytes(); // 値から作る字は失敗しない（念のため1行で書く）
    }
    out
}

/// 途中のファイルへ書いてから名前を変える（読む側が半端な物を見ない）。失敗したら途中の物を残さない。
fn put_with(dst: &Path, write: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
    let name = dst.file_name().unwrap_or_default().to_string_lossy();
    let tmp = dst.with_file_name(format!("{name}.{}.tmp", std::process::id()));
    let done = write(&tmp).and_then(|()| atomic_io::replace(&tmp, dst, BUDGET).map(|_| ()));
    if done.is_err() {
        atomic_io::unlink(&tmp, 0.0, true);
    }
    done
}

pub(crate) fn put(dst: &Path, bytes: &[u8]) -> io::Result<()> {
    put_with(dst, |tmp| std::fs::write(tmp, bytes))
}

fn sha256(path: &Path) -> io::Result<String> {
    let (mut f, mut h, mut buf) = (std::fs::File::open(path)?, Sha256::new(), vec![0u8; 1 << 20]);
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(format!("{:x}", h.finalize()));
        }
        h.update(&buf[..n]);
    }
}

/// 置いている最中に終わった書きかけ（`.tmp`・`older` より古い物だけ＝別の PC がいま置いている物を消さない）と、
/// 消し切れなかった版（`.del`・誰も書き足さないので古さを問わない）を片付ける。→ 片付けた数。
pub fn sweep_partial(base: &Path, older: Duration) -> usize {
    let Ok(dirs) = std::fs::read_dir(base.join(VERSIONS)) else { return 0 };
    let mut gone = 0;
    for d in dirs.flatten() {
        let name = d.file_name().to_string_lossy().to_string();
        let young = || {
            let at = d.metadata().and_then(|m| m.modified()).unwrap_or_else(|_| SystemTime::now());
            SystemTime::now().duration_since(at).unwrap_or_default() < older
        };
        let ours = name.starts_with('.') && (name.ends_with(DELETING) || (name.ends_with(".tmp") && !young()));
        // 片付けられなければ次に開いたときにもう一度
        if ours && d.path().is_dir() && std::fs::remove_dir_all(d.path()).is_ok() {
            gone += 1;
        }
    }
    gone
}

// ---------------------------------------------------------------- 版を置く

struct Package<'a> {
    data: &'a [u8],
    /// 頭を外した道（`/` 区切り）→ ZIP の中の1つ。版に入れる物だけ・道の順。
    files: BTreeMap<String, Entry>,
    version: String,
}

/// ZIP を検める。`Err` は断る理由。
fn open_zip(data: &[u8]) -> Result<Package<'_>, String> {
    let list = entries(data).ok_or("ZIP ファイルとして読めません（GitHub の「Download ZIP」で落とした物を選んでください）。")?;
    // アプリのフォルダにあたる頭（GitHub の ZIP は `WaveLog-main/` が付く）
    let head = list
        .iter()
        .find_map(|e| [HISTORY, VERSION_LINE].iter().find_map(|f| e.name.strip_suffix(f)).map(str::to_string))
        .ok_or("アプリの ZIP ではありません（backend/changelog.json が入っていません）。")?;
    let mut files: BTreeMap<String, Entry> = list
        .into_iter()
        .filter(|e| !e.name.ends_with('/'))
        .filter_map(|e| e.name.strip_prefix(head.as_str()).map(str::to_string).map(|rel| (rel, e)))
        .collect();
    let lack: Vec<&str> = REQUIRED.iter().copied().filter(|r| !files.contains_key(*r)).collect();
    if !lack.is_empty() {
        return Err(format!("欠かせない物が入っていません: {}", lack.join("・")));
    }
    let body = |rel: &str| files.get(rel).map(|e| read_entry(data, e).ok_or_else(|| damaged(rel))).transpose();
    let (line, history) = (body(VERSION_LINE)?, body(HISTORY)?);
    let line = line.map(|b| String::from_utf8_lossy(&b).into_owned());
    let version = version_of(line.as_deref(), history.as_deref()).unwrap_or_default();
    if !safe_version(&version) {
        return Err(format!("版を読めません（{}）", if line.is_some() { VERSION_LINE } else { HISTORY }));
    }
    files.retain(|rel, _| payload_name(rel));
    Ok(Package { data, files, version })
}

fn damaged(rel: &str) -> String {
    format!("ZIP の中身が壊れています（{rel}）。落とす途中で切れたかもしれないので、もう一度ダウンロードした物を選んでください。")
}

/// 版に入れる物を `tmp` へ写す。**写しながら sha256 を数える**（共有は遅いので読み直さない）。→ 目録の `files`。
fn copy_payload(p: &Package, tmp: &Path, tick: Tick) -> Result<Vec<Value>, String> {
    let total_bytes: usize = p.files.values().map(|e| e.full).sum();
    let (mut out, mut done) = (Vec::new(), 0);
    for (i, (rel, e)) in p.files.iter().enumerate() {
        let body = read_entry(p.data, e).ok_or_else(|| damaged(rel))?;
        let to = rel.split('/').fold(tmp.to_path_buf(), |a, x| a.join(x));
        let save = || -> io::Result<()> {
            std::fs::create_dir_all(to.parent().unwrap_or(tmp))?;
            let mut f = std::fs::File::create(&to)?;
            f.write_all(&body)
        };
        save().map_err(|e| e.to_string())?;
        out.push(json!({"path": rel, "size": body.len(), "sha256": format!("{:x}", Sha256::digest(&body))}));
        done += body.len();
        tick(json!({"stage": "copy", "done": i + 1, "total": p.files.len(), "bytes": done, "totalBytes": total_bytes}));
    }
    Ok(out)
}

/// ZIP（GitHub の main を落とした物）を検めて、`versions/<版>/` として置く。
///
/// 断る: ZIP でない・アプリの物でない・欠かせない物が無い・中身が壊れている・**同じ版がもう在る**（版を上げずに置き直すと、
/// もうその版を写した PC と中身が食い違う）。置くときは途中のフォルダへ書いてから名前を変える（半端な版を残さない）。
pub fn publish_zip(data: &[u8], source: &str, uid: &str, base: &Path, tick: Tick) -> Value {
    tick(json!({"stage": "check"}));
    sweep_partial(base, STALE);
    let p = match open_zip(data) {
        Ok(p) => p,
        Err(why) => return no(why),
    };
    let (version, home) = (p.version.as_str(), base.join(VERSIONS));
    let dest = home.join(version);
    if dest.exists() {
        let why = format!("版 {version} はもう置いてあります。版を上げた ZIP を選んでください。");
        return json!({"ok": false, "error": why, "version": version});
    }
    let total_bytes: usize = p.files.values().map(|e| e.full).sum();
    tick(json!({"stage": "copy", "version": version, "done": 0, "total": p.files.len(), "bytes": 0, "totalBytes": total_bytes}));
    let tmp = home.join(format!(".{version}.{}.tmp", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp); // 前に落ちた自分の書きかけ
    let mut place = || -> Result<(usize, u64), String> {
        let files = copy_payload(&p, &tmp, tick)?;
        tick(json!({"stage": "finish"}));
        let bytes: u64 = files.iter().filter_map(|f| f["size"].as_u64()).sum();
        let commit = read_json(&tmp.join("program").join("WaveLog.build.json")).map(|v| text(&v, "commit")).unwrap_or_default();
        let count = files.len();
        let man = json!({"version": version, "payload": PAYLOAD, "files": files, "bytes": bytes,
                         "placedAt": stamp(), "placedBy": uid, "source": source, "commit": commit});
        std::fs::write(tmp.join(MANIFEST), pretty(&man)).map_err(|e| e.to_string())?;
        atomic_io::replace(&tmp, &dest, BUDGET).map_err(|e| e.to_string())?;
        Ok((count, bytes))
    };
    match place() {
        Ok((files, bytes)) => json!({"ok": true, "version": version, "files": files, "bytes": bytes}),
        Err(e) => {
            let _ = std::fs::remove_dir_all(&tmp); // 残っても点で始まるので数えない（次に片付ける）
            let broken = e.starts_with("ZIP の中身");
            no(if broken { e } else { format!("置き場へ書けません（{}）: {e}", base.display()) })
        }
    }
}

// ---------------------------------------------------------------- 推奨の札

fn write_marks(base: &Path, marks: Map<String, Value>) -> Result<(), String> {
    put(&base.join(RECOMMEND), &pretty(&Value::Object(marks))).map_err(|e| format!("推奨の札を書けません（{}）: {e}", base.display()))
}

/// 版に推奨の更新の札を付ける／外す（§9.609）。**置いてある版だけ**。一言は [`NOTE_MAX`] 字で切り、改行は空白へ。
pub fn set_recommend(version: &str, on: bool, note: &str, uid: &str, base: &Path) -> Value {
    if placed(base, version).is_none() {
        return no(format!("版 {version} は置き場にありません。"));
    }
    let mut marks = recommendations(base);
    if on {
        let one: String = note.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(NOTE_MAX).collect();
        marks.insert(version.into(), json!({"note": one, "setAt": stamp(), "setBy": uid}));
    } else {
        marks.remove(version);
    }
    let mark = marks.get(version).cloned().unwrap_or(Value::Null);
    match write_marks(base, marks) {
        Ok(()) => json!({"ok": true, "version": version, "recommend": mark}),
        Err(why) => no(why),
    }
}

// ---------------------------------------------------------------- 配る版

/// 配る入口（置き場の直下の exe）を、その版の exe にする。→ 置けなかった理由。
/// 入口から起こされた exe はすぐその PC へ写して終わる（§9.554）ので、掴まれている時間は短い。
fn place_entry(version: &str, base: &Path) -> Option<String> {
    let src = base.join(VERSIONS).join(version).join("program").join(ENTRY_EXE);
    let dst = base.join(ENTRY_EXE);
    let same = || -> io::Result<bool> {
        Ok(dst.is_file() && std::fs::metadata(&dst)?.len() == std::fs::metadata(&src)?.len() && sha256(&dst)? == sha256(&src)?)
    };
    let done = same().and_then(|s| if s { Ok(()) } else { put_with(&dst, |tmp| std::fs::copy(&src, tmp).map(|_| ())) });
    done.err().map(|e| {
        format!(
            "配る入口（{}）を置き換えられませんでした: {e}。どこかの PC が入口を開いている最中かもしれません。もう一度「この版を配る」を押してください。",
            dst.display()
        )
    })
}

/// 新しい PC へ渡す最初の設定（`install.json`）を、この PC で効いている値 `vals` で書く。→ 書かなかった・書けなかった理由。
/// **この PC が共有のマスタの置き場を持たないときは書かない**（ほかの PC が控えた値を空で消さない）。
fn place_seed(vals: &Map<String, Value>, base: &Path) -> Option<String> {
    let dst = base.join(crate::paths::SEED_FILE);
    if !vals.contains_key("master_db_path") {
        return Some(if dst.is_file() {
            "この PC の config/local.json に master_db_path が無いので、新しい PC へ渡す設定は前の控えのままにしました".into()
        } else {
            "新しい PC へ共有のマスタの置き場を渡せません（この PC の config/local.json に master_db_path がありません）。\
             master_db_path を持つ PC で「この版を配る」を押してください"
                .into()
        });
    }
    put(&dst, &pretty(&Value::Object(vals.clone())))
        .err()
        .map(|e| format!("新しい PC へ渡す設定を書けませんでした（{}）: {e}", dst.display()))
}

/// 配る版を決める（前の版も控える）。**置いてある版だけ**選べる。あわせて配る入口と、新しい PC へ渡す設定 `seed` を置く（§9.559）。
/// この2つが置けなくても、配る版は決まっている（各 PC の更新は進む）——理由は `notes` で言う。
pub fn set_release(version: &str, uid: &str, seed: &Map<String, Value>, base: &Path) -> Value {
    if placed(base, version).is_none() {
        return no(format!("版 {version} は置き場にありません。先に ZIP から置いてください。"));
    }
    let previous = release(base).map(|r| text(&r, "version")).unwrap_or_default();
    let mut doc = json!({"version": version, "setAt": stamp(), "setBy": uid, "previous": previous});
    if let Err(e) = put(&base.join(RELEASE), &pretty(&doc)) {
        return no(format!("配る版を書けません（{}）: {e}", base.display()));
    }
    let notes: Vec<String> = [place_entry(version, base), place_seed(seed, base)].into_iter().flatten().collect();
    doc["ok"] = json!(true);
    doc["notes"] = json!(notes);
    doc
}

// ---------------------------------------------------------------- 版を消す

/// 置いてある版を置き場から消す（§9.584）。
///
/// **配っている版は消せない**——各 PC が起動のときに写しに来る版で、消すと全 PC の更新が止まる。
/// 消し方: 名前を `.<版>.<pid>.del` へ変える（ここで「置いてある版」から外れる）→ 配る版を読み直し、その間に別の PC が
/// この版を配る版にしていたら名前を戻して断る → 中身を消す（消し切れなければ次に開いたときに [`sweep_partial`] が片付ける）。
pub fn delete_version(version: &str, base: &Path) -> Value {
    delete_with(version, base, &|| release(base), &|p| std::fs::remove_dir_all(p))
}

fn delete_with(version: &str, base: &Path, rel: &dyn Fn() -> Option<Value>, wipe: &dyn Fn(&Path) -> io::Result<()>) -> Value {
    let Some(have) = placed(base, version) else {
        return no(format!("版 {version} は置き場にありません（もう消してあるかもしれません）。"));
    };
    let serving = || rel().is_some_and(|r| text(&r, "version") == version);
    if serving() {
        return no(format!("版 {version} はいま配っている版なので消せません。先に別の版を「この版を配る」で選んでください。"));
    }
    let src = base.join(VERSIONS).join(version);
    let mark = format!(".{version}.{}{DELETING}", std::process::id());
    let gone: PathBuf = base.join(VERSIONS).join(&mark);
    if let Err(e) = atomic_io::replace(&src, &gone, BUDGET) {
        return no(format!("版 {version} を消せません（{}）: {e}。どこかの PC が版のフォルダを開いているかもしれません。", src.display()));
    }
    if serving() {
        return no(match atomic_io::replace(&gone, &src, BUDGET) {
            Ok(_) => format!("版 {version} は消している間に別の PC で配る版に選ばれたので、消すのをやめました。"),
            Err(e) => format!(
                "版 {version} は消している間に配る版に選ばれましたが、元へ戻せません（{}）: {e}。置き場の {mark} を {version} へ名前を戻してください。",
                base.display()
            ),
        });
    }
    let mut notes = Vec::new();
    let mut marks = recommendations(base);
    if marks.remove(version).is_some() {
        notes.extend(write_marks(base, marks).err()); // 消した版の札は残さない（置き直したら付け直す）
    }
    if let Err(e) = wipe(&gone) {
        notes.push(format!("版は一覧から外しましたが、中身の一部を消し切れませんでした（{e}）。次にこの画面を開いたときに片付けます。"));
    }
    json!({"ok": true, "version": version, "files": have["files"], "bytes": have["bytes"], "notes": notes})
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(tag: &str) -> Tmp {
            let d = std::env::temp_dir().join(format!("wl-appupd-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Tmp(d)
        }
        fn put(&self, version: &str) {
            let r = publish_zip(&zip_of(version), "a.zip", "t", &self.0, &mut |_| {});
            assert_eq!(r["ok"], json!(true), "{r}");
        }
        fn dots(&self) -> Vec<String> {
            let names = std::fs::read_dir(self.0.join(VERSIONS)).unwrap().flatten().map(|d| d.file_name().to_string_lossy().to_string());
            names.filter(|n| n.starts_with('.')).collect()
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn zip_of(version: &str) -> Vec<u8> {
        let vf = format!("# x\nAPP_VERSION='{version}'\n");
        crate::xlsx::zip(&[
            ("W-main/backend/changelog_data.py", vf.into_bytes()),
            ("W-main/templates/index.html", b"<html></html>".to_vec()),
            ("W-main/program/WaveLog.exe", b"MZexe".to_vec()),
            ("W-main/db/master.sqlite3", b"DATA".to_vec()),
        ])
        .unwrap()
    }

    #[test]
    fn a_version_chosen_while_deleting_is_put_back() {
        let t = Tmp::new("race");
        t.put("9.20.0");
        let calls = std::cell::Cell::new(0);
        let rel = || {
            calls.set(calls.get() + 1);
            (calls.get() > 1).then(|| json!({"version": "9.20.0"})) // 1回目は配っていない・名前を変えた後に選ばれた
        };
        let r = delete_with("9.20.0", &t.0, &rel, &|p| std::fs::remove_dir_all(p));
        assert!(r["error"].as_str().unwrap().contains("配る版に選ばれた"), "{r}");
        assert!(t.0.join("versions/9.20.0/manifest.json").is_file() && t.dots().is_empty(), "中身を消さない");
    }

    #[test]
    fn a_version_that_cannot_be_wiped_is_off_the_list_and_swept_later() {
        let t = Tmp::new("stuck");
        t.put("9.20.0");
        let r = delete_with("9.20.0", &t.0, &|| None, &|_| Err(io::Error::other("使用中")));
        assert_eq!((r["ok"].clone(), r["notes"].as_array().unwrap().len()), (json!(true), 1), "{r}");
        assert!(versions(&t.0).is_empty() && t.dots().len() == 1);
        assert_eq!(sweep_partial(&t.0, STALE), 1, "いま作った物でも片付ける");
        assert!(t.dots().is_empty());
    }

    #[test]
    fn a_damaged_zip_is_refused_and_leaves_nothing() {
        let t = Tmp::new("damaged");
        let mut z = zip_of("9.1.0");
        // exe の中身を1バイトだけ壊す（名乗りの検査値と合わなくなる）
        let at = z.windows(11).position(|w| w == b"WaveLog.exe").unwrap() + 11 + 2;
        z[at] ^= 0x10;
        let r = publish_zip(&z, "a.zip", "t", &t.0, &mut |_| {});
        assert!(r["error"].as_str().unwrap().contains("ZIP の中身が壊れています"), "{r}");
        assert!(versions(&t.0).is_empty() && t.dots().is_empty());
    }
}
