#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""変更したファイルから、関係のある回帰テストを選ぶ(§9.103)。

    tests/run_all.sh --changed        # 変更ファイルに関係するものだけ回す
    python3 tests/pick_tests.py       # 選ばれたテスト名を並べて出す
    python3 tests/pick_tests.py --why # どのファイルがどの規則で何を呼んだか
    python3 tests/pick_tests.py backend/routes/logs.py static/js/core/log-view.js

**これは絞り込みの手掛かりであって、フルスイートの代わりではない。**
通しを回すかどうかは利用者が決める（CLAUDE.md「作業の進め方」A。
「コミット前は必ず通す」は撤回した）。ここは「関係ない」と判断できる根拠が
下の表(人が書いたもの)しかない道具で、表が間違っていれば見落とす。
**絞り込みで回したことと、通していないことを報告に書く。**

設計:
 ・**分からないものは全部回す**(`ALL`)。当たる規則が無いファイルを
   「関係なし」と読むと、道具が黙って安全網を外すことになる。
 ・**安い静的検査は常に回す**(`ALWAYS`)。1本1秒以下で、しかも
   「グローバルを増やした」「索引を更新し忘れた」のような、変更した
   ファイルからは辿れない種類の崩れを見る。
 ・表の腐りは `tests/test_pick.py` が見る——存在しないテスト名、
   どの規則からも呼ばれないテスト、どの規則にも当たらないソース。
