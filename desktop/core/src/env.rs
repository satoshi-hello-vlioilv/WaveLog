//! 業務が使う置き場（アプリの根）。窓と HTTP の入口が起動時に1回だけ決める（§9.644）。
//!
//! ルートの答え（`fn(&Ask) -> Reply`）は状態を引数に取らないので、置き場だけはここの1箇所から読む。
//! 根＝`static/`・`templates/`・`backend/` が並ぶフォルダ。

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static ROOT: OnceLock<PathBuf> = OnceLock::new();

/// アプリの根を決める（2回目以降は無視——最初の1回が正）。
pub fn init(root: impl Into<PathBuf>) {
    let _ = ROOT.set(root.into());
}

/// アプリの根。決まっていなければ `None`（答える側は 503 で「決まっていない」と言う）。
pub fn root() -> Option<&'static Path> {
    ROOT.get().map(PathBuf::as_path)
}

/// この PC の作業場所（`backend/paths.py` の `local_root()` と同じ決まり・§9.644）。
/// 候補は `LOCALAPPDATA` → `XDG_DATA_HOME` → `~/.local/share` → 一時の置き場（どれも下に `WaveLog`）で、
/// **実際に書ける最初の場所**。健全な端末は最初の候補で止まる。どこにも書けなくても最初の候補を返す（起動を止めない）。
pub fn local_root() -> PathBuf {
    static LOCAL: OnceLock<PathBuf> = OnceLock::new();
    LOCAL.get_or_init(|| pick_writable(&local_candidates())).clone()
}

pub fn local_candidates() -> Vec<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let mut out: Vec<PathBuf> = ["LOCALAPPDATA", "XDG_DATA_HOME"].iter().filter_map(|k| var(k)).map(|b| b.join("WaveLog")).collect();
    if let Some(h) = var("HOME").or_else(|| var("USERPROFILE")) {
        out.push(h.join(".local").join("share").join("WaveLog"));
    }
    out.push(std::env::temp_dir().join("WaveLog"));
    out
}

pub fn pick_writable(cands: &[PathBuf]) -> PathBuf {
    for p in cands {
        if std::fs::create_dir_all(p).is_ok() {
            let probe = p.join(".writable");
            if std::fs::write(&probe, b"").is_ok() {
                let _ = std::fs::remove_file(&probe);
                return p.clone();
            }
        }
    }
    cands.first().cloned().unwrap_or_else(|| PathBuf::from(".").join("WaveLog"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_first_writable_place() {
        let base = std::env::temp_dir().join(format!("wl-env-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let blocker = base.join("file");
        std::fs::write(&blocker, "x").unwrap();
        let bad = blocker.join("WaveLog"); // ファイルの下は作れない
        let good = base.join("ok").join("WaveLog");
        assert_eq!(pick_writable(&[bad.clone(), good.clone()]), good, "書けない候補は飛ばす");
        assert!(!good.join(".writable").exists(), "確かめの印は残さない");
        assert_eq!(pick_writable(std::slice::from_ref(&bad)), bad, "どこにも書けなくても最初の候補を返す");
        std::fs::remove_dir_all(&base).ok();
    }
}
