# -*- coding: utf-8 -*-
"""操業データ項目マスタの「表の作成・最初の種・種の足し直し・列の足し方」（Rust・§9.763）。

Rust の口（`/__core/operation/item` の `ensure`・一時のファイルを`path`で渡す）と、凍結した Python 版
（`tests/lib/operation_item_oracle.py` の`ensure_item_table`）に同じ前提を作って流し、**行の中身も目印も同じ**になることを固定する:

  1. 語彙: 種（`ITEM_SEEDS`・`BUILTIN_SEEDS`・`QUALITY_NOTE_SEED`・`SEED_REVISIONS`）が Python の定数と同じ
  2. まっさらなファイル: 表・種・組み込みの欄・品質メモ・改めの目印まで同じ。もう1度流しても増えない（作ったかは False）
  3. 古いマスタ: 母材と品質メモの目印・行が無い／種の値が前のまま／`入力方法`の列が無い（列幅は2倍になる）から上げる
  4. 利用者が消した行は作り直さない（組み込みの行が1つでも在れば種を足さない）
"""
import os, sys, json, tempfile, urllib.request, urllib.error
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
sys.path.insert(0, os.path.join(ROOT, 'tests', 'lib'))
from backend.db_access import connect, path_config_rows       # noqa: E402
from backend.repositories import operation_repo as op         # noqa: E402
import operation_item_oracle as oi                            # noqa: E402

B = 'http://127.0.0.1:5029'
R = []
TABLE = '操業データ項目マスタ'
DROP = {'項目ID', '登録日時', '更新日時'}


def rec(n, ok, d=''):
    R.append(bool(ok)); print(('PASS' if ok else 'FAIL') + ': ' + n + (' -- ' + str(d)[:300] if d else ''))


def post(path, body):
    req = urllib.request.Request(B + path, data=json.dumps(body, ensure_ascii=False).encode(), headers={'Content-Type': 'application/json'})
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            return r.getcode(), json.loads(r.read())
    except urllib.error.HTTPError as e:
        try:
            return e.code, json.loads(e.read())
        except Exception:
            return e.code, {}


def fresh(name):
    p = Path(tempfile.mkdtemp()) / name
    return p, connect(p, False, 'sqlite')


def rust_ensure(p):
    code, out = post('/__core/operation/item', {'op': 'ensure', 'path': str(p)})
    return out if code == 200 and out.get('ok') else {'error': out, 'code': code}


def snap(c):
    """行（時刻と行IDを除く・項目IDの順）と、パス設定マスタの目印の鍵。"""
    rows = []
    for r in c.cursor().execute(f'SELECT * FROM [{TABLE}] ORDER BY [項目ID]').fetchall():
        names = [d[0] for d in c.cursor().execute(f'SELECT * FROM [{TABLE}] LIMIT 0').description]
        rows.append(json.dumps({k: v for k, v in zip(names, r) if k not in DROP}, ensure_ascii=False, sort_keys=True, default=str))
    marks = sorted(k for k in path_config_rows(c) if k.startswith('__op_'))
    return rows, marks


def same(name, pc, rc):
    ps, rs = snap(pc), snap(rc)
    ok = ps == rs
    d = ''
    if not ok:
        a, b = ps[0], rs[0]
        d = f'行 Python={len(a)} Rust={len(b)}・目印 Python={ps[1]} Rust={rs[1]}'
        for x, y in zip(a, b):
            if x != y:
                d += f' 例: Python={x[:160]} Rust={y[:160]}'; break
    rec(name, ok, d)
    return ok


# ---- 1. 語彙 ----
code, v = post('/__core/operation/item', {'op': 'vocab'})
v = v.get('vocab', {}) if code == 200 else {}
rec('語彙: 自由項目の種（ITEM_SEEDS・最小最大は全部 None）が Python と同じ',
    v.get('ITEM_SEEDS') == [[g, n, k, d, ch, u] for (g, n, k, d, lo, hi, ch, u) in oi.ITEM_SEEDS]
    and all(x[4] is None and x[5] is None for x in oi.ITEM_SEEDS))
rec('語彙: 組み込みの種（BUILTIN_SEEDS）が Python と同じ', v.get('BUILTIN_SEEDS') == [list(x) for x in op.BUILTIN_SEEDS])
rec('語彙: 品質メモの種が Python と同じ', v.get('QUALITY_NOTE_SEED') == list(oi.QUALITY_NOTE_SEED))
rec('語彙: 種の値の改め（SEED_REVISIONS）が Python と同じ', v.get('SEED_REVISIONS') == [list(x) for x in oi.SEED_REVISIONS])

# ---- 2. まっさらなファイル ----
pp, pc = fresh('p.sqlite3')
rp, rc = fresh('r.sqlite3')
a = oi.ensure_item_table(pc)
b = rust_ensure(rp)
rec('まっさら: 作ったかが同じ（True）', a is True and b.get('created') is True, f'{a} {b}')
same('まっさら: 行（種・組み込み・品質メモ）と目印が同じ', pc, rc)
n1 = len(snap(rc)[0])
rec('まっさら: 種の行が入っている', n1 >= len(oi.ITEM_SEEDS) + len(oi.BUILTIN_SEEDS), n1)
b2 = rust_ensure(rp)
oi.ensure_item_table(pc)
rec('2回目: 作ったかは False・行も目印も増えない', b2.get('created') is False and len(snap(rc)[0]) == n1, b2)
same('2回目: Python 版と同じ', pc, rc)

