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
