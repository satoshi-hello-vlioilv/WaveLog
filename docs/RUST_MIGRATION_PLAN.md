# 業務の Python を Rust へ移す——計画

**状態（2026-12-03）: P0・P1（a〜d）済み。P2 は途中（端末の控えの読み3本）。Rust が答えるルートは 274 本中 11 本。** 範囲は **Python をすべて無くす（網と道具も含む・§9.644）**。決めたことと経緯は [§9.632](decisions/9.632.md)・[§9.644](decisions/9.644.md)・[§9.645](decisions/9.645.md)。前の住み分けは [§9.563](decisions/9.563.md)。
窓（`desktop/`）の作りは [`DESKTOP_MIGRATION_DESIGN.md`](DESKTOP_MIGRATION_DESIGN.md)。

## 1. 目的と範囲

- **目的**: 製品が動くのに各 PC の Python を要らなくする。配る物は小さいまま（Python も flask も同梱しない・§9.563 追補）。
  この2つを両立できる道は、業務を Rust の exe へ移すことだけになった。
- **範囲は Python のすべて**（利用者の指示・§9.644。前は「製品だけ」だった）。製品（`backend/`・`program/`）→ 網・道具（`tests/` の Python 121本・
  `run_all.sh` が呼ぶ道具）の順に移し、**最後に Python が1行も残らない**ところまでを完了とする（§8）。
- **消すのは移すのと同時**。移した関数・ルート・表の書き手は、同じ変更の中で Python の側を消す（二重に持たない・§3.2）。
  最後にまとめて消す物（flask・窓口・Python を探す処理）だけが P7 に残る。
- **画面（JS・CSS）は変えない**。画面は `fetch("/api/...")` のままで、答える側だけが替わる。

### 利点と、減らないもの

| 減るもの | 減らないもの・増えるもの |
|---|---|
| Python の環境が原因の不具合（Store 版の写し・PATH の順・pip。記録上 20件・§9.563） | 論理・仕様の不具合（業務の不具合の大半。言語を替えても減らない） |
| 窓と Python の版ずれ（`protocol`・共有の Python と手元の exe） | 書き直しで新しく入る不具合（影の比較で抑える・§3） |
| 接続の閉じ忘れの種類（§9.270。所有権で閉じる） | 直して確かめる一回りが遅くなる（`cargo build`） |
| 型・形の誤り（業務の Python で 7件） | 新しい集計・取り込みを書く手間はやや増える |

## 2. いまの規模（2026-11-03 に測った）

| 層 | 量 |
|---|---|
| 業務の Python（`backend/`） | 約4.7万行（このほか更新履歴の字 7.4千行） |
| 内訳 | 保存の層（`repositories/`）1.42万／ルート 0.96万／ダッシュボード 0.57万／予定 0.56万／共有DB・写し・錠 0.56万／起動・更新 0.32万／そのほか（結合・Excel・並べ替え等）0.23万／RNE 0.08万 |
| ルート | 270本の定義（道×メソッドで数えると 273・§5 の物差しの数え方。多い順に `schedule.py` 40・`masters/bladeset*.py` 38・`masters/operation.py` 16・`core.py` 16） |
| 背景で動くスレッド | 15か所（写し・共有スケジュールの見張り・書込役・RNE・在席） |
| 外の部品 | flask だけ。ほかは標準ライブラリ（json・sqlite3・threading・re・unicodedata・zipfile・ctypes） |
| 網 | JS 236本（ほぼ全部 HTTP 越し＝答える側が Rust でもそのまま使える）／Python 112本（うち 83本が製品の Python を直に読み込む。計画を書いた時点の「91本」は数え方の誤り・§9.633） |
| Rust（`desktop/`） | 約3.1千行。`router.rs` が `/static/` だけ自分で返し、残りを Python（`program/sidecar.py`）へ渡す |

## 3. 移し方の土台

### 3.1 窓の振り分けを継ぎ目にする

`router.rs` の `Backend` の前に **「Rust が答えるルートの表」**（`desktop/core/src/routes.rs` の `ROUTES`）を置き、
表に無い問い合わせだけを Python へ回す。答えを決めるのは `wavelog_core::Core::answer()` の1箇所（P0 で入れた・§9.633）。
1本ずつ表へ足していき、最後に Python へ回す先が無くなったら窓口ごと外す。画面と JS の網は1行も変えない。

