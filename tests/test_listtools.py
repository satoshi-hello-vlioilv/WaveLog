"""test_listtools.py: 一覧の道具のサーバー側（§9.591）——スライサーの「どれかと同じ」・色付けの当たり・数

============================================================
利用者の指示
------------------------------------------------------------
「仕掛情報や品質情報、作業スケジュールの仕掛一覧や作業スケジュール表に関しても上部メニューの構成の不満や
 UIサイズのバラバラ感が残っており…別リポジトリのLotScopeのメニューなどのUIの内容構成や配置が非常に優秀で
 参考になると思うので不足している機能は実装し」（足す機能は利用者に選んでもらった: Excel に出力・一覧の拡大・
 表示の設定の書き出し／読み込み・スライサー・色付け）

固定すること（サーバーの答え。画面は `test_listtools.js`）:
 1. 「どれかと同じ」（`in`）: 並びのどれかに当たる・空の字は空欄（NULL も''も）・読めない並びは何にも当たらない
 5. 一覧・スライサー・色付けの数は同じ絞り込み（`filter_sql.search_filter_where`）を読む
（2〜4＝色付けの決まり・ページの当たり・全件の数は Rust の `tableview.rs`・試験表 `tableget`＝§9.659）

**材料は自分で作る**（一時フォルダの SQLite）。サーバーは要らない（1段目・純粋な網）。
============================================================
"""
import json
import pathlib
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

from backend.sqlite_io import connect  # noqa: E402 パスを通してから読む
from backend import filter_sql  # noqa: E402 パスを通してから読む

R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl_listtools_'))
c = connect(tmp / 'w.sqlite3', False)
c.execute('CREATE TABLE t (ロット TEXT, 材質 TEXT, 板幅 TEXT)')
data = [('L1', 'A5052', '1000'), ('L2', 'A1100', '1,250'), ('L3', None, '900'), ('L4', '', '1300'), ('L5', 'A3004', '12A')]
c.executemany('INSERT INTO t VALUES (?,?,?)', data)
c.commit()
cs = ['ロット', '材質', '板幅']


def lots(filters, q=''):
    parts, params = filter_sql.search_filter_where(cs, q, json.dumps(filters))
    where = (' WHERE ' + ' AND '.join(parts)) if parts else ''
    return [r[0] for r in c.execute('SELECT ロット FROM t' + where + ' ORDER BY ロット', params).fetchall()]


# ---- 1 ----
rec('1: 「どれかと同じ」は並びのどれかに当たる', lots([{'column': '材質', 'op': 'in', 'value': ['A5052', 'A3004']}]) == ['L1', 'L5'])
rec('1: 空の字は空欄（NULL も\'\'も）', lots([{'column': '材質', 'op': 'in', 'value': ['']}]) == ['L3', 'L4'])
rec('1: 字で来た並び（JSON）も読む', lots([{'column': '材質', 'op': 'in', 'value': '["A1100"]'}]) == ['L2'])
rec('1: 読めない並びは何にも当たらない', lots([{'column': '材質', 'op': 'in', 'value': 'A1100'}]) == [])
rec('1: 空の並びも何にも当たらない', lots([{'column': '材質', 'op': 'in', 'value': []}]) == [])

# ---- 5 ----
# （2〜4＝色付けの決まり・ページの当たり・全件の数は Rust の `tableview.rs`。試験表 `tableget`＝§9.659 が見張る）
rec('5: 検索の字もスライサー・色付けと同じ絞り込みに効く', lots([], q='A11') == ['L2'])

print(f'== {sum(R)}/{len(R)} PASS ==')
sys.exit(0 if all(R) else 1)
