"""masters/columns.py: 列の見せ方（スケジュール列・内容欄・列レイアウト・列プリセット・表示ルール）。

`masters.py`（73ルート・2,093行）から段へ分けた（§9.333、REVIEW 3-10）。
**Blueprintは`_base.py`の1つ**なので、URLも`_WRITE_ALLOWED_MODES`／
`_ENDPOINT_EXTRA_MODES`の鍵（`masters.<関数名>`）も1つも変わらない。
ロジックは移しただけ。
"""
from flask import request, jsonify
from ..common import api_guard
from ...db_access import DBS, connect
from ...access_mode import current_permission_flags
from ._base import bp
from ...repositories.master_repo import (
 schedule_columns_for,
 schedule_content_items_for,
 column_layout_for,
 column_layout_targets,
 column_layout_owner,
 column_edit_for_target,
 column_presets,
 DISPLAY_RULE_TABLE,
 display_rules, display_rule_options,
 display_rule_usage_all,
 RULE_OPS,
 RULE_COLORS,
)


# ------------------------------------------------------------------------
# 表示列の編集（§9.512）。**判定は`column_edit_check()`の1箇所**——ここは
# 「この端末の段」と「保存先（''＝みんなと同じ）」を渡して、断るなら403を返すだけ。
# 掛けるのは表示列そのもの（列レイアウト・作業スケジュールの列と内容）。
# プリセット・表示ルール・絞り込みは名前を付けて残す別の物で、ここでは絞らない。
# ------------------------------------------------------------------------
def _column_edit_level():
 return current_permission_flags().get('columnEdit','')


@bp.get('/api/schedule-column-master')
@api_guard('スケジュール列表示マスタ読込失敗')
def schedule_column_master_get():
 equipment=str(request.args.get('equipment') or '').strip()
 if not equipment:return jsonify(ok=True,equipment='',columns=[])
 path=DBS['MASTER']['path']
 if not path.exists():return jsonify(ok=True,equipment=equipment,columns=[])
 with connect(path,True) as c:
  columns=schedule_columns_for(c,equipment)
 return jsonify(ok=True,equipment=equipment,columns=columns)

# 書く口は Rust（`schedule_display.rs`・POST /api/schedule-column-master・§9.769）。読む口だけここに残す。

# ------------------------------------------------------------------------
# スケジュール内容表示マスタ（タイムラインの「内容」欄の項目・並び順）
# ------------------------------------------------------------------------
@bp.get('/api/schedule-content-master')
@api_guard('スケジュール内容表示マスタ読込失敗')
def schedule_content_master_get():
 equipment=str(request.args.get('equipment') or '').strip()
 if not equipment:return jsonify(ok=True,equipment='',items=[])
 path=DBS['MASTER']['path']
 if not path.exists():return jsonify(ok=True,equipment=equipment,items=[])
 with connect(path,True) as c:
  items=schedule_content_items_for(c,equipment)
 return jsonify(ok=True,equipment=equipment,items=items)

# 書く口は Rust（`schedule_display.rs`・POST /api/schedule-content-master・§9.769）。

