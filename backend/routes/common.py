"""common.py: ルート層の「失敗の受け方」を1箇所に持つ（§9.324 R2）。

以前は55本のルートが、それぞれの末尾に

    try:
     ...
    except Exception as e:return jsonify(error=f'◯◯に失敗しました: {e}'),500

を**手で書き写して**いた。形は同じでも書く場所が55あると、①文言の書式が揺れる
②失敗の受け方を変えたい（たとえば traceback を残す）ときに55箇所直す、
が起きる。`api_guard()`がその定型を1つで受け持つ。

約束:
  ・**Exception は 500 で `f'{fail}: {e}'`**——今までの文言そのまま。
    `fail`には「◯◯に失敗しました」までを渡す（末尾の `: {e}` はここが足す）。
  ・**Flask の `HTTPException`（`abort()`・壊れたJSONの400）は素通しする**
    ——あれは失敗ではなく「意図した応答」で、`errors.py` の全体の受けと
    同じ扱い（`if isinstance(e,HTTPException):return e`）。
  ・`functools.wraps` で名前を残す——Flask のエンドポイント名は関数名なので、
    ここを落とすと `_ENDPOINT_EXTRA_MODES`（`Blueprint名.関数名`）が当たらなくなる。
  ・**中で `return jsonify(...),4xx` と断った応答はそのまま通る**（例外では
    ないので触らない）。

置く位置は `@bp.post(...)` の**下**（関数のすぐ上）。上に置くとFlaskへ登録される
のが素の関数になり、デコレータが一度も通らない。
固定は `tests/test_apiguard.py`——写しが `backend/routes` に残っていないことも
機械で数える（§9.96）。
"""
import functools
from flask import jsonify
from werkzeug.exceptions import HTTPException

from ..repositories import schedule_repo as sr


# ---------------------------------------------------------------------------
# 設定系マスタ（master.sqlite3）の書込（読む口は Rust・§9.389 で `routes/schedule.py`
# から移した）
# ---------------------------------------------------------------------------
# 換算係数上書き・運用モード・ロットの見分け方は
# **共有スケジュールDBではなく手元の `master.sqlite3`** にあるので、
# `schedule_sync` のロック→取得→適用→反映サイクル（§4.2）を通らない。
# ネットワーク共有が不調でもマスタ管理は使える、という狙いのまま。
def cfg_write_response(apply_fn):
 """設定系マスタの書込。他のマスタと同じ素直な「開く→書く→commit」で済む
 （共有DBのロック→取得→適用→反映サイクルは不要）。"""
 sr.migrate_config_masters_from_shared()
 mc=sr.config_master_conn()
 try:
  result=apply_fn(mc)
  mc.commit()
  return jsonify(ok=True,**(result or {}))
 except ValueError as e:
  return jsonify(error=str(e)),400
 except Exception as e:
  return jsonify(error=str(e)),500
 finally:
  mc.close()


def api_guard(fail):
 """`fail`: 500のときの文言（`: {e}` はここが足す）。"""
 def deco(fn):
  @functools.wraps(fn)
  def wrapped(*a, **kw):
   try:
    return fn(*a, **kw)
   except HTTPException:
    raise
   except Exception as e:
    return jsonify(error=f'{fail}: {e}'), 500
  return wrapped
 return deco
