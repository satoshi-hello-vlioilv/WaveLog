"""filter_preset_oracle.py: 保存したフィルタ7口・その人の印・表の用意の**Python 版の写し**（§9.767・凍結）。

書き手は Rust の`desktop/core/src/filter_preset.rs`の1か所へ移した（本番の Python からは消してある）。この写しは
**Python 版が何と答えていたか**を残し、`test_filterpreset.py`（Rust の書き手との突き合わせ）が使う。接続と本文を直に受けて
（状態コード, 本文）を返す形にした（Flask の`body(spec)`・`api_guard`の動きは同じに書き写してある）。
**1か所だけ変えた**: 登録・印・組み合わせの500の本文にあった`master_path`（読み手の画面は使わない）は付けない。
Python 側を消す段（P7）で、この写しだけが残る。
"""
import json

from backend.access_mode import request_user_id
from backend.db_access import add_missing_columns, ensure_audit_columns, tables
from backend.repositories.master_repo import normalize_equipment_name
from backend.routes.body import Body, any_
from list_read_oracle import FILTER_PRESET_TABLE, FILTER_PERSONAL_TABLE, filter_preset_members

_MODE_COLUMN = ('対象モード', 'TEXT')
_OWNER_COLUMN = ('所有者ID', 'TEXT')
_GROUP_COLUMN = ('グループ', 'TEXT')
_MEMBERS_COLUMN = ('メンバーJSON', 'TEXT')


def _add_missing_column(c, table, name, decl):
    return bool(add_missing_columns(c, table, ((name, decl),)))


def ensure_filter_preset_table(c):
    names = tables(c)
    created = False
    if FILTER_PRESET_TABLE not in names:
        cur = c.cursor()
        cur.execute('CREATE TABLE [フィルタプリセットマスタ] ([プリセットID] INTEGER PRIMARY KEY AUTOINCREMENT, [名称] TEXT, [対象DB] TEXT, [対象テーブル] TEXT, [条件JSON] TEXT, [使用回数] INTEGER, [最終使用日時] DATETIME, [表示順] INTEGER, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')
        c.commit()
        created = True
    ensure_audit_columns(c, FILTER_PRESET_TABLE)
    for name, decl in (_MODE_COLUMN, _OWNER_COLUMN, _GROUP_COLUMN):
        _add_missing_column(c, FILTER_PRESET_TABLE, name, decl)
    if _add_missing_column(c, FILTER_PRESET_TABLE, *_MEMBERS_COLUMN):
        _migrate_groups_to_combos(c)
    return created


def _migrate_groups_to_combos(c):
    cur = c.cursor()
    cur.execute('SELECT [プリセットID],[グループ],[対象DB],[対象テーブル],[対象モード],[所有者ID],[有効],[名称] FROM [フィルタプリセットマスタ]')
    buckets = {}
    for pid, grp, db, tbl, mode, owner, active, name in cur.fetchall():
        g = str(grp or '').strip()
        if not g or not str(name or '').strip():
            continue
        if active is not None and not bool(active):
            continue
        buckets.setdefault((g, str(db or ''), str(tbl or ''), str(mode or ''), str(owner or '')), []).append(pid)
    if not buckets:
        return 0
    cur.execute('SELECT Max([表示順]) FROM [フィルタプリセットマスタ]')
    order = int((cur.fetchone() or [0])[0] or 0)
    for (g, db, tbl, mode, owner), ids in buckets.items():
        order += 10
        cur.execute('INSERT INTO [フィルタプリセットマスタ] ([名称],[対象DB],[対象テーブル],[対象モード],[条件JSON],[メンバーJSON],[使用回数],[表示順],[有効],[所有者ID],[グループ],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,?,?,0,?,-1,?,?,?,?,Now(),Now())',
                    [g, db, tbl, mode, '[]', json.dumps(ids), order, owner, '', 'migrate', 'migrate'])
    c.commit()
    return len(buckets)


