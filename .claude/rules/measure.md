# 測定画面（146件）

索引: [規則の置き場](README.md)｜入口: [CLAUDE.md](../../CLAUDE.md)

準備→測定→確認の3段・操業データ項目・公差・条の設計

行は**守ることだけ**を書いてある。なぜそうなのか・実測値・撤回した案・踏んだ罠は
「くわしく」の先（[`docs/decisions/`](../../docs/decisions/README.md)）にある。
**直す前にその先を開くこと。**「固定する網」は `tests/run_all.sh <名前>` で回す。

| 守ること | 固定する網 | くわしく |
| --- | --- | --- |
| 200 でも`error`があれば「読めなかった」。操業データの項目は開いたロットのまま読み直す（`readAgain()`の1か所） | `test_readfail.js` | [§9.915](../../docs/decisions/9.915.md) |
| 測定器の値を断る道は`WL.measureInput.refused()`の1か所（どの器の・いくつが・なぜ・次の一手）。「受けました」は入ったときだけ | `test_wrongdevice.js` | [§9.894](../../docs/decisions/9.894.md) |
| 転送を受けている最中に押されたら、受け終わるまで押した動きを待たせる（`receiving()`）。途中の字を受けない | `test_presstabless.js` | [§9.891](../../docs/decisions/9.891.md) |
| 押す・矢印で送る前に届いた転送は、先に今の場所へ入れる。描き直しと重なった押しも効かせる（`measure-press.js`の1か所） | `test_pressgauge.js` | [§9.890](../../docs/decisions/9.890.md) |
| 測定器の値を受けられないときは（測定画面の外でも）、欄を打つ前へ戻し、記録していないこと・理由・次の一手を言う（`refusal()`） | `test_receiverefuse.js`・`test_receiveoutside.js` | [§9.888](../../docs/decisions/9.888.md)・[§9.895](../../docs/decisions/9.895.md) |
| 丈数・条数を変えてよいかは`WL.measureShape`の1か所。減らして見えなくなる値があれば断り、どこの何かを言う | `test_countlock.js` | [§9.887](../../docs/decisions/9.887.md) |
| 受信欄の字は、確定（Tab）が来た時の長さで分けて順に受ける（`takeTransfers()`の1か所）。字の形で分けない | `test_burst.js` | [§9.886](../../docs/decisions/9.886.md) |
| 測定器の値は、焦点が別の欄にあっても測定値として受ける（`measure-receive.js`の1か所）。その欄は打つ前へ戻す・焦点は奪わない | `test_receiveany.js` | [§9.885](../../docs/decisions/9.885.md) |
| バリの①は測った丈と条を一緒に持つ（`burrSetFirst()`）。場所が替わったら下ろして言い、「ここで使う」で続けられる | `test_burr.js` | [§9.884](../../docs/decisions/9.884.md) |
| 転送・DELETE・全〇が、入っていた値を変えたら知らせて戻せるようにする（`measure-overwrite.js`の1か所・止めない） | `test_overwrite.js` | [§9.883](../../docs/decisions/9.883.md) |
| 記録の中身は保存の前に全部入れる（後で足した分は端末の控えに届かない）。NG の回数と時刻は`registerNg()`の1か所 | `test_ngcount.js` | [§9.876](../../docs/decisions/9.876.md) |
| 記録から消すのは欄が在って空の項目だけ（`collect()`）。候補の無い選ぶ欄にも記録の値を出す（`showSaved()`） | `test_keepvalues.js` | [§9.863](../../docs/decisions/9.863.md) |
| 刃組で決めた条の並びを読めなければ既定の並びを当てない（子ロットを読めないときと同じ道で読み直す） | `test_splitread.js` | [§9.862](../../docs/decisions/9.862.md) |
| 子ロットの`null`は「仕掛に無い」だけ。読めなければ投げ、記録に残さず読み直す。幅の分からない条を親の幅で判定しない（`widthUnknownAt()`） | `test_splitread.js` | [§9.860](../../docs/decisions/9.860.md) |
| 測定の参照データ（公差・品質情報・候補）は頼んだ記録にだけ当てる。待つあいだに別の記録が開いたら当てない | `test_lateanswer.js` | [§9.852](../../docs/decisions/9.852.md) |
| 品質情報を「異常情報なし」と書くのは読めて0件のときだけ。確かめられなければ「未確認」（`applyQuality()`の1か所） | `test_ctxfail.js`・`test_srcread.rs` | [§9.845](../../docs/decisions/9.845.md) |
| 品質情報はロット番号と鋳造番号の両方で引く（`quality_rows()`・問い合わせは`contextUrl()`）。鋳造番号が分からない行は隠さない | `test_srcread.rs`・`test_ctxfail.js` | [§9.830](../../docs/decisions/9.830.md) |
| 操業データ（項目・選択肢・フォーム）を画面へ答えるのは Rust の`operation_read.rs`の1か所。「この設備で使う項目」もここ | `test_opdata.rs`・`test_parity.rs` | [§9.783](../../docs/decisions/9.783.md) |
| 測定画面を開くときの材料は Rust の`measure_context.rs`が1回で答える（選択肢の用意と移行も中で）。読めなくても測定は止めない | `test_srcread.rs`・`test_opchoicewrite.rs`・`test_rawmaster.rs` | [§9.783](../../docs/decisions/9.783.md)・[§9.809](../../docs/decisions/9.809.md) |
| 測定記録（`Web測定バックアップ`）の保存と削除の口も行を書くのも Rust の`records_store.rs`の1か所 | `test_recstore.rs` | [§9.811](../../docs/decisions/9.811.md)・[§9.776](../../docs/decisions/9.776.md) |
| 選択履歴マスタ（使用回数）を書くのは Rust の`choice_usage.rs`、読むのは`measure_context.rs`の1か所ずつ。`-`と空は数えない | `test_choiceusage.rs` | [§9.771](../../docs/decisions/9.771.md)・[§9.809](../../docs/decisions/9.809.md) |
| 操業データ項目マスタの表・種・列は Rust の`operation_item.rs`の1か所が用意する | `test_opitemensure.rs` | [§9.763](../../docs/decisions/9.763.md) |
| 操業データ項目の並び・群・記録配置を書くのは Rust の`operation_layout.rs`の1か所。設備を選んだ書込は共通と同じ値を上書きに残さない | `test_opitemlayout.rs` | [§9.762](../../docs/decisions/9.762.md) |
| 操業データ項目の登録・更新・削除を書くのは Rust の`operation_item.rs`の1か所。更新は送った欄だけ・組み込みの印は変えられない | `test_opitemwrite.rs` | [§9.761](../../docs/decisions/9.761.md) |
| 操業データ選択肢マスタを書くのは Rust の`operation_choice.rs`の1か所 | `test_opchoicewrite.rs` | [§9.759](../../docs/decisions/9.759.md) |
| 設計値（丈数・条数・元幅）は記録に控え（`designBase`）、変えた値だけ`designFix`。答えは`WL.designFix`の1箇所 | `test_designfix.js` | [§9.637](../../docs/decisions/9.637.md) |
| 仕掛の行の取り直しは`WL.designFix.fromSource()`。人が変えた値を設計値へ戻さない | `test_designfix.js` | [§9.637](../../docs/decisions/9.637.md) |
| 元幅を超える条数は待たせて元幅の欄へ案内する（行き止まりにしない）。屑の数は条の設計の札の1か所 | `test_designfix.js` | [§9.637](../../docs/decisions/9.637.md) |
| 分割ロットの条の基準はいつも子ロットの寸法。幅（±）は`groupTolOf()`の1箇所（子の公差→親の公差）。見出しの札はいまの条 | `test_splitjudge.js` | [§9.617](../../docs/decisions/9.617.md) |
| 分割ロットの条は並びの割当で判定する。割当から作り直す材料も候補と同じ形（公差は`tolData`・子ロットごとに1行） | `test_splitjudge.js` | [§9.616](../../docs/decisions/9.616.md) |
| 欄の判定範囲は`WL.measureInput.toleranceRangeAt(key,j)`の1箇所（印・札・完了前の確認）。条の位置を必ず渡す | `test_splitjudge.js` | [§9.616](../../docs/decisions/9.616.md) |
| 公差の図の行は表の大きさが変わるたびに測り直す（`alignToleranceChart()`・表ごとの`ResizeObserver`）。描いた時の1回で済ませない | `test_dimboth.js` | [§9.608](../../docs/decisions/9.608.md) |
| 測定データ分析の MIN／MAX は数の幅のまま並べ、入らなければ下の段へ折り返す（2つに割った枠へ押し込まない） | `test_dimboth.js` | [§9.608](../../docs/decisions/9.608.md) |
| 板厚と板幅は1つの項目「板厚・板幅」。表は鍵ごとに1枚を上下に重ね丈位置の列をそろえる（`WL.measureItem`の`keysOf()`・`dimKey()`） | `test_dimboth.js`・`test_msteps.js` | [§9.607](../../docs/decisions/9.607.md) |
| 板厚・板幅の値は測定器で振り分ける（`deviceTarget()`の1箇所・マイクロメータ→板厚・ノギス等→板幅・手入力→いまの段）。器の札は最後の器 | `test_dimboth.js`・`test_mcore.js`・`test_devdigits.js` | [§9.607](../../docs/decisions/9.607.md) |
| 前の綴りは`normalize()`・`MEASURE_ITEM_ALIASES`で読み替える。設備で外すのは前の2つが両方外れていたときだけ | `test_dimboth.js`・`test_measitems.js` | [§9.607](../../docs/decisions/9.607.md) |
| 欄の判定は`judgeInput()`の1箇所（基準は欄の項目で引く＝`WL.measureItem.typeOfKey`・NG の札も打つたびに付け外す） | `test_lateraljudge.js` | [§9.606](../../docs/decisions/9.606.md) |
| 仕掛の完全な行が後から届いたら`afterSourceRefresh`で判定と見出しを出し直す（`rejudgeInputs()`・表を作り直さない） | `test_lateraljudge.js` | [§9.606](../../docs/decisions/9.606.md) |
| 操業データの置き場「品質情報の下」（`#qualityOpGrid`）。最初の1欄「品質メモ」はパス設定マスタの印で1度だけ置く | `test_qualitynote.js`・`test_opui.js` | [§9.606](../../docs/decisions/9.606.md) |
| 種の値を後から改めるのは`SEED_REVISIONS`（前の種の値のままの行だけ・パス設定マスタの印で1度だけ） | `test_opitemensure.rs` | [§9.606](../../docs/decisions/9.606.md) |
| 操業データの浮き面（メニュー・数の小窓・語句の候補）は**外の**スクロールでだけ閉じる。答えは`closeOnOuterScroll()`の1箇所 | `test_opwidget.js` | [§9.585](../../docs/decisions/9.585.md) |
| 寸法・外観の判定は**エッジ形状の右隣**。見出しの上段で「判定に効かない列」と「揃いで判定する列」を分け、級の字は`judgeGroupText()`（基準の帯と同じ答え） | `test_msteps.js` | [§9.586](../../docs/decisions/9.586.md) |
| 打った値の整え方は`WL.opData.settleValue()`の1箇所（マイナス→刻みで丸め→小数桁→上下限）。小数桁が空なら1桁（`ruleText()`と同じ） | `test_oprange.js` | [§9.541](../../docs/decisions/9.541.md) |
| 数の決まりの食い違いは`WL.opData.ruleIssues()`の1箇所（盤の札・設定窓・初期値の注意が読む）。止めずに言う | `test_oprange.js` | [§9.541](../../docs/decisions/9.541.md) |
| 設定窓の「試しに打つ」は打っている途中の値で描く。欄に入ると図の同じ所が光り、札を押すと直す欄へ。初期値の食い違いは1か所だけ | `test_oprange.js` | [§9.541](../../docs/decisions/9.541.md) |
| 公差の答えは`WL.tolerance`の登録表。描いたあとに足すのは`WL.measureHooks`へ登録し、被せない | `test_patchlint.rs`・`test_tolscale.js` | [§9.348](../../docs/decisions/9.348.md) |
| 備考は**列ではなく行**（実測58px→693px）。既定は畳む。畳みは3値（`prtFoldDefault()`） | `test_msteps.js` | [§9.397](../../docs/decisions/9.397.md) |
| 書くことが増えたら（異常のエッジ形状）**手で畳んだ状態を手放す** | `test_msteps.js` | [§9.397](../../docs/decisions/9.397.md) |
| 基準が引けないラテラルボー・バリは、札をボタンにして**そのロットだけ**手で入れられる（出どころは「手入力」） | `test_tolscale.js` | [§9.394](../../docs/decisions/9.394.md) |
| `WL.tolerance.register()`は`facts`／`scale`だけの提供者も受ける。捨てるなら理由を1行残す | `test_tolscale.js` | [§9.394](../../docs/decisions/9.394.md) |
| 札を伏せてよいのは**代わりに出す物があるとき**だけ（指示値が読めないなら札を残す） | `test_tolscale.js` | [§9.394](../../docs/decisions/9.394.md) |
| テストの待ちは`tests/lib/wait.js`の道具で「条件」で置く | — | [§9.324](../../docs/decisions/9.324-1.md) |
| 紙の「混入位置」の何条目かは赤太字。赤は1つ | — | [§9.323](../../docs/decisions/9.323-1.md) |
| 異常位置の条混入位置は3か所まで。1か所ぶんの計算は`spotOf()`の1箇所 | `test_rpdefect.js` | [§9.323](../../docs/decisions/9.323-1.md) |
| 紙の「合うロール径」に式を書かない | — | [§9.323](../../docs/decisions/9.323-1.md) |
| 測定の桁は「測定器が保証できるところまで」 | `test_devdigits.js` | [§9.320](../../docs/decisions/9.320.md) |
| 公差の桁は測定値と同じにそろえる | — | [§9.320](../../docs/decisions/9.320.md) |
| 測定画面のレールは「通常使うボタン」だけにする | `test_devdigits.js` | [§9.320](../../docs/decisions/9.320.md) |
| 公差外は完了を止めない。止めるのは「誰が測ったか」だけ | `test_ngdone.js` | [§9.319](../../docs/decisions/9.319.md) |
| データソースを開く前に存在を確かめない（`cfg()`が答える。§data も見る） | `test_ctxfail.js`・`test_srcread.rs` | [§9.198](../../docs/decisions/9.198.md) |
| 見本（デモ）は「いまの入力の決まり」に乗せる | `test_rbcells.rs`・`test_rbsample.js` | [§9.321](../../docs/decisions/9.321.md) |
| 見本のロットは器の上限まで埋める | `test_rbsample.js` | [§9.254](../../docs/decisions/9.254.md) |
| 操業データの「自動」項目は式で作れる。評価器は増やさない | `test_opauto.js`・`test_opformula.js` | [§9.256](../../docs/decisions/9.256.md) |
| 設定窓の見本は`WL.opData.buildPreviewField()`の1本で作る | — | [§9.276](../../docs/decisions/9.276.md) |
| 【§9.614で撤回】フィルタの「組み合わせ（プリセット）」は行そのもの。条件は何回でも使える | — | [§9.288](../../docs/decisions/9.288.md) |
| 選ばせ方の顔ぶれを網へ直に書かない | `test_oppad.js`・`test_opui.js` | [§9.288](../../docs/decisions/9.288.md) |
| 操業データ項目の設定モーダルは「見本＝上の帯（高さ固定）／設定＝多段組み」 | — | [§9.288](../../docs/decisions/9.288.md) |
| ロールを見分けるのは6つ（設備名＋ロール名＋接触面＋径MAX＋径MIN＋備考）で1本。Excel は6つとも同じ行を先に取り、保存は下見の答えのまま | `test_roll.js`・`test_rollio.rs` | [§9.246](../../docs/decisions/9.246.md)・[§9.257](../../docs/decisions/9.257.md)・[§9.824](../../docs/decisions/9.824.md) |
| ロールはまとめて消せる／ファイルの内容そのものに入れ替えられる | `test_rollio.rs`・`test_rollwipe.js` | [§9.251](../../docs/decisions/9.251.md) |
| 手打ちの席が無い形では、設定を押せなくして理由を書く | — | [§9.247](../../docs/decisions/9.247.md) |
| ロールの見分けにくい相手は`rollConfusions()`の1箇所（`rollMatches()`を通す・倍数2まで・同じ設備の中） | `test_roll.js` | [§9.537](../../docs/decisions/9.537.md) |
| ロールマスタの表の1周の長さ・帯・見分けにくい相手は`master-roll.js`が計算の列として名乗る（帯は全行で同じ目盛り） | `test_roll.js` | [§9.537](../../docs/decisions/9.537.md) |
| ロールマスタは1ロール1設備。判定は`WL.defect.rollMatches`の1箇所 | `test_roll.js` | [§9.239](../../docs/decisions/9.239.md) |
| 【§9.614で撤回】フィルタは「条件 → その組み合わせ」の2層。バーに出すのは組み合わせだけ | — | [§9.287](../../docs/decisions/9.287.md) |
| 【§9.614で撤回】効いている条件は「アイコン＋件数」の1バッジ（帯の札で出す） | — | [§9.287](../../docs/decisions/9.287.md) |
| 「選ばない」の札の字は`WL.optionBlankLabel`の1箇所 | — | [§9.287](../../docs/decisions/9.287.md) |
| 操業データ項目の保存は`opSaveItem()`の`body`に全部載せる | — | [§9.287](../../docs/decisions/9.287.md) |
| 「誰が・どの端末で」は登録と更新を分けて持つ | `test_audittrail.js` | [§9.180](../../docs/decisions/9.180.md) |
| 測定画面は「準備→測定→確認」の3段 | `test_msteps.js` | [§9.123](../../docs/decisions/9.123.md) |
| 入力内容は3層。**左＝群（母材／製品）・右の小見出し＝単位・その下が量**。顔ぶれは`WL.measureItem.GROUPS`の1箇所 | `test_msteps.js` | [§9.396](../../docs/decisions/9.396.md) |
| 葉の呼び名は**量**でそろえる（`母材`→`全長`／`丈毎`→`寸法・外観`）。`丈毎`は語として消え、「毎」は見出しの「丈ごと」が持つ | `test_msteps.js`・`test_measitems.js` | [§9.396](../../docs/decisions/9.396.md) |
| 中身の説明（2行目）を持つのは`DETAIL`の2つだけ。9項目すべてに付けると器から溢れる（実測 md 11px・lg 40px） | `test_msteps.js` | [§9.396](../../docs/decisions/9.396.md) |
| 旧綴りは**画面とサーバーの両方**で読み替える（`LEGACY_*`と`MEASURE_ITEM_ALIASES`）。片方だけだと外した項目が復活する | `test_measitems.js` | [§9.396](../../docs/decisions/9.396.md) |
| 入力内容の「母材」と「丈毎」は**別々の項目**。出すのは選んだ側のカード1枚だけ（§9.160を撤回。呼び名は§9.396で改めた） | `test_msteps.js` | [§9.391](../../docs/decisions/9.391.md) |
| **値が入っている項目は、設備で外してあっても伏せない**。答えは`hiddenItems()`の1箇所（選択肢もチップも同じ） | `test_measitems.js` | [§9.392](../../docs/decisions/9.392.md) |
| 「寸法・外観」（旧 丈毎）は「外観（〇/△/×）」と「巻ズレ OS/DS」を持つ。条ごとの入力内容「巻ずれ」とは**別物**（単位が違う） | `test_msteps.js` | [§9.393](../../docs/decisions/9.393.md) |
| 集合を「〜以外」で作らない（内訳の顔ぶれは`PRODUCT_DETAIL_KEYS`。主役の列へ足した欄が裏へ漏れる） | `test_msteps.js` | [§9.393](../../docs/decisions/9.393.md) |
| 入力内容の語彙は`WL.measureItem.ALL`の1箇所。画面の`#measureType`とは別に持つ | `test_msteps.js` | [§9.391](../../docs/decisions/9.391.md) |
| 測定値の器を持たない鍵は**名前で避けず、器の有無で見る**（`m.measurements[key]`） | `test_msteps.js` | [§9.391](../../docs/decisions/9.391.md) |
| 必須に数えるのは**いま出している面の欄だけ**（取りこぼしは完了前の確認が見る） | `test_msteps.js`・`test_opmother.js` | [§9.391](../../docs/decisions/9.391.md) |
| ②測定は「項目リスト＋測定表」で、表は使う条数ぶんだけ描く | — | [§9.124](../../docs/decisions/9.124.md) |
| 測定中の巡回キーは持たない | `test_msteps.js` | [§9.160](../../docs/decisions/9.160.md) |
| 入力内容の「母材」と「揃い/肉厚/長さ」は1つの項目 | `test_mcore.js`・`test_msteps.js`・`test_opmother.js` | [§9.160](../../docs/decisions/9.160.md) |
| 母材の「計算全長（参考）」は元データがそろったときだけ出す | — | [§9.160](../../docs/decisions/9.160.md) |
| 屑幅の割り付けは`WL.split.scrapInfo()`の1箇所が答える | `test_splitlive.js` | [§9.160](../../docs/decisions/9.160.md) |
| 操業データは「何を記録するか」をマスタが決める | `test_msteps.js`・`test_opdata.rs` | [§9.215](../../docs/decisions/9.215.md) |
| 選ばせ方（プルダウン/ラジオ/タブ/一覧）は`<select>`を残したまま被せる | — | [§9.218](../../docs/decisions/9.218.md) |
| 選ばせ方ごとの組み立ては`CHOICE_BUILDERS`（型→組み立て関数）の表。足すときは表へ1行。鍵は`Object.hasOwn`で引く | `test_opwidget.js` | [§9.522](../../docs/decisions/9.522.md) |
| 操業データ項目の設定はモーダルで開く | — | [§9.218](../../docs/decisions/9.218.md) |
| 設定窓の未保存の変更は、遅れて届いた再読み込みで捨てない（`opState.dirty`の1件だけ残す） | `test_opunit.js` | [§9.361](../../docs/decisions/9.361.md) |
| ③測定データ分析は「板厚・板幅のMIN/MAX」が主役 | `test_msteps.js` | [§9.214](../../docs/decisions/9.214.md) |
| 条の図のロット番号は幅で桁数を変える | `test_splitlive.js` | [§9.213](../../docs/decisions/9.213.md) |
| 屑幅の片寄せは図の縁を掴んで直せる | — | [§9.167](../../docs/decisions/9.167.md) |
| ②の「丈位置くらべ」は出ていない丈のためにある | — | [§9.128](../../docs/decisions/9.128.md) |
| 中身を減らしたら器も減らす | `test_msteps.js` | [§9.126](../../docs/decisions/9.126.md) |
| 入れ物の大きさは中身の長さから決める | `test_msteps.js` | [§9.130](../../docs/decisions/9.130.md) |
| ①準備は役割でまとめ、③確認は完了前の確認表を持つ | `test_msteps.js` | [§9.125](../../docs/decisions/9.125.md) |
| 測定中は受信欄(`#deviceInput`)のDOMを作り直さない・動かさない | `test_mcore.js` | [§9.122](../../docs/decisions/9.122.md) |
| 【§9.619で画面を外した】測定データの置き場は3段 | — | [§9.202](../../docs/decisions/9.202.md) |
| 揃いは「選んで記録」。4桁の揃いコードは廃止した | — | [§9.203](../../docs/decisions/9.203.md) |
| 揃いの合否は切断面等級から出す | — | [§9.204](../../docs/decisions/9.204.md) |
| 手で打つ数の欄は`WL.numericInput`に乗せる。「。」「,」を消さず読み替え、日本語の変換中は書き換えない | `test_numtype.js` | [§9.208](../../docs/decisions/9.208.md)・[§9.896](../../docs/decisions/9.896.md) |
| 手動入力ではカーソルを印に追従させる。自動転送では絶対に触らない | — | [§9.208](../../docs/decisions/9.208.md) |
| 欄を押したら**その場で**全部選ぶ。後回しにすると、画面が重いとき打った字を次の字が上書きする | `test_mround.js` | [§9.842](../../docs/decisions/9.842.md) |
| 母材の欄は打った時点でレコードへ入れる | — | [§9.208](../../docs/decisions/9.208.md) |
| 測定表は器に入るぶんだけ縮める | — | [§9.209](../../docs/decisions/9.209.md) |
| 測定の見出しの塊は2つ・塊の中は折り返さない（窓幅で行数を動かさない） | — | [§9.210](../../docs/decisions/9.210.md) |
| 条の図のラベルは幅ごとにまとめて決める | — | [§9.210](../../docs/decisions/9.210.md) |
| 屑幅がマイナスになる条数は受け付けない | — | [§9.210](../../docs/decisions/9.210.md) |
| 分割の無いロットでも条の図を出す | — | [§9.209](../../docs/decisions/9.209.md) |
| 現場が触る選択肢は「操業データ選択肢マスタ」の1枚 | `test_opchoice.js` | [§9.221](../../docs/decisions/9.221.md) |
| 器の高さを中まで届ける鎖は1段でも抜かない | — | [§9.222](../../docs/decisions/9.222.md) |
| 組み込みの欄も型以外はすべて設定できる | — | [§9.229](../../docs/decisions/9.229.md) |
| 測定の控えは「ロットの事実」と「マスタの設定」を分ける | — | [§9.229](../../docs/decisions/9.229.md) |
| 上下限はマスタから引ける。引けなかった値を0にしない | `test_oplimit.js` | [§9.231](../../docs/decisions/9.231.md) |
| 母材の欄も操業データの項目 | `test_opmother.js` | [§9.232](../../docs/decisions/9.232.md) |
| `valueEl()`は「書ける欄」。画面に出ている欄は`outputEl()`／`displayEl()` | — | [§9.233](../../docs/decisions/9.233.md) |
| マスタが差配している欄の印は`opf-host`の1つ | — | [§9.233](../../docs/decisions/9.233.md) |
| 進捗の分母はマスタが届いてから塗り直す | `test_opmother.js` | [§9.234](../../docs/decisions/9.234.md) |
| 条の設計カードは1画面に収める。減らすのは冗長な文だけ | `test_defectlink.js`・`test_splitlive.js` | [§9.234](../../docs/decisions/9.234.md) |
| 測定の見出しは1行に収める。公差は1箇所でだけ言う | `test_msteps.js` | [§9.209](../../docs/decisions/9.209.md)・[§9.234](../../docs/decisions/9.234.md) |
| 自動で入る値・計算値も操業データの1行にする | `test_opauto.js`・`test_opdata.rs` | [§9.234](../../docs/decisions/9.234.md) |
| 条の設計の印は流れの中へ置き、操作の行は縮ませない | `test_splitlive.js` | [§9.233](../../docs/decisions/9.233.md) |
| 手入力の案内は入れる場所のすぐ上に置く | `test_msteps.js` | [§9.233](../../docs/decisions/9.233.md) |
| 設定窓は「選んでも1pxも動かない」 | — | [§9.227](../../docs/decisions/9.227.md) |
| 空き（ダミー）の群は「印を持つ1行」で作る | `test_oppad.js` | [§9.227](../../docs/decisions/9.227.md) |
| 異常位置判定は`WL.defect.markers()`が1箇所で答える | `test_defectlink.js` | [§9.226](../../docs/decisions/9.226.md) |
| 必須はカードではなく「構成」が持つ | `test_opdata.rs`・`test_opui.js` | [§9.223](../../docs/decisions/9.223.md) |
| 操業データの単位は9マスの盤で置く | — | [§9.221](../../docs/decisions/9.221.md) |
| 測定値の桁は`measurementDigits()`の1箇所が決める | `test_mcore.js` | [§9.242](../../docs/decisions/9.242.md) |
| バリの2段は測定の見出しのバッジが出す | `test_burr.js` | [§9.242](../../docs/decisions/9.242.md) |
| 「公差」と「基準」は`WL.measureItem.limitWord()`の1箇所が言い分ける | — | [§9.242](../../docs/decisions/9.242.md) |
| 測定値の統計は`stat.<項目>.<集計>`。語彙はサーバーが持つ | `test_rpprint.js` | [§9.242](../../docs/decisions/9.242.md) |
| 「選択肢を持つか」はサーバーでも族で見る | `test_opdata.rs` | [§9.244](../../docs/decisions/9.244.md) |
| 統計は「条に紐づくか」で2種類に分かれる | `test_rpprint.js` | [§9.244](../../docs/decisions/9.244.md) |
| 「選ばない」の札は空文字だけではない | `test_opblank.js` | [§9.246](../../docs/decisions/9.246.md) |
