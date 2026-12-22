"""masters/equipment.py: 設備マスタ。

`masters.py`（73ルート・2,093行）から段へ分けた（§9.333、REVIEW 3-10）。
**Blueprintは`_base.py`の1つ**なので、URLも`_WRITE_ALLOWED_MODES`／
`_ENDPOINT_EXTRA_MODES`の鍵（`masters.<関数名>`）も1つも変わらない。
ロジックは移しただけ。
"""
from flask import jsonify
from ..common import api_guard
from ...db_access import DBS, connect
from ...access_mode import request_user_id
from ..body import body, any_
from ... import schedule_calc
from ._base import bp
from ...repositories.master_repo import ensure_equipment_master_table, equipment_door, field_reorder_terminal_count


# 一覧（GET /api/equipment-master）・登録・更新は Rust の`equipment_master.rs`が答える（§9.754・§9.782）。
# ここに残すのは、共有の予定にその設備が残っていないかを確かめてから口へ頼む削除だけ。
@bp.post('/api/equipment-master/delete')
@api_guard('設備マスタ削除失敗')
def equipment_master_delete():
 x=body({'force': any_, 'id': any_});eid=x.get('id');uid=request_user_id(x);force=x.flag('force')
 if eid is None:return jsonify(error='削除対象IDがありません。'),400
 path=DBS['MASTER']['path']
 with connect(path,False) as c:
  ensure_equipment_master_table(c);cur=c.cursor()
  cur.execute('SELECT [設備名] FROM [設備マスタ] WHERE [設備ID]=?',[eid]);row=cur.fetchone();name=str(row[0]).strip() if row and row[0] else ''
  # docs/SCHEDULE_MODE_DESIGN.md §5.0.1: まず拒否して内訳を提示し、
  # 利用者が再確認のうえforce:trueで再送した場合のみ実際に削除する。
  # スケジュール側の参照はDBへ一切書き込まない読み取り専用の確認のみ
  # (削除してもスケジュール側のデータは履歴として残る)。
  references_check_failed=False
  if name and not force:
   references=schedule_calc.equipment_reference_counts(name)
   if references is None:
    # 共有ファイルの取得自体に失敗(Box未接続等)。確認できないだけで、
    # 削除自体をブロックする理由にはしない(§5.0.1)。
    references_check_failed=True
   else:
    references['fieldReorderTerminals']=field_reorder_terminal_count(c,name)
    if any(v>0 for v in references.values()):
     return jsonify(error='この設備には関連するスケジュールデータがあります。',
                     code='schedule_references_exist',references=references),409
  # 物理削除ではなく無効化し、履歴を残す。**書くのは Rust の口**（§9.754）——無効化と、オペレータ設備の割当から外す片付けまで。
  if equipment_door(c,{'op':'delete','id':eid,'uid':uid}) is None:
   return jsonify(error='設備マスタの書く口に届きません。'),503
 return jsonify(ok=True,id=eid,updated_by=uid,referencesCheckFailed=references_check_failed)
