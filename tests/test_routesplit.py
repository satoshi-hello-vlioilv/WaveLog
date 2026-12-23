# -*- coding: utf-8 -*-
"""test_routesplit.py: ルートの段が1枚へ太らないこと（§9.333、REVIEW 3-10）。

`routes/masters.py`は73ルート・2,093行の1枚だった。直したい1つへ辿り着くのに関係のない物を飛ばすことになるので段へ
分け、その後 `masters` の口は全部 Rust へ移った（§9.804）。残った段が太らないことだけを数える:
 1. `backend/routes`のどの段も**1ファイル20ルート以下**（Python の口は減らす一方なので、上限を上げる更新はしない）。
 2. 段の中の**相対importが1つ残らず解決する**——多くは**関数の中**（読み込み時には走らない）なので、
    import しただけでは気づけない（段へ分けたときに36件あり、口が500になっていた）。
 3. 網そのものが素通りしないこと（写しを注いで数える）。
"""
import ast
import importlib
import pathlib
import shutil
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))       # どこから回しても `backend` を引けるように
ROUTES = ROOT / 'backend' / 'routes'
LIMIT = 20
R = []


def rec(name, ok, detail=''):
    R.append(ok)
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


def routes_in(tree):
    """`@bp.get('/…')`／`@bp.post('/…')`の数。"""
    n = 0
    for fn in ast.walk(tree):
        if not isinstance(fn, (ast.FunctionDef, ast.AsyncFunctionDef)):
            continue
        for d in fn.decorator_list:
            f = d.func if isinstance(d, ast.Call) else d
            if isinstance(f, ast.Attribute) and getattr(f.value, 'id', '') == 'bp' \
               and f.attr in ('get', 'post', 'put', 'delete', 'route'):
                n += 1
    return n


def scan(paths, root=ROOT):
    """上限を越えた段。`root`はリポジトリの根（網の試しは一時の置き場を渡す・§9.504）。"""
    counts = {f.relative_to(root): routes_in(ast.parse(f.read_text(encoding='utf-8'))) for f in paths}
    return [f'{f}:{n}ルート（上限{LIMIT}）' for f, n in counts.items() if n > LIMIT]


def unresolved(paths, root=ROOT):
    """解決できない相対import。**関数の中のものまで見る**——読み込み時には
    走らないので、段を import できても残っている。"""
    bad = []
    for f in paths:
        pkg = 'backend.' + '.'.join(f.relative_to(root / 'backend').parts[:-1])
        pkg = pkg.rstrip('.')
        for n in ast.walk(ast.parse(f.read_text(encoding='utf-8'))):
            if not isinstance(n, ast.ImportFrom) or n.level == 0:
                continue
            base = pkg.rsplit('.', n.level - 1)[0] if n.level > 1 else pkg
            mod = (base + '.' + n.module) if n.module else base
            try:
                m = importlib.import_module(mod)
            except Exception as e:
                bad.append(f'{f.relative_to(root)}:{n.lineno} {mod} {e.__class__.__name__}')
                continue
            for a in n.names:
                if hasattr(m, a.name):
                    continue
                try:
                    importlib.import_module(mod + '.' + a.name)
                except Exception:
                    bad.append(f'{f.relative_to(root)}:{n.lineno} {mod}.{a.name} が無い')
    return bad


def main():
    files = sorted(ROUTES.rglob('*.py'))
    big = scan(files)
    rec(f'どの段も{LIMIT}ルート以下', files and not big, '; '.join(big))

    bad = unresolved(files)
    rec('相対importが1つ残らず解決する（関数の中まで）', not bad, '; '.join(bad[:6]))

    # ---- 網そのものが素通りしないこと（§9.200） ----
    # 試しのファイルは**一時の置き場**に同じ形の木を作って置く（本物の`backend/routes/`へ書かない・§9.504）。
    # 本物へ書くと、並列で`backend`を歩く網（`test_ddllint`など）が一瞬だけ在るファイルを掴む（§9.549）。
    tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl_split_'))
    probe = tmp / 'backend' / 'routes' / '_split_probe.py'
    try:
        probe.parent.mkdir(parents=True)
        body = 'def g():\n from .repositories import master_repo\n return master_repo\n'
        body += ''.join(f'@bp.get("/a{i}")\ndef f{i}():pass\n' for i in range(LIMIT + 1))
        probe.write_text(body, encoding='utf-8')
        rec('網が太った段を実際に数える', bool(scan([probe], tmp)), scan([probe], tmp))
        # `..repositories` と書くべき所の点が1つ足りない＝段へ分けたときに36件あった形
        rec('網が「1つ足りない相対import」を数える（関数の中でも）',
            bool(unresolved([probe], tmp)), unresolved([probe], tmp))
    finally:
        shutil.rmtree(tmp, ignore_errors=True)  # 一時の置き場ごと片付ける


if __name__ == '__main__':
    try:
        main()
    except Exception as e:      # 途中で止まっても件数を偽らない（§9.244）
        rec('例外で止まらない', False, repr(e))
    ok = sum(1 for x in R if x)
    print(f'\n{ok} PASS / {len(R) - ok} FAIL')
    sys.exit(0 if all(R) else 1)
