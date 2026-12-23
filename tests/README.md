# tests — 回帰テスト

```
tests/run_all.sh --pure    # 1) サーバー不要の網だけ・並列（100本・40秒）
tests/run_all.sh --smoke   # 2) 起動・一覧・スケジュール・測定 各1本（93秒）
tests/run_all.sh           # 3) 全件（約39分・**利用者が指示したときだけ**）
tests/run_all.sh --changed # 変更ファイルに関係するものだけ（§9.103）
tests/run_all.sh test_sccat test_roll   # 名前を並べるとそれだけ
```

**ふだんは1)か`--changed`。** 3) を回すのは利用者が明示的に指示したときだけで
（CLAUDE.md「作業の進め方 A」）、**回していないことは報告に必ず書く。**
1) と 2) は push のたびにCIでも回る（`.github/workflows/nets.yml`・§9.337）。

以前はサンドボックスの作業用フォルダにしか無く、セッションが変わるたびに
消えていた。安全網が揮発する状態ではリファクタリングに着手できないため、
リポジトリへ常設した(docs/REFACTORING_PLAN.md フェーズ0)。

## 層（§9.337）

| 層 | 中身 | 実測 | サーバー |
| --- | --- | --- | --- |
| `--pure` | 静的検査・単体・予定の計算 107本 | 40秒（並列8・Rust を作る時間は別） | **要らない** |
| `--smoke` | `test_bootui` / `test_flows` / `test_sccat` / `test_mcore` | 93秒 | 要る |
| （既定） | 全件 | 約39分 | 要る |

**Rust で書いた網**（§9.814）は `tests/test_<名前>.rs`。1本の実行ファイル `wavelog-nets` にまとめ、`run_all.sh` が作って名前で回す。
足すときは、`pub fn run(t: &mut Net)` を持つファイルを1つ書き、`tests/nets.rs` の表へ1行（一覧・対応表へ載せるのは他の網と同じ）。
読む・正規表現・記録の道具は `tests/lib/kit.rs`、一時の予定を組んで製品の計算へ通す道具は `tests/lib/plan_lab.rs`（§9.815）。
画面と同じ口で聞きたいなら `App::new(置き場, 設定)`（`tests/lib/app.rs`・§9.817）——アプリを1台、ポートもサーバーも無しで立て、`get`／`post`／`mode` で使う。
共有の予定を何台かで使うなら `Share::new(名前)` と `share.pc(端末の名前, 設定)`（`tests/lib/share.rs`・§9.819）。
マスタを書く口を順に押して、答えと表の中身を見るなら筋書き `tests/fixtures/steps/<名前>.json` と `script::play`（`tests/lib/script.rs`・§9.821）。1本だけ直に回す・上限を下げるなら:

```
tests/run_all.sh --net test_eslint            # サーバーを立てない
tests/run_all.sh --net test_eslint --update   # 上限（tests/fixtures/*_baseline.json）を下げる
```

**`--pure` に載せてよいのは「まっさらな取得（DBも設定もサーバーも無い）で
そのまま通る」ものだけ。** 一覧は `run_all.sh` の `PURE_TESTS` の1箇所で、
**書き足す形（`PURE_TESTS="$PURE_TESTS …"`）にしないこと**——宣言を読む網から
見えないまま中身が変わる。見張りは `tests/test_layers.rs`。

**画面の網は並列化しない。** 1台のサーバーと1組のデータを順に使うので、並べると互いの書込を踏む。

## サーバーの置き場（§9.825）

画面の網のサーバーは、毎回まっさらな置き場（`/tmp/wavelog-nets-home`）で起こす。**手元の `db/`・`config/` には触らない**ので、
途中で止めても、コンテナごと落ちても、元へ戻す物が無い。起こす・止める・戻すは `tests/lib/server.sh` の1箇所。

1. **作る**: `wavelog-nets --home <場所>`（`tests/lib/home.rs`・約0.6秒）。部品（画面・Rust が読むファイル・`db/test_fixture`）は
   リポジトリへのリンク。マスタは、アプリが自分で作る表へ、**画面と同じ口から**検証用の行を足す（設備・勤務体系・停止内容・この端末の権限）。
   予定は `テスト設備A` に40本・`テスト設備B` に6本
2. **1本ごとに戻す**: 出来たばかりのマスタと共有の予定を `keep/` に控えてあり、網の前に置き直す。測定の記録・端末の控え・編集セッションは消す
3. **見る**: 生ログは `WAVELOG_TEST_LOGDIR`、サーバーの記録は `/tmp/wavelog-nets-home/server.log`。置き場は次に回すまで残る

