#!/usr/bin/env python3
"""test_storage.py: 置き場を1箇所で答える／local.json を画面から直す（§9.267）。

============================================================
なぜ要るか
------------------------------------------------------------
置き場の設定は**2つの保存先**に分かれている——`config/local.json`（マスタDB
自身の置き場を決める4つ）とパス設定マスタ（それ以外）。利用者から見ると
同じ「置き場の設定」なのに直す場所が2つあり、しかも前者は画面に一切出て
いなかった（「local.jsonの扱いがわからない」）。

答えるのは Rust の `storage_layout.rs`（§9.805）。純粋な判定は凍結した試験表（`storage_calc`）が見るので、ここは
**1台ぶんのアプリ（`tests/lib/own_app.py`）の口に聞いて**、本物の `config/local.json` を書かせて確かめる。

ここで固定するのは次の12。
 1. 置き場は**1つの答え**（判定を画面へ写さない・§9.163）
 2. 保存値と「効いている値」を**混ぜない**（§9.250 ⑩の再発を防ぐ）
 3. `local.json` は**4つの鍵だけ**受ける（他は断る）
 4. 相対パスは断る（Windowsの綴りは絶対と読む）
 5. 空文字は「既定へ戻す」＝鍵ごと消す／**送っていない鍵は触らない**
 6. 書く前に控える（壊れた local.json は起動を止めうる）
 7. 作るのは**下見 → apply** の2段（下見では1つも作らない）
 8. `存在するか`は3値（True/False/**None＝確かめられなかった**）で、
    Noneを「無い」と同じに扱わない
 9. `local.json` を**読めなかったことを黙らない**（§9.271）
10. 置き場は**フォルダで書いてもよい**（マスタ・測定データ・作業予定とも）
11. 「これから効く値」も「作る先」も**環境変数を展開してから**答える
12. 共通設定で**保存した値が全部読み出せる**（保存はできるのに欄が空のまま、を作らない・§9.258）
============================================================
"""
import json
import os
import pathlib
import shutil
import sqlite3
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT), str(ROOT / 'tests' / 'lib')]
from own_app import App  # noqa: E402 パスを通してから読む

R = []


def rec(n, ok, d=''):
    R.append((n, bool(ok), d))
    print(('PASS' if ok else 'FAIL') + ': ' + n + (' -- ' + str(d) if d else ''))


tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl-storage-'))
os.environ['WL_TEST_ROOT'] = str(tmp / 'expand')   # アプリの子プロセスにも渡る
app = None


def layout():
    return app.call('/api/storage-layout')[1]


def item(key, lay=None):
    return next((x for x in (lay or layout())['items'] if x['key'] == key), {})


def local(**values):
    """local.json を書き換える口。→ (状態, 答え)"""
    return app.call('/api/storage-layout/local-config', values)


def prepare(path, mode='dir', apply=False):
    """置き場を用意する口。→ (状態, 計画か断りの字)"""
    st, x = app.call('/api/storage-layout/prepare', {'path': str(path), 'mode': mode, 'apply': apply})
    return st, x.get('plan') or x.get('error')


