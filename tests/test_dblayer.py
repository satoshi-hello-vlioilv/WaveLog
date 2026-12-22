# -*- coding: utf-8 -*-
"""test_dblayer.py: `db_access`の層と、読み込みの副作用を固定する
（§9.329、REVIEW 3-2）。

============================================================
なぜ要るか
------------------------------------------------------------
`backend/db_access.py`は「SQLiteの開き方」と「置き場の答え（DBS・パス設定
マスタ）」を1つのファイルで持っており、しかも**読み込んだだけでマスタDBへ
書いていた**（旧`config/local.json`の一度きりの移行）。そのため

 * 接続の仕方だけが要る`db_mirror`・`master_share`・`master_repo`が、
   置き場の答えごと読み込むことになり、その答えは`db_mirror`を必要とする
   ——輪。輪は関数の中へimportを逃がして避けていたが、逃がすと
   **誰が誰を必要とするかがファイルの頭から読めなくなる**。
 * `import backend.db_access`にファイル書込という副作用があり、呼ぶ側からは
   何が起きるか読めない（検証も「importしない」以外に避けようがない）。

------------------------------------------------------------
約束
------------------------------------------------------------
 * `backend/sqlite_io.py`は**置き場を知らない**（`db_access`も`DBS`も
   パス設定マスタも読まない）。ここへ持ち込んだら分けた意味が無くなる。
 * `db_access`の関数の中のbackend宛importは、理由付きの一覧のものだけ。
 * `db_access`と`access_mode`／`master_share`／`master_repo`の相互importは0。
 * **`import backend.db_access`はどのファイルも変えない**（別プロセスで
   `db/`の中身をハッシュして突き合わせる）。書くのは`bootstrap()`だけで、
   それを呼ぶのは`program/app.py`の1箇所。
 * 網そのものが素通りしないことを確かめる（欠陥を注いで落ちる）。
============================================================
"""
import ast
import gc
import collections
import hashlib
import os
import pathlib
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
BACKEND = ROOT / 'backend'
sys.path.insert(0, str(ROOT))
from backend import sqlite_io  # noqa: E402  9) 接続を閉じるかを実物で確かめる
R = []

# db_access の関数の中から読んでよいbackendのモジュールと、その理由。
# **増やすときは理由を書くこと**（理由の書けない遅延importは、輪を隠して
# いるだけ）。
DEEP_ALLOW = {}   # 写しを引く道は Rust の写す係へ移した（§9.664）。db_access の中から読むbackendのモジュールの例外は無い
NO_CYCLE_WITH = ('backend.access_mode', 'backend.master_share',
                 'backend.repositories.master_repo')


def rec(name, ok, detail=''):
    R.append(ok)
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


def modules(root):
    out = {}
    for f in root.rglob('*.py'):
        rel = f.relative_to(root).with_suffix('')
        out['backend.' + '.'.join(rel.parts)] = f
    return out


def targets(mod, node, known):
    """import文が指すbackendのモジュール名（解決できたものだけ）。"""
    out = []
    if isinstance(node, ast.ImportFrom):
        if node.level:
            base = mod.split('.')
            base = base[:len(base) - node.level]
            pre = '.'.join(base + ([node.module] if node.module else []))
        else:
            pre = node.module or ''
        if not pre.startswith('backend'):
            return out
        for a in node.names:
            cand = pre + '.' + a.name
            out.append(cand if cand in known else pre)
    else:
        for a in node.names:
            if a.name.startswith('backend'):
                out.append(a.name)
    return [o for o in out if o in known and o != mod]


def graph(root):
    """(頭のimport, 関数の中のimport) をモジュール名→集合で返す。"""
    known = modules(root)
    top = collections.defaultdict(set)
    deep = collections.defaultdict(set)
    for name, f in known.items():
        tree = ast.parse(f.read_text(encoding='utf-8'))
        for n in ast.walk(tree):
            if not isinstance(n, (ast.Import, ast.ImportFrom)):
                continue
            box = top if any(n is c for c in tree.body) else deep
            for d in targets(name, n, known):
                box[name].add(d)
    return top, deep


