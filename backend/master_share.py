"""master_share.py: master.sqlite3 を共有に置くときの書込サイクルの**呼び手**（§9.263→§9.674）。

書込サイクル（錠・取り直し・送り直し・押し出し・控え）は Rust が持つ（`desktop/core/src/master_cycle.rs`・
口は `/__core/master/*`＝`master_service.rs`・§9.673）。ここに残すのは次の3つだけ:

  - 共有に置いているかの見立て（`configure`・`is_shared`・`source_path`・`local_path`）——開くファイルを決めるのは Python の側
  - この端末の中の書込を1本にまとめる `_write_lock`（プロセス内の排他は Python の RLock）
  - 口を呼ぶ薄い呼び出し（`begin_write`→`_Cycle.end`・`status`・`startup`）

Rust を呼べない（道が無い・届かない）ときは、共有へ書けないので書込を断る（`MasterShareUnavailable`）。
**読みは写しで続けられる**ので、読む側はこのモジュールを呼ばない。

**既定は「共有に置いていなければ何もしない」。** 手元の `db/` に置いている端末の動きは1バイトも変わらない（§9.251）。
"""
import json
import threading
import time
from pathlib import Path

from . import core_call, paths
from .logging_setup import app_logger
from .quiet import quiet

# この段（Blueprint）の非GETはマスタを書きうる、という一覧（§9.263）。
# **載せ忘れると書込サイクルを通らない**ので、`tests/test_mastershare.py`が
# 「マスタへ書いているBlueprintが全部載っているか」を機械で数える
# （`access_mode._WRITE_ALLOWED_MODES`の宣言漏れを見張るのと同じ作法）。
WRITING_BLUEPRINTS = {'masters', 'path_config', 'master_tables', 'schedule', 'measurement'}

# 上の段に居るが**マスタは書かない**非GET（§9.267）。置き場を作る・
# config/local.json を書くのはファイルシステムへの操作で、master.sqlite3 は
# 1バイトも触らない。ここに載せないと、押すたびに共有のロックを取りに行き、
# **他の端末の保存を待たせる**（しかも押し直せる操作なので409が出やすい）。
# `access_mode._READ_ONLY_POST_ENDPOINTS` と同じ作法で、鍵は
# `Blueprint名.関数名`——**エンドポイントを別のBlueprintへ移すと黙って
# 意味が変わる**ので、移すときは必ずここも直す。
NON_MASTER_ENDPOINTS = {
    # ダッシュボードのパネルの数・列の札（§9.628）。数えるだけ（マスタは読むだけ）
    'masters.dashboard_query', 'masters.dashboard_fields',
    'path_config.storage_layout_prepare',
    'path_config.storage_layout_local_config',
}


class MasterLockHeld(Exception):
    def __init__(self, holder_login, holder_pc, remaining):
        self.holder_login = holder_login
        self.holder_pc = holder_pc
        self.remaining = remaining
        super().__init__(f'他の端末がマスタを更新中です（{holder_login or "不明"}／'
                         f'{holder_pc or "不明"}、あと約{remaining}秒）。')


class MasterShareUnavailable(Exception):
    """共有のマスタへ到達できない（または Rust を呼べない）。**読みは写しで続けられる**ので、書込のときだけ投げる。"""


class DoorUnreachable(MasterShareUnavailable):
    """口（Rust）へ届かない。起動の取り込みは Rust が起きるまで待ってやり直す（`startup()`）。"""


_state = {'shared': False, 'src': None, 'mirror': None, 'sent': False}
_lock = threading.RLock()
_write_lock = threading.RLock()   # この端末の中で書込を1本にまとめる


# ---- 共有かどうかの判定 --------------------------------------------------
def _mode_setting():
    """'auto'（既定）／'on'／'off'。パス設定マスタから読むが、**マスタ自身の
    置き場を決める設定なので鶏と卵**——`config/local.json` の
    `master_share_mode` だけで上書きできる。"""
    try:
        v = str(paths.setting('master_share_mode')[0] or '').strip().lower()   # 共有から渡された値も見る（§9.568）
    except Exception as _e:
        quiet('共有の設定を読めない（自動判定で続ける）',_e)
        v = ''
    return v if v in ('auto', 'on', 'off') else 'auto'