### 3.2 移す単位は「ルート」ではなく「書き手」

**1つのファイル・1つの事実の書き手は1言語**（§9.563・`data.md`）を移行の途中でも守る。

- **読むだけのルートは先に移してよい**（読み手は何言語でもよい）。
- **書くものは、その表・ファイルを書くコードを全部まとめて1回で移す**。半分だけ移すと2つの言語が同じファイルを書き、
  境界の不具合（記録上 9件）と同じ壊れ方をする。
- P0 で **書き手の対応表**（どの表・どのファイルを、どの関数が書くか）を作り、移す単位はこの表から切る。

### 3.3 影で比べてから切り替える（物差し）

1. 移した単位はまず **影** として動かす。同じ問い合わせを Python と Rust の両方へ送り、**答えるのは Python のまま**、違いだけ記録する。
2. 比べる材料は2つ——フィクスチャと JS の網が流す問い合わせ／利用者の端末で記録した実際の問い合わせ。
3. **不一致が 0件になったら切り替え**、Python の側を消す。
4. 書くルートは影で動かせない（2回書く）ので、**一時の置き場で両方に同じ書込を流し、終わった後の DB の指紋を比べる**。

### 3.4 開発と網のための HTTP の入口も Rust に持たせる

窓の枠（`frame.rs`）でも HTTP でも **同じハンドラ** が答える。JS の網は HTTP の入口を叩く（いまの `program/app.py` の役目）。
P0 で `wavelog-serve`（`desktop/core/src/bin/serve.rs`）を入れた。表に無い問い合わせは、内側に立てた `program/app.py`
（`WAVELOG_HTTP_PORT=5028`）へそのまま渡す。網は `WAVELOG_SERVE=rust tests/run_all.sh …` でこの入口を通る。
ポートを開くのは開発と網のときだけで、利用者の起動はいままでどおり窓だけ（§9.548）。

### 3.5 Rust の置き場

`desktop/` をワークスペースにし、**窓**（いまの `wavelog-desktop`）と **業務**（新しいクレート）を分ける。
業務のクレートは Tauri も Windows の部品も知らない（Linux で `cargo test` が全部回る）。Windows だけの物（Navigator の DLL・
`.lnk`）は `#[cfg(windows)]` の薄い層に閉じる。

## 4. 段階

