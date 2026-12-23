#!/bin/bash
# 検証用のデータの中で、任意のコマンドを1回だけ動かす
# ============================================================
# 使い方: tests/with_fixture.sh <コマンド> [引数...]
#   例) tests/with_fixture.sh /opt/node22/bin/node tests/audit_scale.js out.json
# 画面の網と同じ、まっさらな置き場のサーバーを起こしてから動かす（§9.825）。手元の `db/`・`config/` には触らない。
# ============================================================
cd "$(dirname "$0")"
ROOT="$(cd .. && pwd)"
. "$ROOT/tests/lib/server.sh"
[ $# -gt 0 ] || { echo "使い方: $0 <コマンド> [引数...]" >&2; exit 2; }

take_lock
trap 'reap_browsers; stop_server; release_lock' EXIT
trap 'exit 130' INT; trap 'exit 143' TERM
build_nets; build_serve; fresh_home; mode edit

export NODE_PATH="${NODE_PATH:-/opt/node22/lib/node_modules}"
( cd "$ROOT" && "$@" )
