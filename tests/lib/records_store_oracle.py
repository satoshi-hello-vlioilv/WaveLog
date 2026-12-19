"""records_store_oracle.py: 測定記録（[Web測定バックアップ]）の書き手の**Python 版の写し**（§9.776・凍結）。

書き手は Rust の`desktop/core/src/records_store.rs`の1か所へ移した（本番の Python からは消してある）。この写しは
**Python 版が何と書いていたか**を残し、`test_recstore.py`（Rust の書き手との突き合わせ）が使う。Python 側を消す段（P7）で、
この写しだけが残る。
"""
from backend.db_access import add_missing_columns, tables

AUDIT = (('登録者ID', 'TEXT'), ('登録端末名', 'TEXT'), ('更新者ID', 'TEXT'), ('更新端末名', 'TEXT'),
         ('登録日時', 'DATETIME'), ('更新時刻ISO', 'TEXT'))


def ensure(c):
    if 'Web測定バックアップ' not in tables(c):
        c.cursor().execute('CREATE TABLE [Web測定バックアップ] ([記録ID] TEXT, [設備] TEXT, [ロット番号] TEXT, [検査番号] TEXT, '
                           '[鋳造番号] TEXT, [状態] TEXT, [更新日時] DATETIME, [圧縮形式] TEXT, [ペイロード] TEXT)')
        c.commit()
    add_missing_columns(c, 'Web測定バックアップ', AUDIT)


def save(c, x, user, pc):
    """Python 版の保存（`routes/measurement.py` の`backup`の書く部分）。`x`は口へ渡す辞書と同じ形。"""
    ensure(c)
    cur = c.cursor()
    cur.execute('SELECT [登録者ID],[登録端末名],[登録日時] FROM [Web測定バックアップ] WHERE [記録ID]=?', [x['id']])
    prev = cur.fetchone() or (None, None, None)
    created_by = x.get('created_by', '').strip() or str(prev[0] or '').strip() or user
    created_pc = x.get('created_pc', '').strip() or str(prev[1] or '').strip() or pc
    created_at = x.get('created_at', '').strip() or (prev[2] if prev[2] else None)
    cur.execute('DELETE FROM [Web測定バックアップ] WHERE [記録ID]=?', [x['id']])
    cur.execute('INSERT INTO [Web測定バックアップ] ([記録ID],[設備],[ロット番号],[検査番号],[鋳造番号],[状態],[更新日時],[圧縮形式],[ペイロード],'
                '[登録者ID],[登録端末名],[更新者ID],[更新端末名],[登録日時],[更新時刻ISO]) VALUES (?,?,?,?,?,?,Now(),?,?,?,?,?,?,?,?)',
                [x['id'], x.get('equipment', ''), x.get('lotNo', ''), x.get('inspectionNo', ''), x.get('castingNo', ''),
                 x.get('status', '編集中'), x.get('codec', 'delimiter-v1'), x['payload'],
                 created_by, created_pc, user, pc, created_at, x.get('updated_at_iso', '').strip()[:40]])
    c.commit()


def delete(c, ids):
    """Python 版の削除（持っているファイルへ流す部分）。消した行数を返す。"""
    ensure(c)
    cur = c.cursor()
    n = 0
    for rid in ids:
        cur.execute('DELETE FROM [Web測定バックアップ] WHERE [記録ID]=?', [rid])
        n += cur.rowcount or 0
    c.commit()
    return n
