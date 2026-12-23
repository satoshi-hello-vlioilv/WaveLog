"""config.py: アプリ固有値の集約。

Python の側（起動の窓口・開発と網の入口）が使う値。周回の間隔や既定値は Rust の各モジュールが持つ。

`HOST`/`PORT`は**開発と網の入口**（`backend/launcher/server.py`）のため。利用者の起動はデスクトップ版（ポートなし）だけ（§9.548）。
"""

HOST='127.0.0.1'
PORT=5029

# デスクトップ版(§9.544・docs/DESKTOP_MIGRATION_DESIGN.md)の画面の置き場。
# ポートを開かず、窓(Tauri)が自前の仕組み`wavelog`で受けて標準入出力で渡す。
# WindowsのWebView2では`http://<仕組み>.localhost/`になる(Tauriの決まり)。
# **窓(Rust)の側も同じ名前を使う**——食い違うとURLの組み立てがずれる。
DESKTOP_SCHEME='wavelog'
DESKTOP_BASE_URL=f'http://{DESKTOP_SCHEME}.localhost/'

# %LOCALAPPDATA% 配下に作るフォルダ名(ログ・実行時ファイルの置き場所)
LOCAL_DIR_NAME='WaveLog'

# 起動時に不足していれば requirements.txt から導入を試みるパッケージ
REQUIRED_PACKAGES=('flask',)
