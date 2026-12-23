"""bundle.py: 資材の並び（`templates/bundle.list`）を読む。

**並びの唯一の定義は `templates/bundle.list`**（§9.644）。Rust（wavelog-core の `bundle`）も同じ物を読むので、
並びを Python のコードへ書き戻さない。書き方は 1行1ファイル・`#` から後ろは説明・`[名前]` が束の見出し。
"""
from .paths import APP_ROOT

LIST_FILE = APP_ROOT / 'templates' / 'bundle.list'


def parse(text):
    """`bundle.list` の中身 → {束の名前: [ファイル…]}。"""
    out, cur = {}, None
    for raw in text.splitlines():
        line = raw.split('#', 1)[0].strip()
        if not line:
            continue
        if line.startswith('[') and line.endswith(']'):
            cur = line[1:-1]
            out.setdefault(cur, [])
        elif cur is not None:
            out[cur].append(line)
    return out


def load():
    return parse(LIST_FILE.read_text(encoding='utf-8'))
