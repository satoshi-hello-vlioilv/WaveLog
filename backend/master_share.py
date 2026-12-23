"""master_share.py: master.sqlite3 を共有に置いているかの見立て（§9.263→§9.807）。

答えるのは2つだけ: **この端末が実際に開くファイル**（共有なら手元の写し）と、**共有に置いているか**。
書込サイクル（錠・取り直し・送り直し・押し出し）も、最初の取り込みも Rust が持つ（`desktop/core/src/master_write.rs`・
`master_cycle.rs`・`startup.rs`）。Python はマスタへ1行も書かない。

**既定は「共有に置いていなければ何もしない」。** 手元の `db/` に置いている端末の動きは1バイトも変わらない（§9.251）。
"""
import threading
from pathlib import Path

from . import paths
from .quiet import quiet

_state = {'shared': False, 'src': None}
_lock = threading.RLock()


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
    **取り込みはしない**（最初の取り込みは Rust の`startup.rs`）。"""
    src = Path(master_path)
    mirror = _mirror_of(src)
    with _lock:
        _state.update(shared=mirror is not None, src=src)
    return mirror or src


def is_shared():
    with _lock:
        return bool(_state['shared'])


def source_path():
    with _lock:
        return _state['src']
