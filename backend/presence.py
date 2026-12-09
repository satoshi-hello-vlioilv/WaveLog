"""presence.py: 誰がいま繋いでいるかを見える化し、切断できるようにする（§9.272）。

============================================================
なぜ要るか
------------------------------------------------------------
作業予定は**設備ごとの編集セッション**（§9.211 ②）を持ち、誰が編集中かが
画面に出て、必要なら奪える。マスタ側はそこが空いていた——書込サイクル
（§9.263）が**ファイルの壊れ方**は塞いでいるが、それは1リクエストぶんの
直列化であって、**人と人の衝突**は見えないままだった。2人が同じマスタを
開いて別々に直せば、後から保存したほうが黙って勝つ。

ここで足すのは「**誰が居るか**」と「**出てもらう**」の2つだけ。

置き方
------------------------------------------------------------
**端末ごとに1ファイル**（`presence/<端末キー>.json`）。1つのファイルを書くのは
いつも1台だけ、が**構造として**成り立つ（§9.258で測定データに対してやったのと
同じ理由）。全端末が1つのJSONを取り合う形にすると、在席を書くこと自体が
共有への競合になり、**競合を減らすために作った仕組みが競合を増やす**。

  <共有>\\presence\\
  ├─ <端末キー>.json          … その端末だけが書く（在席）
  └─ <端末キー>.revoke.json   … 切断の指示（管理する側が書き、対象が読む）

接続の記録（§9.513、利用者の指示「接続ユーザー、接続PC、接続時刻、接続時間、
接続したアプリのVER情報、ユーザー別累計接続回数などわかるように」「ユーザーが
古いバージョンで使用していないか、誰に新しいバージョンファイルを配布すれば
よいか判断する」）
------------------------------------------------------------
在席（上）は**いま**しか持たない（TTLの4倍で消える）。版の配布を決めるには
「**しばらく繋いでいない端末が、どの版のまま止まっているか**」が要るので、
端末ごとに**消えない記録**を1つ持つ。書くのは在席と同じく**その端末だけ**。

  <共有>\\presence\\history\\<端末キー>.json
     … 版・最初と最後に使った時刻・累計の接続回数と接続時間・使った版の履歴

**運用中の最新版は記録の中の最大の版**（`fleet_summary()`の1箇所）——
配布した版がどこまで届いているかを、この一覧だけで言えるようにする。

切断の意味
------------------------------------------------------------
別のPCのプロセスを外から殺すことはできないし、やるべきでもない
（書きかけの測定が消える）。**切断＝その端末を閲覧モードへ落とし、理由を
画面に出す**こと。書き込みは止まるが、開いている画面は消えない。

**冷却時間つき**（既定5分）。すぐ繋ぎ直せるなら切断の意味が無く、恒久的に
締め出すと**間違えたときに直せない**。時間で自然に解けるようにしてある。
============================================================
"""
from __future__ import annotations

import hashlib
import json
import re
import threading
import time
from datetime import datetime
from pathlib import Path

from . import core_call, desktop_shell, paths
from .changelog_data import APP_VERSION
from .db_access import DBS, connect
from .repositories.master_repo import ROLE_DEFAULT, ROLE_DEVELOPER
from .repositories.master_repo import registered_roles as _registered_roles
from .logging_setup import app_logger
from .quiet import quiet

DIR_NAME = 'presence'
SUFFIX = '.json'
REVOKE_SUFFIX = '.revoke.json'

# 在席とみなす時間。ハートビートは15秒間隔なので、数回落としても消えない長さ。
TTL_SEC = 75
# 自分の在席を書き直す間隔。毎ハートビート（15秒）で共有へ書くと往復が増える。
WRITE_INTERVAL_SEC = 20
# 切断されたあと、繋ぎ直せるようになるまで。
REVOKE_COOLDOWN_SEC = 300
# 接続の記録（§9.513）。在席の隣のフォルダに端末ごと1ファイル。
HISTORY_DIR = 'history'
# この版から版と記録を書く。これより前の版の端末は**版が空**で届く（画面は
# 「VER2.400.0より前」と言い、最新ではないと数える）。
HISTORY_SINCE = '2.400.0'
# 運用中の最新版の判定に数えない区分（§9.516、利用者の指示「運用中の最新版の判定は
# アクセス権限の『開発者』を除いた形にしたい」）。答えは`counts_for_latest()`。
LATEST_EXCLUDED_ROLES = (ROLE_DEVELOPER,)

