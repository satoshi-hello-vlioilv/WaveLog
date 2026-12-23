"""common.py: Flask に残る口の共通部品（設定系マスタの開き方）。ほかのマスタの口は Rust が答える（`desktop/core/src/master_http.rs`）。"""
from flask import jsonify

from ..repositories import schedule_repo as sr


# ---------------------------------------------------------------------------
# 設定系マスタ（master.sqlite3）の書込（読む口は Rust・§9.389 で `routes/schedule.py`
# から移した）
# ---------------------------------------------------------------------------
# ロットの見分け方は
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
