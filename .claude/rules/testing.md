# 検証（テスト）（75件）

索引: [規則の置き場](README.md)｜入口: [CLAUDE.md](../../CLAUDE.md)

テストの層・後片付け・待ち方・踏んだ罠

**文書の置き場そのものの決まり**（入口／規則／経緯の使い分け・§番号・CLAUDE.mdの上限）は
[CLAUDE.md「3つの置き場の使い分け」](../../CLAUDE.md)へ移した（汎用のため）。網は同じ`test_docindex.rs`。

行は**守ることだけ**を書いてある。なぜそうなのか・実測値・撤回した案・踏んだ罠は
「くわしく」の先（[`docs/decisions/`](../../docs/decisions/README.md)）にある。
**直す前にその先を開くこと。**「固定する網」は `tests/run_all.sh <名前>` で回す。

| 守ること | 固定する網 | くわしく |
| --- | --- | --- |
| 網が後で開ける番号は`kit::free_port()`の1か所（OS が自動で配る範囲の外）。OS に聞いた番号は、開けるまでに別の網へ渡ることがある | `test_equipservers.rs` | [§9.922](../../docs/decisions/9.922.md) |
| 検証サーバーは1つの接続に1本のスレッド（`http_door.rs`）。数を決めたスレッドの組へ接続を積まない | — | [§9.831](../../docs/decisions/9.831.md) |
| Rust の網は`tests/test_*.rs`と`nets.rs`の表1行。ほかの言葉で書かない・`desktop/`のワークスペースに入れない | `test_layers.rs` | [§9.814](../../docs/decisions/9.814.md)・[§9.827](../../docs/decisions/9.827.md) |
| 書く口を順に押して答えと表の中身を見る網は、筋書き（`tests/fixtures/steps/`）を`script::play`で押す。答えは作り直さず行を手で直す | `test_listprefs.rs`・`test_columnlayout.rs`・`test_opitemwrite.rs` | [§9.821](../../docs/decisions/9.821.md)・[§9.822](../../docs/decisions/9.822.md) |
| 予定の計算の網は製品の関数を直に呼ぶ（材料は`plan_lab.rs`・写しを正にしない）。画面と同じ答えかは`tests/fixtures/`の1つの見本を両方が読む | `test_doneflow.rs`・`test_scload.rs` | [§9.798](../../docs/decisions/9.798.md)・[§9.815](../../docs/decisions/9.815.md) |
| 計算値の字を`===`で比べない（Chromium の版で`flex-end`が`flow-end`と返る）。意味で受ける | `test_opunit.js` | [§9.741](../../docs/decisions/9.741.md) |
| 網は製品と同じ Rust の HTTP の入口`wavelog-serve`（5029）1つに通す。起こす・止めるは`tests/lib/server.sh` | `test_faststart.rs` | [§9.633](../../docs/decisions/9.633.md)・[§9.812](../../docs/decisions/9.812.md) |
| 試験表は凍結してある（前の Python の答えが正）。作り直さず、決まりを変えたときだけ行を手で直す。問いを減らさない | `test_parity.rs` | [§9.648](../../docs/decisions/9.648.md) |
| 網の土台は起動時の画面を「仕掛一覧」にして始める（網が作る文脈にも）。既定（ダッシュボード）を見る網は`start:'dashboard'` | `test_homenav.js` | [§9.630](../../docs/decisions/9.630.md) |
| 網が借りるマスタの行（検証用設備の停止内容）は検証用の置き場が作る（`tests/lib/home.rs`・1本ごとに戻る） | `test_scstop.js` | [§9.595](../../docs/decisions/9.595.md)・[§9.598](../../docs/decisions/9.598.md) |
| 字の寸法を見る網が落ちたら書体のせいにせず、決め打ちの寸法（px・em の係数・式の変数の`parseFloat`）を疑う | `test_fit.js`・`test_listperf.js` | [§9.594](../../docs/decisions/9.594.md) |
| 左メニューの行き先は`W.nav(page,sel)`で押す（全幅の画面＝マスタ管理は左を伏せるので「戻る」で出てから） | `test_mmshell.js` | [§9.593](../../docs/decisions/9.593.md) |
| 画面のJSの型の検査は`tests/lib/js_types.js`の1本。公開の型は名乗っている式から起こす（宣言の写しを持たない）。件数はファイルごとに下げる方向だけ | `test_tscheck.rs` | [§9.566](../../docs/decisions/9.566.md) |
| 網のサーバーを裏へ回すのは**単純な命令1つ**（組ごと裏へ回すと子シェルが出力の管を握り続ける） | — | [§9.552](../../docs/decisions/9.552.md) |
| 網のブラウザはファイル名を UTF-8 で扱う（土台が`LC_CTYPE`を渡す）。時間の判定の境目は製品の定数から決める（例: 待ちの合計の半分） | `test_saveio.js` | [§9.551](../../docs/decisions/9.551.md) |
| ランナーの後片付けは`EXIT`の trap の1回だけ。INT/TERM は`exit`する（後片付けだけを当てると次の本へ進み、サーバーも錠も無いまま回り続ける） | — | [§9.550](../../docs/decisions/9.550.md) |
| 落ちた本の単独の回し直しは**その本が走ったモードへ戻してから**（`run_all.sh`の一覧が決める） | — | [§9.533](../../docs/decisions/9.533.md) |
| 長い関数（80行超）を増やさない。ファイルごとの本数・超過行数は**下げる方向だけ**（`--update`）。名前・行番号では固定しない | `test_funclen.rs` | [§9.522](../../docs/decisions/9.522.md) |
| 網は**本物の置き場**（`static/`・`backend/`）へ試しのファイルを書かない。一時の置き場へ書き、調べる関数に置き場を渡す | `test_printcore.rs` | [§9.504](../../docs/decisions/9.504.md) |
| アクセスモードは1本ごとにランナーが決める。前提を作る書込は**モードを決めてから**・応答を確かめる | — | [§9.494](../../docs/decisions/9.494.md) |
| 【§9.825で外した】製品が副作用で育てる表を土台が消す決まり（ランナーが1本ごとに出来たばかりの中身へ戻す） | — | [§9.491](../../docs/decisions/9.491.md)・[§9.825](../../docs/decisions/9.825.md) |
| 列レイアウトは`snapLayout()`で控え`restoreLayout()`で丸ごと戻す。遅れて保存する画面は保存の戻りを待って閉じてから片付ける | — | [§9.491](../../docs/decisions/9.491.md) |
| 【§9.825で外した】状態を残した本の名指し（指紋）。残る状態が無い | — | [§9.491](../../docs/decisions/9.491.md)・[§9.825](../../docs/decisions/9.825.md) |
| **網を1本足したら`--pure`も回す**（横断の見張りは「触ったファイル」から辿れない・20秒） | `test_waitlint.rs` | [§9.448](../../docs/decisions/9.448.md) |
| 調べるための細工は**指定があるときだけ動く**（`if (process.env.WAVELOG_SHOT)`）。`/*PROBE*/`の印は残さない | `test_waitlint.rs` | [§9.432](../../docs/decisions/9.432.md) |
| 通しは`WAVELOG_TEST_LOGDIR=<場所>`を付けて回す。**出力を`tail`で切らない**（切るならファイルへ残してから） | — | [§9.426](../../docs/decisions/9.426.md) |
| 1回だけ落ちた本は**余白のいちばん小さい判定**から疑う。分からなければ「分からない」と書く（フレークと呼ばない） | — | [§9.426](../../docs/decisions/9.426.md) |
| 許容は物差しごとに別に持つ（図の許容を割り付けの物差しに使い回すと丸めの誤りが隠れる） | `test_bladeui.js` | [§9.418](../../docs/decisions/9.418.md) |
| 数えるものは**数え始める前に**置く（関数の終わりで初期化すると全部0になる） | `test_bladeui.js` | [§9.418](../../docs/decisions/9.418.md) |
| 窓が「開いた」ことを字だけで見ない（閉じても字は残る）。前の節が開けた窓も先に閉じる | `test_bladeui.js` | [§9.417](../../docs/decisions/9.417.md) |
| 並びを見張るときは**前後関係**で見る。群の顔ぶれを文字列で丸ごと固定しない（正しい位置へ1枚足しただけで落ちる） | `test_master.js` | [§9.389](../../docs/decisions/9.389.md) |
| 素の表を消す後片付けは**editモードで**（scheduleのままだと403で黙って弾かれる） | `test_stopflow.js` | [§9.389](../../docs/decisions/9.389.md) |
| 欠陥注入は**1件ずつ入れて、その場で戻す**。まとめて入れると途中で落ちたとき何を入れたか外から読めない | — | [§9.399](../../docs/decisions/9.399.md) |
| 画面の網のサーバーは毎回まっさらな置き場で起こす（`tests/lib/server.sh`・検証用の行は`home.rs`）。手元の`db/`・`config/`に触らない | `test_layers.rs` | [§9.825](../../docs/decisions/9.825.md) |
| 網が当てにする物は「誰が作るか」を書けること。この端末の権限も検証用の置き場（`home.rs`）が作る | `test_layers.rs` | [§9.370](../../docs/decisions/9.370.md) |
| 後片付けは「消えた」で確かめる。ランナーの道は絶対、テストは名前空間で呼ぶ | `test_layers.rs`・`test_waitlint.rs` | [§9.362](../../docs/decisions/9.362.md) |
| 落ちた本はランナーが最後に単独で回し直して切り分ける。実績も1本ごとに空へ戻す | `test_layers.rs` | [§9.356](../../docs/decisions/9.356.md) |
| 条件待ち（`W.until`）が時間切れになった網は落ちる（土台が最後に判定する）。待ちの後に`rec(…,true)`で済ませない | — | [§9.828](../../docs/decisions/9.828.md) |
| マスタも予定も1本ごとに出来たばかりの中身へ戻す。落ちた本は開き直したサーバーで2回、待ちは黙らない | `test_layers.rs`・`test_waitlint.rs` | [§9.360](../../docs/decisions/9.360.md) |
| 「いま」から引き直す値は幅で見る。言い切りは自分が作った行に限る。最初の描画は1回で測る | `test_wkfast.js`・`test_scsplit.js` | [§9.358](../../docs/decisions/9.358.md) |
| 実績を置く網は自分で消す。「作業中」を見る網は開始を打刻してから保存する（一時保存だけでは「予定」のまま） | `test_scsync.js`・`test_startwork.js` | [§9.351](../../docs/decisions/9.351.md) |
| 注ぎ込んだ見本の記録は**その場で消す**。後片付けを最後にまとめると、あいだの節が別の材料を見る | `test_rpblocks.js` | [§9.393](../../docs/decisions/9.393.md) |
| 節の頭で**前の節が開けた窓を閉じる**。「押せない」は`elementFromPoint`で何に覆われたかを出す | `test_tolscale.js` | [§9.394](../../docs/decisions/9.394.md) |
| 文書が指す名前・撮る道具の選択子は実在させる | `test_docindex.rs` | [§9.349](../../docs/decisions/9.349.md)・[§9.813](../../docs/decisions/9.813.md) |
| 規則の表の「固定する網」には**実在するテストだけ**を書く（無い名は見張られていると読ませる） | `test_docindex.rs` | [§9.522](../../docs/decisions/9.522.md) |
| 押した結果を待つ条件は**押した物そのもの**で書く（「どれか1つ」「骨組みが出た」は押す前から成り立つ） | `test_stopsubui.js`・`test_filteractive.js` | [§9.522](../../docs/decisions/9.522.md) |
| 理由の無い固定待ちは**0**、ブラウザの起動は土台の1箇所（本は`run()`）。待ちは`wait.js`の道具で | `test_waitlint.rs` | [§9.347](../../docs/decisions/9.347.md)・[§9.451](../../docs/decisions/9.451.md) |
| `idle()`は、画面が替わったら前の画面の要求を数えない（打ち切られた要求は終わりの合図が来ない） | `test_srcsync.js` | [§9.842](../../docs/decisions/9.842.md) |
| `idle()`はフォントと本体を読まれない応答を数えない（終わりの合図が来ない）。フォントは`fonts.ready`で待つ | `test_collayout.js`・`test_cols.js` | [§9.451](../../docs/decisions/9.451.md) |
| `page.waitForFunction`の述語にPromiseを返させない（返すと待たずに抜ける・実測82ms）。サーバーへ聞き直す待ちは`wait.js`の`poll()` | `test_waitlint.rs` | [§9.376](../../docs/decisions/9.376.md) |
| `offsetParent`で「見えているか」を測らない。`position:fixed`と未組み立ての両方で`null`になる | — | [§9.346](../../docs/decisions/9.346.md) |
| `transition`を持つ値は当てた直後に読まない。「動き出したか」を**条件で待つ**（1回描かせるだけでは始まりの値のことがある） | `test_bladeui.js` | [§9.386](../../docs/decisions/9.386.md)・[§9.473](../../docs/decisions/9.473.md) |
| 断りを「〜でないこと」で判定しない。別の理由で止まっても素通りする——**出た窓の題**で見分ける | `test_bladeui.js` | [§9.387](../../docs/decisions/9.387.md) |
| 触れて開く物は**本物のマウス移動**で辿る。`el.click()`は`mouseenter`の道を1度も通らない | `test_lotcopy.js` | [§9.398](../../docs/decisions/9.398.md) |
| `new Date(null)`は1970年になる。**空は空のまま返す**（時刻が`00:00`と出る） | `test_stopflow.js` | [§9.402](../../docs/decisions/9.402.md) |
| 楽観追加の仮IDは**サーバーの答えで書き換わる**。控えるのは行そのもの、IDは押した時点で読む | `test_stopflow.js` | [§9.402](../../docs/decisions/9.402.md) |
| 窓の器は`#appConfirmModal`、閉じるのは`#closeAppConfirm`（`alertModal`は「やめる」を伏せる） | `test_bladeui.js` | [§9.387](../../docs/decisions/9.387.md) |
| 網は控えを直に書き換えず**欄を打って**変える（直に書くと描き直しの配線を通らない） | `test_bladeui.js` | [§9.387](../../docs/decisions/9.387.md) |
| テストが開く／取りに行く`static/js`の道は領域つきで実在するURL（`/static/js/…`）。取れた中身が短ければ落とす | `test_loadorder.rs` | [§9.334](../../docs/decisions/9.334.md) |
| テストは3層（`--pure`＝サーバー不要・並列／`--smoke`＝各1本／全件は指示があったときだけ）。一覧の宣言は`run_all.sh`の1箇所 | `test_layers.rs` | [§9.337](../../docs/decisions/9.337.md) |
| 1段目（純粋な網）は「まっさらな取得で通る」ものだけ。確かめ方は`git archive` | `test_layers.rs` | [§9.369](../../docs/decisions/9.369.md) |
| 「物が無い」を欠陥として記録しない。測れないなら前提を作るか、測っていないと書く | `test_layers.rs` | [§9.369](../../docs/decisions/9.369.md)・[§9.813](../../docs/decisions/9.813.md) |
| 並列で回している網に、共有の`db/`の差分を自分のせいにさせない | — | [§9.369](../../docs/decisions/9.369.md)・[§9.813](../../docs/decisions/9.813.md) |
| 更新履歴は版ごとに「利用者向け／開発の記録（`"dev":true`）」。判定は`changelog.rs`の`is_dev()`の1箇所、画面は`e.dev`を読むだけ | `test_changelog.rs`・`test_changelogui.js` | [§9.336](../../docs/decisions/9.336.md) |
| 画面のJSの`no-undef`は0件。globalsは実物から作るので、IIFEで閉じると外からの呼び出しが出る | `test_eslint.rs` | [§9.354](../../docs/decisions/9.354.md) |
| 画面のJS32本は全部閉じてある。土台は短い名前のまま`window.X=X`で明示公開、他は`WL.<領域>` | `test_globallint.rs`・`test_eslint.rs` | [§9.359](../../docs/decisions/9.359.md) |
| 標準の静的解析（eslint）は網の一部。規則は`eslint.config.mjs`の1箇所 | `test_eslint.rs` | [§9.326](../../docs/decisions/9.326.md) |
| ピボットの軸は「行」「列」の2つの箱。掴んでも押しても動く | — | [§9.278](../../docs/decisions/9.278.md) |
| 段の札の高さは「文字×行送り」で決める。`overflow:hidden`の箱は中で切れる | — | [§9.253](../../docs/decisions/9.253.md) |
| 器の幅は測ってから決める。固定ぶんに数を足して追いかけない | — | [§9.250](../../docs/decisions/9.250.md) |
| `<col>`を細くしたら`table.style.width`も一緒に動かす | — | [§9.211](../../docs/decisions/9.211.md) |
| 並べ替えの確定は`drop`ではなく`dragend` | `test_scsave.js` | [§9.201](../../docs/decisions/9.201.md) |
| 浮きメニューは「開いた器を控える」までが1組 | `test_recdel.js` | [§9.222](../../docs/decisions/9.222.md) |
| 盤の右クリックは「よく使うものに絞る」 | — | [§9.228](../../docs/decisions/9.228.md) |
| 途中で止まった網を「全部PASS」と数えない（字ではなく終了コードで見る） | `test_layers.rs` | [§9.244](../../docs/decisions/9.244.md) |

