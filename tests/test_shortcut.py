"""test_shortcut.py: デスクトップの起動ショートカットとアイコン（§9.410・§9.801）

利用者の指示⑤「デスクトップにWaveLogの起動ショートカットを作成する機能が
欲しいです。アイコンも設定できますか？」

**サーバーもブラウザも要らない**（1段目の網・§9.337）。答えは製品の Rust（`app_shortcut.rs`・`app_icon.rs`）へ聞く（`core_ask`）。
`.lnk` は Windows の部品でしか作れないので、ここでは**行き先を書いた字のファイル**で代わりをする（`ask.rs`の`TextLinks`）。
本物の`.lnk`を作って読み戻すのと、短い名前（8.3）の読み替えは、Windows の CI の`cargo test`と窓の自己診断が見る。固定するのは:
  1. アイコンは**コードで描いて**`.ico`として読める形になっている（同じ絵を2箇所に持たない・§9.410）
  2. 行き先は**毎日の入口1本**＝この PC の決まった場所の exe（§9.554）
  3. **作れない端末は理由を返す**（黙って失敗しない）
  4. アイコンの指定は**読めないものを黙って既定へ落とさない**（§9.231）
  5. 「作成済みか」は名前ではなく**行き先**で見る（§9.568）・別の物は断りなく上書きしない（§9.446）
"""
import json
import struct
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT), str(ROOT / 'tests' / 'lib')]
from core_ask import ask  # noqa: E402

R = []


def rec(name, ok, detail=''):
    R.append((name, ok))
    print(('PASS: ' if ok else 'FAIL: ') + name + (f' -- {detail}' if detail else ''))


T = Path(tempfile.mkdtemp(prefix='wl-shortcut-'))

# ---- 1) アイコン ----------------------------------------------------------
made = ask('shortcut', 'default_icon', str(T / 'icon'))
ico = Path(made).read_bytes()
reserved, kind, count = struct.unpack('<HHH', ico[:6])
rows = [struct.unpack('<BBBBHHII', ico[6 + 16 * i:22 + 16 * i]) for i in range(count)]
sizes = [r[0] or 256 for r in rows]
rec('.ico の頭が規格どおり（予約0・種類1＝アイコン）', reserved == 0 and kind == 1, f'{reserved}/{kind}')
rec('どの絵も中身の場所と長さが合っている（読める）', all(r[6] > 0 and r[7] + r[6] <= len(ico) for r in rows), str(sizes))
rec('Windowsが使う大きさ（16/32/48/256）が全部入っている', {16, 32, 48, 256} <= set(sizes), str(sorted(sizes)))
# **大きい絵だけPNG**（古いシェルは小さい寸法のPNGを読まないことがある・§9.410）。
big, small = rows[sizes.index(256)], rows[sizes.index(16)]
rec('256の絵はPNGで入っている', ico[big[7]:big[7] + 8] == b'\x89PNG\r\n\x1a\n', ico[big[7]:big[7] + 4].hex())
hdr = struct.unpack('<Iii', ico[small[7]:small[7] + 12])
rec('小さい絵はDIB（BITMAPINFOHEADER・高さは2倍で書く決まり）', hdr == (40, 16, 32), str(hdr))
rgba = ask('shortcut', 'render', 48)
colors = {tuple(rgba[i:i + 3]) for i in range(0, len(rgba), 4) if rgba[i + 3] > 200}
rec('描いた絵に地・枠・点の色が出ている（真っ黒・真っ白でない）',
    {(0xea, 0xf3, 0xf4), (0x08, 0x7c, 0x89), (0xf5, 0xa3, 0x0a)} <= colors, f'{len(colors)}色')
