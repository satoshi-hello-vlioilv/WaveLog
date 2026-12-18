"""masters/filters.py: フィルタ／ソートのプリセットと一覧表示設定。

`masters.py`（73ルート・2,093行）から段へ分けた（§9.333、REVIEW 3-10）。
**Blueprintは`_base.py`の1つ**なので、URLも`_WRITE_ALLOWED_MODES`／
`_ENDPOINT_EXTRA_MODES`の鍵（`masters.<関数名>`）も1つも変わらない。
ロジックは移しただけ。
"""
import json
from flask import request, jsonify
from ..common import api_guard
from ...db_access import DBS, connect, tables
from ...quiet import quiet
from ._base import bp
from ...repositories.master_repo import (
 FILTER_PRESET_TABLE,
 ensure_filter_preset_table,
 filter_preset_rows,
 filter_preset_members,
 expand_members,
 ensure_filter_personal_table,
 filter_personal_marks,
 filter_personal_has_any,
 SORT_PRESET_TABLE,
 ensure_sort_preset_table,
 sort_preset_rows,
 normalize_sort_keys,
 list_view_settings_for,
 ROW_GAP_DEFAULT,
)


def _filter_preset_mode(raw):
 """登録フィルタの置き場(§9.80)。スケジュールモードだけを別に持ち、
 それ以外(編集・閲覧)は共通の''にまとめる。**3つに分けない**——
 編集と閲覧で同じ一覧を同じ列構成で見るので、条件を分ける理由が無い。"""
 return 'schedule' if str(raw or '').strip()=='schedule' else ''

def _filter_preset_user(source=None):
 """「今この画面を使っている人」(§9.172)。空でも受ける——OSのログインIDが
 取れない端末があり、そこで登録を拒むと**フィルタ機能ごと使えなくなる**。
 空は「利用者が分からない端末」という1つの入れ物として扱い、画面側がその旨を
 書く(他人の設定と混ざる可能性を黙って隠さない)。"""
 x=source if source is not None else request.args
 for k in ('user','user_id','userId'):
  v=str((x.get(k) if hasattr(x,'get') else '') or '').strip()
  if v:return v[:50]
 return ''

def _preset_visible_to(owner,user_id):
 """見えるのは「みんなのもの(所有者ID空欄)」と「自分のもの」だけ。
 **他人の個人フィルタは出さない**——出すと個人単位にした意味が無い。"""
 own=str(owner or '').strip()
 return (not own) or own==str(user_id or '').strip()

@bp.get('/api/filter-presets')
def filter_preset_list():
 try:
  db_key=str(request.args.get('db') or '').strip();table=str(request.args.get('table') or '').strip()
  uid=_filter_preset_user()
  path=DBS['MASTER']['path']
  with connect(path,False) as c:
   before=FILTER_PRESET_TABLE in tables(c)
   ensure_filter_preset_table(c);ensure_filter_personal_table(c)
   rows=filter_preset_rows(c)
   marks=filter_personal_marks(c,uid)
   items=[]
   # 組み合わせ（§9.288 ②・メンバーの行）は**条件へ展開して1件の保存したフィルタとして返す**（§9.614）。
   # 画面は「名前＋条件の並び」の1つの形だけを読む（2層の組み立てをやめた）。前の版の画面のためにメンバーも返す。
   parts_by_id={}
   for r in rows:
    try:fs=json.loads(r[4] or '[]')
    except Exception as _e:quiet('保存された値を読めない（既定で続ける）',_e);fs=[]
    parts_by_id[int(r[0])]=fs if isinstance(fs,list) else []
   for r in rows:
    try:filters=json.loads(r[4] or '[]')
    except Exception as _e:quiet('保存された値を読めない（既定で続ける）',_e);filters=[]
    if not isinstance(filters,list):filters=[]
    members=filter_preset_members(r[13] if len(r)>13 else None)
    if members and not filters:filters=expand_members(members,parts_by_id)
    owner=(str(r[11]).strip() if len(r)>11 and r[11] else '')
    if not _preset_visible_to(owner,uid):continue
    mk=marks.get(int(r[0]),{})
    items.append({'id':r[0],'name':str(r[1] or '').strip(),'db':str(r[2] or '').strip(),'table':str(r[3] or '').strip(),'filters':filters,'uses':int(r[5] or 0),'last_used':r[6].isoformat() if r[6] else None,'updated_at':r[8].isoformat() if r[8] else None,'updated_by':(str(r[9]).strip() if len(r)>9 and r[9] else ''),'mode':(str(r[10]).strip() if len(r)>10 and r[10] else ''),
                  'owner':owner,'mine':bool(owner) and owner==uid,'shared':not owner,
                  # グループ(§9.286 ①)。**空欄＝未分類**をそのまま返す
                  # ——「未分類」という名前をサーバーが作らないこと（画面の
                  # 呼び名であって、保存値ではない）。
                  'group':(str(r[12]).strip() if len(r)>12 and r[12] else ''),
                  # メンバー(§9.288 ②)。**空＝ふつうの「登録した条件」**、
                  # 1件以上＝「組み合わせ（プリセット）」。同じ条件のIDは
                  # 何本の組み合わせにも現れてよい＝使い回せる。
                  'members':members,
                  'isDefault':bool(mk.get('isDefault')),'isLocked':bool(mk.get('isLocked'))})
  # ファイル(DB)＆テーブルごとに個別管理するため、対象DB/対象テーブルが
  # 空欄のプリセット(=以前の実装が汎用として扱っていたもの)であっても、
  # 厳密に一致しない限り対象外とする。
  if db_key:items=[x for x in items if x['db']==db_key]
  if table:items=[x for x in items if x['table']==table]
  # 対象モード(§9.80)。同じ仕掛一覧でもスケジュールモードは列構成が変わるので、
  # 条件の置き場も分ける。指定が無ければ共通('')のものだけを返す。
  mode=_filter_preset_mode(request.args.get('mode'))
  items=[x for x in items if x.get('mode','')==mode]
  # **「この人の印が1件でもあるか」は一覧の絞り込みと別に数える**——今開いて
  # いる一覧に印が無いだけで「まだ一度も付けていない人」と判定すると、
  # 端末に残っていた古い印の移行(§9.172)が何度も走ってしまう。
  with connect(path,True) as c2:
   has_marks=filter_personal_has_any(c2,uid)
  return jsonify(ok=True,items=items,mode=mode,user=uid,
                 hasPersonalMarks=has_marks,
                 table=FILTER_PRESET_TABLE,created=not before,master_path=str(path))
 except Exception as e:return jsonify(error=f'フィルタプリセット読込失敗: {e}',master_path=str(DBS['MASTER']['path'])),500

