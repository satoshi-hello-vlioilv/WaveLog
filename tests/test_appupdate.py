"""test_appupdate.py: アプリの更新（§9.555）——共有に版を残し、配る版を決める

利用者の指示「更新の仕組みを作りたいです。…バージョンごとのデータをこの場所に保存し、アップデートを行う
機能を組み込みたいです」（選んだ形: ①手元へ写して動かす ②ZIP を選んで置く ③配る版を指定→起動時に自動）。

**サーバーもブラウザも要らない**（1段目の網）。答えは製品の Rust へ聞く（`core_ask`・§9.800）。一時の置き場で確かめる（本物の共有へは書かない・§9.504）。
固定すること:
  1. ZIP から置くのは**`PAYLOAD`の項目だけ**——db・config・tests は入らない（各PCのデータを上書きしない）
  2. 危ない道（`..`）は入れない・アプリの物でない ZIP・欠かせない物の無い ZIP・**同じ版の置き直し**は断る
  3. 目録（manifest.json）の大きさと sha256 は置いた中身と合う（窓がこれで写した物を確かめる）
  4. 配る版は**置いてある版だけ**・前の版を控える（戻すのは選び直すだけ）
  5. 置く側（core の app_update.rs）と窓（update.rs・install.rs）が同じ定義を読む（字の写しを持たない）
  6. 置く・配るのは開発者・メンテナンス者だけ
  8. 置き場を変える（§9.557）: この PC の local.json → 共有の設定（パス設定マスタ）→ 入れた元 → 既定 の順。
     共有の設定は窓の読む控え（config/update.json）へ**変わったときだけ**写す。窓も同じ順・同じ控えの名を読む
  7. 置いている間の進み具合（§9.556）: 確かめる→写す n/N（量）→仕上げ を順に言う・同時に2本は置かない・
     途中で終わった書きかけは**1時間より古い物だけ**片付ける（別の PC がいま置いている物を消さない）
  11. 版を消す（§9.584）: **配っている版は消せない**・消している間に配る版に選ばれたら戻す・
     消し切れない残りは一覧に出さず次の片付けで消す
  12. 推奨の更新の札（§9.609）: 置いてある版だけに付く・一言は短く切る・一覧に載る・外せる・版を消すと札も消える。
     知らせ（`notice_of()`）は配る版に札があり、この PC が違う版のときだけ・開発の作業ツリーでは出さない
"""
import hashlib
import io
import json
import os
import sys
import tempfile
import time
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT), str(ROOT / 'tests' / 'lib')]

from backend import paths  # noqa: E402
from core_ask import ask  # noqa: E402 版を置く・配る・消すのは製品の Rust（`app_update.rs`・§9.800）
from backend.repositories.master_repo import ROLES, ROLE_DEVELOPER, ROLE_MAINTAINER, role_can  # noqa: E402

R = []
WORDS = ask('update', 'words')
PAYLOAD, NOTE_MAX = WORDS['payload'], WORDS['noteMax']
ENTRY_EXE, SEED, RELEASE, RECOMMEND = 'WaveLog.exe', 'install.json', 'release.json', 'recommend.json'
NO_APP = tempfile.mkdtemp()   # 設定を何も持たない PC のアプリの場所


def publish(data, source, uid, base, ticks=None):
    f = Path(tempfile.mkdtemp()) / 'a.zip'
    f.write_bytes(data)
    r = ask('update', 'publish', str(f), source, uid, str(base))
    if ticks is not None:
        ticks.extend(r['ticks'])
    return r['out']


def versions(base):
    return ask('update', 'versions', str(base))


def release(base):
    return ask('update', 'release', str(base))


def marks_of(base):
    return ask('update', 'recommendations', str(base))


def set_release(version, uid, base, app=NO_APP):
    return ask('update', 'set_release', version, uid, str(app), str(base))


def set_recommend(version, on, note, uid, base):
    return ask('update', 'set_recommend', version, on, note, uid, str(base))


def delete_version(version, base):
    return ask('update', 'delete', version, str(base))


def notice_of(rel, marks, mine, dev=False):
    return ask('update', 'notice_of', rel, marks, mine, dev)


def app_with(files):
    """config の中身だけを持つアプリの場所（この PC の設定・控え）。"""
    root = Path(tempfile.mkdtemp())
    (root / 'config').mkdir()
    for name, v in files.items():
        (root / 'config' / name).write_text(json.dumps(v), encoding='utf-8')
    return root


