"""masters/dashboard.py: ダッシュボード（§9.628。LotScope のグリッドのパネルの移植）の API のうち、**数える側と設備グループ**。

パネルの数は`backend/dashboard/answer.py`（集計）と`ops.py`（稼働・ABC 分析）。ここは受け付けて形を返すだけ。
組み・セット・外した組み込みの口（`/api/dashboards`・`/api/dashboard-sets`・`/api/dashboards-hidden`）は Rust（`dash_store.rs`・§9.795）。

書いてよいか: 設備グループは現場のマスタ（マスタ編集の段が掛かる）。
読むだけの POST（パネルの数・列の札）は`_READ_ONLY_POST_ENDPOINTS`・`NON_MASTER_ENDPOINTS`に載せる（錠を取らない・どのモードでも）。
"""
from datetime import datetime

from flask import current_app, jsonify, request

from ...access_mode import current_login_id
from ...db_access import DBS, connect
from ...repositories import dashboard_repo as repo
from ...dashboard import answer, equip_groups, layout, ops, pivot, sources, store
from ..body import any_, body
from ._base import bp


def _read(fn):
 with connect(DBS['MASTER']['path'], False) as c:
  return fn(c)


def _call(fn, ok_status=200, after=None):
 """書く口の共通: 決まりに合わなければ 400・ほかの PC が先に直したら 409（今の行）・見つからなければ 404。
    after(書いた答え) … 確定して接続を閉じてから作る答え（数えるために別の接続を開くもの。書いている最中に開くと錠を待つ）"""
 try:
  with connect(DBS['MASTER']['path'], False) as c:
   out = fn(c)
  answer.forget()
  return jsonify(after(out) if after else out), ok_status
 except repo.Conflict as e:
  return jsonify(error=str(e), current=e.row), 409
 except repo.NotFound as e:
  return jsonify(error=str(e)), 404
 except repo.Unavailable as e:
  return jsonify(error=str(e)), 503
 except (layout.LayoutError, equip_groups.GroupError, ValueError) as e:
  return jsonify(error=str(e)), 400


def _base_rev(x):
 v = x.get('base_rev') if x.get('base_rev') is not None else request.args.get('base_rev')
 try:
  return int(v) if v not in (None, '') else None
 except (TypeError, ValueError):
  return None


# ---------------------------------------------------------------- パネルの数・列の札・元の並び
def _ctx():
 """いま（網は DASHBOARD_NOW で検証用のデータの日に合わせる）と設備グループの行"""
 return answer.Context(current_app.config.get('DASHBOARD_NOW') or datetime.now(), _read(store.group_rows))


@bp.post('/api/dashboard/query')
def dashboard_query():
 """1枚のパネルの数（本文 {panel}）。答えは集計表と同じ形。合わせた表は {groups, equipOrder, now}・稼働と ABC は設備ごとの答え"""
 x = body({'panel': any_}, silent=True)
 try:
  p = layout.clean_panel(x.get('panel') or {}, 0, layout.ROWS_MAX)
 except layout.LayoutError as e:
  return jsonify(error=str(e)), 400
 ctx = _ctx()
 if p['visual'] == 'board':
  return jsonify(answer.board_answer(p, ctx))
 a = (ops.ops_answer(p, ctx) if p['visual'] in layout.OPS_VISUALS else answer.link_answer(p, ctx) if p.get('link')
      else answer.split_answer(p, ctx))
 if 'status' in a and 'cells' not in a and 'equips' not in a:
  return jsonify(error=a['error'], kind=a.get('kind') or 'error'), a['status']
 return jsonify(a)


@bp.post('/api/dashboard/fields')
def dashboard_fields():
 """パネルを組む所の左のカラムの札（source・equips・calc）: 列ごとの手がかりと特別な段（設備・設備グループ・作業日・直）"""
 x = body({'source': any_, 'equips': any_, 'calc': any_}, silent=True)
 try:
  return jsonify(answer.fields(str(x.get('source') or ''), x.get('equips') if isinstance(x.get('equips'), list) else None,
                               layout.clean_calc(x.get('calc'))))
 except sources.SourceFail as f:
  return jsonify(error=f.error, kind=f.kind), f.status


@bp.get('/api/dashboard/sources')
def dashboard_sources():
 """パネルに使える元の並び・期間の種類・設備グループのまとめ方・役割 → 元の鍵（組み込みの role: を名前で言うため）"""
 rows = _read(store.group_rows)
 return jsonify(items=sources.source_items(), periods=pivot.PERIODS, egroupSets=equip_groups.sets(rows), roles=sources.role_sources(),
                mine=layout.MINE)


@bp.get('/api/dashboard/equip-tree')
def dashboard_equip_tree():
 """スライサーの設備: 実際に出てくる設備と、設備グループのまとめ方ごとの入り方"""
 ctx = _ctx()
 names = [x['name'] for x in answer.equipment_seen(ctx)]
 return jsonify(names=names, sets=answer.equip_tree(names, ctx.group_rows))


# ---------------------------------------------------------------- 設備グループ（現場のマスタ）
def _group_listing(extra=None):
 """設備グループの一覧（実際に出てくる設備を数えるので、書き込みの接続の外で作る）"""
 rows = _read(store.group_rows)
 seen = answer.equipment_seen(answer.Context(datetime.now(), rows))
 return {**_read(lambda c: store.group_listing(c, seen)), **(extra or {})}


_GROUP_SPEC = {'id': any_, 'user_id': any_, 'name': any_, 'set': any_, 'equipment': any_, 'rules': any_, 'rulesText': any_, 'except': any_,
               'order': any_, 'note': any_, 'base_rev': any_}
_GROUP_META = ('id', 'user_id', 'base_rev')


def _group_id(x):
 try:
  return int(x.get('id'))
 except (TypeError, ValueError):
  raise ValueError('直す・消す設備グループ（id）がありません。') from None


@bp.get('/api/masters/equipgroups')
def equipgroups_list():
 """設備グループの一覧（まとめ方ごと）・選べる設備"""
 return jsonify(_group_listing())


@bp.post('/api/masters/equipgroups')
def equipgroups_create():
 x = body(_GROUP_SPEC)
 return _call(lambda c: store.group_create(c, current_login_id(), {k: v for k, v in x.raw.items() if k not in _GROUP_META}), 201, after=lambda new: _group_listing({'created': new}))


@bp.post('/api/masters/equipgroups/update')
def equipgroups_update():
 """マスタ管理の約束（§9.82: 直すのは /update・id は本文）"""
 x = body(_GROUP_SPEC)
 return _call(lambda c: store.group_update(c, current_login_id(), _group_id(x), {k: v for k, v in x.raw.items() if k not in _GROUP_META}, _base_rev(x)),
              after=lambda _: _group_listing())


@bp.post('/api/masters/equipgroups/delete')
def equipgroups_delete():
 x = body({'id': any_, 'user_id': any_, 'base_rev': any_})
 return _call(lambda c: repo.delete(_group_id(x), _base_rev(x)), after=lambda _: _group_listing())
