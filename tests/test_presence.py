#!/usr/bin/env python3
"""test_presence.py: 誰が繋いでいるかを見せ、切断する（§9.272・§9.788）。

============================================================
なぜ要るか
------------------------------------------------------------
作業予定は**設備ごとの編集セッション**（§9.211 ②）を持っていたが、マスタ側は
「誰が触っているか」がまったく見えなかった。書込サイクル（§9.263）が塞いで
いるのは**ファイルの壊れ方**で、**人と人の衝突**は別の話。

画面の5本の答えの中身（区分ごとの可否・期限・版の配布・開発者を除く最新版・残るファイル）は
試験表`presence_admin`・`presence`・`presence_files`が見張る。ここが見るのは**つなぎ**——動いている
サーバーが、本物のマスタの区分と本物の置き場を読んで実際に断り、書くこと:

 1. 権限区分の可否と既定（登録の無い端末に管理の権限を配らない）
 2. 一覧: 区分は在席ファイルの自己申告でなくマスタから引く・置き場・版・記録が載る
 3. 切断: 権限が無い／相手が上位／もう居ない／自分自身 を言い分ける・指示が残る・取り消せる
 4. 鍵に区切りの入った物は受け取らない（鍵はそのままファイル名になる）
 5. 記録を消せるのは開発者・メンテナンス者だけで、接続中は消さない
 6. 切断されたら**書き込みだけ**が止まる（Rust の口も Python の口も・読みと接続状況の口は止まらない）
 7. 在席と接続の記録を書く（同じ接続・新しい接続・閉じる）
 8. 窓（exe）の版の名乗りと、再起動の知らせ

この端末の行の区分を SQL で置き換えて試し、最後に元へ戻す。置いたファイルも消す。
============================================================
"""
import json, os, pathlib, shutil, sqlite3, sys, tempfile, urllib.error, urllib.parse, urllib.request
from datetime import datetime, timedelta

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
os.environ.setdefault('WAVELOG_CORE_URL', 'http://127.0.0.1:5029')   # Rust の入口（網が立てる・書く側の口は§9.676）
B = os.environ['WAVELOG_CORE_URL']

from backend import presence  # noqa: E402
from backend import access_mode as am  # noqa: E402
from backend.repositories import master_repo as mr  # noqa: E402

R = []
def rec(n, ok, d=''):
    R.append((n, ok, d))
    print(('PASS' if ok else 'FAIL') + ': ' + n + (' -- ' + str(d)[:240] if d else ''))


def call(path, body=None):
    req = urllib.request.Request(B + path, headers={'Content-Type': 'application/json'},
                                 data=None if body is None else json.dumps(body, ensure_ascii=False).encode())
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            return r.status, json.loads(r.read())
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b'{}')


D, M, U, O = mr.ROLE_DEVELOPER, mr.ROLE_MAINTAINER, mr.ROLE_USER, mr.ROLE_OPERATOR
uniq = str(os.getpid())
tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl-presence-'))
box = tmp / 'presence'
_dir = presence.presence_dir
live = master = None
placed_files, ME, was = [], None, None


def sql(q, a=()):
    with sqlite3.connect(master) as c:
        return c.execute(q, a).fetchall()


def be(role):
    sql('UPDATE [アクセス権限マスタ] SET [権限区分]=? WHERE [権限ID]=?', (role, ME))


def put(name, data):
    """動いているサーバーの置き場へ、ほかの端末のファイルを1つ置く（最後に消す）。"""
    p = live / name
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(json.dumps(data, ensure_ascii=False), encoding='utf-8')
    placed_files.append(p)
    return p


def online(key, login, pc, **k):
    return put(f'{key}.json', dict({'key': key, 'login': login, 'pc': pc, 'mode': 'edit', 'view': 'master', 'at': datetime.now().isoformat()}, **k))


