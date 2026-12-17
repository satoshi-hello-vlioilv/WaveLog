"""rb_seeds.py: 帳票ブロックの種（組み込みの塊・既定セル）を Python の定義から JSON へ起こす（§9.753）。

Rust の書き手（`desktop/core/src/report_block.rs`）は、この JSON を読み込んで表を用意する。Python の定義が元（読む側が使う）で、
JSON はその写し。`python3 tests/lib/rb_seeds.py --write` で作り直し、引数なしは食い違いの確かめ（0＝同じ）。
"""
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
OUT = ROOT / 'desktop' / 'core' / 'src' / 'report_block_seeds.json'


def build():
    from backend.repositories import report_block_repo as rb
    return {'seeds': [list(x) for x in rb.BUILTIN_SEEDS], 'defaultCells': rb.default_cell_map(),
            'autoSeedCells': list(rb.AUTO_SEED_CELL_KEYS)}


def text():
    return json.dumps(build(), ensure_ascii=False, indent=1, sort_keys=True) + '\n'


if __name__ == '__main__':
    if '--write' in sys.argv:
        OUT.write_text(text(), encoding='utf-8')
        print('書き直しました:', OUT)
    else:
        same = OUT.exists() and OUT.read_text(encoding='utf-8') == text()
        print('同じ' if same else '食い違い（--write で作り直す）')
        sys.exit(0 if same else 1)
