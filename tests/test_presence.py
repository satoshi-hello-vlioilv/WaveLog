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
 6. 切断されたら**書き込みだけ**が止まる（どの書く口も同じ門が断る・読み・接続状況・ハートビートは止まらない）
 7. ハートビートで在席と接続の記録が書かれ、終わるときに在席だけが消える（同じ接続・新しい接続の数え方は試験表`presence_write`）

一時の置き場に立てたアプリ（`own_app.App`・§9.808）の、この端末の行の区分を置き換えて試す。
============================================================
"""
import json, os, pathlib, shutil, sys, tempfile, time, urllib.parse
from datetime import datetime, timedelta

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
sys.path.insert(0, str(ROOT / 'tests' / 'lib'))
from core_ask import ask  # noqa: E402
from own_app import App  # noqa: E402
from backend.changelog_data import APP_VERSION  # noqa: E402

R = []
def rec(n, ok, d=''):
    R.append((n, ok, d))
    print(('PASS' if ok else 'FAIL') + ': ' + n + (' -- ' + str(d)[:240] if d else ''))


D, M, U, O = '開発者', 'メンテナンス者', '一般ユーザー', '設備作業者'
can = lambda r, a: ask('roles', 'role_can', r, a, '')
uniq = str(os.getpid())
tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl-presence-'))
(tmp / 'a' / 'backend').mkdir(parents=True)   # 版は起動のときに読んで覚える
(tmp / 'a' / 'backend' / 'changelog_data.py').write_text(f"APP_VERSION='{APP_VERSION}'\n", encoding='utf-8')
app = App(tmp / 'a', {'pc_name': 'PC-ME'})
call = app.call
live = None


def be(role):
    app.row(権限区分=role)


def put(name, data):
    """置き場へ、ほかの端末のファイルを1つ置く。"""
    p = live / name
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(json.dumps(data, ensure_ascii=False), encoding='utf-8')
    return p


def online(key, login, pc, **k):
    return put(f'{key}.json', dict({'key': key, 'login': login, 'pc': pc, 'mode': 'edit', 'view': 'master', 'at': datetime.now().isoformat()}, **k))


def until(ok, sec=10):
    end = time.monotonic() + sec
    while not ok() and time.monotonic() < end:
        time.sleep(0.05)  # 待ち: 裏の糸が在席を書き終わるまで（上限つき）
    return ok()


try:
    # ---- 1. 区分の可否と既定 ---------------------------------------------
    rec('開発者・メンテナンス者・一般ユーザーは接続状況を見られる（利用者の指示）・設備作業者は見られない',
        all(can(r, 'presence:view') for r in (D, M, U)) and not can(O, 'presence:view'))
    rec('知らない行為はできない扱い', not can(D, 'presence:shutdown'))
    none = ask('edit_levels', 'default_permission_flags')
    rec('空欄・知らない綴り・登録の無い端末は一般ユーザー（編集可否の既定は互換のため「可」のまま）',
        [ask('roles', 'normalize_role', v) for v in ('', '管理者')] + [none['role'], none['canEdit']] == [U, U, U, True])

    # ---- 前提: この端末の行と置き場 ---------------------------------------
    login, pc = app.me()
    be(M)
    s, d = call('/api/presence')
    live = pathlib.Path(d['dir'])
    rec('一覧が置き場と出どころを答え、読めている', s == 200 and d['readable'] and d['historyReadable'] and d['source'] in ('master', 'schedule', 'local'), (d['source'], d['dir']))
    rec('この端末の名乗りと区分が載る', (d['me']['login'], d['me']['pc'], d['me']['role']) == (login, pc, M), d['me'])
    rec('この端末の版は動いているアプリの版', d['fleet']['myVersion'] == APP_VERSION, d['fleet']['myVersion'])

    # ---- 2. 区分はマスタが正 ----------------------------------------------
    a, dev = f'PC-A{uniq}@u{uniq}', f'PC-D{uniq}@boss{uniq}'
    be(D)
    rec('前提: 別の端末の人を開発者として登録できる', call('/api/access-permission-master', {'loginId': f'boss{uniq}', 'pcName': '', 'role': D, 'user_id': 't'})[0] == 200)
    be(M)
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
    got = json.loads(rev.read_text(encoding='utf-8')) if rev.exists() else {}
    rec('切断の指示が残る（誰が・どの端末から・理由）', s == 200 and (got.get('by'), got.get('byPc'), got.get('reason')) == (login, pc, '保守のため'), got)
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
    s, r = call('/api/measurement/backup', {'user_id': 'x'})
    rec('測定の保存も同じ理由で断る', s == 403 and 'boss' in r['error'] and (r['revoked'] or {}).get('by') == 'boss', r)
    s, r = call('/api/access-mode', {'mode': 'view'})
    rec('モードの切り替えも断る（理由つき）', s == 403 and 'boss' in r['error'], r)
    rec('いまのモードを読むと、切断の指示も載る', (call('/api/access-mode')[1]['revoked'] or {}).get('by') == 'boss')
    s, r = call('/api/presence')
    rec('読みと接続状況の口は止まらない（そこにしか状態が出ない）', s == 200 and (r['revoked'] or {}).get('by') == 'boss', r.get('revoked'))

    # ---- 7. ハートビートが在席と接続の記録を書く（§9.513） -------------------
    # **切断されていても断らない**（§9.808）。断ると画面は「サーバーとの接続が切れました」と別の理由を言い、
    # 在席も期限で消えて、管理する側の一覧から取り消す相手がいなくなる。
    key = d['me']['key']
    here, hist = live / f'{key}.json', live / 'history' / f'{key}.json'
    s, hb = call('/api/heartbeat?view=' + 'v' * 60, {})
    rec('切断されていてもハートビートは通る。応答は推奨の更新の席だけ（version を返さない・§9.610）', s == 200 and sorted(hb) == ['ok', 'update'], (s, hb))
    rec('ハートビートで在席と記録ができる（裏で書く）', until(lambda: here.exists() and hist.exists()))
    e, h = json.loads(here.read_text(encoding='utf-8')), json.loads(hist.read_text(encoding='utf-8'))
    rec('在席に 名乗り・モード・区分・画面（40字まで）・版 が載る',
        (e['login'], e['pc'], e['mode'], e['role'], e['view'], e['version']) == (login, pc, 'edit', D, 'v' * 40, APP_VERSION), e)
    rec('接続の記録にも版が載り、1回目の接続と数える', (h['sessions'], h['version']) == (1, APP_VERSION), h)
    was = here.stat().st_mtime_ns
    call('/api/heartbeat', {})
    rec('20秒たたないうちは書き直さない（共有への往復を増やさない）', here.stat().st_mtime_ns == was)
    rec('切断中の端末も一覧に残る（取り消す相手が見える）', any(x['key'] == key and x['revoked'] for x in call('/api/presence')[1]['items']))
    rec('自分への指示を取り消せば書けるようになる',
        call('/api/presence/allow', {'key': key})[0] == 200 and call('/api/access-permission-master/delete', {'id': -1})[0] != 403)
    s, r = call('/__core/schedule/leave', {})
    rec('終わるときに在席だけが消え、接続の記録は残る', s == 200 and not here.exists() and hist.exists(), r)
finally:
    app.close()
    shutil.rmtree(tmp, ignore_errors=True)

ng = [x for x in R if not x[1]]
print('\n=== SUMMARY ===')
print(f'{len(R)-len(ng)}/{len(R)} passed')
for n, _, d in ng:
    print(' -', n, d)
sys.exit(1 if ng else 0)
