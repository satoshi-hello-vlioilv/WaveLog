"""masters/choice_link.py: 選択肢リンクマスタ。

`masters.py`（73ルート・2,093行）から段へ分けた（§9.333、REVIEW 3-10）。
**Blueprintは`_base.py`の1つ**なので、URLも`_WRITE_ALLOWED_MODES`／
`_ENDPOINT_EXTRA_MODES`の鍵（`masters.<関数名>`）も1つも変わらない。
ロジックは移しただけ。
"""
from flask import jsonify
from ..common import api_guard
from ._base import bp, _op_read


# ---------------------------------------------------------------------
# 選択肢リンクマスタ（§9.306）。汎用CRUDの4本セット。
# **語彙（まとまりの一覧）と判定はサーバーが答える**（§9.163）——盤は
# 返ってきた木を描くだけで、1段だけの規則を画面に書き写さない。
# ---------------------------------------------------------------------
@bp.get('/api/choice-link-master')
@api_guard('選択肢リンクマスタの読込に失敗しました')
def choice_link_list():
 from ...repositories import operation_repo as op
 def fn(c):
  links=op.choice_links(c,True)
  names=op.choice_names(c)
  child_of={x['child'] for x in links}
  parent_of={x['parent'] for x in links}
  rows=[]
  for x in links:
   rows.append({**x,
                # **件数はサーバーが数える**（盤で数え直さない）。
                'parentCount':len(op.choice_values(c,x['parent'])),
                'childCount':len(op.choice_values(c,x['child']))})
  return {'items':rows,'names':names,
          # **繋げるかどうかもサーバーが答える**——1段だけの規則は
          # Rust の`choice_link::upsert()`が持っているので、盤は理由を出すだけ。
          'groups':[{'name':n,'isChild':n in child_of,'isParent':n in parent_of,
                     'count':len(op.choice_values(c,n))} for n in names]}
 return jsonify(ok=True,**_op_read(fn))

# 書く3つの POST（登録・更新・削除）は Rust の`choice_link.rs`が答える（§9.746・`routes::ROUTES`）。
# 1段だけの規則と断りの文もそこが持つ。ここに残すのは読む GET だけ。
