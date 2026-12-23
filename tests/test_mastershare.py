#!/usr/bin/env python3
"""test_mastershare.py: マスタを共有に置くための書込サイクルの呼び手（§9.263→§9.674）。

============================================================
何を見るか
------------------------------------------------------------
書込サイクルの中身（錠・取り直し・送り直し・押し出し・控え）は **Rust が持つ**（`master_cycle.rs`・口は
`/__core/master/*`・場面は`tests/fixtures/parity/master_cycle.json`の30場面で固定・§9.672）。
ここで固定するのは、Python の呼び手が**口越しに**その約束を守ること:
 1. 共有に置いていなければ**何も変わらない**（手元の端末の動きはそのまま・口も呼ばない）
 2. 共有に置くと、開くのは**手元の写し**。`configure()`は取り込まない（取り込みは`startup()`＝口）
 3. 書込サイクル: ロックを取り、当てる前に取り直し、改訂番号を上げ、押し出す
 4. ロックは他端末を待たせず理由を返す（誰が・あと何秒）・自分の錠は引き継ぐ（§9.384）
 5. 何も変わっていなければ押し出さない
 6. 共有へ届かなくても**読みは続く**（起動の取り込みは投げない）
 7. マスタへ書くBlueprintが**書込サイクルの一覧に全部載っている**
 8. 置き換える側のモジュールは`with connect(...)`を書かない（§9.270）
 9. **書き出せなかった変更を次の取り直しで消さない**（§9.576）。画面へは応答の頭（`X-WL-Master-Notice`）で言う
 10. 凍結した試験表（`master_lock.json`）の「マスタを書くか」の問いに Python の`writes_master()`が合う
Rust の入口（5029）を通して回す（`tests/run_all.sh`）。
============================================================
"""
import ast, json, os, pathlib, re, shutil, sqlite3, sys, tempfile, time

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

os.environ.setdefault('WAVELOG_CORE_URL', 'http://127.0.0.1:5029')   # Rust の入口（網が立てる）
from backend import master_share as ms  # noqa: E402
from backend.db_access import connect  # noqa: E402

R = []
def rec(name, ok, detail=''):
    R.append((name, ok, detail))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + detail) if detail else ''))


def make_master(path, value='v1'):
    path.parent.mkdir(parents=True, exist_ok=True)
    with connect(path, False) as c:
        cur = c.cursor()
        cur.execute('CREATE TABLE IF NOT EXISTS [試験] ([キー] TEXT PRIMARY KEY,[値] TEXT)')
        cur.execute('INSERT OR REPLACE INTO [試験] VALUES (?,?)', ['k', value])
        c.commit()


def read_value(path):
    try:
        with connect(path, True) as c:
            row = c.cursor().execute('SELECT [値] FROM [試験] WHERE [キー]=?', ['k']).fetchone()
            return (row or [''])[0]
    except Exception as e:
        return 'ERR:' + str(e)


def share_rev(path):
    c = sqlite3.connect(str(path))
    try:
        r = c.execute("SELECT [値] FROM [共有メタ] WHERE [キー]='master_revision'").fetchone()
        return int(r[0]) if r else 0
    finally:
        c.close()


def other_pc_writes(path, value):
    """別の端末が共有へ書いた、の代わり（中身と改訂番号を進める）。"""
    rev = share_rev(path)
    make_master(path, value)
    c = sqlite3.connect(str(path))
    try:
        c.execute('CREATE TABLE IF NOT EXISTS [共有メタ] ([キー] TEXT PRIMARY KEY,[値] TEXT)')
        c.execute("INSERT OR REPLACE INTO [共有メタ] VALUES ('master_revision',?)", [str(rev + 1)])
        c.commit()
    finally:
        c.close()


def break_share(path):
    """共有を書けない形にする（実体の置き換えが失敗する）→ 戻すための控えを返す。"""
    keep = path.with_name(path.name + '.keep')
    shutil.move(str(path), str(keep))
    path.mkdir()
    return keep


def fix_share(path, keep):
    path.rmdir()
    shutil.move(str(keep), str(path))


tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl-mshare-'))
_orig = (ms._state.copy(), ms._mode_setting, ms._looks_shared, ms.paths.work_dir)
try:
    # ---- 1. 共有に置いていなければ何も変わらない ------------------------
    plain = tmp / 'local' / 'master.sqlite3'
    make_master(plain)
    ms._looks_shared = lambda p: False
    opened = ms.configure(plain)
    rec('共有でなければ開くのは設定どおりのパス', opened == plain, str(opened))
    rec('共有でなければ shared は False', ms.is_shared() is False)
    rec('共有でなければ書込サイクルは走らない', ms.begin_write() is None)
    rec('共有でなければ どのBlueprintでも書込サイクルに入らない',
        ms.writes_master('masters', 'POST') is False)
    rec('共有でなければ起動の取り込みもしない（口を呼ばない）', ms.startup(wait_sec=0) is False)

    # ---- 2. 共有に置くと、開くのは手元の写し ----------------------------
    share = tmp / 'share' / 'master.sqlite3'
    work = tmp / 'work'
    work.mkdir(parents=True, exist_ok=True)
    make_master(share, 'shared-1')
    ms._looks_shared = lambda p: True
    ms.paths.work_dir = lambda: work
    opened = ms.configure(share)
    rec('共有なら開くのは手元の写し', opened != share and opened.parent == work, str(opened))
    rec('configure は取り込まない（取り込みは起動の口）', not opened.exists(), str(opened))
    rec('起動の取り込みで写しが作られる', ms.startup() is True and opened.exists(), str(opened))
    rec('写しの中身は共有と同じ', read_value(opened) == 'shared-1', read_value(opened))
    rec('共有のときは非GETが書込サイクルに入る', ms.writes_master('masters', 'POST') is True)
    rec('GETは書込サイクルに入らない（読みは写しから）', ms.writes_master('masters', 'GET') is False)
    rec('マスタを書かない段は書込サイクルに入らない', ms.writes_master('logs', 'POST') is False)
    st = ms.status()
    rec('状態は口が答える（共有・置き場・改訂番号・錠なし）',
        st.get('shared') is True and st.get('source') == str(share) and st.get('lock', {}).get('locked') is False
        and 'error' not in st, str(st))

    # ---- 3. 書込サイクル ------------------------------------------------
    rev0 = ms.status()['revision']
    cyc = ms.begin_write('tester', 'PC1')
    rec('ロックを取れる', cyc is not None and cyc.held, str(cyc))
    lk = ms.status()['lock']
    rec('ロック中はそのことが読める', lk.get('locked') is True and lk.get('holderLogin') == 'tester', str(lk))
    make_master(opened, 'written-by-me')            # ハンドラが写しへ当てる
    pushed = cyc.end('tester')
    rec('変わっていれば押し出す', pushed is True, str(pushed))
    rec('共有へ反映されている', read_value(share) == 'written-by-me', read_value(share))
    rec('改訂番号が上がる', ms.status()['revision'] == rev0 + 1 and share_rev(share) == rev0 + 1,
        f"{rev0} -> {ms.status()['revision']}")
    rec('終わったらロックは解放されている', ms.status()['lock'].get('locked') is False, str(ms.status()['lock']))
    rec('終わったらこの端末の排他も返している', ms._write_lock.acquire(blocking=False) and ms._write_lock.release() is None)

    # ---- 3b. **当てる前に取り直す** -------------------------------------
    other_pc_writes(share, 'from-other-pc')
    rec('前提: 写しはまだ古い', read_value(opened) == 'written-by-me', read_value(opened))
    cyc = ms.begin_write('tester', 'PC1')
    rec('サイクルの頭で写しを取り直す（他端末の変更が入る）', read_value(opened) == 'from-other-pc', read_value(opened))
    make_master(opened, 'mine-on-top')
    cyc.end('tester')
    rec('自分の変更が共有へ出る', read_value(share) == 'mine-on-top', read_value(share))

    # ---- 4. ロックは待たせず理由を返す ----------------------------------
    lockfile = share.parent / 'master.lock.json'

    def put_lock(login, pc, secs=20):
        now = time.strftime('%Y-%m-%dT%H:%M:%S')
        exp = time.strftime('%Y-%m-%dT%H:%M:%S', time.localtime(time.time() + secs))
        lockfile.write_text(json.dumps({'token': 'x', 'holder_login': login, 'holder_pc': pc,
                                        'acquired_at': now, 'expires_at': exp}), encoding='utf-8')

    def try_begin(login, pc):
        try:
            c = ms.begin_write(login, pc)
            return c
        except ms.MasterLockHeld as e:
            return e

    put_lock('other', 'PC2')
    got = try_begin('me', 'PC1')
    rec('埋まっていれば理由付きで断る', isinstance(got, ms.MasterLockHeld) and got.holder_login == 'other', str(got))
    rec('誰が握っているかを言う', isinstance(got, ms.MasterLockHeld) and 'other' in str(got), str(got)[:60])
    rec('あと何秒かを言う', isinstance(got, ms.MasterLockHeld) and got.remaining >= 1, str(getattr(got, 'remaining', None)))
    rec('断ったあとこの端末の排他は残らない', ms._write_lock.acquire(blocking=False) and ms._write_lock.release() is None)
    lockfile.unlink()
    got = try_begin('me', 'PC1')
    rec('解放すればまた取れる', isinstance(got, ms._Cycle), str(got))
    got.abort()
    rec('取り消したら錠は空へ戻る', ms.status()['lock'].get('locked') is False, str(ms.status()['lock']))

    # ---- 4.5 自分の錠に自分が弾かれない（§9.384） ---------------------
    put_lock('me', 'PC1')
    got = try_begin('me', 'PC1')
    rec('自分の錠が残っていても自分は取れる', isinstance(got, ms._Cycle), str(got))
    if isinstance(got, ms._Cycle):
        got.abort()
    for who, why in ((('me', 'PC-OTHER'), '端末が違えば今までどおり断る'),
                     (('someone-else', 'PC1'), '同じ端末でもログインが違えば断る'),
                     (('', ''), '名乗れない端末は「自分」と言わない')):
        put_lock('me', 'PC1')
        got = try_begin(*who)
        rec(why, isinstance(got, ms.MasterLockHeld), str(got)[:60])
        lockfile.unlink(missing_ok=True)

    # ---- 5. 何も変わっていなければ押し出さない --------------------------
    before = share.stat().st_mtime_ns
    cyc = ms.begin_write('tester', 'PC1')
    pushed = cyc.end('tester')          # 何も書かずに閉じる
    rec('変わっていなければ押し出さない', pushed is False, str(pushed))
    rec('共有のファイルも触っていない', share.stat().st_mtime_ns == before)

    # ---- 6. 共有へ届かなくても読みは続く --------------------------------
    keep = read_value(opened)
    shutil.move(str(share), str(share) + '.gone')
    rec('共有が消えても起動の取り込みは例外にしない', ms.startup(wait_sec=0) is False, '')
    rec('共有が消えても読みは写しで続く', read_value(opened) == keep, read_value(opened))
    cyc = ms.begin_write('tester', 'PC1')
    rec('共有に実体が無いのは「初回」（書込サイクルには入れる・写しを正とする）', cyc is not None, str(cyc))
    cyc.abort()
    rec('取り消したらロックは残さない', ms.status()['lock'].get('locked') is False, str(ms.status()['lock']))
    shutil.move(str(share) + '.gone', str(share))

    # ---- 7. マスタへ書くBlueprintが一覧に全部載っている ------------------
    missing = []
    for f in (ROOT / 'backend' / 'routes').rglob('*.py'):   # 段は入れ子（§9.333）
        src = f.read_text(encoding='utf-8')
        if "DBS['MASTER']['path']" not in src:
            continue
        writes = re.search(r"connect\((?:path|master|DBS\['MASTER'\]\['path'\])\s*,\s*False\)", src) \
            or re.search(r"connect\(DBS\['MASTER'\]\['path'\]\)", src)
        if not writes or f.stem == 'common':          # 開き方の道具（口は持たない・呼ぶ段が載っていればよい）
            continue
        bp = f.parent.name if f.parent.name != 'routes' else f.stem
        if bp not in ms.WRITING_BLUEPRINTS:
            missing.append(bp)
    rec('マスタへ書く段は全部 WRITING_BLUEPRINTS に載っている',
        not missing, '載っていない: ' + ','.join(missing) if missing else '/'.join(sorted(ms.WRITING_BLUEPRINTS)))

    # ---- 8. 置き換える側のモジュールは with connect(...) を書かない --------
    leaky = []
    for name in ('master_share.py', 'schedule_sync.py'):
        tree = ast.parse((ROOT / 'backend' / name).read_text(encoding='utf-8'))
        for node in ast.walk(tree):
            if not isinstance(node, ast.With):
                continue
            for item in node.items:
                fn = item.context_expr
                if not isinstance(fn, ast.Call):
                    continue
                nm = (fn.func.id if isinstance(fn.func, ast.Name)
                      else fn.func.attr if isinstance(fn.func, ast.Attribute) else '')
                if nm == 'connect':
                    leaky.append(f'{name}:{fn.lineno}')
    rec('置き換える側のモジュールは with connect(...) を書かない（閉じないため）',
        not leaky, '／'.join(leaky) if leaky else 'master_share/schedule_sync')

    # ---- 9. 書き出せなかった変更を次の取り直しで消さない（§9.576） --------
    make_master(share, 'base-9')
    ms.startup()
    cyc = ms.begin_write('tester', 'PC1')
    make_master(opened, 'unpushed-9')
    keep_share = break_share(share)                # 共有へ置き換えられない形
    try:
        cyc.end('tester')
        raised = False
    except ms.MasterShareUnavailable:
        raised = True
    rec('書き出しの失敗は呼んだ側へ伝わる', raised, str(raised))
    rec('書き出せなかったことを知らせる字がある', '書き出せません' in cyc.notice, cyc.notice[:40])
    rec('書き出せなかった印が残る（写しの外）', ms.status().get('pending') is not None, str(ms.status().get('pending')))
    rec('失敗してもロックは返す', ms.status()['lock'].get('locked') is False, str(ms.status()['lock']))
    rec('失敗してもこの端末の排他は返す', ms._write_lock.acquire(blocking=False) and ms._write_lock.release() is None)
    rec('写しには変更が残る', read_value(opened) == 'unpushed-9', read_value(opened))
    fix_share(share, keep_share)
    cyc = ms.begin_write('tester', 'PC1')          # 次の書込（予定の追加など）
    rec('次の書込の頭で写しを消さない（送り直す）', read_value(opened) == 'unpushed-9', read_value(opened))
    rec('送り直した変更が共有へ出る', read_value(share) == 'unpushed-9', read_value(share))
    rec('送り直したら印は消える', ms.status().get('pending') is None, str(ms.status().get('pending')))
    rec('送り直したことを知らせる', '送り直しました' in cyc.notice, cyc.notice[:40])
    cyc.end('tester')

    # 9b. 送り直す前に共有が他の端末で進んでいた → 控えへ逃がして共有を取り込む
    cyc = ms.begin_write('tester', 'PC1')
    make_master(opened, 'mine-9b')
    keep_share = break_share(share)
    try:
        cyc.end('tester')
    except ms.MasterShareUnavailable:
        pass
    fix_share(share, keep_share)
    other_pc_writes(share, 'other-9b')              # 別の端末が書いた
    cyc = ms.begin_write('tester', 'PC1')
    asides = sorted(work.glob('master.unpushed.*.sqlite3'))
    rec('ぶつかったら共有を取り込む（他の端末の変更を踏み潰さない）', read_value(opened) == 'other-9b', read_value(opened))
    rec('ぶつかったら自分の変更は控えのファイルに残す',
        len(asides) == 1 and read_value(asides[0]) == 'mine-9b', str(asides))
    rec('ぶつかったことを控えの場所まで言う', bool(asides) and str(asides[0]) in cyc.notice, cyc.notice[:60])
    rec('ぶつかったあと印は消える', ms.status().get('pending') is None, str(ms.status().get('pending')))
    cyc.end('tester')
    for a in asides:
        a.unlink()

    # 9c. 共有へ届かないまま再起動しても、写しを消さない
    cyc = ms.begin_write('tester', 'PC1')
    make_master(opened, 'restart-9c')
    keep_share = break_share(share)
    try:
        cyc.end('tester')
    except ms.MasterShareUnavailable:
        pass
    share.rmdir()
    os.symlink(share.name, str(share))              # 共有の応答不良のかわり（確かめようとすると ELOOP＝分からない）
    ms.configure(share)
    ms.startup(wait_sec=0)
    rec('届かないまま起動しても写しは消さない', read_value(opened) == 'restart-9c', read_value(opened))
    rec('届かないまま起動しても印は残す', ms.status().get('pending') is not None, str(ms.status().get('pending')))
    try:
        ms.begin_write('tester', 'PC1')
        refused = False
    except ms.MasterShareUnavailable as e:
        refused = '残っています' in str(e)
    rec('届かない間の書込は理由つきで断る（写しを上書きしない）', refused, str(refused))
    rec('断ったあとロックは残さない', ms.status()['lock'].get('locked') is False, str(ms.status()['lock']))
    os.unlink(str(share))
    shutil.move(str(keep_share), str(share))        # 届くようになって起動
    ms.configure(share)
    ms.startup()
    rec('届くようになった起動で送り直す', read_value(share) == 'restart-9c' and ms.status().get('pending') is None,
        read_value(share))
    rec('送り直しのあともロックは残さない', ms.status()['lock'].get('locked') is False, str(ms.status()['lock']))

    # 9d. 画面へ言う道: 応答の頭（`X-WL-Master-Notice`）。after_request で閉じていることを実物の Flask で確かめる。
    from urllib.parse import unquote
    from flask import Flask, Blueprint
    from backend import access_mode
    fapp = Flask('t9d')
    bp = Blueprint('masters', 't9d')

    @bp.post('/t9d/write')
    def _t9d_write():
        make_master(opened, 'via-flask-9d')
        if hold:
            hold.append(break_share(share))      # 当てたあと・押し出す前に共有が書けなくなる
        return {'ok': True}
    fapp.register_blueprint(bp)
    access_mode.install(fapp)
    hold = [1]
    try:
        r = fapp.test_client().post('/t9d/write', json={})
    finally:
        if len(hold) > 1:
            fix_share(share, hold[1])
    hold.clear()
    note = unquote(r.headers.get('X-WL-Master-Notice', ''))
    rec('書き出せなかった書込は応答の頭で画面へ言う', r.status_code == 200 and '書き出せません' in note,
        f'{r.status_code} {note[:40] or r.get_json()}')
    rec('応答のあとロックは残さない', ms.status()['lock'].get('locked') is False, str(ms.status()['lock']))
    r = fapp.test_client().post('/t9d/write', json={})
    rec('次の書込で送り直したことも言う', '送り直しました' in unquote(r.headers.get('X-WL-Master-Notice', '')),
        unquote(r.headers.get('X-WL-Master-Notice', ''))[:40])
    rec('送り直した結果が共有に出ている', read_value(share) == 'via-flask-9d', read_value(share))

    # ---- 10. 凍結した試験表（§9.670）の「マスタを書くか」に Python が合う ----
    table = json.loads((ROOT / 'tests' / 'fixtures' / 'parity' / 'master_lock.json').read_text(encoding='utf-8'))
    bad = []
    n = 0
    for c in table:
        # ダッシュボードの数える口は Rust が答える（§9.797）ので、Python の一覧からは外した
        if c.get('fn') != 'writes_master' or str(c['args'][4]).startswith('masters.dashboard_'):
            continue
        n += 1
        _now, sh, bp_, m, ep = c['args']
        ms._state['shared'] = bool(sh)
        if ms.writes_master(bp_, m, ep) != c['want']:
            bad.append(c['args'])
    rec('試験表（凍結）の「マスタを書くか」の問いに合う', n > 0 and not bad, f'{n}件・食い違い {bad[:2]}')
finally:
    # 口の状態も共有でない形へ戻す（ほかの網の入口と共有する Rust の状態を残さない）
    try:
        ms._door('/__core/master/configure', {'src': '', 'mirror': ''})
    except Exception as _e:
        print('後片付け: 口を戻せません', _e)
    ms._state.clear(); ms._state.update(_orig[0])
    ms._mode_setting, ms._looks_shared, ms.paths.work_dir = _orig[1], _orig[2], _orig[3]
    shutil.rmtree(tmp, ignore_errors=True)

ng = [x for x in R if not x[1]]
print('\n=== SUMMARY ===')
print(f'{len(R)-len(ng)}/{len(R)} passed')
for n, _, d in ng:
    print(' -', n, d)
sys.exit(1 if ng else 0)
