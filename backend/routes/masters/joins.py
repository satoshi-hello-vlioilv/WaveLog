"""masters/joins.py: クエリ結合マスタ。

`masters.py`（73ルート・2,093行）から段へ分けた（§9.333、REVIEW 3-10）。
**Blueprintは`_base.py`の1つ**なので、URLも`_WRITE_ALLOWED_MODES`／
`_ENDPOINT_EXTRA_MODES`の鍵（`masters.<関数名>`）も1つも変わらない。
ロジックは移しただけ。
"""
from flask import jsonify
from ..common import api_guard
from ...db_access import DBS, connect, set_path_config
from ...access_mode import request_user_id
from ..body import body, any_
from ._base import bp
from ...repositories.master_repo import (
 query_join_save,
 query_join_delete,
)

# 既定の結合を解除する印（パス設定マスタ。'off'＝使わない）。**既定は on**——今まで何も設定せずに品質列が出ていた
# 現場の見え方を変えない。読むのは Rust の`query_join.rs`。
BUILTIN_QUALITY_SWITCH_KEY='builtin_quality_join'


# ========================================================================
# クエリ結合マスタ(§9.193): データソース同士を突合キーでつなぐ
# ------------------------------------------------------------------------
# ここは**書く口**だけ（登録・更新・削除・既定の結合の切り替え）。一覧と保存する前の
# 下見は Rust の`join_master.rs`（§9.786）、実際の突合は Rust の`query_join.rs`。
# ========================================================================
def _join_payload(x):
 # `useInSchedule`は**渡されなければ「使う」**(§9.365)。古い画面・古い網が
 # 送ってこなくても、既存の行の見え方が黙って変わらないようにする。
 sched=x.get('useInSchedule')
 return {'name':x.get('name'),'left':x.get('left'),'leftTable':x.get('leftTable'),
         'right':x.get('right'),'rightTable':x.get('rightTable'),
         'keys':x.get('keys'),'columns':x.get('columns'),'prefix':x.get('prefix'),
         'multi':x.get('multi'),'kind':x.get('kind'),'purpose':x.get('purpose'),
         'finishColumn':x.get('finishColumn'),
         # 送られなければ None＝今の値のまま（§9.595。古い画面が消さない）。
         'startColumn':x.get('startColumn'),'finishWhen':x.get('finishWhen'),
         # 持ち帰る値(§9.605)。送られなければ None＝今の値のまま。
         'take':x.get('take'),
         'useInSchedule':True if sched is None else bool(sched),
         'order':x.get('order'),'enabled':x.get('enabled')}

# 受け取る鍵は3つのルートで同じ（§9.330。鍵は必ず宣言する）。
_JOIN_BODY={'columns': any_, 'enabled': any_, 'finishColumn': any_, 'keys': any_,
            'kind': any_, 'left': any_, 'leftTable': any_, 'multi': any_, 'name': any_,
            'order': any_, 'prefix': any_, 'purpose': any_, 'right': any_,
            'rightTable': any_, 'useInSchedule': any_,
            'startColumn': any_, 'finishWhen': any_, 'take': any_}

@bp.post('/api/query-join-master')
@api_guard('クエリ結合の登録に失敗しました',bad=ValueError)
def query_join_master_register():
 x=body(_JOIN_BODY);uid=request_user_id(x)
 with connect(DBS['MASTER']['path'],False) as c:
  jid=query_join_save(c,_join_payload(x),uid)
 return jsonify(ok=True,id=jid,updated_by=uid,message='結合を登録しました。')

@bp.post('/api/query-join-master/update')
@api_guard('クエリ結合の保存に失敗しました',bad=ValueError)
def query_join_master_update():
 x=body(dict(_JOIN_BODY,id=any_));uid=request_user_id(x)
 jid=x.get('id')
 if jid is None or str(jid).strip()=='':return jsonify(error='更新対象IDがありません。'),400
 with connect(DBS['MASTER']['path'],False) as c:
  query_join_save(c,_join_payload(x),uid,jid=int(jid))
 return jsonify(ok=True,id=int(jid),updated_by=uid,message='結合を保存しました。')

@bp.post('/api/query-join-master/delete')
@api_guard('クエリ結合の削除に失敗しました')
def query_join_master_delete():
 x=body({'id': any_});uid=request_user_id(x)
 jid=x.get('id')
 if jid is None or str(jid).strip()=='':return jsonify(error='削除対象IDがありません。'),400
 with connect(DBS['MASTER']['path'],False) as c:
  n=query_join_delete(c,int(jid))
 return jsonify(ok=True,deleted=n,updated_by=uid,
                message='結合を削除しました。' if n else '対象が見つかりませんでした。')

@bp.post('/api/query-join-master/builtin')
@api_guard('既定の結合を切り替えられませんでした')
def query_join_master_builtin():
 """既定の品質データ結合を使う／使わない(§9.194、利用者の指示)。

 **解除してもエラーにしない**——足していた列が出なくなるだけで、その列を
 参照していた設定（列レイアウト・フィルタ）は「無い列」として静かに落ちる。
 保存先はパス設定マスタの1行なので、**再起動は要らない**。"""
 x=body({'enabled': any_});uid=request_user_id(x)
 on=x.get('enabled')
 on=(str(on).strip().lower() not in ('0','false','off','no','無効')) if on is not None else True
 with connect(DBS['MASTER']['path'],False) as c:
  set_path_config(c,BUILTIN_QUALITY_SWITCH_KEY,'' if on else 'off',uid)
 return jsonify(ok=True,enabled=on,updated_by=uid,
                message='既定の品質データ結合を使います。' if on
                        else '既定の品質データ結合を解除しました。品質の列は一覧に出なくなります。')
