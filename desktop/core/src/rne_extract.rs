//! RNE（Navigator の問い合わせ定義）1件を SQLite3 に取り出す側（前の `backend/rne_extract.py`・`rne_worker.py`・§9.810）。
//!
//! 流れ: Navigator で実行 → 中間の CSV → 字を読む → SQLite3 をこの端末の作業フォルダで完成させる → 公開先へ置き換える。
//! **抽出1件を1つのプロセスで行う**（[`worker_main`]）。Navigator のセッションはプロセスの中で1つで、呼び出しが返らない
//! まま止まることもあるので、働き手ごと終わらせられる形にしている。起こす側と周回は `rne.rs`。

use crate::navigator::{Navigator, Profile};
use crate::{atomic_io, pyish};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// 働き手として起こす印（`WaveLog.exe --rne-worker <頼む内容.json> <答え.json>`）。
pub const WORKER_ARG: &str = "--rne-worker";
/// 残す控えの世代。
const GENERATIONS: usize = 5;
/// 公開先が使われているあいだ待つ長さ。過ぎたら保留にして次の回で当てる。
const PUBLISH_BUDGET_SEC: f64 = 3.0;

// ---------------------------------------------------------------- 字を読む
/// CP932 → UTF-8（目印つきも）の順で、**全部読めた**物を採る。
fn decode(raw: &[u8]) -> Option<String> {
    let (s, _, bad) = encoding_rs::SHIFT_JIS.decode(raw);
    if !bad {
        return Some(s.into_owned());
    }
    std::str::from_utf8(raw.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(raw)).ok().map(str::to_string)
}

/// CSV を行と欄へ。二重引用符の中は改行も区切りも字のまま、`""` は1つの引用符。欄の途中の引用符は字として読む。
fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let (mut rows, mut row, mut cell) = (vec![], vec![], String::new());
    // quoted: 引用符の中 / started: この行に欄が始まっている（空の行は欄が0個）
    let (mut quoted, mut started, mut fresh) = (false, false, true);
    let mut it = text.chars().peekable();
    while let Some(ch) = it.next() {
        if quoted {
            if ch != '"' {
                cell.push(ch);
            } else if it.peek() == Some(&'"') {
                it.next();
                cell.push('"');
            } else {
                quoted = false;
            }
            continue;
        }
        match ch {
            '"' if fresh => (quoted, started, fresh) = (true, true, false),
            ',' => {
                row.push(std::mem::take(&mut cell));
                (started, fresh) = (true, true);
            }
            '\r' | '\n' => {
                if ch == '\r' && it.peek() == Some(&'\n') {
                    it.next();
                }
                if started {
                    row.push(std::mem::take(&mut cell));
                }
                rows.push(std::mem::take(&mut row));
                (started, fresh) = (false, true);
            }
            _ => {
                cell.push(ch);
                (started, fresh) = (true, false);
            }
        }
    }
    if started {
        row.push(cell);
        rows.push(row);
    }
    rows
}

/// 見出し。改行は取り、空は `ColumnN`、同じ名前は `_2`・`_3` を付ける。
fn unique_headers(row: &[String]) -> Vec<String> {
    let mut used: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    row.iter()
        .enumerate()
        .map(|(i, x)| {
            let flat = x.replace(['\r', '\n'], "");
            let name = Some(pyish::py_strip(&flat)).filter(|n| !n.is_empty()).map_or_else(|| format!("Column{}", i + 1), str::to_string);
            let n = used.entry(name.clone()).or_insert(0);
            *n += 1;
            if *n == 1 {
                name
            } else {
                format!("{name}_{n}")
            }
        })
        .collect()
}

/// 中間の CSV（見出し, 本文）。短い行は空で埋め、長い行は見出しの数で切る。
pub fn parse_csv(raw: &[u8]) -> Result<(Vec<String>, Vec<Vec<String>>), String> {
    let text = decode(raw).ok_or("中間CSVの文字コードを判定できません")?;
    let mut rows = csv_rows(&text).into_iter();
    let head = unique_headers(&rows.next().ok_or("中間CSVにデータがありません")?);
    let body = rows
        .map(|mut r| {
            r.resize(head.len(), String::new());
            r
        })
        .collect();
    Ok((head, body))
}

