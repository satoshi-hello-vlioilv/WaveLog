#!/usr/bin/env python3
"""test_faststart.py: 起動の入口は exe だけで、前の版の窓からもつながる（§9.225・§9.548・§9.559・§9.812）。

============================================================
ここで固定すること
------------------------------------------------------------
- **入口は1つ**: 毎日の入口は exe。押せる形の起動スクリプト（.vbs・.bat）も、リポジトリ直下の .py も置かない。
- **外した物の残りは片付ける**: 上書きコピーで消えずに残る前の入口を、窓が起動のたびに片付ける（`life.rs`の`RETIRED`）。
- **前の版の窓でも動く**: VER2.701.0 までの窓は `program/sidecar.py` を子として起こす。新しい exe が main に載るまでの間に
  版を配っても起動できるように、その Python 一式を1つの版だけ残す（消すのは§9.813）。
============================================================
"""
import hashlib
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PROGRAM = ROOT / 'program'
R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + (' -- ' + str(detail) if detail else ''))


LIFE = (ROOT / 'desktop' / 'core' / 'src' / 'life.rs').read_text(encoding='utf-8')
RETIRED = set(re.findall(r'"([^"]+)"', re.search(r'const RETIRED: \[&str; \d+\] = \[(.*?)\];', LIFE, re.S).group(1)))

# 期待する名前は**網の側に書く**（製品の一覧をそのまま材料にすると、一覧から抜けた物を見逃す）
gone = ('Start.vbs', 'update.bat', 'setup.bat', 'setup_app.py', 'start_app.py', 'start_app.bat', 'stop.bat', 'app.py', 'process_manager.py',
        'loading.html', 'program/update.bat', 'program/setup_app.py', 'program/start_app.py', 'program/start_app.bat', 'program/stop.bat',
        'program/process_manager.py', 'program/loading.html', 'backend/launch_mode.py', 'backend/launcher/guard.py')
rec('外した入口は置いていない', not any((ROOT / n).exists() for n in gone), ', '.join(n for n in gone if (ROOT / n).exists()))
rec('外した入口はどれも片付けの一覧（RETIRED）に載っている（上書きコピーで残っても消える）', set(gone) <= RETIRED, sorted(set(gone) - RETIRED))

live = sorted(n for n in RETIRED if (ROOT / n).exists())
rec('片付けの一覧に、いま在る物が載っていない（自分を消さない）', not live, live)

scripts = sorted(str(p.relative_to(ROOT)) for d in (ROOT, PROGRAM) for g in ('*.vbs', '*.bat', '*.cmd', '*.ps1') for p in d.glob(g))
rec('起動スクリプトを1本も置かない（入口は exe だけ）', not scripts, ', '.join(scripts))
stray = sorted(p.name for p in ROOT.glob('*.py'))
rec('リポジトリ直下に .py を置かない（§9.406）', not stray, ', '.join(stray))
# 動かせない2つ。**移すと落ちるのではなく「黙って効かなくなる」**ので、在ることを機械で押さえる（§9.406の実測: eslint は 306件→0件）
rec('.gitignore と eslint.config.mjs は直下', (ROOT / '.gitignore').exists() and (ROOT / 'eslint.config.mjs').exists())

# 前の版の窓（VER2.701.0 まで）は、ここに並ぶ Python を子として起こして動く。中身が main に載ってから新しい exe が載るまでの約30分に
# 版を配ると「前の exe ＋ この版の中身」になるので、1つの版だけ残す（§9.812）。**1字も変えない**——変えたら、前の窓とつないで
# 確かめた網（この版で外した`test_sidecar.py`）の答えが当てにならなくなる。
LEGACY = ('backend/app_module.py', 'backend/boot_status.py', 'backend/config.py', 'backend/core_call.py', 'backend/errors.py',
          'backend/launcher/__init__.py', 'backend/launcher/ready.py', 'backend/launcher/server.py', 'backend/launcher/services.py',
          'backend/launcher/setup_check.py', 'backend/logging_setup.py', 'backend/schedule_sync.py', 'backend/watchdog.py',
          'program/_approot.py', 'program/_pycache_bootstrap.py', 'program/app.py', 'program/requirements.txt', 'program/sidecar.py')
mark = hashlib.sha256(b''.join((ROOT / n).read_bytes().replace(b'\r\n', b'\n') for n in LEGACY if (ROOT / n).is_file())).hexdigest()
rec('前の版の窓が使う Python 一式は、確かめた時のまま', mark == 'd9af2f3d99670dbe465b9aa561b214be6142d65ae056050053973f029fd049b5', mark)
have = sorted('program/' + p.name for p in PROGRAM.iterdir() if p.is_file())
want = sorted([n for n in LEGACY if n.startswith('program/')] + ['program/WaveLog.build.json', 'program/WaveLog.exe'])
rec('program/ に在るのは exe とその作った元、前の版の窓が使う物だけ', have == want, have)

print(f'\n== {sum(R)}/{len(R)} PASS ==')
sys.exit(0 if all(R) else 1)