_BAD_CHARS = set('<>:"/\\|?*')

_lock = threading.Lock()
# 書く側の状態（いまの接続・記録の控え・片付けた時刻）は Rust の1か所（`presence_write::Writer`・§9.676）。
# ここに残すのは同じ端末の中の書く間隔の下見だけ（共有へ書く往復を呼ぶ前に減らす）。
_state = {'wrote_at': 0.0}


# ---- 置き場 --------------------------------------------------------------
def presence_dir():
    """在席ファイルの置き場。→ (Path, どこから決まったか)

    **共有に置くのが本来の姿**（他の端末から見えないと意味が無い）。
    共有のマスタ・作業予定のどちらも無い端末では、**この端末だけ**が見える
    手元の置き場へ落とす——見えないことを黙るのではなく、そう名乗る。
    """
    try:
        from . import master_share
        if master_share.is_shared():
            src = master_share.source_path()
            if src is not None:
                return Path(src).parent / DIR_NAME, 'master'
    except Exception as _e:
        quiet('マスタ側の共有の置き場を引けない（次の候補を試す）',_e)
    try:
        from .db_access import SCHEDULE_SHARE_PATH
        if SCHEDULE_SHARE_PATH:
            return Path(SCHEDULE_SHARE_PATH).parent / DIR_NAME, 'schedule'
    except Exception as _e:
        quiet('作業予定側の共有の置き場を引けない（次の候補を試す）',_e)
    return paths.work_dir() / DIR_NAME, 'local'


def shared():
    """在席が他の端末から見えるか。"""
    return presence_dir()[1] != 'local'


# ---- 端末キー ------------------------------------------------------------
def terminal_key(login_id, pc_name):
    """(ログインID, PC名) -> ファイル名に使える1つの鍵。

    **落とすだけにしないこと**（§9.258の`records_dir_name`と同じ罠）——
    使えない文字を`_`へ潰すだけだと、別の人が同じファイルを書く形が作れる。
    落としたときだけ短い識別子を足す。
    """
    ident = f"{str(pc_name or '').strip()}@{str(login_id or '').strip()}"
    safe = ''.join(('_' if (ch in _BAD_CHARS or ord(ch) < 32) else ch) for ch in ident)
    safe = safe.rstrip(' .')
    if safe != ident or not safe:
        safe = (safe or 'x') + '-' + hashlib.sha1(ident.encode('utf-8')).hexdigest()[:6]
    return safe[:120]


def _entry_path(key):
    return presence_dir()[0] / f'{key}{SUFFIX}'


def _revoke_path(key):
    return presence_dir()[0] / f'{key}{REVOKE_SUFFIX}'


# ---- 読み書き ------------------------------------------------------------
def _read_json(path):
    try:
        data = json.loads(Path(path).read_text(encoding='utf-8'))
        return data if isinstance(data, dict) else None
    except Exception as _e:
        quiet('保存された値を読めない（既定で続ける）',_e)
        return None


def _door(path, body, timeout=10.0):
    """書く側は Rust の口（`/__core/presence/*`・§9.676）。答えの JSON（書けなかった・道が無いときは None）。

    置き場・版・窓の版は**呼ぶ側のここで決めて毎回渡す**（設定の読み出しは Python が持つ）。
    Rust を呼べない使い方（単発のスクリプト・純粋な網）では何も書かない——在席は運用のための副産物。"""
    if not core_call.has_road():
        return None
    try:
        status, _h, raw = core_call.call(
            'POST', path, body=json.dumps(dict(body, dir=str(presence_dir()[0])), ensure_ascii=False).encode('utf-8'),
            headers={'Content-Type': 'application/json'}, timeout=timeout)
        return json.loads(raw.decode('utf-8')) if status == 200 else None
    except (core_call.CoreUnavailable, ValueError) as e:
        app_logger().debug('在席の口を呼べませんでした: %s', e)
        return None