## 回し方と、踏んだ罠

- **フルスイートは指示があるまで実施しない**（利用者の恒久的な指示。冒頭の
  「作業の進め方」A）。既定は**テスト名を指定**するか`--changed`で、
  **回していないことを報告に必ず書く。**
- **回帰テストは `tests/` にある。実行は `tests/run_all.sh` だけ。** 引数にテスト名を並べるとそれだけ実行する（`tests/run_all.sh test_sccat`）。
  テストを書くときの約束（後始末は`finally`・**落ちてもブラウザを閉じる**・固定待ち禁止・識別子は節ごとに一意）は `tests/README.md` にある。
- **画面の網のサーバーは毎回まっさらな置き場で起こす**（§9.825、`tests/lib/server.sh`・`tests/lib/home.rs`）: 手元の`db/`・`config/`に触らず、
  1本ごとに出来たばかりのマスタ・予定へ戻す。だから**前の実行・前の本の置き土産は無い**。検証用の行（設備・権限・勤務体系・停止内容・予定）を
  足すのは`home.rs`の1箇所。前は手元のマスタを借りて片付けていて、片付け損ねが後の本を落とした（§9.121・§9.284。43件の赤のうち28件）。
- **個人設定を消すときは「個人のまま」消す**（§9.274の追補）: 誰の行を読み書き
  するかは`column_layout_owner()`が答える（§9.259）ので、**先に「みんなのもの」へ
  戻してから消すと、消えるのは共通の行だけ**で個人の行が残る。
  `tests/test_colscopeui.js`の後始末がこの順で、**1回の実行につき37行**が
  `列レイアウトマスタ`へ積み上がっていた（実測436行）。消す→戻す→消す、の順。