// ---------------------------------------------------------------- symnavim.conf
/// 節（名前と、小文字の鍵 → 値）。`[DEFAULT]` は全部の節の既定値になる。
type Section = (String, Vec<(String, String)>);
/// 読んでいる途中の1つの鍵（値は続きの行ごと）。
type Parts = (String, Vec<String>);

/// INI を節の並びへ。字下げした行は前の値の続き、`#`・`;` で始まる行は覚え書き。同じ節・同じ鍵の2つ目と、読めない行は断る。
fn parse_ini(text: &str) -> Result<Vec<Section>, String> {
    let flat = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut sections: Vec<(String, Vec<Parts>)> = vec![];
    let mut defaults: Vec<Parts> = vec![];
    // cur: いまの節（None＝まだ無い・Some(None)＝[DEFAULT]）/ open: 値の続きを受けられるか
    let (mut cur, mut open, mut indent): (Option<Option<usize>>, bool, usize) = (None, false, 0);
    for (n, line) in flat.split('\n').enumerate() {
        let v = pyish::py_strip(line);
        if v.starts_with(['#', ';']) {
            continue;
        }
        let keys = match cur {
            Some(Some(i)) => Some(&mut sections[i].1),
            Some(None) => Some(&mut defaults),
            None => None,
        };
        if v.is_empty() {
            if let Some((_, parts)) = keys.filter(|_| open).and_then(|k| k.last_mut()) {
                parts.push(String::new());
            }
            continue;
        }
        let at = line.chars().take_while(|c| pyish::py_strip(&c.to_string()).is_empty()).count();
        if open && at > indent {
            if let Some((_, parts)) = keys.and_then(|k| k.last_mut()) {
                parts.push(v.to_string());
            }
            continue;
        }
        indent = at;
        if let Some(end) = v.strip_prefix('[').and_then(|r| r.rfind(']')).filter(|e| *e > 0) {
            let name = &v[1..=end];
            open = false;
            if name == "DEFAULT" {
                cur = Some(None);
            } else if sections.iter().any(|(s, _)| s == name) {
                return Err(format!("symnavim.conf: 節 [{name}] が2つあります"));
            } else {
                sections.push((name.to_string(), vec![]));
                cur = Some(Some(sections.len() - 1));
            }
            continue;
        }
        let keys = keys.ok_or_else(|| format!("symnavim.conf: {}行目が節（[…]）の前にあります", n + 1))?;
        let bad = || format!("symnavim.conf: {}行目を読めません", n + 1);
        let cut = v.find(['=', ':']).ok_or_else(bad)?;
        let key = pyish::py_strip(&v[..cut]).to_lowercase();
        if key.is_empty() {
            return Err(bad());
        }
        if keys.iter().any(|(k, _)| *k == key) {
            return Err(format!("symnavim.conf: {}行目の {key} が2つあります", n + 1));
        }
        keys.push((key, vec![pyish::py_strip(&v[cut + 1..]).to_string()]));
        open = true;
    }
    let text_of = |x: &[Parts]| x.iter().map(|(k, p)| (k.clone(), pyish::py_strip(&p.join("\n")).to_string())).collect::<Vec<_>>();
    let base = text_of(&defaults);
    Ok(sections
        .into_iter()
        .map(|(name, own)| {
            let own = text_of(&own);
            let rest = base.iter().filter(|(k, _)| !own.iter().any(|(o, _)| o == k)).cloned();
            (name, rest.chain(own.iter().cloned()).collect())
        })
        .collect())
}

fn read_conf(path: &Path) -> Result<Vec<Section>, String> {
    let miss = || format!("symnavim.confを読み取れません: {}", path.display());
    let s = parse_ini(&std::fs::read(path).ok().and_then(|b| decode(&b)).ok_or_else(miss)?)?;
    if s.is_empty() {
        return Err(miss());
    }
    Ok(s)
}

