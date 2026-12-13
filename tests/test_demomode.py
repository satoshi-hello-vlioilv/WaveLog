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

ng = R.count(False)
print(f'\n{R.count(True)} PASS / {ng} FAIL')
sys.exit(1 if ng else 0)