def _age_sec(entry):
    try:
        return max(0.0, (datetime.now() - datetime.fromisoformat(entry['at'])).total_seconds())
    except Exception as _e:
        quiet('日時として読めない（無いものとして続ける）',_e)
        return None


# ---- 版 --------------------------------------------------------------------
def app_version():
    """この端末で動いているアプリの版。"""
    return str(APP_VERSION or '')


def version_key(v):
    """版の並べ方（`2.10.0` > `2.9.3`。文字の順で比べない）。空は最も古い。"""
    return tuple(int(x) for x in re.findall(r'\d+', str(v or '')))


def shell_mark():
    """在席と記録へ書く「窓の版」（§9.552）。窓の外（開発・網）は空、窓の中は作ったコミットの
    短い形、コミットを名乗らない古い exe は`?`（窓の中なのは確か・版は分からない）。"""
    run = desktop_shell.running()
    if not run['kind']:
        return ''
    return desktop_shell.short(run['commit']) or '?'


# ---- 接続の記録（§9.513） ---------------------------------------------------
def _history_path(key):
    return presence_dir()[0] / HISTORY_DIR / f'{key}{SUFFIX}'


def history_entries():
    """これまでに繋いだ端末の記録（読めなければNone）。"""
    d = presence_dir()[0] / HISTORY_DIR
    try:
        if not d.exists():
            return []
        names = sorted(d.glob('*' + SUFFIX))
    except Exception as _e:
        quiet('接続の記録を辿れない（読めなかったので「記録が無い」とは言わない）',_e)
        return None
    out = []
    for p in names:
        h = _read_json(p)
        if not h:
            continue
        out.append({'key': str(h.get('key') or p.stem), 'login': str(h.get('login') or ''),
                    'pc': str(h.get('pc') or ''), 'version': str(h.get('version') or ''),
                    'firstAt': str(h.get('firstAt') or ''), 'lastAt': str(h.get('lastAt') or ''),
                    'sessionAt': str(h.get('sessionAt') or ''),
                    'sessions': int(h.get('sessions') or 0), 'totalSec': int(h.get('totalSec') or 0),
                    'versions': dict(h.get('versions') or {}), 'shell': str(h.get('shell') or '')})
    return out


def forget_history(key):
    """使わなくなった端末の記録を消す（§9.513）。権限の判定はルートがする。消したか→bool。"""
    r = _door('/__core/presence/forget', {'key': str(key)})
    return bool(r and r.get('removed'))


def counts_for_latest(role):
    """その区分の端末を「運用中の最新版」の判定に数えるか（§9.516）。**ここ1箇所**。

    開発者の端末は**まだ配っていない版**を動かすので数えない（数えると、試しに
    動かしただけの版が接続状況の「運用中の最新版」になり、全端末が「要更新」に見える）。区分が分からない（`None`・
    マスタを読めなかった）ときは数える——数えないほうへ倒すと、配った版まで消える。"""
    return role not in LATEST_EXCLUDED_ROLES


def latest_version(terminals, roles=None):
    """運用中の最新版＝**数える区分の端末の版の最大**（§9.515・§9.516）。

    `terminals`は`key`と`version`を持つ並び、`roles`は key→登録上の区分。
    答えはここ1箇所——接続状況の一覧（`fleet_summary()`）が読む。【§9.610】古い版の端末への
    知らせ（`version_notice()`）は外した——知らせるのは推奨の更新の札があるときだけ（`app_update.notice_of()`）。"""
    roles = roles or {}
    return max((str(t.get('version')) for t in terminals or []
                if t.get('version') and counts_for_latest(roles.get(t.get('key')))),
               key=version_key, default='')


