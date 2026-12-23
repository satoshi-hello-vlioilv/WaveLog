"""test_scsnapread.py: 作業予定を「読む側」は写しに書かない（§9.325）

予定の読みは共有の**写し**（`schedule_cache.sqlite3`）を開く。写しは別の要求が同時に写し直して差し替えるので、
開いたままのファイルへ書くと SQLite は「attempt to write a readonly database」で断る。以前は読む前に後から足した列を
**ALTER しており**、写しが差し替わった瞬間の読みが500になっていた（画面では作業スケジュールが開けず、完了の行だけ消えた）。

読むのは Rust の `schedule_repo.rs`（§9.798 で Python の読み手を消した）。固定するのは3つ:
  1. 後から足した列が無い写しを**読み取り専用の接続**で読める（無い列は空・列は足さない・ファイルは1バイトも変わらない）
  2. 表そのものが無い写しは空で返す
  3. 予定の行を書く側（`schedule_plan_write.rs`）は表と列を用意してから書く
"""
import sqlite3
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'tests' / 'lib'))

from core_ask import ask  # noqa: E402 パスを通してから読む

R = []


def rec(name, ok, detail=''):
    R.append((name, ok))
    print(('PASS: ' if ok else 'FAIL: ') + name + (f' -- {detail}' if detail else ''))


OLD_DDL = ('CREATE TABLE [作業予定] ([予定ID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, '
           '[表示順] INTEGER, [種別] TEXT, [ロット番号] TEXT, [検査番号] TEXT, [鋳造番号] TEXT, '
           '[予定名称] TEXT, [明細JSON] TEXT, [固定開始日時] DATETIME, [見積分] INTEGER, [状態] TEXT, '
           '[実績測定ID] TEXT, [備考] TEXT, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, '
           '[登録日時] DATETIME, [更新日時] DATETIME)')


def old_snapshot():
    """検証用フィクスチャと同じ、後から足した3列（親予定ID・登録端末名・更新端末名）を
    持たない写し。"""
    d = Path(tempfile.mkdtemp())
    p = d / 'schedule_cache.sqlite3'
    con = sqlite3.connect(p)
    con.execute(OLD_DDL)
    con.execute("INSERT INTO [作業予定]([設備名],[表示順],[種別],[ロット番号],[有効]) VALUES ('EQ1',1,'作業','L0001',1)")
    con.execute("INSERT INTO [作業予定]([設備名],[表示順],[種別],[ロット番号],[有効]) VALUES ('EQ1',2,'作業','L0002',0)")
    con.commit()
    con.close()
    return p


# ---- 1. 後から足した列が無い写し ----
p = old_snapshot()
before = p.read_bytes()
rows = ask('plan', 'rows', str(p), 'EQ1')
rec('後から足した列が無い写しを読み取り専用で読める', len(rows) == 1 and rows[0][4] == 'L0001', str(rows)[:120])
rec('無い列は空で来る（親予定ID・端末名）', rows[0][18] is None and rows[0][20] is None and rows[0][21] is None, str(rows[0][18:]))
rec('無効の行も頼めば来る', len(ask('plan', 'rows', str(p), 'EQ1', True)) == 2)
one = ask('plan', 'row', str(p), rows[0][0])
rec('1行だけも読める', one is not None and one[4] == 'L0001', str(one)[:80])
rec('読んだだけでは写しが1バイトも変わらない', p.read_bytes() == before)

# ---- 2. 表そのものが無い写し ----
p = Path(tempfile.mkdtemp()) / 'empty.sqlite3'
sqlite3.connect(p).close()
rec('表が無い写しは空', ask('plan', 'rows', str(p), 'EQ1') == [] and ask('plan', 'row', str(p), 1) is None)

# ---- 3. 書く側は表と列を用意する ----
p = old_snapshot()
new_id = ask('plan', 'add', str(p), {'equipment': 'EQ1', 'kind': 'コメント', 'title': 'あとから足した行'})
con = sqlite3.connect(p)
cols = [r[1] for r in con.execute('PRAGMA table_info([作業予定])')]
added = con.execute('SELECT [予定名称],[状態],[有効] FROM [作業予定] WHERE [予定ID]=?', [new_id]).fetchall()
con.close()
rec('書く側は後から足した列を用意してから書く', added == [('あとから足した行', '予定', -1)] and {'親予定ID', '登録端末名', '操作ID', '手入力実績JSON'} <= set(cols), (added, cols))

ng = [n for n, ok in R if not ok]
print(f'\n== {len(R) - len(ng)}/{len(R)} PASS ==')
sys.exit(1 if ng else 0)
