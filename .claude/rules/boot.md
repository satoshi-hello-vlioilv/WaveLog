# 起動・停止・監視（92件）

索引: [規則の置き場](README.md)｜入口: [CLAUDE.md](../../CLAUDE.md)

デスクトップ版の窓・配る入口と初回のインストール・`#appBoot`・更新・終わり方・在席の監視

行は**守ることだけ**を書いてある。なぜそうなのか・実測値・撤回した案・踏んだ罠は
「くわしく」の先（[`docs/decisions/`](../../docs/decisions/README.md)）にある。
**直す前にその先を開くこと。**「固定する網」は `tests/run_all.sh <名前>` で回す。

| 守ること | 固定する網 | くわしく |
| --- | --- | --- |
| 頼まれた PC が開き直すのは、失う物（`WL.closeGuard`）が無く、30秒数えたあとだけ。入れ替えの道は増やさない | `test_serverupdate.rs`・`test_serverupdateui.js` | [§9.843](../../docs/decisions/9.843.md) |
| 業務は窓のプロセスの中の Rust だけで動く（起こすのは RNE の働き手だけ） | `test_rustplan.rs`・`test_faststart.rs` | [§9.758](../../docs/decisions/9.758.md)・[§9.812](../../docs/decisions/9.812.md) |
| 起動は 版をそろえる → 置き場を決める → `wavelog_core::start()` → 画面、の順に1本で進む | `test_faststart.rs` | [§9.740](../../docs/decisions/9.740.md)・[§9.812](../../docs/decisions/9.812.md) |
| 【§9.812で外した】Python が Rust を呼ぶ道（`core_call`） | — | [§9.661](../../docs/decisions/9.661.md)・[§9.812](../../docs/decisions/9.812.md) |
| CSS の連結順・JS の読み込み順は`templates/bundle.list`の1箇所。連結 CSS は Rust が答える | `test_csslint.rs`・`test_loadorder.rs` | [§9.644](../../docs/decisions/9.644.md) |
| 版の答えは`changelog::version_in()`の1か所（窓も版を置く側も）。更新履歴の先頭の版がアプリの版 | `test_changelog.rs`・`test_appupdate.rs` | [§9.832](../../docs/decisions/9.832.md)・[§9.833](../../docs/decisions/9.833.md) |
| 更新履歴の本文は`changelog.json`（1版1行）、起動の段は`boot.json`。`/`・更新履歴は Rust が答える | `test_changelog.rs`・`test_boot.rs` | [§9.645](../../docs/decisions/9.645.md) |
| 版の目録の名前は`plain_name()`の1箇所（区切り・`.`始まりを断る・payload に`db`／`config`を入れない）。サーバーも同じ | `test_appupdate.rs` | [§9.629](../../docs/decisions/9.629.md) |
| 窓の外へ開くのは`http`・`https`・`mailto`だけ（`outside_ok()`の1箇所）。`file:`は開かない | — | [§9.629](../../docs/decisions/9.629.md) |
| 選んだファイルを送る本文はバイト列（`arrayBuffer()`）。`File`をそのまま本文にしない（窓で0バイトで届いた） | — | [§9.615](../../docs/decisions/9.615.md) |
| 推奨の更新の札は置き場の`recommend.json`（版ごと・書くのは`set_recommend()`）。窓の読む`release.json`に入れない | `test_appupdate.rs` | [§9.609](../../docs/decisions/9.609.md) |
| 推奨の更新を知らせるかはRust の`app_update::notice_of()`の1箇所（配る版に札・この PC が違う版・開発の作業ツリーでは出さない） | `test_appupdate.rs`・`test_releaseui.js` | [§9.609](../../docs/decisions/9.609.md) |
| 画面の「開き直して更新」は窓の`/__desktop/restart`（`launch::restart()`・いまの exe を`--after-pid`で起こし直す） | `test_releaseui.js` | [§9.609](../../docs/decisions/9.609.md) |
| 起動画面はいまの段だけを塗る（後の段の知らせは控え、前の段が済んだら当てる・済んだ段は塗り直さない・帯は下げない）。答えは`desktop/splash`の`take()` | `test_splashorder.js` | [§9.606](../../docs/decisions/9.606.md) |
| 版の段は`splash.version()`（字は起動画面の1箇所）。向きは`update::direction()`、開き直す窓へは`--updated`を渡す | `test_splashorder.js`・`test_boot.rs` | [§9.606](../../docs/decisions/9.606.md) |
| 起動の画面が見せる段は4つ。画面の段は`templates/boot.json`、窓の段は`desktop/splash`。技術の言葉を出さない | `test_boot.rs`・`test_bootui.js` | [§9.580](../../docs/decisions/9.580.md)・[§9.812](../../docs/decisions/9.812.md) |
| 窓の起動画面と覆いは同じ分割カード。「アプリを起こす」が済んだ時点で60%（覆いが引き継ぐ値） | `test_bootui.js` | [§9.580](../../docs/decisions/9.580.md)・[§9.812](../../docs/decisions/9.812.md) |
| 終わるときの片付け（書込役・編集セッション・在席）は`life::end()`の1箇所。3秒で見切り、理由を記録へ残す | `test_faststart.rs` | [§9.683](../../docs/decisions/9.683.md)・[§9.768](../../docs/decisions/9.768.md)・[§9.792](../../docs/decisions/9.792.md)・[§9.812](../../docs/decisions/9.812.md) |
| 【§9.812で外した】子を止める`Sidecar::shutdown()`。待ちに上限を付ける決まりは`life::end()`が引き継ぐ | — | [§9.600](../../docs/decisions/9.600.md)・[§9.793](../../docs/decisions/9.793.md)・[§9.812](../../docs/decisions/9.812.md) |
| 【§9.812で外した】Python を止めるときは本物の`pid`が終わるまで待つ | — | [§9.571](../../docs/decisions/9.571.md)・[§9.812](../../docs/decisions/9.812.md) |
| 版の確かめと入れ替えは業務を始める前に済ませる（始めた後は共有の写しを掴むため入れ替えない） | `test_appupdate.rs` | [§9.561](../../docs/decisions/9.561.md)・[§9.812](../../docs/decisions/9.812.md) |
| 終わる入口は×だけ。閉じる前に聞くのは`close.rs`の`Gate`（名乗った画面だけ・2秒で閉じる） | `test_appquit.js` | [§9.556](../../docs/decisions/9.556.md) |
| 版を置く進み具合は`app_update_http::progress()`の1箇所。同時に1本・書きかけは1時間より古い物だけ片付ける | `test_appupdate.rs`・`test_appupdateui.js` | [§9.556](../../docs/decisions/9.556.md) |
| 更新の置き場は local.json → 共有の設定 → 入れた元（`from: install`）→ 既定の順 | `test_appupdate.rs` | [§9.557](../../docs/decisions/9.557.md)・[§9.561](../../docs/decisions/9.561.md)・[§9.812](../../docs/decisions/9.812.md) |
| 置き場は見るだけで作らない（作るのは版を置くとき）。網は一時の置き場を渡す | `test_appupdate.rs` | [§9.557](../../docs/decisions/9.557.md) |
| 新しい PC には共有の**配る入口**（`<置き場>\WaveLog.exe`）のアドレスだけ渡す。入口と渡す設定（`install.json`）は配る版を決めたときに置く | `test_appupdate.rs`・`test_appupdateui.js` | [§9.559](../../docs/decisions/9.559.md) |
| 共有の入口から起こされたら手元の写しへ渡し、アプリが無ければ`%USERPROFILE%\WaveLog`へ配る版を写す（`install::run()`＝更新と同じ道） | `test_appupdate.rs` | [§9.559](../../docs/decisions/9.559.md) |
| 渡す設定は窓が`config/install.json`へ写す（`local.json`は書かない）。マスタの置き場は`paths.setting()`の1か所 | `test_appupdate.rs` | [§9.568](../../docs/decisions/9.568.md) |
| 起動アイコンの既定の名前は「WaveLog」。前の既定の名前の控えは決めた名前と読まない（`chosen_name()`の1箇所） | `test_shortcut.rs` | [§9.627](../../docs/decisions/9.627.md) |
| 起動アイコンが無ければ作るか聞く。答えは`app_shortcut.rs`の`offer`の1箇所。在るかは**行き先**で見る（名前で見ない・みんなのデスクトップも） | `test_shortcut.rs` | [§9.559](../../docs/decisions/9.559.md)・[§9.568](../../docs/decisions/9.568.md) |
| 外した入口（Start.vbs・update.bat など）は`life.rs`の`RETIRED`が片付ける。`.git`のある作業ツリーは触らない | — | [§9.559](../../docs/decisions/9.559.md)・[§9.812](../../docs/decisions/9.812.md) |
| 置き場と配る版は Rust の`app_update.rs`の1か所。各PCをそろえるのは窓の`update::check_and_apply()` | `test_appupdate.rs` | [§9.555](../../docs/decisions/9.555.md)・[§9.800](../../docs/decisions/9.800.md) |
| そろえるのは業務を始める前。届かなければ3秒で打ち切る。sha256 を全部確かめ、途中で失敗したら全部戻す | `test_appupdate.rs` | [§9.555](../../docs/decisions/9.555.md)・[§9.812](../../docs/decisions/9.812.md) |
| 版を消すのは`app_update::delete_version()`の1箇所。配っている版は断る。名前を変えてから消し、その間に配る版に選ばれたら戻す | `test_appupdate.rs` | [§9.584](../../docs/decisions/9.584.md) |
| 画面で消すのは「版を整理する」の整理中だけ（ふだんの行は「この版を配る」だけ・整理中は配るを伏せる） | `test_appupdateui.js` | [§9.584](../../docs/decisions/9.584.md) |
| 版に入れるのは`PAYLOAD`だけ。`db`・`config`は版に入れず、入れ替えでも触らない。同じ版の置き直しは断る | `test_appupdate.rs` | [§9.555](../../docs/decisions/9.555.md) |
| 入口は exe 自身（`desktop\\WaveLog.exe`）。写しへ渡す判断は`launch::plan()`の1箇所。写した物から印を外す（配った物は触らない） | `test_shortcut.rs` | [§9.554](../../docs/decisions/9.554.md) |
| program フォルダは`locate::program_dir()`の1箇所（`--program`→環境変数→exe の上→控え） | `test_shortcut.rs` | [§9.554](../../docs/decisions/9.554.md) |
| 前に`Start.vbs`へ作ったショートカットは起動時に入口へ付け替える（`migrate()`・自分の物だけ） | `test_shortcut.rs` | [§9.554](../../docs/decisions/9.554.md) |
| 窓の版は exe を作ったコミット（CI が埋める）。窓だけ古いかは Rust の`build_info::stale()`の1箇所 | — | [§9.552](../../docs/decisions/9.552.md)・[§9.803](../../docs/decisions/9.803.md) |
| 起動アイコンを決めるのは Rust の`app_shortcut.rs`、`.lnk`を作る・読むのは`lnk.rs` | `test_shortcut.rs` | [§9.552](../../docs/decisions/9.552.md)・[§9.801](../../docs/decisions/9.801.md) |
| 窓の自己診断は保存（1つの画面で1本だけ）と印刷の書類も見る。保存の受け手（`on_download`）は**自己診断のときだけ**付ける（付けると既定の案内が消える） | — | [§9.551](../../docs/decisions/9.551.md) |
| 利用者の起動はデスクトップ版だけ。HTTP の入口`wavelog-serve`は開発と網のため（同じ Rust） | `test_faststart.rs` | [§9.548](../../docs/decisions/9.548.md)・[§9.812](../../docs/decisions/9.812.md) |
| main へは CI が exe を置く（`publish`・作った元の指紋で置き直しを決める）。手で作った exe を足さない | — | [§9.548](../../docs/decisions/9.548.md) |
| 外した物を足すときは`life.rs`の`RETIRED`、端末の手元の物は`RETIRED_LOCAL`へ1行 | — | [§9.548](../../docs/decisions/9.548.md)・[§9.559](../../docs/decisions/9.559.md)・[§9.812](../../docs/decisions/9.812.md) |
| 窓は`desktop/`（Rust）。`/static/`は直に返し、残りは`wavelog_core::answer()`。表に無い道は`no_route`の404 | `test_boot.rs`・`test_rustplan.rs` | [§9.546](../../docs/decisions/9.546.md)・[§9.812](../../docs/decisions/9.812.md) |
| 【§9.812で外した】窓の Python の探し方（PATH の順）と版（`protocol`）の確かめ | — | [§9.546](../../docs/decisions/9.546.md)・[§9.812](../../docs/decisions/9.812.md) |
| 【§9.559で外した】Start.vbs は移行期間のため入口の exe を起こすだけ（写さない）。起動できなければ理由と次の一手 | `test_faststart.rs` | [§9.548](../../docs/decisions/9.548.md)・[§9.554](../../docs/decisions/9.554.md) |
| 起動画面（`desktop/splash`）は`#appBoot`と同じトークン・同じ地。アイコンは`app_icon.rs`が描く（`.ico`を置かない） | `test_boot.rs` | [§9.546](../../docs/decisions/9.546.md) |
| 【§9.833で外した】前の版の窓のための目印`program/sidecar.py` | — | [§9.812](../../docs/decisions/9.812.md)・[§9.833](../../docs/decisions/9.833.md) |
| 裏の仕事を始めるのは`wavelog_core::start()`の1箇所（窓も HTTP の入口も通る） | `test_faststart.rs` | [§9.544](../../docs/decisions/9.544.md)・[§9.793](../../docs/decisions/9.793.md)・[§9.812](../../docs/decisions/9.812.md) |
| 【§9.559で外した】update.bat は**版を最初に言う**（`ready.version_note()`の1箇所・前回の刻印と比べる） | — | [§9.497](../../docs/decisions/9.497.md) |
| 【§9.559で外した】update.bat は確かめる前に作り直せる物を片付ける（`file_cleanup.run_for_update()`）。ショートカットの絵は残す | — | [§9.497](../../docs/decisions/9.497.md) |
| 【§9.812で外した】アプリの外の Python から設定を読む道（`path_config`） | — | [§9.497](../../docs/decisions/9.497.md)・[§9.812](../../docs/decisions/9.812.md) |
| 前の Store 版 Python が専用の写しへ書いた物（起動アイコンの控え）は読むだけ。書くのは本物の場所 | `test_shortcut.rs` | [§9.496](../../docs/decisions/9.496.md)・[§9.801](../../docs/decisions/9.801.md)・[§9.812](../../docs/decisions/9.812.md) |
| 【§9.812で外した】起動前の確認の`say` | — | [§9.495](../../docs/decisions/9.495.md)・[§9.812](../../docs/decisions/9.812.md) |
| 【§9.559で外した】`update.bat`の画面は「結果」と「次にすること」だけ（記録は`to_console=False`で`launcher.log`へ） | `test_faststart.rs` | [§9.431](../../docs/decisions/9.431.md) |
| 【§9.812で外した】起動前の確認（`setup_check`） | — | [§9.431](../../docs/decisions/9.431.md)・[§9.812](../../docs/decisions/9.812.md) |
| 【§9.812で外した】起動前の確認の刻印（`ready.json`） | — | [§9.415](../../docs/decisions/9.415.md)・[§9.812](../../docs/decisions/9.812.md) |
| 【§9.812で外した】再確認の理由の1文（`ready.diff()`） | — | [§9.415](../../docs/decisions/9.415.md)・[§9.812](../../docs/decisions/9.812.md) |
| `program/`に置くのは exe・作った元の指紋だけ。**直下に`.py`も`.bat`も置かない** | `test_faststart.rs` | [§9.406](../../docs/decisions/9.406.md)・[§9.812](../../docs/decisions/9.812.md)・[§9.813](../../docs/decisions/9.813.md) |
| 直下に残すのは、移すと**黙って効かなくなる**`.gitignore`／`eslint.config.mjs`だけ（Start.vbs は§9.559で外した） | `test_faststart.rs` | [§9.406](../../docs/decisions/9.406.md) |
| 前の版の`__pycache__`は「不要ファイルの掃除」で消せる（いまの版は作らない） | `test_cleanup.rs` | [§9.406](../../docs/decisions/9.406.md)・[§9.812](../../docs/decisions/9.812.md) |
| 【§9.812で外した】`_pycache_bootstrap`・`_approot`の順の決まり | — | [§9.406](../../docs/decisions/9.406.md)・[§9.812](../../docs/decisions/9.812.md) |
| 【§9.812で外した】`app_module.flask_app()` | — | [§9.404](../../docs/decisions/9.404.md)・[§9.812](../../docs/decisions/9.812.md) |
| ファイルを移すときは見張り（`pick.txt`・lintの対象・CI）も一緒に動かす | `test_pick.rs` | [§9.404](../../docs/decisions/9.404.md) |
| 起動画面の地は深い紺＋斜めの光。**カードは不透明な白のまま**（透かすと本文が薄れ、描画も重い） | `test_boot.rs` | [§9.411](../../docs/decisions/9.411.md) |
| 【§9.580で器を移した】波紋は左のブランドの面の中だけ（`overflow:hidden`）。輪は**幅と高さ**で広げる（`scale`は線まで太る） | `test_theme.js` | [§9.411](../../docs/decisions/9.411.md) |
| ショートカットの行き先は入口の exe 1本（＋`--program`・§9.554）。絵は`app_icon.rs`。作れない端末は理由を返す | `test_shortcut.rs` | [§9.410](../../docs/decisions/9.410.md) |
| 【§9.552で撤回】補助スクリプト（`make_shortcut.vbs`）へ位置で渡す——いまは`lnk.rs`が直に作る | `test_shortcut.rs` | [§9.486](../../docs/decisions/9.486.md) |
| 【§9.812で外した】起動前の確認（部品の導入・刻印）。Python も flask も要らない | — | [§9.225](../../docs/decisions/9.225.md)・[§9.812](../../docs/decisions/9.812.md) |
| 入口の名前は「いつ押すか」を言う。旧名を入口として残さない（入口は1つ） | `test_faststart.rs` | [§9.405](../../docs/decisions/9.405.md) |
| 置き場が変わった古い写しも`life.rs`の`RETIRED`が片付ける（前の`MOVED_AWAY`） | — | [§9.405](../../docs/decisions/9.405.md)・[§9.812](../../docs/decisions/9.812.md) |
| サーバー再起動 | — | [決まり](../../docs/decisions/rules-misc.md) |
| 起動基盤に触るとき | — | [決まり](../../docs/decisions/rules-misc.md) |
| 起動オーバーレイ（`#appBoot`） | `test_boot.rs`・`test_bootui.js` | [決まり](../../docs/decisions/rules-misc.md) |
| 枠線なしでも「区切り」と「設備停止」を見分けられるようにする | — | [§9.295](../../docs/decisions/9.295.md) |
| 作業以外の行は「題名だけ」。内容の列を束ねて置く | `test_scprint.js` | [§9.294](../../docs/decisions/9.294.md) |
| 起動できない端末のことは、その端末から言えるようにする | `test_bootreport.js` | [§9.163](../../docs/decisions/9.163.md) |
| 【§9.827で外した】Python の説明文に Windows のパスをそのまま書かない決まり | — | [§9.275](../../docs/decisions/9.275.md)・[§9.827](../../docs/decisions/9.827.md) |
| 掃除してよいのは「消えても取り直せるもの」だけ。判定も定期の掃除も Rust の`cleanup.rs`の1か所（Store 版 Python の専用の写しの側も見る） | `test_cleanup.rs`・`test_parity.rs` | [§9.249](../../docs/decisions/9.249.md)・[§9.789](../../docs/decisions/9.789.md) |
| テストをまとめる線引きは「同じ画面を見るために同じ起動を待っているか」 | — | [§9.249](../../docs/decisions/9.249.md) |
| 設備停止の入口は`#scStopButtons`の1つ | `test_scstop.js` | [§9.181](../../docs/decisions/9.181.md) |
| データソースは「名称」も再起動待ち | `test_dsrestart.js` | [§9.183](../../docs/decisions/9.183.md) |
| データソースの読み込み先は「今マスタにある行」から作る | — | [§9.163](../../docs/decisions/9.163.md) |
| 「どこから読むか」はデータソースの行が1つだけ持つ | `test_datasource.rs` | [§9.168](../../docs/decisions/9.168.md) |
| 「更新は届いたが再起動していない」は Rust の`build_info.rs`が答える（分からないは`null`・「不要」と言わない） | `test_scsave.js` | [§9.200](../../docs/decisions/9.200.md)・[§9.803](../../docs/decisions/9.803.md) |
| この端末の呼び名は起動時に1回だけ決めて持つ | `test_pcname.rs` | [§9.208](../../docs/decisions/9.208.md) |
| 資材(JS/CSS)は`?t=`付きなら長期キャッシュへ回す（`statics.rs`・Rust の単体の試験が見る） | — | [§9.97](../../docs/decisions/9.97.md)・[§9.812](../../docs/decisions/9.812.md) |
| 仕掛/品質データのローカル運用 | — | [決まり](../../docs/decisions/rules-misc.md) |
| フォルダ構成 | — | [決まり](../../docs/decisions/rules-misc.md) |
| 【§9.559で外した】起動スクリプト（.vbs・.bat）は置かない。前は CRLF 改行で保存していた | `test_faststart.rs` | [§9.229](../../docs/decisions/9.229.md) |