検証用のデータを足すなら `home.rs` に書く。同じ置き場で別の物を動かすなら `tests/with_fixture.sh <コマンド>`。

閉じ損ねた Chromium も1本ごとに掃除する（`--user-data-dir=/tmp/playwright_chromiumdev_profile` で絞るので、Playwright が起動した物だけ）。
残った画面は編集セッションを掴んだまま合図を打ち続け、後の網が「編集中です」で連鎖して落ちる（1本の FATAL から8本が落ちた）。

### 一部だけ実行する

引数にテスト名を並べると、それだけを実行する(拡張子は省略可)。
一覧に無い名前は、黙って飛ばさず止める。

```bash
tests/run_all.sh test_screport test_sccat
```

### 変更したファイルに関係するものだけ実行する（§9.103）

```bash
tests/run_all.sh --changed          # git の変更 → 関係するテストだけ
python3 tests/pick_tests.py --why   # 何がどの規則で選ばれたかを見る
python3 tests/pick_tests.py desktop/core/src/logs.rs   # ファイルを直接指定
```

`tests/pick_tests.py` の対応表（変更ファイル → テスト）で絞り込む。
**通しの代わりではない。** 「関係ない」と判断する根拠はその手書きの表しか
ないので、表が間違っていれば見落とす。
直したそばから回せる折り返しを作るための道具で、安全網を薄くする道具ではない。

決めごとは3つ:

- **分からないものは全部回す。** 当たる規則が無いファイルを「関係なし」と
  読むと、道具が黙って安全網を外す。
- **土台を触ったら全部回す**(`base.js` / `index.html` /
  `desktop/core/src/lib.rs`・`routes.rs` / `run_all.sh`)。
- **安い静的検査は常に混ぜる**(`test_patchlint` / `test_globallint` /
  `test_dskeylint` / `test_csslint` / `test_docindex`)。変更したファイルからは
  辿れない種類の崩れを見るため。

テストやソースを足したら対応表にも足す。`tests/test_pick.py` が
「実体の無いテスト名」「どの規則からも呼ばれないテスト」「どの規則にも
当たらないソース」の3つを見張っているので、忘れると落ちる。

### 環境依存の上書き

未設定なら開発サンドボックスの既定値を使う。別の環境で動かすときだけ指定する。

| 環境変数 | 既定値 |
|---|---|
| `WAVELOG_NODE` | `/opt/node22/bin/node` |
| `WAVELOG_PLAYWRIGHT` | `/opt/node22/lib/node_modules/playwright` |
| `WAVELOG_CHROMIUM` | `/opt/pw-browsers/chromium-1194/chrome-linux/chrome` |
| `WAVELOG_ESLINT` | PATHの`eslint` → `WAVELOG_NODE`と同じ場所の`eslint`（`test_eslint`が使う。`npm i -g eslint`） |

Python側の静的解析（`test_pyflakes`）は`pip install -r tests/requirements.txt`で入れる
（製品は Python を使わないので、現場の端末には要らない・§9.812）。

診断用（既定は無効。指定したときだけ出力する）:

| 環境変数 | 用途 |
|---|---|
| `WAVELOG_TOLDUMP` | `test_tolscale.js`が公差数直線の実測値をJSONで、同名の`.png`でスクリーンショットを書き出す。ランナーは各テストの標準出力からPASS/FAIL行しか拾わないので、位置がずれた原因を追うときはこれで数値と絵を残す。 |

## 個別実行

```bash
tests/with_fixture.sh /opt/node22/bin/node tests/test_nav.js
```

## テストを書くときの約束

出力の形式はランナーが集計に使う。守らないと件数が合わなくなる。

- 各検証は行頭 `PASS: ` / `FAIL: ` で1行出す
- 例外は `FATAL` を含めて出し、終了コードを非0にする

### 後始末は「次の節」のために書く

本と本のあいだは、ランナーが出来たばかりの中身へ戻す（上の「サーバーの置き場」）。だから、片付け損ねが次の本へ残ることは無い。
網の中で片付けるのは、**同じ網の後の節が、前の節の物を見ないように**するため。

- 注ぎ込んだ見本の記録・触った列レイアウトは、その節の終わりに消す（`clearRecords()`・`restoreLayout()`）
- ロット番号などの識別子は、節ごとに違う物を使う（前の節の行と取り違えない）
- **測定の記録は「消えるまで確かめる」**: 共有は画面を待たせずに送るので、1回消しただけでは後から届いた登録で復活する。
  画面の id と保存側の記録 ID は違う（設備名が前に付く）ので、末尾の一致で消す