fn value<'a>(s: &'a Section, keys: &[&str]) -> &'a str {
    keys.iter().find_map(|k| s.1.iter().find(|(n, _)| n == k)).map_or("", |(_, v)| v.as_str())
}

/// Navigator の接続（ID・パスワード・サーバー）。`[Default]` → `[Connect_…]` → 最初の節、の順に探す。
fn creds(all: &[Section]) -> Result<[String; 3], String> {
    let s = all
        .iter()
        .find(|s| s.0 == "Default")
        .or_else(|| all.iter().find(|s| s.0.to_lowercase().starts_with("connect_")))
        .or(all.first())
        .ok_or("symnavim.confに節がありません")?;
    let a = ["symnaviuserid", "symnavipasswd", "symnaviserver"].map(|k| value(s, &[k]).to_string());
    if a.iter().any(String::is_empty) {
        return Err(format!("[{}]にSymNaviUSERID、SymNaviPASSWD、SymNaviServerが必要です", s.0));
    }
    Ok(a)
}

/// 追加のデータソース（`[ApiOracle]` など）。`enabled=no` は外す。
fn profiles(all: &[Section]) -> Vec<Profile> {
    all.iter()
        .filter_map(|s| {
            let name: String = s.0.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
            let kind = match name.as_str() {
                "apioracle" => "oracle",
                "apisqlserver" => "sqlserver",
                "apirda" => "rda",
                "apipostgres" => "postgres",
                "apiresource" => "resource",
                "apiresourcenoauth" => "noauth",
                _ => return None,
            };
            if ["0", "no", "false", "off"].contains(&value(s, &["enabled"]).to_lowercase().as_str()) {
                return None;
            }
            let v = |k: &[&str]| value(s, k).to_string();
            Some(Profile {
                section: s.0.clone(),
                kind,
                user: v(&["user", "userid"]),
                password: v(&["password", "passwd"]),
                server: v(&["server"]),
                option: v(&["option", "opt"]),
                resource: v(&["resource", "resourcename"]),
                resource_kind: v(&["resource_kind", "resourcekind"]),
            })
        })
        .collect()
}

/// `symnavim.conf` の読み方の答え（試験表が見る形）。
pub fn conf_doc(raw: &[u8]) -> Result<Value, String> {
    let all = decode(raw).ok_or_else(|| "読めません".to_string()).and_then(|t| parse_ini(&t))?;
    let list: Vec<Value> = profiles(&all)
        .iter()
        .map(|p| {
            json!({"section": p.section, "kind": p.kind, "user": p.user, "password": p.password, "server": p.server,
                   "option": p.option, "resource": p.resource, "resource_kind": if p.resource_kind.is_empty() { "0" } else { &p.resource_kind }})
        })
        .collect();
    Ok(json!({"creds": creds(&all).map_or(Value::Null, |a| json!(a)), "profiles": list}))
}

// ---------------------------------------------------------------- SQLite3 にする・公開する
fn q(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// 列は全部 TEXT（一覧は字として比べる）。書いたあと、壊れていないことと件数を確かめる。
fn write_sqlite(dst: &Path, table: &str, head: &[String], body: &[Vec<String>], rne: &str) -> Result<(), String> {
    let run = || -> rusqlite::Result<bool> {
        let mut c = rusqlite::Connection::open(dst)?;
        c.execute_batch("PRAGMA synchronous=FULL")?;
        let tx = c.transaction()?;
        let cols: Vec<String> = head.iter().map(|h| format!("{} TEXT", q(h))).collect();
        tx.execute_batch(&format!(
            "CREATE TABLE {} ({}); CREATE TABLE _更新情報 (項目 TEXT PRIMARY KEY, 値 TEXT)",
            q(table),
            cols.join(", ")
        ))?;
        {
            let mut st = tx.prepare(&format!("INSERT INTO {} VALUES ({})", q(table), vec!["?"; head.len()].join(",")))?;
            for r in body {
                st.execute(rusqlite::params_from_iter(r))?;
            }
            let mut st = tx.prepare("INSERT INTO _更新情報 VALUES (?,?)")?;
            for (k, v) in [("作成日時", now("%Y-%m-%dT%H:%M:%S")), ("RNE", rne.to_string()), ("件数", body.len().to_string())] {
                st.execute([k, &v])?;
            }
        }
        tx.commit()?;
        let word: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        let n: i64 = c.query_row(&format!("SELECT COUNT(*) FROM {}", q(table)), [], |r| r.get(0))?;
        Ok(word == "ok" && usize::try_from(n) == Ok(body.len()))
    };
    let _ = std::fs::remove_file(dst);
    match run() {
        Ok(true) => Ok(()),
        Ok(false) => Err("SQLite整合性検査に失敗しました".into()),
        Err(e) => Err(e.to_string()),
    }
}

fn now(form: &str) -> String {
    chrono::Local::now().format(form).to_string()
}

/// 名前の（頭, 拡張子）。
fn split_name(p: &Path) -> (String, String) {
    let s = |x: Option<&std::ffi::OsStr>| x.map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    (s(p.file_stem()), p.extension().map(|_| format!(".{}", s(p.extension()))).unwrap_or_default())
}

/// `dir` の中の「頭…拡張子」のファイル（**名前の新しい順**——名前に日時が入っている）。
fn stamped(dir: &Path, head: &str, ext: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with(head) && n.ends_with(ext)))
        .map(|e| e.path())
        .collect();
    v.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
    v
}

