"""パス設定マスタへ1項目を書く道具（§9.806 で消した`backend/db_access.py`の版）。凍結した Python 版の書き手と、前の版のマスタを作る網が使う。"""
from backend.db_access import ensure_audit_columns, tables
from backend.path_config import PATH_CONFIG_TABLE


def ensure_path_config_table(c):
 names=tables(c);created=False
 if PATH_CONFIG_TABLE not in names:
  cur=c.cursor()
  cur.execute('CREATE TABLE [パス設定マスタ] ([設定キー] TEXT PRIMARY KEY, [設定値] TEXT, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')
  c.commit();created=True
 ensure_audit_columns(c,PATH_CONFIG_TABLE)
 return created



def set_path_config(c,key,value,uid):
 """1項目を更新する。valueが空文字/Noneなら行を削除して既定値へ戻す
 (他マスタの完全同期方式と違い、こちらは1キーずつ独立して保存する)。"""
 ensure_path_config_table(c)
 value=str(value).strip() if value not in (None,'') else ''
 cur=c.cursor()
 if not value:
  cur.execute('DELETE FROM [パス設定マスタ] WHERE [設定キー]=?',[key])
 else:
  cur.execute('SELECT [設定キー] FROM [パス設定マスタ] WHERE [設定キー]=?',[key])
  if cur.fetchone():
   cur.execute('UPDATE [パス設定マスタ] SET [設定値]=?,[更新者ID]=?,[更新日時]=Now() WHERE [設定キー]=?',[value,uid,key])
  else:
   cur.execute('INSERT INTO [パス設定マスタ] ([設定キー],[設定値],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?,?,?,?,Now(),Now())',[key,value,uid,uid])
 c.commit()

