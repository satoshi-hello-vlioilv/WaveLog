#!/usr/bin/env python3
"""test_demomode.py: デモモード（§9.736）の起動の設定。サーバー不要・一時のローカル領域で回す。

 1. 印が無い／壊れている／offなら通常の運用（`local.json`をそのまま読む）
 2. 印がonなら、マスタの置き場を決める3つ（db_dir・master_db_path・records_db_path）が全部デモ用の置き場の下になる
 3. デモ中は`local.json`の共有を指す値も、共有から渡された設定（install.json）も見ない
 4. 印を書くのは Rust の`paths::set_demo()`の1か所・効くのは開き直したあと（動いている間は変わらない）
 5. 入れるのは開発者・メンテナンス者だけ（`demo:use`）
 6・7. 中身（仮データ・実データの写し）は Rust の`demo_seed.rs`が**デモの置き場の中にだけ**作る（§9.803）
"""
import json
import os
import pathlib
import sqlite3
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
TMP = pathlib.Path(tempfile.mkdtemp(prefix='wl-demo-'))
os.environ['LOCALAPPDATA'] = str(TMP / 'local')
sys.path.insert(0, str(ROOT / 'tests' / 'lib'))
from core_ask import AskError, ask  # noqa: E402
from backend import paths  # noqa: E402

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

# 4. 書き手（Rust）と効くタイミング
flag.unlink()
paths.reset_demo_cache()
st = ask('demo', 'flag', None)
rec('4: 印が無ければ通常で起動している', not paths.demo_active() and not st['active'] and not st['pending'])
rec('4: デモの置き場の答えは Rust も Python も同じ', st['root'] == str(paths.demo_root()), st['root'])
st = ask('demo', 'flag', True)
rec('4: 印を書いても動いている間は変わらない（開き直すと入る）', not st['active'] and st['pending'] and not paths.demo_active())
paths.reset_demo_cache()
rec('4: 開き直すとデモ（Rust が書いた印を Python が読む）', paths.demo_active())
st = ask('demo', 'flag', False)
rec('4: 取り消せば、開き直しても通常のまま', not st['pending'] and json.loads(flag.read_text(encoding='utf-8')) == {'on': False})
ask('demo', 'flag', True)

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
    rec(f'5: 入れるのは開発者・メンテナンス者だけ（{role}）', ask('roles', 'role_can', role, 'demo:use', None) is want)

# 6. 仮データ（§9.737）: デモの置き場の中にだけ作る・共有へ向かう設定が1つも無い・冪等・作り直せる
root = paths.demo_root()
MASTER, SHARE = root / 'db' / 'master.sqlite3', root / 'share' / 'schedule.sqlite3'
EQUIPMENTS, LOTS, PLANS = ['デモ設備A', 'デモ設備B'], 24, 6


def read(path, sql):
    c = sqlite3.connect(str(path))
    try:
        return c.execute(sql).fetchall()
    finally:
        c.close()


rec('6: 作る前は未作成', ask('demo', 'kind', str(root)) is None)
rec('6: 作ると True', ask('demo', 'build', str(root), False) is True)
rec('6: 印が立つ（仮データ）', ask('demo', 'kind', str(root)) == 'sample')
stamp = MASTER.stat().st_mtime_ns
rec('6: 2回目は何もしない', ask('demo', 'build', str(root), False) is False and MASTER.stat().st_mtime_ns == stamp)
pv = dict(read(MASTER, 'SELECT [設定キー],[設定値] FROM [パス設定マスタ]'))
eq = [r[0] for r in read(MASTER, 'SELECT [設備名] FROM [設備マスタ] ORDER BY [表示順]')]
rec('6: 設備が入る', eq == EQUIPMENTS, eq)
roles = dict(read(MASTER, 'SELECT [キー],[役割] FROM [データソースマスタ]'))
rec('6: 仕掛・品質のデータソースに役割がある（無いと仕掛が閲覧のみになる）',
    roles == {'SIKALOTNOW': '仕掛', 'SIKALOTDEF': '品質'}, roles)
rec('6: 既定のデータソースの種の目印がある（起動のときに二重に入れない）', pv.get('__data_sources_seeded__') == 'done')
path_keys = [k for k in pv if k.endswith('_path')]
rec('6: パス設定が全部デモの置き場の中（共有へ向かう物が無い）',
    len(path_keys) == 4 and all(pv[k].startswith(str(root)) for k in path_keys), pv)