- **「いま」から引き直す値を、時刻の一致で見ない**（§9.284、`test_scframe`）:
  予定の起点は展開のたびに`now`から引き直す（§9.198）ので、2回の問い合わせの
  あいだに**壁時計のぶんだけ必ず動く**（起点は5分刻みへ切り上げるので、境目を
  またぐと**5分跳ぶ**）。分まで（`slice(0,16)`）で比べていたため、**秒の境目を
  またいだ実行だけが落ちて**いた。**幅で見て、その幅の根拠を書くこと**——本物の
  失敗（枠が押し出す＝9日後）とゆらぎ（最大5分）が桁で離れているなら、
  あいだの1時間で取り違えない。**再実行で緑になったからといって「フレーク」で
  片付けないこと**（§9.200。落ちる仕組みを言えるまで探す）。
- **作業中の折り返しは`tests/run_all.sh --changed`**（§9.103）: 変更ファイル
  （`git diff` ＋ 追跡外）から関係するテストだけを`tests/pick.txt`の
  対応表で選ぶ。**通しの代わりではない**——「関係ない」の根拠はその手書きの
  表しかない。**ただし「コミット前は必ず引数なしで通しを回す」は撤回した**
  （冒頭の「作業の進め方」A。**通しを回すかどうかは利用者が決める**ので、
  絞り込みで回したことと、通していないことを報告に書く）。分からない
  ファイル・土台（`base.js`/`index.html`/`desktop/core/src/{lib,routes}.rs`/
  `run_all.sh`/`db/`）は全件へ倒れる。**テストやソースを足したら対応表にも
  足すこと**——`tests/test_pick.rs`が「実体の無いテスト名」「どの規則からも
  呼ばれないテスト」「どの規則にも当たらないソース」で落ちる。
