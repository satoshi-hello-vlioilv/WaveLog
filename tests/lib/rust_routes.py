"""rust_routes.py: 製品の口の表（`desktop/core/src/routes.rs`の`ROUTES`）を字で読む。網が写しを持たないための1か所。"""
import pathlib
import re

ROUTES_RS = pathlib.Path(__file__).resolve().parents[2] / 'desktop' / 'core' / 'src' / 'routes.rs'


def read(src=None):
    """→ [(メソッド, 道)]（書いてある順）。単体の試験の中の表は数えない。"""
    src = ROUTES_RS.read_text(encoding='utf-8') if src is None else src
    return re.findall(r'Route \{ method: "(\w+)", path: "([^"]+)"', src.split('#[cfg(test)]\nmod tests')[0])
