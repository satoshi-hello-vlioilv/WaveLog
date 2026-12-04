#!/usr/bin/env python3
"""test_dbmirror.py: 共有DBを手元へ写してから読む（§9.89）。

============================================================
なぜ要るか
------------------------------------------------------------
仕掛・品質データの .sqlite3 は**別のPCの別のアプリが更新している**。
更新と読み取りが重なると正しく読めない事象が実機で出た。SQLite自身が
「ネットワークファイルシステム上での使用は避けること」と明言しており、
SMB越しではロックが当てにならない。書き手がファイルごと置き換える運用
なら、そもそもロック以前の問題になる。

そこで読む対象を共有から切り離す。共有のファイルを手元へ写し、
**写しが正しいと確かめてから**切り替え、画面はいつも手元の写しを読む。

ここで固定するのは次の5つ。
 1. 写しが出来ていれば、読む場所は写しになる（共有を掴み続けない）
 2. 書き込み途中の壊れたファイルは**採用しない**（前の写しを使い続ける）
 3. 元が変わっていなければ写し直さない（共有への往復を増やさない）
 4. 元へ到達できなくても、前の写しで読み続けられる
 5. 自分が書くDB（マスタ・共有スケジュール）は**写さない**
============================================================
"""
import json, pathlib, sqlite3, sys, tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

from backend import db_mirror  # noqa: E402
from backend import db_access  # noqa: E402

R = []
def rec(name, ok, detail=''):
    R.append((name, ok, detail))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + detail) if detail else ''))


def make_db(path, rows, table='仕掛'):
    c = sqlite3.connect(path)
    c.execute(f'CREATE TABLE IF NOT EXISTS [{table}] ([ロット番号] TEXT, [値] TEXT)')
    c.execute(f'DELETE FROM [{table}]')
    c.executemany(f'INSERT INTO [{table}] VALUES (?,?)', rows)
    c.commit()
    c.close()


def read_rows(path, table='仕掛'):
    c = sqlite3.connect(f'file:{pathlib.Path(path).as_posix()}?mode=ro', uri=True)
    try:
        return c.execute(f'SELECT * FROM [{table}]').fetchall()
    finally:
        c.close()


tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl_mirror_'))
remote = tmp / 'SHARE.sqlite3'
KEY = 'PROBE_MIRROR'
# 写しの置き場をこの検証専用へ差し替える（本番の db/cache を汚さない）。
_orig_cache = db_mirror.cache_dir
db_mirror.cache_dir = lambda: tmp / 'cache'