# ---- 3. 古いマスタから上げる ----


def old_master(name):
    """作ってから、母材・品質メモの目印と行・改めの目印を消し、クリアランスを前の値へ戻す（前の版のマスタの姿）。"""
    p, c = fresh(name)
    oi.ensure_item_table(c)
    cur = c.cursor()
    cur.execute(f"DELETE FROM [{TABLE}] WHERE [組み込みキー] IN ({','.join('?' * len(oi._MOTHER_KEYS))})", list(oi._MOTHER_KEYS))
    cur.execute(f"DELETE FROM [{TABLE}] WHERE [項目名]=? AND [置き場]=?", [oi.QUALITY_NOTE_SEED[1], oi.PLACE_QUALITY])
    cur.execute(f"UPDATE [{TABLE}] SET [小数桁]=1 WHERE [項目名]='スリット クリアランス'")
    c.commit()
    cur.execute("DELETE FROM [パス設定マスタ] WHERE [設定キー] LIKE '\\_\\_op\\_%' ESCAPE '\\'")
    c.commit()
    return p, c


pp, pc = old_master('p2.sqlite3')
rp, rc = old_master('r2.sqlite3')
m0 = snap(rc)
rec('古い: 前提（母材の行・目印が無い）', not m0[1] and len(m0[0]) < n1, (len(m0[0]), m0[1]))
a = oi.ensure_item_table(pc)
b = rust_ensure(rp)
rec('古い: 作ったかは False', a is False and b.get('created') is False, f'{a} {b}')
same('古い: 母材の欄・品質メモ・種の値の改めが同じ', pc, rc)
rec('古い: クリアランスは小数2桁へ改まる',
    [r[0] for r in rc.cursor().execute(f"SELECT [小数桁] FROM [{TABLE}] WHERE [項目名]='スリット クリアランス'")] == [2])
rec('古い: 母材の欄が戻り・品質メモが入る', len(snap(rc)[0]) == n1, (len(snap(rc)[0]), n1))

# 利用者が選び直した値は、目印があれば上書きしない
rc.cursor().execute(f"UPDATE [{TABLE}] SET [小数桁]=3 WHERE [項目名]='スリット クリアランス'"); rc.commit()
pc.cursor().execute(f"UPDATE [{TABLE}] SET [小数桁]=3 WHERE [項目名]='スリット クリアランス'"); pc.commit()
rust_ensure(rp); oi.ensure_item_table(pc)
same('古い: 目印があれば利用者が選び直した値を上書きしない', pc, rc)
rec('古い: 3桁のまま', [r[0] for r in rc.cursor().execute(f"SELECT [小数桁] FROM [{TABLE}] WHERE [項目名]='スリット クリアランス'")] == [3])

# ---- 4. 入力方法の列が無い（12マス前）----


def pre_widget(name):
    p, c = fresh(name)
    oi.ensure_item_table(c)
    cur = c.cursor()
    cur.execute(f"UPDATE [{TABLE}] SET [列幅]=3 WHERE [項目名]='リール径'")
    cur.execute(f"UPDATE [{TABLE}] SET [列幅]=0 WHERE [項目名]='運転方式'")
    c.commit()
    cur.execute(f'ALTER TABLE [{TABLE}] DROP COLUMN [入力方法]')
    c.commit()
    return p, c


pp, pc = pre_widget('p3.sqlite3')
rp, rc = pre_widget('r3.sqlite3')
oi.ensure_item_table(pc)
rust_ensure(rp)
same('入力方法の列が無い: 列を足し、列幅が2倍になる所まで同じ', pc, rc)
rec('入力方法の列が無い: 列幅 3→6・0 は 0のまま',
    [r[0] for r in rc.cursor().execute(f"SELECT [列幅] FROM [{TABLE}] WHERE [項目名]='リール径'")] == [6]
    and [r[0] for r in rc.cursor().execute(f"SELECT [列幅] FROM [{TABLE}] WHERE [項目名]='運転方式'")] == [0])
rust_ensure(rp)
rec('入力方法の列が有る2回目は列幅を倍にしない',
    [r[0] for r in rc.cursor().execute(f"SELECT [列幅] FROM [{TABLE}] WHERE [項目名]='リール径'")] == [6])

# ---- 5. 利用者が消した行は作り直さない ----


def deleted(name):
    p, c = fresh(name)
    oi.ensure_item_table(c)
    c.cursor().execute(f"DELETE FROM [{TABLE}] WHERE [項目名]='リール径'"); c.commit()
    return p, c


pp, pc = deleted('p4.sqlite3')
rp, rc = deleted('r4.sqlite3')
oi.ensure_item_table(pc)
rust_ensure(rp)
same('消した行は戻らない（目印がある・組み込みの行が在る）', pc, rc)
rec('消した行は戻らない: リール径が無いまま',
    not rc.cursor().execute(f"SELECT 1 FROM [{TABLE}] WHERE [項目名]='リール径'").fetchall())

bad = R.count(False)
print(f'\n合計 {len(R)} / FAIL {bad}')
sys.exit(1 if bad else 0)