# ========================================================================
# 列レイアウトマスタ(§9.88新設): 一覧・タイムラインの「並び順」と「列幅」。
# 対象(target)は画面が組み立てるスコープ文字列(list:<DB>:<表> / timeline:<設備>)。
# **どの列を出すかは別マスタ**(表示マスタ/スケジュール列表示マスタ)が決める。
# ここは並びと幅だけを持つので、列が増減しても保存内容は壊れない
# (知らない列は無視し、記録に無い列は既定の位置・既定の幅になる)。
# ========================================================================
@bp.get('/api/column-layout-master')
@api_guard('列レイアウト読込失敗')
def column_layout_master_get():
 # all=1 は「保存されている全対象をまとめて返す」(§9.178。持ち出し用)。
 # **画面はここでしか全対象を知れない**——targetは画面が組み立てる文字列で、
 # どんな対象が保存済みかを推測する手掛かりがどこにも無い。
 if str(request.args.get('all') or '').strip() in ('1','true','yes'):
  path=DBS['MASTER']['path']
  if not path.exists():return jsonify(ok=True,items=[])
  with connect(path,True) as c:
   items=[dict(target=t,**column_layout_for(c,t)) for t in column_layout_targets(c)]
  return jsonify(ok=True,items=items)
 target=str(request.args.get('target') or '').strip()
 if not target:return jsonify(error='対象(target)を指定してください。'),400
 uid=str(request.args.get('user') or '').strip()
 path=DBS['MASTER']['path']
 if not path.exists():
  return jsonify(ok=True,target=target,order=[],widths={},scope='common',canPersonalize=bool(uid),
                 **column_edit_for_target(_column_edit_level(),target))
 with connect(path,True) as c:
  # **誰の行を読むかは column_layout_owner の1箇所が答える**(§9.259)。
  # 画面は今までどおり対象(target)だけを送り、所有者のことを知らない。
  owner=column_layout_owner(c,target,uid)
  layout=column_layout_for(c,target,owner)
 # **どちらを見ているかを必ず返す**(§3)。黙って個人の並びを出すと、
 # 「自分にだけ違って見える」理由が画面のどこにも無くなる。
 return jsonify(ok=True,target=target,scope=('personal' if owner else 'common'),
                canPersonalize=bool(uid),
                # この対象で何ができるか（§9.512）。**判定はサーバー**——画面は受け取って
                # パネルの押せる/押せないと保存の行き先を決めるだけ。
                **column_edit_for_target(_column_edit_level(),target),**layout)

# 書く口（`POST /api/column-layout-master`・`/scope`）は Rust の`column_layout.rs`が答える（§9.770）。読む口だけここに残す。

# ========================================================================
# 列プリセットマスタ(§9.111): 列の設定一式に名前を付けて保存する。
#  - **マスタへ置くので他のPCからも読み出せる**(これが要望の主目的)。
#  - 中身は列レイアウトマスタと同じ構造をJSONで丸ごと持つ。プリセットは
#    出し入れが丸ごとなので、列ごとに行へ展開しない。
#  - ファイルへの書き出し/読み込みは画面側だけで完結する(このAPIが返す
#    JSONをそのまま保存し、読み込んだJSONをそのまま当てる)。
# ========================================================================
@bp.get('/api/column-preset-master')
@api_guard('列プリセット読込失敗')
def column_preset_master_get():
 target=str(request.args.get('target') or '').strip()
 path=DBS['MASTER']['path']
 if not path.exists():return jsonify(ok=True,target=target,items=[])
 with connect(path,False) as c:
  items=column_presets(c,target)
 return jsonify(ok=True,target=target,items=items)

# 列プリセットの書く3口（保存・`/update`・`/delete`）は Rust の`column_prefs.rs`が答える（§9.768）。

# ========================================================================
# 表示ルールマスタ(§9.88 段4): 値の読み替え。
#  - ルール名でまとめて全置換する(列レイアウトマスタと同じ方式)。
#    行の順序がそのまま評価順になるので、部分更新にすると「どちらの順が
#    正か」が決まらなくなる。
#  - 判定は画面側が行う。ここは保存と読み出しだけ。
# ========================================================================
@bp.get('/api/display-rule-master')
@api_guard('表示ルール読込失敗')
def display_rule_master_get():
 path=DBS['MASTER']['path']
 if not path.exists():
  return jsonify(ok=True,rules={},options={},usage={},ops=list(RULE_OPS),colors=list(RULE_COLORS))
 with connect(path,True) as c:
  rules=display_rules(c)
  # ルールごとの「条件が見る列の値」（§9.474）。行の並びとは別に返す（ルールの属性）。
  options=display_rule_options(c)
  # **どの列で使われているかも一緒に返す。** 編集画面が「このルールを直すと
  # どこへ効くか」を出せるようにするため(読み替えは複数の列で使い回す)。
  usage=display_rule_usage_all(c)
 return jsonify(ok=True,rules=rules,options=options,usage=usage,ops=list(RULE_OPS),colors=list(RULE_COLORS),
                table=DISPLAY_RULE_TABLE)

# 表示ルールの書く2口（保存・`/delete`）も Rust の`column_prefs.rs`が答える（§9.768）。