def rec(name, ok, detail=''):
    R.append((name, ok))
    print(('PASS: ' if ok else 'FAIL: ') + name + (f' -- {detail}' if detail else ''))


def make_zip(version='9.1.0', head='WaveLog-main/', drop=(), extra=None):
    """GitHub の「Download ZIP」と同じ形（頭に`WaveLog-main/`）の小さな ZIP。"""
    files = {
        'backend/changelog_data.py': f"# x\nAPP_VERSION='{version}'\n",
        'backend/a.py': 'print(1)\n',
        'backend/__pycache__/a.cpython-312.pyc': 'junk',
        'static/js/core/base.js': '//\n',
        'templates/index.html': '<html></html>',
        'program/sidecar.py': '#\n',
        'program/WaveLog.exe': 'MZexe',
        'program/WaveLog.build.json': json.dumps({'commit': 'abcdef1234'}),
        'Start.vbs': "' x",
        'README.md': '# r',
        'db/master.sqlite3': 'DATA',
        'config/local.json': '{"x":1}',
        'tests/test_x.py': '#',
        'docs/a.md': '#',
    }
    files.update(extra or {})
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, 'w') as z:
        for p, text in files.items():
            if p not in drop:
                z.writestr(head + p, text)
    return buf.getvalue()


base = Path(tempfile.mkdtemp()) / 'share'

# ---- 1) 置くのは PAYLOAD の項目だけ ----
out = publish(make_zip(extra={'../evil.txt': 'x', 'backend/../../evil2.txt': 'x'}), 'WaveLog-main.zip', 'tester', base)
rec('ZIP から版を置ける（頭の WaveLog-main/ を外す）', out.get('ok') and out.get('version') == '9.1.0', str(out))
vdir = base / 'versions' / '9.1.0'
tops = sorted(p.name for p in vdir.iterdir())
rec('置いたのは PAYLOAD の項目と目録だけ（db・config・tests・docs は入らない）',
    tops == sorted(list(PAYLOAD) + ['manifest.json']), str(tops))
rec('PAYLOAD に db と config は無い（各PCのデータを上書きしない）',
    'db' not in PAYLOAD and 'config' not in PAYLOAD)
rec('__pycache__ は入れない（版ごとに作り直せる物）', not list(vdir.rglob('__pycache__')))
rec('危ない道（..）は置き場の外へ書かない', not (base / 'evil.txt').exists() and not (base.parent / 'evil2.txt').exists()
    and not list(base.rglob('evil*')))

# ---- 2) 断るもの ----
r = publish(make_zip(), 'again.zip', 'tester', base)
rec('同じ版はもう一度置けない（置いた PC と中身が食い違う）', not r.get('ok') and 'もう置いて' in r.get('error', ''), r.get('error'))
r = publish(b'not a zip', 'x.zip', 't', base)
rec('ZIP でない物は理由を言って断る', not r.get('ok') and 'ZIP' in r.get('error', ''), r.get('error'))
buf = io.BytesIO()
with zipfile.ZipFile(buf, 'w') as z:
    z.writestr('other/readme.txt', 'x')
r = publish(buf.getvalue(), 'x.zip', 't', base)
rec('アプリの物でない ZIP は断る', not r.get('ok') and 'changelog_data' in r.get('error', ''), r.get('error'))
r = publish(make_zip('9.2.0', drop=('program/WaveLog.exe',)), 'x.zip', 't', base)
rec('欠かせない物（exe）が無い ZIP は断る', not r.get('ok') and 'WaveLog.exe' in r.get('error', ''), r.get('error'))
r = publish(make_zip('../9'), 'x.zip', 't', base)
rec('版の字が道に使えない物は断る', not r.get('ok'), r.get('error'))
rec('断ったあとに書きかけのフォルダを残さない', not [p for p in (base / 'versions').iterdir() if p.name.startswith('.')])

# ---- 3) 目録は中身と合う ----
man = json.loads((vdir / 'manifest.json').read_text(encoding='utf-8'))
bad = [f['path'] for f in man['files']
       if hashlib.sha256((vdir / f['path']).read_bytes()).hexdigest() != f['sha256'] or (vdir / f['path']).stat().st_size != f['size']]
