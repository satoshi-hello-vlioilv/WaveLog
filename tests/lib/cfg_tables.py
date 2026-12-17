# -*- coding: utf-8 -*-
"""設定系マスタ（稼働カレンダー・勤務体系）の表を、試験の作業用 DB へ素の SQL で置く道具。

書き手は Rust（§9.751）で、Python には表を作る・書く関数が無い。**読む側の試験**が自分の DB へ材料を置くときだけ使う
（本物の書く道は HTTP を通す`test_cfgmaster.py`が見張る）。
"""


def make_calendar(c):
    c.execute('CREATE TABLE IF NOT EXISTS [稼働カレンダーマスタ] ([カレンダーID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [区分] TEXT, '
              '[曜日] INTEGER, [日付] TEXT, [稼働] INTEGER, [開始時刻] TEXT, [終了時刻] TEXT, [表示順] INTEGER, [有効] INTEGER, '
              '[登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')


def calendar_set(c, equipment, entries, uid='tests'):
    """その設備のカレンダーを全置換する（Rust の`calendar_sync`と同じ形の`entries`）。"""
    make_calendar(c)
    c.execute('DELETE FROM [稼働カレンダーマスタ] WHERE [設備名]=?', [equipment])
    for i, e in enumerate(entries or [], start=1):
        kind = e['kind']
        c.execute('INSERT INTO [稼働カレンダーマスタ] ([設備名],[区分],[曜日],[日付],[稼働],[開始時刻],[終了時刻],[表示順],[有効],[登録者ID],[更新者ID]) '
                  'VALUES (?,?,?,?,?,?,?,?,-1,?,?)',
                  [equipment, kind, e.get('weekday') if kind == '曜日' else None, str(e.get('date') or '') if kind == '特異日' else None,
                   1 if e.get('active', True) else 0, str(e.get('start') or ''), str(e.get('end') or ''), i * 10, uid, uid])
    c.commit()


def make_shift(c):
    c.execute('CREATE TABLE IF NOT EXISTS [勤務体系マスタ] ([勤務体系ID] INTEGER PRIMARY KEY AUTOINCREMENT, [適用設備] TEXT, [名称] TEXT, [表示順] INTEGER, '
              '[有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')
    c.execute('CREATE TABLE IF NOT EXISTS [勤務区分マスタ] ([勤務区分ID] INTEGER PRIMARY KEY AUTOINCREMENT, [勤務体系ID] INTEGER, [名称] TEXT, '
              '[開始時刻] TEXT, [終了時刻] TEXT, [表示順] INTEGER, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, '
              '[更新日時] DATETIME, [日付補正] INTEGER)')
    c.execute('CREATE TABLE IF NOT EXISTS [勤務体系設備マスタ] ([ID] INTEGER PRIMARY KEY AUTOINCREMENT, [勤務体系ID] INTEGER, [設備名] TEXT, '
              '[登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')


def shift_set(c, name, segments, equipment=(), uid='tests'):
    """勤務体系を1つ置く（`segments`＝`{name,start,end,dayOffset?}`）。体系IDを返す。"""
    make_shift(c)
    cur = c.execute("INSERT INTO [勤務体系マスタ] ([適用設備],[名称],[表示順],[有効],[登録者ID],[更新者ID]) VALUES ('',?,10,-1,?,?)", [name, uid, uid])
    pid = cur.lastrowid
    for eq in equipment:
        c.execute('INSERT INTO [勤務体系設備マスタ] ([勤務体系ID],[設備名],[登録者ID],[更新者ID]) VALUES (?,?,?,?)', [pid, eq, uid, uid])
    for i, s in enumerate(segments, start=1):
        c.execute('INSERT INTO [勤務区分マスタ] ([勤務体系ID],[名称],[開始時刻],[終了時刻],[表示順],[有効],[日付補正],[登録者ID],[更新者ID]) '
                  'VALUES (?,?,?,?,?,-1,?,?,?)', [pid, s['name'], s['start'], s['end'], i * 10, s.get('dayOffset'), uid, uid])
    c.commit()
    return pid