def ensure_filter_personal_table(c):
    names = tables(c)
    created = False
    if FILTER_PERSONAL_TABLE not in names:
        cur = c.cursor()
        cur.execute('CREATE TABLE [フィルタ個人設定マスタ] ([設定ID] INTEGER PRIMARY KEY AUTOINCREMENT, [利用者ID] TEXT, [プリセットID] INTEGER, [既定] INTEGER, [鍵] INTEGER, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')
        cur.execute('CREATE UNIQUE INDEX [UX_フィルタ個人設定マスタ] ON [フィルタ個人設定マスタ] ([利用者ID],[プリセットID])')
        c.commit()
        created = True
    ensure_audit_columns(c, FILTER_PERSONAL_TABLE)
    return created


def filter_personal_set(c, user_id, preset_id, is_default, is_locked, updated_by=''):
    ensure_filter_personal_table(c)
    uid = str(user_id or '').strip()
    pid = int(preset_id)
    cur = c.cursor()
    if not is_default and not is_locked:
        cur.execute('DELETE FROM [フィルタ個人設定マスタ] WHERE [利用者ID]=? AND [プリセットID]=?', [uid, pid])
        c.commit()
        return False
    cur.execute('SELECT [設定ID] FROM [フィルタ個人設定マスタ] WHERE [利用者ID]=? AND [プリセットID]=?', [uid, pid])
    row = cur.fetchone()
    if row:
        cur.execute('UPDATE [フィルタ個人設定マスタ] SET [既定]=?,[鍵]=?,[有効]=-1,[更新者ID]=?,[更新日時]=Now() WHERE [設定ID]=?',
                    [-1 if is_default else 0, -1 if is_locked else 0, str(updated_by or uid)[:50], row[0]])
    else:
        cur.execute('INSERT INTO [フィルタ個人設定マスタ] ([利用者ID],[プリセットID],[既定],[鍵],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,-1,?,?,Now(),Now())',
                    [uid, pid, -1 if is_default else 0, -1 if is_locked else 0, str(updated_by or uid)[:50], str(updated_by or uid)[:50]])
    c.commit()
    return True


def _mode(raw):
    return 'schedule' if str(raw or '').strip() == 'schedule' else ''


def _user(source):
    for k in ('user', 'user_id', 'userId'):
        v = str((source.get(k) if hasattr(source, 'get') else '') or '').strip()
        if v:
            return v[:50]
    return ''


def _visible(owner, user_id):
    own = str(owner or '').strip()
    return (not own) or own == str(user_id or '').strip()


def _guard(fail, fn):
    try:
        return fn()
    except Exception as e:
        return 500, {'error': f'{fail}: {e}'}


def register(c, raw):
    def run():
        x = Body({'db': any_, 'filters': any_, 'group': any_, 'members': any_, 'mode': any_, 'name': any_,
                  'owner': any_, 'shared': any_, 'table': any_, 'onExists': str}, raw)
        name = x.text('name')
        uid = request_user_id(x)
        if not name:
            return 400, {'error': 'フィルタ名を入力してください。'}
        filters = x.get('filters') or []
        members = x.get('members')
        members = [int(v) for v in members if str(v).lstrip('-').isdigit()] if isinstance(members, list) else None
        if not isinstance(filters, list) or (not filters and not members):
            return 400, {'error': '保存する条件がありません。'}
        db_key = x.text('db')
        table = x.text('table')
        payload = json.dumps(filters, ensure_ascii=False)
        mode = _mode(x.get('mode'))
        requester = _user(x) or uid
        owner = ('' if x.get('shared') else str(x.get('owner') if x.get('owner') is not None else requester or '').strip()[:50])
        has_group = 'group' in x
        group = x.text('group')[:50]
        ensure_filter_preset_table(c)
        cur = c.cursor()
        cur.execute('SELECT [プリセットID],[名称],[対象DB],[対象テーブル],[対象モード],[所有者ID] FROM [フィルタプリセットマスタ]')
        rows = cur.fetchall()
        target = normalize_equipment_name(name)
        existing = next((r for r in rows if normalize_equipment_name(r[1]) == target and str(r[2] or '') == db_key and str(r[3] or '') == table and str(r[4] or '') == mode and str(r[5] or '') == owner), None)
        mem_json = json.dumps(members) if members is not None else None
        if existing and x.text('onExists') == 'error':
            return 409, {'error': f'「{name}」という名前の保存したフィルタがすでにあります。', 'code': 'nameTaken', 'id': existing[0]}
        if existing:
            sets = '[条件JSON]=?,[有効]=-1,[更新者ID]=?,[更新日時]=Now()'
            args = [payload, uid]
            if has_group:
                sets = '[条件JSON]=?,[グループ]=?,[有効]=-1,[更新者ID]=?,[更新日時]=Now()'
                args = [payload, group, uid]
            if mem_json is not None:
                sets += ',[メンバーJSON]=?'
                args.append(mem_json)
            cur.execute(f'UPDATE [フィルタプリセットマスタ] SET {sets} WHERE [プリセットID]=?', args + [existing[0]])
            registered = False
            preset_id = existing[0]
        else:
            cur.execute('SELECT Max([表示順]) FROM [フィルタプリセットマスタ]')
            maximum = cur.fetchone()[0]
            order = int(maximum or 0) + 10
            cur.execute('INSERT INTO [フィルタプリセットマスタ] ([名称],[対象DB],[対象テーブル],[対象モード],[条件JSON],[メンバーJSON],[使用回数],[表示順],[有効],[所有者ID],[グループ],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,?,?,0,?,-1,?,?,?,?,Now(),Now())',
                        [name, db_key, table, mode, payload, mem_json or '[]', order, owner, group, uid, uid])
            registered = True
            preset_id = cur.lastrowid
        c.commit()
        return 200, {'ok': True, 'name': name, 'id': preset_id, 'registered': registered, 'owner': owner, 'mine': bool(owner), 'group': group,
                     'members': members or [], 'updated_by': uid,
                     'message': 'フィルタマスタへ新規登録しました。' if registered else '登録済みフィルタを更新しました。'}
    return _guard('フィルタプリセット登録失敗', run)