rec('目録の大きさと sha256 が置いた中身と合う', man['files'] and not bad, str(bad[:3]))
rec('目録は入れ替える項目・置いた人・元の ZIP・コミットを持つ',
    man['payload'] == PAYLOAD and man['placedBy'] == 'tester' and man['source'] == 'WaveLog-main.zip'
    and man['commit'] == 'abcdef1234', str({k: man[k] for k in ('placedBy', 'source', 'commit')}))

# ---- 4) 配る版 ----
rec('配る版を決める前は「決めていない」', release(base) is None)
r = set_release('9.9.9', 'tester', base)
rec('置いていない版は配れない', not r.get('ok') and '置き場にありません' in r.get('error', ''), r.get('error'))
r = set_release('9.1.0', 'tester', base)
rec('置いた版を配る版にできる', r.get('ok') and release(base)['version'] == '9.1.0', str(r))
publish(make_zip('9.10.0'), 'b.zip', 'tester', base)
set_release('9.10.0', 'tester', base)
rel = release(base)
rec('前に配った版を控える（戻すときの手がかり）', rel['previous'] == '9.1.0', str(rel))
rec('版は数として新しい順（9.10.0 > 9.1.0）', [v['version'] for v in versions(base)] == ['9.10.0', '9.1.0'])
r = set_release('9.1.0', 'tester', base)
rec('前の版へ戻すのは選び直すだけ', r.get('ok') and release(base)['version'] == '9.1.0')

# ---- 5) 置く側と窓（update.rs・install.rs）は同じ定義を読む（§9.800。前は字の写しを突き合わせていた） ----
RS = (ROOT / 'desktop' / 'src' / 'update.rs').read_text(encoding='utf-8')
INS = (ROOT / 'desktop' / 'src' / 'install.rs').read_text(encoding='utf-8')
rec('既定の置き場は利用者の指定した共有', WORDS['defaultDir'] == r'\\nlmsrvngy03\工場内共有\検査データ\Apps\WaveLog', WORDS['defaultDir'])
rec('窓は置き場の既定・鍵・控えの名・版の字・道の決まりの写しを持たない',
    'pub use wavelog_core::app_update::{safe_version, CONFIG_KEY, DEFAULT_DIR, MIRROR};' in RS
    and 'use wavelog_core::app_update::plain_name;' in RS and 'const DEFAULT_DIR' not in RS
    and 'pub use wavelog_core::app_update::ENTRY_EXE as ENTRY;' in INS and 'SEED_FILE as SEED, SEED_KEYS' in INS)
rec('窓は目録の項目だけを入れ替え、db・config を項目として受けない',
    'man["payload"]' in RS and 'const KEEP: [&str; 2] = ["db", "config"];' in RS and 'eq_ignore_ascii_case' in RS)   # 大文字の DB・Config も断る（§9.629）
# 届かない置き場では待たせない（窓は3秒・こちらも同じ長さで打ち切る）
probe = Path(tempfile.mkdtemp()) / 'x'
why = ask('update', 'reachable', str(probe))
rec('届く置き場は届くと言う（まだ無くても親に届けば届く）', why is None, str(why))
rec('親も無ければ届かないと言う', '見つかりません' in (ask('update', 'reachable', str(probe / 'y' / 'z')) or ''))
rec('届くかを見るだけで置き場を作らない（Windows 以外では UNC の字がフォルダ名になる・§9.557）', not probe.exists())

# ---- 6) 権限 ----
can = {r: role_can(r, 'app:release') for r in ROLES}
rec('置く・配るのは開発者・メンテナンス者だけ',
    can[ROLE_DEVELOPER] and can[ROLE_MAINTAINER] and sum(can.values()) == 2, str(can))

# ---- 7) 置いている間の進み具合・同時に2本・書きかけの片付け（§9.556） ----
base7 = Path(tempfile.mkdtemp()) / 'share'
ticks = []
out = publish(make_zip('9.3.0'), 'p.zip', 'tester', base7, ticks)
stages = [t.get('stage') for t in ticks]
order = [s0 for i, s0 in enumerate(stages) if i == 0 or stages[i - 1] != s0]
rec('進み具合は 確かめる→写す→仕上げ の順に言う', out.get('ok') and order == ['check', 'copy', 'finish'], str(order))
copies = [t for t in ticks if t.get('stage') == 'copy' and t.get('done')]
rec('写す段は1ファイルごとに n/N と量を言い、最後は全部',
    copies and copies[-1]['done'] == copies[-1]['total'] == out['files']
    and copies[-1]['bytes'] == copies[-1]['totalBytes'] == out['bytes']
    and [c['done'] for c in copies] == list(range(1, len(copies) + 1)),
    str(copies[-1] if copies else None))