Path(made).write_bytes(b'old')
ask('shortcut', 'default_icon', str(T / 'icon'))
kept = Path(made).read_bytes() == b'old'
Path(made).with_suffix('.ver').write_text('1', encoding='utf-8')
ask('shortcut', 'default_icon', str(T / 'icon'))
rec('絵を描き直すのは作りの印（.ver）が変わったときだけ', kept and Path(made).read_bytes() == ico)
BUILD = (ROOT / 'desktop' / 'build.rs').read_text(encoding='utf-8')
rec('窓の exe の絵も同じ描き手（build.rs は絵を持たない・Python も呼ばない）',
    '#[path = "core/src/app_icon.rs"]' in BUILD and 'Command' not in BUILD)

# ---- 場面: 一時のフォルダに、アプリ・入口・デスクトップ・控えの置き場を作る ----
N = [0]


def scene(mine=(), public=(), other=(), legacy=(), saved=None, before=None, twin=None, **kw):
    """`mine`＝入口を指す物・`other`＝別の物・`legacy`＝Start.vbs を指す物（どれも名前）。"""
    N[0] += 1
    d = T / str(N[0])
    s = {'root': d / 'app', 'entry': d / 'local' / 'desktop' / 'WaveLog.exe', 'desktop': d / 'desk', 'public': d / 'public'}
    rt, tw = d / 'runtime', d / 'twin'
    for p in (s['root'], s['entry'].parent, s['desktop'], s['public'], rt, tw):
        p.mkdir(parents=True)
    s['entry'].write_text('x', encoding='utf-8')
    for names, at, to in ((mine, 'desktop', s['entry']), (public, 'public', s['entry']), (other, 'desktop', d / 'other.exe'),
                          (legacy, 'desktop', s['root'] / 'Start.vbs')):
        for n in names:
            (s[at] / f'{n}.lnk').write_text(json.dumps({'target': str(to)}), encoding='utf-8')
    for at, v in ((rt, saved), (tw, twin)):
        if v is not None:
            (at / 'shortcut.json').write_text(json.dumps(v), encoding='utf-8')
    out = {k: str(v) for k, v in s.items()}
    out.update(runtime=[str(rt), str(tw)], asks=True, why='', before=before or {}, refuse='')
    out.update(kw)
    return out


def names(s, at='desktop'):
    return sorted(p.stem for p in Path(s[at]).glob('*.lnk'))


def lnk(s, name):
    return json.loads((Path(s['desktop']) / f'{name}.lnk').read_text(encoding='utf-8'))


def status(s, name=''):
    return ask('shortcut', 'status', s, name)


def create(s, name='', icon='', overwrite=False):
    return ask('shortcut', 'create', s, name, icon, overwrite)


def control(s):
    f = Path(s['runtime'][0]) / 'shortcut.json'
    return json.loads(f.read_text(encoding='utf-8')) if f.exists() else None


DN = 'WaveLog'

# ---- 2) 行き先は毎日の入口1本 ---------------------------------------------
s = scene()
out = create(s)
got = lnk(s, DN)
rec('行き先は入口の exe・作業フォルダはアプリのフォルダ（§9.554）', got['target'] == s['entry'] and got['workdir'] == s['root'], str(got))
rec('入口へ渡す引数は program フォルダ（ショートカットがどの中身を使うかを持つ）',
    got['args'] == '--program "%s"' % (Path(s['root']) / 'program'), got['args'])
rec('作れたことと、使った絵の出どころを返す', out['ok'] and out['created'] and out['iconSource'] == '既定' and out['iconUsed'] == got['icon'],
    str(out.get('iconUsed')))
rec('絵はこの PC の控えの置き場（ほかのプログラムからも見える・§9.496）', Path(got['icon']).parent == Path(s['runtime'][0]), got['icon'])
LAUNCH_RS = (ROOT / 'desktop' / 'src' / 'launch.rs').read_text(encoding='utf-8')
LOCATE_RS = (ROOT / 'desktop' / 'src' / 'locate.rs').read_text(encoding='utf-8')
MAIN_RS = (ROOT / 'desktop' / 'src' / 'main.rs').read_text(encoding='utf-8')
rec('入口の場所は窓が答え、引数の字は窓と同じ物を読む',
    'desktop_dir().join(EXE)' in LAUNCH_RS and 'app_shortcut::set_entry(launch::entry_path())' in MAIN_RS
    and 'pub use wavelog_core::app_shortcut::PROGRAM_ARG;' in LOCATE_RS)