def update(c, raw):
    def run():
        x = Body({'id': any_, 'name': any_, 'filters': any_}, raw)
        uid = request_user_id(x)
        pid = x.get('id')
        if pid is None:
            return 400, {'error': '直す保存したフィルタのIDがありません。'}
        requester = _user(x) or uid
        has_name = 'name' in x
        name = x.text('name')[:100]
        filters = x.get('filters') if 'filters' in x else None
        if has_name and not name:
            return 400, {'error': '名前を入れてください。'}
        if filters is not None and (not isinstance(filters, list) or not filters):
            return 400, {'error': '条件が1つもありません（すべて外すなら、このフィルタを削除してください）。'}
        ensure_filter_preset_table(c)
        cur = c.cursor()
        cur.execute('SELECT [所有者ID],[対象DB],[対象テーブル],[対象モード],[有効] FROM [フィルタプリセットマスタ] WHERE [プリセットID]=?', [pid])
        row = cur.fetchone()
        if row is None or (row[4] is not None and not bool(row[4])):
            return 404, {'error': 'その保存したフィルタは見つかりません（ほかの端末で消された可能性があります）。'}
        if not _visible(row[0], requester):
            return 403, {'error': 'この保存したフィルタは別の人のものです。持ち主だけが直せます。'}
        if has_name:
            cur.execute('SELECT [プリセットID],[名称] FROM [フィルタプリセットマスタ] WHERE [対象DB]=? AND [対象テーブル]=? AND Nz([対象モード],\'\')=? AND Nz([所有者ID],\'\')=? AND ([有効] IS NULL OR [有効]<>0) AND [プリセットID]<>?',
                        [row[1] or '', row[2] or '', row[3] or '', row[0] or '', pid])
            target = normalize_equipment_name(name)
            if any(normalize_equipment_name(r[1]) == target for r in cur.fetchall()):
                return 409, {'error': f'「{name}」という名前の保存したフィルタがすでにあります。', 'code': 'nameTaken'}
        sets = []
        vals = []
        if has_name:
            sets.append('[名称]=?')
            vals.append(name)
        if filters is not None:
            sets += ['[条件JSON]=?', '[メンバーJSON]=?']
            vals += [json.dumps(filters, ensure_ascii=False), '[]']
        if not sets:
            return 200, {'ok': True, 'id': pid, 'changed': False}
        cur.execute(f'UPDATE [フィルタプリセットマスタ] SET {",".join(sets)},[更新者ID]=?,[更新日時]=Now() WHERE [プリセットID]=?', vals + [uid, pid])
        c.commit()
        return 200, {'ok': True, 'id': pid, 'changed': True, 'updated_by': uid}
    return _guard('保存したフィルタを直せませんでした', run)


