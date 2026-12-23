"""schedule_sync.py: 終わるときの片付けを共有の予定の口（Rust）へ頼む（docs/SCHEDULE_MODE_DESIGN.md §4）。

共有の予定へ触るのは全部 Rust——錠・取り直し・版の確かめ・押し出し（`schedule_cycle.rs`）、見張り（`schedule_watcher.rs`）、
書込役（`schedule_owner.rs`）、実績を残す見回り（`schedule_keep.rs`）。**Python は共有の予定を読みも書きもしない**（§9.803）。
"""
import json

from . import core_call


class ScheduleUnavailableError(Exception):
 """共有の予定の口（Rust）を呼べない・答えが読めない。"""


def leave():
 """書込役をやめ、編集セッションを手放す（§9.301 ②）。戻り値は`{owner, sessions}`。"""
 return door('/__core/schedule/leave',{})


def door(path,body):
 """Rust の口を呼んで答え（JSON の辞書）を返す。道が無い・届かない・読めないは`ScheduleUnavailableError`。"""
 try:
  status,_h,raw=core_call.call('POST',path,body=json.dumps(body,ensure_ascii=False).encode('utf-8'),headers={'Content-Type':'application/json'},timeout=60.0)
  val=json.loads(raw.decode('utf-8'))
 except (core_call.CoreUnavailable,ValueError) as e:
  raise ScheduleUnavailableError(f'共有の予定の口（Rust）を呼べません: {e}') from e
 if status!=200 or not isinstance(val,dict):raise ScheduleUnavailableError(f'共有の予定の口の答えが読めません（{path}・{status}）')
 return val