rec('窓の副コマンド（--lnk）・補助スクリプトの道は残っていない', '--lnk' not in MAIN_RS and not (ROOT / 'desktop' / 'src' / 'lnk.rs').exists())

# ---- 3) 作れない端末は理由を返す -------------------------------------------
s = scene(why='この機能はWindowsでだけ使えます（この端末は linux）')
st, out = status(s, '回帰'), create(s, '回帰')
rec('作れない端末では作らず、理由を返す', out['ok'] is False and 'Windows' in out['error'] and names(s) == [], str(out))
rec('状態は「作れるか・どこへ・何を起動するか」を全部答える',
    st['supported'] is False and 'Windows' in st['why'] and st['offer'] is False
    and all(k in st for k in ('link', 'target', 'exists', 'defaultName', 'savedName', 'linkTarget', 'mine', 'createAt', 'iconSuffixes')), str(sorted(st)))
s = scene(refuse='ショートカットを保存できません（X）: アクセスが拒否されました')
out = create(s)
rec('Windows の断りの理由をそのまま返す（作っていなければ控えも残さない）',
    out['ok'] is False and 'アクセスが拒否' in out['error'] and control(s) is None, str(out))

# ---- 4) 名前とアイコンの読み方 ---------------------------------------------
rec('ファイル名に使えない字は落とす', ask('shortcut', 'safe_name', 'a/b:c*?') == 'abc')
rec('空の名前は既定へ戻す・既定は「WaveLog」（§9.627）', ask('shortcut', 'safe_name', '   ') == DN)
s = scene()
out = create(s, 'x', 'C:/nowhere/none.ico')
rec('無いアイコンを指定したら断る（黙って既定へ落とさない・§9.231）', out['ok'] is False and '見つかりません' in out['error'] and names(s) == [], str(out))
out = create(s, 'x', 'C:/x/icon.png')
rec('使えない拡張子は理由を付けて断る', out['ok'] is False and '.ico' in out['error'] and '.png' in out['error'], str(out))
out = create(s, 'x', s['root'])
rec('拡張子の無い指定も断る', out['ok'] is False and '拡張子なし' in out['error'], str(out))
exe = Path(s['root']) / 'a,b.EXE'
exe.write_text('x', encoding='utf-8')
out = create(s, 'x', str(exe))
rec('exe を指定したら中の最初の絵を使う（読点のある道でも）',
    out['ok'] and out['iconSource'] == '指定' and out['iconUsed'] == f'{exe},0' and (lnk(s, 'x')['icon'], lnk(s, 'x')['iconIndex']) == (str(exe), 0), str(out.get('iconUsed')))

# ---- 5) 名前と絵は「作った側」がこの PC に残す（§9.445・§9.568） ----
s = scene()
create(s, '試し 測定')
c = control(s)
rec('作れたら名前と絵をこの PC の控えへ残す（誰が・いつも）',
    c and c['shortcut_name'] == '試し 測定' and c['shortcut_icon'] == '' and c['by'] == 'tester' and c['at'], str(c))
