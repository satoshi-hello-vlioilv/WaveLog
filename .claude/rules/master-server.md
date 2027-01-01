# マスタ（サーバー側）（53件）

索引: [規則の置き場](README.md)｜入口: [CLAUDE.md](../../CLAUDE.md)

`table_def.rs`・設備停止の3階層・既定値のたどり方

行は**守ることだけ**を書いてある。なぜそうなのか・実測値・撤回した案・踏んだ罠は
「くわしく」の先（[`docs/decisions/`](../../docs/decisions/README.md)）にある。
**直す前にその先を開くこと。**「固定する網」は `tests/run_all.sh <名前>` で回す。

| 守ること | 固定する網 | くわしく |
| --- | --- | --- |
| 「表示順」を読むのは`datasource::order_of()`の1か所。読めなければ先頭に並べ、行も読み先も捨てない | `test_parity.rs` | [§9.899](../../docs/decisions/9.899.md) |
| テーブル生データは、数の列へ数として読めない字を入れない（`refuse_text_in_numbers()`） | `test_rawmaster.rs` | [§9.899](../../docs/decisions/9.899.md) |
| 「分」を書く口は`master_http::minutes_of()`の1か所で検める。読む側は、読めない分を「決めていない」と読む | `test_stopmaster.rs` | [§9.898](../../docs/decisions/9.898.md) |
| テーブル生データの6本と表の扱いの定数は Rust の`master_tables.rs`の1か所。消せる表は`RETIRED`だけ | `test_rawmaster.rs`・`test_modeguard.rs` | [§9.778](../../docs/decisions/9.778.md) |
| アクセス権限マスタの一覧も書く口も Rust の`access_master.rs`の1か所（Flask の口は無い）。権限を読む側は表も列も足さない | `test_accessmaster.rs`・`test_roleperm.rs` | [§9.764](../../docs/decisions/9.764.md)・[§9.787](../../docs/decisions/9.787.md) |
| 設備・ロール・選択肢の親子は、画面へ答える一覧も語彙も書き手のモジュールが持つ（読む側を別に作らない） | `test_parity.rs`・`test_eqmaster.rs` | [§9.782](../../docs/decisions/9.782.md) |
| 設備マスタを書くのは Rust の`equipment_master.rs`の1か所（改名の連動・整え方も）。使っているデータがあれば、消す前に内訳を返す | `test_eqmaster.rs`・`test_strictstart.rs` | [§9.754](../../docs/decisions/9.754.md)・[§9.787](../../docs/decisions/9.787.md) |
| ダッシュボードの組みは Rust の`dash_layout.rs`（中身）・`dash_store.rs`（置き場）の1か所 | `test_dashapi.rs`・`test_parity.rs`・`test_equipgroupui.js` | [§9.752](../../docs/decisions/9.752.md)・[§9.795](../../docs/decisions/9.795.md) |
| 稼働カレンダー・負荷率上書き・勤務体系の5表と、設定系の表の用意・引き継ぎを書くのは Rust の`config_master.rs` | `test_cfgmaster.rs`・`test_workdate.rs` | [§9.751](../../docs/decisions/9.751.md) |
| 設備停止・行表示・勤務体系・稼働カレンダーを画面へ答える GET 7本は Rust の`stop_read.rs`の1か所。読めないを「0件」にしない | `test_parity.rs`・`test_cfgmaster.rs` | [§9.781](../../docs/decisions/9.781.md) |
| 設備停止の4表（停止内容・分類・内訳・挿入条件）を書くのは Rust の`stop_master.rs`／`stop_rules.rs` | `test_stopmaster.rs` | [§9.750](../../docs/decisions/9.750.md) |
| 設備停止時間マスタを書くのは Rust の`stop_minutes.rs`の1か所。表が無いあいだは種を読み取り専用で返す | `test_stopmin.rs` | [§9.749](../../docs/decisions/9.749.md) |
| 行表示マスタを書くのは Rust の`row_style.rs`の1か所。題名の見せ方の語彙もここが持つ | `test_rowstyle.rs`・`test_modeguard.rs` | [§9.748](../../docs/decisions/9.748.md) |
| ロールマスタを書くのは Rust の`roll.rs`の1か所（Excel の取り込みも）。書く口の道具は`master_http.rs`の1か所 | `test_rollio.rs`・`test_roll.js` | [§9.747](../../docs/decisions/9.747.md) |
| 選択肢リンクマスタを書くのは Rust の`choice_link.rs`の1か所。1段だけ・子で一意 | `test_choicelink.rs` | [§9.746](../../docs/decisions/9.746.md) |
| マスタ1表の列定義は Rust の`table_def.rs`の1か所（表ごとに SQL を手で書かない）。試験表は凍結 | `test_parity.rs` | [§9.742](../../docs/decisions/9.742.md)・[§9.799](../../docs/decisions/9.799.md) |
| 現場段取りの対象設備も改名に追従する（`equipment_name_references()`）。画面の比べ方はサーバーと同じ NFKC＋大文字 | `test_fieldreorder.rs`・`test_strictreorder.js` | [§9.606](../../docs/decisions/9.606.md) |
| 専用の画面が持つ表は`COVERED_BY`へ（同じ呼び名を2つ出さない）。内部データの列の見せ方は`column_views()`（対応表の`views`） | `test_mmlist.js` | [§9.599](../../docs/decisions/9.599.md) |
| 設備停止の挿入条件は`設備停止挿入条件マスタ`（停止内容ごとの判定表）。列の群は`stop_rules.rs`の1箇所、整えるのは`rule_cells.rs` | `test_stoprule.rs` | [§9.588](../../docs/decisions/9.588.md) |
| 挿入条件の行は式（`[式]`・`[前.列]`／`[後.列]`）と組み立て（`[組立JSON]`）を持てる。式の行はセルの条件を持たない | `test_stoprule.rs` | [§9.590](../../docs/decisions/9.590.md) |
| 運用モードは設備ごと（`[運用モード]`・空欄＝通常）。読むのは`read_equipment_run_mode()`、語彙は`RUN_MODES`の1箇所 | `test_strictstart.rs`・`test_strictmode.js` | [§9.588](../../docs/decisions/9.588.md) |
| 換算係数の因子の呼び名と単位は Rust の`load_factor.rs`の`FACTOR_LABELS`の1箇所（英字のキーを出さない） | `test_lfui.js` | [§9.543](../../docs/decisions/9.543.md) |
| 外したら何が起き何が残るかはサーバーの語彙（`equipment_master.rs`の`FEATURES`・`MEASURE_OFF`）。画面へ写さない | `test_equse.js` | [§9.542](../../docs/decisions/9.542.md) |
| 端末ができることは`access_master.rs`の`capabilities()`の1箇所（既存の判定を掛け合わせるだけ）。書込は編集可能モードだけ | `test_parity.rs`・`test_accessmaster.rs` | [§9.538](../../docs/decisions/9.538.md) |
| 見張りは同じファイルの`watch()`（できる端末の台数・1台以下を名指し）。登録の無い端末は数えない | `test_parity.rs` | [§9.538](../../docs/decisions/9.538.md) |
| 表示列の編集はアクセス権限マスタの1列（3段・既定は編集可）。判定は`column_edit_check()`の1箇所・帳票の紙には掛けない | `test_roleperm.rs`・`test_roleui.js` | [§9.512](../../docs/decisions/9.512.md) |
| 表示列の編集は**マスタ編集と別の軸**。画面は列レイアウトの応答（対象ごとの`canEditOwnColumns`／`canEditCommonColumns`）を読むだけ | `test_roleui.js` | [§9.512](../../docs/decisions/9.512.md) |
| 設備停止は3階層（分類→停止内容→内訳）。**内訳は名称を割らない**（集計は名称で束ねる） | `test_stopmaster.rs` | [§9.389](../../docs/decisions/9.389.md) |
| 停止内容の複製は**内訳の木ごと**写す。写しの名前を数えるのは`stop_reason_copy_name()`の1箇所 | `test_scstop.js` | [§9.400](../../docs/decisions/9.400.md) |
| 最初から選ばれる内訳は`stop_read.rs`の`default_subs()`の1箇所（①1件ならそれ ②`[既定]`の印 ③無し） | `test_stopmaster.rs` | [§9.397](../../docs/decisions/9.397.md) |
| `[既定]`は兄弟のうち1つだけ。立てるとき兄弟を降ろす。**送らない鍵は触らない** | `test_stopmaster.rs` | [§9.397](../../docs/decisions/9.397.md) |
| `stop_sub_upsert()`の`standard_minutes`は**渡した値をそのまま書く**（省くと消える） | `test_stopmaster.rs` | [§9.397](../../docs/decisions/9.397.md) |
| 内訳の下はもう1段だけ（**深さは2段まで**）。親なしは`0`——`NULL`にするとUNIQUEが1件も止めない | `test_stopmaster.rs` | [§9.390](../../docs/decisions/9.390.md) |
| 内訳の並びは「親 → その子」をサーバーが作る。親を消すと**子も消える**。数えるのは1段目だけ | `test_stopmaster.rs` | [§9.390](../../docs/decisions/9.390.md) |
| 既定の分は「2段目 → 1段目 → 停止内容 → 無し」の4段。たどるのは画面の`stopDefaultMinutesInfo()`の1箇所 | `test_stopflow.js` | [§9.390](../../docs/decisions/9.390.md) |
| 時間マスタが持つのは「分」だけ。スライダーの両端は**選択肢そのもの**から作る | `test_stopmin.rs` | [§9.389](../../docs/decisions/9.389.md) |
| 既定の分は「サブ → 親 → 無し」の3段。空欄を0にしない | `test_stopflow.js` | [§9.389](../../docs/decisions/9.389.md) |
| エラーを捨てるときは理由を1行残す。黙って捨てない | `test_quietlint.rs` | [§9.328](../../docs/decisions/9.328.md) |
| 測定画面から選択肢マスタへ足せる。既定は足せない | `test_opinline.js` | [§9.323](../../docs/decisions/9.323-1.md) |
| 設備の有効・無効は「機能ごと」。保存値は「使わない機能」 | `test_eqfeature.js` | [§9.132](../../docs/decisions/9.132.md) |
| 入力内容も設備ごとに出し分ける。保存値は「使わない入力内容」・**すべては外せない**（400で断り、行き先まで言う） | `test_measitems.js` | [§9.392](../../docs/decisions/9.392.md) |
| 移行済みの旧マスタは「無ければ作らない」 | `test_rawmaster.rs` | [§9.255](../../docs/decisions/9.255.md) |
| 設備マスタは表が主役・修正はモーダル | — | [§9.250](../../docs/decisions/9.250.md) |
| 既定の品質データ結合は解除できる | — | [§9.194](../../docs/decisions/9.194.md) |
| `.mm-field`の中のチェックボックスに幅を与えないこと | `test_shift.js`・`test_workable.js` | [§9.197](../../docs/decisions/9.197.md) |
| `optionFill()`は候補に無い現在値を黙って捨てる | — | [§9.204](../../docs/decisions/9.204.md) |
| マスタの群は「その画面で何をするか」で分ける。群の中は決める順 | `test_master.js`・`test_mmtable.js` | [§9.264](../../docs/decisions/9.264.md) |
| 説明文の`**強調**`は`hintHtml()`を通す（逃がしてから印を変える） | — | [§9.222](../../docs/decisions/9.222.md) |
| 組み込みの入力欄も、見出しはマスタの項目名で書き換える | `test_oppad.js` | [§9.228](../../docs/decisions/9.228.md) |
| 群は「列でも区切れる」 | — | [§9.226](../../docs/decisions/9.226.md) |
| 設備名を持つマスタを増やしたら、改名連動の一覧へ足す | `test_opchoice.js` | [§9.221](../../docs/decisions/9.221.md) |
| 設備停止マスタの`[設備名]`は「対象設備」 | `test_stopeq.js` | [決まり](../../docs/decisions/rules-misc.md) |
| ③「記録した値」は操業データ項目マスタが決める | `test_recvalues.js` | [§9.242](../../docs/decisions/9.242.md) |
