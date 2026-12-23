#!/bin/bash
# win_clippy.sh: 窓（`desktop/`）の `#[cfg(windows)]` まで、Linux で型と lint を検める（§9.793）。
#
# Windows 向けに組み立てるには C の道具と SDK が要るが、clippy は組み立てない。同梱の SQLite と資材の口だけが道具を呼ぶので、
# **空のファイルを置くだけの代役**を渡す（できた物は動かない・検査にだけ使う）。動くかどうかは windows の CI が見る。
set -eu
cd "$(dirname "$0")/../desktop"
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
cat > "$T/tool" <<'T_EOF'
#!/bin/bash
prev=
for a in "$@"; do
  case "$a" in [-/]Fo*) touch "${a:3}";; [-/]out:*|[-/]OUT:*) touch "${a:5}";; esac
  case "$prev" in -o|/fo|/FO) touch "$a";; esac
  prev=$a
done
T_EOF
chmod +x "$T/tool"
for n in cl.exe lib.exe rc.exe llvm-rc llvm-lib clang-cl; do ln -s tool "$T/$n"; done
rustup target add x86_64-pc-windows-msvc >/dev/null 2>&1
# 置き場を分ける: 代役で作った空の部品を、ふつうの組み立てに混ぜない
CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target/win-clippy}" PATH="$T:$PATH" CC_x86_64_pc_windows_msvc="$T/cl.exe" AR_x86_64_pc_windows_msvc="$T/lib.exe" \
  cargo clippy --workspace --target x86_64-pc-windows-msvc --all-targets -- -D warnings
