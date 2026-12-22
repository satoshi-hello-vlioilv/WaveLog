#!/usr/bin/env python3
"""test_scowner.py: 共有スケジュールの書込役（§9.192・§9.269・§9.301・§9.792）

共有の `schedule.sqlite3` へ**実際に書く役を1台に絞る**。ほかの端末は書き込みだけをその1台へ頼み、読みは手元の写しから。
**本物のアプリを2台**（PC-A・PC-B）立てて同じ共有のフォルダを指させ、画面が使う口と、LAN の受け口だけで確かめる。

 1. 既定は入。`off` にすれば誰も名乗らず、各端末が自分で書く
 2. 最初の1台が書込役になり、2台目は名乗り出ない
 3. 受け口は**合言葉**と**予定を書く7本**しか受けない（停止・設定系マスタ・編集セッションは断る）
 4. 頼まれた書込は**頼んだ端末の**利用者・端末名・モードで扱う（書込役のモードで二重に弾かない）
 5. 頼んだ側の画面は、書いた直後の自分の行を読める・合言葉が古ければ読み直す・頼まれた物を頼み返さない
 6. 届かなければ自分で書く。そのあいだは次の書込を待たせない
 7. 応答しない書込役だけ引き取れる。誰から引き取ったかが残る（延ばしても消えない）
 8. 終わるときは目印と編集セッションを手放す（次の PC が期限を待たない）
"""
import json
import pathlib
import shutil
import socket
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT), str(ROOT / 'tests' / 'lib')]
from own_app import App  # noqa: E402 パスを通してから読む

R = []
EQ = '書込役テスト設備'
P = '/api/schedule/plan/'


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS: ' if ok else 'FAIL: ') + name + ((' -- ' + str(detail)[:400]) if detail else ''))


def free_port():
    with socket.socket() as s:
        s.bind(('127.0.0.1', 0))
        return s.getsockname()[1]


def until(f, sec=15):
    """`f()` が真になるまで待つ（ならなければ最後の値）。"""
    end = time.monotonic() + sec
    while True:
        v = f()
        if v or time.monotonic() > end:
            return v
        time.sleep(0.1)  # 待ち: 別プロセスの周回が回るまで（上限は sec）


def owner(app):
    return app.call('/api/schedule/owner-status')[1]


def knock(path, body=None, token=None):
    """LAN の受け口へ直に話す。"""
    req = urllib.request.Request(f'http://127.0.0.1:{port}{path}', headers={'X-Wavelog-Owner-Token': token or ''},
                                 data=None if body is None else json.dumps(body).encode())
    try:
        with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(req, timeout=20) as r:
            return r.status, json.loads(r.read())
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read())
    except OSError as e:
        return 0, {'error': str(e)}


def ask(door, body, mode='schedule', pc='RELAY-PC', token=None):
    """ほかの端末になりすまして、受け口へ書込を頼む。"""
    return knock('/owner/relay', {'path': door, 'body': body, 'login': 'relay_login', 'pc': pc, 'mode': mode}, token or marker()['token'])


def marker():
    return json.loads(mark.read_text(encoding='utf-8'))


def put(**change):
    """目印を書き換える（別の PC が書いた形）。"""
    mark.write_text(json.dumps({**{'id': 'ghost', 'app_id': 'wavelog', 'token': 't', 'pc': 'GHOST-PC', 'login': 'ghost', 'beat': time.time(),
                                   'since': time.time(), 'urls': [], 'port': 1}, **change}), encoding='utf-8')


def rows(app):
    code, j = app.call('/api/schedule/plan?equipment=' + urllib.parse.quote(EQ))
    return j.get('entries') or [] if code == 200 else []


def titles(app):
    return [e.get('title') for e in rows(app)]


def note(title, **more):
    return {'equipment': EQ, 'kind': 'コメント', 'title': title, **more}


def seen_by(app, pc):
    """`app` が、書込役は `pc` だと思っている。"""
    return until(lambda: owner(app).get('ownerPc') == pc)


tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl-scowner-'))
share = tmp / 'share'
mark = share / 'schedule.owner.json'
port = free_port()
conf = {'schedule_share_path': share / 'schedule.sqlite3', 'schedule_owner_port': port, 'schedule_owner_ttl_sec': 30,
        'schedule_watch_pause_sec': 0, 'schedule_lock_verify_delay_ms': 0}
