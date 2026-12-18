"""masters/bladeset_parts.py: 刃組の**部材**マスタ（§9.377）。

刃・スペーサー・ゴムリング・フィンガーの4つ。どれも**マスタ管理の汎用CRUDの
4本セット**（一覧・登録・更新・削除）で、`master-defs.js` の定義がそのまま載る。
**書く側（登録・更新・削除・色の保存）は Rust の`bladeset_parts.rs`の1か所へ移した**（§9.756）
——ここに残るのは読む GET と、色の被りを確かめる読むだけの POST。

**設備の諸元（刃組基準値）と記録（刃組履歴）は `bladeset.py`** に置いてある
——あちらは「このラインはどういう機械か」「いつ何を組んだか」で、こちらは
「何を何枚持っているか」。分ける境目はそこ（`test_routesplit` の1段20ルート）。

**Blueprintは`_base.py`の1つのまま**（§9.333）なので、権限表の鍵
（`masters.<関数名>`）は段を分けても1つも変わらない。
"""
from flask import jsonify
from ..common import api_guard
from ...repositories import bladeset_repo as bs
from ..body import body, any_
from ._base import bp, _op_read
# 受け取り方の小道具は`bladeset.py`と**同じものを使う**（設備の読み方・IDの読み方・
# 「有効」の読み方を段ごとに書き写さない）。
from .bladeset import _eq


# =========================================================================
# 刃マスタ
# =========================================================================
@bp.get('/api/bladeset-blade-master')
@api_guard('刃マスタの読込に失敗しました')
def bladeset_blade_list():
 eq = _eq()

 def fn(c):
  return {'items': bs.blade_rows(c, True, eq or None),
          'setNames': list(bs.BLADE_SET_NAMES),
          'equipments': bs.equipments(c)}
 return jsonify(ok=True, equipment=eq, **_op_read(fn))


# =========================================================================
# スペーサーマスタ
# =========================================================================
@bp.get('/api/bladeset-spacer-master')
@api_guard('スペーサーマスタの読込に失敗しました')
def bladeset_spacer_list():
 eq = _eq()

 def fn(c):
  return {'items': bs.spacer_rows(c, True, eq or None),
          'spacerUses': list(bs.SPACER_USES),
          'equipments': bs.equipments(c)}
 return jsonify(ok=True, equipment=eq, **_op_read(fn))


# =========================================================================
# ゴムリングマスタ
# =========================================================================
@bp.get('/api/bladeset-ring-master')
@api_guard('ゴムリングマスタの読込に失敗しました')
def bladeset_ring_list():
 eq = _eq()

 def fn(c):
  return {'items': bs.ring_rows(c, True, eq or None),
          # 色と外径の対応は**サーバーが持つ**（§9.163）。画面はこの一覧を
          # 候補として出すだけで、周期の計算を書き写さない。
          'ringColors': [{'color': n, 'hex': h,
                          'od': float(bs.RING_COLOR_TOP_OD - i)}
                         for i, (n, h) in enumerate(bs.RING_COLOR_CYCLE)],
          'equipments': bs.equipments(c)}
 return jsonify(ok=True, equipment=eq, **_op_read(fn))


# ---- 色ごとの盤（§9.528）。行は色×幅のまま、色の属性はここで色ごとに書く ----
@bp.get('/api/bladeset/ring-colors')
@api_guard('ゴムリングの色の読込に失敗しました')
def bladeset_ring_colors():
 eq = _eq()

 def fn(c):
  return {'colors': bs.ring_colors(c, eq) if eq else [],
          'suggest': bs.ring_color_suggest(c, eq) if eq else None,
          # 標準の色の周期（外径1mmごと）。盤が「まだ使っていない標準色」を出す材料。
          # 種類の呼び名（§9.531）。画面の選択肢はこの並び（ゴムリング／潤滑リング／スペーサー一体型）。
          'kinds': list(bs.RING_KINDS),
          'cycle': [{'color': n, 'hex': h, 'od': float(bs.RING_COLOR_TOP_OD - i)}
                    for i, (n, h) in enumerate(bs.RING_COLOR_CYCLE)],
          'nearDe': bs.RING_NEAR_DE}
 return jsonify(ok=True, equipment=eq, **_op_read(fn))


_RING_COLOR_SPEC = {'equipment': any_, 'color': any_, 'hex': any_, 'od': any_, 'bore': any_,
                    'lube': any_, 'integ': any_, 'current': any_, 'widths': any_, 'delete': any_}


@bp.post('/api/bladeset/ring-colors/check')
@api_guard('ゴムリングの色の確認に失敗しました')
def bladeset_ring_color_check():
 x = body(_RING_COLOR_SPEC)
 cf = _op_read(lambda c: bs.ring_color_conflicts(
     c, x.get('equipment'), x.get('color'), x.get('hex'), x.get('od'), bool(x.get('lube')),
     current=x.get('current') or None))
 return jsonify(ok=True, text=bs.ring_conflict_text(cf['hard']) if cf['hard'] else '', **cf)


# =========================================================================
# フィンガーマスタ
# =========================================================================
@bp.get('/api/bladeset-finger-master')
@api_guard('フィンガーマスタの読込に失敗しました')
def bladeset_finger_list():
 eq = _eq()

 def fn(c):
  return {'items': bs.finger_rows(c, True, eq or None),
          'fingerMaterials': list(bs.FINGER_MATERIALS),
          'equipments': bs.equipments(c)}
 return jsonify(ok=True, equipment=eq, **_op_read(fn))