# 同時に2本は置かない・置き終わると結果が残るのは Rust の単体試験（`app_update_http::tests`）が見る
vd = base7 / 'versions'
old_tmp, new_tmp = vd / '.8.0.0.111.tmp', vd / '.8.0.1.222.tmp'
for d in (old_tmp, new_tmp):
    (d / 'backend').mkdir(parents=True)
t0 = time.time() - 2 * 3600
os.utime(old_tmp, (t0, t0))
gone = ask('update', 'sweep', str(base7))
rec('途中で終わった書きかけは片付ける（古い物だけ・いま置いている物は残す）',
    gone == 1 and not old_tmp.exists() and new_tmp.exists(), str(sorted(p.name for p in vd.iterdir())))
rec('書きかけは配る版の候補に数えない', all(not v['version'].startswith('.') for v in versions(base7)))

# ---- 8) 置き場を変える（§9.557） ----
def dirs(files, shared=''):
    return ask('update', 'dir_choice', str(app_with(files)), shared)


APPS2 = r'\\srv\Apps2\WaveLog'
d0, d1, d2 = dirs({}), dirs({}, APPS2), dirs({'local.json': {'update_dir': r'D:\local\share'}}, APPS2)
rec('置き場の順は この PC の local.json → 共有の設定 → 既定',
    d0 == [WORDS['defaultDir'], 'default'] and d1 == [APPS2, 'shared'] and d2 == [r'D:\local\share', 'local'], str([d0, d1, d2]))


def mirror_of(root):
    f = root / 'config' / 'update.json'
    return json.loads(f.read_text(encoding='utf-8')) if f.exists() else None


pc = app_with({})
w = [ask('update', 'remember', str(pc), v) for v in (APPS2, APPS2, '')]
rec('共有の設定を窓の控えへ写す（変わったときだけ書く・空に戻せば空）', w == [True, False, True] and mirror_of(pc) == {'update_dir': ''}, str(w))
rec('窓は同じ順で読む（local.json → 控え → 既定）', '["local.json", MIRROR]' in RS)
# db_access を読み込むと共有マスタの写しを作り直す（§9.497）ので、ここ（1段目）は字で確かめる
DBA = (ROOT / 'backend' / 'db_access.py').read_text(encoding='utf-8')
PCR = (ROOT / 'backend' / 'routes' / 'path_config.py').read_text(encoding='utf-8')
live = DBA[DBA.index('PATH_CONFIG_LIVE_KEYS='):DBA.index('PATH_CONFIG_KEYS=PATH_CONFIG_STATIC_KEYS')]
text = PCR[PCR.index('_PATH_CONFIG_TEXT_FIELDS='):]
text = text[:text.index('\n\n')]
rec('置き場は共通設定の保存に載る（パス設定マスタの鍵・受け側の鍵）',
    "'update_dir'" in live and "'update_dir'" in text)

none = app_with({})
rec('覚えることが無ければ控えを作らない（窓は既定を読む）', not ask('update', 'remember', str(none), '') and mirror_of(none) is None)

# 共有の入口から入れた PC（§9.559）は、窓が「どこから来たか」を控えに書く（印 from=install）。共有の設定が空でも
# これを消さない——消すと次の起動で既定の置き場を見に行き、配る版へそろわない（CI の4回目で見つけた・§9.561）
FROM = {'update_dir': r'D:\share\WaveLog', 'from': 'install'}
came = app_with({'update.json': FROM})
k1, kept, c1 = ask('update', 'remember', str(came), ''), mirror_of(came), ask('update', 'dir_choice', str(came), '')
k2, over, c2 = ask('update', 'remember', str(came), APPS2), mirror_of(came), ask('update', 'dir_choice', str(came), APPS2)
rec('入れた元の置き場は、共有の設定が空でも消さない（窓と同じ置き場を答える）',
    not k1 and kept == FROM and c1 == [r'D:\share\WaveLog', 'install'], str([k1, kept, c1]))
rec('共有の設定が決まれば、そちらが勝つ（入れた元の控えを上書きする）', k2 and c2[1] == 'shared' and over == {'update_dir': APPS2}, str([k2, c2, over]))
rec('窓は入れた元の置き場に印（from=install）を付けて控える', 'ORIGIN_KEY: ORIGIN_INSTALL' in INS)
stray = [str(d) for base in (ROOT, ROOT / 'tests') for d in base.iterdir() if d.name.startswith('\\\\')]
rec('この網を回しても、UNC の字のフォルダが作業フォルダに生まれない', not stray, str(stray))