| 段 | 移すもの | 終わった印 | いま |
|---|---|---|---|
| **P0 土台** | ワークスペース分離・ルートの表・影の比較・HTTP の入口・書き手の対応表・物差し | 数を出す仕組みが動く | **済み**（§9.633） |
| **P1 純粋な関数** | P1a〜c: 字の正規化・真偽・日時・並べ替え・`filter_sql`・`rule_cells`・`safe_regex`・式の評価器（43関数・試験表 2,892件）。**P1d**: 資材の並び＋連結 CSS／`index.html`（minijinja）／更新履歴の字と版の読み方 | 試験表で Python と答えが一致・移した関数の Python を消す | **済み**（P1d: 連結 CSS＝§9.644・`/`と更新履歴＝§9.645）。Python 側の純粋な関数（`flags.py` など）は呼び手がいるので P2〜P5 で消す |
| **P2 読むだけのルート** | 仕掛・品質の一覧（写しを読むだけ）・ダッシュボードの計算・ログの閲覧 | 影の不一致が 0件・Python の側を消す | **途中**（§9.646: 端末の控えを読む3本・§9.647: 置き場の答え `paths`・§9.648: ログ閲覧の読む4本・§9.649: P3(a)＝`work_dir` と写しを読む側）。**読むだけでも置き場の答え（`paths`・`db_access` の `cfg()`）と SQLite の読み出しが先に要る**（`/` で `terminal.sqlite3` の読み出しと `local_root` は入った） |
| **P3 保存と共有の層** | `sqlite_io`・`db_access`・`db_mirror`（§9.664で Rust へ・Python は無い）・錠・`master_share`・`storage_layout`・`paths`・`terminal_store`（§9.665で Rust へ・Python は無い）・在席 | 写す・書く役が Rust だけ | **途中**（§9.649: **(a)** `work_dir`＋写しを読む側は済み。§9.650: **(b)** 共有からの写し取り・検査・世代・置き換えの再試行は済み（まだ誰も呼ばない）→ **手順 B**（読み口を先に・写す係は最後）: §9.651＝状態の控え `_mirror_state.json`＋`GET /api/db-mirror`・`/source` を Rust へ済み → §9.652＝マスタ DB（パス設定）の読み口は済み → §9.653＝`DBS`（データソース）の読み口と `GET /api/catalog` は済み → §9.654＝`GET /api/tables`・`/api/table-columns` は済み → §9.655＝4c の1段目（SQL 関数の登録＋`GET /api/table/slicer`）は済み →§9.656＝4c の2段目の2a（`lot_identity` の読む側）は済み →§9.657＝2b（表示ルールの読み出し・列ごとの並べ替え）は済み →§9.658＝2c（`query_join` の読む側）は済み →§9.659＝2d（`GET /api/table` 本体・Python の route は消した）は済み →3段目（`POST /api/table/export-xlsx`＝§9.660・Python の route は消した）は済み →§9.661＝案 B（呼び手は Rust を呼ぶ）で c1 逆向きの呼び出し → c2 周回と記憶 → c3 呼び手を替えて `db_mirror.py` を消す（§9.664）は済み →§9.665＝`terminal_store` の書き込み（POST 4つ）を Rust へ移し Python を消した（試験表 `terminal_write` は凍結）→§9.666＝在席の純粋な計算（端末キー・版・最新版・配布の集計）を Rust にも作った（試験表 `presence`・まだ使わない）→→§9.667＝在席のファイルを読む側（`entries`・`history_entries`・`revocation`・置き場と「いま」は引数・試験表 `presence_files`・まだ使わない）→§9.668＝権限区分の純粋な判定（`role_can`・`permission_row`・登録上の区分・`roles.rs`・まだ使わない）→§9.669＝置き場の答えの純粋な判定（`storage_calc.rs`・まだ使わない）→§9.670＝共有マスタの錠の純粋な判定（`master_lock.rs`・まだ使わない）→§9.671＝取り込み・押し出しの純粋な判定（`master_sync.rs`・まだ使わない）→§9.672＝書込サイクルのファイルの上（`master_cycle.rs`・場面の表で突き合わせ・まだ使わない）→§9.673＝書込サイクルの口（`/__core/master/*`・`master_service.rs`・まだ Python は呼ばない）→§9.674＝切り替え②③（`master_share.py` は口の呼び手・Python の錠／取り込み／押し出しは消した・テストは口越し・最初の取り込みは起動後の裏の糸・試験表は凍結）→§9.675＝在席の書く側のファイルの上（`presence_write.rs`・場面の表 `presence_write`・まだ呼ばない）→§9.676＝在席の口（`/__core/presence/*`）と切り替え（`presence.py` は口の呼び手・Python の書き手は消した・試験表は凍結）→§9.677＝窓が終わるとき Rust が在席を閉じる→§9.678＝書込ガード・初期モード・PC名の純粋な判定（`access_calc.rs`・試験表 `access_guard`・まだ呼ばない）→§9.808＝アクセスモード・在席・権限・書込の門は全部 Rust（`access_mode.py`・`access_state.py`・`presence.py` は無い）→§9.809＝測定画面の材料（`master_repo.py` と `db_access.cfg()` は無い。残る口は記録の保存・削除、終了）→§9.810＝RNE 抽出（働き手は同じ exe・Python の `atomic_io.py` も無い）。錠・`master_share`・`storage_layout` も残る。`db_mirror` を移したので `db_access` の写す係を呼ぶ口（`mirror_*`）の整理も残る） |
| **P4 マスタ** | 表の群ごと（設備・操業データ・ロール・刃組・帳票・フィルタ・列・アクセス権限・結合） | 群ごとに切り替え・Python の群を消す | 未着手 |
| **P5 予定** | 予定の展開・共有スケジュールの書込サイクル・書込役・見張り・突合・履歴・換算係数 | 1つの単位として切り替え（いちばん危ない段） | 未着手 |
| **P6 残り** | 測定記録・更新の置き場・ショートカット・Excel・RNE（Navigator DLL・64bit） | 全ルートが Rust（Python のルートが 0） | 未着手 |
| **P7 製品の Python の撤去** | `program/sidecar.py`・`program/app.py`・flask・`locate::python()`・`protocol`・Store 版の決まり・`requirements.txt`・`backend/` の空になった束 | 窓が Python を起こさない・`backend/`・`program/` に `.py` が 0 | 未着手 |
| **P8 網と道具** | 製品を直に読む網 83本→`cargo test`／HTTP 越しの Python の網→JS か `cargo test`／`run_all.sh`・`make_fixture.py`・`pick_tests.py`・lint の網→Rust の道具（`cargo xtask` 等）。CI を差し替える | `tests/`・`.github/` から Python が 0 | 未着手（網は製品の移行に引きずられて**少しずつ**移す。移した製品の単位の網はその場で `cargo test` へ） |

