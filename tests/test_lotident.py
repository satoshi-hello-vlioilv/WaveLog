"""test_lotident.py: 同じロットを見分ける決まり（ロットの見分け方・§9.612）

============================================================
利用者の指示
------------------------------------------------------------
「仕掛一覧から作業スケジュールを組み込む際に、ロットを消し込む処理の条件も見えないので、こちらも設定ができるように
 汎用化して組み込んでください。過去の完了ロットと同じ番号が来たら同じロットナンバーを表示できない可能性もあるので
 条件も、ロット番号、鋳造番号、製造材質、BOX番号といった組み合わせかつ複数回同一工程を通るものでも正しく
 スケジューリングで区別できるようにしたい」
答え: 「区別の列も設定で選ぶ」（鍵の列の組と、回数を見分ける列の両方を設定で選ぶ）。

物差し（**直す前にも同じ材料で測った**・前の値は §9.612 の決定記録）:
 L1. 同じロットを2回目に組んだ予定は、1回目の測定の記録で「完了」にならない（予定のまま）
 L2. 2回目の記録が来たら、1回目の予定は1回目の記録・2回目の予定は2回目の記録に当たる（1件の記録は1本の予定にだけ）
 L3. 見分け方の答えは1箇所（Rust の`lot_identity::identity()`）。既定は ロット番号・鋳造番号・製造材質
 L4. 鍵の列はデータソース（役割「作業」）の行で変えられる（BOX番号を足す・区別の列を足す）
 L5. 鍵は書き方の違いを同じと読む（全角・半角・大小・前後の空白）・区別の列の値が違えば別の回
 L7. 変える口（`/api/schedule/lot-identity`）: 役割「仕掛」の行の1列へ書く・閲覧モードでは断る・既定と同じなら空で残す
 L6. 予定の行は鍵（`lotKey`）を持ち、仕掛一覧の行（`/api/table`の`__lotKey`）も同じ1箇所で作る（画面は鍵を作らない）

**材料は自分で作る**（一時フォルダの共有DB・設定DB）。サーバーは要らない（1段目・純粋な網）。
============================================================
"""
import json
import pathlib
import shutil
import sqlite3
import sys
import tempfile
from datetime import datetime, timedelta

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT), str(ROOT / 'tests' / 'lib')]

from core_ask import ask  # noqa: E402 パスを通してから読む
from own_app import App  # noqa: E402 パスを通してから読む
from plan_lab import Lab, record  # noqa: E402 パスを通してから読む

R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


EQ = '見分け試験設備'
NOW = datetime.now().replace(second=0, microsecond=0)
DEFAULT = ['ロット番号', '鋳造番号', '製造材質']
T1 = NOW - timedelta(days=3)       # 1回目を組んだ
T2 = NOW - timedelta(hours=5)      # 2回目を組んだ


def row(key, at):
    names = {'castingNo': 'C1', 'ロット番号': 'LX', '鋳造番号': 'C1', '製造材質': 'A5052'}
    return (key, '作業', 'LX', 60, {'鋳造番号': 'C1', '登録日時': at.strftime('%Y-%m-%d %H:%M:%S')}, names)


def rec_of(rid, start):
    return record(rid, 'LX', start, start + timedelta(minutes=50), equipment=EQ, casting='C1', created=start)


def key_of(r, conf=None):
    return ask('lot_identity', 'key_of', r, conf)