# ---- 9) 新しい PC へ渡すもの（§9.559、利用者の指示「初回に配布する際に、ショットカット(アドレス)だけ渡す」） ----
base9 = Path(tempfile.mkdtemp()) / 'share'
publish(make_zip('9.20.0', extra={'program/WaveLog.exe': 'MZ v20'}), 'a.zip', 't', base9)
publish(make_zip('9.21.0', extra={'program/WaveLog.exe': 'MZ v21'}), 'b.zip', 't', base9)
OWN = app_with({'local.json': {'master_db_path': r'\\srv\Records\master.sqlite3', 'master_share_mode': 'auto',
                               'db_dir': r'D:\mine', 'records_db_path': r'D:\mine\r.sqlite3'}})
r = set_release('9.20.0', 't', base9)
entry = base9 / ENTRY_EXE
rec('配る版を決めると、置き場の直下にその版の exe（配る入口）を置く',
    r.get('ok') and entry.read_text(encoding='utf-8') == 'MZ v20', entry.read_text(encoding='utf-8') if entry.exists() else '無い')
rec('この PC が共有のマスタの置き場を持たないときは、渡す設定を書かずに理由を言う',
    not (base9 / SEED).exists() and any('master_db_path' in x for x in r.get('notes', [])), str(r.get('notes')))
r = set_release('9.21.0', 't', base9, OWN)
seed = json.loads((base9 / SEED).read_text(encoding='utf-8'))
rec('配る版を選び直すと入口もその版になる', entry.read_text(encoding='utf-8') == 'MZ v21')
rec('渡す設定は共有のマスタの置き場だけ（db_dir・records_db_path はその PC の物）',
    seed == {'master_db_path': r'\\srv\Records\master.sqlite3', 'master_share_mode': 'auto'}, str(seed))
rec('置けたら注意は無い', r.get('notes') == [], str(r.get('notes')))
r = set_release('9.20.0', 't', base9)
rec('共有のマスタの置き場を持たない PC が配っても、前の控えを空で消さない（そう言う）',
    json.loads((base9 / SEED).read_text(encoding='utf-8')) == seed and any('前の控えのまま' in x for x in r['notes']), str(r['notes']))
info = ask('update', 'entry_info', str(base9))
rec('画面へ渡す形: 入口のアドレスと渡す設定', info['exists'] and info['path'] == str(entry) and info['seed'] == seed, str(info))

# ---- 9b) 初回起動でマスタを掴む（§9.568、利用者の報告「初回起動時にマスタをつかみに行ってくれないので、
#      まっさらな状態になってしまいます」）。決め方は paths.setting() の1か所 ----
SHARED_M = r'\\nlmsrvngy03\工場内共有\検査データ\Masters\master.sqlite3'
rec('既定の共有のマスタの置き場は利用者の指定どおり', paths.DEFAULT_MASTER_PATH == SHARED_M, paths.DEFAULT_MASTER_PATH)
_root9 = Path(tempfile.mkdtemp())
(_root9 / 'config').mkdir()
_keep_root, _keep_lcp = paths.APP_ROOT, paths.local_config_path


def _master(local=None, seed='none'):
    """local=その PC の local.json（None=無い）・seed=窓が写した install.json（'none'=写しが無い＝共有から入れていない）"""
    for f in ('local.json', 'install.json'):
        (_root9 / 'config' / f).unlink(missing_ok=True)
    if local is not None:
        (_root9 / 'config' / 'local.json').write_text(json.dumps(local), encoding='utf-8')
    if seed != 'none':
        (_root9 / 'config' / 'install.json').write_text(json.dumps(seed), encoding='utf-8')
    return paths.setting('master_db_path')