**P2 を終えた時点で実測し、続けるかをもう一度決める**（移した行数あたりの日数・影の不一致の出方・exe の大きさ）。

### 移した単位の網の扱い（P8 を最後に回さない）

単位を Rust へ移す変更には、①その単位だけを読む Python の網を `cargo test`（試験表）へ移す ②Python の側を消す ③`tests/pick_tests.py` の対応表を直す、までを含める。製品を直に読む網 83本は、移した単位ぶんだけ毎回減らす。P8 に残るのは「単位に属さない網」（lint・文書の索引・CI・ランナー）だけ。

### 更新の配り方

業務が exe に入るので、版ごとに exe が変わる。`launch::plan()` は版ごとに写す作り（§9.554）なので仕組みは変えない。
P7 で版の中身（`PAYLOAD`）から `backend`・`program/*.py` が外れ、`static`・`templates`・exe になる。

## 5. 物差し（各段の前後で同じ数を測る）

数は `python3 tests/lib/rust_progress.py` が今のコードから出す（写しを持たない）。決まりは網 `test_rustplan.py` が見張る。

| 数 | いま | 目標 |
|---|---|---|
| Python が答えるルート（道×メソッド） | 273 | 0 |
| 影の比較の不一致（単位ごと） | — | 切り替える前に 0 |
| 書き手が2言語にまたがる事実 | 0 | どの時点でも 0 |
| 業務の Python の行数（更新履歴の字を除く） | 48,264 | 0 |
| Python が書く表（書き手の対応表 `docs/RUST_WRITERS.md`） | 51（表の名前が式で決まる書き手 25） | 0 |
| 煙テスト（`--smoke`）の結果・Python だけ／Rust の入口を通す | 184/184・184/184（73秒・87秒） | 変わらない |
| JS の網 236本の結果（通し） | **未計測**（通しは利用者の指示で回す・CLAUDE.md の A） | 変わらない |
| 製品の Python を直に読む網 83本 → `cargo test` へ移した数 | 0／83 | 83／83 |
| 起動〜画面の秒・メモリ・exe の大きさ | **未計測**（Windows の実機で P0 に測る） | 悪くならない |

## 6. 先に分かっている危険

| 危険 | 中身 | 受け方 |
|---|---|---|
| 正規表現 | Rust の `regex` は先読み・後読みを持たない（業務のコードに 4か所）。利用者が書く正規表現はいま Python の `re` で、JS の側は JS の意味 | `fancy-regex` を使うか JS の意味にそろえるかを P1 で決める（`safe_regex` の入れ子の断りは残す・§9.629） |
| 数の丸めと書き方 | Python の `round`（偶数への丸め）・浮動小数の字への直し方・JSON の鍵の順（flask は並べ替える） | 影の比較で最も違いが出る所。丸めの関数を1つにして試験表で固める |
| 日時 | 地方時の素の日時（タイムゾーン無し） | `chrono::NaiveDateTime` で同じ意味にそろえる |
| SQLite | 型の親和性・Python の整数は桁あふれしない | `rusqlite`（同梱の SQLite）。読む型を列ごとに決める |
| 共有のファイル（SMB） | 言語を替えても同じ OS の呼び出し。壊れ方は変わらない | 「共有の写し方の約束」（`docs/SHARED_READ.md`・§9.582）をそのまま移す |
| Navigator の DLL | 64bit（利用者の答え） | exe は 64bit のまま。呼び出しは `#[cfg(windows)]` の層だけ |
| 工数 | 約5万行の書き直し | P2 の後に実測して続けるかを決め直す |

## 7. 移している間の決まり

