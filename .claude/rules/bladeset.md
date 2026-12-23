# 刃組ガイダンス（270件）

索引: [規則の置き場](README.md)｜入口: [CLAUDE.md](../../CLAUDE.md)

`blade-core.js`／`blade-view.js`／`blade-3d.js`・部材・刃選択

行は**守ることだけ**を書いてある。なぜそうなのか・実測値・撤回した案・踏んだ罠は
「くわしく」の先（[`docs/decisions/`](../../docs/decisions/README.md)）にある。
**直す前にその先を開くこと。**「固定する網」は `tests/run_all.sh <名前>` で回す。

| 守ること | 固定する網 | くわしく |
| --- | --- | --- |
| 刃組の11表を読んで答えるのは Rust の`bladeset_read.rs`の1か所（表ごとの行の形は`shape()`・既定値と語彙も） | `test_bladeparts.py`・`test_parity.py` | [§9.779](../../docs/decisions/9.779.md) |
| 刃組基準値・刃選択・保持方式の3表を書くのは Rust の`bladeset_rules.rs`の1か所 | `test_bladerules.py`・`test_bladeset.py` | [§9.757](../../docs/decisions/9.757.md) |
| 刃・刃セット・スペーサー・ゴムリング・フィンガーの5表を書くのは Rust の`bladeset_parts.rs`の1か所 | `test_bladeparts.py`・`test_bladeset.py` | [§9.756](../../docs/decisions/9.756.md) |
| 条設計・刃組履歴・台車の3表を書くのは Rust の`bladeset_log.rs`の1か所 | `test_bladelog.rs`・`test_bladeset.py` | [§9.755](../../docs/decisions/9.755.md) |
| ゴムリングの色コードは`#rrggbb`だけ（`ring_upsert()`が断る・画面も形の違う値を捨てる）。SVG の属性へ字のまま入るため | `test_bladeset.py` | [§9.629](../../docs/decisions/9.629.md) |
| 刃組の盤7画面は`WL.bsKit.frame()`の骨組み（設備の札の行→本文（送る）→足元の保存1つ）。頭は`WL.mm`の頭 | `test_partboards.js`・`test_bladeboard.js` | [§9.603](../../docs/decisions/9.603.md) |
| 盤の欄は打っても書かない。控え（`st.edits`）に積み足元の保存でまとめて書く。行を足す・消す・名前を変えるはその場 | `test_partboards.js`・`test_ringboard.js` | [§9.603](../../docs/decisions/9.603.md) |
| 欄を離れた後の描き直しは焦点と押した物が落ち着いてから（`later()`）。表の中の Enter は次の行の同じ欄 | `test_partboards.js`・`test_bladeboard.js` | [§9.603](../../docs/decisions/9.603.md) |
| 判定表の保存は画面の足元の1つ（表の頭は名前・ⓘ・状態だけ）。未登録に戻すは頭の ⋯（`ruleActs()`） | `test_bladepick.js`・`test_holdpick.js` | [§9.603](../../docs/decisions/9.603.md) |
| スペーサーの3つの札は表の右の列（左に出す物を1つ選ぶ丸）。輪の図は欄の右・寸法線と名前だけで欄と結ぶ | `test_partboards.js`・`test_ringboard.js` | [§9.603](../../docs/decisions/9.603.md) |
| 刃の詳細はタイルの右（`.bb-dock`）。セット・色を消すは詳細の頭の ⋯（主の動線に置かない） | `test_bladeboard.js`・`test_ringboard.js` | [§9.603](../../docs/decisions/9.603.md) |
| 断面図の有効長の寸法線は**線ぜんたいも席を取る**（字の箱だけでなく線と立て線）。高さは下の軸の字の段のすぐ下（`h-54`の決め打ちをしない・`SPAN_TICK`の1つ） | `test_bladeui.js` | [§9.589](../../docs/decisions/9.589.md) |
| 判定表のセルの書き方と判定は`WL.ruleCells`（`core/rule-cells.js`）。【§9.590で外した】盤が列の組と答えの欄を呼ぶ側から受ける口 | `test_holdpick.js`・`test_stoprulemaster.js` | [§9.588](../../docs/decisions/9.588.md) |
| 判定表は空から始める（列なし・既定の行だけ）。盤は既定の列を持たない。試す欄は字の欄（`inputmode="decimal"`・`type=number`は右寄せになる） | `test_holdpick.js`・`test_bladepick.js` | [§9.574](../../docs/decisions/9.574.md) |
| 列は表の中で足す（見出しの「＋ 条件の列」＝何の値かを読んで選ぶ・探せる・最初の列で決まりの行も1つ）。説明は`PICK_FIELD_DESC`の1箇所 | `test_holdpick.js`・`test_bladeset.py` | [§9.574](../../docs/decisions/9.574.md) |
| 判定表の盤は送り先と読み直しだけ渡す（段取り・見本・仕掛の列は`rule-table.js`）。保存の読み直しは隣の表の未保存の変更を捨てない | `test_bladepick.js` | [§9.574](../../docs/decisions/9.574.md) |
| 判定表の選択肢の列も字の列と同じ書き方を全部候補に出す（判定は字で比べる）。列幅は見出しの縁で変え、この端末に覚える（`wl.ruleTable.widths`） | `test_bladepick.js`・`test_holdpick.js` | [§9.573](../../docs/decisions/9.573.md) |
| 台車の載り方は`carriageLoad()`の1箇所（稼働中＝直前の記録）。刃組ガイダンスと在庫の盤が同じ答えを読む | `test_partboards.js`・`test_bladeui.js` | [§9.540](../../docs/decisions/9.540.md) |
| スペーサーの札は3つ（乗せる＝浮く図・押す＝表と入れ替え）。数は`spacerOutlook()`、端数は刃組と同じ積みで数える | `test_partboards.js` | [§9.540](../../docs/decisions/9.540.md) |
| 部材の在庫は保有だけ。下限は持たない（DBの列は古い版のために残し、読まない・書かない） | `test_bladeset.py`・`test_partboards.js` | [§9.539](../../docs/decisions/9.539.md) |
| 刃マスタは3階層を混ぜない: 刃厚の見出し＝今すぐ選べる枚数／1項目（セット×刃厚）＝残り・枚数・研磨の予定／詳細カード＝直す欄だけ | `test_bladeboard.js` | [§9.536](../../docs/decisions/9.536.md) |
| 見せ方はタイル（既定）と刃厚ごとの一覧の2つ（`VIEWS`の1箇所・端末に覚える）。どちらも`bladeWear()`／`bladeStock()`を読むだけ | `test_bladeboard.js` | [§9.536](../../docs/decisions/9.536.md) |
| 径ゲージの物差しはサーバーの`wear`（`blade_wear_scale()`）。満タンは刃組基準値の新品径、空なら設備の最大の現状径で、凡例が出どころを言う | `test_bladeset.py`・`test_bladeboard.js` | [§9.536](../../docs/decisions/9.536.md) |
| 判定表が区別できる値は条件の境目で区切った区間。全部の場合を数えるのは`ruleGrid()`の1箇所（判定は`firstRule()`・上限`GRID_MAX`） | `test_holdpick.js` | [§9.535](../../docs/decisions/9.535.md) |
| 列の効き目は`ruleEffect()`（その列だけ変えると答えが変わる割合）。地図の軸は効き目の大きい2列、割れるマスは列の名前を字で言う | `test_holdpick.js` | [§9.535](../../docs/decisions/9.535.md) |
| 上の行に覆われて一度も当たらない行は、表の答えの欄と地図の両方で名指しし、保存の前に確かめる（止めない） | `test_holdpick.js` | [§9.535](../../docs/decisions/9.535.md) |
| 当たり得ない組は`cellDead()`の1箇所（数は区間の重なり・字は値の食い違い・判定と同じ意味）。直す案も同じ答えが持つ | `test_holdpick.js` | [§9.534](../../docs/decisions/9.534.md) |
| 当たらないセルは字で言い、表の下の盤が「いまの条件→保存すると→直す案」を図で描く。保存は確かめてから（止めない） | `test_holdpick.js` | [§9.534](../../docs/decisions/9.534.md) |
| 一体型の空きは刃の両側へ半分ずつ（`integParts()`の`restA`／`restB`）。作れる2つの差が最小の組は`splitUnits()` | `test_bladesets.js` | [§9.533](../../docs/decisions/9.533.md) |
| 条件のセルは「かつ／または」で並べる（かつが先に結ぶ）。文法は`parseCell`／`rowHits`の1箇所（表・判定・断りの字） | `test_holdpick.js`・`test_bladeset.py` | [§9.533](../../docs/decisions/9.533.md) |
| 字の比べ方は`TEXT_OPS`と`BLADEPICK_OPS`（始まる・終わる・含まない・空・正規表現）。`ABC*`／`*ABC`でも書ける | `test_holdpick.js`・`test_bladeset.py` | [§9.533](../../docs/decisions/9.533.md) |
| 刃組基準値は2ペイン（左＝節・右＝図と欄）。図は`standard-figs.js`、部品は効く欄の鍵を`data-k`で名乗る | `test_partboards.js` | [§9.533](../../docs/decisions/9.533.md) |
| 図はいま効いている値（打っている途中→登録→既定）で描く。欄は`.sb-rows`の中で引く（図も同じ鍵を名乗る） | `test_partboards.js` | [§9.533](../../docs/decisions/9.533.md) |
| 一体型の空きは専用の目標・上限（`integGapMin/Max`）。目標0＝空きを作らない・上限0＝判定しない（`holdBand(M,'integ')`） | `test_bladesets.js`・`test_bladeset.py` | [§9.532](../../docs/decisions/9.532.md) |
| 一体型の潤滑リングは刃組基準値の切り替え（既定は載せない）。載せるときは両端に普通のスペーサーで座を作る（`integParts()`） | `test_bladesets.js` | [§9.532](../../docs/decisions/9.532.md) |
| 区間の軸の並びは`axisRun()`の1箇所（模式図・拡大図・立体図が読む）。図ごとに並びを組まない | `test_bladesets.js` | [§9.532](../../docs/decisions/9.532.md) |
| 真偽の項目の呼び名は`STANDARD_FLAG_WORDS`の1箇所。切の側は`flags.OFF_WORDS`にも並べる | `test_bladeset.py`・`test_parity.py` | [§9.532](../../docs/decisions/9.532.md)・[§9.813](../../docs/decisions/9.813.md) |
| 刃組の盤の高さを決めた欄は上下の余白0（土台の余白7px＋枠線で字の席が1行より狭い）。規則は72-bladeset.cssの1つ | `test_partboards.js` | [§9.531](../../docs/decisions/9.531.md) |
| 判定表の頭・刃組基準値の節に番号を付けない。決める順は矢印と並びが言う | `test_partboards.js` | [§9.531](../../docs/decisions/9.531.md) |
| スペーサー・フィンガーの在庫表は`stockTable()`の1本。同じ寸法の2行目は作らない（【§9.603で改めた】保存は足元） | `test_partboards.js` | [§9.531](../../docs/decisions/9.531.md) |
| 刃組基準値の盤は1設備の全部の欄。顔ぶれは`bladesetStandard.fields`の1箇所・空欄は既定値の薄字 | `test_partboards.js` | [§9.531](../../docs/decisions/9.531.md) |
| スペーサー一体型はゴムリングの種類（`RING_KINDS`の1箇所）。外径はゴムリングどうしで被らせない | `test_bladeset.py`・`test_ringboard.js` | [§9.531](../../docs/decisions/9.531.md) |
| 一体型は幅が寸法を作る。区間は`integFill()`（残りをスペーサーでちょうどに作れる最大）。【§9.532で切り替えに】潤滑 | `test_bladesets.js` | [§9.531](../../docs/decisions/9.531.md) |
| リングの色を選ぶ側は`ringsOf()`で種類を分ける（一体型の方式でふつうの色を選ばない・逆も） | `test_bladesets.js` | [§9.531](../../docs/decisions/9.531.md) |
| 判定表は行も列も後から並べ替えられる（掴む札・↑↓／←→）。確定は`dragend`、既定の行は動かさない | `test_holdpick.js` | [§9.530](../../docs/decisions/9.530.md) |
| 列の並びは表の設定（`[列JSON]`・`table_cols()`の1箇所）。条件の出てくる順から起こさない | `test_bladeset.py`・`test_holdpick.js` | [§9.530](../../docs/decisions/9.530.md) |
| 刃1種類は**設備＋セット（A〜Z）＋刃厚**。名称は鍵にしない（`blade_upsert()`が同じ3つの2行目を断る・呼び名は`blade_label()`） | `test_bladeset.py`・`test_bladeboard.js` | [§9.529](../../docs/decisions/9.529.md) |
| 刃セットを作る・字を変える・消すは`/api/bladeset/blade-sets`の1つの口。**刃選択が名指ししているセットは消さない** | `test_bladeset.py`・`test_bladeboard.js` | [§9.529](../../docs/decisions/9.529.md) |
| 刃選択は判定表3つ（**保持方式 → 刃のカテゴリ → 刃厚**）。後ろの表は前の答えを列にできる。表ごとの項目は`pick_fields_for()`の1箇所 | `test_bladeset.py`・`test_bladepick.js` | [§9.529](../../docs/decisions/9.529.md) |
| 刃の選び方は`bladeChoice()`→`applyBladePick()`、札の字は`pickWord()`。使えない答えは`missing`で言う | `test_bladesets.js`・`test_bladeui.js` | [§9.529](../../docs/decisions/9.529.md) |
| ゴムリングの被りは**見えている色**（`ring_tone()`）で比べる。潤滑リングの`RING_LUBE_HEX`はCSSの`--look-violet`と同じ値 | `test_bladeset.py`・`test_ringboard.js` | [§9.529](../../docs/decisions/9.529.md) |
| 刃組のマスタの盤は`board-kit.js`（骨組み・一覧＋詳細）と`rule-table.js`（判定表）を使う。盤ごとに頭・表を書かない | `test_bladeboard.js`・`test_holdpick.js` | [§9.529](../../docs/decisions/9.529.md) |
| ゴムリングの色の属性（色名・色コード・外径・内径）は色で1つ。書くのは`ring_color_save()`と`_align_ring_color()`だけ | `test_bladeset.py`・`test_ringboard.js` | [§9.528](../../docs/decisions/9.528.md) |
| 色の被りは`ring_color_conflicts()`の1箇所: 同じ色名・色コード・（ゴムリングどうしの）外径は断る、色差20未満は注意 | `test_bladeset.py`・`test_ringboard.js` | [§9.528](../../docs/decisions/9.528.md) |
| フィンガーの材質は**1回の刃組で1つ**。答えは`holdPick()`の`material`（表の行が持つ・空欄は既定） | `test_bladesets.js`・`test_bladeset.py` | [§9.527](../../docs/decisions/9.527.md) |
| フィンガーの在庫は材質ごとに数える（`fingerWidthsOf()`）。図の色の鍵は`fingerTone()`の1箇所 | `test_bladesets.js` | [§9.527](../../docs/decisions/9.527.md) |
| 刃のカテゴリ（通常刃／専用刃）と使用状態（使用中／研磨中）は**刃セット（設備＋組）**の1行。刃の行は名乗るだけ | `test_bladeset.py`・`test_bladesets.js` | [§9.526](../../docs/decisions/9.526.md) |
| 使えるかは`selectable()`の1箇所（研磨中は選ばない）。専用刃は決まりに当たったときだけ・使えなければ`missing` | `test_bladesets.js` | [§9.526](../../docs/decisions/9.526.md) |
| 【§9.529で改めた】刃選択で選べるのは板押さえ方式・板厚・材質・調質。前の項目で書いた決まりは`pickFieldsLegacy`で読み続ける | `test_bladeset.py`・`test_bladesets.js` | [§9.526](../../docs/decisions/9.526.md) |
| フィンガーは名称を持たない。1本＝設備＋幅＋材質（既定ベークライト）。呼び名は`finger_label()` | `test_bladeset.py`・`test_bladesets.js` | [§9.526](../../docs/decisions/9.526.md) |
| 保持方式は`保持方式マスタ`の判定表（上から最初の行・最後が既定）。答えは`holdPick()`、【§9.574で改めた】未登録は既定の行（ゴムリング）だけ | `test_holdpick.js`・`test_bladeset.py` | [§9.524](../../docs/decisions/9.524.md) |
| 条件表の判定は`firstRule()`の1本（刃選択・保持方式・試す行）。仕掛の列は`source.<列名>`、読む行は`st.src` | `test_holdpick.js` | [§9.524](../../docs/decisions/9.524.md) |
| 引き出しの字の段は`tierOf()`の1箇所: **近い段から空いているところへ**。重なるときだけ外の段 | `test_bladeui.js` | [§9.492](../../docs/decisions/9.492.md) |
| 刃組表の区分は条幅ごとに**条数（×N）**を添える。数えるのは`res.segs`（図と同じ割付） | `test_bladeui.js` | [§9.492](../../docs/decisions/9.492.md) |
| ゴムリング・潤滑の本数の欄にも色の●（径の欄と同じ`.bs-ringdot`／`.bs-lubedot`） | `test_bladeui.js` | [§9.492](../../docs/decisions/9.492.md) |
| 拡大図の**半分は押した位置**（軸心より上＝上側）。`axis`とは別の`half`で、答えは`halfAt()`の1箇所（断面図は`data-cy`） | `test_bladeui.js` | [§9.488](../../docs/decisions/9.488.md) |
| 端の区間も押せば拡大図。行は**記号と軸**で引く（`zoomRow()`）。シートの側の残りは「隙間」でなく押さえる量 | `test_bladeui.js` | [§9.487](../../docs/decisions/9.487.md) |
| 断面図の寸法の字は5段（`DIM_FS_TOKENS`＝文字サイズのトークン・既定11px）。「置けないのは2割まで」は最小の段で守る | `test_bladeui.js` | [§9.482](../../docs/decisions/9.482.md) |
| 取付位置の番号が何かは**列の見出し**が言う。等間隔は「1・3…21」へ畳む（`zoneList()`）。枚数は数えられないときだけ | `test_bladeui.js` | [§9.480](../../docs/decisions/9.480.md) |
| 断面図・立体図の的は**区間の面ぜんたい**。当たりは`zoneAt()`が座標で決める（器は当たりを持たない） | `test_bladeui.js` | [§9.475](../../docs/decisions/9.475.md) |
| 記号は札（押す物ではない）。押すのは面で、5px以上動いたら掴んで回しただけ | `test_bladeui.js` | [§9.475](../../docs/decisions/9.475.md) |
| 刃組表の見出しの補足は**値の読み方に要る短い物だけ**（12字まで）。長い説明は ⓘ のポップオーバー（`thTips`） | `test_bladeui.js` | [§9.473](../../docs/decisions/9.473.md) |
| 潤滑リングは刃組表でも**ゴムリングの群の1列**（独立した列群を持たない）。寸法は見出しの`title` | `test_bladeui.js` | [§9.473](../../docs/decisions/9.473.md) |
| OS・DSの字は`sideWord()`の1箇所（刃組基準値の呼び方）。鍵（`data-badge`）は素のまま・静的な字は`data-sw` | `test_bladeui.js`・`test_bladeset.py` | [§9.472](../../docs/decisions/9.472.md) |
| 向きの札は**押した後の図の左右を描く**2択（◆＝基準面・意味は`title`）。大きさは隣の図の札とそろえる | `test_bladeui.js` | [§9.472](../../docs/decisions/9.472.md) |
| 基準面の切り替えは持たない（実機は駆動側＝DS）。左右の見せ方は「基準原点を左／右」とその呼び方が受け持つ | `test_bladeui.js`・`test_bladeset.py` | [§9.470](../../docs/decisions/9.470.md) |
| 立体図の台車は**車輪でレールに載る**。甲板は床と面一・下の箱は車輪の内側（`view().rig`の3つが0） | `test_bladeui.js` | [§9.467](../../docs/decisions/9.467.md) |
| 機体の色は`PAINT`の1箇所（実機の緑・カバーは黄）。フィンガーの押さえのアングルはフィンガー方式の立体図だけ | `test_bladeui.js` | [§9.467](../../docs/decisions/9.467.md) |
| 刃の間隔は**広い／狭い**（`SPAN_WORD`の1箇所。広い＝製品幅＋クリアランス×2）。ゴムリングの行は大径／小径を字で | `test_bladeui.js` | [§9.466](../../docs/decisions/9.466.md) |
| 立体図は`g`だけ写し返す（ギヤボックス＝DS・外せる軸端部＝OS）。機械は動かさず、基準原点の右はカメラの側で合わせる | `test_bladeui.js` | [§9.466](../../docs/decisions/9.466.md) |
| 組む順は**基準面から**、最後にシートの端（部材は基準面の反対＝軸端部を外す側から入れる）。字も基準面から言う | `test_bladeui.js` | [§9.466](../../docs/decisions/9.466.md) |
| 「自動で決まる」の板押さえは1項目。名前は層の総称（板押さえ）、方式は値が言う（`holdName()`）。「保持」と重ねない | `test_bladeui.js` | [§9.465](../../docs/decisions/9.465.md) |
| 向きの既定の側と札の呼び方は**マスタの値が画面へ届くこと**まで網で見る（既定値だけ見ない） | `test_bladeui.js` | [§9.465](../../docs/decisions/9.465.md) |
| 断面図は**寄る・引くもできる**（マウスの下の点を保つ・拡大中は×1の縮尺と中心で）。§9.413の「持たない」を撤回 | `test_bladeui.js` | [§9.463](../../docs/decisions/9.463.md) |
| 【§9.472で作り直した】向きは「基準原点を左／右」の2つの札。`flip`は`flipOf()`の1箇所 | `test_bladeui.js` | [§9.463](../../docs/decisions/9.463.md) |
| OS・DSの端も`[data-badge]`で名乗る（端部の表・模式図の端の区間・断面図の札）。【§9.487で撤回】端は拡大図を開かない | `test_bladeui.js` | [§9.463](../../docs/decisions/9.463.md) |
| 左上の帯は入るなら2列（`hudCols()`が測る）。設定のバッジは中身なりの高さ・字は真ん中 | `test_bladeui.js` | [§9.463](../../docs/decisions/9.463.md) |
| 区分の仮の名前（`LOT1`）は1本目のコイルの番号（`headLot`）に置き換える | `test_bladeui.js` | [§9.463](../../docs/decisions/9.463.md) |
| 板押さえの空きの帯は種類ごと（`holdBand()`の1箇所）。フィンガーも下限ぶん小さく組む・既定0は判定しない | `test_bladeui.js` | [§9.462](../../docs/decisions/9.462.md) |
| 基準面は`datumOf()`の1箇所（**DSに固定**・§9.470）。シートは**反対の端**（`A.floatZ`） | `test_bladeui.js`・`test_bladeset.py` | [§9.461](../../docs/decisions/9.461.md)・[§9.470](../../docs/decisions/9.470.md) |
| 刻みへ寄せるのは**基準面の側の端**（`slip`）。押さえ代・端数に数えない・左右差の向きは`floatZ`を見る | `test_bladeui.js` | [§9.461](../../docs/decisions/9.461.md) |
| 【§9.466で撤回】入れる向き（DS側から）と押し付ける向き（基準面）は別の軸。取り付ける順の字は基準面で変えない | `test_bladeui.js` | [§9.461](../../docs/decisions/9.461.md) |
| フローティングシートは**図面の寸法**の3D（`floatSeat()`・`FSEAT`）。青い印は基準面の端だけ | `test_bladeui.js` | [§9.459](../../docs/decisions/9.459.md) |
| シートの色は`--bs-fig-fseat`（灰の系統は使わない＝軸と見分けられない）。断面図では軸もシートの中を通す | `test_bladeui.js` | [§9.459](../../docs/decisions/9.459.md) |
| 拡大図の字は**中へ貼るのが先**（13px横→縦→9pxまで縮めて横）。引き出すのは入らないものだけ | `test_bladeui.js` | [§9.458](../../docs/decisions/9.458.md) |
| 入らない字は**層で引き出し先を分ける**: スペーサーは軸の段へ・保持層は部材の外の段へ（線は`data-zl`） | `test_bladeui.js` | [§9.458](../../docs/decisions/9.458.md) |
| シートの側の端は**押さえ代（`floatStroke()`・既定0.95）の内**で積む。`fillWithin()`は細かいスペーサー→総枚数→残りの順に少ない積み | `test_bladeui.js` | [§9.457](../../docs/decisions/9.457.md) |
| 押さえ代を超える残りは隙間（`fit.floatSeat.over`・赤）。シートの側の残りは端数の色で塞がない・数えない | `test_bladeui.js` | [§9.457](../../docs/decisions/9.457.md) |
| 拡大図に**反対側の軸の刃（破線）を描かない**。クリアランスの値は足元の説明が言う | `test_bladeui.js` | [§9.457](../../docs/decisions/9.457.md) |
| 記号（A・B…）は**文字ごとに1色**。番号（`tone`）は`buildRows()`が振り、表・図は`data-bc`を名乗るだけ | `test_bladeui.js` | [§9.455](../../docs/decisions/9.455.md) |
| 重ねても**記号の塗りは変えない**（縁の太さと大きさで言う）。光らせる区間の面も記号と同じ色 | `test_bladeui.js` | [§9.455](../../docs/decisions/9.455.md) |
| 潤滑リングは**ゴムリングマスタの行**（種類＝潤滑リング）。寸法・在庫は同じ欄。行が無ければ「入れられない」と言う | `test_bladeset.py`・`test_bladeui.js` | [§9.455](../../docs/decisions/9.455.md) |
| 板の中心は**基準面からの距離**。`centerOf()`の1箇所（作業の値→基準値→有効長の中央）。はみ出す中心は`stop`で断る | `test_bladeui.js` | [§9.456](../../docs/decisions/9.456.md) |
| シートの側の端の残りは**押さえる量**（`fit.floatSeat`）。「埋め切れていない」に数えない・差（−）で出さない | `test_bladeui.js` | [§9.456](../../docs/decisions/9.456.md) |
| **組めない材料**の答えは`stopReasons()`の1箇所（`res.stop`）。空でなければ図も表も描かず、理由と直す場所を1つだけ出す | `test_bladeui.js` | [§9.454](../../docs/decisions/9.454.md) |
| 板の並び（`materialRun()`）は**刃と同じ`origin`**から出す（耳が負でも`matOff`は0） | `test_bladeui.js` | [§9.454](../../docs/decisions/9.454.md) |
| クリアランスは**組める値へ四捨五入**（`clearanceUsed()`の1箇所・刻みはスペーサー寸法の最大公約数）。打った値と使った値を両方持ち、違うときだけ並べて言う | `test_bladeui.js` | [§9.454](../../docs/decisions/9.454.md) |
| ゴムリングは刃のあいだより**下限ぶん以上小さく**組む。帯（`刃組基準値`の`ringGapMin`〜`ringGapMax`）を外れた面は数えて名指しする（橙） | `test_bladeui.js` | [§9.454](../../docs/decisions/9.454.md) |
| 潤滑リングは**ゴムリング方式で広い側の区間の両端**に1本ずつ。色は`--bs-fig-lube`（紫。行に画面の色があればそれ） | `test_bladeui.js` | [§9.454](../../docs/decisions/9.454.md) |
| 断面図の縮尺は**帯（`hudBox()`）を差し引いた高さ**で決める。帯を図に被せない（`view().hudFit`） | `test_bladeui.js` | [§9.454](../../docs/decisions/9.454.md) |
| **製品幅はクリアランスで痩せさせない**。刃が作る境目は「条幅＋クリアランス」ずつ進む | `test_bladeui.js` | [§9.434](../../docs/decisions/9.434.md) |
| 最初に出す図は**断面図**。答えは`FIG_DEFAULT`の1箇所（札の印・器の出し入れ・倒れ先が同じ定数を見る） | `test_bladeui.js` | [§9.440](../../docs/decisions/9.440.md) |
| **余りは層ごとに別**。`rem`＝スペーサーの端数（**0が正**・赤で出す）／`holdRem`＝板押さえの空き（わずかなら可） | `test_bladeui.js` | [§9.441](../../docs/decisions/9.441.md) |
| 拡大図は**押した軸**の半断面。的が`data-axis`を名乗り、`zoomFigure()`がその軸の区間を選ぶ（描き直しでも同じ軸）。どちらの半分かは§9.488 | `test_bladeui.js` | [§9.442](../../docs/decisions/9.442.md) |
| 断面図でも設定が読める（クリアランス／ラップ／板押さえの色・外径）。中身は`chipBandItems()`の1箇所 | `test_bladeui.js` | [§9.443](../../docs/decisions/9.443.md) |
| **帯は増やさない**。設定は左上の帯の3行目（新しい帯を作ると左上と真上で重なる・実測5364px²） | `test_bladeui.js` | [§9.443](../../docs/decisions/9.443.md) |
| 帯には**値だけ**。散文（理由・いつも同じ事実）は「使い方」が持つ——1行増えるたび字の置き場が減る | `test_bladeui.js` | [§9.443](../../docs/decisions/9.443.md) |
| **置く前に空いているか確かめる**（帯・記号の札・すでに置いた字）。置けなければ置かずに数える | `test_bladeui.js` | [§9.443](../../docs/decisions/9.443.md) |
| 逃がすのは**群ごと1つの量**（段ごとに違う量で押すと段が同じ高さに来る）。丸めずに群ごと動かす | `test_bladeui.js` | [§9.443](../../docs/decisions/9.443.md) |
| 【§9.429を言い直した】「1つも落とさない」→ **数え落とさない＋置けないのは2割まで＋重なり0** | `test_bladeui.js` | [§9.443](../../docs/decisions/9.443.md) |
| 網は**絵でなく「どの区間から組んだか」**で見る（器が`data-axis`／`data-zone`を名乗る） | `test_bladeui.js` | [§9.442](../../docs/decisions/9.442.md) |
| 【§9.455で撤回】図の記号は軸で色を分ける（`--bs-fig-badge-up`／`-lo`） | `test_bladeui.js` | [§9.442](../../docs/decisions/9.442.md) |
| 【§9.432を撤回】「上下刃の中心間」は拡大図に出さない（値は見出しが持つ）。【§9.457で撤回】破線の刃は残す | `test_bladeui.js` | [§9.442](../../docs/decisions/9.442.md) |
| 「許容 0〜gapMax」をやめた。直すべき端数を「許してよいもの」として緑で見せない | `test_bladeui.js` | [§9.441](../../docs/decisions/9.441.md) |
| 組んでみて初めて分かる断りは`res.fit`の1箇所が数える（`spacerGap`／`bareHold`）。表の上へ帯で出す | `test_bladeui.js` | [§9.441](../../docs/decisions/9.441.md) |
| 板押さえは**OS側から先着順**で在庫を使う。狭い区間は入る幅が1つしか無く先に飢える——**空になった区間を名指しする** | `test_bladeui.js` | [§9.441](../../docs/decisions/9.441.md) |
| フィンガーの色は**模式図と同じトークン**（`--bs-fig-finger`＝ベークライトの茶）。断面図だけリテラルにしない | `test_bladeui.js` | [§9.441](../../docs/decisions/9.441.md) |
| ゴムリングは**色・外径も刃組表で読める**（色見本の丸つき）。「表示」の保持層の札は方式の名前で出す | `test_bladeui.js` | [§9.441](../../docs/decisions/9.441.md) |
| 部品を読めない端末では**既定で開いたときだけ模式図へ倒す**（断りの字も引っ込める）。自分で押した人には断る | `test_bladeui.js` | [§9.440](../../docs/decisions/9.440.md) |
| 模式図の**軸は viewBox の中央**。左右の余白は同じ（見出しが縮まない最小の幅から決める） | `test_bladeui.js` | [§9.440](../../docs/decisions/9.440.md) |
| 図の中身は viewBox からはみ出さない（青い印は軸の外へ`capW`張り出す） | `test_bladeui.js` | [§9.440](../../docs/decisions/9.440.md) |
| 下バリ＝上刃の内々が幅＋クリアランス×2／下刃の外々が幅（上バリは逆）。条の端は`cutFace()`の1箇所 | `test_bladeui.js` | [§9.434](../../docs/decisions/9.434.md) |
| ゴムリングは**広げた側（内々）が小径・製品幅を作る側（外々）が大径** | `test_bladeui.js` | [§9.434](../../docs/decisions/9.434.md) |
| ゴムリングは**径も図で読める**（帯の字＋上の帯が色・径・大小を言い切る） | `test_bladeui.js` | [§9.434](../../docs/decisions/9.434.md) |
| 刃が作る寸法を区間へ添える。どちらの対かは`bladeSpan()`が**幅から**決める（字は§9.466で広い／狭い） | `test_bladeui.js` | [§9.434](../../docs/decisions/9.434.md) |
| 図に入らない字は**落ちない置き場**を1つ持つ（刃の間隔は刃組表の列） | `test_bladeui.js` | [§9.434](../../docs/decisions/9.434.md) |
| **残す側（`keepSide()`）は向きから引く。控えない**（控えを後で書くと初回だけ切り口が反対側へ行く） | `test_bladeui.js` | [§9.437](../../docs/decisions/9.437.md) |
| 模型は**何から組んだか**を名乗る（図の種類＋割付＋**残す向き**）。描く前に食い違っていたら組み直す | `test_bladeui.js` | [§9.433](../../docs/decisions/9.433.md)・[§9.437](../../docs/decisions/9.437.md) |
| 図に浮かせた札の置ける範囲は**帯（`.bs-hud`）を測って**決める（固定の数に足して追いかけない）。**横も見る** | `test_bladeui.js` | [§9.437](../../docs/decisions/9.437.md) |
| **帯を書いてから札を置く**（`sides()`→`place()`）。逆だと最初の1枚だけ帯が空で、札が帯の下へ上がって重なる | `test_bladeui.js` | [§9.437](../../docs/decisions/9.437.md) |
| 対で出す札（OS・DS）は**同じ高さにそろえる**（片方だけ避けると段違いに見える） | `test_bladeui.js` | [§9.437](../../docs/decisions/9.437.md) |
| 拡大図の引き出し線は**対象の中心へ引き、終端に点を打つ**（§9.418の「縁から引く」は拡大図では撤回） | `test_bladeui.js` | [§9.437](../../docs/decisions/9.437.md) |
| 引き出し線の始点は**その札が実際に書く行数**から出す（段の高さで決め打つと1行の札で12px浮く） | `test_bladeui.js` | [§9.437](../../docs/decisions/9.437.md) |
| 引き出しは**段ごとに色を変え、線と字は同じ色**（`--bs-fig-lead0..2`）。太さは1.3まで（部材より太くしない） | `test_bladeui.js` | [§9.437](../../docs/decisions/9.437.md) |
| 拡大図の窓は**見出しの帯を掴んで動かせる**（図そのものは掴めない・器の縁で止める） | `test_bladeui.js` | [§9.437](../../docs/decisions/9.437.md) |
| 組めなかったら「今の物ではない」と名乗り、**器を空にする**（前の図の絵を残さない） | `test_bladeui.js` | [§9.433](../../docs/decisions/9.433.md) |
| 板と刃は同じ割付から出る。1条目の左端＝1本目の切断位置（`view().matOff`は0） | `test_bladeui.js` | [§9.433](../../docs/decisions/9.433.md) |
| 断面図は必ずライン位置で見る（立体図の引き出しを引きずらない） | `test_bladeui.js` | [§9.433](../../docs/decisions/9.433.md) |
| 拡大図は**選んだ軸の半断面**（縦＝半径・中心線から外へ）。軸を描き、スペーサーは厚さ20mmの輪として出す | `test_bladeui.js` | [§9.432](../../docs/decisions/9.432.md) |
| 半断面の網は**帯の高さの比**で見る（軸:スペーサー＝5.00／刃の張り出し:スペーサー＝2.95）。期待値は基準値から起こす | `test_bladeui.js` | [§9.432](../../docs/decisions/9.432.md) |
| 拡大図のラベルは**対象へ直に貼る**（横→縦→引き出しの順）。引き出すのは「貼る相手が無い寸法」と「字が入らないほど細い部材」だけ | `test_bladeui.js` | [§9.430](../../docs/decisions/9.430.md) |
| 引き出す字は**値だけ**（層の名前は左の余白に1回）。名前を添えるのは部材でないもの（隙間・上下刃の中心間）だけ | `test_bladeui.js` | [§9.432](../../docs/decisions/9.432.md) |
| 断面図の寸法は**1つも落とさない**（中＋引き出し＝出すべき数）。字どうしも重ねない | `test_bladeui.js` | [§9.429](../../docs/decisions/9.429.md) |
| 引き出しは**軸の中に3段**（ゴムリングは輪の外に2段）。【§9.492で改めた】段は`x`順に振り分け、段の中は`spread()`で押し広げる | `test_bladeui.js` | [§9.429](../../docs/decisions/9.429.md) |
| 席を配るのは`blade-core.js`の`spread()`の1箇所（拡大図と断面図が共有）。入りきらない数は図の読み方が言う | `test_bladeui.js` | [§9.429](../../docs/decisions/9.429.md) |
| 図の切り替えを受けるのは`setMode(on,kind,割付)`の1箇所。**組むのは1回**（先に`sync()`を呼ぶと前の図のまま1枚描く） | `test_bladeui.js` | [§9.428](../../docs/decisions/9.428.md) |
| 描くのは**いま選ばれている図**の模型。`builtCut`と食い違ったら`render()`が描く前に組み直す | `test_bladeui.js` | [§9.428](../../docs/decisions/9.428.md) |
| 差分の基準は**4段**（記録 → 前回流した材料 → いまの材料 → 無し）。②③は計算値だと断り、②は出どころを言う | `test_bladeui.js` | [§9.425](../../docs/decisions/9.425.md) |
| 記録には**元板巾**（`cond.W`）も残す。無い記録からは材料を組み直さない（0で埋めない） | `test_bladeui.js` | [§9.425](../../docs/decisions/9.425.md) |
| どの段と比べているかは**器が名乗る**（`data-base`）。網は字で見分けない（稼働中の断りに当たる） | `test_bladeui.js` | [§9.425](../../docs/decisions/9.425.md) |
| 「材料が違えば答えも違う」は**同じ節の中の2枚**で見る。離れた節の数字と比べない | `test_bladeui.js` | [§9.425](../../docs/decisions/9.425.md) |
| 台車は**台車マスタ**（設備ごと1台1行）。札の顔ぶれも台数もここが決める——画面へ`A`/`B`を書かない | `test_bladeui.js`・`test_bladeset.py` | [§9.424](../../docs/decisions/9.424.md) |
| 台車が入るのは**初期セット**（`A台車`・`B台車`）。`replace`でも消さない（記録が名前で結び付く） | `test_bladeset.py` | [§9.424](../../docs/decisions/9.424.md) |
| 「台車なし」は**自動で入れない**。綴りは`CARRIAGE_NONE`の1箇所で、1行足せば選べる | `test_bladeset.py` | [§9.424](../../docs/decisions/9.424.md) |
| 台車が1つなら**直前の刃組が組み替える相手**（飛ばさない）。「稼働中で外せない」は別の台車のときだけ | `test_bladeui.js` | [§9.424](../../docs/decisions/9.424.md) |
| 「表示」で消した部材の見せ方は3つ（薄く／線だけ／出さない）。答えは`skin()`の1箇所——材質を返し、無ければ描かない | `test_bladeui.js` | [§9.422](../../docs/decisions/9.422.md) |
| 隠し方の札は**「表示」と同じ群の中**（別の群に離すと何に効くか読めない）。並びは残る量の多い順 | `test_bladeui.js` | [§9.422](../../docs/decisions/9.422.md) |
| 薄く残しても**字は増やさない**（寸法・札は`D3.show`で落としたまま）。色も変えない | `test_bladeui.js` | [§9.422](../../docs/decisions/9.422.md) |
| 消したときの知らせは**いまの隠し方まで**言う。呼び名は`HIDE_WORD`の1箇所 | `test_bladeui.js` | [§9.422](../../docs/decisions/9.422.md) |
| 同じ寸法が続くぶんは**「×枚数」で1つ**（隣り合って・同じ軸で・同じ寸法のときだけ） | `test_bladeui.js` | [§9.420](../../docs/decisions/9.420.md) |
| 部材の字は記号（A・B…）の席を避ける（記号は軸の中心・字は軸の外寄り） | `test_bladeui.js` | [§9.420](../../docs/decisions/9.420.md) |
| 有効長は**寸法線**で言う（端の立て線2本＋あいだの線＋値）。足元の帯へ重ねない | `test_bladeui.js` | [§9.420](../../docs/decisions/9.420.md) |
| 同じ切断の上下の刃は**刃厚＋クリアランス**だけ中心がずれる（重なると円周でぶつかる） | `test_bladeui.js` | [§9.419](../../docs/decisions/9.419.md) |
| 【§9.434で撤回】直すのは刃の載る位置だけ・条幅の出方は変わらない（半分ずつ寄せると**幅が痩せる**） | `test_bladeui.js` | [§9.419](../../docs/decisions/9.419.md) |
| 端から端は**有効長ちょうど**。設定有効長と上下それぞれの合計長を差つきで出す | `test_bladeui.js` | [§9.418](../../docs/decisions/9.418.md) |
| 断面図の板のずれは**板厚1枚ぶん**（模式図と同じ量）。2倍ずらさない | `test_bladeui.js` | [§9.418](../../docs/decisions/9.418.md) |
| スペーサーの字は**軸の上・そのスペーサーの側**、ゴムリングの字は**輪の帯の中**（混ぜない） | `test_bladeui.js` | [§9.418](../../docs/decisions/9.418.md) |
| 引き出し線は**対象の縁から**引く（宙に浮かせない）。段は部材の種類ごとに分ける | `test_bladeui.js` | [§9.418](../../docs/decisions/9.418.md) |
| 網が打つ材料は**現場でよくある形**（50mm×22条・元板巾1130＝片耳15mm）。元板巾を先に打つ | `test_bladeui.js` | [§9.423](../../docs/decisions/9.423.md) |
| 図は**両の端で**確かめる（混んだ50mm×22条と、幅の広い279.8mm×4条）。片方だけで決めない | `test_bladeui.js` | [§9.418](../../docs/decisions/9.418.md)・[§9.423](../../docs/decisions/9.423.md) |
| 区間より長い積みを作らない（`fillWith`は切り下げ）。超えれば刃の位置が動く | `test_bladeui.js` | [§9.418](../../docs/decisions/9.418.md) |
| 図は丸めのせいで部材を落とさない（`PACK_EPS`）。端数は空けずに端数の色で置く | `test_bladeui.js` | [§9.418](../../docs/decisions/9.418.md) |
| 断面図に出てよいのは有効長と青い印まで。機械まわりの既定の行き先は`rig` | `test_bladeui.js` | [§9.418](../../docs/decisions/9.418.md) |
| 板の札は材料の帯の**条が寄っていない側**へ1行で。外へ出すとゴムリングに乗る | `test_bladeui.js` | [§9.418](../../docs/decisions/9.418.md) |
| 部材の幅はその部材の帯の中へ（輪の切り口は軸の上下2本の帯）。入る判定は横と縦の両方 | `test_bladeui.js` | [§9.418](../../docs/decisions/9.418.md) |
| 切断の破線は断面図だけ・1本（模式図は刃そのものが上下に並ぶ） | `test_bladeui.js` | [§9.418](../../docs/decisions/9.418.md) |
| 断面図の区間も`data-badge`と`.bs-bhit`を名乗る。連動も拡大図も**模式図の配線のまま** | `test_bladeui.js` | [§9.417](../../docs/decisions/9.417.md) |
| 【§9.475で撤回】断面図の的は2枚——区間ぜんたいは光るだけ、押せるのは記号の札だけ | `test_bladeui.js` | [§9.417](../../docs/decisions/9.417.md) |
| 図の札は枠を持たない（読み取り専用の値を押せる物に見せない）。部材の外へ置く | `test_bladeui.js` | [§9.417](../../docs/decisions/9.417.md) |
| 記号の印の塗り直しは「顔ぶれが変わったとき」だけ（回すたびに器を走査しない） | `test_bladeui.js` | [§9.417](../../docs/decisions/9.417.md) |
| 軸はスペーサーより暗い（刃→軸→スペーサーの3段）。隣り合う差は**2:1以上**——輝度で測る | `test_bladeui.js` | [§9.416](../../docs/decisions/9.416.md) |
| 断面図が模式図の色を借りるのは`cutColor()`の1箇所。立体図は機械の見た目のまま | `test_bladeui.js` | [§9.416](../../docs/decisions/9.416.md) |
| 光の配分は図ごとに別（断面図＝地明かり主役）。艶も落とす——正対した面は材質の色でなく光の色を返す | `test_bladeui.js` | [§9.415](../../docs/decisions/9.415.md) |
| 断面図の板・耳屑は**模式図と同じ色**（`--bs-fig-strip`／`--bs-fig-trim`）。明るい鋼色だと地に溶ける | `test_bladeui.js` | [§9.415](../../docs/decisions/9.415.md) |
| 器の大きさは`ResizeObserver`で見張る（`resize`は窓しか見ない）。図を離れるときも`applyCut()`を通す | `test_bladeui.js` | [§9.415](../../docs/decisions/9.415.md) |
| 模式図に描く「物」は**直角**。角丸を残すのは文字の器（`bs-bdgr`・`bs-chip-band`）だけ | `test_bladeui.js` | [§9.415](../../docs/decisions/9.415.md) |
| 図の札（DS/OS・上軸/下軸/材料）は**読み取る値（条番号・条幅）より大きくしない** | `test_bladeui.js` | [§9.415](../../docs/decisions/9.415.md) |
| 【§9.425で4段にした】台車差分の基準は「記録 → 標準構成 → 無し」の3段 | `test_bladeui.js` | [§9.415](../../docs/decisions/9.415.md) |
| 刃組の計算は`blade-core.js`（画面を知らない）、画面は`blade-view.js`の2本 | `test_bladeui.js` | [§9.377](../../docs/decisions/9.377.md) |
| 部材は設備ごと。「すべての設備」は受け付けない | `test_bladeset.py` | [§9.377](../../docs/decisions/9.377.md) |
| 【§9.528で改めた】ゴムリングは色（＝外径）×幅で1本。同じ色をそろえるのは`ring_upsert()`の1箇所 | `test_bladeset.py` | [§9.377](../../docs/decisions/9.377.md) |
| 色名を外径から起こさない。周期は「名前の無い径」の言い換え | `test_bladeset.py` | [§9.377](../../docs/decisions/9.377.md) |
| 刃組基準値は「既定はコード・上書きだけがDB」。登録が無くても画面は開く | `test_bladeset.py` | [§9.377](../../docs/decisions/9.377.md) |
| 初期セットは足し算にならない（2度押しても増えない） | `test_bladeset.py` | [§9.377](../../docs/decisions/9.377.md) |
| 軸の寸法はスペーサーが作る。保持層（ゴムリング／フィンガー）は寸法に効かない | `test_bladeui.js` | [§9.377](../../docs/decisions/9.377.md) |
| フィンガー方式では押上げ・ニップの判定を出さない（0を出さない） | `test_bladeui.js` | [§9.377](../../docs/decisions/9.377.md) |
| 予定から運ぶのは「その行より後ろに並ぶ作業」。読めない項目は渡さない | `test_bladeui.js` | [§9.377](../../docs/decisions/9.377.md) |
| 立体図は模式図と**同じ`res`**から組む。両方が使う小道具は`blade-core.js`へ置く | `test_bladeui.js` | [§9.377](../../docs/decisions/9.377.md) |
| three.jsは同梱しない。読む先と版は`THREE_SRC`の1箇所、取りに行くのは**押したときだけ** | `test_bladeui.js` | [§9.377](../../docs/decisions/9.377.md) |
| 部品を読めない端末では**字で断る**。模式図はそのまま使える | `test_bladeui.js` | [§9.377](../../docs/decisions/9.377.md) |
| 段取りの順は`blockReason()`の1箇所。**進める手順が必ず1つ残る** | `test_bladeui.js` | [§9.377](../../docs/decisions/9.377.md) |
| 耳屑の幅は「耳」の字の真下へ積む。図の端で止める（はみ出さない） | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| 区間を押すと拡大図。的は重ねるときと同じ区間ぜんたい、閉じる道は3つ | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| 拡大図の字は部材の中に入れず、等間隔のスロットへ引き出してそろえる | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| 部材の寸法は**丸めない**（`10.025`→`10.03` は在庫に無い別の部材の名前） | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| 拡大図は押した区間の反対側の半分へ出す（押した区間を覆わない） | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| 有効幅の境目の青い印は断面図にも出す（色も径も模式図と同じ）。立体図には出さない | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| 視点を動かせるようにしたら**光も一緒に動かす**（止めると回した先が黒く、穴に見える） | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| 拡大図の字は**器の幅で置き分ける**。入るものは中へ、入らないものだけ引き出す | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| スロットは**外へ出すぶんだけ**で配る。1段に収まらないときは2段へ | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| 順序で交差を防ぐなら、**渡す並びを x 順にしてから**配る | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| 落としていないことは**足し算で見る**（中に書いた数＋引き出した数＝出すべき数） | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| 誇張は**片側だけ入れない**。板を太らせたら上下軸も離す（でないと刃へめり込む） | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| 刃先の隙間は見かけの板厚の5倍（`CUT_OPEN`）。板が占めるのは3倍ぶん | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| 「めり込まない」は絵ではなく**組み立てている値**で見る（`cutGap`と`matSpan`） | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| 拡大図のクリアランスは反対側の軸の刃を破線で添える。値は真の値 | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| 断面図の板は**厚みを誇張する**（実寸では1pxも出ない）。倍率は字で言う | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| `matShift()`は模式図の座標で答える。立体へ写すときは**Yの符号を返す** | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| 板の札は軸の外へ出す（板と軸のあいだは実寸60mm弱しかない） | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| 断面図は板幅の中心を起点に回せる。±1.15radで止め【寄る・引くは§9.463で持つようにした】 | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| 「視点を戻す」は段取りの群の外（断面図では段取りごと伏せる） | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| `setPointerCapture`は掴めないと投げる。回すこと自体には要らない | `test_bladeui.js` | [§9.413](../../docs/decisions/9.413.md) |
| 刃組スケジュール一覧の行からも入れる（的は題名の横・道は`openRowLink()`の1本） | `test_bladeui.js` | [§9.408](../../docs/decisions/9.408.md) |
| 標準の条件（既定値・基準値・刃の選び方）は`blade-core.js`の1箇所。刃は**材料を当ててから選ぶ** | `test_bladeui.js` | [§9.408](../../docs/decisions/9.408.md) |
| 記録が無い段取りは標準の計算値を出し、**記録と見込みを字で書き分ける**（読めなければ計算しない） | `test_bladeui.js` | [§9.408](../../docs/decisions/9.408.md) |
| 断面図は台車を回さない（裏返すのはカメラ側だけ）。切り口は面を置いて塞ぐ | `test_bladeui.js` | [§9.412](../../docs/decisions/9.412.md) |
| 入口は段取りの行だけ。左メニューには置かない（文脈の無いまま開かせない） | `test_bladeui.js` | [§9.379](../../docs/decisions/9.379.md) |
| 【§9.526で改めた】刃の状態は3つ。既定は「一般」、「専用」は`刃選択マスタ`に当たったときだけ | `test_bladeset.py`・`test_bladeui.js` | [§9.379](../../docs/decisions/9.379.md) |
| 刃選択の条件は行ごとAND・最初に当たった1行。**条件が空の行は当たらない** | `test_bladeset.py`・`test_bladeui.js` | [§9.379](../../docs/decisions/9.379.md) |
| 【§9.526で改めた】選べる刃かの判定は`selectable()`の1箇所（外れるのは「メンテナンス中」だけ） | `test_bladeui.js` | [§9.379](../../docs/decisions/9.379.md) |
| フィンガーは板押さえ。上下軸と板のあいだ・板の両側へ描く（軸に被せない） | `test_bladeui.js` | [§9.379](../../docs/decisions/9.379.md) |
| 軸方向から見たフィンガーは幅×厚みの四角。研削は奥行きの面なので見えない | — | [§9.379](../../docs/decisions/9.379.md) |
| 端部（OS/DS）の表は右レール。図の段へ戻すと模式図が7割まで痩せる | `test_bladeui.js` | [§9.379](../../docs/decisions/9.379.md) |
| 模式図は器の横幅を使い切っている。`grow`では1pxも広がらない（器の側を削る） | `test_bladeui.js` | [§9.378](../../docs/decisions/9.378.md) |
| 板の場所を答えるのは`matBands()`の1箇所。押さえは**真下の条の面**へ当てる（外枠だと隙間が残る） | `test_bladeui.js` | [§9.385](../../docs/decisions/9.385.md) |
| 押さえの網は「外枠」で見ない。軸と**その条**のあいだに在るか・どの条にも食い込まないかで見る | `test_bladeui.js` | [§9.385](../../docs/decisions/9.385.md) |
| 刃組表の区分（ロット番号・条幅）は本文（`--tbl-fs`）より小さくしない | — | [§9.385](../../docs/decisions/9.385.md) |
| 図と表の連携の的は**区間ぜんたい**。記号の札だけにしない（実測27×29px→67×136px） | `test_bladeui.js` | [§9.386](../../docs/decisions/9.386.md) |
| SVGの図形の強調は`fill`／`stroke`／`fill-opacity`で書く。`background`／`border-color`は描かれない | `test_bladeui.js` | [§9.386](../../docs/decisions/9.386.md) |
| 透明な的には`pointer-events:all`を付ける（無いと素通りする） | `test_bladeui.js` | [§9.386](../../docs/decisions/9.386.md) |
| 刃組表の行の印は全行が持つ`.bs-bd`へ。`td:first-child`は`rowspan`で行ごとに変わる | — | [§9.386](../../docs/decisions/9.386.md) |
| 刃組は**1本目に切るコイル1本**で組む（`bladeSeedLots`）。次の刃組までの全ロットを同じ元板に混ぜない | `test_bladeui.js` | [§9.387](../../docs/decisions/9.387.md) |
| 組む単位（コイル1本）と数える単位（次の刃組までの本数・`bladeRunPlan`）は別。関数を分けたまま保つ | `test_bladeui.js` | [§9.387](../../docs/decisions/9.387.md) |
| 1本目が分割ありなら子ロットが条。子が読めないときは条にせず件数で言う | `test_bladeui.js` | [§9.387](../../docs/decisions/9.387.md) |
| 条の設計は必須。止めるのは**確定保存の1箇所**だけ（図・刃組表・所要は見せたまま） | `test_bladeui.js` | [§9.387](../../docs/decisions/9.387.md) |
| 条の設計が済んでいればその並びで開く（予定の写しで黙って上書きしない）。戻す道は記録を消さない | `test_bladeui.js` | [§9.387](../../docs/decisions/9.387.md) |
| 分割なしのコイルの幅・条数は**仕掛データの完全な行**から読む（写しには表に出していない列が無い） | `test_bladeui.js` | [§9.388](../../docs/decisions/9.388.md) |
| 完全な生データを取る口は`WL.split.lotRow`の1つ。判定は`bladeLotsFromSource`の純粋な関数へ切り出す | `test_bladeui.js` | [§9.388](../../docs/decisions/9.388.md) |
| 条数の範囲（1〜40）は測定画面の`defaultHorizontalCount`と同じにそろえる | `test_bladeui.js` | [§9.388](../../docs/decisions/9.388.md) |
| 取り直した値を当てないのは2つ——条の設計が記録済み／1本目が分割あり | `test_bladeui.js` | [§9.388](../../docs/decisions/9.388.md) |
| 向きの切り替えは刃組図の見出し。手順の窓の下に入るので、閉じてから押す | `test_bladeui.js` | [§9.380](../../docs/decisions/9.380.md) |
| フィンガーを当てる先は「いちばん外へ寄った板の面」（中心線だと寄った条へ食い込む） | `test_bladeui.js` | [§9.380](../../docs/decisions/9.380.md) |
| 刃選択の盤は「文として読める＋試し欄＋条件ごとの○×」。判定は`blade-core`を呼ぶ | `test_bladepick.js` | [§9.380](../../docs/decisions/9.380.md) |
| 設定の窓は触るたびに作り直さない。`input`で写し、描き直すのは他のカードだけ | `test_bladepick.js` | [§9.380](../../docs/decisions/9.380.md) |
| `normalize()`はサーバーの答えを選り分けない。足した鍵はここにも書く | `test_bladeui.js` | [§9.381](../../docs/decisions/9.381.md) |
| 条の設計は決めたその場で記録できる。状態は未記録／記録済み／記録と違うの3つ | `test_bladeui.js` | [§9.381](../../docs/decisions/9.381.md) |
| 刃組の確定保存は1件に全部載せる（台車・刃・部材・設定・予定本数・1本目の材料） | `test_bladeui.js` | [§9.382](../../docs/decisions/9.382.md) |
| 予定本数はコイルの本数（条では数えない）。範囲は次の刃組まで | `test_bladeui.js` | [§9.382](../../docs/decisions/9.382.md) |
| 刃組スケジュール一覧は記録と予定を`stopId`で結ぶ。未記録は字で書く | `test_bladeui.js` | [§9.383](../../docs/decisions/9.383.md) |
| 部材の並びは大きい寸法から。「種類×数」と「何種・何本」の両方を言う | `test_bladeui.js` | [§9.383](../../docs/decisions/9.383.md) |
