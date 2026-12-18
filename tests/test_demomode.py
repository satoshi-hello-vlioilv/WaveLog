#!/usr/bin/env python3
"""test_demomode.py: デモモード（§9.736）の起動の設定。サーバー不要・一時のローカル領域で回す。

 1. 印が無い／壊れている／offなら通常の運用（`local.json`をそのまま読む）
 2. 印がonなら、マスタの置き場を決める3つ（db_dir・master_db_path・records_db_path）が全部デモ用の置き場の下になる
 3. デモ中は`local.json`の共有を指す値も、共有から渡された設定（install.json）も見ない
 4. 印を書くのは`set_demo()`の1か所・効くのは開き直したあと（動いている間は変わらない）
 5. 入れるのは開発者・メンテナンス者だけ（`role_can('demo:use')`）・抜けるのは誰でも（ルート）
"""
import json
import os
import pathlib
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
TMP = pathlib.Path(tempfile.mkdtemp(prefix='wl-demo-'))
os.environ['LOCALAPPDATA'] = str(TMP / 'local')
os.environ.setdefault('WAVELOG_CORE_URL', 'http://127.0.0.1:5029')  # 予定を書く口（Rust）
from backend import paths  # noqa: E402
from backend.repositories.master_repo import role_can  # noqa: E402

R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


APP = TMP / 'app'
(APP / 'config').mkdir(parents=True)
(APP / 'config' / 'local.json').write_text(json.dumps(
    {'master_db_path': r'\\share\m\master.sqlite3', 'db_dir': r'\\share\db', 'update_dir': r'\\share\upd'}), encoding='utf-8')
(APP / 'config' / 'install.json').write_text(json.dumps({'master_db_path': r'\\seed\m', 'master_share_mode': 'on'}), encoding='utf-8')
paths.APP_ROOT = APP

# 1. 通常
paths.reset_demo_cache()
rec('1: 印が無ければ通常（local.json を読む）', not paths.demo_active() and paths.load_local_config().get('db_dir') == r'\\share\db')
flag = paths.demo_flag_path()
flag.parent.mkdir(parents=True, exist_ok=True)
for bad in ('{', '', '[true]', '{"on":false}', '{"on":1}'):
    flag.write_text(bad, encoding='utf-8')
    paths.reset_demo_cache()
    rec(f'1: 印が {bad!r} なら通常', not paths.demo_active())

# 4. 書き手と効くタイミング
flag.unlink()
paths.reset_demo_cache()
rec('4: 通常で起動している', not paths.demo_active())
paths.set_demo(True)
rec('4: 印を書いても動いている間は変わらない（開き直すと入る）', not paths.demo_active() and paths.demo_pending())
paths.reset_demo_cache()
rec('4: 開き直すとデモ', paths.demo_active() and not paths.demo_pending())
paths.set_demo(False)
rec('4: 抜ける印を書いても今はデモのまま（開き直すと抜ける）', paths.demo_active() and paths.demo_pending())
paths.set_demo(True)

# 2・3. デモ中
demo_db = paths.demo_root() / 'db'
cfg = paths.load_local_config()
rec('2: 3つだけ・全部デモ用の置き場の下', set(cfg) == {'db_dir', 'master_db_path', 'records_db_path'}
    and all(str(demo_db) in str(v) for v in cfg.values()), cfg)
rec('3: 共有を指す値が1つも入らない（local.json の update_dir・共有の db_dir）', not any('share' in str(v) for v in cfg.values()))
rec('3: 共有から渡された設定は見ない', paths.seed_config() is None)
rec('3: 設定の答えがデモの置き場', str(paths.configured_path('master_db_path')) == str(demo_db / 'master.sqlite3')
    and paths.setting('master_db_path')[1] == 'local')
rec('3: 共有から渡せる鍵（master_share_mode）も無い', paths.setting('master_share_mode') == (None, ''))
rec('2: マスタの置き場がデモ用', paths.master_db_file() == demo_db / 'master.sqlite3', paths.master_db_file())
paths._work_dir = None   # 起動時に1回だけ決める値を、デモの印で決め直す
rec('2: 作業の置き場もデモ用（共有の写しを混ぜない）', str(paths.work_dir()).startswith(str(paths.demo_root())), paths.work_dir())

