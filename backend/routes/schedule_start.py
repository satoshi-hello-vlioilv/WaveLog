"""schedule_start.py: ロットの見分け方（§9.612）の読みと書き。

作業スケジュールの仕掛一覧から、どの列でロットを1本と数えるか（鍵の列＋何回目かの列）を選ぶ。答えは
データソースの役割「仕掛」の行の1列で、**全端末に効く**。起動時に決まるデータソースの設定なので、まだ Python が書く。

厳密モードの開始・行の「開始」「終了」・運用モードの切り替えは Rust（`desktop/core/src/plan_change.rs`・§9.792）。
"""
from flask import Blueprint, jsonify

from .. import lot_identity
from ..access_mode import request_user_id, current_permission_flags
from ..repositories.master_repo import master_edit_capabilities
from .body import body, any_
from .common import cfg_write_response

bp = Blueprint('schedule_start', __name__)

LOT_IDENTITY_PATH = '/api/schedule/lot-identity'
LOT_IDENTITY_DENIED = ('この端末ではロットの見分け方を変えられません。変えられるのは、アクセス権限マスタの「マスタ編集」で'
                       '管理のマスタ（データ接続）を直せる端末です。')


def _can_set_identity():
    f = current_permission_flags()
    return bool(master_edit_capabilities(f.get('role', ''), f.get('masterEditStored', '')).get('canEditAdminMaster'))


@bp.get(LOT_IDENTITY_PATH)
def lot_identity_get():
    """ロットの見分け方（§9.612）と、この端末が変えられるか（できないなら理由）。"""
    ok = _can_set_identity()
    return jsonify(ok=True, identity=lot_identity.identity(), defaults=list(lot_identity.DEFAULT_KEYS),
                   canSet=ok, deniedReason='' if ok else LOT_IDENTITY_DENIED)


@bp.post(LOT_IDENTITY_PATH)
def lot_identity_set():
    """ロットの見分け方を変える（§9.612・データソースの役割「仕掛」の行の1列。**全端末に効く**）。
    スケジュールの画面から変えるので scheduleモードへも開ける（端末は`_can_set_identity()`＝管理のマスタを直せる端末）。"""
    x = body({'keys': any_, 'pass': any_})
    if not _can_set_identity():
        return jsonify(error=LOT_IDENTITY_DENIED), 403
    uid = request_user_id(x)
    return cfg_write_response(lambda mc: {'identity': lot_identity.write(mc, {'keys': x.get('keys') or [], 'pass': x.get('pass') or []}, uid)})