try:
    paths.APP_ROOT, paths.local_config_path = _root9, (lambda: _root9 / 'config' / 'local.json')
    rec('共有から入れた PC: 置き場から渡された値を使う', _master(seed={'master_db_path': r'\\srv\m.sqlite3'}) == (r'\\srv\m.sqlite3', 'seed'))
    rec('配る人が渡す設定を置き忘れても、既定の共有の置き場を使う（まっさらで始めない）', _master(seed={}) == (SHARED_M, 'default'))
    rec('local.json があってもマスタの置き場が無ければ、渡された値を使う（前は local.json が在ると写さなかった）',
        _master(local={'db_dir': 'C:\\x'}, seed={'master_db_path': r'\\srv\m.sqlite3'})[0] == r'\\srv\m.sqlite3')
    rec('その PC で決めた置き場が先', _master(local={'master_db_path': 'D:\\own.sqlite3'}, seed={'master_db_path': r'\\srv\m.sqlite3'})
        == ('D:\\own.sqlite3', 'local'))
    rec('共有から入れていない（開発・網）PC は既定へ倒さない（手元の db のまま）', _master() == (None, ''))
    rec('書込サイクルも渡された値を読む', (_master(seed={'master_share_mode': 'on'}) and paths.setting('master_share_mode')) == ('on', 'seed'))
finally:
    paths.APP_ROOT, paths.local_config_path = _keep_root, _keep_lcp
_INS = (ROOT / 'desktop' / 'src' / 'install.rs').read_text(encoding='utf-8')
rec('窓は local.json を書かない（書き手は Python・渡す設定は config/install.json へ写す）',
    'join("local.json")' not in _INS.split('#[cfg(test)]')[0], 'install.rs に local.json を書く所が残っている')
rec('置き場に届いた起動のたびに写し直す（update::peek）・共有の入口からは Python の前に写す',
    'install::mirror_seed(' in (ROOT / 'desktop' / 'src' / 'update.rs').read_text(encoding='utf-8')
    and 'mirror_seed(&app.join("config"), from)' in _INS)
rec('Start.vbs は版に入れない（§9.559で外した）', 'Start.vbs' not in PAYLOAD)
# ---- 10) 版の確かめと Python の起動を同時に進める（§9.561、利用者の承認） ----
MAIN = (ROOT / 'desktop' / 'src' / 'main.rs').read_text(encoding='utf-8')
UPD = (ROOT / 'desktop' / 'src' / 'update.rs').read_text(encoding='utf-8')
i_peek, i_get = MAIN.find('let peeked = peek_in_background('), MAIN.find('let started = sup.get();')
rec('版の確かめを裏で始めてから Python を起こす（起動＝長いほう）', 0 < i_peek < i_get, f'{i_peek} < {i_get}')
body = MAIN[MAIN.find('fn settle_update('):]
rec('違えば写しを手放してから Python を止め、入れ替え、起こし直す',
    0 < body.find('drop(started);') < body.find('sup.stop();') < body.find('update::apply(') < body.find('Some(sup.get())'))
rec('更新は「読むだけ」と「入れ替える」に分かれ、続けて呼ぶ口も残る',
    'pub fn peek(' in UPD and 'pub fn apply(' in UPD and 'pub fn check_and_apply(' in UPD)

# ---- 11) 版を消す（§9.584、利用者の指示「版を消すこともできるように」） ----
base11 = Path(tempfile.mkdtemp()) / 'share'
for v in ('9.20.0', '9.21.0', '9.22.0'):
    publish(make_zip(v), v + '.zip', 'tester', base11)
set_release('9.21.0', 'tester', base11)
set_release('9.22.0', 'tester', base11)   # 配る版 9.22.0・前に配った版 9.21.0
r = delete_version('9.22.0', base11)
rec('配っている版は消せない（全 PC の更新が止まる）・次の一手を言う',
    not r.get('ok') and '配っている版' in r.get('error', '') and 'この版を配る' in r.get('error', '')
    and (base11 / 'versions' / '9.22.0' / 'manifest.json').is_file(), str(r))
r = delete_version('9.21.0', base11)
rec('前に配った版は消せる（消した量を返す）', r.get('ok') and r.get('files') > 0 and r.get('bytes') > 0 and r.get('notes') == [], str(r))
rec('消した版は置き場からも一覧からも無くなる・消しかけも残さない',
    not (base11 / 'versions' / '9.21.0').exists() and [v['version'] for v in versions(base11)] == ['9.22.0', '9.20.0']
    and not [d for d in (base11 / 'versions').iterdir() if d.name.startswith('.')],
    str(sorted(d.name for d in (base11 / 'versions').iterdir())))