### 骨組みと待ち方（§9.347・§9.451）

**網の骨組みは `tests/lib/harness.js` の `run()` の1本**。ブラウザの起動・`rec`・
画面の例外（`errs`）・素のダイアログの見張り・落ちても閉じる後片付け・実績の片付け・
集計と終了コードは土台が持つ。本は中身だけを書く。**自前で `chromium.launch` しない**
（`test_waitlint` が0本で固めている）。2つ目の画面が要るときは引数の `browser` から作る。

```js
const {run}=require('./lib/harness.js');
run('test_x: 何を見るか（§9.xxx）', async ({page,rec,B,W,idle,paint,errs,browser})=>{
  await page.goto(B+'/',{waitUntil:'domcontentloaded'});
  await W.booted(page); await idle();
  rec('…',cond,detail);
}, {mode:'edit', viewport:{width:1700,height:1000}, init:()=>localStorage.setItem('…','…')});
```

**固定待ち（`waitForTimeout`）は書かない**（理由の無いものは0で固めてある）。
待っている対象を名指しすれば時間は要らない。選び方:

| 待っているもの | 使う道具 |
|---|---|
| 起動の覆いが外れた | `W.booted(page)` のあと `idle()` |
| 画面ぶんの取得が静まった（保存・読み込み・タブ切替） | `idle(quiet=400,cap=6000)`（長い処理は上限を上げる） |
| 同期で DOM が変わった（クラス・属性・関数を直に呼んだ） | `paint()`（描画2巡） |
| 画面の条件が真になった | `W.until(page,fn,arg,{ms,what})`（＋350msの落ち着き。時間切れでも投げず `WAIT-TIMEOUT:` を出す） |
| サーバーの答えが条件を満たした | `W.poll(fn,pred,ms)` |
| 作業スケジュールが開いた／作業可否が落ち着いた | `W.openSchedule(page,EQ)`／`W.settleFlags(page)` |

`idle()` が**数えないもの**: 心拍（15秒ごと・画面と無関係）、**フォント**（読み込み直しで
打ち切られた woff2 の代わりの ttf は終わりの合図が来ない。代わりに `document.fonts.ready`
を待つ）、**本体を読まれない応答**（頭が届いて1秒たっても終わらなければ外す）。
どちらも**入れる前は `idle()` が毎回上限まで待つ形に化けていた**（§9.451）。

**どうしても観測できる条件が無いとき**（画面側のタイマーが切れる前を見る等）だけ、
その行に `// 固定待ち: <理由>` と書いて残す（`test_savechip` の3箇所）。

**「起きないこと」を確かめる判定**（開かない・保存されない）は条件で待てない。
`idle(800)` のように「起きるなら起きるはずの往復が静まるまで」待ち、**欠陥注入で
落ちることを確かめる**（早すぎて何も起きていないのに素通りする形になっていないか）。

**速くしたら「同じものを見ている」ことを確かめる**（§9.102）。PASS の行を置き換え前の
ログと突き合わせる（件数と中身）。**両方PASSは証拠にならない。**

**待つ前に前の合図を消す**（`opSave` は頭の知らせ `#masterMaintSay` を空にしてから押す）——
前回の合図が残っていると、押した瞬間に条件が真になって何も待たない。
**メニューを開いた直後に鍵盤を押さない**: `WL.popMenu` は鍵盤の配線を次の巡回で張るので、
`paint()` を1回挟む（§9.451・`test_scstop`）。**`goto` の直後に `reload` しない**:
初期化の取得が打ち切られてアプリが「初期化エラー」を出す。`W.booted(page)`＋`idle()` を挟む。

**どこが遅いかは `WAVELOG_WAIT_TRACE=1`**（300ms以上かかった待ちと、上限に当たった
`idle()` が何を待っていたかを出す）。

### 前提は「他のテストの残骸」に頼らず自分で作る

まっさらな置き場から始まるので、頼った網は必ず落ちる（§9.825 の前は、実行の順番や前の日の残りで結果が変わっていた）。
要る材料は網が自分で用意する。仕掛に無いロットの予定は `tests/orphan_lot.js` の `addOrphanPlan()`、測定の記録は `seedRecord()`。

### 依存する前提

- `tests/lib/home.rs` が用意する物（設備 `テスト設備A`・`テスト設備B`・`LS4`・`LS9`、勤務体系、停止内容、この端末の権限、予定46本）
- 仕掛フィクスチャの `残仕掛設備ｺｰｽ` が `テスト設備A ...` で始まること
  (作業可否フラグの検証で使う)
