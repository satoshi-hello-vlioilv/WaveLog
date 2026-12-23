"""access_master_oracle.py: 試験が使う、空の一時 DB へアクセス権限マスタの表を作る道具。

本番で表を作るのは Rust の`access_master.rs`の1か所（§9.764・§9.787）。登録・更新・削除の答えは試験表
（`tests/fixtures/parity/access_master.json`）へ凍結したので、前の Python 版の写しは消した。
"""
from backend.db_access import add_missing_columns, ensure_audit_columns, tables
from backend.repositories.master_repo import ACCESS_PERMISSION_TABLE

_ADDED = (('スケジュール可否', 'INTEGER'), ('現場段取り可否', 'INTEGER'), ('現場段取り対象設備', 'TEXT'),
          ('権限区分', 'TEXT'), ('マスタ編集', 'TEXT'), ('表示列編集', 'TEXT'))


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
    add_missing_columns(c, ACCESS_PERMISSION_TABLE, _ADDED)
    return created
