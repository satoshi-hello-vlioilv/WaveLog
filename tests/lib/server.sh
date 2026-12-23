# server.sh: 網と調査が使うサーバー（`wavelog-serve`・5029）を起こす・止める（§9.812）。`. tests/lib/server.sh` で読む。
# 使う側が先に決めておく物: ROOT（リポジトリの根）。起こす・止めるはここの1箇所（run_all.sh・with_fixture.sh・visual/run.sh）。
API=http://127.0.0.1:5029
SERVE="$ROOT/desktop/target/debug/wavelog-serve"
# サーバーの置き場（§9.825）。部品はリポジトリへのリンク、`db`・`config`・この PC の作業場所は毎回新しい物（作るのは `tests/lib/home.rs`）。
# 手元の `db/`・`config/` に触らないので、終わった後に戻す物が無い。画面の網も同じ名前で読む
export WAVELOG_HOME=/tmp/wavelog-nets-home
SERVER_LOG="$WAVELOG_HOME/server.log"

build_serve(){ ( cd "$ROOT/desktop" && cargo build -q -p wavelog-core --features serve --bin wavelog-serve --example fake_navi ) || { echo "!! wavelog-serve を作れませんでした" >&2; exit 1; }; }
# Rust で書いた網（`tests/nets.rs`・§9.814）。作った物の置き場は desktop と共有する
NETS="$ROOT/desktop/target/debug/wavelog-nets"
build_nets(){ cargo build -q --locked --manifest-path "$ROOT/tests/Cargo.toml" --target-dir "$ROOT/desktop/target" || { echo "!! Rust の網（wavelog-nets）を作れませんでした" >&2; exit 1; }; }
# 名前（拡張子なし）→ ファイル → 回す命令。Rust で書いた物が在ればそれ、無ければ Python。画面の網（.js）は一覧が node で回す
net_file(){ if [ -f "$ROOT/tests/$1.rs" ]; then echo "$1.rs"; else echo "$1.py"; fi; }
net_cmd(){ case "$1" in *.rs) echo "$NETS" ;; *) echo python3 ;; esac; }

mode(){ curl -s -X POST $API/api/access-mode -H 'Content-Type: application/json' -d "{\"mode\":\"$1\"}" >/dev/null; }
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
  ( LOCALAPPDATA="$WAVELOG_HOME/local" nohup "$SERVE" --port 5029 --static "$WAVELOG_HOME/static" >"$SERVER_LOG" 2>&1 & )
  for _ in $(seq 1 60); do server_up && return 0; sleep 0.5; done
  echo "!! サーバーを起動できませんでした ($SERVER_LOG を確認)" >&2
  return 1
}

# 同じ置き場とポートを使うので、同時に2つは動かさない
LOCK=/tmp/wavelog-nets.lock
take_lock(){
  if [ -e "$LOCK" ] && kill -0 "$(cat "$LOCK" 2>/dev/null)" 2>/dev/null; then echo "!! すでに画面の網か調査が動いています (PID $(cat "$LOCK"))" >&2; exit 2; fi
  echo $$ >"$LOCK"
}
release_lock(){ [ "$(cat "$LOCK" 2>/dev/null)" = "$$" ] && rm -f "$LOCK"; true; }

# 1本の網が書き換えうるファイル。出来たばかりの中身を keep/ に控え、1本ごとに戻す
LIVE="db/master.sqlite3 share/schedule.sqlite3"
fresh_home(){
  stop_server; rm -rf "$WAVELOG_HOME"
  "$NETS" --home "$WAVELOG_HOME" || { echo "!! 網の置き場を作れませんでした" >&2; exit 1; }
  mkdir "$WAVELOG_HOME/keep"
  for f in $LIVE; do cp "$WAVELOG_HOME/$f" "$WAVELOG_HOME/keep/"; done
  restart_server || exit 1
}
# 置き換えは名前の付け替えで行う（読んでいる最中のサーバーに、書きかけのファイルを見せない）
reset_home(){   # $1=始めのモード
  server_up || restart_server
  for f in $LIVE; do rm -f "$WAVELOG_HOME/$f-journal"; cp "$WAVELOG_HOME/keep/$(basename "$f")" "$WAVELOG_HOME/$f.new" && mv "$WAVELOG_HOME/$f.new" "$WAVELOG_HOME/$f"; done
  # 測定の記録・端末の控え・前の本が残した編集セッションと錠
  rm -rf "$WAVELOG_HOME"/db/records.sqlite3* "$WAVELOG_HOME/local/WaveLog/terminal" "$WAVELOG_HOME"/share/*.json
  mode "$1"
}
