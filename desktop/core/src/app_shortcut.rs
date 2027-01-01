//! デスクトップの起動アイコン（ショートカット）を作る・在るかを答える（§9.410〜§9.627・Rust へ移したのは §9.801）。
//!
//! **判定はここの1箇所**——画面は答えをそのまま出す。`.lnk` を実際に作る・読むのは [`crate::lnk`]。
//!
//!   * 行き先は毎日の入口1本＝この PC の決まった場所の exe（`%LOCALAPPDATA%\WaveLog\desktop\WaveLog.exe`・§9.554）。
//!     引数で「どの program フォルダを使うか」を持つ（試しのフォルダと本番を並べても混ざらない）
//!   * 「作成済みか」は名前ではなく**行き先**で見る（§9.568）——名前を変えても・みんなのデスクトップに在っても見つかる
//!   * 前の行き先（`Start.vbs`・§9.405〜§9.553）へ作った物も自分の物と見て、窓の起動のときに入口へ付け替える
//!   * 決めた名前と絵・断った印は**この PC の控え**（`runtime` の `shortcut.json`・`shortcut_declined.json`）に持つ
//!     ——デスクトップはその PC の物なので、共有のマスタへ置かない（§9.568）

use crate::lnk::{Links, Make, Shell};
use crate::master_http::{body_of, denied, known_only};
use crate::mirror_state::Level;
use crate::{app_icon, paths, Ask, Reply};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// 既定の名前＝アプリの名前（§9.627）。
pub const DEFAULT_NAME: &str = "WaveLog";
/// 前の既定の名前（§9.410〜§9.626）。名前を決めずに作った控えはこの名前で残っているので、**決めた名前とは読まない**。
const LEGACY_DEFAULT_NAME: &str = "測定伝送システム";
/// 前の行き先。自分が作った物の見分けと、付け替えにだけ使う。
const LEGACY_TARGET: &str = "Start.vbs";
/// 入口へ program フォルダを渡す引数（窓の `locate.rs` も同じ物を読む）。
pub const PROGRAM_ARG: &str = "--program";
/// 指定できるアイコンの種類。`.exe`／`.dll` は中の最初の絵を使う。
const ICON_SUFFIXES: [&str; 3] = [".ico", ".exe", ".dll"];
const DESCRIPTION: &str = "WaveLog（測定伝送システム）を起動します";
const SAVED_FILE: &str = "shortcut.json";
const DECLINED_FILE: &str = "shortcut_declined.json";
const ICON_FILE: &str = "wavelog.ico";
/// 絵の作りを変えたら上げる（上げないと、この PC に置いてある古い絵が残る）。
const ICON_VERSION: &str = "2";

/// 窓が名乗る入口。**決まっている＝窓の中で動いている**（開発と網の HTTP の入口では空のまま）。
static ENTRY: OnceLock<PathBuf> = OnceLock::new();

/// 窓が起動のはじめに名乗る（`launch::entry_path()`）。
pub fn set_entry(path: PathBuf) {
    let _ = ENTRY.set(path);
}

/// 窓（デスクトップ版）の中で動いているか。
pub(crate) fn in_window() -> bool {
    ENTRY.get().is_some()
}

/// 判断に要る物。本物は [`Desk::live`]、網は一時のフォルダで作る。
pub struct Desk<'a> {
    /// アプリのフォルダ（`program` の親）。
    pub root: PathBuf,
    /// 行き先＝入口。
    pub entry: PathBuf,
    /// その人のデスクトップと、みんなのデスクトップ。
    pub desktop: PathBuf,
    pub public: PathBuf,
    /// この PC の控えの置き場。1つ目へ書き、読むのは順に最初に在った物（2つ目からは Store 版 Python の専用の写し）。
    pub runtime: Vec<PathBuf>,
    /// 窓の中で、人が見ている（自己診断の窓は人が居ないので聞かない）。
    pub asks: bool,
    /// 作れない理由（空＝作れる）。
    pub why: String,
    /// この PC の控えが無いときに読む、前の置き場（パス設定マスタ・§9.568 より前）。
    pub before: &'a dyn Fn(&str) -> String,
    pub links: &'a dyn Links,
}

