# 起動時の書込を Rust へ移す設計（P4 の残り・§9.773）

> **訂正（§9.774）: この文書の「5段」は単独では着地できない。3表は後回しにする（利用者の判断）。**
> 段①に着手して分かったこと: パス設定マスタを Rust 専用にすると、Python の起動時（import 時）の道——突合の移行2つ
> （`migrate_finish_join`・`migrate_box_actual_join`・クエリ結合マスタへ書き、パス設定マスタへ目印を書く）——が書けなくなる。
> 移すには**クエリ結合マスタの書き手（`query_join_save` の検証を含む）まで同時に Rust へ移す**か、
> **Python が「準備できた」の前に Rust の口を呼べる道**（窓の通信規約・§9.758 の変更と、HTTP の入口の起動順の待ち）が要る。
> どちらも段①〜④を1つの塊にし、途中では動かせない。**§3.4 は「結合は④」と書いたが、目印の書込が①に要る点を見落としていた。**
> 3表は、起動そのものを Rust へ移す段（P6〜P7）で自然に移る。それまで Python が書き手のままにする（§9.771 の決定記録の判断どおり）。
> 以下は、その段が来たときの下敷きとして残す。

**目的**: パス設定マスタ・データソースマスタ・クエリ結合マスタの書き手を Rust の1か所にする（1つの事実の書き手は1言語）。
この3表は**起動時に Python が書く道**があるため、書き手だけを先に移せなかった（§9.771 の決定記録）。この文書は、
その道を先に Rust へ移す順序と、各段で守ることを決める。**この文書は設計だけで、コードは変えていない。**

## 1. 現状（実物で確かめたこと）

起動時に Python が書く道（`backend/` の実物）:

| 道 | 書く物 | 呼ばれる時 |
| --- | --- | --- |
| `db_access.bootstrap()`＝`seed_data_sources` | データソースマスタの既定2件・種の目印 | `program/app.py` の import 時（Python 起動の最初） |
| 同 `bootstrap()` の旧 `config/local.json` 移行 | パス設定マスタ（`migrate:config/local.json`）・移行の目印 | 同上 |
| `register_actual_folder`＋`adopt_data_source` | データソースマスタに実績の置き場1行・目印・読み先の追加 | `app.py` の import 時 |
| `master_repo.migrate_finish_join`・`migrate_box_actual_join` | クエリ結合マスタ1行ずつ・目印 | 同上 |
| `operation_repo.migrate_legacy_choice_masters`（目印 `_LEGACY_MIGRATED_KEY`） | 旧選択肢マスタ→操業データ選択肢マスタ | 操業データを最初に読むとき |
| `schedule_repo`（`_CONFIG_MIGRATION_MARKER`） | schedule.sqlite3 の設定→パス設定マスタ | 予定の写しを最初に作るとき |
| `demo_seed`（`set_path_config`） | デモの複製の中のパス設定 | デモを作るとき（複製の中だけ） |

起動後に画面から書く道（準備ができたあとなので Rust の口を呼べる）: `routes/path_config.py` の保存と読み先の上書き・
`routes/masters/joins.py` の組み込みの切り替え。

**Python が読む側**は起動時の1回の写し（`_PATH_CONFIG`・`DBS`・`DATA_SOURCES`）で、**書く前でも同じ見え方になる作り**
（種の前は`_DEFAULT_DATA_SOURCES`へ落ち、移す値は`_LEGACY_PATH_UPDATES`で重ねる・§9.329）。ここが設計の支点になる。

## 2. 前提として確かめた事実

- **窓では Rust が親**で、Python を起こす前に Rust のコードが動く（版の確かめ・更新の適用・`Sidecar::spawn`）。
  つまり**Rust が先に書き、そのあとに Python を起こせる**。逆（Python から Rust を呼ぶ）は「準備できた」の後（§9.758・§9.740）。
- **網では Python（5030）と Rust（5029）が並んで起きる**（`tests/run_all.sh`）。順序は保証されないが、上の「書く前でも同じ見え方」
  があるので、Python が先に読んでも結果は変わらない（既定へ落ちる）。**網の側は両方のポートが空くまで待つ**（§9.633）。
- Rust は既に**マスタを読み取り専用で読む**（`master.rs`・§9.652）、**`DBS`を作る**（`datasource.rs`・§9.653）、
  **共有マスタの書込サイクル**を持つ（`master_write`・§9.743）。**書く道具は揃っている**。

## 3. 設計

### 3.1 Rust-first の起動書込（`startup.rs`・新設）

`wavelog_core::startup::run(root, env)` を1つ作り、**冪等**（目印があれば何もしない）にする。順序は Python の今の順と同じ:

