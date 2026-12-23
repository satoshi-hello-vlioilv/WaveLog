"""test_scwriteback.py: 入れた位置が共有で書き戻されない・狙った位置からずれない（§9.638）

============================================================
利用者の報告
------------------------------------------------------------
「スケジュールにロットや設備停止など登録する際に位置が狙い通りに入らずズレたり一番下に入る」
「D&Dで入れるので、一回入った位置が共有で書き戻しされる原因を疑ってほしいです」

物差し（**直す前にも同じ物差しで測った**・前の値は §9.638 の決定記録）:
 W1. 共有ファイルが一時的に読めないとき、書込は古い手元の写しへ書いて共有へ戻すか（＝書き戻し）
 W12. 共有のファイルが0バイトのとき、空の予定で手元の写し・共有を上書きしないか（§9.791。前は上書きした）
 W2. 反映の直前に共有の版の番号が読めないとき、書込は確かめないまま共有へ戻すか（Rust の単体試験 `schedule_cycle` が見る）
 W3. 状態欄が空の予定の行（前の版の行）を狙うと、その前に入るか（前は一番下）
 W4. 狙った行が書く前に始まっていたら、その次の予定の前に入るか（前は一番下）
 W5. 狙った行が書く前に完了していても同じ（次の予定の前）。次の予定が無ければ一番下
 W10. 済んだ行が並びの途中にあるとき「この行の前へ」入れても、表示順が重ならない（§9.643。前は済んだ行と同じ番号になった）
 W11. 同じとき「先頭へ」入れても、表示順が重ならない・ほかの行の前後が変わらない（§9.643）
 W9. 共有は読めるのに、手元の写しを置き換えられない（Windows で読んでいる最中・WinError 5）とき、
     書込は通り（共有へ届く）、読みも新しい中身を返すか（§9.639。前は「保存できませんでした」が続いた）

**材料は自分で作る**。W1・W9・W12 は本物のアプリを2台立てて同じ共有を指させ、画面の口だけで書く（`tests/lib/own_app.py`）。
============================================================
"""
import pathlib
import shutil
import sys
import tempfile
import urllib.parse

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT), str(ROOT / 'tests' / 'lib')]

import os as _os; _os.environ.setdefault('WAVELOG_CORE_URL','http://127.0.0.1:5029')   # 共有の予定の取り直しは Rust の口（網が立てる入口・§9.726）
from own_app import App  # noqa: E402 パスを通してから読む
from backend.repositories import schedule_repo as sr  # noqa: E402 パスを通してから読む
from backend.sqlite_io import connect  # noqa: E402 パスを通してから読む

R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


EQ = '書き戻し試験設備'
tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl_writeback_'))
shared = tmp / 'share' / 'schedule.sqlite3'
SYNCING = b'not a database: this file is being synced ...................................'
apps = []


def terminal(pc):
    """同じ共有を指す1台（書込役は立てず、どちらも自分で書く。見張りは休ませず、読むたびに確かめる）。"""
    app = App(tmp / pc, {'schedule_share_path': shared, 'pc_name': pc, 'schedule_owner_enabled': 'off', 'schedule_watch_enabled': 'off',
                         'schedule_lock_verify_delay_ms': 0})
    apps.append(app)
    app.mode('schedule')
    return app


def write(app, title):
    """画面の口で1行足す → (状態コード, 答え)。"""
    return app.call('/api/schedule/plan/add', {'equipment': EQ, 'kind': 'コメント', 'title': title, 'position': 'end'})


def seen(app):
    """画面の口で読む → (名前の並び, 写しが古いと言っているか)。"""
    j = app.call('/api/schedule/plan?equipment=' + urllib.parse.quote(EQ))[1]
    return [e['title'] for e in j.get('entries') or []], any('ローカルキャッシュ' in w for w in j.get('warnings') or [])


def lined(c):
    """設備の有効な行を並びの順で → [(名前, 表示順)]。"""
    return c.cursor().execute('SELECT [予定名称],[表示順] FROM [作業予定] WHERE [設備名]=? AND ([有効] IS NULL OR [有効]<>0) '
                              'ORDER BY [表示順],[予定ID]', [EQ]).fetchall()


def in_share():
    c = connect(shared, True)
    try:
        return [n for n, _ in lined(c)]
    finally:
        c.close()


def add(c, title, position='end'):
    return sr.plan_add(c, EQ, 'コメント', 'test', position=position, title=title)


