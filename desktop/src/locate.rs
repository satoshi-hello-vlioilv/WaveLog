//! 置き場所を探す: アプリの中身（program フォルダ）・この PC の作業場所。

use std::env;
use std::path::{Path, PathBuf};

/// 入口から版ごとの写しへ渡すときの引数（`--program <フォルダ>`・ショートカットも同じ形で渡す・§9.554）。
pub use wavelog_core::app_shortcut::PROGRAM_ARG;
/// アプリのフォルダの印。画面の本体が在れば、その隣の program がアプリの中身（版を置く側も、これの無い ZIP を断る）。
/// 前の版の入口は `program/sidecar.py` を見ている。どちらの版の窓からも見つけられるように、そのファイルも残してある（§9.812）。
use wavelog_core::app_update::APP_MARK as MARK;
/// 最後に使った program フォルダの控え（`local_root()/desktop/program.txt`）。
const REMEMBERED: &str = "program.txt";

/// `p` はアプリの program フォルダか。
pub fn is_program(p: &Path) -> bool {
    p.is_dir() && p.parent().is_some_and(|root| root.join(MARK).is_file())
}

/// program フォルダ。答えはここの1箇所。
/// 探す順: 引数 `--program`（入口・ショートカット）→ 環境変数 WAVELOG_PROGRAM_DIR（開発・網）→
/// この exe の置き場所から上へたどってアプリの program フォルダがある所（配る exe・作る途中は3つ上）→
/// **最後に使った場所の控え**（引数の無い入口・タスクバーに留めた写し）。見つけたら控えを書き直す。
pub fn program_dir() -> Result<PathBuf, String> {
    let given = arg_value(PROGRAM_ARG).or_else(|| env::var_os("WAVELOG_PROGRAM_DIR").map(PathBuf::from));
    let found = match given {
        Some(p) if is_program(&p) => p,
        Some(p) => return Err(format!("指定された program フォルダがアプリの物ではありません: {}", p.display())),
        None => {
            let exe = env::current_exe().map_err(|e| e.to_string())?;
            match find_program_from(&exe).or_else(remembered) {
                Some(p) => p,
                None => {
                    return Err(format!(
                        "アプリの中身（program フォルダ）が見つかりません。配られた共有の入口（共有の置き場の WaveLog.exe）を一度ダブルクリックしてください（この PC へアプリを写して開きます。次からはデスクトップの起動アイコンで開けます）。\n探し始めた場所: {}",
                        exe.parent().unwrap_or(&exe).display()
                    ))
                }
            }
        }
    };
    remember(&found);
    Ok(found)
}

/// 引数 `name <値>` の値（`--name=値` も受ける）。
fn arg_value(name: &str) -> Option<PathBuf> {
    let args: Vec<String> = env::args().collect();
    let eq = format!("{name}=");
    args.iter().enumerate().find_map(
        |(i, a)| {
            if a == name {
                args.get(i + 1).map(PathBuf::from)
            } else {
                a.strip_prefix(&eq).map(PathBuf::from)
            }
        },
    )
}

fn remembered() -> Option<PathBuf> {
    let text = std::fs::read_to_string(local_root().join("desktop").join(REMEMBERED)).ok()?;
    let p = PathBuf::from(text.trim());
    is_program(&p).then_some(p)
}

/// program フォルダを控える（初回のインストールのあとも・`install::program_for()`）。
pub fn remember(p: &Path) {
    let dir = local_root().join("desktop");
    let file = dir.join(REMEMBERED);
    let text = p.display().to_string();
    if std::fs::read_to_string(&file).ok().as_deref() != Some(text.as_str()) {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(file, text);
    }
}

pub fn find_program_from(start: &Path) -> Option<PathBuf> {
    start.ancestors().skip(1).take(6).map(|d| d.join("program")).find(|p| is_program(p))
}

/// この PC の作業場所（`wavelog_core::env::local_root()` と同じ決まり: LOCALAPPDATA → XDG_DATA_HOME → ~/.local/share）。
pub fn local_root() -> PathBuf {
    if let Some(p) = env::var_os("WAVELOG_LOCAL_ROOT") {
        return PathBuf::from(p);
    }
    let base = env::var_os("LOCALAPPDATA")
        .or_else(|| env::var_os("XDG_DATA_HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local").join("share"));
    base.join("WaveLog")
}

fn home() -> PathBuf {
    env::var_os("USERPROFILE").or_else(|| env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_program_next_to_the_exe_or_above() {
        let tmp = env::temp_dir().join(format!("wl-locate-{}", std::process::id()));
        let prog = tmp.join("program");
        std::fs::create_dir_all(&prog).unwrap();
        std::fs::create_dir_all(tmp.join("templates")).unwrap();
        std::fs::write(tmp.join(MARK), "").unwrap();
        let deep = tmp.join("desktop").join("target").join("release");
        std::fs::create_dir_all(&deep).unwrap();
        assert_eq!(find_program_from(&tmp.join("WaveLog.exe")), Some(prog.clone()), "exe と program が並ぶ");
        assert_eq!(find_program_from(&deep.join("WaveLog.exe")), Some(prog.clone()), "作る途中（3つ上）");
        assert_eq!(find_program_from(&env::temp_dir().join("nowhere").join("x.exe")), None);
        std::fs::remove_dir_all(&tmp).ok();
    }
}