- **テストの待ちは「時間」でなく「条件」で置く**（§9.102）: 固定待ちは
  速い画面では無駄に待ち、遅い画面では足りない。レイアウトの確定は
  `requestAnimationFrame`2回、画面ぶんの取得は「取得中の数が0のまま静か」、
  モーダルは`waitForSelector`で待つ。`test_fit.js`は70秒→35秒になった
  （58秒が固定待ちだった）。**速くしたら「同じものを見ている」ことを
  確かめる**——「見つからない」ことを確かめるテストは、早すぎて何も
  描けていなくても素通りするので、両方PASSは証拠にならない。要素数の
  突き合わせと、本物の不具合の注入で確かめること。
- **窓（`desktop/`）を触ったら`tests/win_clippy.sh`**（§9.793）: `#[cfg(windows)]`の中まで Linux で型と lint を検める。
- **走っている最中に製品のファイルを編集しない**: JS はページを開くたびに読み直されるが、**Rust はビルドした時のまま**なので、
  「画面は新しい・サーバーは古い」状態の結果を見ることになる。同じ置き場とポートを使うので、2つ同時にも回せない（ランナーが断る）。
- **テストがブラウザを閉じずに落ちると連鎖する**: 残ったChromiumが設備の
  編集セッションを掴んだままハートビートを打ち続け、後続のスケジュール系の
  書込が全て「編集中です」で弾かれる（実際に1本のFATALから8本が落ち、
  ロックが効かない・並べ替えが反映されないという別々の不具合に見えた）。
  各テストは終了処理で必ず閉じ、ランナーも1本ごとに掃除する。
- Playwright ヘッドレス（Chromium: `/opt/pw-browsers/chromium-1194/chrome-linux/chrome`、
  `NODE_PATH=/opt/node22/lib/node_modules`）。環境が違う場合は
  `WAVELOG_CHROMIUM`/`WAVELOG_PLAYWRIGHT`/`WAVELOG_NODE` で上書きする。
- **接続先が全てSQLiteになったため、仕掛/品質データ系API(`/api/table`等)も
  モック無しで検証できる**。検証用の置き場が`db/test_fixture/`の`.sqlite3`を指すので、
  実際にサーバー経由で読める（以前はAccessドライバが無く500を返すため
  `page.route`でモックしていた。その必要は無い）。
- `openMeasurement`/`resumeStoredMeasure` は内部のマスタ問い合わせ失敗で
  例外を投げ得る。後続処理を確実に実行したいラップは `finally` に置く。
