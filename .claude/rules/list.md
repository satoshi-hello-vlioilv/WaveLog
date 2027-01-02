# 一覧と列（211件）

索引: [規則の置き場](README.md)｜入口: [CLAUDE.md](../../CLAUDE.md)

`list-view.js`・列レイアウトマスタ・フィルタ・仮想行

行は**守ることだけ**を書いてある。なぜそうなのか・実測値・撤回した案・踏んだ罠は
「くわしく」の先（[`docs/decisions/`](../../docs/decisions/README.md)）にある。
**直す前にその先を開くこと。**「固定する網」は `tests/run_all.sh <名前>` で回す。

| 守ること | 固定する網 | くわしく |
| --- | --- | --- |
| 一覧の読み直し（`load()`）の失敗は表の場所で言い、前の行も件数も残さない。頼んでいない読み直しの失敗では消さない | `test_listmiss.js` | [§9.914](../../docs/decisions/9.914.md) |
| 登録した結合・表示ルールを一瞬読めないときは前に読めた物で答える（`known_definitions()`・`known()`）。1度も読めなければ理由を言う | `test_qjoin.rs` | [§9.910](../../docs/decisions/9.910.md) |
| データ一覧の帯で譲るのは検索欄（`flex`の基準の幅を小さく取る）。知らせのボタンが出ても一覧の上端を動かさない | `test_reckeepview.js` | [§9.870](../../docs/decisions/9.870.md) |
| データ一覧の仕上げ（下の帯・件数・上の入口）は`finishRecordList()`の1か所。0件でも必ず通す | `test_reckeepview.js` | [§9.869](../../docs/decisions/9.869.md) |
| 失敗した読み込みをその場で頼み直さない（間をあける・`retryPresets()`）。「いつも適用」が当たっていないおそれは字で言う | `test_readfail.js` | [§9.857](../../docs/decisions/9.857.md) |
| 設定を読めなかったことを「空」と覚えない（次に読み直す）。読めていない設定の上には保存せず、編集の窓も開かない（`refuseUnread()`） | `test_readfail.js` | [§9.854](../../docs/decisions/9.854.md) |
| 画面を切り替えずに一覧を読むときは`selectDb(…,{inside:true})`と呼ぶたびに言う。元データと表は一緒に替える | `test_listswitch.js` | [§9.852](../../docs/decisions/9.852.md) |
| クエリ結合の一覧・札の語彙・保存前の下見は Rust の`join_master.rs`、書くのは`join_write.rs`の1か所ずつ | `test_parity.rs`・`test_finishjoin.rs`・`test_qjoinui.js` | [§9.786](../../docs/decisions/9.786.md)・[§9.804](../../docs/decisions/9.804.md) |
| 品質データ分析・接続の診断・結合の下調べは Rust の`quality_analysis.rs`／`source_read.rs`。読む先は`tables::cfg()`の写し | `test_parity.rs`・`test_tablequery.rs` | [§9.785](../../docs/decisions/9.785.md) |
| 列の見せ方・フィルタ・行間を読む GET 8本は Rust の`list_read.rs`の1か所。名前を付けて残す表だけ、読む前に用意する | `test_listread.rs`・`test_parity.rs` | [§9.780](../../docs/decisions/9.780.md) |
| 列レイアウト2表を書くのは Rust の`column_layout.rs`の1か所。Flask の口は無い | `test_columnlayout.rs`・`test_colscope.rs` | [§9.770](../../docs/decisions/9.770.md) |
| 作業スケジュールの表示の2表（列表示・内容表示）を書くのは Rust の`schedule_display.rs`の1か所。Flask の口は無い | `test_schedisplay.rs`・`test_roleperm.rs` | [§9.769](../../docs/decisions/9.769.md) |
| 列プリセット3口・表示ルール2口・2表を書くのは Rust の`column_prefs.rs`の1か所。Flask の口は無い | `test_columnprefs.rs`・`test_displayrule.rs` | [§9.768](../../docs/decisions/9.768.md) |
| 保存したフィルタ7口・その人の印・2表を書くのは Rust の`filter_preset.rs`の1か所。Flask の口は無い | `test_filterpreset.rs`・`test_filtersaved.rs` | [§9.767](../../docs/decisions/9.767.md) |
| ソートプリセット3口と一覧表示設定の保存を書くのは Rust の`list_prefs.rs`の1か所。Flask の口は無い | `test_listprefs.rs`・`test_colsort.js` | [§9.766](../../docs/decisions/9.766.md) |
| 一覧の行を返す GET /api/table は Rust（`tableview.rs`・並べ替えが失敗しても一覧は出す）。試験表は凍結 | `test_parity.rs` | [§9.659](../../docs/decisions/9.659.md) |
| 一覧の Excel 出力 POST /api/table/export-xlsx は Rust（`xlsx.rs`・全モードで出せる）。試験表は凍結 | `test_xlsxexport.rs`・`test_parity.rs` | [§9.660](../../docs/decisions/9.660.md) |
| クエリ結合の読む側は Rust の`query_join.rs`（外の答えは`Sources`の1つの口）。試験表は凍結 | `test_parity.rs` | [§9.658](../../docs/decisions/9.658.md) |
| 列ごとの並べ替えの2段引き・表示ルールの読み出しは`tabledata.rs`・`display_rules.rs`。試験表は凍結 | `test_parity.rs` | [§9.657](../../docs/decisions/9.657.md)・[§9.812](../../docs/decisions/9.812.md) |
| 測定実績の列は使い方の順（基本→測定画面で入れた項目→作った値→仕掛の写し）。群の使い方は`actuals_read.rs`の`group_use()`の1箇所 | `test_acinput.js` | [§9.630](../../docs/decisions/9.630.md) |
| 測定実績は横に送っても留める列を持たない。行の箱は列の合計の幅、列幅は`WL.list.estimateColumnWidth`の1箇所 | `test_aclayout.js`・`test_acinput.js` | [§9.631](../../docs/decisions/9.631.md) |
| 測定実績の作業開始・終了は記録の打刻、無いほうだけ予定の行の実績（`with_plan_times()`）。値が無くても外さない | `test_actimes.rs`・`test_aclayout.js` | [§9.631](../../docs/decisions/9.631.md) |
| 測定実績の行・記録の値の道・候補は Rust の`actuals_read.rs`の1か所。値が出るかの網は置いた値を分母に | `test_actimes.rs`・`test_aclayout.js`・`test_parity.rs` | [§9.631](../../docs/decisions/9.631.md)・[§9.794](../../docs/decisions/9.794.md) |
| 【§9.631で固定を外した】測定画面で入れた項目は既定で全部出す（期間に値の無い列は「出す ▸」の1押し） | `test_acinput.js` | [§9.630](../../docs/decisions/9.630.md) |
| 測定実績の並べ替えは見出しを押す（既定は作業開始の古い順・端末に覚える）。数の列は揃えの道具へ「数」と渡して右寄せ | `test_acinput.js` | [§9.630](../../docs/decisions/9.630.md) |
| 測定実績の帳票は行を2回押す（操作の列は既定で出さない）。行を押すと選ぶ | `test_actuals.js` | [§9.630](../../docs/decisions/9.630.md) |
| 利用者の正規表現は入れ子の繰り返しを断る（`safe_regex.rs`と`WL.formula.safeRegExp()`の同じ決まり）。素のまま照合しない | `test_saferegex.rs` | [§9.629](../../docs/decisions/9.629.md) |
| 狭い器の帯は2段（検索｜フィルタ ▾｜道具・見せ方 ▾／件数の札 ▾｜元データ｜遅い｜ページ）。条件の札・伏せる・結合は面へ本物を貸す | `test_listbarrows.js` | [§9.617](../../docs/decisions/9.617.md) |
| 入らないときは畳まずに詰める（`fitBars()`の1箇所・段ごとの詰める順）。1段目は2段目の出入りで動かない | `test_listbarrows.js` | [§9.617](../../docs/decisions/9.617.md) |
| 「フィルタ ▾」は条件の数と変更あり、件数の札は伏せの数を言う（同じ場所）。遅いは「遅い 2.6秒」の字・押すと内訳 | `test_listbarrows.js`・`test_listcache.js` | [§9.617](../../docs/decisions/9.617.md) |
| 帯の1段目＝絞る道具（一覧を検索→フィルタ ▾→＋ 条件・席は動かない）、2段目＝効いている物（条件の札→すべて外す→変更あり｜上書き保存 ▾）。札の行は自分の中で折り返す | `test_filtersavedui.js` | [§9.614](../../docs/decisions/9.614.md) |
| 条件を作る入口は列の値の一覧の1つ（`openColumnPop()`・見出しの ▼／＋ 条件／札）。値はほかの絞り込みに当たる行で数え、件数を添える | `test_filtersavedui.js`・`test_listtools.rs` | [§9.614](../../docs/decisions/9.614.md) |
| 値のチェックは**した操作のまま**持つ（全部から外した＝`not_in`・すべて選ぶを外して選んだ＝`in`）。数の少ないほうへ持ち替えない | `test_filtersavedui.js` | [§9.614](../../docs/decisions/9.614.md) |
| 保存したフィルタとの差は`diffState()`の1箇所（帯の「変更あり」・札の 足した／変えた／外した・面の札）。外した札を押すと戻る | `test_filtersavedui.js` | [§9.614](../../docs/decisions/9.614.md) |
| 保存したフィルタは名前＋条件の1行。前の組み合わせは読むとき条件へ展開（`expand_members()`）・直す口は`/update` | `test_filtersaved.rs` | [§9.614](../../docs/decisions/9.614.md) |
| 保存したフィルタを直す・書き出す・取り込むは確認の窓の1枚（`confirmModal({wide})`）。窓の上の値の一覧は窓より手前（`.is-over-modal`） | `test_filter.js`・`test_filterio.js` | [§9.614](../../docs/decisions/9.614.md) |
| 見出しの ▼ は右端に固定の席（`HEAD_FUNNEL_EM`・字が切れても残る）。いつも薄く出し、乗せる・焦点で濃く、絞っている列は塗る | `test_filtersavedui.js` | [§9.614](../../docs/decisions/9.614.md) |
| 帯の押す物は LotScope と同じ 30px・13.5px。狭い器でも縮めず、入らないぶんは入口を畳む（`.lt-fold`）。検索欄は 22em まで | `test_filterbarui.js` | [§9.612](../../docs/decisions/9.612.md) |
| 【§9.614で改めた】条件は帯の札。0件の案内・すべて外すは同じ顔ぶれ（`WL.list.narrowingItems()`）。件数は「n件 / 全 N件」 | `test_filterbarui.js` | [§9.612](../../docs/decisions/9.612.md) |
| この表に無い列の条件は黙って捨てず`filtersIgnored`で返し、条件の面が「効いていない」と言う | `test_filterbarui.js` | [§9.612](../../docs/decisions/9.612.md) |
| スケジュールの仕掛一覧の条件は「仕掛一覧と同じ」につなげる（`presetMode()`の1箇所・切り替えは「フィルタ ▾」の面・つないでいる間は帯の札が名乗る・§9.614） | `test_filterbarui.js` | [§9.612](../../docs/decisions/9.612.md) |
| 完了突合が予定へ残す値は`take_of()`の1箇所（時刻だけ／選んだ列も／すべて）。作業時間の列は外せない（`take_columns()`がいつも足す） | `test_boxactual.rs`・`test_qjoinui.js` | [§9.605](../../docs/decisions/9.605.md) |
| 相手が設備ごとのファイルの「一覧に足す」行は`definition_issue()`が名指し、仕掛一覧は当てない（毎回のエラーにしない） | `test_boxactual.rs` | [§9.605](../../docs/decisions/9.605.md) |
| 完了突合の窓の右は流れの図（作業スケジュールの予定→探す→完了→作業時間→残す）。欄に入ると同じ節が光る（`data-qj-jump-to`＝`data-qj-node`） | `test_qjoinui.js` | [§9.605](../../docs/decisions/9.605.md) |
| 完了突合の窓は決める順の4節＋右に「いまの設定」の文（札で欄へ）と「いまの予定で試す」。用途で変わる字は`QJ_WORDS`の1箇所 | `test_qjoinui.js` | [§9.596](../../docs/decisions/9.596.md) |
| 完了突合の②は（§9.596で③から）「いつ完了にするか」の札＋開始→終了の列＋見本の箱。数えるのは`probe_finish`（重なりはファイルごと） | `test_qjoinui.js`・`test_boxactual.rs` | [§9.595](../../docs/decisions/9.595.md) |
| 自動の幅の見積りは描かずに数える。半角は書体で測った表（`calibrateCharEm()`）、余白は計算済みのpx（`gridMetrics()`） | `test_listperf.js` | [§9.594](../../docs/decisions/9.594.md) |
| 【§9.614で改めた】帯は1段目＝絞る（検索→フィルタ ▾→変えたことの扱い→スライサー→色付け）｜見せ方、2段目＝状態（件数→条件の札）｜拡大・ページ | `test_listtoolsui.js`・`test_listbar.js` | [§9.591](../../docs/decisions/9.591.md) |
| スライサー・色付けの数はサーバーが一覧と同じ絞り込み（`_table_where`）の全件で数える。スライサーは自分の列を外す | `test_listtools.rs` | [§9.591](../../docs/decisions/9.591.md) |
| スライサーの値は`filters`へ`in`で足すだけ（絞り込みの条件・表示の設定のファイルに焼き付けない） | `test_listtoolsui.js` | [§9.591](../../docs/decisions/9.591.md) |
| 並びは 帯→スライサーの面→一覧（帯の席は`listToolbarHome()`の1箇所）。描き直しで帯を動かさない | `test_listtoolsui.js` | [§9.828](../../docs/decisions/9.828.md) |
| 一覧の拡大は表に`zoom`（60〜200%・この窓のあいだ）。空行は拡大前の高さ。並べた狭い器では拡大しない | `test_listtoolsui.js` | [§9.591](../../docs/decisions/9.591.md) |
| Excel に出力は一覧と同じ見え方（`WL.list.exportTable()`）を絞った全件で。保存は`saveBlob()` | `test_listtoolsui.js` | [§9.591](../../docs/decisions/9.591.md) |
| 数の読み方は`WL.formula`の2つ（looseNum／strictNum）・サーバーは`num_of()`。字の全体だけ・3桁区切りは正しい位置だけ | `test_formula.js`・`test_displayrule.rs` | [§9.581](../../docs/decisions/9.581.md) |
| 大小は空欄を比べない（`ordered()`）。式を使う表示ルールはサーバーで表示の値の並べ替えをしない | `test_formula.js`・`test_displayrule.rs` | [§9.581](../../docs/decisions/9.581.md) |
| 表示ルールの行の中は「かつ／または」と**かっこ（2段まで）**。組の答えは`groupsOf()`／`rule_groups()`の1組 | `test_colrule.js`・`test_displayrule.rs` | [§9.523](../../docs/decisions/9.523.md) |
| 「品質データを出していたか」は**画面の印（`qa-mode`）そのもの**から読む。別の控えを持たない（一覧の`exit`は印しか外さない） | `test_flows.js` | [§9.523](../../docs/decisions/9.523.md) |
| 列の設定を開いたら絞り込みは全部外す（`clearFilters()`の1箇所）。列名で絞る間は「絞り込み中」と字で言う | `test_lcpanel.js` | [§9.490](../../docs/decisions/9.490.md) |
| 元データの列も作り方の式を持てる。**計算列＝式を持ち画面のデータに無い名前**（口の`isData`） | `test_colsrcfx.js` | [§9.489](../../docs/decisions/9.489.md) |
| 行のその列の値は`WL.cellFormat.rawOf()`の1本（式があれば式の結果）。専用の描き方の列も式を通す | `test_colsrcfx.js` | [§9.489](../../docs/decisions/9.489.md) |
| 並べ替えを持たない表（`sort:false`）でも④の段は出し、**理由を1文**書く（口の`sortOff`）。黙って消さない | `test_sctimecols.js` | [§9.484](../../docs/decisions/9.484.md) |
| 列の設定パネルで列の生の値に答えるのは`rawOfDraft()`の1箇所（式の列は下書きの式）。口の`valueOf`は式を知らない | `test_colpreset.js` | [§9.483](../../docs/decisions/9.483.md) |
| 帯は**1面1サイズ**——字・押す物の高さ・角丸は置き場（`--lt-h`／`--lt-fs`）の1つ。差は太さと濃さ。狭い器は置き場の値だけ宣言し直す | `test_listbar.js` | [§9.505](../../docs/decisions/9.505.md) |
| 【§9.614で改めた】帯の並びは左に**絞り込む**（一覧を検索→フィルタ ▾）、右端に**見せ方**（表示列→表の見せ方）。群は近さで分ける | `test_listbar.js` | [§9.505](../../docs/decisions/9.505.md) |
| 【§9.614で撤回】条件の数は「条件 N」・条件の操作は「条件」の面の1つ（条件は帯の札・作るのは列の値の一覧） | `test_filter.js` | [§9.505](../../docs/decisions/9.505.md) |
| 一覧から開く面は**字1種**（見出し800／項目700／説明400で薄く）。余白は動かさない（高さは中身なり・§9.449）。字は器でなく中身へ当てる | `test_listbar.js`・`test_popmenu.js` | [§9.505](../../docs/decisions/9.505.md) |
| 「一覧を検索」は帯の先頭（ヘッダーに置かない——一覧の無い画面に出て、打っても何も起きなかった） | `test_filter.js` | [§9.505](../../docs/decisions/9.505.md) |
| 一覧の検索欄は**4つとも`.lt-search`の1つ**（仕掛・品質・データ一覧・測定実績）。欄の中の ✕ で消す（「検索解除」のボタンを並べない） | `test_reccols.js`・`test_actuals.js`・`test_listbar.js` | [§9.507](../../docs/decisions/9.507.md) |
| 件数は「全 N件」、絞ったら「n件 / 全 N件」（データ一覧は`recordCountText()`の1箇所）。「件」は行の数だけ | `test_reccols.js` | [§9.507](../../docs/decisions/9.507.md) |
| データ一覧は操作の列を持たない。行を押して1件選び、操作は下の帯（`renderRecordActionBar()`の1箇所）が出す | `test_reccols.js`・`test_recdel.js` | [§9.558](../../docs/decisions/9.558.md) |
| データ一覧の器は残りの高さを全部使う（`flex:1`）。横のスクロールバーは器の一番下＝帯の真上（測定実績と同じ） | `test_reccols.js` | [§9.558](../../docs/decisions/9.558.md) |
| 1つだけ選ぶ切り替え（段・24／48時間・期間の札）は**帯の切り替えの部品**の1つ（85-headerbar.css）。寸法を役割の表と2箇所で持たない | `test_csslint.rs`・`test_scale.js` | [§9.507](../../docs/decisions/9.507.md) |
| 【§9.505で改めた】表示列は**帯に直に**（`#listColumnBtn`・印つき）。パネルの名前は「表の見せ方」で、行は字も欄も1つの大きさ | `test_listbar.js` | [§9.476](../../docs/decisions/9.476.md) |
| 表示列の入口はどの画面でも`fa-table-columns`の印。パネルの規則は`.lt-view-panel`で名乗る | `test_listbar.js` | [§9.476](../../docs/decisions/9.476.md) |
| 表示ルールの左辺が式なら`formula`（式が真なら）。比べ方と右辺は出さない | `test_colrule.js`・`test_displayrule.rs` | [§9.474](../../docs/decisions/9.474.md) |
| 条件が見る列の値は**ルールごと**（元のデータ／表示の値）。答えは`WL.cellFormat.ruleRow()`の1箇所 | `test_colrule.js` | [§9.474](../../docs/decisions/9.474.md) |
| 列の見え方は画面が`view`で渡す（key/calc/raw/format/rule）。**式の列は元のデータでも式の結果** | `test_colrule.js` | [§9.474](../../docs/decisions/9.474.md) |
| 行に全列が載る画面の見え方は`WL.cellFormat.viewOf(target)`の1本。`cell()`は必ず`view`を渡す | `test_colrule.js` | [§9.479](../../docs/decisions/9.479.md) |
| ルール→式は`WL.displayRules.toFormula()`の1箇所（評価と同じ意味）。式にできない物は`notes`で言う | `test_colrule.js` | [§9.474](../../docs/decisions/9.474.md) |
| 表示ルールの比べ方は式の`cmp()`の1本（数を緩く読む）。判定も変換した式もこれを通す | `test_colrule.js`・`test_formula.js` | [§9.477](../../docs/decisions/9.477.md) |
| 式の候補は`WL.formula.suggest()`の1つ（焦点は入力欄のまま）。関数の顔ぶれは`sigs` | `test_formula.js`・`test_colrule.js` | [§9.474](../../docs/decisions/9.474.md) |
| 表示ルールの窓は2ペイン（左3割＝試した結果）。条件は同じ格子で、高さは`--ctl-h-sm` | `test_colrule.js` | [§9.474](../../docs/decisions/9.474.md) |
| 一覧の帯は**2段**（1段目＝すぐ使う操作・2段目＝常に見る状態）。決めたら触らない設定は「☰ 表示」のパネル | `test_listbar.js` | [§9.468](../../docs/decisions/9.468.md) |
| 開いた絞り込みの窓は**その場で閉じる**（✕・Escはバーぜんたい・同時に1つ）。開いたら押せる最初の欄へ焦点 | `test_filter.js` | [§9.468](../../docs/decisions/9.468.md) |
| **1回のEscで閉じるのは1枚**。閉じた層は`preventDefault`で名乗り、外側は`defaultPrevented`で止まる | `test_listbar.js`・`test_dbequip.js` | [§9.471](../../docs/decisions/9.471.md) |
| 網が表示列・表示件数・並びを触るときは`W.listView(page)`で「☰ 表示」を開いてから（人と同じ道） | `test_listbar.js` | [§9.468](../../docs/decisions/9.468.md) |
| 名前→列は`WL.columnLayout.keyByName()`の1箇所（元の名前→表示名→別名）。表示名を付けても元の名前で引ける | `test_colrule.js`・`test_sctimecols.js` | [§9.464](../../docs/decisions/9.464.md) |
| 文字列の抽出・変換は`WL.formula`の関数（mid・extract・replace…）。正規表現は書いている最中に断る | `test_formula.js` | [§9.464](../../docs/decisions/9.464.md) |
| 条件の片側に式（`kind:'calc'`）、表示値は`=`で始めると式。式が見る列も`columnsUsed()`に数える | `test_colrule.js`・`test_displayrule.rs` | [§9.464](../../docs/decisions/9.464.md) |
| 屑幅の式は`WL.split.scrapWidths()`の1箇所（片耳＝両耳合計÷2）。読めない値は`null`で0にしない | `test_scscrap.js` | [§9.389](../../docs/decisions/9.389.md) |
| スケジュールの固定列は`SC_COL_BEFORE`／`SC_COL_AFTER`のどちらかに必ず載せる（載せ忘れると選べない列になる） | `test_scscrap.js` | [§9.389](../../docs/decisions/9.389.md) |
| 一覧を描き直すときはスクロール位置を`renderGrid()`の入口で控える（戻すのは並べ終えてから） | `test_scpick.js` | [§9.357](../../docs/decisions/9.357.md) |
| 仕掛一覧から伏せるロットは`WL.scheduleView.hiddenLotSet()`の1箇所が答える | `test_wipgone.js` | [§9.368](../../docs/decisions/9.368.md) |
| 一覧のJS（`list-view.js`）は閉じてある。外から呼ぶのは`WL.list`の19個。`typeof`の判定も名前空間で書く | `test_eslint.rs` | [§9.355](../../docs/decisions/9.355.md) |
| 条件を足す入口はボタン。検索欄の顔をした器を同時に2つ出さない | `test_filter.js` | [§9.345](../../docs/decisions/9.345.md) |
| 読み込みの秒数は**遅いときだけ**出す。「遅い」の答えは`WL.slowLoadMs`の1箇所。チップを消しても内訳の入口は残す | `test_listcache.js` | [§9.340](../../docs/decisions/9.340.md) |
| 関数の定義は1箇所 | `test_patchlint.rs` | [§9.96](../../docs/decisions/9.96.md) |
| どの列を出すかはサーバーが決めない | — | [§9.165](../../docs/decisions/9.165.md) |
| 一覧の描画で「ブラウザに測らせない・一度に渡さない」 | `test_listperf.js` | [§9.94](../../docs/decisions/9.94.md) |
| 一覧は「横に見えている列」しか本文を作らない | `test_listperf.js` | [§9.104](../../docs/decisions/9.104.md) |
| `#grid th`の`position:sticky`を詳細度で打ち消さないこと | `test_gridhead.js` | [§9.104](../../docs/decisions/9.104.md) |
| 一覧の見せ方（`列レイアウトマスタ`／`一覧表示設定マスタ`）は全置換 | `test_colformat.js`・`test_collayout.js`・`test_colrule.js`・`test_colsort.js`・`test_displayrule.rs` | [§9.88](../../docs/decisions/9.88.md) |
| 列の見せ方は「みんなと同じ／自分だけ」を一覧ごと・人ごとに選べる | `test_colscope.rs`・`test_colscopeui.js` | [§9.259](../../docs/decisions/9.259.md) |
| 列の設定パネルは触った結果をそのまま一覧へ出す | `test_lcpanel.js` | [§9.90](../../docs/decisions/9.90.md) |
| 見出し側の操作も`WL.listColumnKeys()`の1本の並びで保存する | `test_collayout.js` | [§9.110](../../docs/decisions/9.110.md) |
| 列は名前で引くので、同じ名前を2つ並べない | — | [§9.113](../../docs/decisions/9.113.md) |
| 列マスタの保存は全置換なので、渡す設定を1つでも書き漏らさない | — | [§9.113](../../docs/decisions/9.113.md) |
| 式で作る列に`eval`を使わないこと | `test_formula.js` | [§9.111](../../docs/decisions/9.111.md) |
| 列の設定パネルは「出どころ」で分類する | `test_lcpanel.js` | [§9.105](../../docs/decisions/9.105.md) |
| 番号・ボタンの列も「出す/出さない」に従う | — | [§9.105](../../docs/decisions/9.105.md) |
| マスタ管理のタブは「いつの分の応答か」で描く | `test_mmswitch.js` | [§9.331](../../docs/decisions/9.331.md) |
| 画面の共有状態`S`の鍵は`base.js`の1つのリテラルだけが決める。`Object.seal(S)`で後付けを断る | `test_globallint.rs` | [§9.327](../../docs/decisions/9.327.md) |
| 列の設定パネルは差し替え口で使い回す | `test_sccontent.js` | [§9.120](../../docs/decisions/9.120.md) |
| 列幅は「自動／手動／固定」の3つ | `test_collayout.js` | [§9.119](../../docs/decisions/9.119.md) |
| 紙の列幅を測るときは「作業以外の行も束ねない形で」測る | — | [§9.296](../../docs/decisions/9.296.md) |
| リンクマスタの盤は「左＝まとまりの入れ物／右＝親子の木」 | `test_choicelinkui.js` | [§9.197](../../docs/decisions/9.197.md) |
| 親を選ぶと子の候補が絞られる。絞り込みの表はサーバーが答える | `test_choicelink.rs`・`test_opparent.js` | [§9.163](../../docs/decisions/9.163.md) |
| 仮想行の先取りは「画面の高さ」から決める | `test_allrows.js` | [§9.94](../../docs/decisions/9.94.md) |
| 一覧の文字は`--tbl-fs`。画面ごとに散らさない | — | [§9.296](../../docs/decisions/9.296.md) |
| 紙の列の幅は「実際に刷る文字」から決められる | — | [§9.294](../../docs/decisions/9.294.md) |
| 紙の文字は「文字が切れない限界」まで。余白は列の幅の一部 | — | [§9.293](../../docs/decisions/9.293.md) |
| 一覧の下の余白は測って決める。空けた場所には役目を持たせる | `test_scbar.js` | [§9.292](../../docs/decisions/9.292.md) |
| 窓は先に出してから中身を組み立てる。`initialHidden`の`null`は「保存値が正」 | `test_actuals.js` | [§9.292](../../docs/decisions/9.292.md) |
| 紙の文字は「余っているぶんだけ大きく」。幅と文字は必ず同じ比率で動かす | — | [§9.292](../../docs/decisions/9.292.md) |
| 一覧を広く使う印は`body.sc-wide`の1つ。戻る道は必ず1つ見えている | `test_scbar.js` | [§9.292](../../docs/decisions/9.292.md) |
| 後から列を足すのは Rust の`table_def::add_columns()`の1箇所（別の端末と重なっても落ちない） | `test_rustplan.rs` | [§9.216](../../docs/decisions/9.216.md)・[§9.813](../../docs/decisions/9.813.md) |
| ピッチ判定の塊は器の幅で段を切り替える | `test_rptext.js` | [§9.320](../../docs/decisions/9.320.md) |
| 使用設備は`WL.equipment`が1箇所で書き、変わったら知らせる | `test_dbequip.js` | [§9.285](../../docs/decisions/9.285.md) |
| 仕掛の生の列は`source.<列名>`。「まとめて1つの鍵」の入れ物は`.`で割らない | — | [§9.285](../../docs/decisions/9.285.md) |
| 「内訳の列数」が空のときは、マスの並びから列数を当てる | — | [§9.279](../../docs/decisions/9.279.md) |
| 選ばせる札が3段に折れると窓が画面より高くなる | `test_rollwipe.js` | [§9.255](../../docs/decisions/9.255.md) |
| 子ロットの折りたたみバッジは列を選べる。既定はロット番号 | `test_scbar.js`・`test_scprint.js` | [§9.235](../../docs/decisions/9.235.md) |
| 印刷は「画面のさわやかな見た目」に寄せる: 枠線ON/OFF・列の範囲・幅は自然体 | `test_scprint.js` | [§9.236](../../docs/decisions/9.236.md) |
| 予定から外す受け皿は掴んでいる間だけ出す | `test_scdrop.js` | [§9.116](../../docs/decisions/9.116.md) |
| 【§9.614で撤回】その場フィルタは登録もトークン化もしない（列の値の一覧に畳んだ） | — | [§9.238](../../docs/decisions/9.238.md) |
| 並びに載っている列は全部掴める。幅の下限をCSSで持たない | — | [§9.239](../../docs/decisions/9.239.md) |
| 子ロットは畳んでいる間DOMを作らない | `test_gridchild.js` | [§9.239](../../docs/decisions/9.239.md) |
| 表の揃えは`WL.columnAlign`の1箇所が答える | — | [§9.239](../../docs/decisions/9.239.md) |
| 専用の画面（`special:*`）を汎用の描き直しで潰さない | — | [§9.276](../../docs/decisions/9.276.md) |
| 説明文に生のHTMLタグを書かない。長い説明は畳んで階層にする | `test_hintlint.rs` | [§9.276](../../docs/decisions/9.276.md) |
| 【§9.299で組み直した】操業データ項目の設定窓は「見本の帯＋3列」 | — | [§9.288](../../docs/decisions/9.288.md) |
| 一覧の道具（`#grid`・`#tabs`・`#genericFilterBar`・`#listToolbar`）を伏せるのは`90-state.css`の`:is()`1本 | `test_actuals.js` | [§9.288](../../docs/decisions/9.288.md) |
| 実績データの列は「帳票と同じ候補」から作る | — | [§9.288](../../docs/decisions/9.288.md) |
| Excel を読むのは Rust の`xlsx_read.rs`、書くのは`xlsx.rs`の1箇所ずつ（一覧もロールも）。依存を足さない | `test_rollio.rs` | [§9.240](../../docs/decisions/9.240.md) |
| マスタ一覧はカテゴリごとに畳め、移行済みは消せる | — | [§9.250](../../docs/decisions/9.250.md) |
| マスタの表は並べ替え・列幅調整できる。道具は`WL.columnWidthGrip`を使い回す | — | [§9.250](../../docs/decisions/9.250.md) |
| 決めることが多い編集窓は段（タブ）に分ける | — | [§9.250](../../docs/decisions/9.250.md) |
| 専用タブを持たないマスタもマスタ管理の階層で編集する | `test_rawmaster.rs` | [§9.249](../../docs/decisions/9.249.md) |
| 足した選ばせ方は`メニュー`と`切替`。`一覧`と同じ顔にしない | — | [§9.247](../../docs/decisions/9.247.md) |
| 列の並びは「描くときに絞り、保存するときは絞らない」 | `test_colkeep.js` | [§9.248](../../docs/decisions/9.248.md) |
| 列の絞り込みは「出どころ」と「表示中/非表示中」の2軸 | — | [§9.248](../../docs/decisions/9.248.md) |
| 選ばせ方は束ねて出す。語彙はサーバーが持つ | — | [§9.248](../../docs/decisions/9.248.md) |
| 見せる範囲は「実施した設備」で絞る。設備の無い記録は隠さない | `test_eqscope.js` | [§9.248](../../docs/decisions/9.248.md) |
| まとめて入れる／まとめて外すは対で持つ | `test_scpick.js` | [§9.170](../../docs/decisions/9.170.md) |
| フィルタの持ち出し・取り込みは「フィルタだけ」 | `test_filterio.js` | [§9.171](../../docs/decisions/9.171.md) |
| 適用中のフィルタは端末に覚える | `test_filteractive.js` | [§9.175](../../docs/decisions/9.175.md) |
| 【§9.614で撤回】登録一覧は「組み合わせごとの節」。作るのは2手（保存したフィルタ＝名前＋条件の1行にした） | — | [§9.287](../../docs/decisions/9.287.md) |
| 【§9.614で撤回】群＝プリセットの入れ物 | — | [§9.287](../../docs/decisions/9.287.md) |
| ページめくりは一覧ツールバーが持つ | — | [§9.286](../../docs/decisions/9.286.md) |
| スケジュール表の列も全部が列レイアウトマスタに乗る | `test_sctimecols.js` | [§9.176](../../docs/decisions/9.176.md) |
| 列の設定もファイルへ持ち出せる | `test_colio.js` | [§9.178](../../docs/decisions/9.178.md) |
| 開いたときの表示と、カーソル位置への追加 | `test_scinsert.js` | [§9.179](../../docs/decisions/9.179.md) |
| 開く前に用意し、見えないものは作らない | `test_scwarm.js` | [§9.182](../../docs/decisions/9.182.md) |
| 「いつも適用（固定）」は1つの印 | `test_filterlock.js` | [§9.190](../../docs/decisions/9.190.md) |
| 鍵付き・デフォルトのフィルタは「当てる前に取る」 | `test_filterkeep.js` | [§9.184](../../docs/decisions/9.184.md) |
| フィルタは個人のもの／共有のものを分けて持つ | `test_filteruser.js` | [§9.172](../../docs/decisions/9.172.md) |
| 読み替えルールの編集は「書いた本人が確かめられる」ことが要件 | `test_colrule.js` | [§9.117](../../docs/decisions/9.117.md) |
| 丈の表の列幅は見出しではなく中身から配る | — | [§9.160](../../docs/decisions/9.160.md) |
| データ一覧も表の規格に載せる | — | [§9.161](../../docs/decisions/9.161.md) |
| データ一覧の表示列は仕掛一覧と同じパネルを流用する | `test_reccols.js` | [§9.162](../../docs/decisions/9.162.md) |
| 「この設定でできること」は Rust の`source_capability.rs`の1箇所が答える | `test_datasource.rs` | [§9.163](../../docs/decisions/9.163.md) |
| 見出しの操作（列幅・右クリック）は1つの道具を使い回す | — | [§9.164](../../docs/decisions/9.164.md) |
| クエリ結合は`クエリ結合マスタ`の1行。当てるのは Rust の`query_join.rs`の1箇所（一覧・作業スケジュール・下見が同じ） | `test_qjoin.rs`・`test_qjoinui.js` | [§9.193](../../docs/decisions/9.193.md) |
| 突合の定義は`クエリ結合マスタ`の1行。用途で使いみちを分ける | `test_finishjoin.rs`・`test_qjoinui.js` | [§9.365](../../docs/decisions/9.365.md) |
| 利用者が入れた設定を「保存されていない既定」にしない | `test_finishjoin.rs`・`test_qjoinui.js` | [§9.367](../../docs/decisions/9.367.md) |
| 完了突合は登録された行だけが効く。無ければ変換しない | `test_finishjoin.rs`・`test_actualmatch.rs` | [§9.367](../../docs/decisions/9.367.md) |
| スケジュール表で使う結合は選べる。保存値は「使わない」側 | `test_finishjoin.rs` | [§9.365](../../docs/decisions/9.365.md) |
| 結合の仕方は「3つの真偽値」で持つ | `test_qjoin.rs`・`test_qjoinui.js` | [§9.194](../../docs/decisions/9.194.md) |
| 突合キーは両側の列を並べて結ぶ | `test_qjoinui.js` | [§9.197](../../docs/decisions/9.197.md) |
| 表の列の区切りは「隙間の中」へ引く | — | [§9.197](../../docs/decisions/9.197.md) |
| 列幅は「掴んでいる間と離してから0.3秒」邪魔しない | `test_sctimecols.js` | [§9.197](../../docs/decisions/9.197.md) |
| 列の設定は掴むたびに`get()`で取り直す | — | [§9.211](../../docs/decisions/9.211.md) |
| 列幅を掴んでいる間の描き直しは`WL.columnResize.defer()`へ預ける | — | [§9.211](../../docs/decisions/9.211.md) |
| `WL.columnLayout`は3枚の重ね | `test_sctimecols.js` | [§9.212](../../docs/decisions/9.212.md) |
| 日付は「現場歴」と「太陽暦」の2列 | — | [§9.197](../../docs/decisions/9.197.md) |
| 挿入位置のゴーストで表を動かさない | `test_scinsert.js` | [§9.196](../../docs/decisions/9.196.md) |
| 同じグリッドに並べる行は、見出しも本文も同じ文字サイズにする | — | [§9.193](../../docs/decisions/9.193.md) |
| 幅は規格へ丸め、群の中でそろえる | `test_msteps.js` | [§9.131](../../docs/decisions/9.131.md) |
| 行の印は既定で付けない | — | [§9.201](../../docs/decisions/9.201.md) |
| スケジュール表の列の既定は1箇所でだけ判断する | `test_scbar.js`・`test_sctimecols.js` | [§9.207](../../docs/decisions/9.207.md) |
| 横スクロールする一覧の地と罫線はセルが持つ | — | [§9.208](../../docs/decisions/9.208.md) |
| 状態を出す欄が失敗したら**理由と次の手立てを字で**出す（印だけ・色だけにしない） | `test_navwords.js` | [§9.450](../../docs/decisions/9.450.md) |
| 1行も当たらない結合は**行を落とさず失敗として返す**（内部・右外部も）。相手が空なら「空」と名指し | `test_qjoin.rs` | [§9.452](../../docs/decisions/9.452.md) |
| 一覧が0行なら**表の中で理由と次の手**を言う（絞った／伏せた／元データが空＝エラー）。答えは`listEmptyNote()` | `test_qjoinui.js` | [§9.452](../../docs/decisions/9.452.md) |
| 絞って0件なら**効いている条件を出どころつきで並べ、外す手を1つ**。名乗るのは`WL.listHooks.onNarrow()`の提供者 | `test_filter.js` | [§9.453](../../docs/decisions/9.453.md) |
| 畳んだ左メニューの行き先は浮き出しで示す | `test_nav.js` | [§9.265](../../docs/decisions/9.265.md) |
| 左メニューの行き先は**必ず説明を持つ**（畳むと浮き出しが`title`を本文に使う） | `test_navwords.js` | [§9.447](../../docs/decisions/9.447.md) |
| 元データの説明は**用途が先・出どころが後**。用途は`DB_NAV_WHAT`の1箇所（役割から引く） | `test_navwords.js` | [§9.447](../../docs/decisions/9.447.md) |
| 曖昧語を**取り去ると何も残らない名前**を作らない（`実績`／`実績データ`）。頭に修飾語を付ける | `test_navwords.js` | [§9.447](../../docs/decisions/9.447.md) |
| 列幅の余りは「何も無い場所」が受ける | — | [§9.209](../../docs/decisions/9.209.md) |
| マスタのモーダルの入力欄は型から決まる規格幅 | — | [§9.221](../../docs/decisions/9.221.md) |
| 切れたボタンは`title`では救えない | `test_fit.js` | [§9.222](../../docs/decisions/9.222.md) |
| `minmax(0,1fr)`と`auto`を1つのグリッドに混ぜない | — | [§9.222](../../docs/decisions/9.222.md) |
| 保存したら窓は閉じる。失敗したら閉じない | — | [§9.222](../../docs/decisions/9.222.md) |
| 単位を置くのは`placeUnit()`の1箇所、基準は「見えている操作面」 | `test_opunit.js` | [§9.233](../../docs/decisions/9.233.md) |
| 計算式の列にも表示ルールが効く／他の列だけのルールも当たる | `test_colrule.js`・`test_colsave.rs`・`test_sctimecols.js` | [§9.234](../../docs/decisions/9.234.md) |
| 予定を描くたびに仕掛一覧を作り直さない | — | [§9.224](../../docs/decisions/9.224.md) |
| 段（タブ）に分けた窓は、描かれていない段の値を控えから読む | — | [§9.223](../../docs/decisions/9.223.md) |
| 条の設計カードの3点 | `test_splitlive.js` | [§9.221](../../docs/decisions/9.221.md) |
| 「どれが仕掛でどれが品質か」はキーでなく`データソースマスタ`の`[役割]` | `test_datasource.rs`・`test_dskeylint.rs`・`test_dsnav.js` | [決まり](../../docs/decisions/rules-misc.md) |
| 仕掛から消えたロットは実績で突き合わせる。在席は「仕掛にも在る列」だけで見る | `test_actualmatch.rs` | [§9.364](../../docs/decisions/9.364.md) |
