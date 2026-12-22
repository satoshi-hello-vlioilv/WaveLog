#!/usr/bin/env python3
"""test_scsession.py: 作業スケジュールの編集権（編集セッション）§9.11 / §9.211 ② / §9.791

**設備ごとに編集できるのは1人**という約束を固定する。ここが崩れると2台が同時に同じ設備を並べ替え、あとから来た書込が
黙って前の並びを踏む（データ本体は書込の錠が守るが、利用者から見た結果は「並べ替えたのに戻る」になる）。

**2台ぶんのアプリ**（本物の入口）に同じ共有のフォルダを指させ、画面が使う口で取り合わせる。固定すること:
 1. 誰も持っていなければ取れる／自分の分は延長できる
 2. **他端末が持っていれば取れない**（423・誰が持っているか・何秒後にもう一度か）
 3. 期限が切れたら別の端末が取れる
 4. 返せば空く（返せるのは自分の分だけ・置き場や設備が無くても断らない）
 5. 予定を書く口の入口（`require_session`）は、**他端末が持っているときだけ**弾く
 6. **在席一覧**は生きているセッションだけを返し、`mine`を正しく答える
 7. **強制的に奪える**。奪われた側は延長できなくなる（次の延長で読み取り専用へ落ちる）
 8. 許すのは予定を触れるモードだけ（返すのはどのモードからでも）・止めるか（`blocking`）は設定をその場で読む
"""
import json
import os
import pathlib
import shutil
import sys
import tempfile
import urllib.parse

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT), str(ROOT / 'tests' / 'lib')]
os.environ.setdefault('WAVELOG_CORE_URL', 'http://127.0.0.1:5029')  # 予定を書く口の入口の確かめは Rust の口を呼ぶ
from own_app import App  # noqa: E402 パスを通してから読む
from backend import schedule_sync as ss  # noqa: E402 パスを通してから読む

R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS: ' if ok else 'FAIL: ') + name + ((' -- ' + str(detail)) if detail else ''))


EQ = '編集権テスト設備'
tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl-scsession-'))
share = tmp / 'share'
file = share / 'schedule.sessions.json'
apps = []


def ask(app, op, eq=EQ):
    return app.call(f'/api/schedule/session/{op}', {'equipment': eq})


def status(app):
    return app.call('/api/schedule/session-status?' + urllib.parse.urlencode({'equipment': EQ}))[1]


def sessions(app):
    return app.call('/api/schedule/sessions')[1]


def may_write(who):
    """予定を書く口の入口の確かめ（Python 側）が通るか。"""
    try:
        ss.require_session(EQ, *who)
        return True
    except ss.SessionHeldError as e:
        return str(e)


