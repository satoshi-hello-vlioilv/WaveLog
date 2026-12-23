#!/usr/bin/env python3
"""test_rustplan.py: 製品は Rust だけで動く（§9.633・§9.812・計画 docs/RUST_MIGRATION_PLAN.md）。

============================================================
なぜ要るか
------------------------------------------------------------
業務を Python から Rust へ移し終え、窓は Python を起こさなくなった。戻り方は黙って起きる——口を1本だけ別の言語で足す、
外の道具を起こして済ませる、使う PC に入っていない部品を当てにする。どれも手元（Python のある PC）では動いてしまい、
使う PC で初めて「開かない」になる。だから機械で止める。

約束
 * 製品のコード（`desktop/` の Rust・窓の画面・`templates`・`static`）は Python を起こさない（`Command::new` の行き先）。
 * `desktop/`・`templates`・`static` に Python は無い。`program/`・`backend/` に残るのは前の版の窓が読む2つだけ。
 * 業務の口は1つの表（`routes.rs` の `ROUTES`）で、同じ口が2行に無い。
 * 網そのものが素通りしないこと: 欠陥を**記憶の中で**注ぎ、落ちるのを見る。
============================================================
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'tests' / 'lib'))
import rust_routes  # noqa: E402  パスを通してから読む

R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


def product_rust():
    for d in ('desktop/core/src', 'desktop/src'):
        for p in sorted((ROOT / d).rglob('*.rs')):
            yield p.relative_to(ROOT).as_posix(), p.read_text(encoding='utf-8')


def without_tests(src):
    """単体の試験（`#[cfg(test)] mod tests` から終わりまで）は製品に入らない。"""
    return src.split('#[cfg(test)]\nmod tests')[0]


def spawns(src):
    """起こすプロセス（`Command::new(…)` の中身）。"""
    return re.findall(r'Command::new\(\s*([^)]*)', without_tests(src))


def twice(rows):
    return sorted({r for r in rows if rows.count(r) > 1})


def main():
    started = {(f, a.strip()) for f, s in product_rust() for a in spawns(s)}
    bad = sorted(x for x in started if re.search(r'python|\bpy\b|pip|cmd|wscript|cscript|powershell', x[1], re.I))
    rec('製品の Rust は Python もスクリプトも起こさない', started and not bad, bad or sorted(started))
    rec('注入: Python を起こせば見つける', spawns('fn x() { Command::new("pythonw.exe").spawn(); }') == ['"pythonw.exe"'])

    py = sorted(p.relative_to(ROOT).as_posix() for d in ('desktop/src', 'desktop/core', 'templates', 'static') for p in (ROOT / d).rglob('*.py'))
    rec('窓と画面の置き場に Python は無い', not py, py)
    # 残すのは、前の版の窓が読む2つ（版の1行・アプリのフォルダの目印）だけ
    left = sorted(p.relative_to(ROOT).as_posix() for d in ('program', 'backend') for p in (ROOT / d).rglob('*.py'))
    rec('配る物に残る Python は、前の版の窓が読む物だけ', left == ['backend/changelog_data.py', 'program/sidecar.py'], left)

    rows = rust_routes.read()
    rec('業務の口は1つの表に在り、同じ口が2行に無い', len(rows) > 200 and not twice(rows), (len(rows), twice(rows)))
    rec('注入: 同じ口をもう1行足せば見つける', twice(rows + rows[:1]) == rows[:1])

    # 後から列を足す窓口は1つ（§9.315: 読んでから足すまでに別の端末が足すと「列が重複」で落ちる。備えは窓口が持つ）
    adds = [f for f, src in product_rust() for _ in re.findall(r'ADD COLUMN', without_tests(src))]
    rec('後から列を足す文は table_def.rs の1か所だけ', adds == ['desktop/core/src/table_def.rs'], adds)

    odd = [p for _, p in rows if p != p.lower() or (p.endswith('/') and p != '/') or ' ' in p]
    rec('口の道の綴りが1つ（小文字・末尾の / 無し）', not odd, odd)

    js = (ROOT / 'desktop' / 'src' / 'selftest.js').read_text(encoding='utf-8')
    rec('窓の自己診断が Python の答えを待っていない（CI の Windows でしか回らないので、ここで先に見る）', 'by === "python"' not in js and 'by === "rust"' in js)

    print(f'\n== {sum(R)}/{len(R)} PASS ==')
    sys.exit(0 if all(R) else 1)


if __name__ == '__main__':
    main()