rec('配る版（release.json）は消しても変わらない', release(base11)['version'] == '9.22.0')
r = delete_version('9.21.0', base11)
rec('無い版は理由を言って断る', not r.get('ok') and '置き場にありません' in r.get('error', ''), str(r))
r = delete_version('../share', base11)
rec('置いてある版でない字（道）は断り、置き場の外を消さない', not r.get('ok') and base11.is_dir(), str(r))
rec('消した版は配れない（もう置いていない）', not set_release('9.21.0', 't', base11).get('ok'))
# 消している間に別の PC がこの版を配る版にした・中身を消し切れなかった、の2つは Rust の単体試験（`app_update::tests`）が見る

# ---- 12) 推奨の更新の札と知らせ（§9.609） ----
base12 = Path(tempfile.mkdtemp()) / 'share'
for v in ('9.30.0', '9.31.0'):
    publish(make_zip(v), v + '.zip', 'tester', base12)
set_release('9.31.0', 'tester', base12)
rec('札が無い置き場では、どの版にも札が無い', all(v['recommend'] is None for v in versions(base12)))
r = set_recommend('9.99.0', True, 'x', 't', base12)
rec('置いていない版には札を付けられない', not r.get('ok') and '置き場にありません' in r.get('error', ''), str(r))
r = set_recommend('9.31.0', True, '公差の図の\nずれを直しました' + 'あ' * 200, 'tester', base12)
mark = {v['version']: v['recommend'] for v in versions(base12)}['9.31.0']
rec('札を付けると一覧に載る（一言・付けた日時・人）', r.get('ok') and mark and mark['setBy'] == 'tester' and mark['setAt'], str(mark))
rec('一言は改行を空白にし、決めた字数で切る', mark and '\n' not in mark['note'] and len(mark['note']) == NOTE_MAX, repr((mark or {}).get('note', ''))[:60])
rec('札は配る版を決める release.json とは別のファイル（窓の読む物を変えない）',
    'recommend' not in json.loads((base12 / RELEASE).read_text(encoding='utf-8')) and (base12 / RECOMMEND).is_file())
rel = release(base12)
marks = marks_of(base12)
n = notice_of(rel, marks, '9.30.0')
rec('配る版に札があり、この PC が古い版なら知らせる（版・この PC・一言・向き）',
    n and n['release'] == '9.31.0' and n['mine'] == '9.30.0' and n['note'] == mark['note'] and n['direction'] == 'up', str(n))
rec('この PC が配る版と同じなら知らせない', notice_of(rel, marks, '9.31.0') is None)
rec('開発の作業ツリーでは知らせない（開き直してもそろわない）', notice_of(rel, marks, '9.30.0', dev=True) is None)
rec('札が無い版を配っているなら知らせない', notice_of({'version': '9.30.0'}, marks, '9.29.0') is None)
rec('配る版を前の版へ戻した推奨なら、向きは down', (notice_of({'version': '9.31.0'}, marks, '9.32.0') or {}).get('direction') == 'down')
rec('配る版が決まっていなければ知らせない', notice_of(None, marks, '9.30.0') is None)
r = set_recommend('9.31.0', False, '', 'tester', base12)
rec('札を外すと一覧からも知らせからも消える', r.get('ok') and marks_of(base12) == {}
    and notice_of(rel, marks_of(base12), '9.30.0') is None, str(r))
set_recommend('9.30.0', True, '前の版', 't', base12)
r = delete_version('9.30.0', base12)
rec('版を消すと、その版の札も消える', r.get('ok') and '9.30.0' not in marks_of(base12), str(marks_of(base12)))
(base12 / RECOMMEND).write_text('{壊れた', encoding='utf-8')
rec('札のファイルが壊れていても一覧は開く（札が無いとして読む）', marks_of(base12) == {} and len(versions(base12)) == 1)

# 版に入れる道の欠片は窓（update::plain_name）と同じ決まり（§9.629）。入れた物を各 PC が断ると、版ごと配れなくなる
bad = [r for r in ('.DS_Store', 'backend/.x.py', 'backend/a\\b.py', 'backend/c:x', 'backend/./a.py', 'backend//a.py', 'backend/../x') if ask('update', 'payload_name', r)]
rec('版に入れない道（.で始まる・\\・:・空の欠片・..）', not bad, str(bad))
rec('ふつうの道は入れる', all(ask('update', 'payload_name', r) for r in ('backend/a.py', 'README.md', 'static/js/core/base.js')))

ok = sum(1 for _, x in R if x)
print(f'\n== {ok}/{len(R)} PASS ==')
sys.exit(0 if ok == len(R) else 1)