fn quiet(what: &str, why: impl std::fmt::Display) {
    crate::mirror_service::app_log(Level::Info, &format!("{what}: {why}"));
}

// ---------------------------------------------------------------- 字で決まること

/// ファイル名にできない字を落とす。空になったら既定へ戻す。
pub fn safe_name(raw: &str) -> String {
    let name: String = raw.trim().chars().filter(|c| !r#"\/:*?"<>|"#.contains(*c)).collect();
    let name = name.trim().trim_end_matches('.');
    if name.is_empty() { DEFAULT_NAME } else { name }.to_string()
}

/// 名前を変えて作り直すとき、**片付ける前の名前**（変えていない・前の名前が無いなら空）。
pub fn rename_from(prev: &str, name: &str) -> String {
    if prev.trim().is_empty() || safe_name(prev) == safe_name(name) {
        return String::new();
    }
    safe_name(prev)
}

/// 利用者が**決めた**名前か（前の既定の名前と、その「（2）」…は決めていないものとして空にする・§9.627）。
fn chosen(name: &str) -> &str {
    let rest = name.strip_prefix(LEGACY_DEFAULT_NAME);
    let numbered = |r: &str| {
        r.strip_prefix('（').and_then(|r| r.strip_suffix('）')).is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    };
    if rest.is_some_and(|r| r.is_empty() || numbered(r)) {
        ""
    } else {
        name
    }
}

/// 実際の場所の字。Windows の短い名前（`RUNNER~1`）も長い名前へ直り（§9.552）、大文字小文字と区切りもそろえる。
/// 無いファイルは、在る親までを直して残りをつなぐ。
fn real(path: &str) -> String {
    let p = Path::new(path);
    let at = p.ancestors().find_map(|a| {
        let base = std::fs::canonicalize(a).ok()?;
        Some(p.strip_prefix(a).ok().filter(|r| !r.as_os_str().is_empty()).map_or(base.clone(), |r| base.join(r)))
    });
    let text = at.unwrap_or_else(|| p.to_path_buf()).to_string_lossy().into_owned();
    if !cfg!(windows) {
        return text;
    }
    let text = text.replace('/', "\\");
    let text = text.strip_prefix(r"\\?\UNC\").map(|r| format!(r"\\{r}")).unwrap_or(text);
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_lowercase()
}

/// 同じ場所を指しているか（空は、どことも同じでない——読めなかった物を消さない）。
pub fn same_path(a: &str, b: &str) -> bool {
    !a.is_empty() && !b.is_empty() && real(a) == real(b)
}

fn text_of(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn stamp(t: std::time::SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d %H:%M").to_string()
}

/// 使う絵。
struct Icon {
    /// 絵のファイル（空＝絵なし）。
    file: String,
    /// 中の何番目の絵かまで書く形（`.exe`／`.dll`）。
    inside: bool,
    source: &'static str,
}

impl Icon {
    fn spec(&self) -> String {
        if self.inside {
            format!("{},0", self.file)
        } else {
            self.file.clone()
        }
    }
}

/// 既定の絵を用意する。**作り直すのは作りを変えたときだけ**。作れなければ `None`（絵なしで作る。作れないよりまし）。
pub fn default_icon(dir: &Path) -> Option<PathBuf> {
    let (at, mark) = (dir.join(ICON_FILE), dir.join(ICON_FILE).with_extension("ver"));
    if at.is_file() && std::fs::read_to_string(&mark).is_ok_and(|v| v.trim() == ICON_VERSION) {
        return Some(at);
    }
    let made =
        std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&at, app_icon::ico())).and_then(|()| std::fs::write(&mark, ICON_VERSION));
    made.map_err(|e| quiet("アイコンを作れない（既定の絵なしでショートカットを作る）", e)).ok().map(|()| at)
}

impl Desk<'_> {
    fn legacy(&self) -> String {
        text_of(&self.root.join(LEGACY_TARGET))
    }

    fn link_path(&self, name: &str) -> PathBuf {
        self.desktop.join(format!("{}.lnk", safe_name(name)))
    }

    /// その `.lnk` の行き先。読めなければ空（別物として扱う）。
    fn target_of(&self, link: &Path) -> String {
        match self.links.read(&text_of(link)) {
            Ok(t) => t.trim().to_string(),
            Err(e) => {
                quiet("ショートカットの行き先を読めない（別物として扱う）", e);
                String::new()
            }
        }
    }

    fn ours(&self, target: &str) -> bool {
        same_path(target, &text_of(&self.entry)) || same_path(target, &self.legacy())
    }

    /// **このアプリの起動アイコンが、いまデスクトップに在るか**。名前では探さず、行き先が入口の物を探す（§9.568）。
    fn find_ours(&self) -> Option<PathBuf> {
        [&self.desktop, &self.public].into_iter().find_map(|dir| {
            let mut links: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).collect();
            links.retain(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")));
            links.sort();
            links.into_iter().find(|p| self.ours(&self.links.read(&text_of(p)).unwrap_or_default()))
        })
    }

    /// 名前を決めずに作るときの名前。既定の名前が**ほかの物**に使われていれば「（2）」…と空いている名前にする。
    fn free_name(&self) -> String {
        let free = |n: &String| {
            let link = self.link_path(n);
            !link.exists() || self.ours(&self.target_of(&link))
        };
        let names = std::iter::once(DEFAULT_NAME.to_string()).chain((2..50).map(|n| format!("{DEFAULT_NAME}（{n}）")));
        names.into_iter().find(free).unwrap_or_else(|| DEFAULT_NAME.into())
    }

    // ------------------------------------------------------------ この PC の控え
    fn kept(&self, file: &str) -> Option<Value> {
        let v = self.runtime.iter().find_map(|d| std::fs::read(d.join(file)).ok())?;
        serde_json::from_slice(&v).ok().filter(Value::is_object)
    }

    fn keep(&self, file: &str, v: &Value) -> std::io::Result<()> {
        let dir = self.runtime.first().ok_or_else(|| std::io::Error::other("控えの置き場がありません"))?;
        std::fs::create_dir_all(dir)?;
        crate::atomic_io::put(&dir.join(file), v.to_string())
    }

    /// 残してある値（`shortcut_name`・`shortcut_icon`）。
    fn saved(&self, key: &str) -> String {
        match self.kept(SAVED_FILE) {
            Some(v) => v[key].as_str().unwrap_or("").trim().to_string(),
            None => (self.before)(key).trim().to_string(),
        }
    }

    /// 「作りますか」を断った印を残す（次からは聞かない・作るときはヘッダーの「表示」から）。
    pub fn decline(&self) -> bool {
        let done = self.keep(DECLINED_FILE, &json!({"at": stamp(std::time::SystemTime::now())}));
        done.map_err(|e| quiet("断った控えを書けない（次の起動でもう一度聞く）", e)).is_ok()
    }

    // ------------------------------------------------------------ 答える・作る
    /// いまの状態。`offer` は起動したあと画面が「作りますか」と聞くか（§9.559）: 窓の中・作れる・行き先が入口の物が無い・
    /// 断っていない、のすべてが真のときだけ。
    pub fn status(&self, name: &str) -> Value {
        let ok = self.why.is_empty();
        let saved_name = self.saved("shortcut_name");
        let chosen = chosen(&saved_name);
        let mut name = safe_name(if name.trim().is_empty() { chosen } else { name });
        let mut link = self.link_path(&name);
        let mut exists = link.exists();
        let mut target = if exists { self.target_of(&link) } else { String::new() };
        let mut mine = exists && self.ours(&target);
        if let Some(found) = (ok && !mine).then(|| self.find_ours()).flatten() {
            name = found.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or(name);
            target = self.target_of(&found);
            (link, exists, mine) = (found, true, true);
        }
        let updated = exists.then(|| std::fs::metadata(&link).and_then(|m| m.modified()).ok()).flatten().map(stamp);
        let create_at = if ok && !mine { self.link_path(&self.free_name()) } else { link.clone() };
        json!({
            "ok": true, "supported": ok, "why": self.why,
            "name": name, "defaultName": DEFAULT_NAME,
            "icon": self.saved("shortcut_icon"),
            // **決めた名前そのもの**（§9.445）。`name` は「空なら既定へ倒した結果」なので、欄にはこちらを出す
            "savedName": chosen,
            "desktop": if ok { text_of(&self.desktop) } else { String::new() },
            "link": text_of(&link), "target": text_of(&self.entry), "exists": exists,
            // 同じ名前の物が自分の物か（画面は「作り直す」と「上書きする」をこれで言い分ける・§9.446）
            "linkTarget": target, "mine": mine,
            // 前の行き先のままか（窓の起動のときに付け替わる）
            "legacy": exists && same_path(&target, &self.legacy()),
            "updatedAt": updated.unwrap_or_default(), "iconSuffixes": ICON_SUFFIXES,
            // 名前を決めずに作るときの作る先
            "createAt": text_of(&create_at),
            "offer": ok && self.asks && !mine && self.kept(DECLINED_FILE).is_none(),
        })
    }

    /// 使う絵を決める。**指定が読めないときは黙って既定へ落とさない**（§9.231）。
    fn icon_of(&self, raw: &str) -> Result<Icon, String> {
        let raw = raw.trim();
        if raw.is_empty() {
            let made = self.runtime.first().and_then(|d| default_icon(d));
            return Ok(match made {
                Some(p) => Icon { file: text_of(&p), inside: false, source: "既定" },
                None => Icon { file: String::new(), inside: false, source: "" },
            });
        }
        let file = paths::expand_path(raw, &paths::std_env);
        let ext = Path::new(&file).extension().map(|x| format!(".{}", x.to_string_lossy()));
        if !ext.as_ref().is_some_and(|x| ICON_SUFFIXES.contains(&x.to_lowercase().as_str())) {
            let got = ext.as_deref().unwrap_or("拡張子なし");
            return Err(format!("アイコンに使えるのは {} です（指定: {got}）", ICON_SUFFIXES.join("／")));
        }
        if !Path::new(&file).exists() {
            return Err(format!("指定されたアイコンが見つかりません: {file}"));
        }
        let inside = !ext.is_some_and(|x| x.eq_ignore_ascii_case(".ico"));
        Ok(Icon { file, inside, source: "指定" })
    }

    /// デスクトップへ作る。渡された名前と絵をそのまま使う（保存値へ落とすと「アプリのマーク」を選んだのに前の絵で作られる）。
    ///
    /// 在るとき（§9.446）: 自分が作った物はそのまま上書き／別の物は `overwrite` が真のときだけ（既定は断り `needConfirm` を返す）／
    /// 名前を変えたときは、前に作ったほうを片付ける（自分が作った物だけ）。
    pub fn create(&self, name: &str, icon: &str, uid: &str, overwrite: bool) -> Value {
        let no = |e: String| json!({"ok": false, "error": e});
        if !self.why.is_empty() {
            return no(self.why.clone());
        }
        let pic = match self.icon_of(icon) {
            Ok(i) => i,
            Err(e) => return no(e),
        };
        let name = if name.trim().is_empty() { self.free_name() } else { name.to_string() };
        let link = self.link_path(&name);
        if link.exists() && !overwrite {
            let there = self.target_of(&link);
            if !self.ours(&there) {
                let why = format!("同じ名前の別のショートカットがあります: {}", link.display());
                return json!({"ok": false, "needConfirm": true, "link": text_of(&link), "linkTarget": there, "error": why});
            }
        }
        if let Err(e) = std::fs::create_dir_all(&self.desktop) {
            quiet("デスクトップのフォルダを用意できない", e);
        }
        let made = self.links.make(&Make {
            path: &text_of(&link),
            target: &text_of(&self.entry),
            args: &format!("{PROGRAM_ARG} \"{}\"", self.root.join("program").display()),
            workdir: &text_of(&self.root),
            icon: &pic.file,
            icon_index: 0,
            description: DESCRIPTION,
        });
        let made = made.and_then(|()| if link.exists() { Ok(()) } else { Err("作ったはずのファイルがありません".into()) });
        if let Err(e) = made {
            return no(format!("ショートカットを作れませんでした: {e}"));
        }
        let mut dropped = rename_from(&self.saved("shortcut_name"), &name);
        if !dropped.is_empty() {
            let old = self.link_path(&dropped);
            // 新しいほうは出来ているので、片付けられなくても作成は成功として返す
            let gone = old.exists()
                && self.ours(&self.target_of(&old))
                && std::fs::remove_file(&old).map_err(|e| quiet("前の名前のショートカットを片付けられない", e)).is_ok();
            if !gone {
                dropped.clear();
            }
        }
        // **作った内容を残す**（§9.445）: 次に開いたとき、この名前で「作成済み」と言えるようにする
        let kept =
            json!({"shortcut_name": name.trim(), "shortcut_icon": icon.trim(), "by": uid, "at": stamp(std::time::SystemTime::now())});
        if let Err(e) = self.keep(SAVED_FILE, &kept) {
            quiet("ショートカットの設定を残せない（作成自体は成功している）", e);
        }
        let mut out = self.status(&name);
        out["created"] = json!(true);
        out["renamedFrom"] = json!(dropped);
        // `icon` は残してある値、`iconUsed` は実際に使った絵（同じ鍵に2つの意味を持たせない）
        out["iconUsed"] = json!(pic.spec());
        out["iconSource"] = json!(pic.source);
        out
    }

    /// 前の行き先（`Start.vbs`）へ作った物を、入口へ付け替える（§9.554）。→ 何をしたかの1文（していなければ空）。
    /// 対象は**残した名前の、行き先が `Start.vbs` の物だけ**。名前と絵は残した値のまま（前の既定の名前はいまの既定へ・§9.627）。
    pub fn migrate(&self) -> String {
        let name = self.saved("shortcut_name");
        let link = self.link_path(&name);
        if !self.why.is_empty() || !link.exists() || !same_path(&self.target_of(&link), &self.legacy()) {
            return String::new();
        }
        let out = self.create(chosen(&name), &self.saved("shortcut_icon"), "", true);
        if out["ok"] != json!(true) {
            quiet("起動アイコンを入口へ付け替えられない（前の Start.vbs のまま動く）", &out["error"]);
            return String::new();
        }
        format!("デスクトップの起動アイコンを入口（{}）へ付け替えました: {}", self.entry.display(), link.display())
    }
}