"""
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TESTS = ROOT / 'tests'

# 常に回す静的検査(サーバーもブラウザも要らない安い網)。
# §9.275: どの`.py`を触っても走らせる（知らないエスケープは、書いた本人の
# Pythonでは警告にならないことがある——利用者の端末で初めて出た）。
# §9.276 ④: 説明文の生タグも同じ——**画面を開いて回らないと見えない**ので、
# 開き忘れた1つが永久に残る。字を見るだけの網なら新しいマスタも自動で対象。
ALWAYS = ['test_patchlint', 'test_globallint', 'test_dskeylint', 'test_csslint',
          'test_docindex', 'test_pywarn', 'test_hintlint',
          # §9.604: 窓の言葉（英字の小見出し・「OK」の確かめる窓）を字で読む（1秒未満・150か所）
          'test_modalwords',
          # §9.315: 後から足した列を「無ければ足す」のは1箇所。マスタを1つ
          # 足した人がここを通さずに書くと、同じ不具合が別の列で戻る。
          'test_ddllint',
          # §9.324 R4: 真偽の読み方の写しが残っていないか（1秒未満）
          'test_flags',
          # §9.324 R2: ルートの失敗の受け方は api_guard の1箇所（写しを機械で数える）
          'test_apiguard',
          # §9.337: テストの層（純粋/煙/全件）が崩れていないか。**ここが崩れると
          # CIの1段目が静かに減る**ので、どのファイルを触っても見る（1秒未満）。
          'test_layers',
          # §9.324 R1: 列定義は TableDef の1箇所（位置読みの写しを機械で数える・数秒）
          'test_tabledef',
          # §9.326: 標準の静的解析（pyflakes／eslint）。どの .py/.js を触っても数秒で回る
          'test_pyflakes', 'test_eslint', 'test_routesplit', 'test_quietlint',
          # §9.566: 画面のJSの型の検査（JS を触ったら必ず・約20秒）
          'test_tscheck',
          # §9.522 REVIEW 3-22: 長い関数の本数・超過行数が増えていないか（数秒）
          'test_funclen',
          # §9.329 REVIEW 3-2: db_access の層と、読み込みの副作用（1秒未満）
          'test_dblayer',
          # §9.633: Python→Rust の移行の決まり（書き手の対応表は backend のどの .py の SQL でも変わる・数秒）
          'test_rustplan',
          'test_body',
          # §9.332: 紙まわりの写しが増えていないこと
          'test_printcore',
          # §9.324 R3: JSの読み込み順は core.py の JS_FILES の1箇所（static/js と突き合わせる）
          'test_loadorder',
          # §9.347 REVIEW 3-15: 固定待ちとハーネスの写しが増えていないか（1秒未満）
          'test_waitlint',
          # §9.349 REVIEW 3-21: 関数の中の import が増えていないか（輪を隠す道）
          'test_importlint',
          # §9.544: 共有の層が画面のポートを知らない（デスクトップ版の前提・1秒未満）。
          # 共有の基本部品を読むモジュールを**足した側**からは辿れないので常に見る
          'test_portdep']

# 束ねた呼び名。右辺は実際のテスト名。
G = {}
G['一覧'] = ['test_nav', 'test_navwords', 'test_popmenu', 'test_listcache', 'test_listperf', 'test_allrows',
             'test_filterio', 'test_filteruser', 'test_filteractive', 'test_filterkeep',
             'test_filterlock',
             'test_cols', 'test_headbar', 'test_dsnav', 'test_dsrestart', 'test_listmodal', 'test_filter',
             'test_audit', 'test_sub', 'test_uisize', 'test_ttlcache',
             # §9.239 ⑤: 子ロットの畳み込みと列の一時的な色
             'test_gridchild', 'test_coltint',
             # §9.468: 一覧の道具の帯は2段（すぐ使う操作／常に見る状態）・「☰ 表示」
             'test_listbar',
             # §9.591: 一覧の道具（スライサー・色付け・拡大・ファイル）
             'test_listtools', 'test_listtoolsui',
             # §9.612: 絞り込みの帯（LotScope の型）・予定に入れたロットを伏せる決まり
             'test_filterbarui', 'test_lotident', 'test_listbarrows']
# 操業データ(§9.215)は測定画面のカード。マスタ管理からも触るので「マスタ」群。
G['操業データ'] = ['test_opdata', 'test_opui', 'test_msteps', 'test_maint', 'test_crudroutes',
                   'test_opchoice', 'test_oplimit', 'test_oprange', 'test_opmother', 'test_opunit',
                   # §9.242 ④: ③「記録した値」も操業データ項目マスタの行から作る
                   'test_opauto', 'test_recvalues',
                   # §9.243: 「記録した値」の配置をD&Dで組む専用のマスタ
                   'test_reclayout',
                   # §9.246 ①: 「空欄の札」は組み込みの選択欄でも効く
                   'test_opblank',
                   # §9.323 ①: 測定画面からマスタへ間接登録する経路
                   'test_opinline',
                   # §9.247 ①: トグルの作り直しと、足した2つの選ばせ方
                   'test_opwidget',
                   # §9.305 ①: 入力値の丸め（測定項目マスタ）
                   'test_mround',
                   # §9.306: 選択肢の親子（リンクマスタ）。サーバーは
                   # `test_choicelink`、**測定画面で実際に絞られるか**は
                   # `test_opparent`——どちらか片方だけでは、サーバーが
                   # 正しく答えていても画面が引かない実装が素通りする。
                   'test_choicelink', 'test_opparent',
                   # §9.306-B: リンクマスタの盤（押す道・掴む道・断り）
                   'test_choicelinkui']
# 異常位置判定と条の設計の連携(§9.226 ④)。どちらを触っても両方を回す。
# §9.319-C: 紙の異常位置判定とピッチ判定（塊を分ける・文字を本文並みに）
G['異常位置'] = ['test_defect', 'test_defectlink', 'test_splitlive', 'test_splitjudge', 'test_scsplit',
                 'test_rpdefect',
                 # §9.239 ⑥: ピッチ→ロール判定とロールマスタ
                 'test_roll', 'test_mmfold',
                 # §9.241 ④⑤: ロールの読み込み経路と、入力の取り消し
                 'test_rollload',
                 # §9.251: 全削除・完全入替（ロールが1本も無くなる形を通る）
                 'test_rollwipe']
# 操業データの意匠・設定窓・空きの群（§9.227）
G['操業意匠'] = ['test_oppad', 'test_opui', 'test_opdata', 'test_msteps', 'test_oplimit',
                 # §9.256: 式で作る自動値
                 'test_opformula',
                 'test_opmother', 'test_opunit', 'test_opauto', 'test_reclayout',
                 # §9.247 ①: 選ばせ方そのもの（トグル・メニュー・切替・角丸の踏襲）
                 'test_opwidget']
G['列'] = ['test_collayout', 'test_colformat', 'test_colrule', 'test_colsort', 'test_lcpanel',
           'test_colscache', 'test_colsripple', 'test_colsave', 'test_displayrule', 'test_colmenu',
           'test_colpreset', 'test_formula', 'test_reccols', 'test_rpblocks', 'test_rplayout',
           # §9.489: 元データの列にも「この列の作り方」の式（4画面）
           'test_colsrcfx',
           'test_rpmaster',
           'test_colio', 'test_multidrag', 'test_sortcustom', 'test_sortpipe',
           # §9.253: 見本のロットで帳票を見る・試し印刷
           'test_rbsample',
           # §9.254 (3): 帳票レイアウトマスタ（列レイアウトマスタの report: を触る）
           'test_rlmaster',
           # §9.274: 帳票ブロックの中身を「セル」で持つ（マトリクス・書式・見出し）
           'test_rbcells',
           # §9.285 ②③④: 引ける範囲（品質等級・母材・仕掛の生データ）と書式
           'test_rbcatalog',
           # §9.239 ④⑤: 揃えと列の一時的な色
           'test_coltint', 'test_gridchild',
           # §9.248 ③④: 表示列が消えない／表示中・非表示中の札
           'test_colkeep',
           # §9.259: 列の見せ方を「みんなと同じ／自分だけ」で選ぶ
           'test_colscope', 'test_colscopeui']
# モーダルの閉じ方(§9.221 ①)はどの画面にも掛かる横断の約束。
G['モーダル'] = ['test_modalkeep', 'test_mmunify', 'test_maint', 'test_master', 'test_opui', 'test_opchoice',
                 # §9.257 ②: 使用設備の設定（窓の作りは1箇所・選んでも動かない）
                 'test_eqsetup']
G['スケジュール'] = ['test_screport', 'test_doneflowui', 'test_stopkeepui', 'test_startwork', 'test_scsync', 'test_sccat',
                     'test_scbalance', 'test_scbatch', 'test_screorder', 'test_scdndhold', 'test_scperm',
                     'test_scperf', 'test_wkfast', 'test_scsplit', 'test_scprint', 'test_scdrop', 'test_scpick', 'test_sccontent', 'test_workable',
                    'test_scframe',
                     'test_wkbg', 'test_orphan', 'test_histdel', 'test_sclock',
                     'test_scwritespeed', 'test_split_layout', 'test_sccols',
                     'test_sctimecols', 'test_scinsert', 'test_audittrail',
                     # §9.246 ②: 表示列はモードで変わらない
                     'test_scmodecols',
                     'test_scstop', 'test_scwarm', 'test_scundecided',
                     # §9.389: 設備停止を入れる手順（内容→内訳→時間）と耳屑幅の列
                     'test_stopflow', 'test_stoppos', 'test_sctimesedit', 'test_scscrap', 'test_scsubtotal', 'test_sccolpanel', 'test_schistui',
                     'test_scwatchui', 'test_scwatch', 'test_sccomment',
                     'test_scowner', 'test_scrowstyle', 'test_scload', 'test_scbar', 'test_scsave',
                     # §9.366: さかのぼりの起点と2段の選び方
                     'test_schistory',
                     # §9.368: 外したロットは仕掛に無ければ一覧へ戻さない／ICASコピー
                     'test_wipgone', 'test_lotcopy',
                     # §9.372: 書込が失敗したら必ず理由を言う（黙って巻き戻さない）
                     'test_scfail',
                     # §9.438: 応答が届かなかった追加を、再送で二重に入れない
                     'test_plandup',
                     # §9.637: 使用設備の予定にほかの設備のロットを入れない
                     'test_lotequip',
                     # §9.642: バーコードで読んだロットを予定の先頭へ（無ければ仕掛から組み込む）
                     'test_lotscan',
                     # §9.638: 落とした位置に入る（固定した行の前・途中の行を先に流した予定）・さかのぼり「なし」
                     'test_scinsertpos','test_scscrollkeep',
                     # §9.373: 失敗を開発へ報告できる形で残す（コピー1手）
                     'test_feedback',
                     # §9.374: 掴んだまま表を送る／色と濃さの意味
                     'test_scdragscroll',
                     # §9.375: 元データ（仕掛）が変わったら予定へ取り込む
                     'test_srcsync',
                     'test_scsession', 'test_scwho',
                     # §9.588: 厳密モード（一番上からだけ開始）と足りない設備停止（黄色の帯・自動で入れる）
                     'test_strictmode', 'test_strictreorder', 'test_stoprules']
# 実績データリストと操業データ表（§9.241 ②③）。**一覧が紙の材料を渡す**ので、
# どちらを触っても両方回す。
# §9.248 ⑥: 見せる範囲を「実施した設備」で絞る（データ一覧・実績データ）
G['実績'] = ['test_actuals', 'test_acinput', 'test_aclayout', 'test_opsheet', 'test_eqscope', 'test_recordlayout']
# 刃組（§9.377）。**部材マスタ・ガイダンス・設備停止の連携**は1つの仕事なので、
# どれを触っても3本まとめて回す（計算はサーバー不要の1本、画面は1本）。
G['刃組'] = ['test_bladeset', 'test_bladeui', 'test_bladepick', 'test_holdpick', 'test_bladesets', 'test_ringboard', 'test_bladeboard', 'test_screenprint', 'test_stopeq', 'test_partboards']
G['マスタ'] = ['test_master', 'test_mmshell', 'test_mmpane', 'test_mmlist', 'test_mmset', 'test_mmboard', 'test_mmunify', 'test_equipgroupui', 'test_maint', 'test_stopcat', 'test_stopeq', 'test_eqkind',
               # §9.389: 設備停止の内訳（サブカテゴリ）と時間の選択肢
               'test_stopsub', 'test_stopsubui',
               'test_shift', 'test_dbequip', 'test_crudroutes', 'test_setpage', 'test_eqstd',
               'test_workdate', 'test_reccopyui', 'test_roll', 'test_rollio',
               # §9.241 ①: 束ねた見出しの開閉／④: ロールの読み込み経路
               'test_mmfold', 'test_rollload',
               # §9.251: ロールの全削除・完全入替
               'test_rollwipe',
               # §9.331: タブを切り替えたとき、前のタブの応答が今の画面を上書きしない
               'test_mmswitch',
               # §9.250 ①②③⑥⑦: 一覧の折りたたみ・移行済みの削除・並べ替え/列幅
               'test_mmtable',
               # §9.253: 帳票ブロックマスタから見本のロットで帳票を見る
               'test_rbsample',
               # §9.274: セルの組み立て盤・説明の量・紙からマスタへの配線
               'test_rbcells',
               # §9.285 ②③④: 既定の中身を写す・書式・候補に無い道の印
               'test_rbcatalog',
               # §9.302: 設備の有効・無効を機能別に（測定・作業予定・帳票）
               'test_eqfeature',
               # §9.392: 設備ごとに使う入力内容
               'test_measitems',
               # §9.542: 設備の使い分けの表と効き先の図
               'test_equse',
               # §9.588: 設備停止の挿入条件の盤（設備停止マスタの下の全幅の節）
               'test_stoprulemaster']
G['測定'] = ['test_course', 'test_demoisolate', 'test_tolscale', 'test_lateraljudge', 'test_entermove', 'test_qualitynote', 'test_dimboth', 'test_defect', 'test_share', 'test_recshareui', 'test_recvisible', 'test_reccopyui', 'test_recresend', 'test_flows',
             # §9.392: 設備ごとに使う入力内容（選択肢とチップから伏せる）
             'test_measitems',
             # §9.286 ⑥: 未入力・未選択の配色と、増やした色
             'test_opblanktint',
             'test_master', 'test_waiting', 'test_mcore', 'test_msteps',
             # §9.242 ③: バリの2段（1回目の受付・2回目の計算式）
             # §9.242 ⑤⑥: 公差／基準の言い分けと、確認カードの強調・NGの記録
             # §9.242 ④: ③「記録した値」は操業データ項目マスタが決める
             # §9.319: 公差外・基準外があっても測定を完了できる
             # §9.320-C: 測定器で桁が変わる（マイクロメータ／ノギス／コンベックス）
             # §9.320-D: フラットネスの全〇
             # §9.320-G: レールの2つのボタンを消し、DBへは裏で書く
             'test_burr', 'test_ngcard', 'test_ngdone', 'test_devdigits',
             'test_recvalues', 'test_reclayout',
             # §9.637: 設計値（丈数・条数・元幅）の訂正
             'test_designfix',
             # §9.317: 参照データ（品質など）が読めなくても測定は始められる
             'test_ctxfail']
G['見た目'] = ['test_theme', 'test_scale', 'test_fit', 'test_typescale', 'test_density', 'test_smalltext',
               'test_uiux', 'test_headbar', 'test_uisize', 'test_bootui',
               'test_gridhead']
G['起動'] = ['test_boot', 'test_bootui', 'test_splashorder', 'test_planstrip', 'test_bootflash', 'test_assetcache',
             # §9.318・§9.496: ほかのプログラムが読むファイルの置き場の判定
             'test_faststart', 'test_browserdir',
             # §9.410: デスクトップの起動ショートカットとアイコン（入口を作る側）
             'test_shortcut',
             # §9.544: デスクトップ版の窓口（標準入出力・ポートなし）。起動の背景処理を共有する
             'test_sidecar']
G['接続'] = ['test_mastershare', 'test_storage', 'test_storageui', 'test_recshare', 'test_dbopen', 'test_datasource', 'test_tablequery',
             'test_atomicio', 'test_localwork', 'test_dscap',
             'test_qjoin', 'test_qjoinui',
             # §9.258: 測定データは設備ごとに1ファイル（置き場の解決）
             'test_recsplit',
             # §9.317: 読み取り専用のデータソースは写しから読む（cfg()を通す）
             'test_srcread']
G['権限'] = ['test_modeguard', 'test_fieldreorder', 'test_strictreorder', 'test_noaccess', 'test_scperm', 'test_recperm', 'test_pcname',
             # §9.272: 権限区分（開発者/メンテナンス者/一般ユーザー）と接続の管理
             'test_presence', 'test_presenceui',
             # §9.322: 設備作業者とマスタ編集の段（上限・自分の行・書込ガード）。
             # **サーバーと画面の両方**——片方だけでは、サーバーが正しく
             # 答えていても画面が引かない状態を素通りさせる。
             'test_roleperm', 'test_roleui']
# §9.614: 一覧の絞り込み（保存したフィルタ・列の値の一覧・条件の札）。ゼロから作り直した
G['フィルタ'] = ['test_filtersaved', 'test_filtersavedui', 'test_filter', 'test_filterio', 'test_filteruser',
                 'test_filteractive', 'test_filterkeep', 'test_filterlock', 'test_listbar']
# §9.316: 起動の状況をアプリから取れる（`/api/boot-report`＋ログ・診断の帯）。
# 置き場は`paths`が解決した実物を出すので、起動まわりを触ったら一緒に回す。
G['ログ'] = ['test_logs', 'test_logview', 'test_logclean', 'test_error', 'test_bootreport', 'test_saveio']
# §9.286 ⑦: 更新履歴の書き方（印は `**`／バッククォート）と窓の作り。
# 説明文の印を解くのは `WL.markup()` の1箇所なので、マスタの説明文を
# 出す画面（test_hintlint / test_maint）も一緒に回す。
G['更新履歴'] = ['test_changelog', 'test_changelogui', 'test_hintlint']
# §9.273: 遅い書き込みに「保存しています…」を出す（api()と保存の帯）
G['保存の帯'] = ['test_savechip']

ALL = '*'  # 「全部回す」を表す印


def g(*names):
    """束ねた呼び名とテスト名を混ぜて並べる。"""
    out = []
    for n in names:
        out.extend(G[n] if n in G else [n])
    return out


# ---- 対応表 ------------------------------------------------------------
# 上から順に見て、**当たったものすべて**を足す(最初の1つで止めない)。
# 左は `fnmatch` ではなく単純な前方一致/完全一致で、`/` 終わりはフォルダ。
# 迷ったら広い方へ倒すこと——余計に回しても遅いだけだが、足りなければ
# 見落とす。
RULES = [
    # --- 全部に効くもの ---------------------------------------------
    ('templates/', [ALL]),
    # base.js は全画面が読む土台(WL名前空間・起動・ハートビート・キャッシュ)。
    ('static/js/core/base.js', [ALL]),
    # index.html は全画面のマークアップと起動ローダーを1枚で持っている。
    ('templates/index.html', [ALL]),
    # app.py はアプリの組み立て(Blueprint登録・キャッシュ方針・書込ガード)。
    # 直接実行する4本は`program/`（§9.404）。
    ('program/app.py', [ALL]),
    ('backend/config.py', [ALL]),

    # --- 画面(JS) ----------------------------------------------------
    ('static/js/list/list-view.js', g('一覧', '列', 'フィルタ', 'test_fit', 'test_uiux', '更新履歴')),
    ('static/js/list/list-columns.js', g('列', 'test_sccontent',
                                    'test_sccols', 'test_cols', 'test_lcpanel')),
    ('static/js/list/list-rules.js', g('列')),
    # §9.256 式で作る自動値も同じ評価器を使う（片方だけ直した状態を作らない）
    ('static/js/list/list-formula.js', g('test_saferegex', 'test_formula', 'test_colpreset', 'test_lcpanel',
                                    'test_opformula', 'test_formulaparity')),
    # §9.591: 一覧の道具（スライサー・色付け・拡大・Excel に出力・表示の設定）
    ('static/js/list/list-slicer.js', g('一覧', 'test_filtersavedui')),
    ('static/js/list/list-marks.js', g('一覧', 'test_filtersavedui')),
    ('static/js/list/list-tools.js', g('一覧', 'test_filtersavedui')),
    ('static/js/list/filters.js', g('モーダル', 'フィルタ', 'test_filterbarui',
                               'test_listcache', 'test_allrows', 'test_nav')),
    # §9.302: 設備の使える機能で予定の設備の候補を絞る
    # §9.502: 段「履歴」の画面
    ('static/js/schedule/schedule-history.js', g('test_schistui', 'test_scale', 'test_theme')),
    ('static/js/schedule/schedule-view.js', g('スケジュール', 'モーダル', 'test_listmodal',
                                     'test_eqfeature', 'test_planstrip')),
    # §9.580: 初期画面の「作業予定」の帯（予定の要約と始め方は schedule-view.js の口）
    ('static/js/schedule/plan-strip.js', g('test_planstrip', 'test_bootui', 'test_scale')),
    # §9.588: 足りない設備停止の判定（純粋な関数）と、厳密モードの開始の関門
    ('static/js/schedule/stop-rules.js', g('test_stoprules')),
    ('static/js/schedule/strict-start.js', g('test_strictmode', 'test_startwork', 'test_planstrip', 'test_flows')),
    # §9.588: 判定表のセルの書き方と判定（刃組と設備停止の挿入条件が共有）
    ('static/js/core/rule-cells.js', g('刃組', 'test_stoprules', 'test_stoprulemaster')),
    ('static/js/core/formula-builder.js', g('test_stoprules', 'test_stoprulemaster')),  # §9.590: 式を組み立てる部品
    # §9.588: 設備停止マスタの挿入条件の盤
    ('static/js/master/master-stoprule.js', g('test_stoprulemaster', 'test_stopsubui', 'test_holdpick')),
    ('static/js/schedule/schedule-print.js', g('モーダル', 'test_scprint')),
    # §9.514: 実際の時刻を手で入れる小窓（予定の画面と段「履歴」が呼ぶ）
    ('static/js/schedule/schedule-times.js', g('test_sctimes', 'test_sctimesedit', 'test_schistui')),
    # 実績データリストは列の設定パネル・帳票・アクセスモードへつながる。
    ('static/js/report/actuals-view.js', g('実績', 'モーダル', '列', 'test_recperm', 'test_nav')),
    ('static/js/report/opsheet-print.js', g('実績', 'モーダル', '列')),
    ('static/js/report/record-layout.js', g('実績', '列')),
    ('static/js/report/report-tree.js', g('test_rptree', 'test_rpfresh', 'test_screport')),
    ('static/js/schedule/lot-scan.js', g('test_lotscan')),
    ('static/js/measure/lot-split.js', g('異常位置', 'test_orphan', 'test_sub')),
    ('static/js/measure/design-fix.js', g('test_designfix', 'test_splitlive', 'test_msteps')),
    ('static/js/master/master-maint.js', g('マスタ', 'モーダル', '操業意匠', 'test_rawmaster',
                                    'test_headbar', 'test_datasource',
                                     'test_qjoinui', 'test_dscap', 'test_blockbuild', 'test_rbmodal',
                                     # §9.254 (3): 帳票レイアウトマスタ（親子の行き来）
                                     'test_rlmaster',
                                     # §9.286 (7): 説明文の印は WL.markup() の1箇所
                                     '更新履歴')),
    # §9.324 R3: マスタ管理の分割ファイル（盤と同じ網で見る）
    ('static/js/master/master-defs.js', g('マスタ', 'モーダル', '操業意匠', 'test_rawmaster',
                                    'test_headbar', 'test_datasource',
                                     'test_qjoinui', 'test_dscap', 'test_blockbuild', 'test_rbmodal',
                                     # §9.254 (3): 帳票レイアウトマスタ（親子の行き来）
                                     'test_rlmaster',
                                     # §9.286 (7): 説明文の印は WL.markup() の1箇所
                                     '更新履歴')),
    # §9.324 R3: マスタ管理の分割ファイル（盤と同じ網で見る）
    ('static/js/master/master-report.js', g('マスタ', 'モーダル', '操業意匠', 'test_rawmaster',
                                    'test_headbar', 'test_datasource',
                                     'test_qjoinui', 'test_dscap', 'test_blockbuild', 'test_rbmodal',
                                     # §9.254 (3): 帳票レイアウトマスタ（親子の行き来）
                                     'test_rlmaster',
                                     # §9.286 (7): 説明文の印は WL.markup() の1箇所
                                     '更新履歴')),
    # §9.324 R3: マスタ管理の分割ファイル（盤と同じ網で見る）
    ('static/js/master/master-data.js', g('マスタ', 'モーダル', '操業意匠', 'test_rawmaster',
                                    'test_headbar', 'test_datasource',
                                     'test_qjoinui', 'test_dscap', 'test_blockbuild', 'test_rbmodal',
                                     # §9.254 (3): 帳票レイアウトマスタ（親子の行き来）
                                     'test_rlmaster',
                                     # §9.286 (7): 説明文の印は WL.markup() の1箇所
                                     '更新履歴')),
    # §9.324 R3: マスタ管理の分割ファイル（盤と同じ網で見る）
    ('static/js/master/master-opdata.js', g('マスタ', 'モーダル', '操業意匠', 'test_rawmaster',
                                    'test_headbar', 'test_datasource',
                                     'test_qjoinui', 'test_dscap', 'test_blockbuild', 'test_rbmodal',
                                     # §9.254 (3): 帳票レイアウトマスタ（親子の行き来）
                                     'test_rlmaster',
                                     # §9.286 (7): 説明文の印は WL.markup() の1箇所
                                     '更新履歴')),
    # §9.537: ロールマスタの表の計算の列（1周の長さ・見分けにくい相手）。
    ('static/js/master/master-roll.js', g('test_roll', 'test_rollio', 'test_rollwipe')),
    # §9.538: アクセス権限マスタの見張りのタブと行の「できること」。
    ('static/js/master/master-access.js', g('test_roleui', 'test_roleperm')),
    ('static/js/master/master-loadfactor.js', g('test_lfui', 'test_mmboard')),
    ('static/js/master/master-equse.js', g('test_equse', 'test_eqfeature', 'test_measitems')),
    ('static/js/schedule/calendar-view.js', g('test_uisize', 'test_histdel', 'test_headbar')),
    # 帳票の塊の組み換え(§9.169)は列レイアウトマスタに載るので列の網も回す。
    ('static/js/report/report-dashboard.js', g('モーダル', 'test_screport', 'test_headbar', 'test_uisize',
                                        'test_rpblocks', 'test_rplayout', 'test_rpmaster',
                                        # §9.312: 触ったら裏で保存（往復中に触ったぶんを捨てない）
                                        'test_rpsave',
                                        # §9.313: 紙の余白は横と縦の別の軸
                                        'test_rppack',
                                        # §9.319-C: 異常位置判定とピッチ判定を分ける
                                        # §9.320-E/F: 半自動の塊のカスタム・ピッチ判定の狭幅
                                        'test_rpdefect', 'test_rptext',
                                        # §9.302: 設備の候補（ロットの無い設備だけ絞る）
                                        'test_eqfeature',
                                        # §9.254 (3): 帳票レイアウトマスタの口（WL.reportLayout）
                                        'test_rlmaster',
                                        # §9.242 ⑦⑧: 刷るときの紙の箱・品質情報の枠
                                        'test_rpprint',
                                        # §9.622: 環境の設定（表示サイズ・字の大きさ・倍率）で紙が変わらない
                                        'test_rppaper',
                                        # §9.623: 帳票は同じ記録IDの新しい版（手元・共有）で描く
                                        'test_rpfresh',
                                        # §9.642: 帳票の左の一覧を日付・直・ロットの木にする
                                        'test_rptree',
                                        # §9.624: 描いたあとに字の幅が変わっても紙を測り直す
                                        'test_rprefit',
                                        # §9.625: 紙の字の幅は字の描き方の設定（ヒンティング）で変わらない
                                        'test_rpmetric',
                                        # §9.626: 一括印刷も測った紙を刷る（印刷用の器を隠したまま測らない）
                                        'test_rpbulk',
                                        # §9.253: 見本のロットで帳票を見る
                                        'test_rbsample',
                                        'test_collayout', 'test_actuals')),
    ('static/js/list/quality-analysis.js', g('test_uiux', 'test_headbar', 'test_fit', 'test_theme', 'test_flows', 'test_screenprint')),
    ('static/js/measure/defect-locator.js', g('モーダル', '異常位置')),
    # ロールマスタ（§9.239 ⑥）。マスタの4本セットと判定の両方に効く。
    # 刃組（§9.377）。部材マスタ・ガイダンス・設備停止の連携。
    ('desktop/core/src/bladeset_read.rs', g('刃組', 'test_crudroutes', 'test_rustplan')),
    ('tests/lib/bladeset_oracle.py', g('刃組')),
    # 設備停止の内訳・時間（§9.389）。設備停止マスタの隣なので「スケジュール」も回す。
    # §9.400: 停止内容の複製（`/duplicate`）もここ。画面は設備停止の一覧から呼ぶ。
    # 一覧の見せ方とフィルタを読む GET 8本（§9.780）
    ('desktop/core/src/list_read.rs', g('フィルタ', 'test_listread', 'test_colscopeui', 'test_colsave', 'test_colrule', 'test_colpreset', 'test_rustplan')),
    ('tests/lib/list_read_oracle.py', ['test_listread', 'test_colscope', 'test_displayrule', 'test_columnprefs', 'test_columnlayout', 'test_filterpreset', 'test_listprefs']),
    ('tests/test_listread.py', ['test_listread']),
    # 設備停止・行表示・勤務体系・稼働カレンダーを読む GET 7本（§9.781）
    ('desktop/core/src/stop_read.rs', g('マスタ', 'スケジュール', 'test_crudroutes', 'test_scstop', 'test_stopmaster', 'test_stopmin', 'test_rowstyle', 'test_cfgmaster', 'test_rustplan')),
    ('tests/lib/stop_read_oracle.py', ['test_stopsub', 'test_bladeset', 'test_stopmaster']),
    ('tests/lib/stop_rule_oracle.py', ['test_stoprule', 'test_stopmaster']),
    ('static/js/bladeset/blade-core.js', g('刃組')),
    ('static/js/bladeset/blade-pick.js', g('刃組', 'マスタ')),
    ('static/js/bladeset/hold-pick.js', g('刃組', 'マスタ')),
    ('static/js/bladeset/blade-board.js', g('刃組', 'マスタ')),
    ('static/js/bladeset/board-kit.js', g('刃組', 'マスタ')),
    ('static/js/bladeset/rule-table.js', g('刃組', 'マスタ', 'test_stoprulemaster')),
    ('static/js/bladeset/ring-board.js', g('刃組', 'マスタ')),
    ('static/js/bladeset/stock-board.js', g('刃組', 'マスタ')),
    ('static/js/bladeset/spacer-outlook.js', g('刃組', 'マスタ')),
    ('static/js/bladeset/standard-board.js', g('刃組', 'マスタ')),
    ('static/js/bladeset/standard-figs.js', g('刃組', 'マスタ')),
    ('static/js/bladeset/blade-3d.js', g('刃組')),
    ('static/js/bladeset/blade-view.js', g('刃組', 'test_scale', 'test_theme')),
    ('static/css/72-bladeset.css', g('刃組', 'test_scale', 'test_theme')),
    # Excelの読み書き（§9.240）。ロールマスタの入出力が唯一の使い手。
    ('static/js/core/log-view.js', g('ログ')+['test_feedback']),
    # §9.373: 失敗を開発へ報告できる形で残す（土台なので、知らせを出す画面も見る）
    ('static/js/core/feedback.js', ['test_feedback', 'test_scfail', 'test_uiux']),
    ('static/js/core/pop-menu.js', g('一覧', 'モーダル', 'スケジュール',
                                  'test_recdel', 'test_popmenu')),
    ('static/js/core/access-mode.js', g('権限', 'test_nav')),
    ('static/js/core/wl-window.js', g('test_lcpanel', 'test_listmodal', 'test_split_layout',
                                 'test_scsplit')),
    ('static/js/measure/measure-progress.js', g('test_waiting', 'test_mcore',
                                        'test_msteps')),
    ('static/js/measure/measure-steps.js', g('測定', '見た目')),   # 段の枠は測定画面全体に効く
    # データ一覧の表示列(§9.162)も持つので、列の網も回す。
    # 端末の控え（§9.545）。画面の側（設定を当てる・記録を運ぶ）とサーバーの側。
    ('static/js/core/terminal-sync.js', g('test_terminal', 'test_terminalstore', 'test_share', 'test_flows')),
    ('tests/fixtures/parity/terminal_write.json', ['test_parity', 'test_terminalstore']),
    ('tests/reset_terminal.py', ['test_terminalstore', 'test_terminal']),
    ('static/js/measure/records-store.js', g('モーダル', 'test_share', 'test_flows', 'test_master', 'test_terminal',
                                     'test_recperm', 'test_reccols', 'test_lcpanel',
                                     # §9.302: 使用設備の候補を「測定」で絞る
                                     'test_eqfeature',
                                     # §9.392: 設備ごとに使う入力内容
                                     'test_measitems',
                                     'test_audittrail', 'test_recdel',
                                     # §9.317: 参照データが読めなくても測定は始められる
                                     'test_ctxfail',
                                     # §9.248 ⑥: 見せる範囲を設備で絞る
                                     'test_eqscope',
                                     # §9.257 ②: 使用設備の設定モーダル（作りはここ1箇所）
                                     'test_eqsetup',
                                     # §9.485・§9.521: ③ロット問い合わせのログイン（LotData-Link の有無・入れ方）
                                     'test_lotdsplink')),
    # 測定画面は test_scale(寸法の網)の巡回にも入っている(§9.127)ので見た目も回す。
    # §9.334で `measurement-*` は `measure-*` へそろえ、`measure/` へ移した。
    # 上で名指ししていない残り（view / input / tolerance / worklog）をここが受ける。
    ('static/js/measure/measure-', g('測定', '見た目', 'モーダル')),

    # --- 見た目(CSS) -------------------------------------------------
    # CSSは1枚に閉じない(トークンは:rootで共有し、@layerで順序が決まる)。
    # だから個別に割らず、寸法・溢れを見る網をまとめて回す。
    # モーダルの弾み・×の案内(§9.221 ①)はここが持つ。
    ('static/css/20-shell.css', g('見た目', '一覧', 'モーダル', 'test_gridhead', 'test_lcpanel')),
    ('static/css/30-measure.css', g('見た目', '一覧', '測定', '操業意匠', 'test_gridhead')),
    ('static/css/95-boot.css', g('見た目', '起動')),
    ('static/css/70-schedule.css', g('見た目', 'test_sccols', 'test_split_layout',
                                      'test_scbalance', 'test_scprint')),
    ('static/css/35-split.css', g('見た目', '異常位置', 'test_split_layout')),
    # §9.614: 一覧の帯と絞り込みの面（`.flt-*`・見出しの ▼）
    ('static/css/45-tolerance.css', g('見た目', '一覧', 'フィルタ')),
    ('static/css/40-records.css', g('見た目', 'test_recperm', 'test_reccols', 'test_recdel',
                                     'test_eqscope')),
    ('static/css/50-master.css', g('見た目', 'マスタ', '操業意匠', 'test_rbmodal',
                                   'test_dscap', 'test_qjoinui',
                                    'test_blockbuild', 'test_rbcells', 'test_rbcatalog')),
    ('static/css/60-report.css', g('見た目', 'test_screport', 'test_rpblocks', 'test_rplayout',
                                   'test_rpprint',
                                   # §9.319-C: 判定の文字を本文並みに・図を最大化
                                   'test_rpdefect',
                                   # §9.320-D/F: 表の文字を本文並みに・ピッチ判定の狭幅
                                   'test_rptext',
                                   # §9.313: 余白の横・縦は別の変数（掛け算）
                                   'test_rppack',
                                   # §9.274: 見出しのマス・ラベル無しのマス・紙への入口
                                   'test_rbcells')),
    ('static/css/62-actuals.css', g('見た目', '実績')),
    ('desktop/core/src/report_block_read.rs', g('test_rpmaster', 'test_rpblocks', 'test_rbmodal',
                                                    'test_rplayout', 'test_crudroutes',
                                                    # §9.320-E: 半自動の塊にも既定セルを持たせる
                                                    'test_rptext',
                                                    'test_blockbuild', 'test_opdata',
                                                    # §9.253: 見本のロット1件
                                                    'test_rbsample',
                                                    # §9.274: セルの読み書き（画面と同じ約束）
                                                    'test_rbcells',
                                                    # §9.285 ②④: 候補・既定の中身・生の列
                                                    'test_rbcatalog')),
    # §9.274: サーバーと画面が同じ例を通る（片方だけ直さないための突き合わせ）
    ('tests/fixtures/report_cells.json', g('test_rbcells')),
    ('static/css/88-logs.css', g('見た目', 'test_logview', 'test_logclean')),

    # --- サーバー(ルート) --------------------------------------------
    # §9.628 ダッシュボード: 集計（パネルの答え）・計算列（画面の式と同じ答え）・画面
    ('backend/dashboard/', g('test_formulaparity', 'test_parity')),
    ('backend/safe_regex.py', g('test_saferegex', 'test_displayrule', 'test_formulaparity')),
    ('tests/test_saferegex.py', g('test_saferegex')),
    # §9.628: ダッシュボードの画面（LotScope の移植）。前の画面を読んでいた網（自設備・稼働状況・見出し・待ち）も一緒に回す
    ('static/js/dash/', g('見た目', 'test_dashboard', 'test_dashsrc', 'test_homenav', 'test_dbequip', 'test_uiux', 'test_uisize', 'test_headbar', 'test_flows',
                          'test_waiting', 'test_nav', 'test_loadorder', 'test_eslint', 'test_tscheck', 'test_funclen')),
    ('static/css/63-dashboard.css', g('見た目', 'test_dashboard', 'test_csslint')),
    ('backend/filter_sql.py', g('一覧', 'test_filtersaved', 'test_listtools')),
    ('backend/datetext.py', g('test_formulaparity', 'test_parity')),
    ('tests/lib/formula_parity.js', g('test_formulaparity')),
    # §9.333で段（`equipment.py`/`operation.py`…）へ分けた。**末尾の`/`で丸ごと**
    # 見る——段ごとに書き分けると、段を1つ足したときだけ当たらずに全件へ倒れる。
    ('backend/routes/masters/', g('マスタ', '列', 'test_modeguard', 'test_apiguard',
                                  'test_mastershare', 'test_body', 'test_stoprule')),
    ('backend/routes/common.py', g('マスタ', 'test_modeguard', 'test_crudroutes', 'test_error')),
    # §9.324 R1: 表の列定義（CREATE・足す・読む・書く）の器。3つのRepoが乗る。
    ('backend/repositories/table_def.py', g('マスタ', '操業データ', '異常位置', 'test_rpmaster',
                                              'test_rpblocks', 'test_rbmodal', 'test_rollio')),
    ('backend/lot_equipment.py', g('test_lotequip', 'test_plandup', 'test_scbar')),
    # §9.588: 設備停止の挿入条件（判定表の保存・見送り）と、判定表の共通の部品
    ('backend/rule_cells.py', g('test_stoprule', 'test_bladeset', 'test_holdpick', 'test_bladepick')),
    # §9.612: ロットの見分け方（開始の口は Rust・§9.792）
    ('backend/routes/schedule_start.py', g('test_lotident', 'test_filterbarui', 'test_modeguard', 'test_routesplit')),
    ('backend/routes/measurement.py', g('測定', 'test_modeguard', 'test_reccopyui',
                                        # §9.317: 参照データが読めなくても測定は始められる
                                        'test_recsplit', 'test_srcread', 'test_ctxfail')),
    # §9.785: 品質データ分析・接続の診断・結合の下調べ（Rust）
    ('desktop/core/src/quality_analysis.rs', ['test_parity', 'test_rustplan', 'test_tablequery', 'test_uiux']),
    ('desktop/core/src/join_master.rs', ['test_parity', 'test_rustplan', 'test_qjoin', 'test_qjoinui', 'test_finishjoin']),   # クエリ結合の一覧と下見（§9.786）
    ('desktop/core/src/source_read.rs', ['test_parity', 'test_rustplan', 'test_tablequery', 'test_qjoin', 'test_finishjoin', 'test_logview']),
    ('backend/routes/logs.py', g('ログ', 'test_modeguard') + ['test_parity']),
    ('desktop/core/src/logs.rs', ['test_parity', 'test_rustplan', 'test_logs', 'test_logview']),
    ('desktop/core/src/query.rs', ['test_rustplan']),
    ('backend/routes/path_config.py', g('test_setpage', 'test_datasource', 'test_dbopen',
                                        'test_crudroutes', 'test_modeguard', 'test_dscap',
                                        # §9.267: 置き場を1枚で見せて、その場で直す
                                        'test_storage', 'test_storageui')),
    # §9.267: 置き場の判定は1箇所（storage_layout）。`config/local.json`の
    # 書き換えもここが持つので、起動時の解決を見る網も一緒に回す。
    ('backend/storage_layout.py', g('test_storage', 'test_storageui', 'test_setpage',
                                    'test_reccopyui', 'test_localwork', 'test_mastershare',
                                    # §9.445: 「表示」の節（起動アイコン）
                                    'test_uisize', 'test_setpage')),
    ('backend/routes/rne.py', g('test_datasource', 'test_setpage', 'test_modeguard')),
    ('templates/bundle.list', ['test_csslint', 'test_loadorder', 'test_globallint', 'test_terminalstore']),
    ('backend/bundle.py', ['test_csslint', 'test_loadorder', 'test_globallint']),
    ('desktop/core/src/bundle.rs', ['test_rustplan']),
    ('desktop/core/src/env.rs', ['test_rustplan']),
    ('backend/routes/core.py', g('起動', 'test_error', 'test_nav')),

    # --- サーバー(その他) --------------------------------------------
    ('backend/access_mode.py', g('権限', '保存の帯', 'test_nav', 'test_crudroutes', 'test_colscope',
                                 'test_mastershare')),
    ('backend/db_access.py', g('接続', '一覧', 'test_setpage', 'test_boxactual', 'test_parity')),
    # データソースの「できること」の判定(§9.163)。列名の別名解決も
    # ここが持つので、品質結合(/api/table)の網も回す。
    # 完了突合の定義と行の読み方だけ（結合の計算は Rust・§9.786）。
    ('backend/query_join.py', ['test_finishjoin', 'test_actualmatch', 'test_boxactual', 'test_parity']),
    ('backend/source_capability.py', g('test_dscap', 'test_datasource', 'test_dsnav', 'test_boxactual',
                                       'test_tablequery', 'test_uiux',
                                       # §9.285 ④: 仕掛の生の列を帳票の候補へ
                                       'test_rbcatalog')),
    ('desktop/core/src/mirror_service.rs', g('test_dbopen', 'test_listcache', 'test_boxactual',
                                             'test_atomicio', 'test_srcread', 'test_rustplan')),
    # 不要ファイルの掃除（§9.249・§9.789）。消す道具なので、触ったら実物の置き場で確かめる網まで回す。
    ('desktop/core/src/records_read.rs', ['test_recshare', 'test_parity', 'test_rustplan', 'test_recstore', 'test_reccopyui', 'test_recresend', 'test_recshareui',
                                          'test_rptree', 'test_share', 'test_storageui', 'test_lfui']),
    ('desktop/core/src/cleanup.rs', ['test_cleanup', 'test_parity', 'test_rustplan', 'test_modeguard', 'test_mmset']),
    ('tests/fixtures/parity/cleanup.json', ['test_parity']),
    # 専用タブを持たないマスタの編集(§9.249 (2))。対応表がタブのキーを指すので、
    # マスタ管理の画面(master-maint.js)を触ったときも回す。
    ('desktop/core/src/master_tables.rs', g('test_rawmaster', 'test_modeguard', 'test_eqstd', 'test_mmlist',
                                            'test_crudroutes', 'test_maint', 'test_mmtable')),
    # 置き換えの粘り(§9.108)は写し・共有JSON・RNE公開の全部が通る土台。
    ('backend/atomic_io.py', g('test_atomicio', 'test_sclock',
                               'test_scsync', 'test_datasource')),
    # 権限区分・マスタ編集の判定もここが持つ（§9.272/§9.322）ので「権限」ごと。
    ('backend/repositories/master_repo.py', g('マスタ', '列', '権限', 'test_workable', 'test_oplimit', 'test_strictstart', 'test_boxactual', 'test_filtersaved')),
    ('desktop/core/src/operation_read.rs', g('操業データ', 'test_parity', 'test_rustplan', '操業意匠', 'test_msteps', 'test_mcore', 'test_seedrevise', 'test_opchoicewrite', 'test_opitemwrite', 'test_opitemlayout', 'test_opitemensure')),
    # 操業データの入力欄（§9.215）。測定画面①の中身なので測定一式へ。
    ('static/js/measure/measure-opdata.js', g('操業データ', '測定', '見た目', 'モーダル', '操業意匠')),
    # §9.325: 読む側は写しに書かない（1秒未満のサーバー側の網）
    ('backend/repositories/schedule_repo.py', g('スケジュール', 'test_scwriteback', 'test_stopeq', 'test_stopsub', 'test_workdate', 'test_scsnapread', 'test_donestops', 'test_doneflow', 'test_rowstyle', 'test_stopmin', 'test_stopmaster', 'test_cfgmaster')),
    ('backend/schedule_calc.py', g('スケジュール', 'test_scwriteback', 'test_eqstd', 'test_workdate',
                                   'test_actualmatch', 'test_finishjoin', 'test_strictstart', 'test_boxactual', 'test_donestops', 'test_doneflow',
                                   'test_lotident')),
    # ロットの見分け方（§9.612）。予定の行の鍵・一覧の行の鍵・測定の記録を時刻で配る。
    ('backend/lot_identity.py', g('test_lotident', 'test_filterbarui', 'test_doneflow', 'test_actualmatch')),
    # 仕掛から消えたロットの突合（§9.364・§9.365）。
    ('backend/actual_match.py', g('test_actualmatch', 'test_finishjoin',
                                  'test_datasource', 'test_dscap', 'test_boxactual', 'test_lotequip')),
    ('backend/sort_order.py', g('列', 'test_tablequery')),
    # 予定を書く口と書込役（§9.792）。書く口には画面の網がぜんぶ乗る。
    ('desktop/core/src/plan_change.rs', g('スケジュール', 'test_planwrite', 'test_scowner', 'test_modeguard', 'test_lotequip')),
    ('desktop/core/src/plan_spec.rs', g('test_planwrite', 'test_plandup', 'test_stopflow', 'test_scframe', 'test_sccomment')),
    ('desktop/core/src/schedule_owner.rs', g('test_scowner', 'test_appquit', 'test_scbar')),
    ('desktop/core/src/owner_wire.rs', g('test_scowner')),
    ('tests/fixtures/sort_cases.json', g('test_sortpipe', 'test_sortcustom')),
    ('backend/schedule_sync.py', g('test_scwriteback', 'test_sclock', 'test_scsync', 'test_scwritespeed',
                                   'test_screorder', 'test_scdndhold', 'test_atomicio', 'test_scsession',
                                   'test_scwho', 'test_scowner')),
    ('backend/load_factor.py', g('test_scbalance', 'test_sccat', 'test_screport', 'test_eqstd', 'test_lfui')),
    ('desktop/core/src/records_export.rs', g('test_share', 'test_flows', 'test_reccopyui',
                                             'test_recsplit', 'test_recstore')),
    ('backend/logging_setup.py', g('ログ')),
    ('backend/boot_status.py', g('起動')),
    # デスクトップの起動ショートカットとアイコン（§9.410）。設定の画面は
    # 共通設定の「この端末」の章なので、そちらの網も一緒に回す。
    # 盤はヘッダーの「表示」の節（§9.445）。共通設定は「状態と行き先」だけなので、
    # あちらの網（test_setpage）と「表示」の網（test_uisize）の両方を回す。
    ('backend/desktop_shortcut.py', g('test_shortcut', 'test_setpage', 'test_uisize')),
    ('backend/app_icon.py', g('test_shortcut')),
    ('backend/app_update.py', g('test_appupdate', 'test_appupdateui', 'test_releaseui', 'test_setpage')),
    ('static/js/master/master-update.js', g('test_appupdate', 'test_appupdateui', 'test_releaseui', 'test_setpage')),
    # 終わる前の片付けと終了ボタン（§9.301 ②）も watchdog が持つ。
    ('backend/watchdog.py', g('test_boot', 'test_presence',
                              'test_appquit', 'test_scowner', 'test_sidecar')),
    # 在席（§9.272）。権限区分の判定は master_repo 側にあるので「権限」ごと。
    ('backend/presence.py', g('権限')),
    ('backend/errors.py', g('test_error')),
    ('backend/paths.py', g('test_setpage', 'test_dbopen', 'test_datasource',
                           'test_localwork', '起動')),
    ('backend/paths.py', ['test_parity']),
    #   置き場の答えは Rust（desktop/core の paths）へ写した・試験表で見張る（§9.647）
    ('desktop/core/src/paths.rs', ['test_parity', 'test_rustplan']),
    ('desktop/core/src/mirror_copy.rs', ['test_parity', 'test_rustplan', 'test_atomicio']),
    ('desktop/core/src/atomic_io.rs', ['test_parity', 'test_rustplan', 'test_atomicio']),
    ('desktop/core/src/datasource.rs', ['test_parity', 'test_rustplan', 'test_datasource', 'test_dsrestart', 'test_dsnav']),
    ('desktop/core/src/master.rs', ['test_parity', 'test_rustplan']),
    ('backend/core_call.py', ['test_corecall', 'test_sidecar']),
    ('desktop/core/src/routes.rs', ['test_doors']),
    ('backend/paths.py', ['test_demomode']),
    ('backend/demo_seed.py', ['test_demomode']),
    ('tests/test_demomode.py', ['test_demomode']),
    ('static/js/core/demo-mode.js', ['test_demoui']),
    ('static/css/86-demo.css', ['test_demoui', 'test_csslint']),
    ('tests/test_demoui.js', ['test_demoui']),
    ('tests/test_doors.py', ['test_doors']),
    ('program/sidecar.py', ['test_corecall', 'test_sidecar']),
    ('desktop/src/sidecar.rs', ['test_corecall', 'test_sidecar']),
    ('desktop/core/src/mirror_state.rs', ['test_parity', 'test_rustplan']),
    ('desktop/core/src/mirror_targets.rs', ['test_parity', 'test_rustplan']),
    ('desktop/core/src/xlsx.rs', ['test_parity', 'test_rustplan', 'test_xlsxexport']),
    ('desktop/core/src/tables.rs', ['test_parity', 'test_rustplan', 'test_qjoin', 'test_qjoinui', 'test_colscache', 'test_colsripple']),
    ('desktop/core/src/lot_identity.rs', ['test_parity', 'test_rustplan', 'test_lotident']),   # ロットの見分け方の読む側（§9.656）
    ('desktop/core/src/tableview.rs', ['test_parity', 'test_rustplan', 'test_tablequery', 'test_listtoolsui', 'test_filterbarui', 'test_lotident']),   # 一覧の行を返す GET（§9.659）
    ('desktop/core/src/query_join.rs', ['test_parity', 'test_rustplan', 'test_qjoin', 'test_finishjoin']),   # クエリ結合の読む側（§9.658）
    ('desktop/core/src/display_rules.rs', ['test_parity', 'test_rustplan', 'test_displayrule', 'test_colrule']),   # 表示ルールの読む側（§9.657）
    ('desktop/core/src/sqlfn.rs', ['test_parity', 'test_rustplan', 'test_listtoolsui', 'test_filtersavedui']),   # SQL 関数の登録（§9.655）
    ('desktop/core/src/tabledata.rs', ['test_parity', 'test_rustplan', 'test_listtoolsui', 'test_filtersavedui']),   # スライサー（§9.655）
    ('backend/path_config.py', ['test_parity']),
    ('desktop/core/src/mirror.rs', ['test_parity', 'test_rustplan', 'test_listcache']),
    ('templates/boot.json', ['test_boot', 'test_bootui', 'test_rustplan']),
    ('desktop/core/src/index.rs', ['test_rustplan', 'test_terminalstore', 'test_boot']),
    ('desktop/core/src/presence_admin.rs', ['test_parity', 'test_rustplan', 'test_presence', 'test_presenceui']),
    ('tests/fixtures/parity/presence_admin.json', ['test_parity']),
    ('desktop/core/src/presence_calc.rs', ['test_parity', 'test_rustplan', 'test_presence', 'test_presenceui']),
    ('desktop/core/src/master_service.rs', ['test_parity', 'test_rustplan', 'test_mastershare']),
    ('backend/master_share.py', ['test_mastershare', 'test_storage', 'test_modeguard', 'test_parity']),
    ('desktop/core/src/master_cycle.rs', ['test_parity', 'test_rustplan', 'test_mastershare']),
    ('desktop/core/src/table_def.rs', ['test_parity', 'test_rustplan']),
    ('desktop/core/src/master_write.rs', ['test_parity', 'test_rustplan', 'test_mastershare']),
    ('desktop/core/src/roll.rs', ['test_rollio', 'test_roll', 'test_rollwipe', 'test_rollload', 'test_rustplan', 'test_modeguard']),
    ('desktop/core/src/xlsx_read.rs', ['test_rollio', 'test_xlsxexport']),
    ('desktop/core/src/master_http.rs', ['test_rollio', 'test_choicelink', 'test_rustplan', 'test_modeguard']),
    ('desktop/core/src/row_style.rs', ['test_rowstyle', 'test_scrowstyle', 'test_rustplan', 'test_modeguard']),
    ('desktop/core/src/stop_minutes.rs', ['test_stopmin', 'test_stopsub', 'test_rustplan', 'test_modeguard']),
    ('desktop/core/src/stop_master.rs', ['test_stopmaster', 'test_stopsub', 'test_stoprule', 'test_bladeset', 'test_rustplan', 'test_modeguard']),
    ('desktop/core/src/stop_rules.rs', ['test_stopmaster', 'test_stoprule', 'test_rustplan', 'test_modeguard']),
    ('tests/test_stopmaster.py', ['test_stopmaster']),
    ('desktop/core/src/report_block.rs', ['test_rbmaster', 'test_rbcells', 'test_tabledef', 'test_rpmaster', 'test_rbmodal', 'test_opdata', 'test_rustplan', 'test_modeguard']),
    ('desktop/core/src/report_block_seeds.json', ['test_rbmaster']),
    ('desktop/core/src/report_block_vocab.json', ['test_parity', 'test_rbcells', 'test_rbmaster']),
    ('desktop/core/src/report_sample.rs', ['test_parity', 'test_rbsample', 'test_rbcells', 'test_opdata']),
    ('desktop/core/src/operation_vocab.json', ['test_parity', 'test_opdata', 'test_opitemwrite', 'test_opui']),
    ('tests/lib/operation_repo_oracle.py', ['test_opchoicewrite', 'test_opitemwrite', 'test_opitemensure', 'test_opitemlayout', 'test_seedrevise', 'test_tabledef']),
    ('tests/test_rbmaster.py', ['test_rbmaster']),
    ('desktop/core/src/equipment_master.rs', ['test_eqmaster', 'test_eqsetup', 'test_eqfeature', 'test_equse', 'test_measitems', 'test_strictstart', 'test_fieldreorder', 'test_demomode', 'test_tabledef', 'test_rustplan', 'test_modeguard']),
    ('tests/test_eqmaster.py', ['test_eqmaster']),
    ('desktop/core/src/bladeset_log.rs', ['test_bladelog', 'test_bladeset', 'test_bladeui', 'test_partboards', 'test_bladeboard', 'test_rustplan', 'test_modeguard', 'test_scstop']),
    ('tests/test_bladelog.py', ['test_bladelog']),
    ('desktop/core/src/bladeset_parts.rs', ['test_bladeparts', 'test_bladelog', 'test_bladeset', 'test_bladeui', 'test_partboards', 'test_bladeboard', 'test_ringboard', 'test_bladesets', 'test_rustplan', 'test_modeguard', 'test_scstop']),
    ('desktop/core/src/bladeset_rules.rs', ['test_bladerules', 'test_bladeset', 'test_bladeparts', 'test_bladelog', 'test_bladeui', 'test_bladepick', 'test_holdpick', 'test_partboards', 'test_bladeboard', 'test_bladesets', 'test_rustplan', 'test_modeguard']),
    ('tests/test_bladerules.py', ['test_bladerules']),
    ('tests/lib/bladestandard_oracle.py', ['test_bladerules', 'test_bladeset']),
    ('desktop/core/src/operation_choice.rs', ['test_opchoicewrite', 'test_rawmaster', 'test_mcore', 'test_opdata', 'test_opchoice', 'test_tabledef', 'test_rustplan', 'test_modeguard']),
    ('desktop/core/src/operation_layout.rs', ['test_opitemlayout', 'test_opdata', 'test_opui', 'test_oppad', 'test_tabledef', 'test_rustplan', 'test_modeguard']),
    ('tests/test_opitemlayout.py', ['test_opitemlayout']),
    ('tests/test_opitemensure.py', ['test_opitemensure']),
    ('desktop/core/src/access_master.rs', ['test_accessmaster', 'test_roleperm', 'test_roleui', 'test_parity', 'test_modeguard', 'test_rustplan', 'test_presence']),
    ('tests/test_accessmaster.py', ['test_accessmaster']),
    ('tests/lib/access_master_oracle.py', ['test_accessmaster', 'test_roleperm', 'test_presence']),
    ('desktop/core/src/list_prefs.rs', ['test_listprefs', 'test_colsort', 'test_modeguard', 'test_rustplan']),
    ('tests/test_listprefs.py', ['test_listprefs']),
    ('desktop/core/src/filter_preset.rs', ['test_filterpreset', 'test_filtersaved', 'test_modeguard', 'test_rustplan']),
    ('tests/test_filterpreset.py', ['test_filterpreset']),
    ('tests/lib/filter_preset_oracle.py', ['test_filterpreset']),
    ('tests/lib/list_prefs_oracle.py', ['test_listprefs']),
    ('desktop/core/src/column_prefs.rs', ['test_columnprefs', 'test_colrule', 'test_colscope', 'test_modeguard', 'test_rustplan']),
    ('tests/test_columnprefs.py', ['test_columnprefs']),
    ('tests/lib/column_prefs_oracle.py', ['test_columnprefs']),
    ('desktop/core/src/schedule_display.rs', ['test_schedisplay', 'test_apiguard', 'test_sctimecols', 'test_sccontent', 'test_modeguard', 'test_rustplan']),
    ('tests/test_schedisplay.py', ['test_schedisplay']),
    ('tests/lib/schedule_display_oracle.py', ['test_schedisplay']),
    ('desktop/core/src/column_layout.rs', ['test_columnlayout', 'test_colscope', 'test_colsave', 'test_colrule', 'test_sctimecols', 'test_roleperm', 'test_modeguard', 'test_rustplan']),
    ('tests/test_columnlayout.py', ['test_columnlayout']),
    ('tests/lib/column_layout_oracle.py', ['test_columnlayout', 'test_colscope', 'test_displayrule']),
    ('desktop/core/src/operation_item.rs', ['test_opitemensure', 'test_opitemwrite', 'test_opitemlayout', 'test_opdata', 'test_tabledef', 'test_opchoicewrite', 'test_rustplan', 'test_modeguard']),
    ('tests/test_opitemwrite.py', ['test_opitemwrite']),
    ('tests/lib/operation_item_oracle.py', ['test_opitemensure', 'test_seedrevise', 'test_ddllint', 'test_opitemwrite', 'test_opitemlayout', 'test_tabledef', 'test_opchoicewrite']),
    ('tests/test_opchoicewrite.py', ['test_opchoicewrite']),
    ('tests/lib/operation_choice_oracle.py', ['test_opchoicewrite', 'test_tabledef']),
    ('tests/test_bladeparts.py', ['test_bladeparts']),
    ('tests/lib/bladeparts_oracle.py', ['test_bladeparts', 'test_bladeset']),
    ('desktop/core/src/actuals_read.rs', g('実績', 'test_parity', 'test_rustplan', 'test_actimes', 'test_dashapi', 'test_dashperf')),
    ('desktop/core/src/dash_material.rs', ['test_parity', 'test_rustplan', 'test_actimes', 'test_dashapi', 'test_dashperf', 'test_dashboard']),
    ('desktop/core/src/dash_aggregate.rs', ['test_parity', 'test_rustplan', 'test_dashapi', 'test_dashperf', 'test_dashboard', 'test_dbequip', 'test_dashsrc']),
    ('desktop/core/src/dash_abc.rs', ['test_parity', 'test_rustplan', 'test_dashapi', 'test_dashperf', 'test_dashboard', 'test_dbequip', 'test_dashsrc']),
    ('desktop/core/src/dash_answer.rs', ['test_parity', 'test_rustplan', 'test_dashapi', 'test_dashperf', 'test_dashboard', 'test_dbequip', 'test_dashsrc']),
    ('desktop/core/src/dash_ops.rs', ['test_parity', 'test_rustplan', 'test_dashapi', 'test_dashperf', 'test_dashboard', 'test_dbequip', 'test_dashsrc']),
    ('desktop/core/src/dash_work.rs', ['test_parity', 'test_rustplan', 'test_dashapi', 'test_dashperf', 'test_dashboard', 'test_dbequip', 'test_dashsrc']),
    ('desktop/core/src/dash_sources.rs', ['test_parity', 'test_rustplan', 'test_dashapi', 'test_dashperf', 'test_dashboard', 'test_dbequip', 'test_dashsrc']),
    ('desktop/core/src/dash_api.rs', ['test_rustplan', 'test_dashapi', 'test_dashperf', 'test_equipgroupui', 'test_dashboard', 'test_dbequip', 'test_modeguard', 'test_savechip']),
    ('desktop/core/src/dash_equip.rs', ['test_parity', 'test_rustplan', 'test_dashapi', 'test_dashperf', 'test_dashboard', 'test_dbequip', 'test_dashsrc', 'test_equipgroupui']),
    ('desktop/core/src/dash_keys.rs', ['test_parity', 'test_rustplan', 'test_dashapi', 'test_dashperf', 'test_dashboard', 'test_dbequip', 'test_dashsrc']),
    ('desktop/core/src/dash_pivot.rs', ['test_parity', 'test_rustplan', 'test_dashapi', 'test_dashperf', 'test_dashboard', 'test_dbequip', 'test_dashsrc']),
    ('desktop/core/src/dash_layout.rs', ['test_parity', 'test_dashapi', 'test_dashperf', 'test_dashboard', 'test_dbequip', 'test_uiux']),
    ('desktop/core/src/dash_store.rs', ['test_parity', 'test_rustplan', 'test_dashapi', 'test_dashboard', 'test_dbequip', 'test_modeguard']),
    ('desktop/core/src/dash_builtins.json', ['test_parity', 'test_dashapi', 'test_dashperf', 'test_dashboard']),
    ('desktop/core/src/dashboard_master.rs', ['test_dashapi', 'test_equipgroupui', 'test_dashboard', 'test_rustplan', 'test_modeguard']),
    ('desktop/core/src/config_master.rs', ['test_cfgmaster', 'test_stopmaster', 'test_scload', 'test_workdate', 'test_rustplan', 'test_modeguard']),
    ('tests/test_cfgmaster.py', ['test_cfgmaster']),
    ('tests/lib/cfg_tables.py', ['test_cfgmaster', 'test_scload', 'test_parity']),
    ('tests/test_choiceusage.py', ['test_choiceusage']),
    ('tests/lib/choice_usage_oracle.py', ['test_choiceusage']),
    ('desktop/core/src/records_store.rs', ['test_recstore', 'test_rustplan', 'test_share', 'test_recshare', 'test_modeguard']),
    ('tests/test_recstore.py', ['test_recstore']),
    ('tests/lib/records_store_oracle.py', ['test_recstore']),
    ('desktop/core/src/choice_usage.rs', ['test_choiceusage', 'test_rustplan', 'test_modeguard']),
    ('tests/lib/xlsx_io.py', ['test_rollio', 'test_xlsxexport']),
    ('desktop/core/src/choice_link.rs', ['test_choicelink', 'test_choicelinkui', 'test_opparent', 'test_rustplan', 'test_modeguard']),
    ('desktop/core/src/master_guard.rs', ['test_parity', 'test_rustplan', 'test_modeguard', 'test_roleperm']),
    ('desktop/core/src/master_sync.rs', ['test_parity', 'test_rustplan']),
    ('desktop/core/src/master_lock.rs', ['test_parity', 'test_rustplan']),
    ('desktop/core/src/presence_files.rs', ['test_parity', 'test_rustplan', 'test_presence']),
    ('desktop/core/src/schedule_read.rs', ['test_parity', 'test_rustplan', 'test_lfui', 'test_scperf', 'test_scwarm']),
    ('desktop/core/src/schedule_history.rs', ['test_parity', 'test_rustplan', 'test_schistui', 'test_actualmatch']),
    ('desktop/core/src/load_factor.rs', ['test_parity', 'test_rustplan']),
    ('desktop/core/src/schedule_unplanned.rs', ['test_parity', 'test_rustplan', 'test_actualmatch']),
    ('desktop/core/src/schedule_settle.rs', ['test_parity', 'test_rustplan', 'test_actualmatch', 'test_doneflow', 'test_donestops']),
    ('desktop/core/src/schedule_strict.rs', ['test_parity', 'test_rustplan', 'test_strictstart', 'test_doneflow']),
    ('desktop/core/src/schedule_view.rs', ['test_parity', 'test_rustplan', 'test_doneflow', 'test_actualmatch']),
    ('desktop/core/src/schedule_state.rs', ['test_parity', 'test_rustplan', 'test_actualmatch', 'test_sctimes']),
    ('desktop/core/src/schedule_actuals.rs', ['test_parity', 'test_rustplan', 'test_lotident']),
    ('desktop/core/src/schedule_calendar.rs', ['test_parity', 'test_rustplan', 'test_scload']),
    ('desktop/core/src/schedule_lookback.rs', ['test_parity', 'test_rustplan', 'test_schistory']),
    ('desktop/core/src/schedule_plan.rs', ['test_parity', 'test_rustplan', 'test_actualmatch', 'test_lotident']),
    ('desktop/core/src/finish_columns.rs', ['test_parity', 'test_rustplan', 'test_finishjoin', 'test_boxactual']),
    ('desktop/core/src/match_io.rs', ['test_parity', 'test_rustplan', 'test_actualmatch', 'test_boxactual']),
    ('desktop/core/src/access_service.rs', ['test_parity', 'test_rustplan', 'test_modeguard', 'test_roleperm']),
    ('desktop/core/src/identity.rs', ['test_parity', 'test_rustplan', 'test_pcname']),
    ('desktop/core/src/access_repo.rs', ['test_parity', 'test_rustplan', 'test_roleperm']),
    ('desktop/core/src/access_state.rs', ['test_parity', 'test_rustplan']),
    ('backend/access_state.py', ['test_parity', 'test_rustplan', 'test_roleperm']),
    ('desktop/core/src/line_ops.rs', ['test_parity', 'test_rustplan']),
    ('desktop/core/src/plan_response.rs', ['test_parity', 'test_rustplan']),
    ('desktop/core/src/plan_service.rs', ['test_parity', 'test_rustplan']),
    ('desktop/core/src/plan_live.rs', ['test_rustplan']),
    ('desktop/core/src/plan_prep.rs', ['test_scwatch', 'test_scwriteback', 'test_scowner']),
    ('desktop/core/src/schedule_plan_write.rs', ['test_scwriteback', 'test_scinsertpos', 'test_plandup', 'test_planwrite', 'test_strictstart', 'test_doneflow', 'test_donestops']),
    ('desktop/core/src/schedule_keep.rs', ['test_keepactual', 'test_boxactual', 'test_actualmatch', 'test_doneflow', 'test_donestops']),
    ('tests/test_keepactual.py', ['test_keepactual']),
    ('desktop/core/src/schedule_watch.rs', ['test_scwatch', 'test_scwriteback', 'test_scwatchui']),
    ('desktop/core/src/schedule_watcher.rs', ['test_scwatch', 'test_scwatchui', 'test_scowner', 'test_logs']),
    ('tests/win_clippy.sh', ['test_pick']),
    ('tests/lib/own_app.py', ['test_actimes', 'test_scwatch', 'test_scsession', 'test_recshare', 'test_scowner', 'test_planwrite', 'test_keepactual', 'test_scwriteback']),
    ('tests/lib/plan_rows.py', ['test_donestops', 'test_doneflow', 'test_strictstart']),
    ('desktop/core/src/schedule_sessions.rs', ['test_scsession', 'test_scowner', 'test_scwho']),
    ('desktop/core/src/schedule_cycle.rs', ['test_scwriteback', 'test_planwrite', 'test_scowner', 'test_scwatch']),
    ('desktop/core/src/schedule_fetch.rs', ['test_scwatch', 'test_scwriteback', 'test_scowner']),
    ('desktop/core/src/schedule_snapshot.rs', ['test_parity']),
    ('desktop/core/src/records_plan.rs', ['test_parity', 'test_rustplan']),
    ('backend/records_plan.py', ['test_parity', 'test_rustplan', 'test_recshare']),
    ('backend/plan_response.py', ['test_parity', 'test_rustplan']),
    ('desktop/core/src/lot_equipment.rs', ['test_parity', 'test_rustplan', 'test_lotequip']),
    ('desktop/core/src/lf_model.rs', ['test_parity', 'test_rustplan', 'test_scload']),
    ('desktop/core/src/plan_read.rs', ['test_parity', 'test_rustplan', 'test_scload', 'test_scwriteback']),
    ('desktop/core/src/plan_estimate.rs', ['test_parity', 'test_rustplan', 'test_scload', 'test_eqstd']),
    ('desktop/core/src/actual_source.rs', ['test_parity', 'test_rustplan', 'test_actualmatch', 'test_boxactual']),
    ('desktop/core/src/actual_lookup.rs', ['test_parity', 'test_rustplan', 'test_actualmatch', 'test_boxactual']),
    ('desktop/core/src/schedule_repo.rs', ['test_parity', 'test_rustplan', 'test_scload', 'test_scframe']),
    ('desktop/core/src/schedule_estimate.rs', ['test_parity', 'test_rustplan', 'test_eqstd', 'test_scload']),
    ('desktop/core/src/schedule_expand.rs', ['test_parity', 'test_rustplan', 'test_scload', 'test_scframe']),
    ('desktop/core/src/schedule_placer.rs', ['test_parity', 'test_rustplan', 'test_scload', 'test_scframe']),
    ('desktop/core/src/edit_levels.rs', ['test_parity', 'test_rustplan', 'test_roleperm', 'test_roleui']),
    ('desktop/core/src/access_calc.rs', ['test_parity', 'test_rustplan', 'test_modeguard', 'test_roleperm']),
    ('desktop/core/src/presence_service.rs', ['test_parity', 'test_rustplan', 'test_presence', 'test_sidecar']),
    ('desktop/core/src/presence_write.rs', ['test_parity', 'test_rustplan', 'test_presence']),
    ('desktop/core/src/roles.rs', ['test_parity', 'test_rustplan']),
    ('desktop/core/src/storage_calc.rs', ['test_parity', 'test_rustplan']),
    ('tests/fixtures/parity/presence.json', ['test_parity']),
    ('desktop/core/src/terminal.rs', ['test_rustplan', 'test_terminalstore', 'test_terminal', 'test_parity']),
    ('backend/changelog.json', g('test_docindex', 'test_boot', '更新履歴')),
    ('desktop/core/src/changelog.rs', ['test_rustplan', 'test_changelog']),
    ('backend/changelog_data.py', g('test_docindex', 'test_boot', '更新履歴')),
    ('backend/rne_', g('test_datasource', 'test_setpage', 'test_atomicio')),
    ('backend/navigator_api.py', g('test_datasource')),
    ('backend/launcher/', g('起動')),

    # --- 起動まわりの直接実行スクリプト --------------------------------
    # `program/`（§9.404）。受け皿の`program/`は**この下**に置く——`hit`は
    # 当たった規則を全部足すので、`program/app.py`は[ALL]のまま残る。
    # デスクトップ版の窓口（§9.544）。枠・答えの一致・閉じたときの片付け
    ('program/sidecar.py', g('起動')),
    ('program/requirements.txt', g('起動', 'test_noaccess')),
    # デスクトップ版の窓（§9.544・Rust）。窓口の枠と起動画面の色を見る網を回す
    # （Rust そのものは cargo test と CI の自己診断・.github/workflows/desktop.yml）。
    ('desktop/', g('test_sidecar', 'test_boot', 'test_bootui', 'test_rustplan')),
    ('tests/lib/rust_progress.py', ['test_rustplan']),
    # §9.634: Python→Rust の試験表（答えの正は Python。写した関数を直したら表を作り直す）
    ('tests/lib/parity_cases.py', ['test_parity', 'test_rustplan']),
    ('tests/fixtures/parity/', ['test_parity', 'test_rustplan']),
    ('backend/textnorm.py', ['test_parity']),
    ('backend/flags.py', ['test_parity']),
    ('backend/datetext.py', ['test_parity']),
    ('backend/safe_regex.py', ['test_parity']),
    ('backend/dashboard/num_expr.py', ['test_parity']),
    ('backend/rule_cells.py', ['test_parity']),
    ('backend/sort_order.py', ['test_parity']),
    ('backend/filter_sql.py', ['test_parity']),
    ('backend/dashboard/formula.py', ['test_parity']),
    ('tests/test_formulaparity.py', ['test_parity']),
    ('backend/launcher/server.py', g('起動', 'test_rustplan')),
    ('program/', g('起動')),

    # --- ドキュメント --------------------------------------------------
    ('docs/', ['test_docindex']),
    ('CLAUDE.md', ['test_docindex']),
    ('.claude/rules/', ['test_docindex']),   # 規則の本体（§9.414）
    ('README.md', ['test_docindex']),

    # --- 検証用データ --------------------------------------------------
    # フィクスチャが変われば全部の前提が変わる。
    ('db/', [ALL]),

    # --- テスト自身 ----------------------------------------------------
    # `tests/test_*.py|js` は表を引くまでもないので pick() が先に拾う。
    # ここに書くのは**テスト以外**の、tests/ の下にあるもの。
    # **`tests/` の受け皿は置かない**——書いていないものは
    # 「当たる規則なし」＝全部回す側へ倒れるのが正しい。
    # 層の宣言（PURE_TESTS/SMOKE_TESTS）を持つので test_layers も回るが、
    # ランナー自体を触ったら通しへ倒す（全部の網の回り方が変わる）。
    ('tests/run_all.sh', [ALL]),
    ('.github/', g('test_layers')),
    ('tests/make_fixture.py', [ALL]),
    ('tests/setperm.py', [ALL]),
    # `import app` の探索先の答え（§9.404）。18本が読むので全部へ倒す。
    ('tests/apppath.py', [ALL]),
    # 端末の控えを白紙へ戻す道具（§9.545）。ランナーと土台が1本ごとに呼ぶので全部へ倒す。
    ('tests/reset_terminal.py', [ALL]),
    ('tests/make_split_fixture.py', g('test_scsplit')),
    ('tests/orphan_lot.js', g('test_audit', 'test_nav', 'test_orphan')),
    ('tests/audit_scale.js', g('test_audit')),
    ('tests/pick_tests.py', ['test_pick']),
    # §9.326: lint の設定と上限は網そのもの
    ('eslint.config.mjs', ['test_eslint']),
    ('tests/fixtures/eslint_baseline.json', ['test_eslint']),
    ('tests/lib/js_types.js', ['test_tscheck']),
    ('tests/lib/api_contract.py', ['test_tscheck']),
    ('tests/fixtures/tscheck_baseline.json', ['test_tscheck']),
    ('tests/fixtures/color_baseline.json', ['test_csslint']),
    ('tests/fixtures/import_baseline.json', ['test_importlint']),
    ('tests/fixtures/funclen_baseline.json', ['test_funclen']),
    ('tests/fixtures/wait_baseline.json', ['test_waitlint']),
    ('program/requirements-dev.txt', ['test_pyflakes']),
    ('tests/README.md', ['test_docindex']),
]

# 受け皿。**上のRULESにひとつも当たらなかったファイルだけ**が、ここの
# 上から順に見て最初に当たったものを取る。
# **足し合わせにしないこと**——`backend/`の受け皿を全backendへ足すと、
# `routes/logs.py`を直しただけで起動まわりのテストまで付いてきて、
# 絞り込みが名ばかりになる(実際に一度そう書いた。17本→9本の差)。
FALLBACKS = [
    ('backend/routes/', g('権限', 'test_crudroutes')),
    ('backend/', g('起動', '権限')),
    ('static/js/', g('一覧', '見た目')),
    ('static/css/', g('見た目')),
]


def all_test_names():
    return sorted(p.stem for p in TESTS.glob('test_*.py')) + \
           sorted(p.stem for p in TESTS.glob('test_*.js'))


def _match(path, pat):
    return path == pat or (pat.endswith('/') and path.startswith(pat)) or \
           (not pat.endswith('/') and '.' not in Path(pat).name and path.startswith(pat))


def pick(paths):
    """変更ファイルの一覧から (テスト名の集合, 理由の一覧) を返す。"""
    names = set(ALWAYS)
    why = []
    known = set(all_test_names())
    for p in paths:
        p = p.replace('\\', '/').lstrip('./')
        if not p:
            continue
        # テストそのものを直したなら、そのテストを回す。
        stem = Path(p).stem
        if p.startswith('tests/') and stem in known:
            names.add(stem)
            why.append((p, 'テスト本体', [stem]))
            continue
        hit = [(pat, tests) for pat, tests in RULES if _match(p, pat)]
        if not hit:
            # 名指しが無ければ受け皿を1つだけ(上から最初に当たったもの)。
            hit = [(pat, tests) for pat, tests in FALLBACKS if _match(p, pat)][:1]
        if not hit:
            # **分からないものは全部回す。** ここで黙って0件にしない。
            why.append((p, '当たる規則なし', [ALL]))
            return set(), why
        for pat, tests in hit:
            if ALL in tests:
                why.append((p, pat, [ALL]))
                return set(), why
            names.update(tests)
            why.append((p, pat, tests))
    return names, why


def changed_files():
    """git から変更ファイルを拾う(未コミット + 追跡外)。"""
    out = []
    for cmd in (['git', 'diff', '--name-only', 'HEAD'],
                ['git', 'ls-files', '--others', '--exclude-standard']):
        try:
            r = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True, timeout=30)
            if r.returncode == 0:
                out.extend(x for x in r.stdout.splitlines() if x.strip())
        except (OSError, subprocess.SubprocessError):
            pass
    return sorted(set(out))


def main(argv):
    why = '--why' in argv
    args = [a for a in argv if not a.startswith('-')]
    paths = args or changed_files()
    if not paths:
        # 変更が無いなら回すのは常設の静的検査だけ。
        print(' '.join(ALWAYS))
        return 0
    names, reasons = pick(paths)
    if why:
        for p, pat, tests in reasons:
            print(f'{p}\n    {pat} -> ' + ('全部' if ALL in tests else ' '.join(sorted(tests))),
                  file=sys.stderr)
        print(f'--- 変更 {len(paths)}件 -> ' +
              ('全部' if not names else f'{len(names)}本'), file=sys.stderr)
    if not names:
        print('')   # 空 = 全部(run_all.sh の SELECT が空なら全件)
        return 0
    print(' '.join(sorted(names)))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