/// 今の公開先を控える（最新の [`GENERATIONS`] 世代だけ残す）。控えられなくても公開は止めない。
fn keep_backup(dst: &Path, backup: &Path) {
    if !dst.exists() {
        return;
    }
    let (stem, ext) = split_name(dst);
    let dir = backup.join(&stem);
    let copy = std::fs::create_dir_all(&dir).and_then(|()| std::fs::copy(dst, dir.join(format!("{stem}_{}{ext}", now("%Y%m%d_%H%M%S")))));
    if let Err(e) = copy {
        eprintln!("前の抽出を控えられません（公開は続けます）: {e}");
    }
    for old in stamped(&dir, &format!("{stem}_"), &ext).iter().skip(GENERATIONS) {
        let _ = std::fs::remove_file(old); // 後始末。残っても次の回でまた数える
    }
}

/// できあがった `src` を公開先 `dst` と置き換える。真＝公開した。
/// 公開先が使われていて待っても空かなければ、`dst.pending_日時` に置いて偽（次の抽出の始めに [`apply_pending`] が当てる）。
fn publish(src: &Path, dst: &Path, backup: &Path) -> Result<bool, String> {
    let why = |e: std::io::Error| format!("{}へ公開できません: {e}", dst.display());
    let dir = dst.parent().ok_or("公開先のフォルダが分かりません")?;
    std::fs::create_dir_all(dir).map_err(why)?;
    let name = dst.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let incoming = dir.join(format!(".{name}.{}.incoming", std::process::id()));
    let done = (|| -> std::io::Result<bool> {
        std::fs::copy(src, &incoming)?;
        let size = |p: &Path| std::fs::metadata(p).map(|m| m.len());
        if size(&incoming)? != size(src)? {
            return Err(std::io::Error::other("コピーの大きさが元と違います"));
        }
        keep_backup(dst, backup);
        match atomic_io::replace(&incoming, dst, PUBLISH_BUDGET_SEC) {
            Ok(_) => Ok(true),
            Err(e) if atomic_io::is_transient(&e) => {
                let (stem, ext) = split_name(dst);
                std::fs::rename(&incoming, dir.join(format!("{stem}.pending_{}{ext}", now("%Y%m%d_%H%M%S")))).map(|()| false)
            }
            Err(e) => Err(e),
        }
    })();
    let _ = std::fs::remove_file(&incoming); // 途中で終わったときの残り（ふつうはもう無い）
    done.map_err(why)
}

