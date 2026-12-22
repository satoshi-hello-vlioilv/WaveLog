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

**接続状況の画面が叩く5本（一覧・数え方・切断・取り消し・記録を消す）は Rust の`presence_admin.rs`**
（§9.788）。ここに残すのは、ハートビートが在席を書くための呼び手（置き場・版・間隔）と、
書込ガードが読む自分への切断の指示だけ。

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

import json
import threading
import time
from pathlib import Path

from . import core_call, desktop_shell, paths
from .changelog_data import APP_VERSION
from .logging_setup import app_logger
from .quiet import quiet

DIR_NAME = 'presence'
# 自分の在席を書き直す間隔。毎ハートビート（15秒）で共有へ書くと往復が増える。
WRITE_INTERVAL_SEC = 20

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


def shell_mark():
    """在席と記録へ書く「窓の版」（§9.552）。窓の外（開発・網）は空、窓の中は作ったコミットの
    短い形、コミットを名乗らない古い exe は`?`（窓の中なのは確か・版は分からない）。"""
    run = desktop_shell.running()
    if not run['kind']:
        return ''
    return desktop_shell.short(run['commit']) or '?'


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
            'version': str(APP_VERSION or ''), 'shell': shell_mark()}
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
            'version': str(APP_VERSION or ''), 'shell': shell_mark()}
    if now is not None:
        body['now'] = float(now)
    _door('/__core/presence/leave', body)


# ---- 切断 ----------------------------------------------------------------
def my_revocation(login_id, pc_name):
    """この端末に効いている切断の指示（無ければ None・Rust を呼べないときも None＝止めない）。"""
    r = _door('/__core/presence/revocation', {'login': str(login_id or ''), 'pc': str(pc_name or '')}, timeout=5.0)
    return (r or {}).get('revoked')