n, e = read(pv['sikalotnow_path'], 'SELECT COUNT(*),COUNT(DISTINCT [BOX設計_設備名]) FROM 仕掛')[0]
rec('6: 仕掛に仮のロットが入り、設備はデモ設備だけ', n == LOTS * 2 and e == 2, (n, e))
kinds = read(pv['sikalotnow_path'], 'SELECT COUNT(DISTINCT [製造材質]),COUNT(DISTINCT [用途名]),COUNT(DISTINCT [取引先]) FROM 仕掛')[0]
rec('6: 材質・用途・取引先が偏らない（一覧の見本になる）', kinds == (5, 5, 4), kinds)
rec('6: 品質は仕掛と同じロット・実績は空の表', read(pv['sikalotdef_path'], 'SELECT COUNT(*) FROM 品質データ')[0][0] == LOTS * 2
    and read(pv['sikalotact_path'], 'SELECT COUNT(*) FROM 実績')[0][0] == 0)
pl = read(pv['schedule_share_path'], "SELECT [設備名],COUNT(*),COUNT(DISTINCT [ロット番号]) FROM [作業予定] "
          "WHERE [種別]='作業' AND [有効]=-1 GROUP BY [設備名] ORDER BY [設備名]")
rec('6: 共有スケジュール（デモの置き場の中）に仮の予定が設備ごとに入る', pl == [(q, PLANS, PLANS) for q in EQUIPMENTS], pl)
rec('6: 毎回同じ中身', ask('demo', 'lots') == ask('demo', 'lots'))
marker = root / 'extra.txt'
marker.write_text('x', encoding='utf-8')
ask('demo', 'build', str(root), True)
rec('6: reset で全部作り直す（手で足した物も消える）', not marker.exists() and ask('demo', 'kind', str(root)) == 'sample')
(root / 'seed.json').write_text('{"version": 2, "plan": false, "equipment": true}', encoding='utf-8')
rec('6: 前の版が予定を入れ残した印なら作り直す', ask('demo', 'build', str(root), False) is True)
rec('6: 実運用の置き場へ書いていない（デモの外に master.sqlite3 を作らない）',
    not any(p for p in TMP.rglob('master.sqlite3') if not str(p).startswith(str(root))))

# 7. 実データの取り込み（§9.759）: 手元の写しだけを複製する・複製の読み先は全部デモの置き場の中・実データのファイルは1つも変えない
import hashlib  # noqa: E402
from path_config_oracle import ensure_path_config_table, set_path_config  # noqa: E402

REAL = TMP / 'real'
REAL.mkdir()


def make_db(path, ddl, rows=()):
    with sqlite3.connect(str(path)) as c:
        c.execute(ddl)
        for r in rows:
            c.execute(r)
        c.commit()


make_db(REAL / 'master.sqlite3', 'CREATE TABLE [設備マスタ]([設備ID] INTEGER PRIMARY KEY,[設備名] TEXT)',
        ["INSERT INTO [設備マスタ]([設備名]) VALUES ('実設備1')", "INSERT INTO [設備マスタ]([設備名]) VALUES ('実設備2')"])
from backend.db_access import connect  # noqa: E402
with connect(REAL / 'master.sqlite3', False, 'sqlite') as c:
    ensure_path_config_table(c)
    for k, v in (('schedule_share_path', r'\\share\sched'), ('update_dir', r'\\share\upd'), ('records_share_dir', r'\\share\rec'),
                 ('rne_extract_enabled', 'on'), ('sikalotnow_path', r'\\share\now.sqlite3')):
        set_path_config(c, k, v, 'u')
make_db(REAL / 'now.sqlite3', 'CREATE TABLE 仕掛(ロット番号 text)', ["INSERT INTO 仕掛 VALUES ('R001')", "INSERT INTO 仕掛 VALUES ('R002')"])
(REAL / 'act').mkdir()
make_db(REAL / 'act' / '実績_実設備1.sqlite3', 'CREATE TABLE 実績(ロット番号 text)', ["INSERT INTO 実績 VALUES ('R001')"])
make_db(REAL / 'sched.sqlite3', 'CREATE TABLE 作業予定(ロット番号 text)', ["INSERT INTO 作業予定 VALUES ('R001')"])


def digests():
    return {str(p.relative_to(REAL)): hashlib.sha256(p.read_bytes()).hexdigest() for p in sorted(REAL.rglob('*')) if p.is_file()}


before = digests()
files_before = sorted(str(p) for p in TMP.rglob('*') if p.is_file() and not str(p).startswith(str(paths.demo_root())))
srcs = [{'key': 'SIKALOTNOW', 'label': '仕掛', 'folder': False, 'files': [('now.sqlite3', str(REAL / 'now.sqlite3'))]},
        {'key': 'ACT', 'label': '実績', 'folder': True, 'files': [('実績_実設備1.sqlite3', str(REAL / 'act' / '実績_実設備1.sqlite3')),
                                                                   ('実績_実設備2.sqlite3', None)]},
        {'key': 'SIKALOTDEF', 'label': '品質', 'folder': False, 'files': [('def.sqlite3', None)]}]