try:
    # ---- 1) 写しが出来ると、読む場所が写しになる ----
    make_db(remote, [('L001', 'a'), ('L002', 'b')])
    r = db_mirror.refresh_one(KEY, remote)
    rec('共有から手元へ写せる', r['updated'], r['reason'])
    local = db_mirror.mirror_path(KEY)
    rec('写しは手元の置き場に出来る', local.exists(), str(local))
    rec('写しの中身が元と一致する', read_rows(local) == read_rows(remote),
        f'{read_rows(local)}')
    rec('読む場所は写しを指す', pathlib.Path(db_mirror.read_path(KEY, remote)) == local)
    # 写しは世代名(§9.108)。決まった名前へ上書きしないので、こちらが読んで
    # いる最中でもWindowsで置き換えを拒まれない。
    rec('写しは世代名で置かれる', '.g' in local.name and local.name.endswith('.sqlite3'),
        local.name)

    # ---- 2) 元が変わっていなければ写し直さない ----
    r2 = db_mirror.refresh_one(KEY, remote)
    rec('元が変わっていなければ写し直さない', r2.get('skipped') is True, r2['reason'])

    # ---- 3) 元が変わったら追随する ----
    make_db(remote, [('L001', 'a'), ('L002', 'b'), ('L003', 'c')])
    prev = local
    r3 = db_mirror.refresh_one(KEY, remote)
    rec('元が変わったら写し直す', r3['updated'], r3['reason'])
    local = db_mirror.mirror_path(KEY)
    rec('新しい内容が読める', len(read_rows(local)) == 3, f'{len(read_rows(local))}件')
    # 世代が進む＝**既存のファイルを上書きしていない**。ここが直したかった点。
    rec('写し直すと別の名前になる', local.name != prev.name, f'{prev.name} -> {local.name}')
    rec('前の世代は片付けられる', not prev.exists(), str(prev))

    # ---- 4) 壊れた元は採用しない(前の写しを使い続ける) ----
    # **これが本題**。書き込み途中のファイルを掴んでも、画面へは出さない。
    good = read_rows(local)
    broken = remote.read_bytes()
    # ヘッダーは残しつつ後半を潰す = 「途中まで書かれた」状態の代役
    remote.write_bytes(broken[:len(broken) // 2] + b'\x00' * (len(broken) // 2))
    r4 = db_mirror.refresh_one(KEY, remote)
    rec('壊れた元は採用しない', not r4['updated'], r4['reason'])
    rec('前の写しをそのまま読み続けられる',
        db_mirror.mirror_path(KEY) == local and read_rows(local) == good,
        f'{len(read_rows(local))}件')

    # ---- 5) 元へ到達できなくても前の写しで読み続けられる ----
    missing = tmp / 'NOT_THERE.sqlite3'
    r5 = db_mirror.refresh_one(KEY, missing)
    rec('元へ到達できなければ写しを維持する', not r5['updated'], r5['reason'])
    rec('到達できなくても写しは残る', local.exists() and read_rows(local) == good)

    # ---- 5b) 届かなかった理由を残す（§9.495、利用者の報告「仕掛情報の最新版が取れない」） ----
    # 以前は「到達できない」とだけ言い、**OSの答えも元の名前も**ログ・画面のどちらにも残らなかった
    # （`debug`でしか書いていない）。実機のログから原因を絞れなかったのはこのため。
    rec('届かなかった理由にOSの答えと元の名前が入る（§9.495）',
        ('NOT_THERE' in r5['reason']) and any(w in r5['reason'] for w in ('Errno', 'WinError', 'No such', '見つかりません')),
        r5['reason'])

    # ---- 5c) 一瞬の不在で諦めない（§9.495） ----
    # 元は別のアプリがこまめに書き直す。書き直しの最中は Windows でファイルが一瞬
    # 「無い／拒否」になるので、1回の stat で「届かない」と決めると、押した「再読込」が外れる。
    import threading as _th2, time as _t2, os as _os2
    remote.unlink()   # 手順4で壊した元を作り直す
    make_db(remote, [('L001', 'a'), ('L002', 'b'), ('L004', 'd')])
    # 待って取り直すのは**前は届いていた元**だけ（§9.495の追補）。実機でも一瞬消えるのは、こまめに書き直されて
    # いる＝ふだん届いている元。まず届く形で1回写してから、消す。
    db_mirror.refresh_one(KEY, remote)
    make_db(remote, [('L001', 'a'), ('L002', 'b'), ('L004', 'd'), ('L005', 'e')])
    away = remote.with_suffix('.away')
    _os2.replace(remote, away)
    back = _th2.Timer(0.6, lambda: _os2.replace(away, remote)); back.start()
    t0 = _t2.time()
    r5c = db_mirror.refresh_one(KEY, remote)
    back.join()
    rec('元が一瞬消えても（0.6秒）写せる（§9.495）', r5c['updated'], f"{r5c['reason']}（{_t2.time()-t0:.1f}秒）")
    local = db_mirror.mirror_path(KEY)
    good = read_rows(local)

    # ---- 5d) 届かなかった周回のあとは早めに取り直す（§9.495） ----
    nw = getattr(db_mirror, 'next_wait_sec', None)
    if nw is None:
        rec('届かなかった周回のあとは早めに取り直す（§9.495）', False, 'next_wait_sec が無い（周回は常に interval_sec）')
    else:
        rec('届かなかった周回のあとは早めに取り直す（§9.495）',
            nw([r5]) < db_mirror.interval_sec() and nw([r5c]) == db_mirror.interval_sec(),
            f'届かない→{nw([r5])}秒／写せた→{nw([r5c])}秒（通常 {db_mirror.interval_sec()}秒）')

    # ---- 5e) ずっと無い元で毎回2.5秒待たない・手動では早めない（§9.495の追補） ----
    # 待つのは写しの錠（_refresh_lock）を持ったまま。起動の最初の周回が済むまで一覧は開かない（read_path が待つ）ので、
    # 無い元が1つあるだけで起動のたびに 2.5秒×件数 遅れていた。背景の周回も10秒ごとに4回ずつ見に行き続けていた。
    gone = tmp / 'GONE.sqlite3'
    KEY2 = KEY + '_GONE'
    t0 = _t2.time()
    g1 = db_mirror.refresh_one(KEY2, gone)
    first_sec = _t2.time() - t0
    t0 = _t2.time()
    g2 = db_mirror.refresh_one(KEY2, gone)
    second_sec = _t2.time() - t0
    real_mode = db_mirror.update_mode
    try:
        db_mirror.update_mode = lambda: 'manual'
        manual_wait = db_mirror.next_wait_sec([g1])
    finally:
        db_mirror.update_mode = real_mode
    print('#MEASURE ' + json.dumps({'first_sec': round(first_sec, 2), 'second_sec': round(second_sec, 2),
                                    'wait_after_1st': db_mirror.next_wait_sec([g1]),
                                    'wait_after_2nd': db_mirror.next_wait_sec([g2]),
                                    'manual_wait': manual_wait, 'interval': db_mirror.interval_sec()}))
    # 境目は**待って取り直すときの合計の半分**（§9.551）。欠陥（待って取り直す）なら必ず合計
    # （STAT_RETRY_SEC の和＝2.5秒）以上かかり、待たないなら1回見るだけ。以前は 0.3秒で切っており、
    # `--pure`（並列8本）の重さで1回見るだけでも 0.70秒かかって落ちた（単独では3回とも通る）。
    LIMIT = sum(db_mirror.STAT_RETRY_SEC) / 2
    rec('一度も写せていない元が無いとき、待って取り直さない（起動の最初の周回を遅らせない）（§9.495の追補）',
        first_sec < LIMIT, f'{first_sec:.2f}秒（境目 {LIMIT:.2f}秒）')
    rec('続けて届かない元は待って取り直さない（2回目は1回見るだけ）（§9.495の追補）', second_sec < LIMIT,
        f'{second_sec:.2f}秒（境目 {LIMIT:.2f}秒）')
    rec('早めに取り直すのは届かなくなった最初の1回だけ（2回目からは通常の間隔）（§9.495の追補）',
        db_mirror.next_wait_sec([g1]) < db_mirror.interval_sec() and db_mirror.next_wait_sec([g2]) == db_mirror.interval_sec(),
        f'1回目のあと {db_mirror.next_wait_sec([g1])}秒／2回目のあと {db_mirror.next_wait_sec([g2])}秒')
    rec('手動のときは早めに取り直さない（意図して止めている）（§9.495の追補）',
        manual_wait == db_mirror.interval_sec(), f'{manual_wait}秒（通常 {db_mirror.interval_sec()}秒）')
    rec('続けて届かないあいだも理由は残す（次に何が起きるかも）', 'GONE' in g2['reason'], g2['reason'])

    # ---- 6) 書く対象は写さない ----
    # 写した先へ書くと共有へ反映されない事故になるため、対象は読み取り専用だけ。
    kinds = {k: (db_access.DBS[k] or {}).get('role') for k, _ in db_mirror.targets()}
    rec('写す対象は読み取り専用のデータソースだけ',
        all(v == 'readonly' for v in kinds.values()), f'{kinds}')
    rec('マスタDBは写さない', 'MASTER' not in dict(db_mirror.targets()))

    # ---- 7) 読み込み先を切り替えたら、前の元から作った写しは使わない ----
    # パス設定を変えた直後に前のファイルの写しを読み続けると、**別のデータを
    # 出しているのに気づけない**。**共有も直接は読まない**（§9.582）——背景の係が
    # いない呼び出し（この網）はその場で新しい元を写し、その写しを読む。
    other = tmp / 'OTHER.sqlite3'
    make_db(other, [('X999', 'z')])
    old_copy = db_mirror.mirror_path(KEY)
    got7 = db_mirror.read_path(KEY, other)
    rec('読み込み先を変えたら前の写しも共有も読まない（新しい元を写して読む）（§9.582）',
        got7 is not None and pathlib.Path(got7) not in (old_copy, other) and read_rows(got7) == [('X999', 'z')],
        str(got7))
    db_mirror.refresh_one(KEY, other)
    local = db_mirror.mirror_path(KEY)
    rec('写し直したあとは新しい方の写しを読む',
        pathlib.Path(db_mirror.read_path(KEY, other)) == local
        and read_rows(local) == [('X999', 'z')], f'{read_rows(local)}')

    # ---- 8) 無効にすれば従来どおり元を読む ----
    _orig_enabled = db_mirror.enabled
    db_mirror.enabled = lambda: False
    try:
        rec('写しを無効にすると元を読む',
            pathlib.Path(db_mirror.read_path(KEY, other)) == pathlib.Path(other))
    finally:
        db_mirror.enabled = _orig_enabled

    # ---- 9) 開いている写しがあっても写し直せる(§9.108) ----
    # **ここが実機で毎分失敗していたところ。** Windowsは、開かれている
    # ファイルへの置き換えを ERROR_ACCESS_DENIED(WinError 5) で拒む
    # (SQLiteは FILE_SHARE_DELETE を付けずに開くため)。Linuxのrename(2)は
    # 成功してしまい再現しないので、**その規則をここで真似る**。
    import os as _os
    held = set()
    _real_replace, _real_unlink = _os.replace, _os.unlink

    def _denied():
        e = PermissionError(13, 'アクセスが拒否されました。')
        e.winerror = 5
        return e

    def _windows_like_replace(src, dst):
        if str(dst) in held:
            raise _denied()
        _real_replace(src, dst)

    def _windows_like_unlink(path, **kw):
        # 削除も同じ規則で拒まれる(開いている間は消せない)。Path.unlink()は
        # os.unlink()を呼ぶので、ここを差し替えれば両方に効く。
        if str(path) in held:
            raise _denied()
        _real_unlink(path, **kw)

    _os.replace, _os.unlink = _windows_like_replace, _windows_like_unlink
    try:
        make_db(other, [('X999', 'z'), ('Y888', 'w')])
        cur = db_mirror.mirror_path(KEY)
        held.add(str(cur))              # 今の写しを「開いている」ことにする
        reader = sqlite3.connect(f'file:{cur.as_posix()}?mode=ro', uri=True)
        try:
            # まず、この真似が効いていることを確かめる。**両方PASSでは
            # 証拠にならない**ので、決まった名前への上書きが本当に弾かれる
            # ことを先に見る(§9.102)。
            probe = cur.with_suffix('.probe.tmp')
            probe.write_bytes(b'x')
            blocked = False
            try:
                from backend import atomic_io
                atomic_io.replace(probe, cur, budget_sec=0.2, label='probe')
            except PermissionError:
                blocked = True
            finally:
                probe.unlink(missing_ok=True)
            rec('（前提）開いている写しへの上書きは拒まれる', blocked)

            r9 = db_mirror.refresh_one(KEY, other)
            rec('開いている写しがあっても写し直せる', r9['updated'], r9['reason'])
            rec('開いたままの読み手は前の内容を読み続けられる',
                reader.execute('SELECT COUNT(*) FROM [仕掛]').fetchone()[0] == 1)
            newer = db_mirror.mirror_path(KEY)
            rec('新しい世代は別の名前になる', newer != cur, f'{cur.name} -> {newer.name}')
            rec('新しい世代には新しい内容が入る', len(read_rows(newer)) == 2)
            rec('掴まれている前の世代は消さずに残す', cur.exists(), str(cur))
        finally:
            reader.close()
            held.discard(str(cur))
        # 手を離せば、次の周回で片付く。
        db_mirror.refresh_one(KEY, other)
        rec('手を離した前の世代は次の周回で片付く', not cur.exists(), str(cur))
    finally:
        _os.replace, _os.unlink = _real_replace, _real_unlink

    # ---- 10) 世代を入れる前の写し・台帳をそのまま引き継ぐ ----
    # **引き継げないと、版を上げた瞬間に全データソースを写し直す**
    # (共有越しに数十MB × データソース数)。旧い台帳は印だけの平らな
    # 辞書で、写しは決まった名前(<キー>.sqlite3)に置かれていた。
    import json as _json
    OLD = 'LEGACY_MIRROR'
    legacy_file = (tmp / 'cache') / f'{OLD}.sqlite3'
    make_db(other, [('OLD1', 'p')])
    import shutil as _shutil
    _shutil.copyfile(other, legacy_file)
    st = other.stat()
    ledger = _json.loads((tmp / 'cache' / '_mirror.json').read_text(encoding='utf-8'))
    ledger[OLD] = {'source': str(other), 'size': st.st_size, 'mtime_ns': st.st_mtime_ns}
    (tmp / 'cache' / '_mirror.json').write_text(_json.dumps(ledger, ensure_ascii=False),
                                                encoding='utf-8')
    rec('旧い形の台帳でも写しを読む',
        pathlib.Path(db_mirror.read_path(OLD, other)) == legacy_file,
        str(db_mirror.read_path(OLD, other)))
    r10 = db_mirror.refresh_one(OLD, other)
    rec('旧い写しがあれば写し直さない', r10.get('skipped') is True, r10['reason'])
    # 一度でも写し直せば世代名へ移り、決まった名前のほうは片付けられる（元が変わったとき）。
    make_db(other, [('OLD1', 'p'), ('OLD2', 'q')])
    db_mirror.refresh_one(OLD, other)
    moved = db_mirror.mirror_path(OLD)
    rec('写し直すと世代名へ移る', '.g' in moved.name, moved.name)
    rec('決まった名前の写しは片付けられる', not legacy_file.exists(), str(legacy_file))
    # ---- §9.463 写しの新しさ（利用者の報告「再読み込み押しても最新版化されない」）----
    import threading as _th, time as _time
    NK = 'PROBE_NEW'
    nremote = tmp / 'NEW.sqlite3'
    make_db(nremote, [('N0', 'a')])
    _orig_targets, _orig_pcv = db_mirror.targets, db_access.path_config_value
    conf = {}
    db_mirror.targets = lambda: [(NK, nremote)]
    db_access.path_config_value = lambda k, d=None: conf.get(k, d)
    try:
        rec('写しの更新は既定で自動（auto）', db_mirror.update_mode() == 'auto', db_mirror.update_mode())
        # 並んで2本走っても、どちらも壊さない（背景の周回と「再読込」が重なる形）
        bad = 0
        for i in range(8):
            make_db(nremote, [(f'N{i}', 'a')])
            res = []
            ths = [_th.Thread(target=lambda: res.extend(db_mirror.refresh_all())) for _ in range(2)]
            [t.start() for t in ths]
            [t.join() for t in ths]
            # 1本ずつなので、先の1本が写し、後の1本は「変わっていない」で写さない（R2・R9）
            bad += sum(1 for r in res if not (r.get('updated') or r.get('skipped')))
            bad += 0 if sum(1 for r in res if r.get('updated')) == 1 else 1
            if read_rows(db_mirror.read_path(NK, nremote)) != [(f'N{i}', 'a')]:
                bad += 1
        rec('写し直しが2本重なっても失敗・古いままにならない（1本ずつ）', bad == 0, f'{bad}件')
        # 手動: 自分では写さず、新しい版があることだけ言う
        conf['db_mirror_update'] = 'manual'
        _time.sleep(1.05)
        make_db(nremote, [('NX', 'z')])
        db_mirror._cycle()
        info = db_mirror.source_info(NK)
        rec('手動のときは写さない（前の写しのまま）',
            read_rows(db_mirror.read_path(NK, nremote)) != [('NX', 'z')], str(read_rows(db_mirror.read_path(NK, nremote))))
        rec('手動のときは「新しい版あり」を言う', info.get('newer') is True and info.get('mode') == 'manual', str(info))
        rw = db_mirror.refresh_all()
        rec('再読込なら手動でも（変わった元を）写し、新しい版の印は消える',
            rw and rw[0].get('updated') and db_mirror.source_info(NK).get('newer') is False, str(rw[:1]))
        # 起動して最初の周回が済むまでは、読む側が待つ（前回の写しを出さない）
        conf['db_mirror_update'] = 'auto'
        _time.sleep(1.05)
        make_db(nremote, [('BOOT', 'b')])
        db_mirror._first.clear()
        fake = _th.Thread(target=lambda: _time.sleep(0.3)); fake.start()
        _orig_thread = db_mirror._thread
        db_mirror._thread = fake
        def first_pass():
            _time.sleep(0.2)
            db_mirror._cycle()
            db_mirror._first.set()
        _th.Thread(target=first_pass).start()
        got = read_rows(db_mirror.read_path(NK, nremote))
        db_mirror._thread = _orig_thread
        rec('起動して最初の周回が済むまで待ってから読む（古い写しを出さない）', got == [('BOOT', 'b')], str(got))
    finally:
        db_mirror.targets, db_access.path_config_value = _orig_targets, _orig_pcv
        db_mirror._first.clear()
    # ---- 11) 共有の写し方の約束（§9.582・docs/SHARED_READ.md）----
    from unittest import mock as _mock
    from backend import atomic_io as _aio
    CK = 'PROBE_CONTRACT'
    croot = tmp / 'share2'
    croot.mkdir()
    cremote = croot / 'SIKA.sqlite3'
    make_db(cremote, [('C1', 'a')])
    rec('（前提）約束の元を写せる', db_mirror.refresh_one(CK, cremote)['updated'])
    ccopy = db_mirror.mirror_path(CK)
    def _opened(*a, **k):
        raise AssertionError('共有を開いた')
    # R2: 変わっていない元は「再読込」でも開かない
    with _mock.patch.object(_aio, 'open_shared_read', side_effect=_opened):
        r11 = db_mirror.refresh_one(CK, cremote)
    rec('変わっていない元は再読込でも共有を開かない（R2）', r11.get('skipped') is True, r11['reason'])
    # R3: 公開の途中（.incoming）は開かない・5秒で確かめ直す
    make_db(cremote, [('C1', 'a'), ('C2', 'b')])
    mark = croot / f'.{cremote.name}.4242.incoming'
    mark.write_bytes(b'x')
    with _mock.patch.object(_aio, 'open_shared_read', side_effect=_opened):
        r12 = db_mirror.refresh_one(CK, cremote)
    rec('公開の途中（.incoming）は共有を開かず見送る（R3）', r12.get('busy') and not r12['updated'], r12['reason'])
    rec('見送ったら5秒で確かめ直す（R3）', db_mirror.next_wait_sec([r12]) == db_mirror.RETRY_AFTER_BUSY_SEC,
        f'{db_mirror.next_wait_sec([r12])}秒')
    mark.unlink()
    # R5: 写している間に書き手の印が出たら、その写しは使わない
    _real_copy = db_mirror._copy_shared
    def _copy_then_journal(remote, dst):
        _real_copy(remote, dst)
        (croot / f'{cremote.name}-journal').write_bytes(b'j')
    with _mock.patch.object(db_mirror, '_copy_shared', _copy_then_journal):
        r13 = db_mirror.refresh_one(CK, cremote)
    rec('写している間に書き手の印が出たら、その写しは使わない（R5）',
        r13.get('busy') and not r13['updated'] and db_mirror.mirror_path(CK) == ccopy, r13['reason'])
    (croot / f'{cremote.name}-journal').unlink()
    rec('印が消えたら次の回で写す', db_mirror.refresh_one(CK, cremote)['updated'])
    # R8: 背景の係が動いているときは、写しが無くても共有を直接読まない（Noneと理由）
    fresh = croot / 'FRESH.sqlite3'
    make_db(fresh, [('F1', 'x')])
    (croot / f'.{fresh.name}.1.incoming').write_bytes(b'x')
    db_mirror.refresh_one('PROBE_FRESH', fresh)
    alive = _th.Thread(target=lambda: _time.sleep(0.5)); alive.start()
    _orig_thread2 = db_mirror._thread
    db_mirror._thread = alive
    db_mirror._first.set()
    try:
        got = db_mirror.read_path('PROBE_FRESH', fresh)
    finally:
        db_mirror._thread = _orig_thread2
        db_mirror._first.clear()
        alive.join()
    rec('写しが無いとき共有を直接読む場所を返さない（R8）', got is None, str(got))
    txt = db_mirror.not_ready_text('PROBE_FRESH')
    rec('まだ写せていない理由を言う（R8）', '写せていません' in txt and '.incoming' in txt, txt)
    rec('まだ写せていないは 503・copying（画面は写し終えたら読み直す）',
        db_mirror.error_status(db_mirror.NotCopiedYet(txt)) == ({'kind': 'copying'}, 503)
        and db_mirror.error_status(ValueError('x'))[1] == 500)
    # R4: 置き換えを許す開き方（Windows の作り・Linux では open と同じ）
    import inspect as _insp
    src4 = _insp.getsource(_aio.open_shared_read)
    rec('写すときは置き換えを許す開き方で開く（R4）',
        '_SHARE_ALL' in src4 and 'CreateFile' in src4 and 'open_shared_read' in _insp.getsource(db_mirror._copy_shared))
    # 約束の文書（3つのリポジトリに同じ文）がこの実装の版を名乗る
    # ---- 状態の控え（§9.651）: Rust が読む1ファイル ----
    sp = db_mirror.state_path()
    sp.unlink(missing_ok=True)
    db_mirror._pub_cfg = None
    db_mirror.refresh_one(KEY, remote)
    rec('周回がまだ設定を読んでいないうちは控えを書かない（読み込み先の無い控えを出さない）', not sp.exists())
    db_mirror.publish(refresh=True)
    sdoc = json.loads(sp.read_text(encoding='utf-8')) if sp.exists() else {}
    rec('周回の頭で、設定・読み込み先・直近の結果を1ファイルへ控える',
        sdoc.get('version') == 1 and isinstance(sdoc.get('sources'), dict) and sdoc.get('mode') in ('auto', 'manual')
        and isinstance(sdoc.get('enabled'), bool) and isinstance(sdoc.get('intervalSec'), int)
        and KEY in sdoc.get('items', {}) and 'replaceStats' in sdoc, str(sorted(sdoc)))
    rec('控えの読み込み先は`DBS`の鍵と同じ', set(sdoc.get('sources', {})) == set(db_access.DBS), str(sorted(sdoc.get('sources', {}))))
    rec('控えの一時ファイルを残さない', not sp.with_name(sp.name + '.tmp').exists())
    doc = (ROOT / 'docs' / 'SHARED_READ.md').read_text(encoding='utf-8')
    rec('約束の文書がこの実装の版を名乗り、決まりを全部持つ',
        f'（第{db_mirror.CONTRACT_VERSION}版）' in doc.splitlines()[0]
        and all(f'| {r} |' in doc for r in [f'R{i}' for i in range(1, 10)] + ['W1', 'W2', 'W3']))
finally:
    db_mirror.cache_dir = _orig_cache
    import shutil
    shutil.rmtree(tmp, ignore_errors=True)

ng = [x for x in R if not x[1]]
print('\n=== SUMMARY ===')
print(f'{len(R)-len(ng)}/{len(R)} passed')
for n, _, d in ng:
    print(' -', n, d)
sys.exit(1 if ng else 0)
