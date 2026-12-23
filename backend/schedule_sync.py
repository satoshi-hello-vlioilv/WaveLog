"""schedule_sync.py: 共有の予定（schedule.sqlite3）を読む側の口の呼び手（docs/SCHEDULE_MODE_DESIGN.md §4）。

共有の予定へ触るのは全部 Rust——錠・取り直し・版の確かめ・押し出し（`schedule_cycle.rs`）、見張り（`schedule_watcher.rs`）、
書込役（`schedule_owner.rs`）、実績を残す見回り（`schedule_keep.rs`）。**Python から共有の予定へ書く道は無い**（§9.793）。
ここに残るのは、ダッシュボードなど Python の読む側が手元の写しを開く前に通す1回と、終わるときの片付けだけ。
"""
import json

from . import core_call
from .db_access import SCHEDULE_SHARE_PATH, SCHEDULE_CACHE_PATH


class ScheduleNotConfigured(Exception):
 """schedule_share_path未設定。スケジュール機能自体が無効。"""


class ScheduleUnavailableError(Exception):
 """共有ファイルの取得に失敗し、フォールバック用のローカルキャッシュも無い。"""


def _require_configured():
 if SCHEDULE_SHARE_PATH is None:
  raise ScheduleNotConfigured('schedule_share_pathが未設定のため、スケジュール機能は無効です。')
 return SCHEDULE_SHARE_PATH


def leave():
 """終わるときの片付け: 書込役をやめ、編集セッションを手放す（§9.301 ②・Rust の口）。戻り値は`{owner, sessions}`。"""
 return _door('/__core/schedule/leave',{})


# ========================================================================
# 手元の写し(§9.188)
# ========================================================================
# 読む先はいつも手元の写し。取り直すかの決め・取り直し・見張り（裏の周回・いま取り込む・状態）は Rust の1か所
# （`plan_prep`・`schedule_watcher`・§9.791）。ここは写しを開く前に口を1回通すだけ。


def share_state():
 """錠と見張りのいまの状態（失敗の報告に添える・§9.578）。画面が読む口と同じ答え。"""
 return {k:core_call.get_json(f'/api/schedule/{p}-status')[1] for k,p in (('lock','lock'),('watch','sync'))}


def fetch_snapshot(force=False):
 """手元の写しを使える形にして返す: (ローカルパス, stale: bool)。`force`なら共有から必ず取り直す。
 見張りが「最新」と言っているうちは共有へ触らない。取れなければ前の写し（stale=True）、それも無ければ
 ScheduleUnavailableError（§4.5）。"""
 out=_door('/__core/schedule/prepare',{'shared':str(_require_configured()),'cache':str(SCHEDULE_CACHE_PATH),'force':bool(force)})
 if not out.get('ok'):raise ScheduleUnavailableError(str(out.get('text') or '共有データを取得できませんでした。'))
 return SCHEDULE_CACHE_PATH,bool(out.get('stale'))


def _door(path,body):
 """Rust の口を呼んで答え（JSON）を返す。道が無い・届かない・JSON でないは`ScheduleUnavailableError`（呼び手は理由を画面へ出す）。"""
 try:
  status,_h,raw=core_call.call('POST',path,body=json.dumps(body,ensure_ascii=False).encode('utf-8'),headers={'Content-Type':'application/json'},timeout=60.0)
  val=json.loads(raw.decode('utf-8'))
 except (core_call.CoreUnavailable,ValueError) as e:
  raise ScheduleUnavailableError(f'共有の予定の口（Rust）を呼べません: {e}') from e
 if status!=200 or not isinstance(val,dict):
  raise ScheduleUnavailableError(f'共有の予定の口の答えが読めません（{path}・{status}）')
 return val
