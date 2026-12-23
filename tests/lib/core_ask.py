"""core_ask.py: 製品の Rust へ1問ずつ聞く道具（§9.798）。

予定の計算・突き合わせ・見積の正は Rust（`desktop/core`）。網はここを通して**製品と同じ関数**へ聞く（Python の写しは持たない）。
答えるのは `desktop/core/examples/ask.rs`（`tests/run_all.sh` が作る。手で回すなら `BUILD` の1行を先に）。
"""
import atexit
import json
import os
import pathlib
import subprocess

ROOT = pathlib.Path(__file__).resolve().parents[2]
EXE = ROOT / 'desktop' / 'target' / 'debug' / 'examples' / ('ask.exe' if os.name == 'nt' else 'ask')
BUILD = 'cd desktop && cargo build -q -p wavelog-core --example ask'
_proc = None


class AskError(Exception):
    """Rust が「できない」と答えた理由。"""


def _start():
    global _proc
    if not EXE.exists():
        raise SystemExit(f'FATAL: Rust へ聞く道具がありません。先に: {BUILD}')
    _proc = subprocess.Popen([str(EXE)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding='utf-8')
    atexit.register(_stop)


def _stop():
    if _proc and _proc.poll() is None:
        _proc.stdin.close()
        _proc.wait(timeout=10)


def ask(area, fn, *args):
    """`area.fn(args…)` の答え。領域と関数の名前は試験表（`desktop/core/tests/parity.rs` の `call`）と同じ。断りは `AskError`。"""
    if _proc is None:
        _start()
    _proc.stdin.write(json.dumps({'area': area, 'fn': fn, 'args': args}, ensure_ascii=False) + '\n')
    _proc.stdin.flush()
    line = _proc.stdout.readline()
    if not line:
        raise AskError(f'{area}.{fn} の途中で Rust が止まりました')
    r = json.loads(line)
    if 'error' in r:
        raise AskError(r['error'])
    return r['ok']