rep = ask('demo', 'import', str(root), str(REAL / 'master.sqlite3'), srcs, str(REAL / 'sched.sqlite3'))
rt = paths.demo_root()
rec('7: 実データのファイルは1つも変わらない', digests() == before)
rec('7: デモの置き場の外へ何も作らない', sorted(str(p) for p in TMP.rglob('*') if p.is_file() and not str(p).startswith(str(rt))) == files_before)
rec('7: 印は実データの写し（仮データの印ではない）', ask('demo', 'kind', str(root)) == 'real')
with sqlite3.connect(str(MASTER)) as c:
    eq = [r[0] for r in c.execute('SELECT [設備名] FROM [設備マスタ] ORDER BY [設備ID]')]
    pc = dict(c.execute('SELECT [設定キー],[設定値] FROM [パス設定マスタ]').fetchall())
rec('7: マスタの中身が実データのまま（設備が食い違わない）', eq == ['実設備1', '実設備2'], eq)
with sqlite3.connect(str(root / 'source' / 'SIKALOTNOW' / 'now.sqlite3')) as c:
    lots_ = [r[0] for r in c.execute('SELECT [ロット番号] FROM 仕掛 ORDER BY 1')]
rec('7: 元データを写せる', lots_ == ['R001', 'R002'], lots_)
rec('7: 設備ごとのファイルの元はフォルダごと・写せた分だけ入る', sorted(p.name for p in (root / 'source' / 'ACT').iterdir()) == ['実績_実設備1.sqlite3'])
with sqlite3.connect(str(SHARE)) as c:
    rec('7: 共有スケジュールを写せる', c.execute('SELECT [ロット番号] FROM 作業予定').fetchall() == [('R001',)])
paths_in = {k: v for k, v in pc.items() if k.endswith('_path') or k.endswith('_dir')}
rec('7: 読み先の設定が全部デモの置き場の中（共有へ向かう物が無い）', paths_in and all(str(rt) in v for v in paths_in.values()), paths_in)
rec('7: 共有スケジュールの置き場はデモの複製', pc.get('schedule_share_path') == str(SHARE))
rec('7: 写せなかった元データも読み先はデモの置き場の中（共有へ戻さない）', str(rt) in pc.get('sikalotdef_path', '') and str(rt) in pc.get('act_path', ''), pc)
rec('7: 外の置き場の設定は空へ戻す・抽出は止める', 'update_dir' not in pc and 'records_share_dir' not in pc and pc.get('rne_extract_enabled') == 'off', pc)
rec('7: 写せなかったものを報告に挙げる', sorted(rep['skipped']) == ['品質: def.sqlite3', '実績: 実績_実設備2.sqlite3'] and rep['schedule'] == 'ok', rep)
rec('7: 予定が無ければ空から始める（複製を作らない）', ask('demo', 'import', str(root), str(REAL / 'master.sqlite3'), srcs, None)['schedule'] == 'none' and not SHARE.exists())
broken = REAL / 'broken.sqlite3'
broken.write_bytes(b'not a database')
rep = ask('demo', 'import', str(root), str(REAL / 'master.sqlite3'),
          [{'key': 'SIKALOTNOW', 'label': '仕掛', 'folder': False, 'files': [('now.sqlite3', str(broken))]}], None)
rec('7: 壊れた写しは報告に挙げ、残りは続ける', rep['skipped'] == ['仕掛: now.sqlite3'] and ask('demo', 'kind', str(root)) == 'real', rep)
try:
    ask('demo', 'import', str(root), str(REAL / '無いマスタ.sqlite3'), srcs, None)
    rec('7: マスタを写せなければ、入れたことにしない', False)
except AskError as e:
    rec('7: マスタを写せなければ、入れたことにしない', ask('demo', 'kind', str(root)) is None, str(e))
# 仮データへ戻すと、実データの写しは消えて仮データになる（混ざらない）
ask('demo', 'import', str(root), str(REAL / 'master.sqlite3'), srcs, None)
ask('demo', 'build', str(root), False)
names = [r[0] for r in read(MASTER, 'SELECT [設備名] FROM [設備マスタ] ORDER BY [表示順]')]
rec('7: 仮データで入り直すと実データの写しは消える', ask('demo', 'kind', str(root)) == 'sample' and names == EQUIPMENTS
    and not (root / 'source' / 'ACT').exists(), names)

ng = R.count(False)
print(f'\n{R.count(True)} PASS / {ng} FAIL')
sys.exit(1 if ng else 0)
