# -*- coding: utf-8 -*-
"""test_pcname.py: この端末の呼び名を確実に取る(§9.208 ⑧、利用者の指示)

「PC名が取得できていないようなので工夫してください。起動時に取得して
 設定情報として保持する形で、確実に取得をお願いします。」

`socket.gethostname()`1本だけに頼っていたため、それが空・`localhost`・
例外を返す端末ではPC名が丸ごと欠けた。PC名はアクセス権限マスタとの照合・
監査列（誰がどの端末で）・編集セッションの持ち主表示のすべてが見る値なので、
欠けると権限も来歴も分からなくなる。

ここで固定すること:
  1. **出どころを複数持ち、使えた最初のものを採る**
  2. **使えない値（空・localhost 等）は採らない**
  3. **健全な端末の答えは変えない**（`gethostname()`が使えるならそれ）
  4. **設定（共通設定の`pc_name`）で名乗り直せる**——自動判定だけだと
     直す手立てが現場に無い
  5. **起動時に1回決めて持ち続ける**（リクエストのたびに解決し直さない）

決めるのは Rust（`identity.rs`・`access_calc.rs`、OS に聞くのは`os_names.rs`・§9.808）。
"""
import shutil
import socket
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / 'tests' / 'lib'))
from core_ask import ask  # noqa: E402
from own_app import App  # noqa: E402

R = []
def rec(name, ok, detail=''):
    R.append((name, ok, detail))
    print(('PASS' if ok else 'FAIL') + ': ' + name + (' -- ' + str(detail) if detail else ''))


usable = lambda v: ask('access_guard', 'usable_pc_name', v)
SET = '設定（共通設定のPC名）'

# ---- 1) 使える／使えない値の見分け ----------------------------------
bad = ['', '   ', 'localhost', 'LOCALHOST', 'localhost.localdomain', '(none)', 'unknown', '127.0.0.1', '::1']
rec('空・localhost・(none)などは名前として採らない', not any(usable(x) for x in bad), [x for x in bad if usable(x)])
rec('ふつうの名前はそのまま採る（前後の空白と末尾の点だけ落とす）', usable('  LINE1-PC. ') == 'LINE1-PC')
rec('長すぎる名前は80字で切る', len(usable('x' * 500)) == 80)


# ---- 2) 使えない値は飛ばして次を採る・覚えている ----------------------
def scene(*steps):
    return ask('identity', 'scenario', [dict({'op': 'info', 'override': ''}, **s) for s in steps])


a, b, c = scene({'cands': [['socket.gethostname()', 'localhost'], ['COMPUTERNAME', 'LINE-7']]},
                {'cands': [['socket.gethostname()', '別の名前']]},
                {'cands': [[SET, 'GENBA-01'], ['socket.gethostname()', 'LINE-7']], 'override': 'GENBA-01'})
rec('ホスト名が localhost でも別の出どころで名乗れる', (a['name'], a['source']) == ('LINE-7', 'COMPUTERNAME'), a)
rec('飛ばした候補も「試した」記録に残る（現地で切り分けられる）', [x['usable'] for x in a['tried']] == [False, True], a['tried'])
rec('起動時に1回決めたら覚えている（呼ぶたびに決め直さない）', b['name'] == 'LINE-7', b)
rec('共通設定の pc_name が最優先で、その場で効く', (c['name'], c['source']) == ('GENBA-01', SET), c)

# ---- 3) 動いているアプリが、本物の出どころから名乗る --------------------
tmp = Path(tempfile.mkdtemp(prefix='wl-pcname-'))
app = App(tmp / 'a')
try:
    j = app.call('/api/access-mode')[1]
    host = usable(socket.gethostname())
    rec('この端末の名前を決められ、どこから取ったかを答える', bool(j['pcName']) and bool(j['pcNameSource']), (j['pcName'], j['pcNameSource']))
    if host:
        rec('ホスト名が使えるならその値のまま（既存の権限マスタを無効にしない）',
            j['pcName'] == host and 'gethostname' in j['pcNameSource'], (j['pcName'], host))
    log = (tmp / 'a' / 'local' / 'WaveLog' / 'logs' / 'app.log').read_text(encoding='utf-8')
    line = next((x for x in log.splitlines() if 'この端末の名前' in x), '')
    rec('起動の記録に、名前・出どころ・試した順が残る（取れない端末の切り分け）', j['pcName'] in line and line.count('=') >= 5, line[-200:])
    app.conf(pc_name='GENBA-01')
    j = app.call('/api/access-mode')[1]
    rec('共通設定で名乗り直すと、開き直さなくても効く', (j['pcName'], j['pcNameSource']) == ('GENBA-01', SET), j['pcName'])
    app.conf(pc_name=None)
    rec('設定を空へ戻すと自動判定へ戻る', app.call('/api/access-mode')[1]['pcName'] != 'GENBA-01')
finally:
    app.close()
    shutil.rmtree(tmp, ignore_errors=True)

ng = [x for x in R if not x[1]]
print(f"\n== {len(R)-len(ng)}/{len(R)} PASS ==")
sys.exit(1 if ng else 0)
