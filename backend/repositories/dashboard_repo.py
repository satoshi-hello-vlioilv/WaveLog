"""dashboard_repo.py: ダッシュボードの組み（ダッシュボードマスタ）と設備グループ（設備グループマスタ）の置き場（§9.628）。

どちらも master.sqlite3 の1表（列は`TableDef`の1箇所）。中身の決まりは`backend/dashboard/layout.py`（組み）と
`backend/dashboard/equip_groups.py`（グループ）が持つ。**書くのは Rust の口**（`POST /__core/dashboard/write`・§9.752。
表を作るのも版の突き合わせも名前の重なりの検めもそちら）。ここは**読む**のと、口を呼ぶ1箇所だけ。

行の形（画面と中身の決まりが読む）: {id, rev, updated_at, updated_by, <列名>…}。版は書くたびに 1 つ上がり、直す・消すときに
画面が持っている版（base_rev）と違えば`Conflict`（ほかの PC が先に直した・§9.613 と同じ考え方）。
"""
import json

from .. import core_call
from .table_def import TableDef

DASHBOARD = TableDef('ダッシュボードマスタ', 'ダッシュボードID',
                     (('名前', 'TEXT'), ('元', 'TEXT'), ('範囲', 'TEXT'), ('ログインID', 'TEXT'), ('標準', 'TEXT'),
                      ('中身', 'TEXT'), ('備考', 'TEXT'), ('版', 'INTEGER')), order_by='[ダッシュボードID]')
EQUIP_GROUP = TableDef('設備グループマスタ', 'グループID',
                       (('名称', 'TEXT'), ('まとめ方', 'TEXT'), ('設備', 'TEXT'), ('ルール', 'TEXT'), ('表示順', 'INTEGER'),
                        ('備考', 'TEXT'), ('版', 'INTEGER')), order_by='[表示順],[グループID]')


class Conflict(Exception):
 """画面が持っている版が今の版と違う（ほかの PC が先に直した・消した）。row は今の行（消えていれば None）"""

 def __init__(self, row):
  super().__init__('ほかの PC が先に直しました。読み直してから、もう一度直してください。')
  self.row = row


class NotFound(LookupError):
 pass


class Refused(ValueError):
 """口が断った（決まりに合わない・名前が重なる）。理由の字は口が言う"""


class Unavailable(RuntimeError):
 """口を呼べない（Rust の入口が無い・答えが読めない）"""


_NAMES = {DASHBOARD.table: 'dash', EQUIP_GROUP.table: 'group'}


def door(body):
 """書く口を呼ぶ。成功なら答え（`{ok:true,…}`）・失敗は種類ごとの例外（`Refused`・`Conflict`・`NotFound`・`Unavailable`）"""
 try:
  status, _h, raw = core_call.call('POST', '/__core/dashboard/write', body=json.dumps(body, ensure_ascii=False).encode('utf-8'),
                                   headers={'Content-Type': 'application/json'}, timeout=60.0)
  out = json.loads(raw.decode('utf-8'))
 except (core_call.CoreUnavailable, ValueError) as e:
  raise Unavailable(f'ダッシュボードの書き込み口（Rust）を呼べません: {e}') from e
 if status != 200 or not isinstance(out, dict):
  raise Unavailable(f'ダッシュボードの書き込み口の答えが読めません（{status}）')
 if out.get('ok'):
  return out
 kind, msg = out.get('kind'), str(out.get('error') or '')
 if kind == 'conflict':
  raise Conflict(out.get('current'))
 if kind == 'notfound':
  raise NotFound(msg)
 if kind == 'layout':
  raise Refused(msg)
 raise Unavailable(msg or 'ダッシュボードの書き込み口が失敗しました。')


def _view(t, d):
 """表の行 → 中身の決まりが読む形（id・rev・updated_at・updated_by）"""
 out = {k: ('' if v is None else v) for k, v in d.items() if k not in (t.key, '版', '登録者ID', '更新者ID', '登録日時', '更新日時')}
 out.update(id=d[t.key], rev=int(d.get('版') or 1), updated_at=str(d.get('更新日時') or ''),
            updated_by={'id': d.get('更新者ID') or ''} if d.get('更新者ID') else {})
 for k in ('標準', '表示順'):
  if k in out:
   out[k] = '' if out[k] in (None, '') else str(out[k])
 return out


def rows(c, t):
 return [_view(t, d) for d in t.fetch(c)]


def _find(c, t, item_id):
 d = t.get(c, item_id)
 return _view(t, d) if d else None


def get(c, t, item_id):
 return _find(c, t, item_id) if t.exists(c) else None


def create(c, t, data, uid):
 return door({'op': 'create', 'table': _NAMES[t.table], 'data': data, 'uid': uid})['id']


def update(c, t, item_id, data, uid, base_rev=None):
 return door({'op': 'update', 'table': _NAMES[t.table], 'id': item_id, 'data': data, 'uid': uid, 'baseRev': base_rev})['id']


def delete(c, t, item_id, base_rev=None):
 return bool(door({'op': 'delete', 'table': _NAMES[t.table], 'id': item_id, 'baseRev': base_rev})['deleted'])


def write(kind, item_id, data, uid, base_rev=None):
 """名前・標準・名称の重なりの検めまで口が持つ書き方（kind: dash｜group）。→ 書いた行の ID"""
 return door({'op': f'{kind}_write', 'id': item_id, 'data': data, 'uid': uid, 'baseRev': base_rev})['id']
