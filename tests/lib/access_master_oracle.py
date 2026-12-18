"""access_master_oracle.py: アクセス権限マスタの「登録・更新・削除」と表の用意の**Python 版の写し**（§9.764・凍結した答えの係）。

書き手は Rust の`desktop/core/src/access_master.rs`の1か所へ移した（本番の Python からは消してある）。
この写しは**Python 版が何と答えていたか**を残し、`test_accessmaster.py`（Rust の書き手との突き合わせ）と
`test_roleperm.py`等が使う。Flask の入口（`routes/masters/access.py`）は呼ぶだけの形で残るので、ここは
接続と「頼んだ端末」を直に受けて、（状態コード, 本文）を返す形にした。Python 側を消す段（P7）で、この写しも試験表へ畳んで消す。
"""
from backend.db_access import add_missing_columns, ensure_audit_columns, tables
from backend.repositories.master_repo import (
    ACCESS_PERMISSION_TABLE, ROLE_DEFAULT, _COLUMN_EDIT_COLUMNS, _ROLE_COLUMNS, _SCHEDULE_PERMISSION_COLUMNS,
    master_edit_check, normalize_column_edit, normalize_identity_part, normalize_master_edit, normalize_role,
    role_change_check,
)


def ensure_access_permission_table(c):
    names = tables(c)
    created = False
    if ACCESS_PERMISSION_TABLE not in names:
        cur = c.cursor()
        cur.execute('CREATE TABLE [アクセス権限マスタ] ([権限ID] INTEGER PRIMARY KEY AUTOINCREMENT, [ログインID] TEXT, [PC名] TEXT, [編集可否] INTEGER, [表示順] INTEGER, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')
        cur.execute('CREATE UNIQUE INDEX [UX_アクセス権限マスタ] ON [アクセス権限マスタ] ([ログインID],[PC名])')
        c.commit()
        created = True
    ensure_audit_columns(c, ACCESS_PERMISSION_TABLE)
    add_missing_columns(c, ACCESS_PERMISSION_TABLE, _SCHEDULE_PERMISSION_COLUMNS + _ROLE_COLUMNS + _COLUMN_EDIT_COLUMNS)
    return created


def _text(x, k):
    v = x.get(k)
    return '' if v is None else str(v).strip()


def _can_edit(v):
    return str(v or '').strip() == '編集可'


def _yes_no(v):
    return str(v or '').strip() == '可'


def _row_role(c, aid):
    if aid is None:
        return ROLE_DEFAULT
    cur = c.cursor()
    cur.execute('SELECT [権限区分] FROM [アクセス権限マスタ] WHERE [権限ID]=?', [aid])
    r = cur.fetchone()
    return normalize_role(r[0] if r else '')


def _grant_error(c, actor, existing_role, role, master_edit, row_id=None, row_login='', row_pc=''):
    ok, reason = role_change_check(c, actor[0], actor[1], existing_role, role, row_id=row_id, row_login=row_login, row_pc=row_pc)
    if not ok:
        return reason
    if master_edit is not None:
        ok, reason = master_edit_check(role, master_edit)
        if not ok:
            return reason
    return ''


def _vals(x):
    return dict(login=_text(x, 'loginId'), pc=_text(x, 'pcName'), can_edit=_can_edit(x.get('canEdit')),
                can_schedule=_yes_no(x.get('canSchedule')), can_reorder=_yes_no(x.get('canFieldReorder')),
                equip=_text(x, 'fieldReorderEquipment'), role=normalize_role(x.get('role')),
                master_edit=normalize_master_edit(x.get('masterEdit')), column_edit=normalize_column_edit(x.get('columnEdit')))