st = status(s)
rec('名前を渡されなければ残した名前で答える（作成済みと言える）', st['exists'] and st['mine'] and st['name'] == st['savedName'] == '試し 測定', str(st['name']))
s = scene(before={'shortcut_name': '昔の名前', 'shortcut_icon': 'C:/x/a.ico'})
st = status(s)
rec('この PC の控えがまだ無ければ、前の置き場（パス設定マスタ）を読む', st['savedName'] == '昔の名前' and st['icon'] == 'C:/x/a.ico', str(st['savedName']))
s = scene(saved={'shortcut_name': ''}, before={'shortcut_name': '昔の名前'})
rec('控えが在れば、空でも控えが正', status(s)['savedName'] == '')
s = scene(twin={'shortcut_name': 'Store の控え'})
rec('Store 版の Python が専用の写しへ書いた控えも読む（§9.801）', status(s)['savedName'] == 'Store の控え')
create(s, '新しい名前')
rec('書くのは本物の置き場だけ（次からはそちらを読む）', control(s)['shortcut_name'] == '新しい名前' and status(s)['savedName'] == '新しい名前')
from backend.db_access import PATH_CONFIG_KEYS  # noqa: E402
from backend.routes.path_config import _PATH_CONFIG_TEXT_FIELDS  # noqa: E402
rec('前の置き場の鍵は残してある（読むために要る）',
    {'shortcut_name', 'shortcut_icon'} <= set(PATH_CONFIG_KEYS) & set(_PATH_CONFIG_TEXT_FIELDS))

# ---- 6) すでに在るときは上書き・名前を変えたら付け替え（§9.446、利用者の指示） ----
s = scene(mine=[DN])
rec('自分が作った物は、断りなく上書きする', create(s, DN)['ok'] and names(s) == [DN])
s = scene(other=[DN])
out = create(s, DN)
rec('別の物の上は、確かめれば進めることと行き先を返して断る',
    out['ok'] is False and out['needConfirm'] is True and out['linkTarget'].endswith('other.exe') and lnk(s, DN)['target'].endswith('other.exe'), str(out))
rec('確かめたあと（overwrite）なら上書きする', create(s, DN, '', True)['ok'] and lnk(s, DN)['target'] == s['entry'])
s = scene(mine=['旧名'], saved={'shortcut_name': '旧名'})
out = create(s, '新名')
rec('名前を変えたら、前に作ったほうを片付ける', names(s) == ['新名'] and out['renamedFrom'] == '旧名', str(names(s)))
s = scene(other=['旧名'], saved={'shortcut_name': '旧名'})
out = create(s, '新名')
rec('前の名前の物でも、自分が作った物でなければ触らない', names(s) == ['新名', '旧名'] and out['renamedFrom'] == '', str(names(s)))
rec('名前を変えたときだけ前の名前を返す（使えない字を落としてから比べる）',
    [ask('shortcut', 'rename_from', a, b) for a, b in (('旧名', '新名'), ('同じ', '同じ'), ('', '新名'), ('a/b', 'ab'))] == ['旧名', '', '', ''])
same = lambda a, b: ask('shortcut', 'same_path', str(a), str(b))  # noqa: E731
rec('同じ道は書き方が違っても同じと見る（`..`は畳む）・空はどことも同じでない',
    same(ROOT / 'CLAUDE.md', ROOT / 'tests' / '..' / 'CLAUDE.md') and not same(ROOT / 'a.lnk', ROOT / 'b.lnk') and not same('', '')
    and same(ROOT / '無い' / 'x', ROOT / '無い' / 'x'))

# ---- 7) 前の行き先（Start.vbs）からの付け替え（§9.554） ----
PIC = T / 'a.ico'
PIC.write_text('x', encoding='utf-8')
s = scene(legacy=['測定'], saved={'shortcut_name': '測定', 'shortcut_icon': str(PIC)})
st = status(s)
said = ask('shortcut', 'migrate', s)
rec('行き先が Start.vbs なら入口へ付け替える（名前と絵は残した値のまま）',
    st['legacy'] and st['mine'] and '付け替えました' in said and lnk(s, '測定')['target'] == s['entry'] and lnk(s, '測定')['icon'] == str(PIC), said)