- **新しい機能**: 移した領域は Rust へ、まだの領域は Python へ足す。**移している最中の単位には足さない**（利用者の判断）。
- **直し**: Python の側で直したら、同じ単位を移すときの試験表へ1行足す（直した事実を移し漏らさない）。
- **網**: JS の網は変えない。Python の網は単位を移すときに `cargo test` へ移し、移したら Python の側を消す。
- push の前の検査（CLAUDE.md の F）は、窓を触るときと同じく `cargo fmt --check`・`cargo clippy`（Windows の的も）・`cargo test`。

## 8. 完了の定義（Python が 0）

次の**全部**が真になったら終わり。数は `python3 tests/lib/rust_progress.py` が出す（写しを持たない）。

1. Python が答えるルート 0（いま 272）・影のルート 0。
2. 業務の Python の行数 0（いま 48,348）・Python が書く表 0（いま 51）。
3. `backend/`・`program/` に `.py` が無い（いま 117 本）。`program/requirements.txt`・flask・`locate::python()`・sidecar の枠・`protocol` の版を消した。
4. `tests/` に Python が無い（いま 121 本・27,278 行）。`run_all.sh` は Rust の道具か最小のシェルが回す。CI（`.github/workflows`）に `python` の段が無い。
5. 窓の exe 1本で起動・更新・共有の読み書き・RNE が動く（Windows の実機で測る: 起動の秒・メモリ・exe の大きさが悪くなっていない）。
6. 文書（`CLAUDE.md`・`.claude/rules/`・決定記録・`docs/ARCHITECTURE.md`）から Python の前提を外した（`.py` を指す行・Store 版の決まり）。
7. 回していない物を言う: JS の網 236本の通しは、各段の終わりに利用者の指示で回す（CLAUDE.md の A）。

## 9. 進み具合（P2 の1つ目の後・2026-12-04）

| 数 | 計画の初め | いま | 目標 |
|---|---|---|---|
| Python が答えるルート | 273 | **263**（物差しの数え方・`rust_progress.py`） | 0 |
| Rust が答える（Serve） | 0 | **11**（`/`・`/api/changelog`・連結 CSS 2本・端末の控えを読む3本・ログ閲覧の読む4本） | 全部 |
| 業務の Python（`backend/`・`program/`・更新履歴の字を除く） | 48,264 行 | 48,140 行（P2 でルートを移した分 138 行減った。Rust へ写した関数の Python の側は呼び手がいるので残っている） | 0 |
| Python のファイル（`backend/`・`program/`） | 117 本 | 117 本（113＋4） | 0 |
| Rust（`desktop/core`＋窓） | — | 5,280 行＋3,036 行 | — |
| 試験表（Python が正の比べ） | 0 | 67 関数・6,430 件（`paths`・`logs`・`mirror`・`mirror_copy` を足した・うち凍結 305 件・§9.647〜§9.650） | 移した関数ぶん |
| 製品を直に読む網 | 83 | 84 | `cargo test` へ 83／83 |
| `tests/` の Python | 121 本 | 121 本 | 0 |

**消せていない Python がある理由**: P1a〜c は「Rust に写して試験表で一致を確かめる」までで、Python の側（`flags.py`・`datetext.py` など）は
まだ呼び手がいるので消していない。呼び手ごと Rust へ移る P2〜P5 の単位で、同時に消す（上の「消すのは移すのと同時」）。
**行数が減らないのは P2 以降**。いま減ったのは「答えるルートの数」と、Python から出した**データ**（資材の並び・更新履歴の本文・起動の段）。

### P2 の前に決めること（P2 の入口で見えた依存）

- 読む先（共有DBの写し・マスタ）の**置き場の答え**（`backend/paths.py`・`db_access.cfg()`・`path_config`・`storage_layout`）を Rust で持つ。
  P3 の中でここだけを先に移し、**読むだけ**の道（`rusqlite` の読み取り専用）で P2 を始める。書き手は P3 の本体まで Python のまま（§3.2）。
- `/api/build` は「Python が起動より後に更新されたか」を答える（`_restart_needed`）。Python が無くなる P7 で意味が変わるので、
  そのとき Rust の版の答えに作り直す（いまは P2 の対象にしない）。
- 版の字（`APP_VERSION`）の置き場: いまは `changelog_data.py` の1行（窓・CI・Python が読む）。P7 で `.py` を消すとき、
  非 Python のファイル（例 `backend/version.txt`）へ移し、窓の `update.rs`・CI・版を置く側（`app_update.rs`）の読み方を同時に替える。
