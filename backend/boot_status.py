"""boot_status.py: 起動の段の顔ぶれ（アプリ内の起動の覆い`#appBoot`が読む）。

`#appBoot`（templates/index.html）と base.js の`BOOT_SERVER_STEPS`／`BOOT_TOTAL_STEPS`は、
ここの`STEPS`（中身が起動するまでの段）と`BROWSER_STEPS`（画面を組み立てる段）を1本の進捗として
数える（`tests/test_boot.py`が3箇所の一致を見張る）。

以前はブラウザ版の待機画面（loading.html）へ進捗を渡すため、起動処理が段ごとに`boot_status.js`を
書き出していた。§9.548 でブラウザ版の起動の道を外し、中身の起動の進み具合はデスクトップ版の
起動画面（desktop/splash・窓口の`progress`の知らせ）が出すので、ここに残るのは顔ぶれだけ。
"""
import json as _json

from .paths import APP_ROOT

# 見せる4段（PHASES）と画面を組み立てる段（BROWSER_STEPS）は `templates/boot.json` の1箇所（§9.644）。
# `/`（index.html）を描く Rust も同じ物を読む。サーバー側の段（STEPS）は Python の起動の中だけの話なのでここに残す。
_FACES=_json.loads((APP_ROOT/'templates'/'boot.json').read_text(encoding='utf-8'))

# 名前は**いまの起動で実際に起きること**を言う（§9.549）。デスクトップ版の窓が Python を探し（窓の起動画面と
# 同じ言葉）、二重起動を確かめ、窓口（program/sidecar.py）が部品と置き場を確かめて中身を読み込み、画面との
# 窓口（標準入出力）を開く。鍵（env など）は base.js・index.html が名乗るので変えない。
STEPS=(
 ('env','Python を探す'),
 ('instance','二重起動を確かめる'),
 ('packages','必要な部品を確認'),
 ('data','データの置き場所を確認'),
 ('app','アプリの中身を読み込み'),
 ('server','画面との窓口を開く'),
)
# 中身が起動してから画面を組み立て終えるまでの段。アプリ内の起動の覆い(index.html)が
# 上の段と**1本の進捗**として数える。合計数をここで決め、両方がこの数を分母にする。
BROWSER_STEPS=tuple(tuple(x) for x in _FACES['browser_steps'])
TOTAL_STEPS=len(STEPS)+len(BROWSER_STEPS)

# 起動画面が**見せる段**は4つ（§9.580、利用者の指示「起動画面と初期画面を有料版の製品くらいのクオリティに」）。
# 上の10段は進捗の分母（覆いは60%から始まる）として残し、画面には技術の言葉（Python・窓口）を出さない。
# デスクトップ版の起動画面（desktop/splash・exe に入るので写し）とアプリ内の覆い（`#appBoot`）が
# **同じ4段を同じ言葉で**出し、窓から覆いへ切り替わっても段の並びが続いて見える（tests/test_boot.py が一致を見張る）。
# 3つ目（screen）の中身が`BROWSER_STEPS`で、覆いが進めるのはこの段だけ。
PHASES=tuple(tuple(x) for x in _FACES['phases'])