rec('もう入口を指していれば何もしない', ask('shortcut', 'migrate', s) == '')
s = scene(other=[DN])
rec('利用者が自分で作った別のショートカットは触らない', ask('shortcut', 'migrate', s) == '' and lnk(s, DN)['target'].endswith('other.exe'))
rec('ショートカットが無ければ作らない（作るのは利用者が「表示」から）', (lambda x: ask('shortcut', 'migrate', x) == '' and names(x) == [])(scene()))
s = scene(legacy=['測定伝送システム'], saved={'shortcut_name': '測定伝送システム'})
ask('shortcut', 'migrate', s)
rec('前の既定の名前のままなら、いまの既定の名前で作り直す（§9.627）', names(s) == [DN], str(names(s)))
LIB = (ROOT / 'desktop' / 'core' / 'src' / 'lib.rs').read_text(encoding='utf-8')
APP = (ROOT / 'desktop' / 'core' / 'src' / 'app_shortcut.rs').read_text(encoding='utf-8')
rec('付け替えは起動の背景処理の1箇所から・窓の中でだけ・裏の糸で（起動を待たせない）',
    'app_shortcut::start()' in LIB and 'if ENTRY.get().is_none() {\n        return;' in APP and 'shortcut-migrate' in APP)

# ---- 8) 起動アイコンが無ければ作るか聞く（§9.559）。「作成済みか」は名前ではなく行き先で見る（§9.568、利用者の報告） ----
offer = lambda *a, **k: status(scene(*a, **k))['offer']  # noqa: E731
rec('何も無ければ聞く', offer() is True)
rec('窓の外・自己診断では聞かない', offer(asks=False) is False)
rec('既定の名前で作った → 聞かない', offer([DN]) is False)
rec('作ったあと別の名前が残っていても聞かない（利用者の報告の形）', offer([DN], saved={'shortcut_name': 'WaveLog 測定'}) is False)
rec('デスクトップで名前を変えても聞かない', offer(['測定アプリ']) is False)
rec('みんなのデスクトップに在れば聞かない', offer(public=[DN]) is False)
rec('前の行き先（Start.vbs）の物も自分の物と見る', offer(legacy=['測定']) is False)
s = scene(other=[DN])
st = status(s)
rec('同じ名前の別の物だけなら聞き、作る先は空いている名前', st['offer'] and st['createAt'].endswith(f'{DN}（2）.lnk'), st['createAt'])
rec('そのまま作ると空いている名前で作る（他人の物を消さない）', create(s)['ok'] and names(s) == [DN, f'{DN}（2）'], str(names(s)))
s = scene()
rec('断ると控え、次からは聞かない', ask('shortcut', 'decline', s) is True and status(s)['offer'] is False)
for old in ('測定伝送システム', '測定伝送システム（2）'):
    st = status(scene([old], saved={'shortcut_name': old}))
    rec(f'前の既定の名前「{old}」の控えは決めた名前と読まない（作成済みは行き先で見つける・§9.627）',
        st['savedName'] == '' and st['exists'] and not st['offer'], str(st['savedName']))
rec('前の既定の名前を含む別の名前は、決めた名前のまま',
    status(scene(['測定伝送システム A'], saved={'shortcut_name': '測定伝送システム A'}))['savedName'] == '測定伝送システム A')
s = scene(['測定伝送システム'], saved={'shortcut_name': '測定伝送システム'})
out = create(s)
rec('前の既定の名前の端末で作り直すと「WaveLog」になり、前のほうは片付ける',
    names(s) == [DN] and out['renamedFrom'] == '測定伝送システム', str(names(s)))
ACC = (ROOT / 'backend' / 'access_mode.py').read_text(encoding='utf-8')
rec('作る・断る口はどのモードからでも通す（この端末の机と控えにしか触らない）',
    all(f"'core.app_shortcut_{k}':{{'edit','view','schedule'}}" in ACC for k in ('create', 'decline')))
from backend.launcher import setup_check  # noqa: E402
rec('使わなくなった補助スクリプトは端末の手元から片付ける（§9.552）', 'make_shortcut.vbs' in setup_check.RETIRED_LOCAL)

ng = [n for n, ok in R if not ok]
print(f'\n== {len(R) - len(ng)}/{len(R)} PASS ==')
sys.exit(1 if ng else 0)
