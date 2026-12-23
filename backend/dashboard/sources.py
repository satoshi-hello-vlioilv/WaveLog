"""sources.py: ダッシュボードのパネルが数える元（§9.628）。元の鍵 → 数えるファイルの並び（`pivot.Part`）。

元の鍵（パネルの`source`）は4つの形:
    src:<キー>  … データソースマスタの1行（仕掛・品質・実績・その他）。読むのは写し（`db_access.cfg()`・共有は直接読まない）。
                  設備ごとのファイル（ファイル名の型・§9.595）は設備ごとに1つずつ（`cfg_for()`）
    role:<役割> … 役割（仕掛・品質・実績）を担うデータソース。組み込みのダッシュボードはこれで書く（キーを変えても同じ表が開く）
    rec         … 測定データ（作業の記録）。測定実績の一覧と同じ行を、設備ごとの表へ写して数える
    plan        … 作業予定。作業スケジュールと同じ行を、設備ごとの表へ写して数える（どちらも写しを作るのは Rust の`dash_material.rs`）
rec と plan は設備ごとの表＝LotScope の作業実績と同じ形（作業日・直・設備の段が使える。作業日と直は勤務体系の1箇所）。

設備の段（@equip）: 設備ごとのファイル・表は1つの設備。1つの表のデータソースは、設備の列（`EQUIP_COLUMNS`の最初に在る列）の値を
`EquipmentMatcher`で設備マスタの名前へそろえる（残仕掛設備ｺｰｽは「次の設備」なので前方一致）。
"""
from .. import db_access
from ..core_call import CoreUnavailable, core_op
from ..quiet import quiet
from ..repositories import master_repo as mr
from ..repositories import schedule_repo as sr
from ..sqlite_io import cols, connect, tables
from ..textnorm import normalize_equipment_name as normalize_part
from . import pivot
from .layout import MINE
from .equip_match import EquipmentMatcher
from .shifts import Clock

REC, PLAN = 'rec', 'plan'
REC_NAME, PLAN_NAME = '測定データ', '作業予定'
# 役割 → その役割を担うデータソースのキー（答えは db_access の1箇所・§9.87）
ROLE_KEYS = {db_access.PURPOSE_WORK: db_access.WORK_DB_KEY, db_access.PURPOSE_QUALITY: db_access.QUALITY_DB_KEY,
             db_access.PURPOSE_ACTUAL: db_access.ACTUAL_DB_KEY}
# 1つの表のデータソースで設備を見分ける列（先に在る物）と取り出し方
EQUIP_COLUMNS = (('設備名', 'そのまま'), ('設備', 'そのまま'), ('BOX設計_設備名', 'そのまま'),
                 ('残仕掛設備ｺｰｽ', '前方一致'), ('残仕掛設備コース', '前方一致'), ('ZANMC', '前方一致'))
REC_START, PLAN_START = '作業開始', '予定開始'


class SourceFail(Exception):
 """数える元を用意できない（理由・種類・状態コード）。kind=copying は写し終えたら読み直す。"""

 def __init__(self, error, kind='error', status=503):
  super().__init__(error)
  self.error, self.kind, self.status = error, kind, status

 def answer(self):
  return {'error': self.error, 'kind': self.kind, 'status': self.status}


# ---------------------------------------------------------------- 設備の名前・勤務体系
def equipment_names():
 """設備マスタの有効な設備（表示順）。設備の列の値をこの名前へそろえる"""
 try:
  with connect(db_access.DBS['MASTER']['path'], False) as mc:
   return [str(r[1]).strip() for r in mr.equipment_master_rows(mc) if str(r[1] or '').strip()]
 except Exception as e:
  quiet('設備マスタを読めない（設備の列の値をそのまま設備名にする）', e)
  return []


def clocks(names):
 """設備ごとの作業日・直の決め方（勤務体系マスタ。設備の体系が無ければ全設備の既定）"""
 out = {}
 try:
  with sr.config_master_conn() as mc:
   base = sr.shift_rows(mc, '')
   for n in names:
    out[n] = Clock(sr.shift_rows(mc, n) or base)
 except Exception as e:
  quiet('勤務体系を読めない（作業日は暦の日・直は「直の外」で数える）', e)
 return {n: out.get(n) or Clock([]) for n in names}