with Lab(EQ, NOW) as lab:
    # ---- L1: 2回目の予定は1回目の記録で完了にならない ----
    c1 = lab.plan('l1', [row('A1', T1), row('A2', T2)])
    b1 = c1.expand(records=[rec_of('r1', T1 + timedelta(hours=2))])[1]
    rec('L1: 同じロットの2回目の予定は、1回目の記録で完了にならない（予定のまま）',
        b1['A1']['state'] == '完了' and b1['A2']['state'] == '予定', (b1['A1']['state'], b1['A2']['state']))

    # ---- L2: 記録が2件なら、それぞれの予定に当たる ----
    b2 = c1.expand(records=[rec_of('r1', T1 + timedelta(hours=2)), rec_of('r2', T2 + timedelta(hours=1))])[1]
    got = ((b2['A1'].get('actualRecordId') or ''), (b2['A2'].get('actualRecordId') or ''))
    rec('L2: 1回目の予定は1回目の記録・2回目の予定は2回目の記録に当たる', got == ('r1', 'r2'), got)

    # ---- L3: 既定 ----
    ident = ask('lot_identity', 'parse', None)
    rec('L3: 見分け方の既定は ロット番号・鋳造番号・製造材質', ident[:2] == [DEFAULT, []], ident)

    # ---- L4・L5: 設定で変えられる・書き方の違いを同じと読む・区別の列 ----
    raw = {'keys': DEFAULT + ['BOX番号'], 'pass': ['前工程実績_作業終了_日付']}
    conf = ask('lot_identity', 'parse', raw)
    r_a = {'ロット番号': 'ｌｘ１ ', '鋳造番号': 'c1', '製造材質': 'A5052', 'BOX番号': 'B7', '前工程実績_作業終了_日付': '2026-10-01'}
    r_b = dict(r_a, **{'ロット番号': 'LX1'})
    r_c = dict(r_b, **{'前工程実績_作業終了_日付': '2026-10-14'})
    r_d = dict(r_b, **{'BOX番号': 'B8'})
    rec('L4: 鍵の列に BOX番号・区別の列を足せる（並びを保つ）',
        conf[:2] == [raw['keys'], raw['pass']], conf)
    rec('L5: 全角・半角・大小・前後の空白の違いは同じロット', key_of(r_a, raw) == key_of(r_b, raw), (key_of(r_a, raw), key_of(r_b, raw)))
    rec('L5: 区別の列（前工程の終了日）が違えば別の回・BOX番号が違えば別のロット',
        key_of(r_b, raw) != key_of(r_c, raw) and key_of(r_b, raw) != key_of(r_d, raw))
    bad = ask('lot_identity', 'parse', '壊れた{')
    rec('L4: 読めない設定は既定へ倒し、理由を言う', bad[0] == DEFAULT and bad[2], bad)

    # ---- L6: 予定の行は鍵を持ち、一覧の行の作り方と同じ答え ----
    k_plan = b1['A2'].get('lotKey')
    rec('L6: 予定の行は鍵（lotKey）を持つ', bool(k_plan), k_plan)
    rows = [{'ロット番号': 'ｌｘ', '鋳造番号': 'ｃ1', '製造材質': ' a5052'}, {'ﾛｯﾄ番号': 'LX', 'CYNO': 'C1', 'LTA': 'A5052'}, {'ロット番号': ''}]
    keys = [key_of(r) for r in rows]
    rec('L6: 仕掛の行の鍵（一覧の応答の __lotKey）は予定の行と同じ作り方（別名の列でも同じ・ロット番号が空なら鍵なし）',
        keys[0] == keys[1] == k_plan and keys[2] == '', keys)

# ---- L7: 画面の口（1台ぶんのアプリを実際に起こす） ----
PATH = '/api/schedule/lot-identity'
tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl-lotident-'))
app = App(tmp / 'pc')
try:
    def saved():
        c = sqlite3.connect(app.home / 'db' / 'master.sqlite3')
        try:
            return c.execute("SELECT [ロット識別JSON],[更新者ID] FROM [データソースマスタ] WHERE [役割]='仕掛'").fetchone()
        finally:
            c.close()

    app.mode('edit')
    g = app.call(PATH)[1]
    rec('L7: 決めていなければ既定を答え、変えられる端末だと言う',
        g['identity'] == {'keys': DEFAULT, 'pass': [], 'note': '', 'isDefault': True} and g['defaults'] == DEFAULT and g['canSet'] and not g['deniedReason'], g)
    want = {'keys': ['ロット番号', 'BOX番号'], 'pass': ['前工程実績_作業終了_日付']}
    app.mode('schedule')                   # 作業スケジュールの画面から変える
    code, p = app.call(PATH, dict(want, user_id='taro'))
    rec('L7: スケジュールモードから変えられ、すぐ効く', code == 200 and p['identity'] == dict(want, note='', isDefault=False)
        and app.call(PATH)[1]['identity'] == p['identity'], p)
    row_ = saved()
    rec('L7: 役割「仕掛」の行の1列に、だれが変えたかと一緒に残る', json.loads(row_[0]) == want and row_[1] == 'taro', row_)
    app.mode('view')
    code, p = app.call(PATH, {'keys': ['X']})
    rec('L7: 閲覧モードでは断り、書かない', code == 403 and saved() == row_, (code, p))
    app.mode('edit')
    code, p = app.call(PATH, {'keys': []})      # 送られてこない項目が在っても止まらない
    rec('L7: 空で保存すると既定へ戻る（空で残す）', code == 200 and p['identity']['isDefault'] and saved()[0] == '', (p, saved()))
finally:
    app.close()
    shutil.rmtree(tmp, ignore_errors=True)

print(f'=== SUMMARY === {sum(R)}/{len(R)} PASS')
sys.exit(0 if all(R) else 1)
