#!/usr/bin/env python3
"""test_recsplit.py: 測定データは設備ごとに1ファイル（§9.258・書くのも読むのも Rust・§9.811）。

============================================================
なぜ要るか
------------------------------------------------------------
共有スペースを正とする運用では、壊れる条件は実質ひとつしかない——**同じファイルを2台のPCが変えること**
（クラウド同期には本物のファイルロックが無い）。測定端末は1設備に1台なので、測定データを設備ごとの
ファイルへ分けると、その条件が**構造として**消える。

ここで固定するのは、本物の入口（`own_app`）に保存・一覧・削除の口だけで確かめられること:
 1. 置き場が未設定なら**今までどおり**手元の1本（現場の動きを黙って変えない）
 2. 設備が違えば別のファイル。全角/半角・大小文字のゆれは同じファイル。設備を名乗らない記録も捨てない
 3. 使えない文字を落としても**別の設備が同じフォルダにならない**（名前の答えそのものは試験表`records_place`）
 4. 読むときは**旧い置き場も一緒に**見る（移行の途中で記録が消えない）。作ったばかりの設備のファイルもすぐ見える
 5. 設備を付け替えると前の設備のファイルから消える。同じ記録が2か所にあっても1件だけ出る
 6. 消すのは**持っているファイルだけ**（無関係な設備のファイルを書かない）
 7. 置き場へ到達できなくても測定は止まらない（手元へ保存し、読める）
============================================================
"""
import pathlib
import shutil
import sqlite3
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / 'tests' / 'lib'))
from own_app import App  # noqa: E402

R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)[:400]) if detail else ''))


def save(app, rid, equipment, payload='x', **more):
    code, j = app.call('/api/measurement/backup', {'id': rid, 'lotNo': 'L-' + rid, 'equipment': equipment, 'payload': payload, **more})
    assert code == 200 and j['ok'], (code, j)
    return pathlib.Path(j['meas_path'])


def held(path):
    """そのファイルが持つ記録ID。"""
    if not path.exists():
        return []
    c = sqlite3.connect(str(path))
    try:
        return sorted(r[0] for r in c.execute('SELECT [記録ID] FROM [Web測定バックアップ]'))
    finally:
        c.close()


def listed(app):
    code, j = app.call('/api/measurement/backup/summary')
    assert code == 200, (code, j)
    return sorted(r['id'] for r in j['items'])


tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl-recsplit-'))
apps = []
try:
    # ---- 1. 未設定なら今までどおり ----
    a = App(tmp / 'pc')
    apps.append(a)
    a.mode('edit')
    local = a.home / 'db' / 'records.sqlite3'
    rec('未設定なら手元の1本へ書く', save(a, 'OLD-1', 'LS4') == local and held(local) == ['OLD-1'], held(local))

    # ---- 2. 設備ごとに分かれる／ゆれは同じ ----
    share = tmp / 'share'
    share.mkdir()
    a.conf(records_share_dir=share)
    a.restart()
    a.mode('edit')
    rec('まだ1件も分けていなくても、手元の記録が見える', listed(a) == ['OLD-1'], listed(a))
    p4 = save(a, 'NEW-4', 'LS4')
    rec('置き場の下は<設備>/records.sqlite3', p4 == share / 'LS4' / 'records.sqlite3', p4)
    rec('作ったばかりの設備のファイルの記録が、保存した直後の一覧に出る', listed(a) == ['NEW-4', 'OLD-1'], listed(a))
    p5 = save(a, 'NEW-5', 'LS5')
    rec('設備が違えば別のファイル（増えた設備もすぐ見える）', p5 != p4 and listed(a) == ['NEW-4', 'NEW-5', 'OLD-1'], (p5, listed(a)))
    same = {save(a, f'S{i}', eq) for i, eq in enumerate(('LS4', 'ＬＳ４', ' ls4 '))}
    rec('全角/半角・大小文字のゆれは同じファイル', same == {p4}, same)
    rec('設備を名乗らない記録も捨てずに置き場を持つ', save(a, 'NOBODY', '').parent.name == '_未設定')

    # ---- 3. 使えない文字を落としても衝突しない ----
    bad = {save(a, f'B{i}', eq) for i, eq in enumerate(('A/B', 'A:B', 'A*B', 'A?B'))}
    rec('使えない文字を落としても別の設備は別のファイル', len(bad) == 4 and all(p.parent.parent == share for p in bad), bad)

    # ---- 4. 旧い置き場も一緒に ----
    rec('旧い置き場（手元の1本）の記録も消えない', 'OLD-1' in listed(a), listed(a))

    # ---- 5. 付け替え・二重 ----
    moved = save(a, 'NEW-4', 'LS5', payload='moved')
    rec('設備を付け替えると、前の設備のファイルから消える', moved == p5 and 'NEW-4' not in held(p4) and 'NEW-4' in held(p5), (held(p4), held(p5)))
    c = sqlite3.connect(str(local))       # 振り分けの途中（元にも移した先にもある状態）を作る
    c.execute("INSERT INTO [Web測定バックアップ] ([記録ID],[設備],[ロット番号],[状態],[更新日時],[圧縮形式],[ペイロード]) "
              "VALUES ('NEW-4','LS4','L-NEW-4','完了','2026-01-01 00:00:00','x','stale')")
    c.commit(); c.close()
    code, one = a.call('/api/measurement/backup/get?id=NEW-4')
    rec('同じ記録が2か所にあっても1件だけ、新しいほうが出る', listed(a).count('NEW-4') == 1 and one['item']['payload'] == 'moved', one)

    # ---- 6. 持っているファイルだけを書く ----
    before = {p: (p.stat().st_mtime_ns, p.read_bytes()) for p in share.glob('*/records.sqlite3')}
    code, j = a.call('/api/measurement/backup/delete', {'ids': ['NEW-4', '無い記録']})
    rec('消すと、在った2か所の両方から消える', (code, j) == (200, {'ok': True, 'deleted': 2, 'requested': 2}) and 'NEW-4' not in listed(a), (code, j))
    touched = sorted(p.parent.name for p, was in before.items() if (p.stat().st_mtime_ns, p.read_bytes()) != was)
    rec('持っていない設備のファイルは1バイトも書かない', touched == ['LS5'], touched)
    rec('どこにも無い記録IDは成功（0件）', a.call('/api/measurement/backup/delete', {'id': '無い記録'}) == (200, {'ok': True, 'deleted': 0, 'requested': 1}))
    rec('記録IDが無ければ断る', a.call('/api/measurement/backup/delete', {'ids': [' ', None]}) == (400, {'error': '削除対象IDがありません。'}))

    # ---- 7. 共有が読めなくても止まらない ----
    blocked = tmp / 'blocked'
    blocked.write_bytes(b'x')             # フォルダを作れない置き場
    a.conf(records_share_dir=blocked)
    a.restart()
    a.mode('edit')
    rec('置き場へ到達できなくても、手元へ保存して測定を止めない', save(a, 'KEEP', 'LS4') == local and listed(a) == ['KEEP', 'OLD-1'], listed(a))
    log = ''.join(p.read_text(encoding='utf-8', errors='replace') for p in a.home.rglob('app.log'))
    rec('手元へ落としたことと理由を記録へ残す', '測定データの置き場' in log and '保存します' in log, log[-300:])
finally:
    for x in apps:
        x.close()
    shutil.rmtree(tmp, ignore_errors=True)

print(f'{sum(R)}/{len(R)}')
sys.exit(0 if R and all(R) else 1)
