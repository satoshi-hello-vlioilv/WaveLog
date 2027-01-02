# 作業スケジュール（215件）

索引: [規則の置き場](README.md)｜入口: [CLAUDE.md](../../CLAUDE.md)

予定の行・設備停止の登録・写しの同期・ロット番号のコピー

行は**守ることだけ**を書いてある。なぜそうなのか・実測値・撤回した案・踏んだ罠は
「くわしく」の先（[`docs/decisions/`](../../docs/decisions/README.md)）にある。
**直す前にその先を開くこと。**「固定する網」は `tests/run_all.sh <名前>` で回す。

| 守ること | 固定する網 | くわしく |
| --- | --- | --- |
| 出す列の設定を読むのは`loadScheduleColumns()`の1か所。読めなければ言い、自分で読み直す。紙は`columnSay()`で窓が言う | `test_scmiss.js`・`test_readfail.js` | [§9.928](../../docs/decisions/9.928.md) |
| 予定を読みに行くかは行の数でなく`planKnown()`で決める。まだ無いあいだの字は`planWord()`の1か所（個別・刃組の段） | `test_scmiss.js` | [§9.926](../../docs/decisions/9.926.md) |
| 持っている予定が選んでいる設備の物かは`planKnown()`の1か所。設備が替わったら前の設備の予定を材料ごと手放す（`dropOtherPlan()`） | `test_scmiss.js` | [§9.925](../../docs/decisions/9.925.md) |
| 結合の値を引けなければ`scJoinSettled()`が言い、自分で引き直す。紙はそろうのを待ってから組む（`scJoinReady()`） | `test_qjoinui.js` | [§9.921](../../docs/decisions/9.921.md) |
| 設備マスタを読めなくても作業スケジュールは開く（`renderEquipmentControl()`は投げない）。選択欄が言い、自分で読み直す | `test_scmiss.js` | [§9.916](../../docs/decisions/9.916.md) |
| 段「履歴」の結合の列も`scJoinFill()`で値を付ける。相手を読めなければ、空欄が「無い」ではないと言う | `test_qjoinui.js` | [§9.912](../../docs/decisions/9.912.md) |
| 予定の行は読み直すたびに差し替わる。結合で引けた値は`scJoinPaste()`が描く前に付け直す（「引き直さない」で空のままにしない） | `test_qjoinui.js` | [§9.910](../../docs/decisions/9.910.md) |
| 予定を読み直せなくても、出ている表を消さない（`planMissed()`）。いつの内容かと理由を言い、`readAgain()`が自分で読み直す | `test_scmiss.js` | [§9.909](../../docs/decisions/9.909.md) |
| 全設備の空き状況は設備ごとに答える。読めない設備は`problem`で理由を言い、残りを0件と言わない | `test_scboardbad.js` | [§9.899](../../docs/decisions/9.899.md) |
| 刃組の記録を読めないあいだは刃組スケジュール一覧を出さず、理由と「もう一度読む」を出す（「これから」と見せない） | `test_readword.js` | [§9.862](../../docs/decisions/9.862.md) |
| 停止内容の一覧は設備と一緒に替える（`stopFor`）。内訳を読めないあいだは入れさせず、読み直させる（`stopSubErr`） | `test_readfail.js` | [§9.856](../../docs/decisions/9.856.md) |
| 作業時間のそろわない記録で完了した行も時刻未登録（`times_prompts()`）。その行のボタンは「時刻入力」と詳細だけ | `test_doneflow.rs`・`test_sctimes.js`・`test_sctimesedit.js` | [§9.848](../../docs/decisions/9.848.md) |
| 時刻のそろった測定の記録が先、そろわなければ人が入れた時刻（`has_times()`の1か所・片方だけを混ぜない） | `test_doneflow.rs` | [§9.847](../../docs/decisions/9.847.md) |
| 予定を書く問い合わせは`ownWrite()`を通す（自分の書込を「他のPCの変更」と言わない）。知らせで読み直すのは予定だけ（`reloadForNews()`） | `test_scwatchui.js` | [§9.841](../../docs/decisions/9.841.md) |
| 変わるまで待つ問い合わせ（`/api/schedule/news`）は、画面が見えているあいだだけ・1本だけ（`followNews()`） | `test_scwatchui.js` | [§9.841](../../docs/decisions/9.841.md) |
| 見るだけになったら（`wl:equip-server`）直す道具を引っ込め、届かないときも本文は動かさない。知らせは設備の札が言う | `test_equipserverui.js` | [§9.839](../../docs/decisions/9.839.md) |
| ほかの端末が共有の予定を書いている最中に来た書込は、断らずに空くのを待つ（`schedule_cycle.rs`の`drive()`・8秒まで） | `test_scowner.rs` | [§9.843](../../docs/decisions/9.843.md) |
| 同時に来た予定の書込は1便に相乗りする（`schedule_cycle.rs`の`Trip`）。全員が書き終わってから閉じ、「書けた」は共有へ押し出した後 | `test_scowner.rs` | [§9.834](../../docs/decisions/9.834.md) |
| 測定の記録から作る材料（実績の索引・換算係数）は Rust の`record_facts.rs`の1か所。1件1回・要る項目だけ・変わらなければ使い回す | `test_parity.rs`・`test_scperf.js` | [§9.829](../../docs/decisions/9.829.md) |
| 起動直後の予定は前回の内容で出し（`provisional=1`）、写し終えたら1回読み直す。頼むのは読み直す画面だけ・書く側と紙は待つ | `test_scpending.js` | [§9.829](../../docs/decisions/9.829.md) |
| 換算係数・俯瞰・過去履歴の答えは Rust の`schedule_read.rs`／`schedule_history.rs`。材料は`record_facts.rs` | `test_parity.rs`・`test_lfui.js` | [§9.784](../../docs/decisions/9.784.md) |
| スケジュールメタ（共有の改訂番号）の表を作り版を進めるのは Rust の`schedule_cycle`の1か所 | `test_scwatch.rs` | [§9.772](../../docs/decisions/9.772.md) |
| ロットの見分け方は読むのも変えるのも Rust の`lot_identity.rs`の1か所（管理のマスタを直せる端末だけ） | `test_lotident.rs`・`test_parity.rs` | [§9.656](../../docs/decisions/9.656.md)・[§9.807](../../docs/decisions/9.807.md) |
| 読んで先頭への判定は`WL.lotScan.decide()`の1箇所。動かすのはドラッグ・仕掛一覧と同じ道（`commitPlanOrder()`） | `test_lotscan.js` | [§9.642](../../docs/decisions/9.642.md) |
| 読んで先頭へは並べ替えか組み込みのできる端末だけ（`sync()`）。段は一覧の下の棚（表を覆わない）。組み込めない端末は変えず字で言う | `test_lotscan.js` | [§9.642](../../docs/decisions/9.642.md) |
| 共有を取り直せない・版を確かめられないときは書かない（`schedule_cycle`が503）。古い写しで共有を上書きしない | `test_scwriteback.rs` | [§9.638](../../docs/decisions/9.638.md)・[§9.792](../../docs/decisions/9.792.md) |
| 取り直した写しで手元の写しを置き換えられない（読んでいる最中）だけなら断らない。中身を写し込む（`schedule_fetch`・§9.726） | `test_scwriteback.rs` | [§9.639](../../docs/decisions/9.639.md) |
| 「この行の前」の[表示順]は`schedule_plan_write.rs`の1箇所（空の状態も予定・狙いが始まったら次の予定の前） | `test_scwriteback.rs` | [§9.638](../../docs/decisions/9.638.md)・[§9.792](../../docs/decisions/9.792.md) |
| 設備停止が終わったと読むのは**すぐ後ろの作業ロットが始まった**ときだけ（`settle_passed_stops()`・登録日時で見分けない） | `test_doneflow.rs`・`test_scwriteback.rs` | [§9.643](../../docs/decisions/9.643.md) |
| 時刻未登録の済んだ設備停止は終わりの候補（`timesHint.end`）の席＝相手のロットのすぐ上（`passedTimeOf()`） | `test_stopkeepui.js` | [§9.643](../../docs/decisions/9.643.md) |
| 位置を指定して入れるときは後ろの行を状態を問わずずらす（`plan_add()`・`表示順`を重ねない。同じ番号はID順で前後が崩れる） | `test_scwriteback.rs` | [§9.643](../../docs/decisions/9.643.md) |
| 表を描き直す・予定の面を移すときはスクロールを`scrollMark()`／`scrollBack()`で控えて戻す（目印は見えている最初の行） | `test_scscrollkeep.js` | [§9.640](../../docs/decisions/9.640.md) |
| 落とす先の相手は`insertTargetEntry()`（固定した行も含む）。さかのぼり「なし」は済んだ行を1件も出さない | `test_scinsertpos.js` | [§9.638](../../docs/decisions/9.638.md) |
| 予定へロットを入れる道は`plan_change.rs`の`add_op()`の1本。設計設備の確かめは`lot_equipment`の1箇所（仕掛の行が先） | `test_lotequip.js` | [§9.637](../../docs/decisions/9.637.md)・[§9.792](../../docs/decisions/9.792.md) |
| 入っているほかの設備のロットは注意と行の`equipmentIssue`（「設備違い」）で名指す。画面は送る前に除く | `test_lotequip.js` | [§9.637](../../docs/decisions/9.637.md) |
| 動かせる予定（固定していない・未着手の親）どうしは予定の並びで出す（`keepPlanOrder()`）。時刻で決めた席は残し、中身を配列の順で埋める | `test_scdndhold.js` | [§9.613](../../docs/decisions/9.613.md) |
| 書込の応答と予定の読みは共有の改訂番号（`revision`）を持つ。自分が書いた番号より古い読みは当てずに読み直す（`planBehind()`・待ち切れたら字で言う） | `test_scdndhold.js` | [§9.613](../../docs/decisions/9.613.md) |
| 書込が残っている間・掴んでいる最中に出た読みは当てない（書込の列の終わり／離したあとに読み直す） | `test_scdndhold.js` | [§9.613](../../docs/decisions/9.613.md) |
| ロットの見分け方は`lot_identity`の1箇所（鍵の列＋何回目かの列）。予定は`lotKey`・一覧は`__lotKey` | `test_lotident.rs`・`test_filterbarui.js` | [§9.612](../../docs/decisions/9.612.md) |
| 仕掛一覧で伏せるのは予定・作業中と表に見えている完了だけ。スケジュール画面の外では伏せない | `test_filterbarui.js` | [§9.612](../../docs/decisions/9.612.md) |
| 測定の記録は時刻で予定の行へ配る（`assign_actuals()`・入れる前に終わった記録は当てない） | `test_lotident.rs` | [§9.612](../../docs/decisions/9.612.md) |
| 完了ロットは実績の時刻順に処理し、表も 完了（時刻順）→ 作業中 → 予定 の3群で並べる（`settle_stop_times`・`visibleEntries`） | `test_doneflow.rs`・`test_doneflowui.js` | [§9.611](../../docs/decisions/9.611.md) |
| 設備停止も開始の印を持つ。始めた停止の終わりは「開始＋見積」と「次に始まった行の開始」の早いほう（`settle_started_stops()`） | `test_doneflow.rs` | [§9.611](../../docs/decisions/9.611.md) |
| 行の「開始」「終了」は`/api/schedule/plan/progress`の1本（決めるのは`progress_plan()`）。終了で次の設備停止も始める | `test_doneflow.rs`・`test_doneflowui.js` | [§9.611](../../docs/decisions/9.611.md) |
| 実績時刻の列（`__acttime__`・既定は出さない）は出どころを先に固定幅で。出しているあいだ「時刻」は実績を繰り返さない（`deferredTime()`） | `test_doneflowui.js` | [§9.611](../../docs/decisions/9.611.md) |
| 並べ替えできない理由は`reorderDeniedWhy()`の1箇所（鍵の開始の説明・掴んだときの断り）。できない端末に「並べ替えてください」と言わない | `test_strictreorder.js` | [§9.606](../../docs/decisions/9.606.md) |
| ロットが完了したら上の設備停止へ時刻（`settle_stop_times()`・開始と同じ分け方・出どころ「完了で自動」）。前のロットの終わりが分かるまで入れない | `test_donestops.rs` | [§9.605](../../docs/decisions/9.605.md) |
| 自動で入れる時刻は時刻のある行・取消へ書かない（`set_manual_times()`の`keep`）。書くのは`schedule_keep.rs`の見回り | `test_donestops.rs`・`test_keepactual.rs` | [§9.605](../../docs/decisions/9.605.md)・[§9.793](../../docs/decisions/9.793.md) |
| いまの予定で試すのは Rust の`join_master.rs`の1箇所（内訳は`TRIAL_KINDS`）。「2件以上は空にする」の定義は完了にしない | `test_boxactual.rs` | [§9.596](../../docs/decisions/9.596.md) |
| 「実績に当たったら」は仕掛に残っても完了。探すのは同じ設備のファイルだけ・明細に無い鍵は仕掛の行（1行のとき）から | `test_boxactual.rs` | [§9.595](../../docs/decisions/9.595.md) |
| 完了の道は`done_by_join()`の1本。開始・終了が読めて逆転していなければ作業時間（`join_times()`・手入力と同じ形・人が入れた時刻が先） | `test_boxactual.rs`・`test_actualmatch.rs` | [§9.595](../../docs/decisions/9.595.md) |
| 当たった行を予定へ残すのは書込役の裏の見回りの1箇所（既定15分）。上書きしない・開始と条件も残す | `test_boxactual.rs`・`test_keepactual.rs` | [§9.595](../../docs/decisions/9.595.md)・[§9.793](../../docs/decisions/9.793.md) |
| 固定の列の既定の幅は`scColDefaultW()`の1箇所。書式の決まった列は`sample`を見出しの行で描いて測る（太字・`w`より狭くしない） | `test_fit.js` | [§9.594](../../docs/decisions/9.594.md) |
| 開始の状態は`startStateOf()`の1箇所（押せる／押せない／出さない）。厳密モードで押せない開始は鍵つきの灰の面で残す（半透明にしない） | `test_strictmode.js` | [§9.592](../../docs/decisions/9.592.md) |
| 運用モードは作業スケジュールの「運用」の札（いつも出す）から切り替える。口は`/api/schedule/run-mode`、許す端末は`line_ops_decide()` | `test_strictmode.js`・`test_strictstart.rs` | [§9.592](../../docs/decisions/9.592.md)・[§9.792](../../docs/decisions/9.792.md) |
| 帯の字を落とすしきい値（em）は字の大きさを変えたら測り直す（13.5pxで107em／89em・§9.612） | `test_scbar.js` | [§9.591](../../docs/decisions/9.591.md)・[§9.612](../../docs/decisions/9.612.md) |
| 厳密モードの一番上のロットは`strict_top()`の1箇所（予定の応答の`strictTop`・開始の口）。画面は数え直さず押せる「開始」を一番上だけに | `test_strictstart.rs`・`test_strictmode.js` | [§9.588](../../docs/decisions/9.588.md) |
| 開始の口は`/api/schedule/plan/start`の1本。測定画面を開く関門が予定・帯・仕掛のどの道でも聞く（通常モードは書かない） | `test_strictmode.js` | [§9.588](../../docs/decisions/9.588.md) |
| 断るときは理由の種類と一番上のロット・次の一手（作業スケジュールを開く）。作業中のロットがあれば「作業中」で断る（並べ替えに行かせない） | `test_strictstart.rs`・`test_strictmode.js` | [§9.588](../../docs/decisions/9.588.md) |
| 開始で上の設備停止へ「前のロットの終わり〜開始」を見積の比で入れる（出どころ「開始で自動」）。開始判定は2回目で上書きしない | `test_strictstart.rs` | [§9.588](../../docs/decisions/9.588.md) |
| 足りない設備停止の判定は`WL.stopRules.evaluate()`の1箇所（状態を持たない・境目＝作業ロットの隣どうし）。帯は行ではない | `test_stoprules.js` | [§9.588](../../docs/decisions/9.588.md) |
| どの決まりに当たるかは`WL.stopRules.ruleHit()`の1箇所。見方と式の字は`HOWS`、前の版のセルは`fromCells()`で式へ | `test_stoprules.js` | [§9.590](../../docs/decisions/9.590.md) |
| 自動で入れるのは**この端末の操作で新しくできた境目だけ**（`autoInsertStops()`）。前から在る境目は帯で知らせるだけ | `test_stoprules.js` | [§9.588](../../docs/decisions/9.588.md) |
| 「今回は入れない」は後ろのロットの`[停止見送りJSON]`に「停止×前のロット」で1つ（前のロットが替われば効かない） | `test_stoprule.rs`・`test_stoprules.js` | [§9.588](../../docs/decisions/9.588.md) |
| 初期画面の「作業予定」の帯は1行・高さ固定。数え方と始め方は`WL.scheduleView.digest()`／`start()`の1箇所 | `test_planstrip.js` | [§9.580](../../docs/decisions/9.580.md) |
| `GET /api/schedule/plan` は Rust だけが答える（`routes::ROUTES`）。網は Rust の入口から取る | `test_rustplan.rs` | [§9.735](../../docs/decisions/9.735.md) |
| 予定の応答の未保存は`keepPending`で言い、画面が`/api/schedule/keep/wake`で見回りを起こす（書き手は見回り1箇所） | `test_keepactual.rs` | [§9.734](../../docs/decisions/9.734.md) |
| 手元の写しを開く前の確かめ・取り直しと共有の場所の決めは Rust の`plan_prep`の1箇所 | `test_scwatch.rs`・`test_scwriteback.rs` | [§9.733](../../docs/decisions/9.733.md)・[§9.791](../../docs/decisions/9.791.md)・[§9.812](../../docs/decisions/9.812.md) |
| 予定を書く口は`plan_change.rs`の`DOORS`の1つの表（書込役が受けるのも同じ）。行を書くのは`schedule_plan_write.rs` | `test_planwrite.rs`・`test_scwriteback.rs`・`test_scinsertpos.js` | [§9.732](../../docs/decisions/9.732.md)・[§9.792](../../docs/decisions/9.792.md) |
| 何を残すかの答えは`schedule_keep::take()`の1か所（応答の`keepPending`と見回りが同じ答え）。周回も書き手も Rust | `test_keepactual.rs`・`test_boxactual.rs` | [§9.730](../../docs/decisions/9.730.md)・[§9.793](../../docs/decisions/9.793.md) |
| 共有の予定の見張りの状態は Rust の`schedule_watch`、周回と「いま取り込む」は`schedule_watcher`の1か所 | `test_scwatch.rs`・`test_scwriteback.rs` | [§9.729](../../docs/decisions/9.729.md)・[§9.791](../../docs/decisions/9.791.md) |
| 手元の写しに触る番は`schedule_fetch::turn()`の1つ（書込は押し出すまで・読み直しは写し終えるまで持つ）。見張りの状態より先に取る | `test_planwrite.rs` | [§9.826](../../docs/decisions/9.826.md) |
| 編集セッションは画面の口も書き手も Rust の`schedule_sessions`の1か所。書く口は`check_session()`で聞く | `test_scsession.rs`・`test_scowner.rs` | [§9.728](../../docs/decisions/9.728.md)・[§9.791](../../docs/decisions/9.791.md)・[§9.792](../../docs/decisions/9.792.md) |
| 共有の予定の書込サイクル（錠・取り直し・版の確かめ・押し出し）は Rust の`schedule_cycle::run()`の1箇所 | `test_scwriteback.rs`・`test_scowner.rs` | [§9.727](../../docs/decisions/9.727.md)・[§9.793](../../docs/decisions/9.793.md) |
| 共有の予定の写しの取り直しは Rust の`schedule_fetch`の1箇所。表の無いファイル（0バイト）は写さない | `test_scwatch.rs`・`test_scwriteback.rs` | [§9.726](../../docs/decisions/9.726.md)・[§9.791](../../docs/decisions/9.791.md) |
| 共有の予定の写しを取り直すかの決めは Rust の`schedule_snapshot`の1箇所（見かけが変わっていたら使わない）。試験表は凍結 | `test_parity.rs` | [§9.725](../../docs/decisions/9.725.md) |
| 仕掛の行を1件ずつ引く道は全行の索引を写さず共有で返す（`cached_arc`）。予定の応答の所要は測ってから直す | `test_rustplan.rs` | [§9.724](../../docs/decisions/9.724.md) |
| 日時の字は時差つき（Z・±HH:MM）も端末の時刻へ直して読む（`parse_dt`） | `test_parity.rs` | [§9.723](../../docs/decisions/9.723.md)・[§9.812](../../docs/decisions/9.812.md) |
| 予定の応答の本番の材料は`plan_live`の1箇所 | `test_rustplan.rs` | [§9.722](../../docs/decisions/9.722.md)・[§9.812](../../docs/decisions/9.812.md) |
| 予定の応答の材料をつなぐのは`plan_service`の1箇所（Rust・読むだけ・写しは取り直さず、外の物は呼び手が渡す）。単体の試験で見張る | `test_rustplan.rs` | [§9.721](../../docs/decisions/9.721.md) |
| 共有の予定の写しの改訂番号を読むのは Rust の`schedule_repo.rs`の1か所（表や列が無ければ 0）。試験表は凍結 | `test_parity.rs` | [§9.720](../../docs/decisions/9.720.md) |
| 完了突合が持ち帰る列の名前（予定の応答の内容欄の候補）は Rust の`finish_columns.rs`の1か所（定義は呼び手が渡す）。試験表は凍結 | `test_parity.rs` | [§9.719](../../docs/decisions/9.719.md) |
| 測定データを読む順序（置き場の全部・写しか実物か）と合わせ方は Rust の`records_plan.rs`の1か所（読む物は呼び手が渡す）。試験表は凍結 | `test_parity.rs` | [§9.718](../../docs/decisions/9.718.md) |
| 端末の名乗り（PC 名を決めて覚える・ログイン ID）は Rust の`identity.rs`の1か所（出どころは呼び手が渡す）。試験表は凍結 | `test_parity.rs`・`test_pcname.rs` | [§9.716](../../docs/decisions/9.716.md) |
| アクセス権限マスタを読む側（有効な行・この端末の権限）は Rust の`access_repo.rs`の1か所（無い列は空）。試験表は凍結 | `test_parity.rs`・`test_roleperm.rs` | [§9.715](../../docs/decisions/9.715.md) |
| アクセスモードの答え方（起動時・切り替えの可否・応答）は Rust の`access_state.rs`の1か所。試験表は凍結 | `test_parity.rs` | [§9.714](../../docs/decisions/9.714.md) |
| 予定を現場で動かせる端末かの判定（現場段取りの設備の読み方を含む）は Rust の`line_ops_decide()`の1か所。試験表は凍結 | `test_parity.rs`・`test_fieldreorder.rs` | [§9.713](../../docs/decisions/9.713.md) |
| 予定の応答の組み立て（警告・内容欄の候補の列・時刻を入れてよいか・応答の鍵）は Rust の`plan_response.rs`の1か所（材料は呼び手が渡す）。試験表は凍結 | `test_parity.rs` | [§9.712](../../docs/decisions/9.712.md) |
| ロットの設計設備が予定の設備と合っているかの判定は Rust の`lot_equipment.rs`の1か所（仕掛の行の引き方は呼び手が渡す）。試験表は凍結 | `test_parity.rs` | [§9.711](../../docs/decisions/9.711.md) |
| 完了突合の読む先を決める側（設備ごとのファイルの選び方・実際のデータソースへの道）は Rust の`tables.rs`の1か所。試験表は凍結 | `test_parity.rs` | [§9.710](../../docs/decisions/9.710.md) |
| 完了突合を実際のファイルの上で答える側（開く・版の控え・仕掛の行・返し方）は Rust の`match_io.rs`の1か所（読む先は呼び手が渡す）。試験表は凍結 | `test_parity.rs` | [§9.709](../../docs/decisions/9.709.md) |
| 換算係数のモデルを作る側（学習に使う実績の収集・設備ごとと全設備まとめ）は Rust の`lf_model.rs`の1か所。試験表は凍結 | `test_parity.rs` | [§9.708](../../docs/decisions/9.708.md) |
| 予定の展開を DB から読んだ材料で行う呼び口は Rust の`plan_read.rs`の1か所（書込は呼び手）。試験表は凍結 | `test_parity.rs` | [§9.707](../../docs/decisions/9.707.md) |
| 予定1本の見積をマスタ DB から引く側は Rust の`plan_estimate.rs`の1か所（上書きを引かない道を守る）。試験表は凍結 | `test_parity.rs` | [§9.706](../../docs/decisions/9.706.md) |
| 当たった行から持ち帰る値と開始・完了の日時は Rust の`finish_columns.rs`の1か所（時差つきは地方時へ）。試験表は凍結 | `test_parity.rs` | [§9.705](../../docs/decisions/9.705.md) |
| 仕掛・実績を突合キーで引く側は Rust の`actual_source.rs`の1か所（読む先は呼び手が渡す）。試験表は凍結 | `test_parity.rs` | [§9.704](../../docs/decisions/9.704.md) |
| 完了突合の1件ぶんの判定の流れは Rust の`actual_lookup.rs`の1か所（仕掛と実績を読む道は呼び手が渡す）。試験表は凍結 | `test_parity.rs` | [§9.703](../../docs/decisions/9.703.md) |
| 測定バックアップの行を読む側と元の合わせ方は Rust の`schedule_repo.rs`の1か所（日時が読めなければそのファイルは飛ばす）。試験表は凍結 | `test_parity.rs` | [§9.702](../../docs/decisions/9.702.md) |
| 換算係数の上書きを読む側は Rust の`schedule_repo.rs`の1か所（設備専用が全設備共通を上書き）。試験表は凍結 | `test_parity.rs` | [§9.701](../../docs/decisions/9.701.md) |
| 設備の標準時間と運用モードを読む側は Rust の`schedule_repo.rs`の1か所（表や列が無ければ既定）。試験表は凍結 | `test_parity.rs` | [§9.700](../../docs/decisions/9.700.md) |
| 作業予定の行を読む側は Rust の`schedule_repo.rs`の1か所（無い列は`NULL`として読む・書かない）。試験表は凍結 | `test_parity.rs` | [§9.699](../../docs/decisions/9.699.md) |
| 勤務区分（体系と区分・日付補正）を読む側は Rust の`schedule_repo.rs`の1か所（旧い勤務形態マスタが未移行なら`Err`で知らせる）。試験表は凍結 | `test_parity.rs` | [§9.698](../../docs/decisions/9.698.md) |
| 予定まわりのマスタを読む側（稼働カレンダー・設備停止の標準時間）は Rust の`schedule_repo.rs`の1か所（表が無いは空）。試験表は凍結 | `test_parity.rs` | [§9.697](../../docs/decisions/9.697.md) |
| 作業の見積（換算係数モデルから因子ごとの内訳つき）は Rust の`load_factor.rs`の1か所（モデルと上書きは呼び手が渡す）。試験表は凍結 | `test_parity.rs` | [§9.696](../../docs/decisions/9.696.md) |
| 予定1本の見積の解決は Rust の`schedule_estimate.rs`の1か所（設備停止の標準時間と作業の見積は呼び手が渡す）。試験表は凍結 | `test_parity.rs` | [§9.695](../../docs/decisions/9.695.md) |
| 予定の展開の全体（段をつなぐ本体）は Rust の`schedule_expand.rs`の1か所（DB を読む物は呼び手が渡す）。試験表は凍結 | `test_parity.rs` | [§9.694](../../docs/decisions/9.694.md) |
| 予定を1本ずつ時刻へ置く段（起点の決定・置き方）は Rust の`schedule_placer.rs`の1か所（見積は呼び手が渡す）。試験表は凍結 | `test_parity.rs` | [§9.693](../../docs/decisions/9.693.md) |
| 実績と完了突合を予定の行へ当てる段は Rust の`schedule_plan.rs`の1か所（問い合わせは呼び手が渡す）。試験表は凍結 | `test_parity.rs` | [§9.692](../../docs/decisions/9.692.md) |
| さかのぼりの起点（`history_from`・直の始まり）は Rust の`schedule_lookback.rs`の1か所。試験表は凍結 | `test_parity.rs` | [§9.691](../../docs/decisions/9.691.md) |
| 予定の行を画面へ渡す形にする段（実績の見せ方・現場歴の日付・親の時刻）は Rust の`schedule_view.rs`の1か所。試験表は凍結 | `test_parity.rs` | [§9.690](../../docs/decisions/9.690.md) |
| 行の「開始」「終了」と厳密モードの開始の計画は Rust の`schedule_strict.rs`の1か所。試験表は凍結 | `test_parity.rs` | [§9.689](../../docs/decisions/9.689.md) |
| 済んだ行の段（設備停止の始まり・終わり・時刻の手がかり）は Rust の`schedule_settle.rs`の1か所。試験表は凍結 | `test_parity.rs` | [§9.688](../../docs/decisions/9.688.md) |
| 計画外の実績の合成（`unplanned_entries`・`advance_note`）は Rust の`schedule_unplanned.rs`の1か所。試験表は凍結 | `test_parity.rs` | [§9.687](../../docs/decisions/9.687.md) |
| 予定の行の状態と時刻の読み書き（`derive_state`・手入力の時刻）は Rust の`schedule_state.rs`の1か所。試験表は凍結 | `test_parity.rs` | [§9.686](../../docs/decisions/9.686.md) |
| 測定の記録の索引と予定の行への配り方（`assign_actuals`・鍵3項目・時刻順の履歴）は Rust の`schedule_actuals.rs`の1か所。試験表は凍結 | `test_parity.rs` | [§9.685](../../docs/decisions/9.685.md) |
| 作業カレンダーの時刻計算（稼働帯・勤務・繰り上げ・消費）は Rust の`schedule_calendar.rs`の1か所。試験表は凍結 | `test_parity.rs` | [§9.684](../../docs/decisions/9.684.md) |
| 換算係数の推定の計算（ビン化・外れ値・`fit`）は Rust の`load_factor.rs`の1か所。試験表は凍結 | `test_parity.rs` | [§9.682](../../docs/decisions/9.682.md) |
| 換算係数の1件ごとの実績と見積・要約は Rust の`load_factor.rs`の`points()`の1箇所（見積は予定と同じ`estimate_work()`） | `test_parity.rs`・`test_lfui.js` | [§9.543](../../docs/decisions/9.543.md) |
| 外れ値の判定は`outlier_flags()`の1箇所（推定と散布図の点が同じ答えを読む） | `test_parity.rs` | [§9.543](../../docs/decisions/9.543.md) |
| 予定を時刻へ置くのは`Placer`の1箇所。`cursor`が空（稼働帯が尽きた）なら以降は`unplaced()`——**例外で止めない** | `test_scload.rs` | [§9.522](../../docs/decisions/9.522.md) |
| 実際の時刻を入れてよいかは`line_ops_decide()`の1箇所（編集モードは時刻の鍵だけ）。画面は`canEnterTimes`を読む。「時刻入力」は操作の列に必ず出す | `test_sctimesedit.js` | [§9.518](../../docs/decisions/9.518.md)・[§9.792](../../docs/decisions/9.792.md) |
| 区分の列を外しているときは操作の列が「✓完了」「作業中」を字で言う（字は`categoryOf()`）。区分の列があれば出さない | `test_sctimesedit.js` | [§9.518](../../docs/decisions/9.518.md) |
| 仕掛から消えたロット・後ろの作業が始まった設備停止は**完了**。時刻が無ければ`timesNeeded`（`times_prompts()`の1箇所） | `test_actualmatch.rs`・`test_sctimes.js` | [§9.514](../../docs/decisions/9.514.md) |
| 実際の時刻は`[手入力実績JSON]`の1列（測定データと別）。検めるのは`manual_payload()`、登録で状態も完了 | `test_actualmatch.rs` | [§9.514](../../docs/decisions/9.514.md) |
| 時刻の窓は`WL.scheduleTimes`の1つ（予定の画面と履歴が共有）。候補入り・見積で終わるが既定＝押すだけで登録 | `test_sctimes.js` | [§9.514](../../docs/decisions/9.514.md) |
| 帯は一覧と同じ**1面1サイズ**（字12px・押す物30px・角丸1つ）。段と24／48時間の切り替えは同じ1つの部品（縁取り無し・中の札26px＋余白で外側30px） | `test_scbar.js` | [§9.506](../../docs/decisions/9.506.md) |
| 表の見せ方の**いまの設定の要約は帯に書かない**（説明の1行目と`data-state`）。空いた幅で「追加」の4つに字を添える | `test_scbar.js`・`test_scsubtotal.js` | [§9.506](../../docs/decisions/9.506.md) |
| 帯の字を落とすしきい値は**字を全部出して要る幅を測って**決める（111.5em＝追加の字／96.7em＝全部の字） | `test_scbar.js` | [§9.506](../../docs/decisions/9.506.md) |
| 読込のチップは「読込 23:14」（一覧の「元データ 9/17 10:14」と同じ「名前 値」）。絵は段・操作と重ねない（↺＝履歴・電卓＝再計算） | `test_scbar.js` | [§9.506](../../docs/decisions/9.506.md) |
| 過去履歴は段「履歴」（見るだけ）。材料は予定の表そのもの・組み立ては Rust の`schedule_history.rs`の1箇所 | `test_parity.rs`・`test_schistui.js` | [§9.502](../../docs/decisions/9.502.md) |
| 履歴の時刻は出どころつき。設備停止は時刻があればその時刻、無ければ「入れた→外した」と「見積」。自動の時刻を手入力と言わない | `test_parity.rs`・`test_sctimes.js` | [§9.502](../../docs/decisions/9.502.md)・[§9.882](../../docs/decisions/9.882.md) |
| 履歴の既定の日は現場歴の今日（サーバーが答える・単位「期間」でも）。探す規則は`matches()`の1箇所、字の畳み方は`search_fold()`（画面へ写さない） | `test_parity.rs` | [§9.502](../../docs/decisions/9.502.md) |
| 実績1件は予定の行1本にだけ当たる。有効な行が先に取り、外した行は「外す前に始まった・この設備の実績」のときだけ（`removed_owns()`） | `test_parity.rs` | [§9.502](../../docs/decisions/9.502.md) |
| 段「履歴」も**いまの設備の**内容の列で出す（`switchToHistory()`が控えを揃えてから出す） | `test_schistui.js` | [§9.502](../../docs/decisions/9.502.md) |
| 表示列の候補の土台は仕掛の元データの列名（`scLoadWorkColumns()`の1箇所）。`S.columns`（画面がいま持つ表）に頼らない | `test_sccolpanel.js` | [§9.501](../../docs/decisions/9.501.md) |
| 候補は材料が変わったときだけ作る（`scMemo()`）。予定の`detail`／`joined`をその場で書き換えたら`touchContentCandidates()` | `test_sccolpanel.js` | [§9.501](../../docs/decisions/9.501.md) |
| 仕掛一覧は見え方（伏せるロット・出す列）が変わるときだけ描き直す。描いた状態は`hiddenLotSet()`の口で控える | `test_sccolpanel.js` | [§9.501](../../docs/decisions/9.501.md) |
| 小計の設定は「表示」の畳む段。中は決める順の番号付きの節、集計の項目は見出しと欄が同じ格子の表＋見本 | `test_scsubtotal.js` | [§9.500](../../docs/decisions/9.500.md) |
| 「表示」の畳む段の開け閉めは`SC_VIEW_ACCS`／`setViewAcc()`の1箇所（開けたら他を畳む） | `test_scsubtotal.js`・`test_scdragscroll.js` | [§9.500](../../docs/decisions/9.500.md) |
| 小計は**1行**。「行」の集計の器は列の真下から右隣の集計の無い列まで広げる（縦に積まない）。式は最後の器の後ろ | `test_scsubtotal.js` | [§9.499](../../docs/decisions/9.499.md) |
| 小計は**集計の項目の並び**。集計は`SC_SUBTOTAL_AGGS`、式は`WL.formula`、書式は`WL.cellFormat`（仕組みを足さない） | `test_scsubtotal.js` | [§9.498](../../docs/decisions/9.498.md) |
| 小計の式が引く名前は`subtotalItemName()`の1箇所。古い保存（`cols`）は`subtotalItemsOf()`が読み替える | `test_scsubtotal.js` | [§9.498](../../docs/decisions/9.498.md) |
| 小計の桁と単位は**別々に**決まる（決めたほうは書式・決めていないほうは材料なり）。自動の桁は`subtotalAutoDec()`の1箇所 | `test_scsubtotal.js` | [§9.498](../../docs/decisions/9.498.md) |
| 小計「行」の揃えは**その列の1マスの中**（`subgrid`＋中身の器`.sc-st-in`）。入らなければ列の左端から伸ばす | `test_scsubtotal.js` | [§9.499](../../docs/decisions/9.499.md) |
| 小計の式を読めない理由は`subtotalFormulaError()`の1箇所（無い名前も）。引く値が読めない区切りでは計算しない。数えるのは全部の項目 | `test_scsubtotal.js` | [§9.498](../../docs/decisions/9.498.md) |
| 集計の項目の「計算」は集計した値へ続けて当てる（`÷1000×0.8`＝`[値]/1000*0.8`）。式の形は`subtotalExprOf()`の1箇所 | `test_scsubtotal.js` | [§9.503](../../docs/decisions/9.503.md) |
| 小計に見せる物（札・区切りの名前・ロット数・項目）はどれも入切できる。隠した項目も式の材料。何も見せないなら行を作らない | `test_scsubtotal.js` | [§9.503](../../docs/decisions/9.503.md) |
| 小計の「行」を置く行は`subtotalUnits()`が答える（上＝区切りの最初の行・下＝最後の行）。描く側は前か後ろへ置くだけ | `test_scsubtotal.js` | [§9.503](../../docs/decisions/9.503.md) |
| 小計の左・中央・右は1本の並びを**行の箱の中で**寄せる（格子にまたがせると余りの列ぶんはみ出す）。項目の名前を添える | `test_scsubtotal.js` | [§9.503](../../docs/decisions/9.503.md) |
| 「行」の小計はまとめとは別の軸、「ラベル」は**まとめの見出しの行**に書く。並びは`subtotalUnitList()`の1本 | `test_scsubtotal.js` | [§9.493](../../docs/decisions/9.493.md)・[§9.503](../../docs/decisions/9.503.md) |
| 小計が数えるのは作業ロットだけ（`subtotalCounted()`の1箇所）。子ロットは親の1本 | `test_scsubtotal.js` | [§9.493](../../docs/decisions/9.493.md) |
| 合計は数として読めた値だけ。読めない・単位の違う値は0で足さず`*`と件数で言う | `test_scsubtotal.js` | [§9.493](../../docs/decisions/9.493.md) |
| ICASコピーの最初の1行は`区切らずにつなぐ`（普通の行）。触っていない旧い例の2本は片付ける | `test_lotcopy.js` | [§9.462](../../docs/decisions/9.462.md) |
| 【§9.514で撤回】仕掛落ちの「着手」は作業中扱い（いまは完了にし、時刻は人が入れる） | `test_actualmatch.rs` | [§9.462](../../docs/decisions/9.462.md) |
| 完了にならない理由は`advance_note()`の1箇所が答え、行の印（橙）で出す。全行共通の理由は知らせで1回 | `test_actualmatch.rs` | [§9.462](../../docs/decisions/9.462.md) |
| ロット番号の**横に**LotDspの的（字は押す形にしない）。的が`data-lot-dsp`を名乗り、道は`base.js`の1本 | `test_lotcopy.js`・`test_screport.js` | [§9.460](../../docs/decisions/9.460.md) |
| 追加は**操作に身元（`操作ID`）を持たせ、同じ身元は2回適用しない**（再送は止めない） | `test_plandup.js` | [§9.438](../../docs/decisions/9.438.md) |
| 行間の差し込みの札が書くのは**「どこへ入るか」だけ**。何ができるかは線の`title`と`#scSplitHint`が持つ | `test_scinsert.js` | [§9.439](../../docs/decisions/9.439.md) |
| 札は**当たり判定を持たない**（押せるのは線だけ）。押せる箱を2つ重ねると下の行のボタンを食う | `test_scinsert.js` | [§9.439](../../docs/decisions/9.439.md) |
| 位置を決めた札に**「やめる」は持たない**（窓を閉じれば`clearInsertPin()`を通る。外す道は1本） | `test_scinsert.js` | [§9.439](../../docs/decisions/9.439.md) |
| 差し込み案内は**3段**（`SC_INSERT_GUIDES`）。`off`でも**掴んで運ぶ間の線は出す**（`insertByDrag`） | `test_scinsert.js` | [§9.439](../../docs/decisions/9.439.md) |
| `off`を選んだら**できないと書く**。固定したあとは`line`でも札を出す（状態を色だけで伝えない） | `test_scinsert.js` | [§9.439](../../docs/decisions/9.439.md) |
| 身元は**行と同じINSERTで**入れる。有効・無効は見ない（消した予定も適用済み） | `test_plandup.js` | [§9.438](../../docs/decisions/9.438.md) |
| 身元を足すのは**追加だけ**（更新・削除・並べ替えは2回書いても増えない） | `test_plandup.js` | [§9.438](../../docs/decisions/9.438.md) |
| 身元は**積むときに1回だけ**作る（投げ直しで作り直さない・時刻から作らない） | `test_plandup.js` | [§9.438](../../docs/decisions/9.438.md) |
| 設備停止が入る位置は`stopBefore()`の1箇所（帯の字・入れる位置・時刻の見積）。固定した位置はその場で読み、落とした位置は1回きり | `test_stoppos.js` | [§9.517](../../docs/decisions/9.517.md) |
| 設備停止の追加は**左＝停止内容（全高・1列）／右上＝カード（2/3幅）／右下＝内訳の列＋いま入れた**。足元の帯は§9.402で撤回 | `test_stopflow.js`・`test_scstop.js` | [§9.402](../../docs/decisions/9.402.md) |
| 時間は**目盛り**。顔ぶれは時間マスタの選択肢そのもの。無い分は「その他の分…」で打ち、**打った分は目盛りに1本足して**つまみを立てる | `test_stopflow.js` | [§9.402](../../docs/decisions/9.402.md) |
| 設備名は**窓の題**が言う（カードの行き先には出さない）。入る位置と時刻はカードの1行 | `test_scstop.js` | [§9.402](../../docs/decisions/9.402.md) |
| 入れたものは「いま入れた」の列に並び、**窓を閉じるまで取り消せる**（合計も出す）。外す道は`removeEntries()`の1本 | `test_stopflow.js` | [§9.402](../../docs/decisions/9.402.md) |
| 内訳を持たない停止内容では**空の列を置かず「どこへ入るか」を出す**。無いことはカードの見出しが言う | `test_scstop.js` | [§9.402](../../docs/decisions/9.402.md) |
| ICASコピーは**ルールが1本も無くても必ずつなぐ**。素のつなぎ方は**区切り無しの連結**（§9.403で半角スペースから改めた）。無いことを断る理由にしない | `test_lotcopy.js` | [§9.403](../../docs/decisions/9.403.md) |
| 設備停止は「内容 →（内訳）→ 時間」の手順で入れる。窓は開かず一覧と入れ替える | `test_stopflow.js` | [§9.389](../../docs/decisions/9.389.md) |
| 一覧の上端は動かさない。案内は一覧の**下**の「知らせの棚」（`#scNotices`）へ | `test_scbar.js` | [§9.397](../../docs/decisions/9.397.md) |
| 行の右クリックは**作業導線の順に群で束ねる**（進める→直す→増やす・写す→選ぶ・並べる→画面→外す）。群は5件以下、**中身の無い群は出さない** | `test_scstop.js` | [§9.399](../../docs/decisions/9.399.md) |
| 予定の行の複製を出すのは**申し送りだけ**。設備停止・作業・枠には出さない（顔ぶれは`DUPLICABLE_KINDS`の1箇所） | `test_scstop.js` | [§9.401](../../docs/decisions/9.401.md) |
| Deleteで外すのも`removeEntries()`の1本を通す。欄・IME変換中・窓が開いている間は取らない。Backspaceは取らない | `test_scpick.js` | [§9.399](../../docs/decisions/9.399.md) |
| 帯（ヘッダーの操作列）は1行のまま。譲るのは**状態の文字だけ**（押せる物は縮ませない） | `test_scbar.js` | [§9.397](../../docs/decisions/9.397.md) |
| 設備停止は左＝一覧／右＝設定の2ペイン。一覧と入れ替えない（§9.389の作法を撤回） | `test_stopflow.js` | [§9.397](../../docs/decisions/9.397.md) |
| 内訳と時間は**最初から選ばれている**。進むボタンの字は「いま入るもの」そのもの | `test_stopflow.js` | [§9.397](../../docs/decisions/9.397.md) |
| 段が増えるのは**下を持つ内訳を選んだときだけ**（空の段を出さない）。1段目を選び直したら2段目は捨てる | `test_stopflow.js` | [§9.390](../../docs/decisions/9.390.md) |
| 予定へ渡すのは**いちばん下の内訳のID**1つ。1段目は`stopSub`のまま・2段目は`stopSub2`（既存の集計を割らない） | `test_stopflow.js` | [§9.390](../../docs/decisions/9.390.md) |
| 内訳の札は題名の一部ではない。答えるのは`nonWorkSubText()`の1箇所（紙も同じ1本） | `test_stopflow.js` | [§9.389](../../docs/decisions/9.389.md) |
| 予定の内訳（サブカテゴリ）は`[明細JSON]`。触れるのは**設備停止の行だけ**（作業の写しを潰さない） | `test_planwrite.rs` | [§9.389](../../docs/decisions/9.389.md) |
| 作業スケジュールの「開始」は着手できる**全行**に出す（次の1本は現場が自由に選ぶ。先頭N行に絞らない） | `test_workable.js` | [§9.339](../../docs/decisions/9.339.md) |
| 送り出した画面は**来た道の段へ戻す**（`open({mode})`）。段の名前は`SC_MODES`の1箇所 | `test_bladeui.js` | [§9.407](../../docs/decisions/9.407.md) |
| 設備停止の行き先は`設備停止マスタ`の`[連携機能]`。行は持たない・語彙はサーバー | `test_bladeset.rs`・`test_bladeui.js` | [§9.377](../../docs/decisions/9.377.md) |
| 行き先の的は題名の横に別に立てる（行いっぱいは「選ぶ」・ダブルクリックは「直す」） | `test_bladeui.js` | [§9.377](../../docs/decisions/9.377.md) |
| 予定の写しは「画面に出している項目だけ」元データから取り込み直す。空は「変わった」と読まない | `test_srcsync.js` | [§9.375](../../docs/decisions/9.375.md) |
| 写しへ書き戻すのは`merge_detail()`（`schedule_plan_write.rs`）の1箇所。渡した鍵だけ重ね、作業の行だけ | `test_srcsync.js` | [§9.375](../../docs/decisions/9.375.md)・[§9.792](../../docs/decisions/9.792.md) |
| 外した予定は「仕掛にまだ在るとき」だけ一覧へ戻す。在席は3値・不明なら戻す | `test_wipgone.js` | [§9.368](../../docs/decisions/9.368.md) |
| 選んだ予定のロット番号はつないでコピーできる。つなぎ方は`WL.lotCopy.joinLots()`の1箇所 | `test_lotcopy.js` | [§9.368](../../docs/decisions/9.368.md) |
| 書込が失敗したら必ず理由を言う。`onFailure`があることを「知らせた」と数えない（見出しは`SC_OP_LABEL`の1箇所） | `test_scfail.js` | [§9.372](../../docs/decisions/9.372.md) |
| 失敗は「開発へ報告できる形」で残す。文脈は画面が`WL.feedback.provide()`で名乗る（土台に画面の知識を書かない） | `test_feedback.js` | [§9.373](../../docs/decisions/9.373.md) |
| 報告は「人が読む形＋機械で読む1行（`WLFB1`）」。足あとは必ず失敗で終わる。版は控えてから使う | `test_feedback.js` | [§9.373](../../docs/decisions/9.373.md) |
| 掴んでいる間は器の縁で表を送る。判定は「予定の画面の上でドラッグ中か」の1つ（掴んでいる物で数えない） | `test_scdragscroll.js` | [§9.374](../../docs/decisions/9.374.md) |
| 色と濃さの意味は「表示」に畳む。見本は**実物と同じクラス**で描く（色を書き写さない） | `test_scdragscroll.js` | [§9.374](../../docs/decisions/9.374.md) |
| 動かせない行は掴んだ時点で理由を言う。判定は`reorderableEntry()`と同じ順で見る | `test_scfail.js` | [§9.372](../../docs/decisions/9.372.md) |
| 区切りは「あたった決まりを書いた順にぜんぶ重ねる」。区切り文字は1文字に限らない（空白だけでも可） | `test_lotcopy.js` | [§9.371](../../docs/decisions/9.371.md) |
| さかのぼりの起点はサーバーの`history_from()`が1箇所で答える | `test_schistory.js` | [§9.366](../../docs/decisions/9.366.md) |
| 済んだ行の代表時刻は`actual.startAt`→`actual.endAt`→`finishedAt`の順 | `test_schistory.js`・`test_scrowstyle.js` | [§9.366](../../docs/decisions/9.366.md) |
| 稼働カレンダーは足りなくなったら伸びる | `test_scload.rs` | [§9.291](../../docs/decisions/9.291.md) |
| 開始ボタンを作る場所は2つある。文字とHTMLは1箇所 | `test_workable.js` | [§9.51](../../docs/decisions/9.51.md) |
| 作業日・直を直す道は行の右クリックからも辿れる。判定は`frameInsertable()`の1箇所、窓は「どこへ入るか」を先に言う | `test_scframe.js` | [§9.376](../../docs/decisions/9.376.md) |
| 空の日付・直の枠は「ここから先の起点を進めるだけ」 | `test_scframe.js` | [§9.238](../../docs/decisions/9.238.md) |
| 申し送り（コメント）は時間を取らない | `test_sccomment.js` | [§9.189](../../docs/decisions/9.189.md) |
| 書込のあとは予定の時刻を取り直す | `test_scundecided.js` | [§9.185](../../docs/decisions/9.185.md) |
| 現場歴の日付補正は勤務区分マスタの1列 | `test_workdate.rs` | [§9.195](../../docs/decisions/9.195.md) |
| 同じ材料なら作り直さない | — | [§9.198](../../docs/decisions/9.198.md) |
| 予定の起点は5分刻みへ切り上げる | — | [§9.198](../../docs/decisions/9.198.md) |
| 「表示範囲」は「さかのぼり」と言い、起点の日時を出す | — | [§9.198](../../docs/decisions/9.198.md) |
| 取りに行った応答は「いつの分か」で捨てる | `test_scsave.js` | [§9.200](../../docs/decisions/9.200.md) |
| 赤いまま残っている網は網ではない | — | [§9.200](../../docs/decisions/9.200.md) |
| 分割ありの親ロットは子ロットをぶら下げて予定へ入る | `test_scsplit.js` | [決まり](../../docs/decisions/rules-misc.md) |
| 見積の出どころは4段で、順番を入れ替えないこと | `test_eqstd.rs` | [§9.114](../../docs/decisions/9.114.md) |