def mutual(g):
    out = set()
    for a in g:
        for b in g[a]:
            if a in g.get(b, ()):
                out.add(tuple(sorted((a, b))))
    return out


def db_digest():
    """db/ の中身の指紋（ファイル名→中身のハッシュ）。"""
    d = ROOT / 'db'
    out = {}
    if not d.exists():
        return out
    for f in sorted(d.rglob('*')):
        if f.is_file():
            try:
                out[str(f.relative_to(d))] = hashlib.sha1(f.read_bytes()).hexdigest()
            except OSError:
                out[str(f.relative_to(d))] = 'unreadable'
    return out


def check_mirror_read_is_cheap():
    """11) `cfg()`は1つの操作で数千回呼ばれる。写しの場所を引くたびに Rust へ往復しない（実測 5041回・43秒＝1回8.6ms・§9.664）。"""
    import json
    from backend import core_call, db_access as d
    calls = []

    def fake(method, path, query, body, headers, timeout):
        calls.append(path)
        return 200, {}, json.dumps({'path': '/tmp/copy.sqlite3'} if 'ok' in query else {'path': None, 'text': 'まだ写せていません'}).encode()

    saved = (core_call._transport, d.mirror_enabled)
    core_call.set_transport(fake)
    d.mirror_enabled = lambda: True
    d._mirror_seen.clear()
    try:
        for _ in range(500):
            d.mirror_read('k', 'ok-remote')
        rec('写しの場所は覚える（500回引いて Rust へ1回）', len(calls) == 1, f'{len(calls)}回')
        calls.clear()
        for _ in range(5):
            p, text = d.mirror_read('k2', 'none-remote')
        rec('写しが無い答えは覚えない（できたらすぐ読む）', len(calls) == 5 and p is None and bool(text), f'{len(calls)}回')
        calls.clear()
        d.mirror_read('k', 'ok-remote')
        d.mirror_post('/__core/mirror/wake', {})
        d.mirror_read('k', 'ok-remote')
        rec('写す係へ書き込み系を呼んだら覚えを捨てる', calls.count('/__core/mirror/read-path') == 1 and len(calls) == 2, str(calls))
    finally:
        core_call.set_transport(saved[0])
        d.mirror_enabled = saved[1]
        d._mirror_seen.clear()


