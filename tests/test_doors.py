#!/usr/bin/env python3
"""test_doors.py: Python が呼ぶ Rust の口（`/__core/*`）は、Rust の道の表に全部載っている（§9.733）。

窓の更新は exe と Python を同じ版でそろえて入れ替える（§9.555）が、**書き写し・綴り違いで載せ忘れる**と
「手元では動くのに、本番の窓で口が無い（404）」になる。表に無い口を呼ぶ字面を、起動する前に見つける。
 1. `backend/` が文字で名指す `/__core/…` は、`desktop/core/src/routes.rs` の道の表に全部ある
 2. 口の道に空白・大文字・末尾の `/` が無い（綴りを1つに）
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


routes = (ROOT / 'desktop/core/src/routes.rs').read_text(encoding='utf-8')
table = set(re.findall(r'path:\s*"(/__core/[^"]+)"', routes))
used = {}
for p in sorted((ROOT / 'backend').rglob('*.py')):
    for m in re.finditer(r"['\"](/__core/[A-Za-z0-9_/\-]+)['\"]", p.read_text(encoding='utf-8')):
        used.setdefault(m.group(1), p.relative_to(ROOT).as_posix())

rec('1: 口の表が読めている（空でない）', len(table) > 20 and len(used) > 20, f'表{len(table)}・呼ぶ口{len(used)}')
missing = {k: v for k, v in used.items() if k not in table}
rec('1: Python が呼ぶ口は全部 Rust の道の表にある', not missing, missing)
odd = [k for k in list(used) + list(table) if k != k.lower() or k.endswith('/') or ' ' in k]
rec('2: 口の道の綴りが1つ（小文字・末尾の / 無し）', not odd, odd)

ng = R.count(False)
print(f'\n{R.count(True)} PASS / {ng} FAIL')
sys.exit(1 if ng else 0)
