#!/usr/bin/env python3
"""test_faststart.py: 起動の入口は exe だけで、前の版の窓からもつながる（§9.225・§9.548・§9.559・§9.812）。

============================================================
ここで固定すること
------------------------------------------------------------
- **入口は1つ**: 毎日の入口は exe。押せる形の起動スクリプト（.vbs・.bat）も、リポジトリ直下の .py も置かない。
- **外した物の残りは片付ける**: 上書きコピーで消えずに残る前の入口を、窓が起動のたびに片付ける（`life.rs`の`RETIRED`）。
- **前の版の窓とつながる**: VER2.701.0 までの窓は `program/sidecar.py` の在るフォルダをアプリと見て、それを子として起こす。
  その目印は残し、起こされたら「開き直してください」を前の約束の枠で返す（理由の分からない失敗にしない）。
============================================================
"""
import json
import re
import subprocess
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
have = sorted(p.name for p in PROGRAM.iterdir() if p.is_file())
rec('program/ に在るのは exe とその作った元、前の版の窓のための目印だけ', have == ['WaveLog.build.json', 'WaveLog.exe', 'sidecar.py'], have)

# 動かせない2つ。**移すと落ちるのではなく「黙って効かなくなる」**ので、在ることを機械で押さえる（§9.406の実測: eslint は 306件→0件）
rec('.gitignore と eslint.config.mjs は直下', (ROOT / '.gitignore').exists() and (ROOT / 'eslint.config.mjs').exists())

# 前の版の窓が目印を起こしたとき: 1行目の枠が `fatal` で、理由と次の一手を言い、自分で終わる（入力は開いたまま＝前の窓と同じ）
p = subprocess.Popen([sys.executable, '-X', 'utf8', 'program/sidecar.py'], cwd=ROOT, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
out, err = p.stdout.read(), p.stderr.read()
code = p.wait(timeout=10)
p.stdin.close()
head = json.loads(out.split(b'\n', 1)[0] or b'{}')
rec('前の版の窓が目印を起こすと、枠1つで「開き直してください」と言って終わる',
    code == 0 and head.get('event') == 'fatal' and head.get('id') == 0 and head.get('len') == 0 and '開き直してください' in head.get('error', '')
    and out.count(b'\n') == 1 and not err, (code, head, err[-200:]))
rec('目印は標準の部品だけで動く（前の版の PC に何が入っているかに頼らない）',
    set(re.findall(r'^\s*(?:import|from)\s+(\w+)', (PROGRAM / 'sidecar.py').read_text(encoding='utf-8'), re.M)) == {'json', 'sys'})

print(f'\n== {sum(R)}/{len(R)} PASS ==')
sys.exit(0 if all(R) else 1)