def main():
    top, deep = graph(BACKEND)

    check_mirror_read_is_cheap()

    # 1) sqlite_io は置き場を知らない
    src = (BACKEND / 'sqlite_io.py').read_text(encoding='utf-8')
    tree = ast.parse(src)
    imported = set()
    for n in ast.walk(tree):
        if isinstance(n, (ast.Import, ast.ImportFrom)):
            imported |= set(targets('backend.sqlite_io', n, modules(BACKEND)))
    bad = sorted(m for m in imported
                 if m in ('backend.db_access', 'backend.paths'))
    rec('sqlite_io は置き場（db_access／paths）を読まない', not bad, bad)
    # 実行される字として DBS が出てこないこと（説明文の中は数えない——
    # ここには「持ち込まないこと」と書いてあるので、素の文字列検索では必ず当たる）
    names = {n.id for n in ast.walk(tree) if isinstance(n, ast.Name)}
    names |= {n.attr for n in ast.walk(tree) if isinstance(n, ast.Attribute)}
    rec('sqlite_io のコードに DBS が出てこない', 'DBS' not in names)

    # 2) db_access の関数の中のimport
    got = deep.get('backend.db_access', set())
    extra = sorted(got - set(DEEP_ALLOW))
    rec('db_access の関数内importは理由付きの一覧だけ', not extra, extra)
    rec('一覧に載っているものは実際に使われている（腐った例外を残さない）',
        not sorted(set(DEEP_ALLOW) - got), sorted(set(DEEP_ALLOW) - got))
    for k, why in DEEP_ALLOW.items():
        rec(f'例外 {k} に理由が書いてある', len(str(why).strip()) >= 20)

    # 3) 相互import
    both = collections.defaultdict(set)
    for g in (top, deep):
        for k, v in g.items():
            both[k] |= v
    pairs = mutual(both)
    hit = sorted(p for p in pairs if 'backend.db_access' in p
                 and (p[0] in NO_CYCLE_WITH or p[1] in NO_CYCLE_WITH))
    rec('db_access は access_mode／master_share／master_repo と相互importしない',
        not hit, hit)
    rec('頭（モジュール直下）のimportに輪が無い', not mutual(top), sorted(mutual(top)))

    # 4) import では書かない。
    #    **中身が変わったかだけを見ないこと**——移行の目印が既に書かれている
    #    端末では、読み込み時に書きに行っても「済んでいる」で早く戻るので
    #    1バイトも変わらず、網が空振りする（§9.325）。**書ける形で開いたか**
    #    そのものを別プロセスで数える。
    probe_src = (
        'import sqlite3\n'
        'opened=[]\n'
        '_real=sqlite3.connect\n'
        'def spy(*a,**k):\n'
        "    ro = bool(k.get('uri')) and 'mode=ro' in str(a[0] if a else '')\n"
        '    if not ro: opened.append(str(a[0] if a else k.get("database")))\n'
        '    return _real(*a,**k)\n'
        'sqlite3.connect=spy\n'
        'import backend.db_access\n'
        'print("WRITABLE_OPEN:"+"|".join(opened))\n')
    before = db_digest()
    r = subprocess.run([sys.executable, '-c', probe_src],
                       cwd=str(ROOT), capture_output=True, text=True, timeout=120)
    after = db_digest()
    changed = sorted(k for k in set(before) | set(after) if before.get(k) != after.get(k))
    line = [x for x in r.stdout.split('\n') if x.startswith('WRITABLE_OPEN:')]
    opened = [x for x in (line[0][len('WRITABLE_OPEN:'):].split('|') if line else []) if x]
    rec('import backend.db_access が書ける形でDBを開かない', r.returncode == 0 and not opened,
        (r.returncode, opened, r.stderr[-300:]))
    # **並列で回しているときは測れない**（§9.369）。`db/`は全部の本が共有して
    # いるので、隣の本が作った`master.sqlite3`が差分に出る——それを`import`の
    # せいにすると、直しようのない赤が毎回出る（実際にCIの1段目がそうなった）。
    # 上の「書ける形で開かない」が本命の判定で、こちらはその裏取り。
    # **測れないときは黙って通さず、測っていないと書く。**
    if os.environ.get('WAVELOG_PARALLEL'):
        rec('import backend.db_access が db/ の中身を変えない（並列中は裏取りのみ）',
            True, '並列で回しているため差分は測っていない: ' + (str(changed) or 'なし'))
    else:
        rec('import backend.db_access が db/ の中身を変えない', not changed, changed)

    # 5) 書くのは bootstrap()。呼ぶのは program/app.py の1箇所
    rec('db_access.bootstrap() がある', 'def bootstrap()' in (BACKEND / 'db_access.py').read_text(encoding='utf-8'))
    app = '\n'.join(l.split('#')[0] for l in (ROOT / 'program' / 'app.py').read_text(encoding='utf-8').split('\n'))
    rec('program/app.py が bootstrap() を1回だけ呼ぶ', app.count('db_access.bootstrap()') == 1,
        app.count('db_access.bootstrap()'))

    # 6) 網そのものが素通りしないこと——欠陥を注いで落ちることを見る
    # **`backend/`の中には置かない**（§9.370）。1段目は8本並列なので、
    # `backend/*.py`を歩く別の網（`test_flags`）が**一覧に出た直後に消えた**
    # ファイルを読みに行って FileNotFoundError で止まる（実際に踏んだ）。
    # `modules()`は道の名前ではなく`backend.<相対パス>`で名前を付けるので、
    # **空の入れ物を1つ作れば同じ形で測れる**。共有の場所を汚さない。
    with tempfile.TemporaryDirectory() as td:
        fake = pathlib.Path(td)
        # `targets()`は「解決できた名前だけ」を返すので、指し先も置いておく。
        (fake / 'db_access.py').write_text('', encoding='utf-8')
        (fake / 'db_mirror.py').write_text('', encoding='utf-8')
        (fake / '_dblayer_probe.py').write_text(
            'from . import db_access  # noqa: F401 網の確認用\n'
            'def f():\n from . import db_mirror  # noqa: F401\n', encoding='utf-8')
        t2, d2 = graph(fake)
        rec('網が「関数の中のimport」を実際に数えている',
            'backend.db_mirror' in d2.get('backend._dblayer_probe', set())
            and 'backend.db_access' in t2.get('backend._dblayer_probe', set()))


    # 9) `with connect(...)` を抜けたら接続は閉じる（§9.563・§9.270 を根から塞ぐ）。
    #    `sqlite3.Connection.__exit__`はコミット／ロールバックだけで閉じない。閉じないと Windows では
    #    そのファイルを置き換えも消しもできない（Linux の rename は通るので「動いたか」では捕まらない）。
    #    **開いているハンドルを数える**（GC を待たない）。数えられない OS では数えたふりをしない。
    fd_dir = pathlib.Path('/proc/self/fd')
    if fd_dir.is_dir():
        def open_to(path):
            n = 0
            for fd in fd_dir.iterdir():
                try:
                    if os.path.realpath(fd) == os.path.realpath(path):
                        n += 1
                except OSError:
                    pass                      # 数えている間に閉じた fd（数えなくてよい）
            return n
        gc.disable()                          # GC が先に閉じると、閉じ忘れても 0 に見える
        try:
            with tempfile.TemporaryDirectory() as td:
                db = pathlib.Path(td) / 'probe.sqlite3'
                with sqlite_io.connect(db) as c:
                    c.execute('CREATE TABLE t(x)')
                    c.execute('INSERT INTO t VALUES (1)')
                    inside = open_to(db)
                after_rw = open_to(db)
                with sqlite_io.connect(db, readonly=True) as c:
                    rows = c.execute('SELECT x FROM t').fetchall()
                after_ro = open_to(db)
                raised = False
                try:
                    with sqlite_io.connect(db) as c:
                        c.execute('INSERT INTO t VALUES (2)')
                        raise RuntimeError('網の確かめ')
                except RuntimeError:
                    raised = True
                after_err = open_to(db)
                with sqlite_io.connect(db) as c:
                    kept = c.execute('SELECT count(*) FROM t').fetchone()[0]
        finally:
            gc.enable()
        rec('数えられる（with の中では開いている）', inside >= 1, inside)
        rec('with connect(...) を抜けたら閉じる（書く・読むだけ・例外で抜けた、どれも 0 本）',
            after_rw == 0 and after_ro == 0 and after_err == 0, (after_rw, after_ro, after_err))
        rec('閉じる前に確定する（抜けたらコミット・例外ならロールバック）',
            rows == [(1,)] and raised and kept == 1, (rows, raised, kept))
    else:
        print('SKIP: /proc/self/fd が無い OS では開いている数を数えられない')


