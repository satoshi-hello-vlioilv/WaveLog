"""measurement.py: 測定記録の保存と削除。

測定画面を開くときの材料（`GET /api/measurement/context`）は Rust の`measure_context.rs`（§9.809）。

記録を読む口（一覧の見出し・1件・全部・閲覧モード・設備・日付と直・写し直す）は Rust の`records_read.rs`（§9.790）、
測定実績の一覧は`actuals_read.rs`（§9.794）。
"""
from flask import Blueprint, jsonify

from ..db_access import records_door, records_path_for, records_paths_holding, note_records_written
from .body import body, any_, USER_KEYS
from ..logging_setup import app_logger

bp=Blueprint('measurement',__name__)

# 選択履歴の数え上げ（POST /api/measurement/choice-usage）は Rust の`choice_usage.rs`が答える（§9.771・書き手はそこの1か所）。

@bp.post('/api/measurement/backup')
def backup():
 try:
  x=body({'id': str,'lotNo': str,'payload': any_,'equipment': str,'inspectionNo': str,
          'castingNo': str,'status': str,'codec': str,'created_by': str,'created_pc': str,
          'created_at': str,'updated_at_iso': str})
  required=['id','lotNo','payload'];missing=[k for k in required if not x.get(k)]
  if missing:return jsonify(error='必須項目不足: '+','.join(missing)),400
  # **書き込む先はその行の設備が決める**(§9.258)。設備ごとに1ファイルなので、
  # 1台の測定端末が触るファイルは原則1つ——同じファイルを2台が変えることが
  # 無くなり、クラウド同期でも壊れない。置き場が未設定ならMEAS_DB(今までどおり)。
  target=records_path_for(x.get('equipment',''),create=True)
  # 書くのは Rust の`records_store.rs`の1か所（§9.776）。**書く先は上で決めた**（設備フォルダ・置き場が未設定なら手元の
  # records.sqlite3）。入力を始めた人・端末は上書きしない(§9.180)——画面の値 → 前の行 → この端末、の順は口の中で決まる。
  # 直した人・端末も口が決める（本文の名乗り → この端末の人・この端末・§9.808）。
  records_door('/__core/records/save',{
   'path':str(target),'id':x['id'],'equipment':x.get('equipment',''),'lotNo':x.get('lotNo',''),
   'inspectionNo':x.get('inspectionNo',''),'castingNo':x.get('castingNo',''),'status':x.get('status','編集中'),
   'codec':x.get('codec','delimiter-v1'),'payload':x['payload'],
   'created_by':x.text('created_by'),'created_pc':x.text('created_pc'),'created_at':x.text('created_at'),
   # [更新時刻ISO]は**レコード自身の`updatedAt`**(§9.208 ⑤)。[更新日時]は口が押す現地時刻で、画面が持つUTCのISOとは物差しが違う。
   'updated_at_iso':x.text('updated_at_iso')[:40],
   **{k:x.get(k) for k in USER_KEYS if x.get(k)}})
  # 設備を後から入れ直した記録は、**前の設備のファイルに置き去りになる**。
  # 結合は記録IDごとに新しい方を採るので画面は正しいが、消さないと古い行が
  # 残り続ける。移した先(target)以外に同じ記録IDがあれば片付ける。
  for path,ids in records_paths_holding([x['id']]).items():
   if str(path)==str(target):continue
   try:
    records_door('/__core/records/delete',{'path':str(path),'ids':[x['id']]})
    # **書いた先は覚える**(§9.268)。写しから読むと、自分が消した行が
    # 写しの間隔ぶん残って見える。
    note_records_written(path)
   except Exception as e:
    app_logger().warning('設備を移した測定データ(%s)の置き去りを消せませんでした: %s',path,e)
  return jsonify(ok=True,direction='IndexedDB -> records.sqlite3',meas_path=str(target))
 except Exception as e:return jsonify(error=str(e)),500

@bp.post('/api/measurement/backup/delete')
def backup_delete():
 """端末内の測定データを削除したとき、バックアップ(records.sqlite3)からも消す。

 これが無かったため、データ一覧から削除しても[Web測定バックアップ]に行が
 残り続け、作業スケジュールの実績突合(§7.4)がその行を拾って「作業中
 (開始だけで終了が無い)」を出し続けていた。データ一覧には何も無いのに
 スケジュールにだけ作業中が並ぶ、という食い違いの原因(§9.52)。

 複数IDをまとめて渡せる。存在しないIDは無視して成功扱いにする
 (端末側の削除は既に済んでおり、ここで失敗にしても再送で解決しないため)。
 """
 try:
  x=body({'ids': any_, 'id': any_})
  ids=x.get('ids')
  if ids is None:
   one=x.get('id')
   ids=[one] if one else []
  ids=[str(i).strip() for i in ids if str(i or '').strip()]
  if not ids:return jsonify(error='削除対象IDがありません。'),400
  deleted=0
  # **持っているファイルだけを開く**(§9.258)。1つの記録は1つのファイルにしか
  # 無いので、全部へDELETEを流すと無関係な設備のファイルまでこの端末が
  # 書いたことになる。置き場が未設定なら今までどおりMEAS_DB 1本。
  holders=records_paths_holding(ids)
  for path,hit in holders.items():
   deleted+=int(records_door('/__core/records/delete',{'path':str(path),'ids':list(hit)}).get('deleted') or 0)
   # **書いた先は覚える**(§9.268)。以後この端末はここを実物から読む。
   note_records_written(path)
  return jsonify(ok=True,deleted=deleted,requested=len(ids))
 except Exception as e:return jsonify(error=str(e)),500
