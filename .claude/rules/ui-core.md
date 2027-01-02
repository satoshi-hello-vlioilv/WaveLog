# 画面の土台（89件）

索引: [規則の置き場](README.md)｜入口: [CLAUDE.md](../../CLAUDE.md)

`WL` 名前空間・窓（モーダル）・メニュー・拡張の登録表

行は**守ることだけ**を書いてある。なぜそうなのか・実測値・撤回した案・踏んだ罠は
「くわしく」の先（[`docs/decisions/`](../../docs/decisions/README.md)）にある。
**直す前にその先を開くこと。**「固定する網」は `tests/run_all.sh <名前>` で回す。

| 守ること | 固定する網 | くわしく |
| --- | --- | --- |
| マスタから読んだ設定を覚えるなら`WL.masterNews.no()`を一緒に持ち、違えば次に使うとき読み直す（読めなければ前のまま） | `test_masternews.js` | [§9.930](../../docs/decisions/9.930.md) |
| `fetch`を直に呼ばない。JSON は`api()`、それ以外は`WL.base.reach()`（届かない理由・共有の知らせを1か所で受ける） | `test_dashsave.js` | [§9.920](../../docs/decisions/9.920.md) |
| 受け取り手の無い失敗を拾うのは`feedback.js`の1か所（最後の受け皿）。呼ぶ側が何をしようとしたかを言うのが先 | `test_feedback.js` | [§9.917](../../docs/decisions/9.917.md) |
| SQLite の英語の理由を日本語へ言い直すのは`WL.base.plainError()`の1か所。口ごとに書き直さない・生の字は報告に残す | `test_plainerror.js` | [§9.913](../../docs/decisions/9.913.md) |
| 標準の数の欄で読めない打ち方（「25-」）は、離れるとき打つ前の値へ戻して言う（`putBack()`の1か所）。空として受けない | `test_numfield.js` | [§9.900](../../docs/decisions/9.900.md) |
| 標準の数の欄（`type=number`）へ打った「,」「。」を読み替えるのは`number-field.js`の1か所。画面ごとに配らない | `test_numfield.js` | [§9.897](../../docs/decisions/9.897.md) |
| 日付・時刻の欄は`change`で受けるだけでよい。打ち終えた値だけが1回届く（`time-field.js`が文書の入口で止める） | `test_datefield.js`・`test_timefield.js`・`test_fixedstart.js` | [§9.892](../../docs/decisions/9.892.md)・[§9.893](../../docs/decisions/9.893.md) |
| 同じ知らせは積み重ねない。`showToast()`が同じ`key`（省くと題と本文）の1枚を書き換える | `test_reckeepui.js` | [§9.872](../../docs/decisions/9.872.md) |
| 浮く面は開いたその場で Esc を受ける（遅らせるのは外を押した合図だけ）。窓の上の面は`WL.popMenu`に載せる | `test_popmenu.js`・`test_oplimit.js`・`test_rplayout.js` | [§9.866](../../docs/decisions/9.866.md) |
| 条件・設備・期間を替えて取り直す所は`WL.base.turns()`で番を取り、待ち終わったら確かめてから描く（読み中の頼みを断らない） | `test_lateanswer.js`・`test_listswitch.js` | [§9.852](../../docs/decisions/9.852.md) |
| 画面を勝手に替えてよいか（移る・読み直す）は`WL.closeGuard.idle()`の1か所（失う物・見えている面・入力中） | `test_equipserverui.js`・`test_serverupdateui.js` | [§9.849](../../docs/decisions/9.849.md) |
| 更新を頼まれた窓は、待つあいだはヘッダーの札1つ、秒読みだけ下の帯。帯は焦点を取らない | `test_serverupdateui.js` | [§9.843](../../docs/decisions/9.843.md) |
| 浮く面が開いているかは、在るかでなく見えているか（大きさ）で見る（隠れた面がいつも在る） | `test_serverupdateui.js` | [§9.843](../../docs/decisions/9.843.md) |
| ブラウザの人が設備を選ぶ・移る・見るだけになるのは`WL.equipServer`の1か所。直す道具は`watching()`を見る | `test_equipserverui.js` | [§9.839](../../docs/decisions/9.839.md) |
| 後から読まれる部品も使う支度は`WL.boot.loaded`を待つ（`onReady`は自分より後の JS を待たない） | `test_equipserverui.js` | [§9.839](../../docs/decisions/9.839.md) |
| ブラウザの申し込みと許可の札は`WL.browserUse`の1か所。席は帯と測定画面の左の下の2つ（出入りしてもほかの物を動かさない） | `test_browserui.js` | [§9.837](../../docs/decisions/9.837.md) |
| ブラウザかは`WL.base.inBrowser()`、身元は`WL.base.newId()`の1か所（`crypto.randomUUID`は http://PC名 では無い） | `test_browserui.js` | [§9.837](../../docs/decisions/9.837.md) |
| ブラウザで押しても答えられない物は出さない（測定・この PC の物。マスタは定義の`serverOnly`） | `test_browserui.js` | [§9.837](../../docs/decisions/9.837.md) |
| デモ中は全幅の帯の1つで言う（`WL.demoMode`・チップは持たない）。入口は「表示」の節、効くのは開き直したあと | `test_demoui.js` | [§9.738](../../docs/decisions/9.738.md) |
| 起動時の画面は`WL.startView`の1箇所（既定はダッシュボード・「表示」の節で端末ごとに選ぶ）。ダッシュボードは左メニューのいちばん上（ホーム） | `test_homenav.js` | [§9.630](../../docs/decisions/9.630.md) |
| 畳んだ入口から本物を押したら、本物の面は畳んだ入口の下に出す（`WL.popMenu.proxy()`） | `test_filterbarui.js` | [§9.612](../../docs/decisions/9.612.md) |
| 推奨の更新の知らせはヘッダーの状態の札1つ（`WL.updateNotice`・★だけ琥珀・▾）。押すと`.wl-menu`の面。本文を覆わない・押しのけない | `test_releaseui.js` | [§9.609](../../docs/decisions/9.609.md) |
| 【§9.610で改めた】版の管理は LotScope の型（丸い札・新しい版は「配る ▾」・古い版は「戻す ▾」）。琥珀は推奨の更新の意味にだけ | `test_releaseui.js`・`test_appupdateui.js` | [§9.609](../../docs/decisions/9.609.md) |
| 使っている人への知らせは推奨の更新の札だけ。通常の配布では何も出さない（「新しい版あり」は外した） | `test_releaseui.js`・`test_presenceui.js` | [§9.610](../../docs/decisions/9.610.md) |
| 版の管理は「1行＝名前｜値」（①置く②配る版③各 PC・新しい PC）＋表。説明は ⓘ。配り方は②の`.mm-seg`（通常｜★推奨） | `test_releaseui.js`・`test_appupdateui.js` | [§9.610](../../docs/decisions/9.610.md) |
| ZIP を置いている最中は表の先頭の行で進む（列は`<colgroup>`で固定・配る系は押せない形・▾ を残さない・棒は青緑） | `test_releaseui.js` | [§9.610](../../docs/decisions/9.610.md) |
| Enter で次の入力欄へは`WL.base.enterMoves(root)`の1箇所。Enter を自分で使う欄（`data-enter-own`等）からは奪わない | `test_entermove.js` | [§9.606](../../docs/decisions/9.606.md) |
| 窓の小見出しはいる画面の名前（`WL.base.whereName()`）・題は中身（無ければ文の最初の1文）・決めるボタンは動詞（`confirmLabel`） | `test_modalwords.rs`・`test_mmunify.js` | [§9.604](../../docs/decisions/9.604.md) |
| 同じ操作は同じ言葉: 削除の決めるボタンは「削除する」、やめる側は既定の「キャンセル」（言い換えを渡さない） | `test_modalwords.rs` | [§9.604](../../docs/decisions/9.604.md) |
| 保存していない変更を捨てるかを聞く窓は`WL.mm.confirmDiscard()`の1つ（題・ボタン「変更を捨てる｜戻って続ける」・赤が同じ） | `test_modalwords.rs` | [§9.604](../../docs/decisions/9.604.md) |
| 窓の頭は白・下に線1本（`.settings-dialog`も編集窓と同じ）。種類の印は`kind`、事実の札は`facts`（文に無い事実だけ） | `test_mmunify.js` | [§9.604](../../docs/decisions/9.604.md) |
| 盤の画面は帯を持たない。対象は`scopeBarHtml()`の札の行・結果は`headSay()`・状態は`setHeadState()`（どれも`WL.mm`） | `test_mmboard.js` | [§9.602](../../docs/decisions/9.602.md) |
| 1つだけ選ぶ2〜4択は`.mm-seg`の1つ（1枚の枠を割った形・選んだ札は青緑の塗り。紺の切り替えを作らない） | `test_mmboard.js` | [§9.602](../../docs/decisions/9.602.md) |
| 頭の副の操作は`setHeadActs({more})`の ⋯ のメニュー（主の操作は1つ・⋯ も1つ・`plus:false`で「＋」を外す） | `test_mmset.js`・`test_mmunify.js` | [§9.601](../../docs/decisions/9.601.md) |
| 専用の画面の窓の ⋯ は`WL.mm.editorMore()`が名乗る（閉じたら持ち越さない）。窓の中のメニューの Esc はメニューだけ閉じる | `test_mmset.js` | [§9.601](../../docs/decisions/9.601.md) |
| 「戻る」の前に画面が聞ける（`registerView({beforeLeave})`・断られたら留まる）。保存していない変更を黙って捨てない | `test_mmpane.js` | [§9.598](../../docs/decisions/9.598.md) |
| 全幅と戻るは画面が名乗る（`registerView({focus,back})`）。答えは`enterView()`。戻る先は入る直前の左メニューの行き先で、字にその名前 | `test_mmshell.js` | [§9.593](../../docs/decisions/9.593.md) |
| 式を文のように組み立てる部品は`WL.formulaBuilder`の1箇所（節＝列・見方・値・比べ方を「かつ／または」で）。式の字へ変えるだけ、見方の語彙は呼ぶ側（`hows`） | `test_stoprulemaster.js` | [§9.590](../../docs/decisions/9.590.md) |
| 押し続けると続けて動くボタンは`WL.base.holdRepeat()`の1箇所（400ms後からくり返し・`false`で止まる・離した合図は窓で受ける） | `test_opwidget.js` | [§9.585](../../docs/decisions/9.585.md)・[§9.828](../../docs/decisions/9.828.md) |
| 打つたびに描き直す欄は`WL.base.onTyped()`の1箇所（日本語の変換中は待ち、確定で1回）。候補の器は変換中の ↑↓・Enter を取らない | `test_bladepick.js` | [§9.573](../../docs/decisions/9.573.md) |
| ファイルの保存は`WL.base.saveBlob()`／`saveFrom()`の1箇所。添付へページを移さない（断られると画面が JSON に置き換わる） | `test_saveio.js` | [§9.551](../../docs/decisions/9.551.md) |
| ⓘ の説明は`WL.popMenu.tips()`の1箇所（`[data-tip]`・器は`peek()`）。押しても閉じない | `test_setpage.js` | [§9.583](../../docs/decisions/9.583.md) |
| 乗せると浮く面は`WL.popMenu.peek()`の1箇所（鍵盤の焦点だけで開く・乗せた物の下か上。横へ出さない） | `test_equse.js`・`test_partboards.js` | [§9.542](../../docs/decisions/9.542.md) |
| 入力欄の候補の器は`WL.popMenu.suggest()`の1箇所。判定表のセルは**↑↓で選ぶまで選ばない**（`pick:false`） | `test_bladepick.js`・`test_formula.js` | [§9.529](../../docs/decisions/9.529.md) |
| ×で失うものは画面が`WL.closeGuard.hold()`で名乗る（土台は中身を知らない） | `test_appquit.js` | [§9.556](../../docs/decisions/9.556.md) |
| 進み具合の帯は`WL.progress`の1箇所（RNE抽出・版を置く）。割合が分からない段は棒を往復させる | `test_appupdateui.js`・`test_density.js` | [§9.556](../../docs/decisions/9.556.md) |
| 「画面を印刷」の中身と説明は画面が名乗る（`registerView({print, printHint})`）。名乗らない画面はブラウザの印刷 | `test_screenprint.js` | [§9.525](../../docs/decisions/9.525.md) |
| 骨組みのHTMLは`index.html`の`<template id="tpl-名前">`、複製は`WL.template()`の1箇所。Jinjaの構文の字を書かない | `test_loadorder.rs` | [§9.522](../../docs/decisions/9.522.md) |
| 状態から組む所は差し込み口`<i data-tpl-slot="名前">`で、JSが名前で渡す。渡し忘れ・余りは名前を言って止まる | `test_loadorder.rs` | [§9.522](../../docs/decisions/9.522.md) |
| 操作列の相乗り（`compactToolbar`）は**入るときだけ**。載せるかは`fitViewToolbar()`が測って決め、見張りは`ResizeObserver`の1つ | `test_headbar.js` | [§9.509](../../docs/decisions/9.509.md) |
| 【§9.610で外した】古い版の知らせは**左メニューの版のバッジの隣に字1つ**（面なし・場所を動かさない）。`null`で消さない・再起動待ちとレールでは出さない | `test_presenceui.js` | [§9.515](../../docs/decisions/9.515.md) |
| 「この端末の見え方」の3つは同じ形で読める（`WL.uiSize`／`WL.duration`／`WL.loader`） | `test_uisize.js` | [§9.433](../../docs/decisions/9.433.md) |
| **「表示」という名のボタンは1つだけ**（ヘッダー）。画面は`WL.lookSettings.register()`で節を名乗る | `test_uisize.js`・`test_scbar.js` | [§9.444](../../docs/decisions/9.444.md) |
| デスクトップの起動アイコンの盤は「表示」の節（`when`を持たない＝どのモードでも）。共通設定に残すのは状態と行き先だけ | `test_uisize.js`・`test_setpage.js` | [§9.445](../../docs/decisions/9.445.md) |
| 開けない行き先は押す形にしない。開けるかは名乗り手が答える（`WL.openLookSettings.available()`） | `test_uisize.js` | [§9.445](../../docs/decisions/9.445.md) |
| 押すと何が起きるか（作る／作り直す／上書き／付け替え）は`shortcutPlan()`の1箇所。ボタンの字も注意の1行も同じ答えから出す | `test_uisize.js` | [§9.446](../../docs/decisions/9.446.md) |
| 土台は画面の作りを知らない。器だけ渡し、出すのは`when()`が真のときだけ。同じ`key`は差し替わる | `test_uisize.js` | [§9.444](../../docs/decisions/9.444.md) |
| 節へ渡す器は**文書に付けてから**`render(host)`を呼ぶ。メニューの上に重ねた窓（`.record-modal`）の中は「外」と数えない | `test_uisize.js` | [§9.486](../../docs/decisions/9.486.md) |
| **この端末の見え方を「予定を動かせる権限」で塞がない**（別の軸。§9.207が列で踏んだのと同じ取り違え） | `test_scinsert.js` | [§9.444](../../docs/decisions/9.444.md) |
| **節の見出しを本文より小さくしない**（`--fs-tiny`＝9.5pxは付随情報の寸法）。窓は320px以上 | `test_uisize.js` | [§9.444](../../docs/decisions/9.444.md) |
| 見え方が変わったら`wl:look-change`で知らせる（いまの値を出す画面が塗り直す） | `test_uisize.js` | [§9.433](../../docs/decisions/9.433.md) |
| 入口は増やさず**行き先**を置く。畳んだ入口の説明には節を全部書く | `test_uisize.js` | [§9.433](../../docs/decisions/9.433.md) |
| 読み込み中の並びは`WL.loader.html()`の1箇所（`<i>`は`WL.loader.SLOTS`＝9つ）。呼ぶ側が自前の形を書かない | `test_uisize.js` | [§9.436](../../docs/decisions/9.436.md) |
| 見た目の型は**器そのもの**が名乗る（`.wl-ld[data-ld]`）。祖先に付けると、見本を並べた盤で取り違える | `test_uisize.js` | [§9.436](../../docs/decisions/9.436.md) |
| 顔ぶれが器に入らなくなったら**広い場所へ移し、狭い入口には行き先といまの値だけ**を残す | `test_uisize.js` | [§9.436](../../docs/decisions/9.436.md) |
| 選ぶ面が2つ以上あるとき、**印を付ける役も1箇所**（`WL.loader.mark()`）。描いた直後に呼ぶ | `test_uisize.js` | [§9.436](../../docs/decisions/9.436.md) |
| 「この端末の見え方」の入口は「表示」バッジの1つ。節を足す（入口は増やさない） | `test_uisize.js` | [§9.421](../../docs/decisions/9.421.md) |
| 第三者のCSS/JSは**同梱**し、許諾は`static/vendor/<名前>/LICENSE`へ置く | `test_uisize.js` | [§9.421](../../docs/decisions/9.421.md) |
| 【§9.556で撤回】終了したらタブも閉じる。断られたときだけ案内を出す | `test_appquit.js` | [§9.409](../../docs/decisions/9.409.md) |
| 拡張は登録表へ: あとに足す`on`／前で断る`gate`／丸ごと持つ`own`（`WL.measureHooks`・`WL.listHooks`）。被せも全置換も作らない | `test_patchlint.rs`・`test_tolscale.js` | [§9.352](../../docs/decisions/9.352.md) |
| 押す形をやめたら`cursor:pointer`も消す。押しても何も起きない物に指のカーソルを出さない | — | [§9.385](../../docs/decisions/9.385.md) |
| マウスを乗せたら**押せることを動きで**言い（1px持ち上げ）、**仲間は群ごと薄く光らせる**（9%）。濃くすると選択中と誤読される | `test_msteps.js` | [§9.396](../../docs/decisions/9.396.md) |
| 初回の案内は帯の1箇所。空の器は「ここに何が出るか」だけを言う | `test_uiux.js` | [§9.343](../../docs/decisions/9.343.md) |
| **浮いて出る面は`.wl-menu`の1つ**を名乗る（器を新しく作らない）。違いは修飾子だけが持つ | `test_popmenu.js` | [§9.448](../../docs/decisions/9.448.md) |
| 置き場所・外クリック・Esc・矢印キー・`role`は`WL.popMenu`の1箇所。呼ぶ側へ書き写さない | `test_popmenu.js` | [§9.448](../../docs/decisions/9.448.md) |
| 浮きメニューの寸法は**面ごとに違ってよい**。揃えるのは値ではなく**値の置き場** | `test_popmenu.js` | [§9.449](../../docs/decisions/9.449.md) |
| 面の値は`.wl-menu`のトークンを**その面のブロックで宣言し直す**（既定は列見出し） | `test_popmenu.js` | [§9.449](../../docs/decisions/9.449.md) |
| `role=menu`を名乗るのは**項目を選ぶ面**だけ。読ませる浮きパネルに名乗らせない | `test_popmenu.js` | [§9.448](../../docs/decisions/9.448.md) |
| 窓は`confirmModal`／`alertModal`／`promptModal`の3つだけ。素の`alert`/`confirm`/`prompt`は呼ばない | `test_patchlint.rs`・`test_modalkeep.js` | [§9.342](../../docs/decisions/9.342.md) |
| 窓は1枚しかない。窓の中から窓を開かない（名前を直すのはその場、消すのは行の中で2手） | `test_lotcopy.js` | [§9.368](../../docs/decisions/9.368.md) |
| メニューの入れ子は本体へ足す。1項目のHTMLと配線は`rowMenuItemsHtml`/`bindRowMenuItems`の1箇所 | `test_lotcopy.js` | [§9.368](../../docs/decisions/9.368.md) |
| 入れ子のメニューを閉じるのは「別の項目に留まったとき」だけ。子の中では閉じない | `test_lotcopy.js` | [§9.398](../../docs/decisions/9.398.md) |
| メニューの群の見出しは`button`にしない（`.col-head-menu button`が行き先の寸法を配る）。鍵盤でできることは`kbd`でその場に書く | `test_scstop.js` | [§9.399](../../docs/decisions/9.399.md) |
| 画面の`bodyClass`は自分の`exit`で外す（`enterView`は付けるだけ） | `test_bladeui.js` | [§9.377](../../docs/decisions/9.377.md) |
| `window.*`への新規公開は名前空間経由 | `test_globallint.rs` | [決まり](../../docs/decisions/rules-misc.md) |
| 画面のJSは領域フォルダ。綴りは1つ | `test_loadorder.rs` | [§9.334](../../docs/decisions/9.334.md) |
| 設定の窓は「決める順の番号付きの節」で、同じ値を2箇所に出さない | `test_eqsetup.js` | [§9.257](../../docs/decisions/9.257.md) |
| モーダルは背景クリックで閉じない | `test_modalkeep.js` | [§9.221](../../docs/decisions/9.221.md) |
| 【§9.598で改めた】マスタの1行を直す窓は汎用モーダル1枚（汎用の表のマスタは右の詳細） | — | [§9.222](../../docs/decisions/9.222.md) |
