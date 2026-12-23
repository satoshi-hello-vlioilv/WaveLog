# server.sh: 網と調査が使うサーバー（`wavelog-serve`・5029）を起こす・止める（§9.812）。`. tests/lib/server.sh` で読む。
# 使う側が先に決めておく物: ROOT（リポジトリの根）。起こす・止めるはここの1箇所（run_all.sh・with_fixture.sh・visual/run.sh）。
API=http://127.0.0.1:5029
SERVE="$ROOT/desktop/target/debug/wavelog-serve"
SERVER_LOG="$ROOT/tests/server.log"

build_serve(){ ( cd "$ROOT/desktop" && cargo build -q -p wavelog-core --features serve --bin wavelog-serve --example fake_navi ) || { echo "!! wavelog-serve を作れませんでした" >&2; exit 1; }; }
# Rust で書いた網（`tests/nets.rs`・§9.814）。作った物の置き場は desktop と共有する
NETS="$ROOT/desktop/target/debug/wavelog-nets"
build_nets(){ cargo build -q --locked --manifest-path "$ROOT/tests/Cargo.toml" --target-dir "$ROOT/desktop/target" || { echo "!! Rust の網（wavelog-nets）を作れませんでした" >&2; exit 1; }; }
# 名前（拡張子なし）→ ファイル → 回す命令。Rust で書いた物が在ればそれ、無ければ Python。画面の網（.js）は一覧が node で回す
net_file(){ if [ -f "$ROOT/tests/$1.rs" ]; then echo "$1.rs"; else echo "$1.py"; fi; }
net_cmd(){ case "$1" in *.rs) echo "$NETS" ;; *) echo python3 ;; esac; }
build_ask(){ ( cd "$ROOT/desktop" && cargo build -q -p wavelog-core --example ask ) || { echo "!! Rust へ聞く道具（ask）を作れませんでした" >&2; exit 1; }; }

# どのモードで回っているかは CUR_MODE に覚える（落ちた本の単独の回し直しが、同じモードへ戻してから走る・§9.533）
mode(){ CUR_MODE="$1"; curl -s -X POST $API/api/access-mode -H 'Content-Type: application/json' -d "{\"mode\":\"$1\"}" >/dev/null; }
server_up(){ curl -sf -m 3 -o /dev/null "$API/__core/ping" 2>/dev/null; }
port_free(){ ! curl -s -m 3 -o /dev/null "$API/" 2>/dev/null; }

# テストが異常終了するとPlaywrightのChromiumが残る。残った画面は設備の編集セッションを掴んだままハートビートを打ち続け、
# 後続のスケジュール系の網が「編集中です」で連鎖的に落ちる(実際に1本のFATALから8本が落ちた)。各テストは自分でfinallyで
# 閉じるが、取りこぼしに備えて掃除する。--user-data-dirで絞るので、Playwrightが起動したものだけが対象。
reap_browsers(){ pkill -f -- '--user-data-dir=/tmp/playwright_chromiumdev_profile' >/dev/null 2>&1; true; }

# 止めるのは`/api/shutdown`（窓を閉じたときと同じ片付けを通る）。応じなければ名前で止める。**ポートが空くまで**待つ。
stop_server(){
  curl -s -m 3 -X POST "$API/api/shutdown" >/dev/null 2>&1
  for _ in $(seq 1 20); do port_free && return 0; sleep 0.5; done
  pkill -f -- "$SERVE" >/dev/null 2>&1
  sleep 1; true
}
restart_server(){
  stop_server
  # 裏へ回すのは**単純な命令1つ**（§9.552で踏んだ）。`cd && nohup … &`だと「cd と nohup の組」ごと裏の子シェルになり、
  # その子シェルがサーバーの終わりを待ち続ける。呼び出しに`>/dev/null`が付いていると、bash が退避した元の出力
  # （fd 10/11）を子シェルが握ったままになり、`run_all.sh … | tail`の管が閉じない（サーバーが動く限り固まる）。
  ( nohup "$SERVE" --port 5029 --static "$ROOT/static" >"$SERVER_LOG" 2>&1 & )
  for _ in $(seq 1 60); do server_up && return 0; sleep 0.5; done
  echo "!! サーバーを起動できませんでした ($SERVER_LOG を確認)" >&2
  return 1
}