apps = []
try:
    share.mkdir()
    # ---- 1) 2) ----
    a = App(tmp / 'a', {**conf, 'pc_name': 'PC-A'})
    apps.append(a)
    a.mode('edit')  # 書込役はたいてい編集モードの端末
    st = until(lambda: (lambda s: s if s.get('isOwner') else None)(owner(a))) or owner(a)
    rec('設定が無ければ入（最初の1台が書込役になる）', st['enabled'] is True and st['isOwner'] is True and st['ownerPc'] == 'PC-A', st)
    m = marker()
    rec('目印に合言葉と受け口が載る', bool(m['token']) and any(u.endswith(f':{port}') for u in m['urls']) and m['app_id'] == 'wavelog', {**m, 'token': '…'})
    b = App(tmp / 'b', {**conf, 'pc_name': 'PC-B'})
    apps.append(b)
    b.mode('schedule')
    rec('2台目は名乗り出ず、誰が書込役かを知る', seen_by(b, 'PC-A') and owner(b)['isOwner'] is False and marker()['id'] == m['id'], owner(b))

    # ---- 3) ----
    code, j = until(lambda: (lambda r: r if r[0] else None)(knock('/owner/ping'))) or (0, {})
    rec('生存確認に答える（名前だけ）', code == 200 and j['app_id'] == 'wavelog' and j['pc'] == 'PC-A' and 'token' not in j, j)
    code, j = ask(P + 'add', note('x'), token='wrong')
    rec('合言葉が違えば断る（通信エラーではなく403で答える）', code == 403 and j['error'] == '合言葉が違います', (code, j))
    bad = ['/api/shutdown', '/api/schedule/calendar', '/api/schedule/session/acquire', '/api/access-mode', '/api/schedule/run-mode', '/api/schedule/owner-take']
    got = [ask(x, {})[0] for x in bad]
    rec('決められた道以外は断る（停止・設定系マスタ・編集セッション）', got == [403] * len(bad), list(zip(bad, got)))
    got = {x: ask(P + x, {}) for x in ('add', 'update', 'delete', 'reorder', 'batch', 'start', 'progress')}
    rec('予定を書く7本は受ける（中身が無ければ、その口の言葉で断る）', all(c == 400 and '受け付けません' not in j['error'] for c, j in got.values()), got)

    # ---- 4) ----
    code, j = ask(P + 'add', note('頼まれた', user_id='owner_test_uid'))
    rec('頼まれた書込は書込役のモード（編集）で弾かれない', code == 200 and j['id'] and j['revision'], (code, j))
    e = next((x for x in rows(a) if x['title'] == '頼まれた'), {})
    rec('頼んだ端末の利用者と端末名が残る', (e.get('createdBy'), e.get('createdPc')) == ('owner_test_uid', 'RELAY-PC'), {k: v for k, v in e.items() if 'reated' in k})
    code, j = ask(P + 'add', note('名乗り'))
    e = next((x for x in rows(a) if x['title'] == '名乗り'), {})
    rec('本文に無ければ、頼んだ端末のログインIDを残す（書込役の人にしない）', e.get('createdBy') == 'relay_login', e.get('createdBy'))
    code, j = ask(P + 'update', {'id': e.get('id'), 'title': '直した'}, mode='schedule')
    rec('直すのも頼んだ端末のモードで決まる（スケジュールモードなら名称を直せる）', code == 200 and '直した' in titles(a), (code, j))
    code, j = ask(P + 'update', {'id': e.get('id'), 'title': 'だめ'}, mode='edit')
    rec('編集モードの端末から頼まれたら、実際の時刻だけ', code == 403 and '実際の時刻だけ' in j['error'], (code, j))
    sess = share / 'schedule.sessions.json'
    sess.write_text(json.dumps({EQ: {'login': '別の人', 'pc': 'OTHER-PC', 'token': 't', 'expires_at': '2099-01-01T00:00:00'}}), encoding='utf-8')
    code, j = ask(P + 'add', note('編集中でも'))
    rec('既定では他の人が編集中でも書ける（§9.291 ③）', code == 200, (code, j))
    a.conf(schedule_session_block='on')
    code, j = ask(P + 'add', note('止まる'))
    rec('止める設定なら、頼んだ端末として見て断る', code == 423 and j['sessionLockedBy']['pcName'] == 'OTHER-PC' and j['retryAfterSec'] == 5, (code, j))
    code, j = ask(P + 'batch', {'ops': [dict(note('1件目'), op='add'), dict(note('2件目'), op='add')]})
    rec('まとめ書込でも、編集中なら全部止める', code == 423 and '1件目' not in titles(a), (code, j))
    a.conf(schedule_session_block=None)
    sess.unlink()

    # ---- 5) 画面からの道（B が書く → A へ頼む） ----
    n = owner(b)['relays']
    code, j = b.call(P + 'add', note('Bから'))
    rec('2台目の書込は書込役へ頼まれる', code == 200 and j.get('relayedTo') == 'PC-A' and 'relayFallback' not in j and owner(b)['relays'] == n + 1, (code, j))
    rec('頼んだ直後に読んでも、自分の行が見える', 'Bから' in titles(b) and next(x for x in rows(b) if x['title'] == 'Bから')['createdPc'] == 'PC-B', titles(b))
    code, k = b.call(P + 'batch', {'ops': [{'op': 'delete', 'id': j['id']}, {'op': 'delete', 'id': 999999}, dict(note('まとめ'), op='add')]})
    rec('まとめ書込も頼める（1件の失敗はその1件に留まる）', code == 200 and [x['ok'] for x in k['results']] == [True, False, True] and 'まとめ' in titles(b)
        and 'Bから' not in titles(b), (code, k))
    code, j = b.call(P + 'delete', {'id': 999999})
    rec('書込役の断りは、同じ言葉と状態で返る', code == 400 and j['error'] == '指定の予定が見つかりません。' and j['relayedTo'] == 'PC-A', (code, j))
    keep = marker()
    put(**{**keep, 'token': 'もう古い合言葉'})  # B に古い目印を読ませてから、本物へ戻す（書込役が入れ替わった直後の形）
    b.call('/api/schedule/owner-probe', {})
    mark.write_text(json.dumps(keep), encoding='utf-8')
    code, j = b.call(P + 'add', note('古い合言葉'))
    rec('手元の合言葉が古いだけなら、読み直して頼み直す', code == 200 and j.get('relayedTo') == 'PC-A', (code, j))
    put(**{**keep, 'token': '違う合言葉', 'beat': time.time()})
    b.call('/api/schedule/owner-probe', {})
    code, j = b.call(P + 'add', note('自分で書く'))
    rec('読み直しても合わなければ、断り文句でなく自分で書く', code == 200 and j.get('relayFallback') is True and '合言葉' in j['relayNote'], (code, j))
    mark.write_text(json.dumps(keep), encoding='utf-8')
    b.call('/api/schedule/owner-probe', {})

    # ---- 切り分け（応答する相手） ----
    code, j = a.call('/api/schedule/owner-probe', {})
    rec('自分が書込役なら「引き取る必要はありません」', j['probe']['state'] == 'self' and j['probe']['canTake'] is False, j)
    code, j = b.call('/api/schedule/owner-probe', {})
    rec('応答する書込役は「引き取れません」', j['probe']['state'] == 'ok' and j['probe']['canTake'] is False and j['probe']['ownerPc'] == 'PC-A', j)
    code, j = b.call('/api/schedule/owner-take', {})
    rec('応答する書込役からは引き取らない（口も断る）', code == 409 and j['error'] == '書込役は動いています' and marker()['id'] == keep['id'], (code, j))
    b.mode('view')
    rec('閲覧モードでも確かめるのは通り、引き取るのは断る', b.call('/api/schedule/owner-probe', {})[0] == 200 and b.call('/api/schedule/owner-take', {})[0] == 403)
    b.mode('schedule')

    # ---- 8) 終わるとき ----
    a.call('/api/schedule/session/acquire', {'equipment': '片付け設備'})
    held = json.loads(sess.read_text(encoding='utf-8'))
    sess.write_text(json.dumps({**held, '人の設備': {'login': '別の人', 'pc': 'OTHER-PC', 'token': 't', 'expires_at': '2099-01-01T00:00:00'}}), encoding='utf-8')
    code, j = a.call('/__core/schedule/leave', {})
    rec('終わるときは書込役をやめ、目印を消す', code == 200 and j['owner'] is True and not mark.exists(), (code, j))
    rec('編集セッションも手放し、人の分は残る', j.get('sessions') == ['片付け設備'] and list(json.loads(sess.read_text(encoding='utf-8'))) == ['人の設備'], j)
    rec('受け口も閉じる', knock('/owner/ping')[0] == 0)
    a.close()  # 期限まで待たずに、次の PC が引き継げる
    code, j = b.call('/api/schedule/owner-probe', {})
    rec('書込役が居なければ引き取らせない（巡回で決まる）', j['probe']['state'] == 'none' and j['probe']['canTake'] is False and '巡回' in j['probe']['note'], j)

    # ---- 6) 7) 応答しない書込役 ----
    dead = f'http://127.0.0.1:{free_port()}'
    put(urls=[dead])
    code, j = b.call('/api/schedule/owner-probe', {})
    p = j['probe']
    rec('「PCは動いているがアプリが落ちた」を言い分け、引き取れると言う', p['state'] == 'refused' and p['canTake'] is True and 'アプリ' in p['note'], p)
    code, j = b.call(P + 'add', note('届かない'))
    rec('届かなければ自分で書き、そのことを言う', code == 200 and j.get('relayFallback') is True and dead in j['relayNote'] and '届かない' in titles(b), (code, j))
    st = owner(b)
    rec('休んでいることを画面へ出せる（理由つき）', 0 < st['relayDownSec'] <= 30 and dead in st['relayDownWhy'], {k: st[k] for k in ('relayDownSec', 'relayDownWhy')})
    fails, t0 = st['relayFail'], time.monotonic()
    code, j = b.call(P + 'add', note('休み中'))
    rec('休んでいるあいだは頼みに行かず、すぐ自分で書く', code == 200 and 'relayFallback' not in j and owner(b)['relayFail'] == fails, f'{time.monotonic() - t0:.2f}秒 {j}')
    put(urls=['http://wl-no-such-host.invalid:5030'])
    p = b.call('/api/schedule/owner-probe', {})[1]['probe']
    rec('名前が引けないことを言い分ける', p['state'] == 'unknown-host' and p['canTake'] is True, p)
    put()
    p = b.call('/api/schedule/owner-probe', {})[1]['probe']
    rec('受け口の書いていない目印も言い分ける', p['state'] == 'no-url' and p['canTake'] is True, p)
    with socket.socket() as mute:  # 繋がるのに黙っている相手
        mute.bind(('127.0.0.1', 0))
        mute.listen()
        put(urls=[f'http://127.0.0.1:{mute.getsockname()[1]}'])
        p = b.call('/api/schedule/owner-probe', {})[1]['probe']
    rec('返事が無いときは、見分けられないと書く', p['state'] == 'timeout' and '見分けられません' in p['note'], p)
    put(urls=[dead])
    code, j = b.call('/api/schedule/owner-take', {})
    m = marker()
    rec('応答しない書込役は引き取れる', code == 200 and j['isOwner'] is True and m['pc'] == 'PC-B' and owner(b)['relayDownSec'] == 0, (code, j))
    rec('誰から引き取ったかを目印に残す', m['taken_from']['pc'] == 'GHOST-PC' and m['taken_from']['by_pc'] == 'PC-B' and m['taken_from']['state'] == 'refused', m.get('taken_from'))
    rec('引き取ったらすぐ受け口を開く', until(lambda: knock('/owner/ping')[0] == 200, 5) and knock('/owner/ping')[1]['pc'] == 'PC-B')
    code, j = b.call(P + 'add', note('自分が書込役'))
    rec('自分が書込役なら頼まずに書く', code == 200 and not {'relayedTo', 'relayFallback'} & set(j), (code, j))
    rec('延ばしても、誰から引き取ったかは消えない', until(lambda: marker()['beat'] > m['beat'], 14) and marker()['taken_from'] == m['taken_from'] and marker()['since'] == m['since'])

    # ---- 繋いで黙る相手 ----
    with socket.create_connection(('127.0.0.1', port)) as s:
        s.settimeout(14)
        t0 = time.monotonic()
        try:
            got = s.recv(16)
        except OSError as e:
            got = e
        took = time.monotonic() - t0
    rec('繋いで黙る相手は時間切れで閉じる（頼む側の待ち12秒より短い）', took < 12, f'{took:.1f}秒 {got!r}')

    # ---- 1) 切る道 ----
    c = App(tmp / 'c', {**conf, 'pc_name': 'PC-C', 'schedule_owner_enabled': 'off'})
    apps.append(c)
    c.mode('schedule')
    code, j = c.call(P + 'add', note('切った端末'))
    st = owner(c)
    rec('切った端末は頼まずに自分で書き、名前も引きに行かない', code == 200 and not {'relayedTo', 'relayFallback'} & set(j) and st['enabled'] is False
        and st['isOwner'] is False and st['myUrls'] == [], (code, j, st))
    p = c.call('/api/schedule/owner-probe', {})[1]['probe']
    rec('切っているときは、使わない設定だと言う', p['state'] == 'none' and p['label'] == '書込役を使わない設定です', p)
finally:
    for x in apps:
        x.close()
    shutil.rmtree(tmp, ignore_errors=True)

print(f'\n{sum(R)}/{len(R)} PASS')
sys.exit(0 if all(R) else 1)