def registered_roles(items):
    """端末ごとの**登録上の**区分（§9.516）。key→区分、マスタを読めなければNone。

    在席に書かれた区分は端末の自己申告なので使わない（マスタが正・§9.272）。
    表は1回だけ読む（`master_repo.registered_roles()`）。"""
    items = [t for t in (items or []) if t.get('key')]

    def pair(t):
        return (str(t.get('login') or ''), str(t.get('pc') or ''))
    try:
        c = connect(DBS['MASTER']['path'], True)
        try:
            got = _registered_roles(c, {pair(t) for t in items})
        finally:
            c.close()   # `with connect()`は閉じない（§9.270）
    except Exception as _e:
        quiet('区分を引けない（開発者を見分けられないので、全部の端末を数える）', _e)
        return None
    return {str(t['key']): got.get(pair(t), ROLE_DEFAULT) for t in items}


def behind_release(want, online=None, history=None, roles=None):
    """配る版（`want`）と違う版で動いている端末の数（§9.609）。版の管理の②が「古い版の PC N台」と言う。

    数えるのは`counts_for_latest()`の区分だけ（開発者の端末は配る前の版を試すので数えない・§9.516）。
    端末ごとに**いま動いている版**（在席があれば在席・無ければ記録の最後）で比べる。→ {behind, total}。"""
    if not want:
        return {'behind': 0, 'total': 0}
    by = {str(h.get('key')): str(h.get('version') or '') for h in (history or []) if h.get('key')}
    for o in online or []:
        if o.get('key') and o.get('version'):
            by[str(o['key'])] = str(o['version'])
    roles = roles or {}
    counted = {k: v for k, v in by.items() if counts_for_latest(roles.get(k))}
    return {'behind': sum(1 for v in counted.values() if v != str(want)), 'total': len(counted)}


def release_spread(want):
    """`behind_release()`を在席と記録から数える（読めなければ None・画面は台数を出さない）。"""
    online, history = entries(), history_entries()
    if online is None and history is None:
        return None
    seen = (online or []) + (history or [])
    return behind_release(want, online, history, registered_roles(seen))


