//! 作る前の準備: アイコンを描いてから Tauri の準備へ渡す。
//! 絵は `core/src/app_icon.rs` の1箇所が描く（§9.410・§9.801。ショートカット・画面の見本と同じ絵・同じ色）。
//! `.ico` をリポジトリへ置くと同じ絵が2箇所になり、片方だけ直した状態が作れるので、作るたびに書き出す。

#[path = "core/src/app_icon.rs"]
mod app_icon;

fn main() {
    // exe が名乗る「作ったコミット」（§9.552）。CI が渡す（desktop.yml の WAVELOG_BUILD_COMMIT）。
    // 手元で作った exe は空——窓の版は「分からない」になり、配ってある exe と比べない（古いと言わない）
    println!("cargo:rerun-if-env-changed=WAVELOG_BUILD_COMMIT");
    println!("cargo:rustc-env=WAVELOG_BUILD_COMMIT={}", std::env::var("WAVELOG_BUILD_COMMIT").unwrap_or_default());
    println!("cargo:rerun-if-changed=core/src/app_icon.rs");
    std::fs::create_dir_all("icons").expect("icons を作れる");
    std::fs::write("icons/icon.ico", app_icon::ico()).expect("icon.ico を書ける");
    std::fs::write("icons/icon.png", app_icon::png(256)).expect("icon.png を書ける");
    tauri_build::build()
}