def use(c, raw):
    def run():
        x = Body({'id': any_}, raw)
        pid = x.get('id')
        uid = request_user_id(x)
        if pid is None:
            return 200, {'ok': True, 'skipped': True}
        ensure_filter_preset_table(c)
        cur = c.cursor()
        cur.execute('UPDATE [フィルタプリセットマスタ] SET [使用回数]=Nz([使用回数],0)+1,[最終使用日時]=Now(),[更新者ID]=? WHERE [プリセットID]=?', [uid, pid])
        c.commit()
        return 200, {'ok': True, 'id': pid, 'updated_by': uid}
    return _guard('使用回数更新失敗', run)


def delete(c, raw):
    def run():
        x = Body({'id': any_}, raw)
        pid = x.get('id')
        uid = request_user_id(x)
        if pid is None:
            return 400, {'error': '削除対象IDがありません。'}
        requester = _user(x) or uid
        ensure_filter_preset_table(c)
        cur = c.cursor()
        cur.execute('SELECT [所有者ID] FROM [フィルタプリセットマスタ] WHERE [プリセットID]=?', [pid])
        row = cur.fetchone()
        if row is not None and not _visible(row[0], requester):
            return 403, {'error': 'この登録フィルタは別の人のものです。持ち主だけが削除できます。'}
        cur.execute('UPDATE [フィルタプリセットマスタ] SET [有効]=0,[更新者ID]=?,[更新日時]=Now() WHERE [プリセットID]=?', [uid, pid])
        c.commit()
        return 200, {'ok': True, 'id': pid, 'updated_by': uid}
    return _guard('フィルタプリセット削除失敗', run)


def marks(c, raw):
    def run():
        x = Body({'id': any_, 'isDefault': any_, 'isLocked': any_, 'items': any_}, raw)
        uid = request_user_id(x)
        requester = _user(x) or uid
        items = x.get('items')
        if not isinstance(items, list):
            if x.get('id') is None:
                return 400, {'error': '対象のプリセットIDがありません。'}
            items = [{'id': x.get('id'), 'isDefault': x.get('isDefault'), 'isLocked': x.get('isLocked')}]
        saved = 0
        ensure_filter_personal_table(c)
        for it in items:
            if not isinstance(it, dict) or it.get('id') is None:
                continue
            try:
                pid = int(it.get('id'))
            except Exception:  # noqa: BLE001  凍結した Python 版の写し（数として読めない値は読み飛ばす）
                continue
            filter_personal_set(c, requester, pid, bool(it.get('isDefault')), bool(it.get('isLocked')), uid)
            saved += 1
        return 200, {'ok': True, 'user': requester, 'saved': saved}
    return _guard('フィルタ個人設定の保存に失敗', run)


def owner(c, raw):
    def run():
        x = Body({'id': any_, 'shared': any_}, raw)
        pid = x.get('id')
        uid = request_user_id(x)
        if pid is None:
            return 400, {'error': '対象のプリセットIDがありません。'}
        requester = _user(x) or uid
        to_shared = x.flag('shared')
        ensure_filter_preset_table(c)
        cur = c.cursor()
        cur.execute('SELECT [所有者ID] FROM [フィルタプリセットマスタ] WHERE [プリセットID]=?', [pid])
        row = cur.fetchone()
        if row is None:
            return 404, {'error': 'その登録フィルタは見つかりません。'}
        if not _visible(row[0], requester):
            return 403, {'error': 'この登録フィルタは別の人のものです。持ち主だけが変えられます。'}
        who = '' if to_shared else str(requester or '')[:50]
        cur.execute('UPDATE [フィルタプリセットマスタ] SET [所有者ID]=?,[更新者ID]=?,[更新日時]=Now() WHERE [プリセットID]=?', [who, uid, pid])
        c.commit()
        return 200, {'ok': True, 'id': pid, 'owner': who, 'mine': bool(who)}
    return _guard('フィルタの持ち主変更に失敗', run)


