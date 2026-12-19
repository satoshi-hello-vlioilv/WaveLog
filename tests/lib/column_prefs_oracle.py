"""column_prefs_oracle.py: 列プリセット3口・表示ルール2口・2表の用意の**Python 版の写し**（§9.768・凍結）。

書き手は Rust の`desktop/core/src/column_prefs.rs`の1か所へ移した（本番の Python からは消してある）。この写しは
**Python 版が何と答えていたか**を残し、`test_columnprefs.py`（Rust の書き手との突き合わせ）が使う。接続と本文を直に受けて
（状態コード, 本文）を返す形にした（Flask の`body(spec)`・`api_guard`の動きは同じに書き写してある）。
Python 側を消す段（P7）で、この写しだけが残る。
"""
import json

from backend.access_mode import request_user_id
from backend.db_access import add_missing_columns, ensure_audit_columns, tables
from backend.repositories.master_repo import (
    COLUMN_LAYOUT_TABLE, COLUMN_PRESET_TABLE, DISPLAY_RULE_TABLE, RULE_COLORS, RULE_EXPR_MAX,
    column_presets, display_rule_options, display_rules,
    normalize_column_preset, normalize_rule_conditions, rule_self_mode,
)
from backend.quiet import quiet
from backend.routes.body import Body, any_

def ensure_column_preset_table(c):
 names=tables(c);created=False
 if COLUMN_PRESET_TABLE not in names:
  cur=c.cursor()
  cur.execute('CREATE TABLE [列プリセットマスタ] ([プリセットID] INTEGER PRIMARY KEY AUTOINCREMENT, '
              '[対象] TEXT, [名称] TEXT, [説明] TEXT, [内容JSON] TEXT, [表示順] INTEGER, [有効] INTEGER, '
              '[登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')
  c.commit();created=True
 ensure_audit_columns(c,COLUMN_PRESET_TABLE)
 return created


def save_column_preset(c,target,name,body,uid,note=''):
 """同じ対象・同じ名前があれば上書き、無ければ追加。"""
 ensure_column_preset_table(c)
 target=str(target or '').strip();name=str(name or '').strip()
 if not target:raise ValueError('対象を指定してください。')
 if not name:raise ValueError('プリセットの名前を入力してください。')
 payload=json.dumps(normalize_column_preset(body),ensure_ascii=False)
 cur=c.cursor()
 cur.execute('SELECT [プリセットID] FROM [列プリセットマスタ] WHERE [対象]=? AND [名称]=?',[target,name])
 row=cur.fetchone()
 if row:
  cur.execute('UPDATE [列プリセットマスタ] SET [内容JSON]=?,[説明]=?,[有効]=-1,[更新者ID]=?,'
              '[更新日時]=Now() WHERE [プリセットID]=?',[payload,str(note or ''),uid,row[0]])
  c.commit();return row[0]
 cur.execute('INSERT INTO [列プリセットマスタ] ([対象],[名称],[説明],[内容JSON],[表示順],[有効],'
             '[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,?,-1,?,?,Now(),Now())',
             [target,name,str(note or ''),payload,0,uid,uid])
 c.commit()
 return cur.lastrowid


def delete_column_preset(c,preset_id):
 ensure_column_preset_table(c)
 cur=c.cursor()
 cur.execute('DELETE FROM [列プリセットマスタ] WHERE [プリセットID]=?',[preset_id])
 c.commit()
 return cur.rowcount


def ensure_display_rule_table(c):
 names=tables(c);created=False
 if DISPLAY_RULE_TABLE not in names:
  cur=c.cursor()
  cur.execute('CREATE TABLE [表示ルールマスタ] ([ID] INTEGER PRIMARY KEY AUTOINCREMENT, '
              '[ルール名] TEXT, [表示順] INTEGER, [条件JSON] TEXT, [表示値] TEXT, [色] TEXT, '
              '[登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')
  cur.execute('CREATE INDEX [IX_表示ルールマスタ] ON [表示ルールマスタ] ([ルール名],[表示順])')
  c.commit();created=True
 ensure_audit_columns(c,DISPLAY_RULE_TABLE)
 # 条件が見る列の値（§9.474）。**ルールの全行に同じ値**を書く（ルールの属性だが、表は行単位）。
 add_missing_columns(c,DISPLAY_RULE_TABLE,(('列の値','TEXT'),))
 return created