try:
    # ---- 1. 区分の可否と既定 ---------------------------------------------
    rec('開発者・メンテナンス者・一般ユーザーは接続状況を見られる（利用者の指示）・設備作業者は見られない',
        all(mr.role_can(r, 'presence:view') for r in (D, M, U)) and not mr.role_can(O, 'presence:view'))
    rec('知らない行為はできない扱い', not mr.role_can(D, 'presence:shutdown'))
    rec('空欄・知らない綴り・登録の無い端末は一般ユーザー（編集可否の既定は互換のため「可」のまま）',
        (mr.normalize_role(''), mr.normalize_role('管理者'), mr._DEFAULT_PERMISSION_FLAGS['role'], mr._DEFAULT_PERMISSION_FLAGS['canEdit']) == (U, U, U, True))

    # ---- 前提: この端末の行と置き場 ---------------------------------------
    first = call('/api/access-permission-master')[1]
    master = first['master_path']
    mode = call('/api/access-mode')[1]
    mine = [x for x in first['items'] if x['loginId'] == mode.get('loginId') and x['pcName'] == mode.get('pcName')]
    rec('前提: この端末の行がマスタに在る（名乗りはサーバーが答える）', len(mine) == 1, (mode.get('loginId'), mode.get('pcName')))
    ME = mine[0]['id']
    was = sql('SELECT [権限区分] FROM [アクセス権限マスタ] WHERE [権限ID]=?', (ME,))[0][0]
    be(M)
    s, d = call('/api/presence')
    live = pathlib.Path(d['dir'])
    rec('一覧が置き場と出どころを答え、読めている', s == 200 and d['readable'] and d['historyReadable'] and d['source'] in ('master', 'schedule', 'local'), (d['source'], d['dir']))
    rec('置き場は書く側（Python が渡す`dir`）と同じ場所', live == pathlib.Path(presence.presence_dir()[0]), (str(live), str(presence.presence_dir()[0])))
    rec('この端末の名乗りと区分が載る', (d['me']['login'], d['me']['pc'], d['me']['role']) == (mode.get('loginId'), mode.get('pcName'), M), d['me'])
    from backend.changelog_data import APP_VERSION
    rec('この端末の版は動いているアプリの版', d['fleet']['myVersion'] == APP_VERSION, d['fleet']['myVersion'])

    # ---- 2. 区分はマスタが正 ----------------------------------------------
    a, dev = f'PC-A{uniq}@u{uniq}', f'PC-D{uniq}@boss{uniq}'
    sql('INSERT INTO [アクセス権限マスタ] ([ログインID],[PC名],[編集可否],[表示順],[有効],[権限区分]) VALUES (?,?,1,999,1,?)', (f'boss{uniq}', '', D))
    online(a, f'u{uniq}', f'PC-A{uniq}', role=D)          # 自己申告は開発者
    online(dev, f'boss{uniq}', f'PC-D{uniq}', role=U)      # 自己申告は一般ユーザー
    online(f'PC-O{uniq}@o', 'o', f'PC-O{uniq}', at=(datetime.now() - timedelta(seconds=105)).isoformat())
    d = call('/api/presence')[1]
    by = {x['key']: x for x in d['items']}
    rec('期限切れの在席は出ない・開いている画面も運ばれる', f'PC-O{uniq}@o' not in by and by[a]['view'] == 'master', sorted(by))
    rec('区分は在席ファイルではなくマスタから引く', (by[a]['role'], by[dev]['role']) == (U, D), (by[a]['role'], by[dev]['role']))
    rec('切断できる相手だけボタンが出る（自己申告で免れられない・開発者は切れない）', (by[a]['canDisconnect'], by[dev]['canDisconnect']) == (True, False))
    rec('できることも答える', d['can']['canDisconnect'] is True and d['can']['canDisconnectDeveloper'] is False, d['can'])
    rec('一覧に最新版・版の状態・利用者ごとの合計が載る（画面は並べるだけ）',
        bool(d['fleet']['latestVersion']) and bool(d['fleet']['users']) and all('outdated' in x for x in d['items']), d['fleet']['counts'])
    s, sp = call('/api/presence/release-spread?version=' + urllib.parse.quote(APP_VERSION))
    rec('配る版と違う版の端末の数を答える（版が無ければ数えない）',
        s == 200 and sp['spread']['total'] >= sp['spread']['behind'] >= 0 and call('/api/presence/release-spread')[1]['spread'] is None, sp)

    # ---- 3. 切断 ----------------------------------------------------------
    be(U)
    s, r = call('/api/presence/disconnect', {'key': a})
    # **「開発者」の字は両方の文言に出る**ので、別の理由の403と取り違えない字で見る
    rec('一般ユーザーは「権限が無い」と断られる（403）', s == 403 and 'だけができます' in r['error'] and U in r['error'], r)
    be(O)
    rec('設備作業者には一覧も数も出さない（403）', (call('/api/presence')[0], call('/api/presence/release-spread?version=1')[0]) == (403, 403))
    be(M)
    s, r = call('/api/presence/disconnect', {'key': dev})
    rec('メンテナンス者は開発者を切れず、理由は「相手が上位だから」（403）', s == 403 and 'は切断できません' in r['error'] and D in r['error'] and 'だけができます' not in r['error'], r)
    s, r = call('/api/presence/disconnect', {'key': a, 'reason': '保守のため'})
    rev = live / f'{a}.revoke.json'
    placed_files.append(rev)
    got = json.loads(rev.read_text(encoding='utf-8')) if rev.exists() else {}
    rec('切断の指示が残る（誰が・どの端末から・理由）', s == 200 and (got.get('by'), got.get('byPc'), got.get('reason')) == (mode.get('loginId'), mode.get('pcName'), '保守のため'), got)
    x = next((x for x in call('/api/presence')[1]['items'] if x['key'] == a), {})
    rec('一覧に切断中と出る', (x.get('revoked') or {}).get('reason') == '保守のため', x.get('revoked'))
    rec('もう居ない相手は409・自分自身は400', (call('/api/presence/disconnect', {'key': f'PC-ZZ{uniq}@nobody'})[0], call('/api/presence/disconnect', {'key': d['me']['key']})[0]) == (409, 400))
    s, r = call('/api/presence/allow', {'key': a})
    rec('切断を取り消せる', s == 200 and not rev.exists(), s)

    # ---- 4. 鍵はそのままファイル名になる -----------------------------------
    victim = put(f'keep{uniq}.json', {'key': f'keep{uniq}', 'at': '2020-01-01T00:00:00'})
    got = [call('/api/presence/forget', {'key': k})[0] for k in (f'../keep{uniq}', f'..\\keep{uniq}', f'C:keep{uniq}')]
    rec('区切りの入った鍵は断り、記録の外のファイルを消さない', got == [400, 400, 400] and victim.exists(), got)

    # ---- 5. 記録を消す -----------------------------------------------------
    old = f'PC-H{uniq}@h'
    ha, ho = put(f'history/{a}.json', {'key': a, 'login': f'u{uniq}', 'pc': f'PC-A{uniq}', 'sessions': 1}), put(f'history/{old}.json', {'key': old, 'login': 'h', 'pc': f'PC-H{uniq}', 'sessions': 2})
    be(U)
    rec('記録を消せるのは開発者・メンテナンス者だけ（403）', call('/api/presence/forget', {'key': old})[0] == 403 and ho.exists())
    be(M)
    rec('接続中の端末の記録は消さない（409）', call('/api/presence/forget', {'key': a})[0] == 409 and ha.exists())
    rec('使わなくなった端末の記録は消せる', call('/api/presence/forget', {'key': old})[0] == 200 and not ho.exists())

    # ---- 6. 切断されたら書き込みだけ止まる ---------------------------------
    be(D)
    put(f"{d['me']['key']}.revoke.json", {'key': d['me']['key'], 'by': 'boss', 'byPc': 'PC-BOSS', 'reason': '点検', 'at': datetime.now().isoformat()})
    s, r = call('/api/access-permission-master/delete', {'id': -1})
    rec('切断されると Rust の書く口は403で、切断した人と理由を言う', s == 403 and 'boss' in r['error'] and '点検' in r['error'], r)
    am.forget_revocation()
    import apppath  # noqa: F401 `program/` を探索先へ（§9.404）
    import app as appmod
    c = appmod.app.test_client()
    r = c.post('/api/path-config-master', json={'user_id': 'x'})
    rec('Python の書く口も同じ指示を読んで403', r.status_code == 403 and 'boss' in (r.get_json().get('error') or ''), r.get_json())
    s, r = call('/api/presence')
    rec('読みと接続状況の口は止まらない（そこにしか状態が出ない）', s == 200 and (r['revoked'] or {}).get('by') == 'boss', r.get('revoked'))
    rec('自分への指示を取り消せば書けるようになる', call('/api/presence/allow', {'key': d['me']['key']})[0] == 200)
    am.forget_revocation()
    rec('取り消しは Python の書込ガードにも届く', am.revocation_now() is None)

    # ---- 7. 在席と接続の記録を書く（§9.513） -------------------------------
    # 在席は「いま」しか持たない。版の配布を決めるには**消えない記録**が要る。
    # 時刻は本文の`now`で固定する（実時間を待たない・Rust の状態は網の外と共有なので端末名は実行ごとに一意）
    presence.presence_dir = lambda: (box, 'master')
    hl, hpc, T0, TTL = f'h1-{uniq}', f'PC-H-{uniq}', 1796000000.0, 75
    hk = f'{hpc}@{hl}'
    hp, ep = box / 'history' / f'{hk}.json', box / f'{hk}.json'
    read = lambda p: json.loads(p.read_text(encoding='utf-8')) if p.exists() else {}
    presence.touch(hl, hpc, force=True, now=T0)
    h, e = read(hp), read(ep)
    rec('接続すると在席と記録ができ、どちらにも版が載る（端末ごとに1ファイル・在席の隣の history）',
        h.get('sessions') == 1 and h.get('version') == e.get('version') == APP_VERSION and bool(e.get('since')), str(h)[:120])
    presence.touch(hl, hpc, force=True, now=T0 + 70)
    h = read(hp)
    rec('続けて繋いでいれば、同じ接続のまま接続時間が進む', (h.get('sessions'), h.get('totalSec')) == (1, 70), h.get('totalSec'))
    presence.touch(hl, hpc, force=True, now=T0 + 70 + TTL + 60)
    h = read(hp)
    rec('TTLより長く途切れたら新しい接続として数える（途切れた時間は数えない）', (h.get('sessions'), h.get('totalSec')) == (2, 70))
    presence.leave(hl, hpc, now=T0 + 70 + TTL + 70)
    rec('閉じても記録は残る（在席だけが消える）', hp.exists() and not ep.exists())
    presence.presence_dir = _dir
    r = c.post('/api/heartbeat')
    hb = r.get_json() or {}
    rec('ハートビートの応答は推奨の更新の席だけ（version を返さない・§9.610）',
        r.status_code == 200 and hb.get('ok') is True and 'update' in hb and 'version' not in hb, str(hb))

    # ---- 窓（exe）の版（§9.552、利用者の指示「1と2を進めて」の 1-C） ----------
    # 窓は Python が止まると起こし直すので、**窓だけ古い**ことが起こる（`.py`の更新時刻では
    # 「再起動が要る」と言えない）。答えは desktop_shell.stale() の1箇所。
    from backend import desktop_shell as ds
    put = {'commit': '3e1b43ed1bd5aee32ff1f2a965502248901a3827'}
    rec('窓の版: 窓が作ったコミットと配ってある exe が違えば「違う」',
        ds.stale({'kind': 'desktop', 'commit': '0123456789'}, put) is True
        and ds.stale({'kind': 'desktop', 'commit': put['commit']}, put) is False)
    rec('窓の版: 比べられないときは「分からない」（窓の外・名乗らない古い窓・配布の名乗りなし）',
        ds.stale({'kind': '', 'commit': ''}, put) is None
        and ds.stale({'kind': 'desktop', 'commit': ''}, put) is None
        and ds.stale({'kind': 'desktop', 'commit': '0123456789'}, {}) is None)
    keep_env = {k: os.environ.get(k) for k in ('WAVELOG_SHELL', 'WAVELOG_SHELL_COMMIT')}
    try:
        os.environ.pop('WAVELOG_SHELL', None)
        outside = presence.shell_mark()
        os.environ['WAVELOG_SHELL'] = 'desktop'
        os.environ.pop('WAVELOG_SHELL_COMMIT', None)
        unnamed = presence.shell_mark()
        os.environ['WAVELOG_SHELL_COMMIT'] = put['commit']
        named = presence.shell_mark()
    finally:
        for k, v in keep_env.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v
    rec('在席へ書く窓の版: 窓の外は空・名乗らない古い窓は「?」・窓は短いコミット',
        (outside, unnamed, named) == ('', '?', '3e1b43e'), str((outside, unnamed, named)))
    # 再起動の知らせ（§9.200）も窓だけ古いときに出す。理由は言い分ける（画面の字が変わる）
    from backend.routes import core as rc
    keep = (rc._python_changed, ds.stale)
    try:
        cases = {}
        for py, win in ((False, True), (True, True), (False, False), (None, True), (None, None), (False, None)):
            rc._python_changed, ds.stale = (lambda v=py: v), (lambda v=win: v)
            cases[(py, win)] = rc._restart_needed()
    finally:
        rc._python_changed, ds.stale = keep
    rec('再起動の知らせ: 窓だけ古いときも出し、理由を言い分ける（中身が先）',
        cases[(False, True)] == (True, 'window') and cases[(True, True)] == (True, 'python')
        and cases[(None, True)] == (True, 'window') and cases[(False, False)] == (False, '')
        and cases[(False, None)] == (False, ''), str(cases))
    rec('再起動の知らせ: 中身を確かめられなければ「分からない」（不要と言わない）',
        cases[(None, None)] == (None, ''), str(cases[(None, None)]))

    # ---- 段の宣言 --------------------------------------------------------
    # **3モードとも許すのは意図**（区分は編集可否と別の軸）。宣言を落とすと
    # 閲覧モードの開発者が切断できなくなる。
    rec('接続の管理は3モードとも通す（区分で判定するため）',
        am._WRITE_ALLOWED_MODES.get('presence') == {'edit', 'view', 'schedule'},
        str(am._WRITE_ALLOWED_MODES.get('presence')))
finally:
    presence.presence_dir = _dir
    if ME is not None and was is not None:
        be(was)
        sql('DELETE FROM [アクセス権限マスタ] WHERE [ログインID]=?', (f'boss{uniq}',))
    for p in placed_files:
        p.unlink(missing_ok=True)
    am.forget_revocation()
    shutil.rmtree(tmp, ignore_errors=True)

ng = [x for x in R if not x[1]]
print('\n=== SUMMARY ===')
print(f'{len(R)-len(ng)}/{len(R)} passed')
for n, _, d in ng:
    print(' -', n, d)
sys.exit(1 if ng else 0)
