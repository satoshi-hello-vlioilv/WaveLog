"""masters/access.py: アクセス権限マスタ。

`masters.py`（73ルート・2,093行）から段へ分けた（§9.333、REVIEW 3-10）。
**Blueprintは`_base.py`の1つ**なので、URLも`_WRITE_ALLOWED_MODES`／
`_ENDPOINT_EXTRA_MODES`の鍵（`masters.<関数名>`）も1つも変わらない。
ロジックは移しただけ。
"""
from flask import jsonify
from ..common import api_guard
from ...db_access import DBS, connect, tables
from ...access_mode import request_user_id
from ..body import body, any_
from ._base import bp
from ...repositories.master_repo import (
 ACCESS_PERMISSION_TABLE,
 ensure_access_permission_table,
 access_door,
 access_permission_master_rows,
 ROLES as PERMISSION_ROLES,
 permission_capabilities,
 permission_cap_defs,
 permission_watch,
 normalize_role,
 MASTER_EDIT_LEVELS,
 normalize_master_edit,
 master_edit_effective,
 master_edit_options,
 COLUMN_EDIT_LEVELS,
 normalize_column_edit,
 has_admin_role_row,
)


# ========================================================================
# アクセス権限マスタ（ログインID×PC名で編集可否を管理。閲覧モードの判定は
# backend/access_mode.pyが使う。ここではCRUD APIのみを提供する）
# ========================================================================
@bp.get('/api/access-permission-master')
def access_permission_master_list():
 try:
  path=DBS['MASTER']['path']
  with connect(path,False) as c:
   before=ACCESS_PERMISSION_TABLE in tables(c);ensure_access_permission_table(c);rows=access_permission_master_rows(c)
   # canSchedule/canFieldReorderもcanEditと同じ文字列表記('可'/'不可')で返す
   # (マスタ管理モーダルの汎用select編集フォームが、編集時にediting[f.k]の
   # 値とoptionsの文字列を突き合わせて選択状態を復元するため、真偽値のままだと
   # 一致せず選択が復元されない)。
   items=[{'id':r[0],'loginId':str(r[1] or '').strip(),'pcName':str(r[2] or '').strip(),'canEdit':'編集可' if bool(r[3]) else '閲覧のみ','order':r[4] or 0,'active':True,'updated_at':r[6].isoformat() if r[6] else None,'updated_by':(str(r[7]).strip() if len(r)>7 and r[7] else ''),'canSchedule':'可' if (len(r)>8 and bool(r[8])) else '不可','canFieldReorder':'可' if (len(r)>9 and bool(r[9])) else '不可','fieldReorderEquipment':(str(r[10]).strip() if len(r)>10 and r[10] else ''),
            # 権限区分（§9.272）。**知らない綴りは既定へ寄せて返す**——選択欄の
            # 候補と一致しないと、編集を開いたときに選択が復元されない。
            'role':normalize_role(r[11] if len(r)>11 else ''),
            # マスタ編集（§9.322）。**保存値と効いている段の両方を返す**——
            # 区分の上限で頭打ちになっている行は、画面が理由を書けるようにする。
            'masterEdit':normalize_master_edit(r[12] if len(r)>12 else ''),
            'masterEditEffective':master_edit_effective(normalize_role(r[11] if len(r)>11 else ''),
                                                        r[12] if len(r)>12 else ''),
            # 表示列の編集（§9.512）。知らない綴りは既定へ寄せて返す（選択の復元）。
            'columnEdit':normalize_column_edit(r[13] if len(r)>13 else '')} for r in rows]
   # **区分ごとに選べる段はサーバーが答える**（§9.163）——画面へ上限の表を
   # 写すと、上限を1つ直したときに片方だけ古い約束のまま残る。
   # この端末ができること（§9.538）。**判定はサーバーの1箇所**——行を開く・見張りのタブはこれを読むだけ。
   for it in items:
    it['caps']=permission_capabilities(it['role'],it['masterEdit'],it['columnEdit'],it['canEdit']=='編集可',
                                       it['canSchedule']=='可',it['canFieldReorder']=='可',it['fieldReorderEquipment'])
   watch=permission_watch([it['caps'] for it in items])
   caps={role:master_edit_options(role) for role in PERMISSION_ROLES}
   bootstrap=not has_admin_role_row(c)
  return jsonify(ok=True,items=items,table=ACCESS_PERMISSION_TABLE,created=not before,empty=len(items)==0,master_path=str(path),
                 roles=list(PERMISSION_ROLES),masterEditLevels=list(MASTER_EDIT_LEVELS),
                 columnEditLevels=list(COLUMN_EDIT_LEVELS),
                 masterEditByRole=caps,
                 capDefs=permission_cap_defs(),capWatch=watch,
                 # まだ管理者（一般ユーザーより上位）が1人も居ない状態か。
                 # 画面は「最初の1人はいま作れます」と書ける（§4）。
                 roleBootstrap=bootstrap)
 except Exception as e:return jsonify(error=f'アクセス権限マスタ読込失敗: {e}',master_path=str(DBS['MASTER']['path'])),500

def _door(op,x,uid):
 """書く口へ頼む（§9.764）。**頼んだ端末は中継なら依頼元**（`current_login_id()`・`current_pc_name()`）。
 戻りは（状態コード, 本文）。口に届かなければ500。"""
 from ...access_mode import current_login_id,current_pc_name
 with connect(DBS['MASTER']['path'],False) as c:
  out=access_door(c,{'op':op,'uid':uid,'actor_login':current_login_id(),'actor_pc':current_pc_name(),'x':dict(x)})
 if not isinstance(out,dict) or not isinstance(out.get('result'),dict):
  raise RuntimeError('書く口（Rust）に届きませんでした。')
 return out['result']['status'],out['result']['body']

_KEYS={'canEdit': any_, 'canFieldReorder': any_, 'canSchedule': any_, 'columnEdit': any_,
       'fieldReorderEquipment': any_, 'loginId': any_, 'masterEdit': any_, 'pcName': any_, 'role': any_}

def _answer(op,spec,fail):
 try:
  x=body(spec);uid=request_user_id(x)
  status,out=_door(op,x.raw,uid)
  return jsonify(out),status
 except Exception as e:return jsonify(error=f'{fail}: {e}',master_path=str(DBS['MASTER']['path'])),500

@bp.post('/api/access-permission-master')
def access_permission_master_register():
 return _answer('register',_KEYS,'アクセス権限マスタ登録失敗')

@bp.post('/api/access-permission-master/update')
def access_permission_master_update():
 return _answer('update',{**_KEYS,'id': any_},'アクセス権限マスタ更新失敗')

@bp.post('/api/access-permission-master/delete')
@api_guard('アクセス権限マスタ削除失敗')
def access_permission_master_delete():
 x=body({'id': any_});uid=request_user_id(x)
 status,out=_door('delete',x.raw,uid)
 return jsonify(out),status