def set_display_rule(c,name,rows,uid,self_mode='raw'):
 """1つのルールを全置換する(列レイアウトマスタと同じ方式)。

 行の順序がそのまま評価順になる。**空の行(表示値も条件も無い)は捨てる**
 ——編集画面で足しただけの行が保存されて評価順を乱さないように。"""
 import json
 ensure_display_rule_table(c)
 name=str(name or '').strip()[:60]
 if not name:raise ValueError('ルール名を指定してください。')
 cur=c.cursor()
 cur.execute('DELETE FROM [表示ルールマスタ] WHERE [ルール名]=?',[name])
 seq=0
 for row in (rows or []):
  if not isinstance(row,dict):continue
  conds=normalize_rule_conditions(row.get('conditions'))
  # `=`で始まる字は式（§9.464）。式は長くなるので上限を式のほうへ合わせる。
  _t=str(row.get('text') if row.get('text') is not None else '')
  text=_t[:RULE_EXPR_MAX] if _t.startswith('=') else _t[:120]
  color=str(row.get('color') or '').strip()
  if color not in RULE_COLORS:color=''
  if not conds and not text and not color:continue
  seq+=1
  cur.execute('INSERT INTO [表示ルールマスタ] ([ルール名],[表示順],[条件JSON],[表示値],[色],[列の値],'
              '[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,?,?,?,?,Now(),Now())',
              [name,seq,json.dumps(conds,ensure_ascii=False),text,color or None,rule_self_mode(self_mode),uid,uid])
 c.commit()
 return seq


def delete_display_rule(c,name):
 """ルールを丸ごと消す。列側の参照は残るが、無いルール名は読み替えなしとして
 扱う(他マスタと同じ互換ポリシー。参照が残っていても一覧は出る)。"""
 if DISPLAY_RULE_TABLE not in tables(c):return 0
 name=str(name or '').strip()
 if not name:raise ValueError('ルール名を指定してください。')
 cur=c.cursor()
 cur.execute('SELECT COUNT(*) FROM [表示ルールマスタ] WHERE [ルール名]=?',[name])
 n=cur.fetchone()[0]
 cur.execute('DELETE FROM [表示ルールマスタ] WHERE [ルール名]=?',[name])
 c.commit()
 return n


def display_rule_usage(c,name):
 """そのルールを参照している列の一覧(対象と列名)。削除前の確認に使う。"""
 if COLUMN_LAYOUT_TABLE not in tables(c):return []
 have={r[1] for r in c.cursor().execute(f'PRAGMA table_info([{COLUMN_LAYOUT_TABLE}])')}
 if '読み替えルール' not in have:return []
 cur=c.cursor()
 cur.execute('SELECT [対象],[列名] FROM [列レイアウトマスタ] WHERE [読み替えルール]=? '
             'ORDER BY [対象],[表示順]',[str(name or '').strip()])
 return [{'target':str(t or ''),'column':str(col or '')} for t,col in cur.fetchall()]


def _body(x, keys):
    return Body({k: any_ for k in keys}, x)


def _fail(prefix, e):
    return 500, {'error': f'{prefix}: {e}'}


