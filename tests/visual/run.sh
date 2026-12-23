#!/bin/bash
# 画面キャプチャ（見た目の基準づくり）
# ============================================================
# 使い方:
#   tests/visual/run.sh base        … 基準を撮る   → tests/visual/shots/base/
#   tests/visual/run.sh head        … 変更後を撮る → tests/visual/shots/head/
#   tests/visual/run.sh compare     … base と head を1画素ずつ突き合わせる
# 撮り比べが成り立つには、両方が同じデータから始まる必要がある。どちらもまっさらな置き場から撮る（§9.825）。
# ============================================================
cd "$(dirname "$0")"
HERE="$(pwd)"
ROOT="$(cd ../.. && pwd)"
SHOTS="$HERE/shots"
NODE="${WAVELOG_NODE:-/opt/node22/bin/node}"

case "${1:-}" in
  base|head) mkdir -p "$SHOTS"; rm -rf "${SHOTS:?}/$1"; exec "$ROOT/tests/with_fixture.sh" "$NODE" "$HERE/capture.js" "$SHOTS/$1" ;;
  compare) exec "$NODE" "$HERE/pngdiff.js" "$SHOTS/base" "$SHOTS/head" --out "$SHOTS/diff" ;;
  *) echo "使い方: $0 {base|head|compare}" >&2; exit 2 ;;
esac