1. パス設定マスタの表を用意する（無ければ作る・監査列）
2. データソースマスタの表を用意し、**種（既定2件）**を入れる（目印 `__data_source_seeded__`）
3. 旧 `config/local.json` の値をパス設定マスタへ移す（目印 `__migrated_from_local_json__` 相当・値は`migrate:config/local.json`）
4. 実績の置き場を1行登録する（目印 `ACTUAL_FOLDER_REGISTERED_KEY`・デモでは登録しない）

呼ぶ場所は**2つだけ**: 窓（`desktop/`）は `Sidecar::spawn` の前、`wavelog-serve` は待ち受けの前。**共有マスタへ書くので
`master_write::run` の道（錠・取り直し・押し出し）を通す**。共有を読めない・錠が取れないときは**書かずに起動を続ける**
（Python は今も「書く前でも同じ見え方」で動く）。理由は起動ログへ1行。

### 3.2 口（`/__core/path-config/*`）

起動後に Python が書く道（画面の保存・読み先の上書き・組み込みの切り替え・遅れて走る移行の目印）は、
**Rust の口を呼ぶだけ**にする（`master_repo.core_door`・§9.746〜§9.770 と同じ型）。`routes/path_config.py` の POST 本体（検証の表
`_PATH_CONFIG_*_FIELDS`）は**第2段で Rust へ**移す（Flask の口を消す）。

### 3.3 Python の読み側

`db_access` の `bootstrap()`・`seed_data_sources`・`register_actual_folder`・`set_path_config`・`ensure_path_config_table` は消す。
`adopt_data_source`（起動後に入れた行をこのプロセスでも読めるようにする）は**読み側の道具なので残す**が、呼ぶのは
Rust の書込のあとに Python が行を読み直すときだけにする（3.4）。

### 3.4 起動時の移行（結合・操業データ・予定）

- `migrate_finish_join`・`migrate_box_actual_join` は**クエリ結合マスタへ書く**ので、**結合マスタの書き手（Rust）と同じ段**で
  `startup.rs` の5・6へ移す（結合の「完了突合」「BOX実績」の行を作る・目印を書く）。結合の書き手を先に Rust にしないと移せない。
- `operation_repo` の旧選択肢の移行・`schedule_repo` の旧設定の移行は、**呼ぶ時が遅い**（最初に読むとき）。この2つは
  `startup.rs` へ寄せず、**口を呼ぶ形**（目印を書く所だけ口）に替える。寄せられるなら後の段で寄せる。

## 4. 段（PR）の切り方

| 段 | 内容 | 試験 | 実機で見ること |
| --- | --- | --- | --- |
| ① | `path_config_master.rs`（表の用意・`set`・口）＋`startup.rs` の1〜3（Python は書かず口を呼ぶ・`bootstrap()`は消す） | 凍結した Python 版との突き合わせ（`path_config_oracle.py`）・旧 `local.json` 移行・目印・空の値は行を消す | **窓の初回起動**（種と移行が Python 起動の前に済む）・既存環境の再起動で何も変わらない |
| ② | `routes/path_config.py` の POST（保存・読み先の上書き）を Rust へ | 検証の表（選択肢・整数の下限・未知の鍵）を突き合わせ | 共通設定の保存→再起動待ちの印 |
| ③ | データソースマスタの書き手（登録・更新・削除・実績の置き場）を Rust へ（`startup.rs` の4を含む） | 同上 | データ接続の画面 |
| ④ | クエリ結合マスタの書き手＋ `startup.rs` の5・6（突合の移行） | 同上 | 完了突合が起動直後から効く |
| ⑤ | `operation_repo`・`schedule_repo`・`demo_seed` の呼び口を口へ | `test_demomode` ほか | デモの作成 |

各段は **PR を分け、Windows の CI が緑**になってから次へ進む。**①のあとに実機（窓）で初回起動と更新後の起動を確かめる**
（Python が起きたときにマスタが空・半端でないこと）。

## 5. 守ること・未決

- **書く前でも同じ見え方**を壊さない（Rust が失敗しても起動は続く）。壊すと「起動できない」を新しく作る。
- 共有マスタへの書込は**起動のたびに1回だけ**にし、**目印があれば共有を取り直さない**（起動が遅くならない・実測してから）。
- デモモード（§9.736〜§9.760）は**デモの置き場の中だけ**に書く。`startup::run`は`root`を引数に取り、デモの root なら実績の置き場を登録しない。
- 未決（実機で測る）: 共有が遠い端末で `startup::run` が起動を何秒遅らせるか。測るまでは、目印があるときに共有へ触らない設計で足りるか分からない。