def preset_save(c, x):
    try:
        b = _body(x, ('body', 'name', 'note', 'target')); uid = request_user_id(b)
        target = b.text('target'); name = b.text('name')
        preset_body = b.get('body')
        if not isinstance(preset_body, dict):
            return 400, {'error': '内容(body)の指定が不正です。'}
        pid = save_column_preset(c, target, name, preset_body, uid, note=b.text('note'))
        items = column_presets(c, target)
        return 200, {'ok': True, 'id': pid, 'target': target, 'items': items, 'updated_by': uid, 'message': f'「{name}」として保存しました。'}
    except ValueError as e:
        return 400, {'error': str(e)}
    except Exception as e:
        return _fail('列プリセット保存失敗', e)


def preset_update(c, x):
    try:
        b = _body(x, ('body', 'id', 'name', 'note')); uid = request_user_id(b)
        pid = b.get('id')
        if pid in (None, ''):
            return 400, {'error': 'プリセットIDを指定してください。'}
        name = b.text('name')
        if not name:
            return 400, {'error': 'プリセットの名前を入力してください。'}
        ensure_column_preset_table(c)
        cur = c.cursor()
        cur.execute('SELECT [対象],[内容JSON] FROM [列プリセットマスタ] WHERE [プリセットID]=?', [pid])
        row = cur.fetchone()
        if not row:
            return 404, {'error': 'そのプリセットが見つかりません。'}
        target = row[0]
        preset_body = b.get('body')
        if not isinstance(preset_body, dict):
            try:
                preset_body = json.loads(row[1] or '{}')
            except Exception as _e:
                quiet('保存された値を読めない（既定で続ける）', _e); preset_body = {}
        cur.execute('UPDATE [列プリセットマスタ] SET [名称]=?,[説明]=?,[内容JSON]=?,[更新者ID]=?,[更新日時]=Now() WHERE [プリセットID]=?',
                    [name, b.text('note'), json.dumps(normalize_column_preset(preset_body), ensure_ascii=False), uid, pid])
        c.commit()
        items = column_presets(c, target)
        return 200, {'ok': True, 'id': pid, 'target': target, 'items': items, 'updated_by': uid, 'message': '更新しました。'}
    except Exception as e:
        return _fail('列プリセット更新失敗', e)


def preset_delete(c, x):
    try:
        b = _body(x, ('id', 'target'))
        pid = b.get('id')
        if pid in (None, ''):
            return 400, {'error': 'プリセットIDを指定してください。'}
        target = b.text('target')
        n = delete_column_preset(c, pid)
        items = column_presets(c, target)
        return 200, {'ok': True, 'deleted': n, 'target': target, 'items': items, 'message': '削除しました。'}
    except Exception as e:
        return _fail('列プリセット削除失敗', e)


def rule_save(c, x):
    try:
        b = _body(x, ('name', 'rows', 'self')); uid = request_user_id(b)
        name = b.text('name')
        if not name:
            return 400, {'error': 'ルール名を指定してください。'}
        rows = b.get('rows')
        if rows is not None and not isinstance(rows, list):
            return 400, {'error': 'ルールの行(rows)の指定が不正です。'}
        n = set_display_rule(c, name, rows or [], uid, b.text('self'))
        rules = display_rules(c)
        options = display_rule_options(c)
        return 200, {'ok': True, 'name': name, 'rows': n, 'rules': rules, 'options': options, 'updated_by': uid,
                     'message': f'表示ルール「{name}」を保存しました。'}
    except ValueError as e:
        return 400, {'error': str(e)}
    except Exception as e:
        return _fail('表示ルール保存失敗', e)


def rule_delete(c, x):
    try:
        b = _body(x, ('name',))
        name = b.text('name')
        if not name:
            return 400, {'error': 'ルール名を指定してください。'}
        used = display_rule_usage(c, name)
        n = delete_display_rule(c, name)
        rules = display_rules(c)
        return 200, {'ok': True, 'name': name, 'deleted': n, 'used_by': used, 'rules': rules,
                     'message': f'表示ルール「{name}」を削除しました。'}
    except ValueError as e:
        return 400, {'error': str(e)}
    except Exception as e:
        return _fail('表示ルール削除失敗', e)