# ---------------------------------------------------------------- データソース（src:・role:）
def _src_key(source):
 """元の鍵 → データソースのキー（role: は役割を担うキー）。分からなければ空"""
 if source.startswith('src:'):
  return source[4:]
 if source.startswith('role:'):
  return ROLE_KEYS.get(source[5:]) or ''
 return ''


def _readable():
 return {k: v for k, v in db_access.DBS.items() if v.get('role') == 'readonly'}


def _equip_spec(path, table):
 """1つの表のデータソースの設備の段の決め方（設備の列が無ければ None）"""
 try:
  with pivot.connect_ro(path) as c:
   t = table if table in tables(c) else pivot.pick_table(tables(c), table)
   have = set(cols(c, t)) if t else set()
 except Exception as e:
  quiet('表の列を読めない（設備の段は使えないものとして続ける）', e)
  return None
 hit = next(((col, mode) for col, mode in EQUIP_COLUMNS if col in have), None)
 return {'column': hit[0], 'match': EquipmentMatcher(equipment_names(), hit[1])} if hit else None


def _copy_fail(e):
 return SourceFail(str(e), 'copying', 503)


def _src_parts(key, equips):
 entry = db_access.DBS.get(key)
 if not entry or entry.get('role') != 'readonly':
  raise SourceFail(f'データソース「{key}」がありません（マスタ管理 > データソースのキーを確かめてください）。', 'unknown', 404)
 name = entry.get('label') or key
 if not entry.get('pattern'):
  try:
   c = db_access.cfg(key)
  except db_access.NotCopiedYet as e:
   raise _copy_fail(e) from None
  return [pivot.Part(c['path'], preferred_table=entry.get('preferred') or '', equip=_equip_spec(c['path'], entry.get('preferred') or ''),
                     name=name)], [], name
 files = db_access.pattern_files(key)
 pick = {normalize_part(x) for x in equips or []}
 parts, failed, copying = [], [], None
 for k, (eq, _remote) in files.items():
  if pick and k not in pick:
   continue
  try:
   c = db_access.cfg_for(key, eq)
  except db_access.NotCopiedYet as e:
   copying = copying or e
   failed.append({'name': eq, 'error': str(e), 'kind': 'copying'})
   continue
  except Exception as e:
   failed.append({'name': eq, 'error': str(e), 'kind': 'error'})
   continue
  parts.append(pivot.Part(c['path'], preferred_table=entry.get('preferred') or '', equip={'name': eq}, name=eq))
 if not parts:
  if copying:
   raise _copy_fail(copying)
  raise SourceFail(db_access.no_pattern_file_text(key), 'unknown', 404)
 return parts, failed, name


# ---------------------------------------------------------------- 写して数える元（rec・plan）
def _material(kind):
 """kind の写し（設備ごとの表を持つ sqlite）→ (ファイル, [(設備, 表)])。作るのは Rust の`dash_material.rs`の1か所（§9.794・材料が同じなら作らない）"""
 try:
  got = core_op('/__core/dashboard/material', {'kind': kind})
 except (CoreUnavailable, ValueError) as e:
  raise SourceFail(str(e), 'error', 503) from None
 if got.get('fail'):
  f = got['fail']
  raise SourceFail(f['error'], f['kind'], f['status'])
 return got['path'], [(eq, t) for eq, t in got['tables']]


def _work_parts(kind, start, equips, basis):
 path, tables_ = _material(kind)
 pick = {normalize_part(x) for x in equips or []}
 tables_ = [(eq, t) for eq, t in tables_ if not pick or normalize_part(eq) in pick]
 if not tables_:
  what = '測定データ（作業の記録）' if kind == REC else '作業予定'
  raise SourceFail(f'数える{what}がありません。', 'unknown', 404)
 cl = clocks([eq for eq, _t in tables_])
 return [pivot.Part(path, table=t, preferred_table=t, work={'clock': cl[eq], 'basis': basis, 'start': start}, equip={'name': eq}, name=eq)
         for eq, t in tables_]


# 所要時間（分）の列。数えた値（合計・平均・最大…）も分なので、画面は端末の時間の書き方（WL.duration）で書く（前の稼働状況と同じ・§9.628）
MINUTE_COLUMNS = frozenset({'作業時間（分）', '見積（分）', '経過（分）', '遅れ（分）'})
MINUTE_AGGS = frozenset({'sum', 'avg', 'min', 'max', 'median', 'q1', 'q3', 'iqr', 'range', 'sd', 'mode', 'pct'})