/// 前の回に保留した物の、いちばん新しい1つを当てる。まだ使われていれば次の回へ。
fn apply_pending(dst: &Path, backup: &Path) -> Result<(), String> {
    let (stem, ext) = split_name(dst);
    let pending = stamped(dst.parent().unwrap_or(Path::new(".")), &format!("{stem}.pending_"), &ext);
    let Some(newest) = pending.first() else { return Ok(()) };
    keep_backup(dst, backup);
    match atomic_io::replace(newest, dst, atomic_io::DEFAULT_BUDGET_SEC) {
        Ok(_) => {
            for old in &pending[1..] {
                let _ = std::fs::remove_file(old); // 後始末。残っても次の回でまた数える
            }
            Ok(())
        }
        Err(e) if atomic_io::is_transient(&e) || e.kind() == std::io::ErrorKind::PermissionDenied => Ok(()),
        Err(e) => Err(format!("保留した抽出を当てられません: {e}")),
    }
}

// ---------------------------------------------------------------- 1件の抽出
/// 頼む内容（起こす側 `rne.rs` が作る）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Order {
    pub name: String,
    /// 定義（RNE）のファイル
    pub rne: PathBuf,
    /// マスタに書いてある定義の名前（`_更新情報` に残す）
    pub rne_name: String,
    pub table: String,
    pub output: PathBuf,
    pub conf: PathBuf,
    pub backup: PathBuf,
    /// アプリの根（`config/rne_extract/NAVIAP` の DLL を探す）
    pub base: PathBuf,
    pub work: PathBuf,
    pub timeout_sec: u64,
}

