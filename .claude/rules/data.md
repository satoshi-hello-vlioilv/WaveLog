# データの置き場と共有（161件）

索引: [規則の置き場](README.md)｜入口: [CLAUDE.md](../../CLAUDE.md)

共有DB／写し／錠・`config/local.json`・SQLite の入出力・保存の状態

行は**守ることだけ**を書いてある。なぜそうなのか・実測値・撤回した案・踏んだ罠は
「くわしく」の先（[`docs/decisions/`](../../docs/decisions/README.md)）にある。
**直す前にその先を開くこと。**「固定する網」は `tests/run_all.sh <名前>` で回す。

| 守ること | 固定する網 | くわしく |
| --- | --- | --- |
| 控えの一覧を読めないときは前の印を残し、一覧の頭で言う（`missedHtml()`）。印が消えるのを「入れ替わっていない」と読ませない | `test_reckeepview.js` | [§9.918](../../docs/decisions/9.918.md) |
| 書いている最中に止まったファイル（`-journal`が残る）は、読む前に`broken_db::roll_back()`の1か所で戻す | `test_mastershare.rs` | [§9.908](../../docs/decisions/9.908.md) |
| マスタを一瞬開けないとき、設定は最後に読めた値（`master::Kept`）、答えがマスタ次第の口は断る（`master::live()`） | `test_mastershare.rs` | [§9.907](../../docs/decisions/9.907.md) |
| 起動で読み先を決める前に、マスタを開けるまで5秒まで待つ（`startup::wait_open()`）。開けなければ`masterError`で言う | `test_mastershare.rs` | [§9.906](../../docs/decisions/9.906.md) |
| 測定の記録から数や一覧を答える口は`records_read::tell_missing()`で`unread`を添える。画面は`unreadText()`で言い「無い」と言わない | `test_unreadsay.js`・`test_recshare.rs` | [§9.904](../../docs/decisions/9.904.md) |
| 壊れた SQLite を見分けて脇へ移すのは`broken_db.rs`の1か所。使うのは作り直せる物だけ（端末の控え・マスタの手元の写し） | `test_mastershare.rs`・`test_terminalstore.rs`・`test_terminal.js` | [§9.903](../../docs/decisions/9.903.md) |
| 作り直せないファイルを置くのは`atomic_io::put()`の1か所（書き切ってから名前を変える）。素の`fs::write`は取り直せる物だけ | `test_storage.rs` | [§9.901](../../docs/decisions/9.901.md) |
| 変わった測定記録は0.3秒のうちにこの端末へ書く（`keepHere()`・旗と字は変えない）。共有へは落ち着いてから・続いても10秒ごと | `test_livesave.js` | [§9.889](../../docs/decisions/9.889.md) |
| 聞かずに消してよいかは`eraseFreely()`の1か所（操業データも数える・共有に新しい版があれば聞く）。空の記録は跡だけ残す（`blanks`） | `test_recdel.js`・`test_reckeep.rs` | [§9.881](../../docs/decisions/9.881.md) |
| 人が消した記録も控えの口が答える（いまの記録が無いあいだだけ）。知らせに数えるのは`unseen()`だけ・戻し方の字は`eraseWord()` | `test_reckeepview.js`・`test_reckeep.rs` | [§9.880](../../docs/decisions/9.880.md) |
| 共有の版で上書きする前に控えへ入れるのは、中身がこの PC にしか無い記録の全部（`onlyHere()`・未送信も共有から外した物も） | `test_importkeep.js` | [§9.879](../../docs/decisions/9.879.md) |
| 送信の状態の字は`syncSay()`の1か所（一覧の印・「同期」の列）。共有から外した記録は「共有なし」で、「未同期」と言わない | `test_deletespread.js` | [§9.879](../../docs/decisions/9.879.md) |
| 消した記録は「削除」の表へ中身ごと移し、読む側は送り直す前に跡を当てる（`applyDeleted()`の1か所・消した版までの写しだけ） | `test_deletespread.js`・`test_recstore.rs` | [§9.878](../../docs/decisions/9.878.md) |
| 削除の跡を残すのは人が消したときだけ。跡を読めないあいだは、送り直しも片付けもしない（`deleted`が`null`） | `test_deletespread.js`・`test_recstore.rs` | [§9.878](../../docs/decisions/9.878.md) |
| 測った値の無い記録は、共有に別の PC の測定済みがあれば送らずに譲る（`gaveWay()`の1か所・開いている画面は差し替えない） | `test_blanksend.js` | [§9.877](../../docs/decisions/9.877.md) |
| 測定記録の版の時刻は`nextStamp()`の1か所で付ける（続きの版は元の版より必ず後・PC の時計のずれに負けない） | `test_clockskew.js` | [§9.875](../../docs/decisions/9.875.md) |
| 共有の版を取り込むのは`fromShared()`（「送れた」印）。手元の送れていない入力は、先に控えへ入れる（`aside`） | `test_importkeep.js`・`test_reckeep.rs` | [§9.874](../../docs/decisions/9.874.md) |
| 測定記録を送る番は記録ごとに1つ（`backupAndTrackSync()`）。後から直した・消した分を古い中身で書き戻さない（`overtaken()`） | `test_syncstale.js` | [§9.873](../../docs/decisions/9.873.md) |
| いまの記録が続きを書いた元の版は控えから外す（`drop_continued()`・始めた時刻も同じ版だけ・戻すときは外さない） | `test_reckeep.rs` | [§9.871](../../docs/decisions/9.871.md) |
| 控えに決めた印を付けるのは、画面が見せた控えだけ（`seen`）。記録IDだけで付けない | `test_reckeep.rs`・`test_reckeepview.js` | [§9.869](../../docs/decisions/9.869.md) |
| 控えとの違いは`record-kept.js`の`compare()`の1か所。入れ替えはどちらも消さず、いまの記録を必ず控える（`restored`） | `test_reckeepview.js`・`test_reckeep.rs` | [§9.868](../../docs/decisions/9.868.md) |
| 入れ替わりを知らせるのは、まだ誰も決めていない記録だけ（`isPending()`）。閉じただけでは決めたことにしない | `test_reckeepview.js` | [§9.868](../../docs/decisions/9.868.md) |
| 測定記録の保存は断らず、別の PC の知らない版は控え（`Web測定の控え`）へ移してから入れ替える。元の版は`sharedAt`で言う | `test_reckeep.rs`・`test_reckeepui.js` | [§9.867](../../docs/decisions/9.867.md) |
| 共有の記録を読めない設備は`unread`で名指しする（0件と答えない）。1件を引くのは`sharedRecord()`・確かめられなければ聞いてから始める | `test_recgap.js`・`test_recshare.rs` | [§9.864](../../docs/decisions/9.864.md) |
| この端末の記録を読むのは`reliableAll()`／`reliableGet()`の1か所。本体を読めなければ端末の控えで補い、だめなら断る（「無い」としない） | `test_localread.js` | [§9.859](../../docs/decisions/9.859.md) |
| 測定記録を消し切れたと言えなければ503（`unsettled`）。消し直しは`notAfter`より新しい記録を消さない（`delete_post()`） | `test_recsplit.rs`・`test_orphan.js`・`test_histdel.js` | [§9.846](../../docs/decisions/9.846.md) |
| 写し直しの錠（`Service::inner`）は写している間ずっと持つので、読むだけの側は取らない。設備フォルダの覚えは別の錠 | `test_scpending.js`・`test_listcache.js` | [§9.829](../../docs/decisions/9.829.md) |
| 測定データの閲覧用の複製は Rust の`records_export.rs`の1か所。汚れは書き手の口が立てる・共有の置き場があれば写さない | — | [§9.777](../../docs/decisions/9.777.md) |
| デモ中の測定記録は別の入れ物（IndexedDB `-demo`・端末の控えの根`terminal_root()`）。実運用の共有を上書きしない | `test_demoisolate.js` | [§9.765](../../docs/decisions/9.765.md) |
| デモに実データの写しで入るのは Rust の`demo_seed.rs`の`import()`の1か所（手元の写しだけ読む・読み先は全部複製へ） | `test_demomode.rs`・`test_demoswitch.rs` | [§9.760](../../docs/decisions/9.760.md)・[§9.803](../../docs/decisions/9.803.md) |
| デモの仮データ（仕掛・予定）は`demo_seed.rs`の`build()`が**デモの置き場の中にだけ**作る。本物の共有へ向かう既定はデモで塞ぐ | `test_demomode.rs` | [§9.737](../../docs/decisions/9.737.md)・[§9.739](../../docs/decisions/9.739.md) |
| デモモードは起動の設定3つをデモ用の置き場へ差し替えるだけ。印は端末ごと・書くのは`paths::set_demo()`・抜けるのは誰でもどのモードでも | `test_demomode.rs`・`test_demoswitch.rs` | [§9.736](../../docs/decisions/9.736.md)・[§9.803](../../docs/decisions/9.803.md) |
| 写す係（周回・錠・状態の控え）は Rust の`mirror_service.rs`の1箇所 | `test_listcache.js`・`test_parity.rs` | [§9.664](../../docs/decisions/9.664.md)・[§9.812](../../docs/decisions/9.812.md) |
| RNE 抽出は Rust の`rne.rs`（周回）・`rne_extract.rs`（1件＝1プロセス・働き手は同じ exe）。試験は代役の DLL | `test_rneextract.rs`・`test_parity.rs` | [§9.810](../../docs/decisions/9.810.md) |
| 読み取り専用のデータソースを開くのは Rust の`tables::cfg()`の1か所（写しを読む） | `test_srcread.rs`・`test_parity.rs` | [§9.664](../../docs/decisions/9.664.md)・[§9.809](../../docs/decisions/9.809.md) |
| 手元の記録で共有に届いていない物は一覧を開いたとき未送信へ戻して送る（`markUnshared()`・サーバーが答えたときだけ） | `test_recresend.js` | [§9.621](../../docs/decisions/9.621.md) |
| サーバーの一覧の行は`inShare`（その版が共有の置き場にあるか）を持つ。`withdrawn`は送り直さない | `test_recshare.rs`・`test_recresend.js` | [§9.621](../../docs/decisions/9.621.md) |
| 測定データの設備のフォルダは records.sqlite3 を持つものだけ（`_holds_records()`・無いと分かったら外す・確かめられないなら残す） | `test_parity.rs` | [§9.620](../../docs/decisions/9.620.md) |
| 写せない理由は`mirror::explain()`の1箇所（種類・人の言葉・次の一手）。設備ごとの読み方は`records_read::copy_report()` | `test_parity.rs`・`test_reccopyui.js` | [§9.619](../../docs/decisions/9.619.md) |
| 測定データの`-journal`が元ごと同じ形で60秒残ったら写す（`_stale_marks()`）。`-wal`等は見送る・R8は変えない | `test_parity.rs` | [§9.619](../../docs/decisions/9.619.md) |
| 写せない理由のログは変わったときと写せるようになったときに1行ずつ（`_log_change()`の1箇所） | `test_parity.rs` | [§9.619](../../docs/decisions/9.619.md) |
| 測定記録を読む口（一覧・1件・設備・日付と直）は Rust の`records_read.rs`の1か所。答える前にほかの端末の元を確かめ、変わったファイルだけ写し直す | `test_recshare.rs`・`test_listcache.js`・`test_parity.rs` | [§9.618](../../docs/decisions/9.618.md)・[§9.790](../../docs/decisions/9.790.md) |
| 閲覧・スケジュールモードの一覧も同じ`rows_of()`を読む。他の PC の分が入るかは答えの`shared`、副題が言う | `test_recshare.rs` | [§9.616](../../docs/decisions/9.616.md) |
| 測定を開くときは同じ記録IDの新しいほう（手元・共有・`latestRecordFor()`）。完了なら聞く。空は無いときだけ | `test_recshareui.js` | [§9.616](../../docs/decisions/9.616.md) |
| 一覧は共有が新しければ状態も共有側で見せる（一覧の写しだけ・中身は開くときに取り込む） | `test_recshareui.js` | [§9.616](../../docs/decisions/9.616.md) |
| 「ファイル名の型」（`{設備}`）で設備ごとのファイル。設備で引くのは Rust の`tables::cfg_for_key()`の1箇所。フォルダは1つの表として開かない | `test_boxactual.rs` | [§9.595](../../docs/decisions/9.595.md) |
| 型のデータソースは写しの係が設備ごとに1ファイルずつ写す（鍵`<鍵>@<設備>`）。フォルダを読めない理由は変わったときだけ記録へ | `test_boxactual.rs` | [§9.595](../../docs/decisions/9.595.md) |
| 共有の元は「共有の写し方の約束」（`docs/SHARED_READ.md`・3つのアプリに同じ文）で写す。目印を見る・置き換えを許す開き方・写した後に見直す | `test_parity.rs` | [§9.582](../../docs/decisions/9.582.md) |
| 共有は直接読まない（写しが無ければ`NotCopiedYet`＝503・`copying`、画面は写し終えたら開き直す）。「再読込」は変わった元だけ写す（`force`は無い） | `test_parity.rs`・`test_listcache.js` | [§9.582](../../docs/decisions/9.582.md) |
| 「報告する」は①失敗を選ぶ（同じ失敗は回数で1行）②書く③コピー。要約は送る内容の2行目に1回だけ、起動のログは末尾60行 | `test_feedback.js` | [§9.579](../../docs/decisions/9.579.md) |
| 書込は全部`api()`から`WL.feedback.request()`へ控える（本文は識別子だけ）。失敗の1通には問い合わせ・そのときのサーバーの記録・共有の状態を入れる | `test_feedback.js`・`test_logs.rs` | [§9.578](../../docs/decisions/9.578.md) |
| 共有へ書き出せなかったマスタの変更は写しに残し、取り直す前に送り直す（`_settle_pending()`の1箇所）。共有が先に進んでいたら控えへ逃がして言う | `test_mastershare.rs` | [§9.576](../../docs/decisions/9.576.md) |
| 端末の測定データと設定は端末の控え（`local_root()/terminal`）へも写す。`%TEMP%`・`db/`に置かない | `test_terminalstore.rs` | [§9.545](../../docs/decisions/9.545.md) |
| 端末の控えは Rust の`terminal.rs`の1か所が読み・書く（GET 3つ＋POST 4つ・モードでも切断でも塞がない）。試験表は凍結 | `test_terminalstore.rs`・`test_parity.rs`・`test_terminal.js` | [§9.665](../../docs/decisions/9.665.md) |
| 記録は`updatedAt`の新しいほうを採り、消した印より古い記録は戻さない。突き合わせは`reconcileTerminal()`の1箇所 | `test_terminal.js` | [§9.545](../../docs/decisions/9.545.md) |
| 設定は画面のJSより先に当てる（`terminal-sync.js`が先頭）。手元で変えて送れていない値は手元が勝つ（値の指紋） | `test_terminal.js` | [§9.545](../../docs/decisions/9.545.md) |
| 【§9.812で外した】共有の層がポート・問い合わせの出どころを読まない決まり | — | [§9.544](../../docs/decisions/9.544.md)・[§9.812](../../docs/decisions/9.812.md) |
| 権限を**読むのに書込を要らない**。無い列は空として読み、読めない理由は`permissionError` | `test_roleperm.rs` | [§9.523](../../docs/decisions/9.523.md) |
| 共有の元を見るのは`_remote_stat()`の1箇所。**前は届いていた元**だけ待って取り直す（合計2.5秒まで・`_known_good()`） | `test_parity.rs` | [§9.495](../../docs/decisions/9.495.md) |
| 届かなかった理由は**元の名前とOSの答え**まで残す。早めるのは**自動・届かなくなった最初の1回**だけ（`next_wait_sec()`・`fails`） | `test_parity.rs` | [§9.495](../../docs/decisions/9.495.md) |
| 写し直しは1本ずつ（錠）。起動は最初の周回を待って読む。更新は`update_mode()`（auto／manual） | `test_parity.rs`・`test_listcache.js` | [§9.463](../../docs/decisions/9.463.md) |
| 【§9.582で改めた】再読込は今すぐ確かめ（変わった元だけ写す）、押した直後に知らせ・結果を字で。画面は写しの更新に気づいて読み直す | `test_listcache.js` | [§9.463](../../docs/decisions/9.463.md) |
| 【§9.568で改めた】ショートカットの名前と絵は**この PC の控え**（`runtime_dir()/shortcut.json`）。共有のマスタへ置かない | `test_shortcut.rs` | [§9.568](../../docs/decisions/9.568.md) |
| 起動ショートカットの設定を書くのは`app_shortcut.rs`の`create()`の1箇所（作れたときだけ・鍵は2つだけ） | `test_shortcut.rs` | [§9.445](../../docs/decisions/9.445.md) |
| 同じ名前のショートカットは上書きする。**自分が作った物**（行き先が`Start.vbs`）以外は`overwrite`が真のときだけ | `test_shortcut.rs`・`test_uisize.js` | [§9.446](../../docs/decisions/9.446.md) |
| 名前を変えたら前の物を片付ける（`rename_from()`の1箇所・消すのは自分が作った物だけ） | `test_shortcut.rs` | [§9.446](../../docs/decisions/9.446.md) |
| 共通設定の欄は`data-pc-field`を名乗れば保存に載る。**値は組み立てるときに入れる** | `test_shortcut.rs` | [§9.433](../../docs/decisions/9.433.md) |
| 端末に持つ設定の例（seed）は**読んだその場で保存する**。IDを時刻から作らない | `test_lotcopy.js` | [§9.400](../../docs/decisions/9.400.md) |
| 保存された`[]`は「まだ作っていない」ではなく**「利用者が空にした」**。見分けるのは鍵の有無 | `test_lotcopy.js` | [§9.400](../../docs/decisions/9.400.md) |
| 報告に入る記録（画面の失敗・いまのログのエラーと警告）は「報告に入るもの」の見出しの右の「片付ける…」1つで消す（出どころで2群の窓・`cleanCounts()`の1つの答え） | `test_logclean.js` | [§9.641](../../docs/decisions/9.641.md) |
| ログ・診断は3段（報告する＝既定・いつもここで開く／ログを見る／点検と整理）。【§9.641で改めた】消す操作は点検と整理の段だけ | `test_logview.js` | [§9.510](../../docs/decisions/9.510.md) |
| 報告は1手で全部（メモ・画面の失敗・起動の状況・エラーのまとめ）。写すのは**見えているプレビューそのもの** | `test_logview.js`・`test_feedback.js` | [§9.510](../../docs/decisions/9.510.md) |
| エラー・警告のまとめは`problem_digest()`の1箇所（数字だけ違う文は1つ・エラーが先）。置き場の「直すべきか」は`place()`の`bad` | `test_logs.rs`・`test_bootreport.js` | [§9.510](../../docs/decisions/9.510.md) |
| ログを足す・短くする・世代を送るのは Rust の`log_file.rs`の1か所。1件ごとに開いて閉じる | `test_logs.rs`・`test_parity.rs` | [§9.648](../../docs/decisions/9.648.md)・[§9.802](../../docs/decisions/9.802.md)・[§9.812](../../docs/decisions/9.812.md) |
| 写しを読む側（台帳・理由の言葉）と作業場所の判定は Rust（`mirror.rs`）。台帳の書き手は写す係（Rust）だけ | `test_parity.rs` | [§9.649](../../docs/decisions/9.649.md) |
| 共有からの写し取りは`mirror_copy::refresh_core()`の1箇所（状態と周回は`mirror_service.rs`が持つ） | `test_parity.rs` | [§9.650](../../docs/decisions/9.650.md)・[§9.812](../../docs/decisions/9.812.md) |
| 写しの状態は`_mirror_state.json`（書くのは Rust の写す係の`publish()`）、読む2つの GET は Rust | `test_parity.rs` | [§9.651](../../docs/decisions/9.651.md) |
| マスタ DB は Rust が読み取り専用で読む（`master.rs`・設定は控えでなくマスタの今の値）。開くファイルは`master_share`と同じ決まり | `test_parity.rs` | [§9.652](../../docs/decisions/9.652.md) |
| データソース（`DBS`）は Rust も起動時に1回だけ作り、読み先は`source_path()`の1箇所。`/api/catalog`は Rust | `test_parity.rs` | [§9.653](../../docs/decisions/9.653.md) |
| 表と列の名前を読む2つの GET は Rust（`tables.rs`）。読む場所は`cfg()`の1箇所。試験表は凍結 | `test_parity.rs` | [§9.654](../../docs/decisions/9.654.md) |
| スライサーは Rust（`tabledata.rs`）。SQL 関数は`sqlfn::register()`の1箇所。試験表は凍結 | `test_parity.rs` | [§9.655](../../docs/decisions/9.655.md) |
| ログビュワー（Rust の`logs.rs`／`static/js/core/log-view.js`）は「1行」でなく「1件」で扱う | `test_logs.rs`・`test_logview.js` | [§9.99](../../docs/decisions/9.99.md) |
| 新しいキャッシュは`WL.ttlCache()`を使う | — | [§9.67](../../docs/decisions/9.67.md) |
| 共有のデータは「読むのは写し・書くのは実物」で揃える | `test_recshare.rs` | [§9.268](../../docs/decisions/9.268.md) |
| 共有マスタの錠は「持ち主が自分なら引き継ぐ」。名乗れない端末は自分と言わない | `test_mastershare.rs` | [§9.384](../../docs/decisions/9.384.md) |
| 錠待ち（409）は錠が切れるまで粘る。編集権(423)は待っても戻らないので即言う | `test_scfail.js`・`test_mastershare.rs` | [§9.384](../../docs/decisions/9.384.md) |
| 元データは「見る」と「取り込む」を分ける。見るのは全端末・書くのは書ける端末だけ | `test_scperm.js` | [§9.378](../../docs/decisions/9.378.md) |
| 写す対象の数え上げは`mirror_targets.rs`の1か所（この端末が書くファイルは写さない）。試験表は凍結 | `test_parity.rs` | [§9.662](../../docs/decisions/9.662.md)・[§9.812](../../docs/decisions/9.812.md) |
| 写す係の結果の扱いと周回は`mirror_state.rs`の`Book`の1か所。試験表は凍結 | `test_parity.rs` | [§9.663](../../docs/decisions/9.663.md)・[§9.812](../../docs/decisions/9.812.md) |
| 置き場の答えは Rust の`paths.rs`の1か所（環境は引数）。試験表は凍結 | `test_parity.rs` | [§9.647](../../docs/decisions/9.647.md)・[§9.812](../../docs/decisions/9.812.md)・[§9.813](../../docs/decisions/9.813.md) |
| `config/local.json`のパスは環境変数を展開する。保存は書いたまま | — | [§9.268](../../docs/decisions/9.268.md) |
| `config/local.json`を読めないまま始まったら、ログと最初の窓で言う（`problem()`の1か所）。読める控えを、読めない中身で消さない | `test_storage.rs`・`test_storageui.js` | [§9.271](../../docs/decisions/9.271.md)・[§9.902](../../docs/decisions/9.902.md) |
| 置き場はフォルダで書いてよい。答えるのは`resolve_db_file()`の1箇所 | — | [§9.271](../../docs/decisions/9.271.md) |
| 画面から来る「入/切」は Rust の`flags.rs`の1箇所で真偽へ直す | `test_parity.rs` | [§9.324](../../docs/decisions/9.324-1.md)・[§9.813](../../docs/decisions/9.813.md) |
| 【§9.827で外した】網の道具（前の Python の写し`tests/pycopy/`） | — | [§9.329](../../docs/decisions/9.329.md)・[§9.813](../../docs/decisions/9.813.md)・[§9.827](../../docs/decisions/9.827.md) |
| 作業予定を「読む側」は写しに書かない | `test_scsnapread.rs` | [§9.325](../../docs/decisions/9.325.md) |
| 接続の記録は端末ごとに1ファイル（`presence/history/`）。書くのはその端末だけ・TTLより長く途切れたら新しい接続 | `test_presence.rs` | [§9.513](../../docs/decisions/9.513.md) |
| 運用中の最新版・最新でない端末・利用者ごとの合計は`fleet_summary()`の1箇所。版は数で比べ、版が空は要更新 | `test_presence.rs`・`test_presenceui.js` | [§9.513](../../docs/decisions/9.513.md) |
| 運用中の最新版は`presence_calc::latest_version()`の1箇所（接続状況の一覧が読む）。【§9.610】古い版の知らせは外した | `test_presence.rs` | [§9.515](../../docs/decisions/9.515.md) |
| 最新版の判定に**開発者の端末を数えない**（`counts_for_latest()`の1箇所）。区分はマスタの登録から引く（在席の自己申告を使わない） | `test_presence.rs`・`test_presenceui.js` | [§9.516](../../docs/decisions/9.516.md) |
| 在席は端末ごとに1ファイル。切断は「書き込みだけ」を止める（ハートビートは断らない・在席も書く） | `test_presence.rs`・`test_presenceui.js` | [§9.272](../../docs/decisions/9.272.md)・[§9.808](../../docs/decisions/9.808.md) |
| 接続状況の画面の5本は Rust の`presence_admin.rs`の1か所。置き場に届かないときは「誰も居ない」と言わない・鍵に区切りを許さない | `test_presence.rs`・`test_presenceui.js`・`test_parity.rs` | [§9.788](../../docs/decisions/9.788.md) |
| 在席の純粋な計算（端末キー・版の並べ方・最新版・配布の集計）は Rust の`presence_calc.rs`の1か所（試験表は凍結） | `test_parity.rs` | [§9.666](../../docs/decisions/9.666.md) |
| 在席のファイルを読む側（一覧・記録・切断の指示）は Rust の`presence_files.rs`の1か所（試験表は凍結） | `test_parity.rs` | [§9.667](../../docs/decisions/9.667.md) |
| 在席を書くのは Rust の`presence_service.rs`の1か所（画面のハートビートもここ）。終わるときは`leave_remembered()`が閉じる | `test_presence.rs`・`test_parity.rs` | [§9.677](../../docs/decisions/9.677.md)・[§9.808](../../docs/decisions/9.808.md) |
| 書込の門の表とモード・PC 名の判定は Rust の`access_calc.rs`の1か所。試験表は凍結 | `test_parity.rs`・`test_modeguard.rs` | [§9.678](../../docs/decisions/9.678.md)・[§9.808](../../docs/decisions/9.808.md) |
| 区分を変えてよいか・与えてよい段かは Rust の`roles.rs`・`edit_levels.rs`の1か所。試験表は凍結 | `test_parity.rs`・`test_roleperm.rs` | [§9.681](../../docs/decisions/9.681.md) |
| 編集の段と書込の通し方（`master_write_check`）は Rust の`edit_levels.rs`の1か所。試験表は凍結 | `test_parity.rs`・`test_roleperm.rs` | [§9.680](../../docs/decisions/9.680.md)・[§9.744](../../docs/decisions/9.744.md) |
| PC 名とログイン ID を OS に聞くのは Rust の`os_names.rs`の1か所。`COMPUTERNAME`は15文字で切れるので先に見ない | `test_pcname.rs`・`test_parity.rs` | [§9.679](../../docs/decisions/9.679.md)・[§9.808](../../docs/decisions/9.808.md) |
| 権限区分の判定（`role_can`・登録上の区分）は Rust の`roles.rs`の1か所。試験表は凍結 | `test_parity.rs`・`test_roleperm.rs` | [§9.668](../../docs/decisions/9.668.md) |
| 共有マスタの錠の純粋な判定（期限・自分の錠か・取れるか・書く要求か）は Rust の`master_lock.rs`にも在る。表で見張る | `test_parity.rs` | [§9.670](../../docs/decisions/9.670.md) |
| 共有マスタの取り込み・送り直しの判定（取り込むか・送り直すか控えか・改訂番号）は Rust の`master_sync.rs`にも在る | `test_parity.rs` | [§9.671](../../docs/decisions/9.671.md) |
| 共有マスタの書込サイクル（錠・取り込み・送り直し・押し出し）のファイルの上は Rust の`master_cycle.rs`にも在る。場面の表で見張る | `test_parity.rs` | [§9.672](../../docs/decisions/9.672.md) |
| Rust の書き手は書く前に`master_guard::live()`を通す（切断・モード・マスタ編集の段）。試験表で見張る | `test_parity.rs` | [§9.745](../../docs/decisions/9.745.md) |
| Rust の書き手が共有マスタへ書くときは`master_write::run()`を通す（錠・取り直し・押し出し。本体が失敗しても終わりは通す） | `test_parity.rs` | [§9.743](../../docs/decisions/9.743.md) |
| 共有マスタの書込サイクルは Rust の`master_write::run()`の1か所。`master_share.py`は開くファイルと共有かの見立てだけ | `test_mastershare.rs`・`test_parity.rs` | [§9.674](../../docs/decisions/9.674.md)・[§9.807](../../docs/decisions/9.807.md) |
| 起動のときにマスタへ書くのは Rust の`startup.rs`の1か所（種・引き継ぎ・共有の最初の取り込み） | `test_startup.rs`・`test_mastershare.rs` | [§9.674](../../docs/decisions/9.674.md)・[§9.806](../../docs/decisions/9.806.md)・[§9.813](../../docs/decisions/9.813.md) |
| 置き場の答えの純粋な判定（種類・絶対パス・検め・同じ根）は Rust の`storage_calc.rs`の1か所。試験表は凍結 | `test_parity.rs` | [§9.669](../../docs/decisions/9.669.md) |
| 置き場の答えは Rust の`storage_layout.rs`の1箇所。`config/local.json`もここが書く（**デモ中は書かない**） | `test_storage.rs`・`test_storageui.js`・`test_demoswitch.rs` | [§9.267](../../docs/decisions/9.267.md)・[§9.805](../../docs/decisions/9.805.md) |
| 測定データは設備ごとに1ファイル。書く先と、持っているファイルの答えは Rust の`records_place.rs`の1か所 | `test_recsplit.rs` | [§9.258](../../docs/decisions/9.258.md)・[§9.811](../../docs/decisions/9.811.md) |
| 測定データの保存は端末内と共有DBの両方へ | `test_share.js` | [§9.91](../../docs/decisions/9.91.md) |
| 編集セッションは「名乗る役」。止める役はやめた | `test_scowner.rs`・`test_scwho.js` | [§9.291](../../docs/decisions/9.291.md) |
| 同期のタイミングはチップを押すと開く。秒読みはしない | — | [§9.292](../../docs/decisions/9.292.md) |
| 終わる前に片付ける。片付けは`watchdog.teardown()`の1箇所 | `test_appquit.js`・`test_scowner.rs` | [§9.108](../../docs/decisions/9.108.md) |
| 書込役でない PC は書込役につないで待ち（`follow()`）、書かれたらすぐ取り込む。起こすのは`schedule_watch::with()`の1か所 | `test_scowner.rs` | [§9.841](../../docs/decisions/9.841.md) |
| 落ちた書込役は頼めなかった端末が引き継ぐ（`succeed()`の1か所）。届かないだけの相手からは引き継がない | `test_scowner.rs` | [§9.840](../../docs/decisions/9.840.md) |
| 書込役が応答しないときは、理由を見分けて引き取れる（`schedule_owner.rs`の1箇所。頼まれた書込は頼んだ端末のモードと権限で見る） | `test_appquit.js`・`test_scowner.rs` | [§9.163](../../docs/decisions/9.163.md)・[§9.792](../../docs/decisions/9.792.md) |
| 「いつのデータか」に答えるチップは1つ。畳んだ先に打つ手を2つ置く | `test_scbar.js` | [§9.292](../../docs/decisions/9.292.md) |
| 説明の量は`hintHtml()`の1箇所で決める | — | [§9.274](../../docs/decisions/9.274.md) |
| 表の切り替えはヘッダーのバッジ1つ。器（`#tabs`）は動かさない | — | [§9.288](../../docs/decisions/9.288.md) |
| 「右端に空ける幅」は1つの変数が持つ。詳細度の競争をしない | — | [§9.250](../../docs/decisions/9.250.md) |
| 数を扱う道具は「そのまま打つ」の1枠に収める | `test_opwidget.js` | [§9.250](../../docs/decisions/9.250.md) |
| 「いま見ているのはいつのデータか」は元データの時刻 | — | [§9.286](../../docs/decisions/9.286.md) |
| 選ぶ的は行いっぱい。印は押す物ではない。全選択は文字のボタン | `test_scpick.js` | [§9.363](../../docs/decisions/9.363.md) |
| 選んでからまとめて動かせる | `test_multidrag.js`・`test_scpick.js` | [§9.177](../../docs/decisions/9.177.md) |
| 共有スケジュールは「変わったときだけ」取り込む | `test_scwatch.rs`・`test_scwatchui.js` | [§9.188](../../docs/decisions/9.188.md) |
| 共有スケジュールへ書くのは1台だけにできる（頼めなければ自分で書く。届いたあとの失敗では別の行き先へ頼み直さない） | `test_scowner.rs` | [§9.192](../../docs/decisions/9.192.md)・[§9.792](../../docs/decisions/9.792.md) |
| 読んだデータは「何として使うか」を選べる | — | [§9.193](../../docs/decisions/9.193.md) |
| 遅い書き込みには「保存しています…」を出す | `test_savechip.js`・`test_savechip.rs` | [§9.273](../../docs/decisions/9.273.md) |
| 設定の保存の状態は`WL.saveState`が1箇所に出す | — | [§9.212](../../docs/decisions/9.212.md) |
| 上部メニューバーへ物を足すときは「余り」を測ってから | `test_scwho.js` | [§9.211](../../docs/decisions/9.211.md) |
| 見栄えは「重ねない・そろえる・囲みすぎない」を数で固定する | `test_msteps.js` | [§9.129](../../docs/decisions/9.129.md) |
| 読み取り専用のデータソースは`cfg()`で開く。`DBS[...]['path']`を直に使わない | — | [§9.198](../../docs/decisions/9.198.md) |
| 遅いときは「どこが遅いか」を画面に出す | — | [§9.198](../../docs/decisions/9.198.md) |
| 親ロットの印は「親」（数字なし）か「子N」（件数つき） | — | [§9.199](../../docs/decisions/9.199.md) |
| 「新しい版あり」は同じ物差しで比べる | — | [§9.208](../../docs/decisions/9.208.md) |
| 共有スケジュールの置き場はフォルダで指定できる | — | [§9.262](../../docs/decisions/9.262.md) |
| マスタを共有に置くときは作業予定と同じ書込サイクルを通す | `test_mastershare.rs` | [§9.263](../../docs/decisions/9.263.md) |
| 共有の置き場は1枚で見せる。判定はサーバーが持つ | `test_storageui.js` | [§9.260](../../docs/decisions/9.260.md) |
| 【§9.583で改めた】共通設定は「図 → 章のレール → 章（欄＋その場の状態）」 | — | [§9.208](../../docs/decisions/9.208.md) |
| 空き（ダミー）は「カード1枚」の属性 | — | [§9.228](../../docs/decisions/9.228.md) |
| 仕掛由来の添え書きは1行・置き場を選べる | — | [§9.233](../../docs/decisions/9.233.md) |
| 接続先はすべてSQLite（Access接続は廃止） | `test_dbopen.rs` | [決まり](../../docs/decisions/rules-misc.md) |
| マスタの保存先は`db/master.sqlite3`に集約 | — | [§9.27](../../docs/decisions/9.27.md) |
| パス設定・データソースを画面から書くのは Rust の`path_config_write.rs`の1か所。保存できる設定は全部、画面へ返す | `test_storage.rs`・`test_datasource.rs` | [§9.192](../../docs/decisions/9.192.md)・[§9.805](../../docs/decisions/9.805.md) |
| 共有上の読み取り専用DBは Rust の写す係（`mirror_service.rs`）が手元へ写し、画面は写しを読む | `test_listcache.js` | [決まり](../../docs/decisions/rules-misc.md) |
| Windows は開いているファイルを置き換えさせない。待ってやり直すのは Rust の`atomic_io.rs`の1か所（試験は Windows の CI で回る） | `test_rneextract.rs` | [§9.108](../../docs/decisions/9.108.md)・[§9.810](../../docs/decisions/9.810.md) |
| 網が DB を開いたら必ず閉じる（開いたままだと Windows で消せない・Rust は変数が外れたら閉じる） | `test_mastershare.rs` | [§9.270](../../docs/decisions/9.270.md)・[§9.563](../../docs/decisions/9.563.md)・[§9.813](../../docs/decisions/9.813.md) |
| 1つの設定ファイル・1つの事実の書き手は1か所（網の写しは製品のファイルを書かない） | `test_appupdate.rs` | [§9.563](../../docs/decisions/9.563.md)・[§9.812](../../docs/decisions/9.812.md) |
| 作り直せるファイルの置き場は`paths.work_dir()`が決める | `test_localwork.rs` | [§9.109](../../docs/decisions/9.109.md) |
| 参照データを増やすときは`データソースマスタ`の1行 | `test_datasource.rs` | [決まり](../../docs/decisions/rules-misc.md) |
