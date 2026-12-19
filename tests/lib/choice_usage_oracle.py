"""choice_usage_oracle.py: 選択履歴マスタの書き手の**Python 版の写し**（§9.771・凍結）。

書き手は Rust の`desktop/core/src/choice_usage.rs`の1か所へ移した（本番の Python からは消してある）。この写しは
**Python 版が何と答えていたか**を残し、`test_choiceusage.py`（Rust の書き手との突き合わせ）が使う。Python 側を消す段（P7）で、
この写しだけが残る。
"""
from backend.db_access import ensure_audit_columns, tables
from backend.textnorm import normalize_equipment_name

TABLE = '選択履歴マスタ'


def ensure(c):
    names = tables(c)
    created = False
    if TABLE not in names:
        cur = c.cursor()
        cur.execute('CREATE TABLE [選択履歴マスタ] ([ID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [項目] TEXT, [値] TEXT, '
                    '[使用回数] INTEGER, [最終使用日時] DATETIME, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')
        cur.execute('CREATE INDEX [IX_選択履歴マスタ_設備項目] ON [選択履歴マスタ] ([設備名],[項目])')
        c.commit()
        created = True
    ensure_audit_columns(c, TABLE)
    return created


def bump(c, equipment, picks, uid):
    equipment = str(equipment or '').strip()
    if not equipment:
        raise ValueError('設備名を指定してください。')
    ensure(c)
    cur = c.cursor()
    n = 0
    for field, value in (picks or {}).items():
        f = str(field or '').strip()
        v = str(value or '').strip()
        if not f or not v or v == '-':
            continue
        cur.execute('SELECT [ID],[設備名] FROM [選択履歴マスタ] WHERE [項目]=? AND [値]=?', [f, v])
        target = normalize_equipment_name(equipment)
        rid = next((r[0] for r in cur.fetchall() if normalize_equipment_name(r[1]) == target), None)
        if rid is None:
            cur.execute('INSERT INTO [選択履歴マスタ] ([設備名],[項目],[値],[使用回数],[最終使用日時],[登録者ID],[更新者ID],[登録日時],[更新日時]) '
                        'VALUES (?,?,?,1,Now(),?,?,Now(),Now())', [equipment, f, v, uid, uid])
        else:
            cur.execute('UPDATE [選択履歴マスタ] SET [使用回数]=Nz([使用回数],0)+1,[最終使用日時]=Now(),[更新者ID]=?,[更新日時]=Now() WHERE [ID]=?',
                        [uid, rid])
        n += 1
    c.commit()
    return n


def post(c, x):
    """`POST /api/measurement/choice-usage`（状態コード, 本文）。"""
    equipment = str(x.get('equipment') or '').strip()
    picks = x.get('picks') or {}
    uid = str(x.get('user_id') or '').strip()
    if not equipment:
        return 400, {'error': '設備名を指定してください。'}
    if not isinstance(picks, dict):
        return 400, {'error': 'picksはオブジェクトで指定してください。'}
    try:
        return 200, {'ok': True, 'counted': bump(c, equipment, picks, uid)}
    except Exception as e:
        return 500, {'error': str(e)}