/// 本当の場所の、ふつうの書き方（`\\?\` を付けない。Navigator はこの形を読めない）。
fn plain(p: &Path) -> std::io::Result<PathBuf> {
    let real = std::fs::canonicalize(p)?;
    let s = real.to_string_lossy();
    Ok(match (s.strip_prefix(r"\\?\UNC\"), s.strip_prefix(r"\\?\")) {
        (Some(rest), _) => PathBuf::from(format!(r"\\{rest}")),
        (None, Some(rest)) => PathBuf::from(rest),
        _ => real,
    })
}

/// 1件を取り出して公開する。答えは（行数, 列数, 公開したか）。
pub fn extract(o: &Order) -> Result<(usize, usize, bool), String> {
    let rne = plain(&o.rne).ok().filter(|p| p.is_file()).ok_or_else(|| format!("RNEがありません: {}", o.rne.display()))?;
    std::fs::create_dir_all(&o.work).map_err(|e| format!("作業フォルダを作れません: {e}"))?;
    apply_pending(&o.output, &o.backup)?;
    let conf = read_conf(&o.conf)?;
    let [user, password, server] = creds(&conf)?;
    let mut more = profiles(&conf);
    if !more.iter().any(|p| p.kind == "oracle") {
        // Oracle の設定が無ければ、Navigator の ID とパスワードを1回だけ使う（元の運用で要った道）
        more.insert(
            0,
            Profile {
                section: "NavigatorCredentialFallback".into(),
                kind: "oracle",
                user: user.clone(),
                password: password.clone(),
                ..Profile::default()
            },
        );
    }
    let csv = o.work.join(format!("{}.csv", o.name));
    let (rows, cols) = {
        let mut navi = Navigator::load(&o.base)?;
        navi.open_session(&user, &password, &server)?;
        for p in &more {
            navi.connect(p)?;
        }
        // 定義の中の関連ファイルは作業フォルダから引かれるので、開くあいだだけ定義のフォルダへ移る
        let home = std::env::current_dir().map_err(|e| e.to_string())?;
        std::env::set_current_dir(rne.parent().unwrap_or(&home)).map_err(|e| e.to_string())?;
        let opened = navi.open_catalog(&rne);
        std::env::set_current_dir(&home).map_err(|e| e.to_string())?;
        opened?;
        navi.execute()?;
        let size = navi.dimensions()?;
        navi.save_csv(&csv)?;
        size
    };
    let raw =
        std::fs::read(&csv).ok().filter(|b| !b.is_empty()).ok_or_else(|| format!("中間CSVが作成されませんでした: {}", csv.display()))?;
    let (head, body) = parse_csv(&raw)?;
    if (body.len(), head.len()) != (rows, cols) {
        return Err(format!("抽出件数検査に失敗 expected={rows}x{cols} actual={}x{}", body.len(), head.len()));
    }
    let made = o.work.join(format!("{}.sqlite3", o.name));
    write_sqlite(&made, &o.table, &head, &body, &o.rne_name)?;
    Ok((rows, cols, publish(&made, &o.output, &o.backup)?))
}

// ---------------------------------------------------------------- 働き手（別のプロセス）
fn answer(path: &Path, doc: &Value) {
    let tmp = path.with_extension("tmp");
    let _ = std::fs::write(&tmp, doc.to_string()).and_then(|()| std::fs::rename(&tmp, path));
    // 書けなければ起こした側が「答えが無い」と言う
}

/// 働き手として起こされていれば仕事をして終わりの番号を返す。そうでなければ None（ふつうの起動を続ける）。
/// **窓や入口の用意より先に呼ぶこと**（1つだけ起動・起動画面に触れない）。
pub fn worker_main() -> Option<i32> {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let [flag, order, result] = args.as_slice() else { return None };
    if flag != WORKER_ARG {
        return None;
    }
    Some(worker(Path::new(order), Path::new(result)))
}

fn worker(order: &Path, result: &Path) -> i32 {
    let o: Order = match std::fs::read(order).map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
    {
        Ok(o) => o,
        Err(e) => {
            answer(result, &json!({"ok": false, "error": format!("頼まれた内容を読めません: {e}")}));
            return 2;
        }
    };
    // Navigator の呼び出しが返らないときの備え。起こした側が先に終わっていても、この働き手だけが残り続けない
    let (late, limit) = (result.to_path_buf(), Duration::from_secs(o.timeout_sec));
    std::thread::spawn(move || {
        std::thread::sleep(limit);
        answer(&late, &json!({"ok": false, "error": "時間切れで終わらせました（Navigator API の呼び出しが応答しませんでした）"}));
        std::process::exit(3);
    });
    let started = Instant::now();
    let done = extract(&o);
    let elapsed = started.elapsed().as_secs_f64();
    let _ = std::fs::remove_dir_all(&o.work); // 起こした側も片付ける
    let (doc, code) = match done {
        Ok((rows, cols, published)) => (json!({"ok": true, "rows": rows, "columns": cols, "elapsed": elapsed, "published": published}), 0),
        Err(e) => (json!({"ok": false, "elapsed": elapsed, "error": e}), 2),
    };
    answer(result, &doc);
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_target_becomes_pending_and_is_applied_next_time() {
        let d = std::env::temp_dir().join(format!("wl-rnepub-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (src, dst, bak) = (d.join("new.sqlite3"), d.join("db").join("x.sqlite3"), d.join("bak"));
        std::fs::write(&src, "one").unwrap();
        assert_eq!(publish(&src, &dst, &bak), Ok(true));
        assert!(!bak.exists(), "最初は控える物が無い");
        std::fs::write(&src, "two").unwrap();
        assert_eq!(publish(&src, &dst, &bak), Ok(true));
        assert_eq!(
            std::fs::read_to_string(stamped(&bak.join("x"), "x_", ".sqlite3").first().unwrap()).unwrap(),
            "one",
            "置き換える前の物を控える"
        );
        // 保留が2つあれば新しいほうを当て、古いほうは片付ける
        std::fs::write(d.join("db").join("x.pending_20260101_000000.sqlite3"), "old").unwrap();
        std::fs::write(d.join("db").join("x.pending_20260102_000000.sqlite3"), "newer").unwrap();
        apply_pending(&dst, &bak).unwrap();
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "newer");
        assert!(stamped(dst.parent().unwrap(), "x.pending_", ".sqlite3").is_empty());
        assert_eq!(std::fs::read_dir(dst.parent().unwrap()).unwrap().count(), 1, "作りかけを残さない");
        // 控えは5世代まで
        for i in 0..8 {
            std::fs::write(bak.join("x").join(format!("x_2025010{i}_000000.sqlite3")), "b").unwrap();
        }
        keep_backup(&dst, &bak);
        assert_eq!(stamped(&bak.join("x"), "x_", ".sqlite3").len(), GENERATIONS);
        let _ = std::fs::remove_dir_all(&d);
    }
}