def _looks_shared(path):
    """置き場が共有か。**綴りとドライブ種別だけ**で決める（§9.262と同じ理由
    ——共有越しでは stat だけ失敗することがあり、確認そのものが失敗原因に
    なるのを避ける）。"""
    try:
        if paths.is_network_path(str(path)):
            return True
    except Exception as _e:
        quiet('置き場の種類を確かめられない（分からないものとして続ける）',_e)
    try:
        return bool(paths.cloud_sync_hint(Path(path)))
    except Exception as _e:
        quiet('置き場の種類を確かめられない（分からないものとして続ける）',_e)
        return False


def _mirror_of(src):
    """共有に置いたマスタなら手元の写しのパス、手元なら None。**見立てるだけ**（取り込まない）。"""
    mode = _mode_setting()
    if not ((mode == 'on') or (mode == 'auto' and _looks_shared(src))):
        return None
    return paths.work_dir() / 'master.local.sqlite3'


def local_path_of(master_path):
    """`configure()`が返すのと同じ「実際に開くファイル」を、**取り込みも状態の書き換えもせずに**答える。
    アプリの外（update.bat の片付け）から設定を読むための道——`configure()`を呼ぶと共有から写しを
    作り直してしまい、起動中のアプリの書込と競る（§9.497の追補3）。"""
    return _mirror_of(Path(master_path)) or Path(master_path)


def configure(master_path):
    """起動時に1回だけ呼ぶ。実際に開くべきパスを返す（共有なら手元の写し・そうでなければ渡されたパス）。

    **取り込みはしない**（Rust が起きるのは Python より後なので、最初の取り込みは`startup()`が受け持つ）。
    Rust へ共有の置き場を伝えるのは、最初に口を呼ぶとき（`_send()`）。
    """
    src = Path(master_path)
    mirror = _mirror_of(src)
    with _lock:
        _state['shared'] = mirror is not None
        _state['src'] = src
        _state['mirror'] = mirror
        _state['sent'] = False
    return mirror or src


def is_shared():
    with _lock:
        return bool(_state['shared'])


def source_path():
    with _lock:
        return _state['src']


def local_path():
    """実際に開くファイル。共有でなければ元のパスそのもの。"""
    with _lock:
        return _state['mirror'] if _state['shared'] else _state['src']


def writes_master(blueprint, method, endpoint=''):
    """このリクエストはマスタを書きうるか。**共有でなければ常にFalse**。（1リクエストごとに聞くので Rust へは往復しない。
    表は Rust の`master_lock::writes_master`と同じで、凍結した試験表（§9.670）に`test_mastershare`が合わせる）"""
    if not is_shared():
        return False
    if str(method or '').upper() == 'GET':
        return False
    if str(endpoint or '') in NON_MASTER_ENDPOINTS:
        return False
    return str(blueprint or '') in WRITING_BLUEPRINTS


# ---- 口を呼ぶ ------------------------------------------------------------
def _door(path, body=None, method='POST'):
    """口を呼んで答え（JSON）を返す。道が無い・届かない・JSON でないは`MasterShareUnavailable`。"""
    try:
        if method == 'GET':
            status, val = core_call.get_json(path)
        else:
            status, _h, raw = core_call.call('POST', path, body=json.dumps(body or {}, ensure_ascii=False).encode('utf-8'),
                                             headers={'Content-Type': 'application/json'})
            val = json.loads(raw.decode('utf-8'))
    except (core_call.CoreUnavailable, ValueError) as e:
        raise DoorUnreachable(f'共有マスタの口（Rust）を呼べません: {e}') from e
    if status != 200 or not isinstance(val, dict):
        raise MasterShareUnavailable(f'共有マスタの口の答えが読めません（{path}・{status}）')
    return val


