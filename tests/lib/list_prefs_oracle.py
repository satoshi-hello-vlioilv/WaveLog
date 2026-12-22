"""list_prefs_oracle.py: ソートプリセット3口と一覧表示設定の保存の**Python 版の写し**（§9.766・凍結）。

書き手は Rust の`desktop/core/src/list_prefs.rs`の1か所へ移した（本番の Python からは消してある）。この写しは
**Python 版が何と答えていたか**を残し、`test_listprefs.py`（Rust の書き手との突き合わせ）が使う。接続と本文を直に受けて
（状態コード, 本文）を返す形にした（Flask の`body(spec)`・`api_guard`の動きは、ここで同じに書き写してある）。
Python 側を消す段（P7）で、この写しだけが残る。
"""
import json

from backend.db_access import ensure_audit_columns, tables
from backend.repositories.master_repo import normalize_equipment_name
from list_read_oracle import SORT_PRESET_TABLE, LIST_VIEW_TABLE, normalize_row_gap, normalize_sort_keys


def ensure_sort_preset_table(c):
    names = tables(c)
    created = False
    if SORT_PRESET_TABLE not in names:
        cur = c.cursor()
        cur.execute('CREATE TABLE [ソートプリセットマスタ] ([プリセットID] INTEGER PRIMARY KEY AUTOINCREMENT, '
                    '[名称] TEXT, [対象DB] TEXT, [対象テーブル] TEXT, [対象モード] TEXT, [並びJSON] TEXT, '
                    '[使用回数] INTEGER, [最終使用日時] DATETIME, [表示順] INTEGER, [有効] INTEGER, '
                    '[登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')
        c.commit()
        created = True
    ensure_audit_columns(c, SORT_PRESET_TABLE)
    return created


def ensure_list_view_table(c):
    names = tables(c)
    created = False
    if LIST_VIEW_TABLE not in names:
        cur = c.cursor()
        cur.execute('CREATE TABLE [一覧表示設定マスタ] ([ID] INTEGER PRIMARY KEY AUTOINCREMENT, '
                    '[対象] TEXT, [行間] INTEGER, '
                    '[登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')
        cur.execute('CREATE UNIQUE INDEX [UX_一覧表示設定マスタ] ON [一覧表示設定マスタ] ([対象])')
        c.commit()
        created = True
    ensure_audit_columns(c, LIST_VIEW_TABLE)
    return created


def _text(x, k):
    v = x.get(k)
    return '' if v is None else str(v).strip()


def _mode(raw):
    return 'schedule' if str(raw or '').strip() == 'schedule' else ''


def _uid(x):
    for k in ('user_id', 'userId', 'updated_by', '更新者ID'):
        v = str(x.get(k) or '').strip()
        if v:
            return v[:50]
    return ''


def _guard(fail, fn):
    """`api_guard`: 例外は 500（`{fail}: {e}`）。"""
    try:
        return fn()
    except Exception as e:
        return 500, {'error': f'{fail}: {e}'}


def sort_register(c, x):
    def run():
        name = _text(x, 'name')
        uid = _uid(x)
        if not name:
            return 400, {'error': '並び順の名前を入力してください。'}
        keys = normalize_sort_keys(x.get('sorts'))
        if not keys:
            return 400, {'error': '保存する並び順がありません。'}
        db_key = _text(x, 'db')
        table = _text(x, 'table')
        mode = _mode(x.get('mode'))
        payload = json.dumps(keys, ensure_ascii=False)
        ensure_sort_preset_table(c)
        cur = c.cursor()
        cur.execute('SELECT [プリセットID],[名称],[対象DB],[対象テーブル],[対象モード] FROM [ソートプリセットマスタ]')
        target = normalize_equipment_name(name)
        existing = next((r for r in cur.fetchall()
                         if normalize_equipment_name(r[1]) == target and str(r[2] or '') == db_key
                         and str(r[3] or '') == table and str(r[4] or '') == mode), None)
        if existing:
            cur.execute('UPDATE [ソートプリセットマスタ] SET [並びJSON]=?,[有効]=-1,[更新者ID]=?,'
                        '[更新日時]=Now() WHERE [プリセットID]=?', [payload, uid, existing[0]])
            registered = False
            pid = existing[0]
        else:
            cur.execute('SELECT Max([表示順]) FROM [ソートプリセットマスタ]')
            order = int(cur.fetchone()[0] or 0) + 10
            cur.execute('INSERT INTO [ソートプリセットマスタ] ([名称],[対象DB],[対象テーブル],[対象モード],'
                        '[並びJSON],[使用回数],[表示順],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) '
                        'VALUES (?,?,?,?,?,0,?,-1,?,?,Now(),Now())',
                        [name, db_key, table, mode, payload, order, uid, uid])
            registered = True
            pid = cur.lastrowid
        c.commit()
        return 200, {'ok': True, 'name': name, 'id': pid, 'registered': registered, 'updated_by': uid,
                     'message': '並び順を登録しました。' if registered else '登録済みの並び順を更新しました。'}
    return _guard('ソートプリセット登録失敗', run)


def sort_use(c, x):
    def run():
        pid = x.get('id')
        uid = _uid(x)
        if pid is None:
            return 200, {'ok': True, 'skipped': True}
        ensure_sort_preset_table(c)
        cur = c.cursor()
        cur.execute('UPDATE [ソートプリセットマスタ] SET [使用回数]=Nz([使用回数],0)+1,'
                    '[最終使用日時]=Now(),[更新者ID]=? WHERE [プリセットID]=?', [uid, pid])
        c.commit()
        return 200, {'ok': True, 'id': pid, 'updated_by': uid}
    return _guard('使用回数更新失敗', run)


def sort_delete(c, x):
    def run():
        pid = x.get('id')
        uid = _uid(x)
        if pid is None:
            return 400, {'error': '削除対象IDがありません。'}
        ensure_sort_preset_table(c)
        cur = c.cursor()
        cur.execute('UPDATE [ソートプリセットマスタ] SET [有効]=0,[更新者ID]=?,[更新日時]=Now() '
                    'WHERE [プリセットID]=?', [uid, pid])
        c.commit()
        return 200, {'ok': True, 'id': pid, 'updated_by': uid}
    return _guard('ソートプリセット削除失敗', run)


def view_save(c, x):
    def run():
        uid = _uid(x)
        target = _text(x, 'target')
        if not target:
            return 400, {'error': '対象(target)を指定してください。'}
        ensure_list_view_table(c)
        gap = normalize_row_gap(x.get('rowGap'))
        cur = c.cursor()
        cur.execute('SELECT [ID] FROM [一覧表示設定マスタ] WHERE [対象]=?', [target])
        row = cur.fetchone()
        if row:
            cur.execute('UPDATE [一覧表示設定マスタ] SET [行間]=?,[更新者ID]=?,[更新日時]=Now() WHERE [ID]=?',
                        [gap, uid, row[0]])
        else:
            cur.execute('INSERT INTO [一覧表示設定マスタ] ([対象],[行間],[登録者ID],[更新者ID],'
                        '[登録日時],[更新日時]) VALUES (?,?,?,?,Now(),Now())', [target, gap, uid, uid])
        c.commit()
        return 200, {'ok': True, 'target': target, 'rowGap': gap, 'updated_by': uid, 'message': '行間を保存しました。'}
    return _guard('一覧表示設定保存失敗', run)