// ---------------------------------------------------------------- 本物の置き場

/// 決まった場所のフォルダ。`shell` は Windows の答え（OneDrive を使う PC のデスクトップは `%USERPROFILE%\Desktop` ではない）。
#[cfg(windows)]
fn known_folder(public: bool) -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_PublicDesktop, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    let id = if public { FOLDERID_PublicDesktop } else { FOLDERID_Desktop };
    unsafe {
        let p = SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None).ok()?;
        let text = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        text.map(PathBuf::from).filter(|d| d.is_dir())
    }
}

#[cfg(not(windows))]
fn known_folder(_public: bool) -> Option<PathBuf> {
    None
}

fn var(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// 本物の置き場で `f` を行う。アプリの置き場がまだ決まっていなければ `None`。
fn live<T>(f: impl FnOnce(&Desk) -> T) -> Option<T> {
    let root = crate::env::root()?;
    let local = crate::env::local_root();
    let entry = ENTRY.get().cloned().unwrap_or_else(|| local.join("desktop").join("WaveLog.exe"));
    let why = if !cfg!(windows) {
        format!("この機能はWindowsでだけ使えます（この端末は {}）", std::env::consts::OS)
    } else if !entry.exists() {
        format!("入口（{}）がまだこの PC にありません。program\\WaveLog.exe を一度起動すると置かれます", entry.display())
    } else {
        String::new()
    };
    let home = var("USERPROFILE").or_else(|| var("HOME")).unwrap_or_default();
    // 前は Python が控えを書いていた。Store 版の Python の書込は専用の写しへ回るので、そちらも読む（書くのは本物の場所だけ）
    let mut runtime = vec![paths::runtime_dir()];
    runtime.extend(crate::cleanup::twins_of(&local).into_iter().map(|t| t.join("runtime")));
    Some(f(&Desk {
        root: root.to_path_buf(),
        entry,
        desktop: known_folder(false).unwrap_or_else(|| home.join("Desktop")),
        public: known_folder(true).unwrap_or_else(|| var("PUBLIC").unwrap_or_else(|| PathBuf::from(r"C:\Users\Public")).join("Desktop")),
        runtime,
        asks: in_window() && var("WAVELOG_SELFTEST").is_none(),
        why,
        before: &|k| crate::master::path_config(root, &paths::std_env).get(k).map(crate::pyish::py_str_or_empty).unwrap_or_default(),
        links: &Shell,
    }))
}

/// 窓の中で起動したとき、裏で付け替える（[`Desk::migrate`]・起動を待たせない）。
pub fn start() {
    if !in_window() {
        return;
    }
    let _ = std::thread::Builder::new().name("shortcut-migrate".into()).spawn(|| {
        let said = live(|d| d.migrate()).unwrap_or_default();
        if !said.is_empty() {
            crate::mirror_service::app_log(Level::Info, &said);
        }
    });
}

// ---------------------------------------------------------------- 口

fn answer(f: impl FnOnce(&Desk) -> Reply) -> Reply {
    live(f).unwrap_or_else(|| Reply::json(503, &json!({"error": "アプリの置き場がまだ決まっていません。"})))
}

/// `GET /api/app/shortcut?name=…`（名前を渡さなければ、決めた名前で答える）。
pub fn status_get(ask: &Ask) -> Reply {
    let name = crate::query::get(ask.query, "name").unwrap_or_default();
    answer(|d| Reply::json(200, &d.status(&name)))
}

/// `GET /api/app/icon.png?size=48`（既定の絵の見本。実物と同じ描き手）。
pub fn icon_get(ask: &Ask) -> Reply {
    let size = crate::query::get(ask.query, "size").and_then(|s| s.trim().parse::<i64>().ok()).unwrap_or(48).clamp(16, 256);
    let headers = vec![("Content-Type".into(), "image/png".into()), ("Cache-Control".into(), "public, max-age=3600".into())];
    Reply { status: 200, headers, body: app_icon::png(size as usize) }
}

/// `POST /api/app/shortcut`（`{name, icon, overwrite}`）。この端末のデスクトップにしか触らないので、どのモードからでも通す。
pub fn create_post(ask: &Ask) -> Reply {
    if let Some(r) = denied("core", "core.app_shortcut_create") {
        return r;
    }
    let x = match body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    if let Err(e) = known_only(&x, &["name", "icon", "overwrite"]) {
        return Reply::json(400, &json!({"error": e}));
    }
    let word = |k: &str| x.get(k).map(crate::pyish::py_str_or_empty).unwrap_or_default();
    let over = x.get("overwrite").and_then(|v| crate::flags::flag_of(v, crate::flags::OFF_WORDS)).unwrap_or(false);
    let uid = crate::plan_live::me().0;
    answer(|d| {
        let out = d.create(&word("name"), &word("icon"), &uid, over);
        Reply::json(if out["ok"] == json!(true) { 200 } else { 400 }, &out)
    })
}

/// `POST /api/app/shortcut/decline`（「作りますか」を断った）。この端末の控えにしか触らない。
pub fn decline_post(_ask: &Ask) -> Reply {
    if let Some(r) = denied("core", "core.app_shortcut_decline") {
        return r;
    }
    answer(|d| Reply::json(200, &json!({"ok": d.decline()})))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// 8.3 の短い名前（`RUNNER~1`）と長い名前は同じ場所（§9.552・読み戻した行き先は長い名前になる）。
    #[test]
    fn short_and_long_names_are_the_same_place() {
        use windows::core::HSTRING;
        use windows::Win32::Storage::FileSystem::GetShortPathNameW;
        let dir = std::env::temp_dir().join(format!("wl とても長い名前のフォルダ {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Start.vbs");
        std::fs::write(&file, "'x").unwrap();
        let mut buf = vec![0u16; 1024];
        let n = unsafe { GetShortPathNameW(&HSTRING::from(file.as_os_str()), Some(&mut buf)) } as usize;
        let short = String::from_utf16_lossy(&buf[..n]);
        assert!(same_path(&short, &text_of(&file)), "{short}");
        assert!(same_path(&text_of(&file).to_uppercase(), &text_of(&file)), "大文字小文字は見ない");
        assert!(!same_path(&text_of(&dir.join("無い.vbs")), &text_of(&file)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_desktop_folder_is_found() {
        assert!(known_folder(false).is_some_and(|d| d.is_dir()));
    }
}