def _send():
    """共有の置き場を Rust へ伝える（口を最初に呼ぶとき1回・`configure()`のたびに送り直す）。"""
    with _lock:
        if _state['sent'] or not _state['shared']:
            return
        body = {'src': str(_state['src']), 'mirror': str(_state['mirror'])}
    _door('/__core/master/configure', body)
    with _lock:
        _state['sent'] = True


def _raise(v):
    """口の失敗の答え → 例外（種類は Rust の`fail_json`）。"""
    kind = v.get('kind')
    if kind == 'held':
        raise MasterLockHeld(v.get('login', ''), v.get('pc', ''), v.get('remaining', 1))
    raise MasterShareUnavailable(str(v.get('text') or '共有のマスタを更新できませんでした。'))


def startup(wait_sec=30.0):
    """起動時の最初の取り込み（書き出せていない変更があれば先に送り直す）。**失敗しても起動は止めない**。
    Rust が答えられるようになってから呼ぶ——網では Python のほうが先に立つので、口へ届くまで`wait_sec`だけ待つ。"""
    if not is_shared():
        return False
    deadline = time.monotonic() + wait_sec
    while True:
        try:
            _send()
            v = _door('/__core/master/startup', {})
            if not v.get('ok'):
                _raise(v)
            return bool(v.get('pulled'))
        except DoorUnreachable as e:
            if time.monotonic() >= deadline:
                app_logger().warning('共有マスタを取り込めませんでした（写しで続けます）: %s', e)
                return False
            time.sleep(0.5)
        except Exception as e:
            # **共有へ届かなくても起動は止めない**——前に落とした写しがあればそれで読める（§9.89）。
            app_logger().warning('共有マスタを取り込めませんでした（写しで続けます）: %s', e)
            return False


def status():
    """画面へ出す状態。**読めなかったことを「共有していない」と混同しない。**"""
    with _lock:
        st = dict(_state)
    out = {'shared': bool(st['shared']), 'mode': _mode_setting(),
           'source': str(st['src'] or ''), 'mirror': str(st['mirror'] or ''), 'revision': 0}
    if st['shared']:
        try:
            _send()
            v = _door('/__core/master/status', method='GET')
            out['revision'] = v.get('revision', 0)
            out['lock'] = v.get('lock')
            out['pending'] = v.get('pending')
        except MasterShareUnavailable as e:
            out['error'] = str(e)
    return out


class _Cycle:
    """1回ぶんの書込サイクル（Rust の`begin`〜`end`の持ち主番号を持つだけ）。"""

    def __init__(self, cid, notice=''):
        self.cid = cid
        self.notice = notice        # 画面へ知らせる字（送り直した・控えへ逃がした・書き出せなかった）
        self.held = True

    def end(self, uid=''):
        """変わっていれば押し出す → 押し出したか。書き出せなかったら`notice`を書いて投げる。"""
        try:
            v = _door('/__core/master/end', {'id': self.cid, 'uid': uid})
        finally:
            self._unwind()
        if v.get('notice'):
            self.notice = v['notice']
        if not v.get('ok'):
            raise MasterShareUnavailable(str(v.get('text') or '共有のマスタへ書き出せませんでした。'))
        return bool(v.get('pushed'))

    def abort(self):
        try:
            if self.held:
                _door('/__core/master/abort', {'id': self.cid})
        except MasterShareUnavailable as e:
            quiet('書込サイクルを取り消せない（錠は期限で切れる）', e)
        finally:
            self._unwind()

    def _unwind(self):
        if self.held:
            self.held = False
            try:
                _write_lock.release()
            except RuntimeError:
                pass


def begin_write(login_id='', pc_name=''):
    """共有でなければ None。呼び出し側は None を「何もしなくてよい」と読む。"""
    if not is_shared():
        return None
    _write_lock.acquire()
    try:
        _send()
        v = _door('/__core/master/begin', {'login': login_id, 'pc': pc_name})
        if not v.get('ok'):
            _raise(v)
        return _Cycle(v['id'], v.get('notice') or '')
    except BaseException:
        _write_lock.release()
        raise