try:
    share.mkdir()
    a, b = (App(tmp / n, {'schedule_share_path': share, 'pc_name': n}) for n in ('PC-A', 'PC-B'))
    apps += [a, b]
    for x in apps:
        x.mode('schedule')
    me = sessions(a)['me']
    A, B = (me['loginId'], 'PC-A'), (me['loginId'], 'PC-B')
    ss.SCHEDULE_SHARE_PATH = share / 'schedule.sqlite3'

    # ---- 1) 取れる／延長できる ----
    rec('誰も持っていなければ「空き」', status(a) == {'ok': True, 'configured': True, 'held': False}, status(a))
    rec('誰も持っていなければ書ける', may_write(A) is True)
    code, got = ask(a, 'acquire')
    rec('誰も持っていなければ取れる', code == 200 and got['equipment'] == EQ and got['blocking'] is False and status(a)['mine'] is True, got)
    code, again = ask(a, 'heartbeat')
    rec('自分の分は延長できる（期限が延びる）', code == 200 and again['expiresAt'] > got['expiresAt'], (got['expiresAt'], again))

    # ---- 2) 他端末は取れない ----
    code, no = ask(b, 'acquire')
    rec('他端末が持っていれば取れず、誰が持っているかを言う',
        code == 423 and no['sessionLockedBy'] == {'loginId': A[0], 'pcName': 'PC-A'} and no['retryAfterSec'] == 5 and no['blocking'] is False
        and no['error'] == f'{EQ}は{A[0]}@PC-Aが編集中です。', (code, no))
    rec('他端末から見ると「自分のものではない」', status(b)['held'] is True and status(b)['mine'] is False, status(b))

    # ---- 5) 予定を書く口の入口 ----
    rec('自分が持っていれば書ける', may_write(A) is True)
    rec('他端末が持っていれば書けず、同じ言い方で断る', may_write(B) == no['error'], may_write(B))

    # ---- 6) 在席一覧 ----
    ask(b, 'acquire', 'あ設備')
    sa, sb = sessions(a), sessions(b)
    rec('在席一覧は全部の設備を名前の順に', [x['equipment'] for x in sa['sessions']] == ['あ設備', EQ], sa['sessions'])
    rec('在席一覧の「自分のもの」は見る端末で変わる', [x['mine'] for x in sa['sessions']] == [False, True] and [x['mine'] for x in sb['sessions']] == [True, False])
    rec('在席一覧は自分が誰か・持ち時間も返す', (sa['me']['pcName'], sb['me']['pcName'], sa['ttlSec']) == ('PC-A', 'PC-B', 90), sa['me'])
    ask(b, 'release', 'あ設備')

    # ---- 7) 強制的に奪う ----
    code, took = ask(b, 'take-over')
    rec('編集権を奪え、誰から奪ったかを答える', code == 200 and took['takenFrom'] == {'login': A[0], 'pc': 'PC-A'}, took)
    rec('奪ったあとは奪った側が持ち主・在席一覧にも跡が残る', status(b)['mine'] is True and sessions(a)['sessions'][0]['takenFrom'] == took['takenFrom'])
    rec('奪われた側は延長できない（気づかないまま書き続けない）', ask(a, 'heartbeat')[0] == 423)
    rec('奪われた側の書込は弾かれ、奪った側は書ける', may_write(A) is not True and may_write(B) is True)

    # ---- 4) 返す ----
    rec('他端末の分は返せない', ask(a, 'release') == (200, {'ok': True}) and status(b)['held'] is True)
    b.mode('view')
    rec('閲覧モードでは取れない・奪えない', ask(b, 'acquire')[0] == 403 and ask(b, 'take-over')[0] == 403)
    rec('返すのは閲覧モードからでも通り、返せば空く', ask(b, 'release') == (200, {'ok': True}) and status(a)['held'] is False)
    b.mode('edit')
    rec('編集モード（現場段取り）でも取れる', ask(b, 'acquire')[0] == 200)

    # ---- 3) 期限切れ ----
    held = json.loads(file.read_text(encoding='utf-8'))
    held[EQ]['expires_at'] = '2020-01-01T00:00:00'
    file.write_text(json.dumps(held), encoding='utf-8')
    rec('期限が切れたら在席から消え、書ける', sessions(a)['sessions'] == [] and may_write(A) is True)
    rec('期限切れなら別の端末が取れる', ask(a, 'acquire')[0] == 200)

    # ---- 終わるときの片付け ----
    rec('終わるときは自分の分だけ全部返す', ss.release_my_sessions(*B) == [] and ss.release_my_sessions(*A) == [EQ] and status(a)['held'] is False)

    # ---- 8) 止めるかは設定をその場で読む ----
    a.conf(schedule_session_block='on')
    rec('止める設定にしたら次の問い合わせから「止める」と答える', sessions(a)['blocking'] is True and ask(a, 'acquire')[1]['blocking'] is True and ask(b, 'acquire')[1]['blocking'] is False)

    # ---- 断りの言い方 ----
    rec('設備を言わない問い合わせは断る', a.call('/api/schedule/session-status?equipment=%20')[0] == 400 and ask(a, 'acquire', ' ')[0] == 400)
    rec('設備を言わずに返しても断らない', ask(a, 'release', '') == (200, {'ok': True}))
    c = App(tmp / 'alone')
    apps.append(c)
    c.mode('schedule')
    code, j = ask(c, 'acquire')
    rec('置き場が未設定なら取れず、理由を言う', code == 400 and 'schedule_share_path' in j['error'], (code, j))
    rec('置き場が未設定なら、返す・在席は空で通る', ask(c, 'release') == (200, {'ok': True}) and sessions(c)['sessions'] == [] and status(c) == {'ok': True, 'configured': False})
finally:
    for x in apps:
        x.close()
    shutil.rmtree(tmp, ignore_errors=True)

print(f'\n{sum(R)}/{len(R)} PASS')
sys.exit(0 if all(R) else 1)
