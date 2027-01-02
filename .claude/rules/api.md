# APIとルート（41件）

索引: [規則の置き場](README.md)｜入口: [CLAUDE.md](../../CLAUDE.md)

`routes.rs`・本文の読み方（`master_http.rs`）・権限とモード

行は**守ることだけ**を書いてある。なぜそうなのか・実測値・撤回した案・踏んだ罠は
「くわしく」の先（[`docs/decisions/`](../../docs/decisions/README.md)）にある。
**直す前にその先を開くこと。**「固定する網」は `tests/run_all.sh <名前>` で回す。

| 守ること | 固定する網 | くわしく |
| --- | --- | --- |
| サーバーが「できなかった・確かめられなかった」と答える鍵（`…Error`・`…Failed`・`unread`など）は画面が必ず読む | `test_quietlint.rs`・`test_unsurewords.js` | [§9.905](../../docs/decisions/9.905.md) |
| 権限を読めないのは「登録が無い」と分け、そのときのモードは決めたことにしない（`start_once()`）。理由は`permissionError` | `test_roleperm.rs`・`test_storageui.js` | [§9.905](../../docs/decisions/9.905.md) |
| 部品は RustSec と照合し、当たる物と取り下げられた版だけを上げる。試験は製品の exe と同じ機能（`raw_value`）で回す | — | [§9.865](../../docs/decisions/9.865.md) |
| 設備のサーバーが動いているかは、延ばしを最後に見てからの長さで言う（`beating()`）。目印は`read_mark()`で読む | `test_equipservers.rs` | [§9.850](../../docs/decisions/9.850.md) |
| 開けなかった受け口は5秒ごとに開け直す（`lan::retry()`）。終わり始めたら開かない（`ENDED`） | `test_browsers.rs` | [§9.849](../../docs/decisions/9.849.md) |
| 動いているサーバーの更新を頼む・受けるのは`server_update.rs`の1か所。頼めるのは`app:release`の区分だけ | `test_serverupdate.rs` | [§9.843](../../docs/decisions/9.843.md) |
| 受け口の本文の上限を超えてよいのは、許可した相手が版の ZIP を置くときだけ（`lan.rs`の`wide()`） | `test_serverupdate.rs` | [§9.843](../../docs/decisions/9.843.md) |
| 設備ごとのサーバー（1設備1台）を決めるのも、ブラウザを渡すのも`equip_servers.rs`の1か所。見分けるのは PC 名でなく`my_id()` | `test_equipservers.rs` | [§9.838](../../docs/decisions/9.838.md) |
| ブラウザが設備の予定を書く口は、書込役へ頼む前に`equip_servers::denied()`を通す（番号だけの更新も設備を引く） | `test_equipservers.rs` | [§9.838](../../docs/decisions/9.838.md) |
| 共有のマスタの変更は全部の PC が30秒ごとに取り込む（`master_watcher.rs`の1か所・見かけが変わったときだけ番号を読む） | `test_mastershare.rs`・`test_equipservers.rs` | [§9.930](../../docs/decisions/9.930.md)・[§9.838](../../docs/decisions/9.838.md) |
| 受け口の入切は`lan.rs`の`door_post()`の1か所（開けられたときだけ`local.json`へ書く）。届いたかはサーバーが見た時刻で言う | `test_browsers.rs`・`test_browserui.js` | [§9.837](../../docs/decisions/9.837.md) |
| 口の表の1行ごとにブラウザへ見せるか（`Lan`）を書く。この PC の物と記録を書く口は`No`（更新だけ区分で断る） | `test_browsers.rs` | [§9.836](../../docs/decisions/9.836.md) |
| ブラウザの依頼を断る順は`lan.rs`、申し込みと許可は`browsers.rs`の1か所。札はマスタに残さない（指紋だけ）・自分より上の区分は許可できない | `test_browsers.rs` | [§9.836](../../docs/decisions/9.836.md) |
| HTTP の読み書きと上限は`http_door.rs`の1か所。LAN へ開くのは、その PC の`local.json`に`browser_port`があるときだけ | `test_browsers.rs` | [§9.836](../../docs/decisions/9.836.md) |
| いま答えている相手（ブラウザ）は`peer.rs`の1か所。見分けるのは名乗り・権限・モードを答える所だけで、使う側は相手を知らない | `test_peers.rs` | [§9.835](../../docs/decisions/9.835.md) |
| 名乗りの要る仕事を裏の糸へ回すときは`peer::carry()`を通す。相手の名乗りはサーバーが決めた物だけを使い、本文の物は読まない | `test_peers.rs` | [§9.835](../../docs/decisions/9.835.md) |
| アクセスモードを持ち画面へ答えるのは Rust の`access_service.rs`の1か所。決めていなければ権限から決めて答える | `test_modeguard.rs`・`test_roleperm.rs` | [§9.717](../../docs/decisions/9.717.md)・[§9.808](../../docs/decisions/9.808.md) |
| 業務の口は全部 Rust の`routes::ROUTES`。書く口は`master_http::denied()`で切断とモードを確かめる | `test_modeguard.rs`・`test_rustplan.rs` | [§9.811](../../docs/decisions/9.811.md)・[§9.808](../../docs/decisions/9.808.md) |
| 予定の応答へ鍵を足したら`plan_list()`の`jsonify`にも足す（計算の結果を選んで返している。計算だけ見る網は素通りする） | `test_strictmode.js` | [§9.588](../../docs/decisions/9.588.md) |
| 在る設備を使用設備に選ぶのは**マスタへ書かない**（端末の設定だけ・`chooseEquipment()`）。マスタへ書くのは新しい名前の登録だけで、書けない端末では押す前に言う | `test_eqsetup.js` | [§9.573](../../docs/decisions/9.573.md) |
| 画面が呼ぶ道とメソッドはルート表（`routes::ROUTES`）に在る物だけ。網は表を読むだけ（写しを持たない） | `test_tscheck.rs` | [§9.811](../../docs/decisions/9.811.md)・[§9.567](../../docs/decisions/9.567.md) |
| 新しいマスタの口は Rust の`routes::ROUTES`へ足す | `test_rustplan.rs` | [§9.389](../../docs/decisions/9.389.md)・[§9.804](../../docs/decisions/9.804.md) |
| 「同じ内容をもう1行作る」は**登録とは別のルート**（登録は自然キーで既存行の更新に倒れる） | `test_scstop.js` | [§9.400](../../docs/decisions/9.400.md) |
| マスタを書く道は Rust の`master_http::write()`／`write_in()`の1本（門 → 書込サイクル → 開く） | `test_mastershare.rs`・`test_modeguard.rs` | [§9.389](../../docs/decisions/9.389.md)・[§9.807](../../docs/decisions/9.807.md) |
| 権限区分（開発者／メンテナンス者／一般ユーザー）は「何を触れるか」と別の軸 | — | [§9.272](../../docs/decisions/9.272.md) |
| 口を足す先は`routes::ROUTES`だけ（Flask は無い）。表に無い道には`kind: no_route`の404で答える | `test_rustplan.rs` | [§9.811](../../docs/decisions/9.811.md)・[§9.812](../../docs/decisions/9.812.md) |
| 画面から来る JSON は`master_http::body_of()`で読む。用途ごとの本文は`known_only()`で知らない鍵を断る | `test_modeguard.rs` | [§9.811](../../docs/decisions/9.811.md)・[§9.330](../../docs/decisions/9.330.md) |
| 「送られてきた鍵だけ書く」更新は`sets`/`vals`を組み立てる。`if in x`で分岐を2の冪に増やさない | `test_measitems.js` | [§9.392](../../docs/decisions/9.392.md) |
| マスタの口の「失敗の受け方」は Rust の`master_http::reply()`の1箇所（断りは400・失敗は500） | `test_storage.rs` | [§9.324](../../docs/decisions/9.324-1.md)・[§9.805](../../docs/decisions/9.805.md) |
| 区分は4つ。「設備作業者」はマスタを出さない。段は`マスタ編集`の1列 | `test_roleperm.rs`・`test_roleui.js` | [§9.163](../../docs/decisions/9.163.md) |
| データ一覧の「0件」は「無い」とは限らない | `test_recperm.js` | [§9.107](../../docs/decisions/9.107.md) |
| 日付・直の枠は「上位階層の箱」。行いっぱい×3行 | `test_scframe.js` | [§9.238](../../docs/decisions/9.238.md) |
| 更新者IDは名乗るだけ。答えるのは`current_login_id()`の1箇所 | — | [§9.276](../../docs/decisions/9.276.md) |
| 選択肢の「よく使う順」は並べる余地のある形だけ | — | [§9.248](../../docs/decisions/9.248.md) |
| タイムラインの「内容」も同じ列レイアウトマスタ | `test_sccols.js` | [§9.246](../../docs/decisions/9.246.md) |
| スケジュールの編集権は1設備1名。在席を出し、奪えるようにする | `test_modeguard.rs`・`test_scsession.rs`・`test_scwho.js` | [§9.211](../../docs/decisions/9.211.md) |
| 列設定の保存は「送った項目だけ書く」 | `test_colsave.rs` | [§9.212](../../docs/decisions/9.212.md) |
| 自動／手動のバッジは常に同じ位置に出す | — | [§9.210](../../docs/decisions/9.210.md) |
| 取り消せない操作を主要動線に置かない | `test_recdel.js` | [§9.221](../../docs/decisions/9.221.md) |
| 編集可能モード/閲覧モード/スケジュールモード | `test_modeguard.rs` | [決まり](../../docs/decisions/rules-misc.md) |
| 作業スケジュール表の「見えるもの」はモードで変えない | `test_scmodecols.js` | [§9.246](../../docs/decisions/9.246.md) |
