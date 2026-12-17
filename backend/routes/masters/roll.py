"""masters/roll.py: ロールマスタ。

`masters.py`（73ルート・2,093行）から段へ分けた（§9.333、REVIEW 3-10）。
**Blueprintは`_base.py`の1つ**なので、URLも`_WRITE_ALLOWED_MODES`／
`_ENDPOINT_EXTRA_MODES`の鍵（`masters.<関数名>`）も1つも変わらない。
ロジックは移しただけ。
"""
from flask import request, jsonify
from ..common import api_guard
from ._base import bp, _op_read


# ========================================================================
# ロールマスタ(§9.239 ⑥、利用者の指示)
#  - 「欠陥のピッチから当設備のロールを判定する」ための諸元。
#  - 設備は**設備停止マスタと同じ書式**('A' / 'A,B,C' / '*')で、判定は
#    schedule_repo.stop_equipment_* の1箇所を借りる（新しい照合を書かない）。
#  - 語彙（入出位置・接触面・駆動方式）は**サーバーだけが持つ**（§9.163）。
#    画面へ写すと、増やしたときに2箇所直すことになる。
# ========================================================================
@bp.get('/api/roll-master')
@api_guard('ロールマスタの読込に失敗しました')
def roll_master_list():
 from ...repositories import roll_repo as rr
 eq=str(request.args.get('equipment') or '').strip()
 def fn(c):
  items=rr.rolls_for_equipment(c,eq) if eq else rr.roll_rows(c,True)
  return {'items':items,
          'entryPositions':list(rr.ENTRY_POSITIONS),
          'contactFaces':list(rr.CONTACT_FACES),
          'driveKinds':list(rr.DRIVE_KINDS),
          # **1本を見分ける列はサーバーが答える**（§9.163／§9.257 ③）。
          # 画面へ書き写すと、鍵を1つ足したときに2箇所直すことになる
          # ——実際にこの一覧は (設備,名前) → +接触面 → +径・備考 と
          # 2度広がっている。
          'keyLabels':list(rr.KEY_LABELS),
          'equipments':rr.equipments(c)}
 return jsonify(ok=True,equipment=eq,**_op_read(fn))

# 書く5つの POST（登録・更新・取り込み・全削除・削除）は Rust の`roll.rs`が答える（§9.747・`routes::ROUTES`）。
# 鍵・断りの文・Excel の取り込みもそこが持つ。ここに残すのは読む GET（一覧・書き出し）だけ。

# ---- Excel の持ち出し・取り込み（§9.240、利用者の指示） ----
# **書き出しはGET（バイナリ）**。既存の唯一の前例（`logs.py`の
# `download_log`）と同じ`send_file`の作法に合わせる。
@bp.get('/api/roll-master/export')
@api_guard('ロールマスタの書き出しに失敗しました')
def roll_master_export():
 from ...repositories import roll_repo as rr
 eq=str(request.args.get('equipment') or '').strip()
 data=_op_read(lambda c:rr.export_bytes(c,eq))
 import time
 stamp=time.strftime('%Y%m%d-%H%M%S')
 name=('ロールマスタ_%s_%s.xlsx'%(eq,stamp)) if eq else ('ロールマスタ_%s.xlsx'%stamp)
 from flask import send_file
 import io
 return send_file(io.BytesIO(data),as_attachment=True,download_name=name,
                  mimetype='application/vnd.openxmlformats-officedocument.spreadsheetml.sheet')