def path_config_alone():
    """10) `path_config`は`db_access`を読み込まずに設定を読める（§9.497。読み込むと共有マスタの写しを作り直す）。別プロセスで見る。"""
    with tempfile.TemporaryDirectory(prefix='wl-pc-') as d:
        db = pathlib.Path(d) / 'm.sqlite3'
        with sqlite_io.connect(db) as c:
            c.execute('CREATE TABLE [パス設定マスタ] ([設定キー] TEXT PRIMARY KEY, [設定値] TEXT)')
            c.execute("INSERT INTO [パス設定マスタ] VALUES ('cleanup_keep_days','9')")
        code = ('import sys\nsys.path.insert(0,%r)\nfrom backend import path_config\n'
                'print(path_config.value("cleanup_keep_days",path=%r),"backend.db_access" in sys.modules)') % (str(ROOT), str(db))
        out = subprocess.run([sys.executable, '-c', code], capture_output=True, text=True, timeout=120)
        rec('設定だけを読む側は db_access を読み込まない', out.stdout.split() == ['9', 'False'], out.stdout or out.stderr[-300:])


if __name__ == '__main__':
    try:
        main()
        path_config_alone()
    except Exception as e:  # 途中で止まっても件数を偽らない（§9.244）
        rec('例外で止まらない', False, repr(e))
    n_ok = sum(1 for x in R if x)
    print(f'\n{n_ok} PASS / {len(R) - n_ok} FAIL')
    sys.exit(0 if all(R) else 1)
