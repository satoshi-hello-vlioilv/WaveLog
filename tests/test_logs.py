#!/usr/bin/env python3
"""test_logs.py: 別の窓が書いている最中でも、記録が欠けず・画面からログを短くできる（§9.99・§9.802）。

============================================================
なぜ要るか
------------------------------------------------------------
書き手は1件ごとに開いて足して閉じる（`log_file::write()`）。世代を送る・消すのは同じ`log_file.rs`の1か所で、同じ PC で
2つ目の窓（別のプロセス）が足している最中にも走る。壊れ方は2つある。

 1. 消しているあいだに相手が足した1件が**消える**、または後ろの追記の先頭が NUL で埋まる。
 2. 長い1件（トレースつき）が細切れに書かれ、**相手の1件が途中に割り込む**。

ここは「2つ目の窓」の役をこの網が受け持ち（下の`add`＝同じ書き方）、製品の Rust（`tests/lib/core_ask.py`）を
一時の置き場の同じファイルへ当てて見る。畳み方・絞り込み・まとめ・断り方の答えは凍結した表
（`logs`・`logs_routes`・`logs_report`）と Rust の単体の試験が持つ。**本物のログには触らない**。
============================================================
"""
import pathlib
import re
import shutil
import sys
import tempfile
import threading
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / 'tests' / 'lib'))

from core_ask import ask                         # noqa: E402

R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail != '' else ''))


TMP = pathlib.Path(tempfile.mkdtemp(prefix='wavelog-logs-'))
LOG = TMP / 'app.log'


def add(level, text):
    """2つ目の窓の1件（1件を1回の書き込みで足して閉じる）。"""
    at = time.strftime('%Y-%m-%d %H:%M:%S')
    with open(LOG, 'ab', buffering=0) as f:
        f.write(f'{at},000 {level:<7} [app] {text}\n'.encode())


def change(what, **body):
    """製品の口（門の後ろ）へ、一時の置き場を渡して頼む → (状態, 答え)。"""
    return ask('logfile', 'change', str(TMP), what, {'file': 'app.log', **body})


def text():
    return LOG.read_text(encoding='utf-8')


def main():
    add('INFO', '最初の1件')

    # ---- 1. 件の単位で消せる ----
    add('ERROR', '予期しないエラー\nTraceback (most recent call last):\n  File "x", line 1\nValueError: 壊れた値')
    add('WARNING', '共有が遅い')
    lines = text().splitlines()
    err = next(i for i, x in enumerate(lines) if '予期しないエラー' in x)
    st, d = change('delete-lines', lines=lines[err:-1])
    rec('トレースバックごと消えて、前後の件は残る',
        st == 200 and d['removed'] == len(lines) - 2 and 'ValueError' not in text() and len(text().splitlines()) == 2, (st, d.get('removed')))
    add('INFO', '消した後の1件')
    rec('消したあとも追記が続く（NUL で埋まらない）', text().endswith('消した後の1件\n') and '\x00' not in text(), repr(text()[-40:]))

    # ---- 2. 世代を送る ----
    st, d = change('rotate')
    add('INFO', '次の世代の1件')
    names = [f['name'] for f in d.get('files') or []]
    rec('区切ると前のぶんは1つ古い世代へ、続きは新しい1本へ入る（書く側は何もしなくてよい）',
        st == 200 and names == ['app.log', 'app.log.1'] and text().count('\n') == 1 and '次の世代の1件' in text()
        and '消した後の1件' in (TMP / 'app.log.1').read_text(encoding='utf-8'), names)
    st, d = change('rotate', file='app.log.1')
    rec('古い世代は区切らない（理由を返す）', st == 400 and '古い世代' in d['error'], d)

    # ---- 3. 書きながら区切っても、1件も欠けない・混ざらない ----
    body = '長い記録 ' + 'あ' * 4000 + '\n  続きの行 ' + 'い' * 4000
    wrote, enough = [0], threading.Event()

    def write():
        # 区切り終えるまで書き続ける（本数で止めると、混んだ PC では区切るより先に書き終わる）
        while not enough.is_set():
            add('INFO', f'通し{wrote[0]:04d} {body}')
            wrote[0] += 1

    t = threading.Thread(target=write)
    t.start()
    rolled, end = 0, time.monotonic() + 60
    while rolled < 2 and time.monotonic() < end:          # 残す世代は3つなので、2回までなら全部残る
        if LOG.exists() and LOG.stat().st_size > 500_000:
            rolled += change('rotate')[0] == 200
    enough.set()
    t.join()
    whole = ''.join((TMP / n).read_text(encoding='utf-8') for n in ('app.log.3', 'app.log.2', 'app.log.1', 'app.log') if (TMP / n).exists())
    got = re.findall(r'\] 通し(\d{4}) ' + re.escape(body) + r'\n', whole)
    rec('書いている最中に区切っても、1件も欠けず・途中に割り込まれない',
        rolled == 2 and got == [f'{i:04d}' for i in range(wrote[0])], f'区切り{rolled}回・{len(got)}/{wrote[0]}件')

    # ---- 4. 置き場の外は断る ----
    for bad in ('../app.py', 'master.sqlite3', '/etc/passwd', 'app.log/../../x', ''):
        st, _ = change('delete-lines', file=bad, lines=['x'])
        rec(f'ログ置き場の外は断る（{bad or "名前なし"}）', st == 400, st)

    # ---- 5. 画面から呼ばれないAPIを作らない ----
    # `/api/logs/clear` を作ったのに画面へボタンを置き忘れ、**一度も動かない実装**になっていた（§9.96と同じ形）。
    routes = set(re.findall(r'path: "(/api/(?:logs[^"]*|boot-report|feedback/context))"',
                            (ROOT / 'desktop' / 'core' / 'src' / 'routes.rs').read_text(encoding='utf-8')))
    view = ''.join((ROOT / n).read_text(encoding='utf-8') for n in ('static/js/core/log-view.js', 'static/js/core/feedback.js'))
    unused = sorted(r for r in routes if r not in view)
    rec('作ったAPIは画面から呼ばれている（一度も動かない実装を残さない）', len(routes) == 10 and not unused, f'{len(routes)}本 {unused}')


try:
    main()
finally:
    shutil.rmtree(TMP, ignore_errors=True)
print(f'\n== {sum(R)}/{len(R)} PASS ==')
sys.exit(0 if all(R) else 1)