# 書く7つの POST（登録・更新・使用回数・削除・印・持ち主・組み合わせ）は Rust の`filter_preset.rs`が答える（§9.767）。Flask には無い。

# ========================================================================
# ソートプリセットマスタ(§9.88新設): 「いつも使う並び順」。
# フィルタプリセット(/api/filter-presets)と同じ構成・同じ操作にしてある。
# ========================================================================
@bp.get('/api/sort-presets')
def sort_preset_list():
 try:
  db_key=str(request.args.get('db') or '').strip();table=str(request.args.get('table') or '').strip()
  path=DBS['MASTER']['path']
  with connect(path,False) as c:
   ensure_sort_preset_table(c)
   rows=sort_preset_rows(c)
  items=[]
  for r in rows:
   try:keys=json.loads(r[4] or '[]')
   except Exception as _e:quiet('保存された値を読めない（既定で続ける）',_e);keys=[]
   items.append({'id':r[0],'name':str(r[1] or '').strip(),'db':str(r[2] or '').strip(),
                 'table':str(r[3] or '').strip(),'sorts':normalize_sort_keys(keys),
                 'uses':int(r[5] or 0),
                 'last_used':r[6].isoformat() if r[6] else None,
                 'updated_at':r[8].isoformat() if r[8] else None,
                 'updated_by':(str(r[9]).strip() if len(r)>9 and r[9] else ''),
                 'mode':(str(r[10]).strip() if len(r)>10 and r[10] else '')})
  if db_key:items=[x for x in items if x['db']==db_key]
  if table:items=[x for x in items if x['table']==table]
  mode=_filter_preset_mode(request.args.get('mode'))
  items=[x for x in items if x.get('mode','')==mode]
  return jsonify(ok=True,items=items,mode=mode,table=SORT_PRESET_TABLE,master_path=str(path))
 except Exception as e:return jsonify(error=f'ソートプリセット読込失敗: {e}'),500

# 書く3つの POST（登録・使用回数・削除）は Rust の`list_prefs.rs`が答える（§9.766）。Flask には無い。

# ========================================================================
# 一覧表示設定マスタ(§9.88): 行間。列ではなく一覧全体の設定。
# ========================================================================
@bp.get('/api/list-view-master')
@api_guard('一覧表示設定読込失敗')
def list_view_master_get():
 target=str(request.args.get('target') or '').strip()
 if not target:return jsonify(error='対象(target)を指定してください。'),400
 path=DBS['MASTER']['path']
 if not path.exists():return jsonify(ok=True,target=target,rowGap=ROW_GAP_DEFAULT)
 with connect(path,True) as c:
  v=list_view_settings_for(c,target)
 return jsonify(ok=True,target=target,**v)
# 保存の POST は Rust の`list_prefs.rs`が答える（§9.766）。