def fleet_summary(online, history, my_version, roles=None, my_key='', placed_shell=''):
    """接続中と記録を合わせて「版の配布」の答えを作る。**ここ1箇所**（§9.163）。

    ・運用中の最新版＝`latest_version()`（**数える区分**の端末の版の最大・§9.516）
    ・数えない区分の端末（開発者）は`counted=False`で、**要更新にも最新にも数えない**
    ・版が空＝**記録を書かない古い版**（§9.513より前）なので、最新ではないと数える
    ・利用者ごと＝ログインIDでまとめる（1人が複数のPCを使うことがある）
    ・窓（exe）が配ってある exe（`placed_shell`＝短いコミット）と違う端末も要更新（§9.552。
      理由は`shellOutdated`）。窓の版が分からない（空・`?`）端末と、配布の名乗りが無いときは比べない
    """
    online = list(online or [])
    history = list(history or [])
    roles = roles or {}
    latest = latest_version(online + history + [{'key': my_key, 'version': my_version}], roles)
    lk = version_key(latest)
    by = {h['key']: dict(h, online=False) for h in history}
    for o in online:
        t = by.setdefault(o['key'], {'key': o['key'], 'login': o.get('login', ''), 'pc': o.get('pc', ''),
                                     'version': '', 'firstAt': '', 'lastAt': o.get('at', ''),
                                     'sessionAt': o.get('since', ''), 'sessions': 0, 'totalSec': 0,
                                     'versions': {}})
        t['online'] = True
        # いま動いている版は在席のほうが新しい（記録は最大60秒遅れる）
        if o.get('version'):
            t['version'] = o['version']
        if o.get('shell'):
            t['shell'] = o['shell']
    terms = []
    for t in by.values():
        t['role'] = roles.get(t['key']) or ''
        t['counted'] = counts_for_latest(roles.get(t['key']))
        sh = str(t.get('shell') or '')
        t['shell'] = sh
        t['shellOutdated'] = t['counted'] and bool(placed_shell) and sh not in ('', '?') and sh != placed_shell
        t['outdated'] = t['counted'] and ((bool(latest) and version_key(t.get('version')) < lk) or t['shellOutdated'])
        terms.append(t)
    # **古い版が先**・その中は最後に使った順（配る相手から読めるように）
    terms.sort(key=lambda t: t.get('lastAt') or '', reverse=True)
    terms.sort(key=lambda t: not t['outdated'])
    users = {}
    for t in terms:
        u = users.setdefault(t.get('login') or '', {'login': t.get('login') or '', 'terminals': 0, 'pcs': [],
                                                    'sessions': 0, 'totalSec': 0, 'lastAt': '',
                                                    'versions': [], 'online': False, 'outdated': False,
                                                    'counted': False})
        u['terminals'] += 1
        u['pcs'].append(t.get('pc') or '')
        u['sessions'] += int(t.get('sessions') or 0)
        u['totalSec'] += int(t.get('totalSec') or 0)
        u['lastAt'] = max(u['lastAt'], t.get('lastAt') or '')
        v = t.get('version') or ''
        if v not in u['versions']:
            u['versions'].append(v)
        u['online'] = u['online'] or bool(t.get('online'))
        u['outdated'] = u['outdated'] or bool(t.get('outdated'))
        u['counted'] = u['counted'] or bool(t.get('counted'))
    ul = sorted(users.values(), key=lambda u: u['lastAt'], reverse=True)
    ul.sort(key=lambda u: not u['outdated'])
    for u in ul:
        u['versions'].sort(key=version_key, reverse=True)
    return {'latestVersion': latest, 'myVersion': my_version, 'recordingSince': HISTORY_SINCE,
            'placedShell': placed_shell,
            # 判定に数えない区分（画面は「開発者の端末を除く」と出どころを言う）
            'excludedRoles': list(LATEST_EXCLUDED_ROLES),
            'terminals': terms, 'users': ul,
            'counts': {'terminals': len(terms), 'users': len(ul),
                       'online': sum(1 for t in terms if t.get('online')),
                       'outdated': sum(1 for t in terms if t['outdated']),
                       'outdatedOnline': sum(1 for t in terms if t['outdated'] and t.get('online'))}}


def touch(login_id, pc_name, mode='', role='', view='', force=False, now=None):
    """自分の在席を書く。ハートビートから呼ぶ。→ 書いたか。

    **間隔を空ける**（既定20秒）——15秒ごとに共有へ書くと、在席を出すこと
    自体が共有への往復になる。`force=True`は画面を切り替えた直後など、
    すぐ反映したいときだけ。接続の判定・記録・片付けは Rust（§9.676）。
    `now`（秒）は網が時刻を固定するための指定。"""
    t = time.time()
    with _lock:
        if not force and (t - _state['wrote_at']) < WRITE_INTERVAL_SEC:
            return False
        _state['wrote_at'] = t
    body = {'login': str(login_id or ''), 'pc': str(pc_name or ''), 'mode': str(mode or ''),
            'role': str(role or ''), 'view': str(view or ''), 'force': bool(force),
            'version': app_version(), 'shell': shell_mark()}
    if now is not None:
        body['now'] = float(now)
    r = _door('/__core/presence/touch', body)
    return bool(r and r.get('wrote'))


_writer = {'busy': False}


def touch_async(login_id, pc_name, mode='', role='', view=''):
    """在席を**裏で**書く。ハートビートはこれを呼ぶ。

    共有が遅いときに、在席を書くことがハートビートを待たせては本末転倒
    （ハートビートはアプリの生存そのものを支えている・§9.98）。
    **同時に1本だけ**走らせ、走っている間の依頼は捨てる（次の15秒後に来る）。
    """
    now = time.time()
    with _lock:
        if _writer['busy'] or (now - _state['wrote_at']) < WRITE_INTERVAL_SEC:
            return False
        _writer['busy'] = True

    def run():
        try:
            touch(login_id, pc_name, mode, role, view, force=True)
        except Exception as e:
            app_logger().debug('在席を書けませんでした: %s', e)
        finally:
            with _lock:
                _writer['busy'] = False
    threading.Thread(target=run, name='presence', daemon=True).start()
    return True