try:
    app = App(tmp / 'pc', {'pc_name': 'PC-STORAGE'})
    app.mode('edit')
    lc = app.home / 'config' / 'local.json'

    # ---- 1. 置き場は1つの答え -------------------------------------
    L = layout()
    keys = {x['key'] for x in L['items']}
    rec('本体3つ（マスタ・作業予定・測定データ共有）が必ず載る', {'master', 'schedule', 'recordsShare'} <= keys, sorted(keys))
    rec('この端末の測定データと作り直せるファイルも載る', {'recordsLocal', 'work'} <= keys, sorted(keys))
    groups = {x['group'] for x in L['items']}
    rec('群は3つ（この端末の中／みんなで使う／読むだけ）', groups <= {'terminal', 'share', 'read'} and len(groups) >= 2, sorted(groups))
    rec('local.json の4つも同じ答えに載る',
        [f['key'] for f in L['localConfig']] == ['db_dir', 'master_db_path', 'records_db_path', 'master_share_mode'], [f['key'] for f in L['localConfig']])
    rec('優先順位はサーバーが言う（出どころが名前で入る）',
        all(x.get('from') for x in L['items'] if x['key'] in ('master', 'recordsLocal', 'schedule')),
        json.dumps({x['key']: x.get('from') for x in L['items']}, ensure_ascii=False))
    rec('置き場の種類は文字で返る（画面で判定しない）', all(x['kind'] in ('network', 'cloud', 'local', '') for x in L['items']),
        sorted({x['kind'] for x in L['items']}))
    rec('直せないものは直せないと返る（作り直せるファイル・参照データ）', not item('work', L)['editable'], 'work.editable')

    # ---- 2. 保存値と「効いている値」を混ぜない（§9.250 ⑩） ----------
    m = item('master', L)
    rec('保存していない置き場の saved は空（効いている値を入れない）',
        m['saved'] == '' and m['path'] == str(app.home / 'db' / 'master.sqlite3'), f"saved={m['saved']!r} path={m['path']!r}")

    # ---- 3〜5. local.json が受ける鍵と値 ---------------------------
    st, x = local(sikalot_source='local')
    rec('知らない鍵は書かない', st == 400 and not lc.exists(), x)
    st, x = local(db_dir='rel/ative')
    rec('相対パスは断る', st == 400 and '絶対パス' in x['error'] and not lc.exists(), x)
    st, x = local(master_share_mode='yes')
    rec('選択肢に無い値は断る', st == 400 and 'master_share_mode' in x['error'], x)
    st, x = local(db_dir=r'%WL_NO_SUCH_VAR%\x')
    rec('中身が空の変数は断る（理由を言い分ける）', st == 400 and '環境変数' in x['error'], x)

    before = (item('master')['active'], item('recordsLocal')['active'])
    st, x = local(db_dir=r'C:\WaveLogData', master_share_mode='on')
    want = {'db_dir': r'C:\WaveLogData', 'master_share_mode': 'on'}
    rec('書いた値がそのまま入る（Windowsの綴りは絶対パスと読む）', st == 200 and x['values'] == want, x.get('values'))
    rec('効くのは次の起動からだと言う', x.get('restartRequired') is True and x['path'] == str(lc), x.get('path'))
    rec('ファイルにも同じものが入る（読み返せる）', json.loads(lc.read_text(encoding='utf-8')) == want, lc.read_text(encoding='utf-8'))
    rec('保存しても「いま効いている値」は変わらない（決まるのは起動のとき）', (item('master')['active'], item('recordsLocal')['active']) == before, before)
    st, x = local(records_db_path=r'D:\r.sqlite3')
    rec('送っていない鍵は触らない（§9.212 ②）', x['values'] == {**want, 'records_db_path': r'D:\r.sqlite3'}, x['values'])
    st, x = local(db_dir='')
    rec('空文字は「既定へ戻す」＝鍵ごと消える', 'db_dir' not in x['values'], x['values'])
    # ---- 6. 控え -------------------------------------------------
    rec('書く前に控える（戻せる道を残す）',
        bool(x['backup']) and 'db_dir' in json.loads(pathlib.Path(x['backup']).read_text(encoding='utf-8')), x['backup'])
    # **保存するのは書いたまま**——展開して保存すると端末ごとに違う字になり、同じ local.json を全端末へ配れない
    st, x = local(db_dir=r'%WL_TEST_ROOT%\WaveLog')
    rec('保存するのは書いたまま（同じlocal.jsonを全端末へ配れる）', x['values']['db_dir'] == r'%WL_TEST_ROOT%\WaveLog', x['values'])

    # ---- 7. 下見 → apply -----------------------------------------
    deep = tmp / 'a' / 'b' / 'c'
    st, plan = prepare(deep)
    rec('下見は「何を作るか」を上から順に返す', plan['dirs'] == [str(tmp / 'a'), str(tmp / 'a' / 'b'), str(deep)], plan['dirs'])
    rec('下見では1つも作らない', not (tmp / 'a').exists(), str(deep))
    st, done = prepare(deep, apply=True)
    rec('applyで作る', deep.is_dir() and done.get('done') is True, done)
    rec('作ったあと書けるかまで見る', done.get('writable') is True and not list(deep.iterdir()), done)
    rec('作ったあとの下見は「もうあります」', prepare(deep)[1]['already'] is True)
    dbf = tmp / 'x' / 'records.sqlite3'
    prepare(dbf, 'file', True)
    # **開けたことで終わらせない**——`sqlite3.connect()`は遅延なので、0バイトのファイルでも例外を出さずに開ける。
    err = ''
    try:
        con = sqlite3.connect(f'file:{dbf}?mode=ro', uri=True)
        try:
            con.execute('PRAGMA schema_version').fetchone()
        finally:
            con.close()
    except sqlite3.Error as e:
        err = str(e)
    rec('.sqlite3 は空のDBとして作る（0バイトのファイルは読めない）', dbf.exists() and dbf.stat().st_size > 0 and not err,
        f'{dbf.stat().st_size if dbf.exists() else "無い"}バイト {err}')
    rec('置き場が空なら断る', prepare('')[0] == 400, prepare('')[1])
    st, plan = prepare('%WL_TEST_ROOT%/WaveLog/master.sqlite3', 'file')
    rec('「無いので作る」も環境変数を展開してから答える', st == 200 and plan['path'] == str(tmp / 'expand' / 'WaveLog' / 'master.sqlite3'), plan)
    rec('下見では1つも作っていない', not (tmp / 'expand').exists())
    st, why = prepare('%WL_NOT_DEFINED_VAR%/x')
    rec('未定義の変数は理由を言い分ける', st == 400 and '空でした' in why, why)

    # ---- 書けない端末 ---------------------------------------------
    app.mode('schedule')
    was = lc.read_bytes()
    rec('編集モードでなければ local.json も置き場も書かない',
        local(db_dir='/other')[0] == 403 and prepare(tmp / 'nope', apply=True)[0] == 403 and lc.read_bytes() == was and not (tmp / 'nope').exists())
    app.mode('edit')

    # ---- 11. 「これから効く値」は展開してから答える（§9.271） ----------
    local(db_dir='', records_db_path='', master_share_mode='', master_db_path='%WL_TEST_ROOT%')
    m, f = item('master'), next(x for x in layout()['localConfig'] if x['key'] == 'master_db_path')
    rec('「これから効く値」は、フォルダで書いても変数で書いてもファイルまで答える',
        m['path'] == str(tmp / 'expand' / 'master.sqlite3') and m['saved'] == '%WL_TEST_ROOT%', m['path'])
    rec('変数で書いてあるときは展開した姿も出す', f['value'] == '%WL_TEST_ROOT%' and f['expanded'] == str(tmp / 'expand'), f['expanded'])

    # ---- 9. local.json を読めなかったことを黙らない（§9.271）----------
    # 「1つも書かれていない」のとまったく同じ結果になり、画面にもログにも何も出なかった（実機の報告）
    good = '{"master_db_path": "%s"}' % str(tmp / 'm').replace(os.sep, '/')
    for name, data, bad in (('ふつうのUTF-8', good.encode(), False), ('BOM付き', b'\xef\xbb\xbf' + good.encode(), False),
                            ('ANSI(CP932)', ('{"_説明": "置き場", ' + good[1:]).encode('cp932'), False), ('カンマの打ち過ぎ', b'{"master_db_path": "x",}', True)):
        lc.write_bytes(data)
        L = layout()
        saved = item('master', L)['saved']
        rec(f'{name}: ' + ('読めない理由が画面の答えに入る' if bad else '読める（理由は空）'),
            (bool(L['localConfigError']) and 'local.json' in L['localConfigError'] and saved == '') if bad
            else (L['localConfigError'] == '' and saved != ''), (L['localConfigError'][:80], saved))

    # ---- 10. 置き場はフォルダで書いてもよい（§9.271）-------------------
    from backend.db_access import resolve_db_file, resolve_schedule_share  # noqa: E402
    folder = '\\\\srv\\共有\\Records'
    rec('マスタ・測定データ・作業予定: フォルダを書いたら決まった名前を足す',
        str(resolve_db_file(folder, 'master.sqlite3')).endswith('master.sqlite3') and str(resolve_db_file(folder, 'records.sqlite3')).endswith('records.sqlite3')
        and resolve_schedule_share(folder) == resolve_db_file(folder, 'schedule.sqlite3'), str(resolve_schedule_share(folder)))
    keep = str(resolve_db_file(folder + '\\master.sqlite3', 'master.sqlite3'))
    rec('ファイル名まで書いてあればそのまま', keep.count('master.sqlite3') == 1, keep)
    rec('空欄は None（既定へ落とす）', resolve_db_file('', 'master.sqlite3') is None)
    # **本体が実際にそこを開くこと**まで見る（§9.268）。起動のときに1回だけ決まる値なので、開き直して確かめる
    box = tmp / 'folderstyle'
    box.mkdir()
    shutil.copy(app.home / 'db' / 'master.sqlite3', box / 'master.sqlite3')
    lc.write_text(json.dumps({'master_db_path': str(box), 'master_share_mode': 'off'}), encoding='utf-8')
    out = subprocess.run([sys.executable, '-c', 'import pathlib; from backend import paths; '
                          f'paths.local_config_path = lambda: pathlib.Path({str(lc)!r}); '
                          'from backend import db_access; print(db_access._MASTER_PATH_CONFIGURED)'],
                         cwd=str(ROOT), capture_output=True, text=True, timeout=120)
    got = (out.stdout or '').strip().splitlines()[-1:] or [(out.stderr or '')[-160:]]
    rec('Python もフォルダ指定でその中の master.sqlite3 を開く', got[0] == str(box / 'master.sqlite3'), got[0])
    app.restart()
    app.mode('edit')
    pc = app.call('/api/path-config-master')[1]
    rec('Rust もフォルダ指定でその中の master.sqlite3 を開く', item('master')['active'] == pc['master_path'] == str(box / 'master.sqlite3'),
        (item('master')['path'], pc.get('master_path')))

    # ---- 12. 保存した設定は全部読み出せる（§9.258） --------------------
    want = {'records_share_dir': str(tmp / 'rec'), 'schedule_share_path': str(tmp / 'sched'), 'db_mirror_update': 'manual', 'pc_name': 'PC-新しい名前',
            'cleanup_keep_days': '9', 'update_dir': '/srv/app'}
    st, x = app.call('/api/path-config-master', {**want, 'user_id': 't'})
    pc = app.call('/api/path-config-master')[1]
    rec('保存した設定が全部、画面へ返る（写しの更新は前は返らなかった）',
        st == 200 and {k: pc['values'].get(k) for k in want} == want, (x, {k: pc['values'].get(k) for k in want}))
    rec('PC 名は保存したらすぐ効く（再起動を待たせない）', pc['active']['pc_name'] == 'PC-新しい名前', pc['active'].get('pc_name'))
    rec('置き場は「保存した値」と「いま効いている値」を分けて言う（効くのは再起動のあと）',
        item('recordsShare')['saved'] == str(tmp / 'rec') and item('recordsShare')['active'] == '' and pc['active']['records_share_dir'] == '',
        {k: item('recordsShare').get(k) for k in ('saved', 'active')})
    app.restart()
    rec('開き直すと、その置き場が効く', item('recordsShare')['active'] == str(tmp / 'rec'), item('recordsShare').get('active'))
finally:
    if app:
        app.close()
    os.environ.pop('WL_TEST_ROOT', None)
    shutil.rmtree(tmp, ignore_errors=True)

ng = [x for x in R if not x[1]]
print('\n=== SUMMARY ===')
print(f'{len(R)-len(ng)}/{len(R)} passed')
for n, _, d in ng:
    print(' -', n, d)
sys.exit(1 if ng else 0)
