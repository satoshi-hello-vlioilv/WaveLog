"""store.py: 設備グループ（`設備グループマスタ`）を読む・書く口を呼ぶ（§9.628）。中身の決まりは`equip_groups.py`。

ダッシュボードの組み・セット・外した組み込みは Rust（`desktop/core/src/dash_store.rs`・§9.795）。
"""
from ..repositories import dashboard_repo as repo
from ..textnorm import normalize_equipment_name as normalize_part
from . import equip_groups

GROUP = repo.EQUIP_GROUP


# ---------------------------------------------------------------- 設備グループ
def group_rows(c):
 return repo.rows(c, GROUP) if GROUP.exists(c) else []


def group_create(c, uid, body):
 """名称の重なりの検め・表示順の自動（既存の最大＋10）は書く口（Rust）が持つ。→ 新しい ID"""
 return repo.write(None, equip_groups.clean_row(body), uid)


def group_update(c, uid, item_id, body, base_rev):
 repo.write(item_id, equip_groups.clean_row(body, partial=True), uid, base_rev)


def group_listing(c, seen):
 """一覧。選べる設備（equipments）は実際に出てくる設備すべて（seen）＋グループに書いてある名前。グループごとに、いま当てはまる設備（matched）"""
 rows = group_rows(c)
 items = [equip_groups.view(r) for r in equip_groups.ordered(rows)]
 names = [x['name'] for x in seen]
 have = {normalize_part(n) for n in names}
 for n in (n for x in items for n in x['equipment']):
  if normalize_part(n) not in have:
   have.add(normalize_part(n))
   names.append(n)
   seen.append({'name': n, 'from': [], 'n': 0})
 for x in items:
  x['matched'] = equip_groups.members_in(x, names)
 grouped = equip_groups.sets(rows)
 for st in grouped:
  for g in st['groups']:
   g['matched'] = equip_groups.members_in(g, names)
 return {'items': items, 'sets': grouped, 'equipments': names, 'seen': seen, 'ruleOps': equip_groups.RULE_OPS}