def minutes_of(m):
 """値（measure）が所要時間（分）か: 分の列を、分のまま返す集計で数えたとき（件数・割合などの表し方は分でない）"""
 return m.get('column') in MINUTE_COLUMNS and m.get('agg') in MINUTE_AGGS and not m.get('show')


# 写しの列の名前（ops が読む物だけ。列の顔ぶれは Rust の`dash_material.rs`）
PLAN_END, WORK_END, WORK_NAME = '予定終了', '作業終了', '作業名'


# ---------------------------------------------------------------- 入口
def parts_for(source, equips=None, basis='work'):
 """パネルの元 → (数える Part の並び, 読めなかった設備 [{name, error, kind}], 元の名前)。用意できなければ SourceFail"""
 if MINE in (equips or []):
  # 自設備（この端末の使用設備）は画面が問い合わせる前に置き換える。置き換わらずに来た＝使用設備が決まっていない
  raise SourceFail('この端末の使用設備が未登録です（ヘッダーの「使用設備」から登録すると、その設備で数えます）。', 'unknown', 404)
 if source == REC:
  return _work_parts(REC, REC_START, equips, basis), [], REC_NAME
 if source == PLAN:
  return _work_parts(PLAN, PLAN_START, equips, basis), [], PLAN_NAME
 key = _src_key(source)
 if not key:
  what = f'役割「{source[5:]}」のデータソース' if source.startswith('role:') else f'元「{source}」'
  raise SourceFail(f'{what}がありません（マスタ管理 > データソースで役割を選んでください）。', 'unknown', 404)
 return _src_parts(key, equips)


def equip_ok(source):
 """その元で設備の段（@equip）を使えるか"""
 if source in (REC, PLAN):
  return True
 key = _src_key(source)
 entry = db_access.DBS.get(key) or {}
 if entry.get('pattern'):
  return True
 try:
  c = db_access.cfg(key)
 except Exception as e:
  quiet('写しを開けない（設備の段は使えないものとして答える）', e)
  return False
 return _equip_spec(c['path'], entry.get('preferred') or '') is not None


def source_state(key, entry):
 """データソースの元の状態（§9.630）: ready（読める）・copying（共有の元をまだ手元へ写せていない＝選べるが、写し終えてから数える）・
 unset（置き場が未設定＝選べない）。待たない・写さない（元の並びを返すたびに共有を開かない）"""
 path = str(entry.get('path') or '').strip()
 if not path:
  return 'unset'
 if entry.get('pattern'):
  return 'ready'          # 設備ごとのファイル: 読めない設備は数えるときに名指しする（`_src_parts()`の failed）
 try:
  return 'ready' if db_access.mirror_has_copy(key, path) else 'copying'
 except Exception as e:
  quiet('写しの有無を確かめられない（写し中として出す）', e)
  return 'copying'


def source_items():
 """パネルに使える元の並び（画面の「データ」の札）: 測定データ → 作業予定 → データソース（表示順）。
 state … ready・copying・unset（`source_state()`）。前は画面が来ない鍵（place）で全部「場所が未設定」にしていた（§9.630）"""
 out = [{'key': REC, 'name': REC_NAME, 'role': '', 'equip': True, 'work': True, 'state': 'ready',
         'hint': '作業の記録（実績データリストと同じ行）。設備ごと・作業日・直で数えられます'},
        {'key': PLAN, 'name': PLAN_NAME, 'role': '', 'equip': True, 'work': True, 'state': 'ready',
         'hint': '作業スケジュールの予定（予定・作業中・完了）。予定開始で作業日・直を決めます'}]
 for key, v in _readable().items():
  out.append({'key': f'src:{key}', 'name': v.get('label') or key, 'role': v.get('purpose') or '', 'equip': bool(v.get('pattern')) or None,
              'work': False, 'state': source_state(key, v),
              'hint': f'データソース「{v.get("label") or key}」' + ('（設備ごとのファイル）' if v.get('pattern') else '')})
 return out


def role_sources():
 """役割 → その役割を担う元の鍵（組み込みのダッシュボードの role: を画面が名前で言うため）"""
 return {r: f'src:{k}' for r, k in ROLE_KEYS.items() if k}