try:
    shared.parent.mkdir()
    a, b = terminal('PC-A'), terminal('PC-B')
    for n in 'ABC':
        write(a, n)
    rec('材料: 予定が3行', seen(a)[0] == list('ABC') and in_share() == list('ABC'), in_share())

    # ---- W1: 別の PC が D を足した後、こちらの手元の写しは古いまま・共有が一時的に読めない ----
    write(b, 'D')
    good = shared.read_bytes()
    shared.write_bytes(SYNCING)   # Box の同期中に中身が壊れて見える
    code, j = write(a, 'E')
    kept = shared.read_bytes() == SYNCING
    shared.write_bytes(good)
    rec('W1 共有が読めないときは書かない（古い写しで別の PC の D を消さない）', code == 503 and j.get('error') and kept
        and in_share() == list('ABCD'), (code, j, in_share()))

    # ---- W12: 共有のファイルが0バイト（同期・書き換えの途中）。SQLite には「空の正しい DB」に見える（§9.791） ----
    shared.write_bytes(b'')
    code, j = write(a, 'Z')
    size, (names, old) = shared.stat().st_size, seen(a)
    shared.write_bytes(good)
    rec('W12 共有が0バイトのときは書かない（空の予定で共有を上書きしない）', code == 503 and size == 0, (code, j, size))
    rec('W12 読みは前の写しのまま（予定が消えて見えない・古いと言う）', len(names) >= 3 and old, (names, old))

    # ---- W9: 手元の写しが古いまま残っていても、書込は共有から取り直して通る（§9.639） ----
    # Windows で手元の写しを置き換えられないときの写し込みは Rust の試験（schedule_fetch の settle）が見る。
    write(b, 'G')
    code, j = write(a, 'H')
    rec('W9 手元の写しが古くても書込は通る（別の PC の D・G も残る）', code == 200 and in_share() == list('ABCDGH'), (code, j, in_share()))
    rec('W9 読みも新しい中身を返す（古い写しと言わない）', seen(b) == (list('ABCDGH'), False), seen(b))

    # ---- W3〜W5: 狙った行の前へ（サーバーの位置の決め方） ----
    work = tmp / 'pos.sqlite3'
    c = connect(work, False)
    sr.ensure_plan_table(c)
    sr.ensure_plan_table(c)
    pid = {n: add(c, n) for n in 'PQRST'}
    c.commit()

    def seq():
        return [n for n, _ in lined(c)]

    # W3: 状態欄が空（前の版の行）。画面と並べ替えは「予定」と読む行
    c.execute('UPDATE [作業予定] SET [状態]=NULL WHERE [予定ID]=?', [pid['R']])
    add(c, 'w3', position=f"before:{pid['R']}")
    s3 = seq()
    rec('W3 状態欄が空の予定の行を狙うと、その行の前に入る', s3.index('w3') == s3.index('R') - 1, s3)

    # W4: 狙った行が書く前に始まった
    c.execute("UPDATE [作業予定] SET [状態]='着手' WHERE [予定ID]=?", [pid['S']])
    add(c, 'w4', position=f"before:{pid['S']}")
    s4 = seq()
    rec('W4 狙った行が始まっていたら、その次の予定の前に入る（一番下へ落とさない）',
        s4.index('w4') == s4.index('T') - 1, s4)

    # W5: 狙った行が完了・次の予定が無い
    c.execute("UPDATE [作業予定] SET [状態]='完了' WHERE [予定ID]=?", [pid['T']])
    add(c, 'w5', position=f"before:{pid['T']}")
    s5 = seq()
    rec('W5 狙った行の後ろに予定が無ければ一番下', s5[-1] == 'w5', s5)
    c.close()

    # ---- W10・W11: 済んだ行が並びの途中にあるときに入れても、表示順が重ならない・前後が崩れない（§9.643） ----
    # 次の1本は現場が選ぶ（§9.339）ので、並びの途中のロットが先に済む。前は「この行の前へ」で予定の行だけを +1 しており、
    # 済んだ行と同じ番号になって（同じ番号は ID 順）サーバーの並びで済んだ行が予定の行の前へ割り込んだ。
    c = connect(tmp / 'dup.sqlite3', False)
    sr.ensure_plan_table(c)
    sr.ensure_plan_table(c)
    did = {n: add(c, n) for n in 'ABCD'}
    c.execute("UPDATE [作業予定] SET [状態]='完了' WHERE [予定ID]=?", [did['C']])   # 3本目が先に済んだ
    c.commit()

    def dup_state():
        rows = lined(c)
        nums = [r[1] for r in rows]
        return [r[0] for r in rows], len(nums) - len(set(nums))
    add(c, 'x', position=f"before:{did['A']}")
    s10, d10 = dup_state()
    rec('W10 「この行の前へ」: 表示順の重なり 0・組んだ前後（x A B C D）のまま', d10 == 0 and s10 == list('xABCD'), (s10, d10))
    add(c, 'y', position='start')
    s11, d11 = dup_state()
    rec('W11 「先頭へ」: 表示順の重なり 0・ほかの行の前後は変わらない', d11 == 0 and [n for n in s11 if n != 'y'] == list('xABCD'),
        (s11, d11))
    c.close()

    # ---- W6: 予定の先頭の前へ入れた設備停止は、表示順の後ろで作業が始まっていても完了にしない（§9.638・§9.643） ----
    # 見分けるのは登録日時ではなく並び: 終わったと読むのは**すぐ後ろの作業ロットが始まった**停止だけ（§9.643）。
    from datetime import datetime, timedelta
    from core_ask import ask
    now = datetime.now()
    started = (now - timedelta(hours=1)).isoformat(timespec='seconds')

    def passed(rows):
        """終わったと読む設備停止を決めたあとの行（製品の Rust・`schedule_settle.rs`）。"""
        return ask('schedule_settle', 'settle_passed_stops', rows, now.isoformat(timespec='seconds'), {})

    def ents(stop_made, lot_made=None):
        """表示順: 停止S・予定のロットP・作業中のロットR（画面では R が上・S は予定の先頭の前）＋ R のすぐ前の停止T。"""
        return [{'id': 1, 'kind': '設備停止', 'state': '予定', 'createdAt': stop_made},
                {'id': 2, 'kind': '作業', 'state': '予定', 'lotNo': 'P'},
                {'id': 3, 'kind': '設備停止', 'state': '予定', 'createdAt': stop_made},
                {'id': 4, 'kind': '作業', 'state': '着手', 'lotNo': 'R', 'createdAt': lot_made or '',
                 'actual': {'startAt': started}}]
    late = passed(ents(now.isoformat(timespec='seconds')))
    early = passed(ents((now - timedelta(hours=2)).isoformat(timespec='seconds')))
    rec('W6 予定のロットの前の停止は、後ろで別のロットが始まっていても予定のまま（入れた時刻によらない）',
        late[0]['state'] == '予定' and early[0]['state'] == '予定', [late[0]['state'], early[0]['state']])
    # W8: すぐ後ろのロットが始まった停止は完了（時刻の登録を促す・§9.514）。実績が後から届いた（停止を入れた時刻より前に
    # 始まっていた）ロットでも、作業の行が後から入って開始をさかのぼって登録したときでも同じ。
    retro = passed(ents((now - timedelta(minutes=5)).isoformat(timespec='seconds'), now.isoformat(timespec='seconds')))
    rec('W8 すぐ後ろのロットが始まった停止は完了（入れた時刻が開始より後でも・作業の行が後から入っても）',
        late[2]['state'] == '完了' and early[2]['state'] == '完了' and retro[2]['state'] == '完了',
        [late[2]['state'], early[2]['state'], retro[2]['state']])
    rec('W8 終わった停止は、すぐ後ろのロットの始まりを控える（時刻の候補と完了の側の席）',
        late[2].get('passedAt') == started[:16], late[2].get('passedAt'))
    # W7: 完了したロットの上の停止へ時刻を入れる決まり（§9.605）も並びだけで決まる——予定のロットの前の停止には入れず、
    # 完了したロットのすぐ前の停止には（入れた時刻が開始より後でも）入れる。
    done_ents = [{'id': 1, 'kind': '設備停止', 'state': '予定', 'createdAt': now.isoformat(timespec='seconds'), 'order': 1},
                 {'id': 2, 'kind': '作業', 'state': '予定', 'lotNo': 'P', 'order': 2},
                 {'id': 3, 'kind': '設備停止', 'state': '予定', 'createdAt': now.isoformat(timespec='seconds'), 'order': 3},
                 {'id': 4, 'kind': '作業', 'state': '完了', 'lotNo': 'L1', 'order': 4,
                  'actual': {'startAt': started, 'endAt': (now - timedelta(minutes=30)).isoformat(timespec='seconds')}}]
    done_ents = ask('schedule_settle', 'settle_stop_times', passed(done_ents), None, {})
    rec('W7 予定のロットの前の停止は、完了で自動の時刻を入れない（共有へ書き戻さない）',
        done_ents[0]['state'] == '予定' and 'stopTimesToSave' not in done_ents[0],
        {k: done_ents[0].get(k) for k in ('state', 'doneReason')})
finally:
    for app in apps:
        app.close()
    shutil.rmtree(tmp, ignore_errors=True)

print(f'== {sum(R)}/{len(R)} PASS ==')
sys.exit(0 if all(R) else 1)