def leave(login_id, pc_name, now=None):
    """自分の在席を消す（タブを閉じたとき）。消せなくてもTTLで消える。

    接続の記録には**終わりまでの接続時間**を書き足し、次に繋いだときは
    新しい接続として数える（§9.513・Rust が持つ）。"""
    body = {'login': str(login_id or ''), 'pc': str(pc_name or ''),
            'version': app_version(), 'shell': shell_mark()}
    if now is not None:
        body['now'] = float(now)
    _door('/__core/presence/leave', body)


def _since_sec(since):
    if not since:
        return None
    try:
        return max(0, int((datetime.now() - datetime.fromisoformat(str(since))).total_seconds()))
    except Exception as _e:
        quiet('接続した時刻を読めない（接続時間は出さない）',_e)
        return None


def entries():
    """いま繋いでいる端末の一覧（新しい順）。

    **読めなかったことを「誰も居ない」と言わない**——呼び出し側が
    区別できるよう、置き場が読めなければ例外ではなくNoneを返す。
    """
    d, _ = presence_dir()
    try:
        names = sorted(d.glob('*' + SUFFIX))
    except Exception as _e:
        quiet('在席ファイルの一覧を辿れない（読めなかったので「誰も居ない」とは言わない）',_e)
        return None
    out = []
    for p in names:
        if p.name.endswith(REVOKE_SUFFIX):
            continue
        entry = _read_json(p)
        if not entry:
            continue
        age = _age_sec(entry)
        if age is None or age > TTL_SEC:
            continue
        rev = revocation(entry.get('key') or p.stem)
        out.append({'key': entry.get('key') or p.stem,
                    'login': str(entry.get('login') or ''),
                    'pc': str(entry.get('pc') or ''),
                    'mode': str(entry.get('mode') or ''),
                    'role': str(entry.get('role') or ''),
                    'view': str(entry.get('view') or ''),
                    'at': str(entry.get('at') or ''),
                    # 版と接続した時刻（§9.513）。**古い版は書かない**ので空のまま運ぶ
                    'version': str(entry.get('version') or ''),
                    'shell': str(entry.get('shell') or ''),
                    'since': str(entry.get('since') or ''),
                    'durationSec': _since_sec(entry.get('since')),
                    'idleSec': int(age),
                    'revoked': rev})
    out.sort(key=lambda x: x['at'], reverse=True)
    return out


# ---- 切断 ----------------------------------------------------------------
def revocation(key):
    """その端末に効いている切断の指示（無ければNone）。冷却が切れたら効かない。"""
    data = _read_json(_revoke_path(key))
    if not data:
        return None
    age = _age_sec(data)
    if age is None or age > REVOKE_COOLDOWN_SEC:
        return None
    return {'by': str(data.get('by') or ''), 'byPc': str(data.get('byPc') or ''),
            'reason': str(data.get('reason') or ''), 'at': str(data.get('at') or ''),
            'remainingSec': max(0, int(REVOKE_COOLDOWN_SEC - age))}


def disconnect(key, by_login='', by_pc='', reason='', now=None):
    """対象の端末を切断する。**権限の判定はここではしない**（呼ぶ側＝ルートが
    `master_repo.role_can()`の1箇所で判定する）。書けたか→bool。"""
    body = {'key': str(key), 'by': str(by_login or ''), 'byPc': str(by_pc or ''), 'reason': str(reason or '')}
    if now is not None:
        body['now'] = float(now)
    r = _door('/__core/presence/disconnect', body)
    return bool(r and r.get('wrote'))


def clear_revocation(key):
    """切断を解く（本人の再接続・管理する側の取り消し、どちらも同じ）。"""
    _door('/__core/presence/clear', {'key': str(key)})


def my_revocation(login_id, pc_name):
    return revocation(terminal_key(login_id, pc_name))
