"""schedule_display_oracle.py: スケジュール列表示・内容表示の2表の書き手の**Python 版の写し**（§9.769・凍結）。

書き手は Rust の`desktop/core/src/schedule_display.rs`の1か所へ移した（本番の Python からは消してある）。この写しは
**Python 版が何と答えていたか**を残し、`test_schedisplay.py`（Rust の書き手との突き合わせ）が使う。
Python 側を消す段（P7）で、この写しだけが残る。
"""
from backend.db_access import ensure_audit_columns, tables
from backend.access_mode import request_user_id
from backend.repositories.master_repo import normalize_equipment_name
from column_layout_oracle import column_edit_check

SCHEDULE_COLUMN_TABLE='スケジュール列表示マスタ'
SCHEDULE_CONTENT_TABLE='スケジュール内容表示マスタ'

def ensure_schedule_column_table(c):
 names=tables(c);created=False
 if SCHEDULE_COLUMN_TABLE not in names:
  cur=c.cursor()
  cur.execute('CREATE TABLE [スケジュール列表示マスタ] ([ID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [列名] TEXT, [表示順] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')
  cur.execute('CREATE INDEX [IX_スケジュール列表示マスタ_設備] ON [スケジュール列表示マスタ] ([設備名])')
  c.commit();created=True
 ensure_audit_columns(c,SCHEDULE_COLUMN_TABLE)
 return created

def set_schedule_columns(c,equipment,column_names,uid):
 # 指定設備の選択列を column_names の内容へ完全同期する(既存行を全削除して
 # 作り直す、稼働カレンダーマスタcalendar_syncと同じ全置換方式)。空リストを
 # 渡すと「未設定(全列表示)」へ戻る。
 ensure_schedule_column_table(c)
 equipment=str(equipment or '').strip()
 if not equipment:raise ValueError('設備名を指定してください。')
 cur=c.cursor()
 cur.execute('SELECT [ID],[設備名] FROM [スケジュール列表示マスタ]')
 target=normalize_equipment_name(equipment)
 existing_ids=[r[0] for r in cur.fetchall() if normalize_equipment_name(r[1])==target]
 for rid in existing_ids:
  cur.execute('DELETE FROM [スケジュール列表示マスタ] WHERE [ID]=?',[rid])
 order=0
 for name in (column_names or []):
  name=str(name or '').strip()
  if not name:continue
  order+=1
  cur.execute('INSERT INTO [スケジュール列表示マスタ] ([設備名],[列名],[表示順],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,?,Now(),Now())',
              [equipment,name,order,uid,uid])
 c.commit()
 return order

def ensure_schedule_content_table(c):
 names=tables(c);created=False
 if SCHEDULE_CONTENT_TABLE not in names:
  cur=c.cursor()
  cur.execute('CREATE TABLE [スケジュール内容表示マスタ] ([ID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [項目名] TEXT, [表示順] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')
  cur.execute('CREATE INDEX [IX_スケジュール内容表示マスタ_設備] ON [スケジュール内容表示マスタ] ([設備名])')
  c.commit();created=True
 ensure_audit_columns(c,SCHEDULE_CONTENT_TABLE)
 return created

def set_schedule_content_items(c,equipment,item_names,uid):
 # set_schedule_columnsと同じ全置換方式。渡された順序がそのまま表示順になる。
 ensure_schedule_content_table(c)
 equipment=str(equipment or '').strip()
 if not equipment:raise ValueError('設備名を指定してください。')
 cur=c.cursor()
 cur.execute('SELECT [ID],[設備名] FROM [スケジュール内容表示マスタ]')
 target=normalize_equipment_name(equipment)
 for rid in [r[0] for r in cur.fetchall() if normalize_equipment_name(r[1])==target]:
  cur.execute('DELETE FROM [スケジュール内容表示マスタ] WHERE [ID]=?',[rid])
 order=0
 for name in (item_names or []):
  name=str(name or '').strip()
  if not name:continue
  order+=1
  cur.execute('INSERT INTO [スケジュール内容表示マスタ] ([設備名],[項目名],[表示順],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,?,Now(),Now())',
              [equipment,name,order,uid,uid])
 c.commit()
 return order


def save(c,kind,x,level=''):
 """`POST /api/schedule-column-master`／`-content-master`の本体（状態コード, 本文）。`level`＝端末の「表示列の編集」。"""
 uid=request_user_id(x)
 equipment=str(x.get('equipment') or '').strip()
 col=(kind=='column')
 lst=x.get('columns' if col else 'items')
 if not equipment:return 400,{'error':'設備名を指定してください。'}
 if not isinstance(lst,list):return 400,{'error':'列の指定が不正です。' if col else '項目の指定が不正です。'}
 ok,why=column_edit_check(level,'','')
 if not ok:return 403,{'error':why,'code':'column-edit'}
 n=(set_schedule_columns if col else set_schedule_content_items)(c,equipment,lst,uid)
 return 200,{'ok':True,'equipment':equipment,'saved':n,'updated_by':uid,
             'message':'表示列を保存しました。' if col else '内容欄の項目を保存しました。'}