def combo(c, raw):
    def run():
        x = Body({'db': any_, 'id': any_, 'members': any_, 'mode': any_, 'name': any_, 'shared': any_, 'table': any_}, raw)
        uid = request_user_id(x)
        requester = _user(x) or uid
        pid = x.get('id')
        name = x.text('name')
        rawm = x.get('members')
        members = None
        if isinstance(rawm, list):
            members = []
            for v in rawm:
                try:
                    n = int(v)
                except (TypeError, ValueError):
                    continue
                if n not in members:
                    members.append(n)
        db_key = x.text('db')
        table = x.text('table')
        mode = _mode(x.get('mode'))
        dropped = {'missing': 0, 'other': 0, 'combo': 0}
        ensure_filter_preset_table(c)
        cur = c.cursor()
        if members is not None:
            keep = []
            for n in members:
                cur.execute('SELECT [所有者ID],[メンバーJSON],[有効],[名称] FROM [フィルタプリセットマスタ] WHERE [プリセットID]=?', [n])
                row = cur.fetchone()
                if row is None or (row[2] is not None and not bool(row[2])) or not str(row[3] or '').strip():
                    dropped['missing'] += 1
                    continue
                if not _visible(row[0], requester):
                    dropped['other'] += 1
                    continue
                if filter_preset_members(row[1]):
                    dropped['combo'] += 1
                    continue
                keep.append(n)
            members = keep
        if pid is None:
            if not name:
                return 400, {'error': '組み合わせの名前を入力してください。'}
            if not members:
                return 400, {'error': '組み合わせに入れる条件を選んでください。'}
            who = ('' if x.get('shared') else str(requester or '')[:50])
            cur.execute('SELECT [プリセットID],[名称],[対象DB],[対象テーブル],[対象モード],[所有者ID] FROM [フィルタプリセットマスタ]')
            target = normalize_equipment_name(name)
            hit = next((r for r in cur.fetchall() if normalize_equipment_name(r[1]) == target and str(r[2] or '') == db_key and str(r[3] or '') == table and str(r[4] or '') == mode and str(r[5] or '') == who), None)
            if hit:
                cur.execute('UPDATE [フィルタプリセットマスタ] SET [メンバーJSON]=?,[条件JSON]=?,[有効]=-1,[更新者ID]=?,[更新日時]=Now() WHERE [プリセットID]=?', [json.dumps(members), '[]', uid, hit[0]])
                pid = hit[0]
                created = False
            else:
                cur.execute('SELECT Max([表示順]) FROM [フィルタプリセットマスタ]')
                order = int((cur.fetchone() or [0])[0] or 0) + 10
                cur.execute('INSERT INTO [フィルタプリセットマスタ] ([名称],[対象DB],[対象テーブル],[対象モード],[条件JSON],[メンバーJSON],[使用回数],[表示順],[有効],[所有者ID],[グループ],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,?,?,0,?,-1,?,?,?,?,Now(),Now())',
                            [name, db_key, table, mode, '[]', json.dumps(members), order, who, '', uid, uid])
                pid = cur.lastrowid
                created = True
        else:
            cur.execute('SELECT [所有者ID] FROM [フィルタプリセットマスタ] WHERE [プリセットID]=?', [pid])
            row = cur.fetchone()
            if row is None:
                return 404, {'error': 'その組み合わせは見つかりません。'}
            if not _visible(row[0], requester):
                return 403, {'error': 'この組み合わせは別の人のものです。持ち主だけが変えられます。'}
            sets = []
            args = []
            if name:
                sets.append('[名称]=?')
                args.append(name)
            if members is not None:
                sets.append('[メンバーJSON]=?')
                args.append(json.dumps(members))
            if not sets:
                return 400, {'error': '変えるものがありません。'}
            sets.append('[更新者ID]=?')
            args.append(uid)
            cur.execute(f'UPDATE [フィルタプリセットマスタ] SET {",".join(sets)},[更新日時]=Now() WHERE [プリセットID]=?', args + [pid])
            created = False
        c.commit()
        return 200, {'ok': True, 'id': pid, 'name': name, 'members': members or [], 'created': created, 'dropped': dropped}
    return _guard('組み合わせの保存に失敗', run)
