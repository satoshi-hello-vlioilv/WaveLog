"""アクセスモードの答え方の純粋な部分（P5(ae)・§9.714）。

起動時のモード・切り替えてよいモード・`GET /api/access-mode` の応答・`POST /api/access-mode` の可否を、
権限（`flags`）と端末の名乗りから決める。**何も読まない・書かない**（持ち続ける値と権限の読み出しは呼び手）。
Rust の `access_state.rs` と同じ手順で答える。
"""
from .repositories.master_repo import master_edit_capabilities, column_edit_capabilities

MODES = ('edit', 'view', 'schedule')
BAD_MODE = 'modeはedit・view・scheduleのいずれかを指定してください。'
NOT_ALLOWED = 'この端末はそのモードへ切り替える権限がありません。'


def initial_mode(flags):
    """権限から決まる起動時のモード（docs/SCHEDULE_MODE_DESIGN.md §3.2の表）。"""
    if flags['canEdit']:
        return 'edit'
    if flags['canSchedule']:
        return 'schedule'
    return 'view'


def allowed_modes(flags):
    modes = {'view'}
    if flags['canEdit']:
        modes.add('edit')
    if flags['canSchedule']:
        modes.add('schedule')
    return modes


def set_decide(raw, flags):
    """モード切り替えの可否。→ (状態コード, 断りの文, 切り替え先)。通せば (200, '', モード)。"""
    mode = str(raw or '').strip()
    if mode not in MODES:
        return 400, BAD_MODE, None
    if mode not in allowed_modes(flags):
        return 403, NOT_ALLOWED, None
    return 200, '', mode


def payload(mode, flags, login_id, pc_name, pc_source, revoked):
    """`GET /api/access-mode` の応答。できること（マスタ編集・表示列の編集）は名前で渡す。"""
    return dict(ok=True, mode=mode, canEdit=flags['canEdit'], canSchedule=flags['canSchedule'],
                canFieldReorder=flags['canFieldReorder'], fieldReorderEquipment=flags['fieldReorderEquipment'],
                loginId=login_id, pcName=pc_name, pcNameSource=pc_source,
                role=flags.get('role', ''), revoked=revoked, permissionError=flags.get('error', ''),
                **master_edit_capabilities(flags.get('role', ''), flags.get('masterEditStored', '')),
                **column_edit_capabilities(flags.get('columnEdit', '')))