def register(c, actor, x, uid):
    v = _vals(x)
    if not v['login'] and not v['pc']:
        return 400, {'error': 'ログインIDまたはPC名の少なくとも一方を入力してください。'}
    ensure_access_permission_table(c)
    cur = c.cursor()
    cur.execute('SELECT [権限ID],[ログインID],[PC名] FROM [アクセス権限マスタ]')
    rows = cur.fetchall()
    tl, tp = normalize_identity_part(v['login']), normalize_identity_part(v['pc'])
    existing = next((r for r in rows if normalize_identity_part(r[1]) == tl and normalize_identity_part(r[2]) == tp), None)
    err = _grant_error(c, actor, _row_role(c, existing[0]) if existing else ROLE_DEFAULT, v['role'], v['master_edit'],
                       row_id=(existing[0] if existing else None), row_login=v['login'], row_pc=v['pc'])
    if err:
        return 403, {'error': err}
    ce, cs, cr = (1 if v['can_edit'] else 0), (1 if v['can_schedule'] else 0), (1 if v['can_reorder'] else 0)
    if existing:
        cur.execute('UPDATE [アクセス権限マスタ] SET [編集可否]=?,[スケジュール可否]=?,[現場段取り可否]=?,[現場段取り対象設備]=?,[権限区分]=?,[マスタ編集]=?,[表示列編集]=?,[有効]=-1,[更新者ID]=?,[更新日時]=Now() WHERE [権限ID]=?',
                    [ce, cs, cr, v['equip'], v['role'], v['master_edit'], v['column_edit'], uid, existing[0]])
        registered = False
    else:
        cur.execute('SELECT Max([表示順]) FROM [アクセス権限マスタ]')
        order = int(cur.fetchone()[0] or 0) + 10
        cur.execute('INSERT INTO [アクセス権限マスタ] ([ログインID],[PC名],[編集可否],[スケジュール可否],[現場段取り可否],[現場段取り対象設備],[権限区分],[マスタ編集],[表示列編集],[表示順],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,?,?,?,?,?,?,-1,?,?,Now(),Now())',
                    [v['login'], v['pc'], ce, cs, cr, v['equip'], v['role'], v['master_edit'], v['column_edit'], order, uid, uid])
        registered = True
    c.commit()
    return 200, {'ok': True, 'loginId': v['login'], 'pcName': v['pc'], 'registered': registered, 'updated_by': uid,
                 'message': 'アクセス権限マスタへ新規登録しました。' if registered else '登録済みの組み合わせを更新しました。'}


def update(c, actor, x, uid):
    v = _vals(x)
    aid = x.get('id')
    if aid is None:
        return 400, {'error': '更新対象IDがありません。'}
    if not v['login'] and not v['pc']:
        return 400, {'error': 'ログインIDまたはPC名の少なくとも一方を入力してください。'}
    ensure_access_permission_table(c)
    cur = c.cursor()
    cur.execute('SELECT [権限ID],[ログインID],[PC名] FROM [アクセス権限マスタ]')
    rows = cur.fetchall()
    tl, tp = normalize_identity_part(v['login']), normalize_identity_part(v['pc'])
    if next((r for r in rows if normalize_identity_part(r[1]) == tl and normalize_identity_part(r[2]) == tp and str(r[0]) != str(aid)), None):
        return 409, {'error': '同じログインID・PC名の組み合わせが既に存在するため変更できません。'}
    err = _grant_error(c, actor, _row_role(c, aid), v['role'], v['master_edit'], row_id=aid, row_login=v['login'], row_pc=v['pc'])
    if err:
        return 403, {'error': err}
    cur.execute('UPDATE [アクセス権限マスタ] SET [ログインID]=?,[PC名]=?,[編集可否]=?,[スケジュール可否]=?,[現場段取り可否]=?,[現場段取り対象設備]=?,[権限区分]=?,[マスタ編集]=?,[表示列編集]=?,[有効]=-1,[更新者ID]=?,[更新日時]=Now() WHERE [権限ID]=?',
                [v['login'], v['pc'], 1 if v['can_edit'] else 0, 1 if v['can_schedule'] else 0, 1 if v['can_reorder'] else 0,
                 v['equip'], v['role'], v['master_edit'], v['column_edit'], uid, aid])
    c.commit()
    return 200, {'ok': True, 'id': aid, 'loginId': v['login'], 'pcName': v['pc'], 'updated_by': uid, 'message': 'アクセス権限を更新しました。'}


def delete(c, actor, x, uid):
    aid = x.get('id')
    if aid is None:
        return 400, {'error': '削除対象IDがありません。'}
    ensure_access_permission_table(c)
    err = _grant_error(c, actor, _row_role(c, aid), ROLE_DEFAULT, None, row_id=aid)
    if err:
        return 403, {'error': err}
    c.cursor().execute('UPDATE [アクセス権限マスタ] SET [有効]=0,[更新者ID]=?,[更新日時]=Now() WHERE [権限ID]=?', [uid, aid])
    c.commit()
    return 200, {'ok': True, 'id': aid, 'updated_by': uid}