# 5. 権限
for role, want in (('開発者', True), ('メンテナンス者', True), ('一般ユーザー', False), ('設備作業者', False)):
    rec(f'5: 入れるのは開発者・メンテナンス者だけ（{role}）', role_can(role, 'demo:use') is want)

# 6. 仮データ（§9.737）: デモの置き場の中にだけ作る・共有へ向かう設定が1つも無い・冪等・作り直せる
import sqlite3  # noqa: E402
from backend import demo_seed  # noqa: E402
root = paths.demo_root()
rec('6: 作る前は未作成', not demo_seed.seeded())
rec('6: 作ると True', demo_seed.build() is True)
rec('6: 印が立つ', demo_seed.seeded())
rec('6: 2回目は何もしない', demo_seed.build() is False)
with sqlite3.connect(str(demo_seed.master_file())) as c:
    pv = dict(c.execute('SELECT [設定キー],[設定値] FROM [パス設定マスタ]').fetchall())
if demo_seed.equipment_seeded():  # 設備マスタの口（Rust）が無い環境（--pure）では仮の設備だけ後回し（印に equipment:false）
    with sqlite3.connect(str(demo_seed.master_file())) as c:
        eq = [r[0] for r in c.execute('SELECT [設備名] FROM [設備マスタ] ORDER BY [表示順]')]
    rec('6: 設備が入る', eq == list(demo_seed.EQUIPMENTS), eq)
with sqlite3.connect(str(demo_seed.master_file())) as c:
    roles = dict(c.execute('SELECT [キー],[役割] FROM [データソースマスタ]').fetchall())
rec('6: 仕掛・品質のデータソースに役割がある（無いと仕掛が閲覧のみになる）',
    roles.get('SIKALOTNOW') == '仕掛' and roles.get('SIKALOTDEF') == '品質', roles)
path_keys = [k for k in pv if k.endswith('_path')]
rec('6: パス設定が全部デモの置き場の中（共有へ向かう物が無い）',
    path_keys and all(str(pathlib.Path(pv[k])).startswith(str(root)) for k in path_keys), pv)
with sqlite3.connect(pv['sikalotnow_path']) as c:
    n, e = c.execute('SELECT COUNT(*),COUNT(DISTINCT [BOX設計_設備名]) FROM 仕掛').fetchone()
rec('6: 仕掛に仮のロットが入り、設備はデモ設備だけ', n == demo_seed.LOTS_PER_EQUIPMENT * 2 and e == 2, (n, e))
if demo_seed.plan_seeded():  # 予定の口（Rust）が無い環境（--pure）では仮の予定だけ後回し（印に plan:false）
    with sqlite3.connect(pv['schedule_share_path']) as c:
        pl = c.execute("SELECT [設備名],COUNT(*),COUNT(DISTINCT [ロット番号]) FROM [作業予定] WHERE [種別]='作業' AND [有効]=-1 GROUP BY [設備名] ORDER BY [設備名]").fetchall()
    rec('6: 共有スケジュール（デモの置き場の中）に仮の予定が設備ごとに入る',
        pl == [(eq, demo_seed.PLAN_PER_EQUIPMENT, demo_seed.PLAN_PER_EQUIPMENT) for eq in demo_seed.EQUIPMENTS], pl)
else:
    rec('6: 予定の口が無い環境では仮の予定を後回しにして印へ残す（plan:false）', not demo_seed.plan_seeded() and demo_seed.seeded())
rec('6: 同じ種なら同じ中身', demo_seed.lots() == demo_seed.lots())
marker = root / 'extra.txt'
marker.write_text('x', encoding='utf-8')
demo_seed.build(reset=True)
rec('6: reset で全部作り直す（手で足した物も消える）', not marker.exists() and demo_seed.seeded())
rec('6: 実運用の置き場へ書いていない（デモの外に master.sqlite3 を作らない）',
    not any(p for p in TMP.rglob('master.sqlite3') if not str(p).startswith(str(root))))

ng = R.count(False)
print(f'\n{R.count(True)} PASS / {ng} FAIL')
sys.exit(1 if ng else 0)
