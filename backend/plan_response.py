"""予定の応答（GET /api/schedule/plan）を組み立てる**純粋な部分**（P5(ac)・§9.712）。

共有の読み出し・実績を予定へ残す書込・端末の権限は呼び手（Rust の`plan_service.rs`）が済ませ、
その答えをここへ渡す。ここは**何も読まない・書かない**（Rust の `plan_response.rs` と同じ手順で答える）。
"""
from . import schedule_calc
from .repositories.master_repo import RUN_MODES

STALE_WARNING = 'スケジュールデータの取得に失敗したため、直前のローカルキャッシュを表示しています。'
TIMES_DENIED = ('この端末では実際の時刻を入れられません。アクセス権限マスタで「スケジュール可否」を可にするか、'
                '「現場段取り」でこの設備を持たせると入れられます（スケジュールモードの端末なら入れられます）。')
MAX_HISTORY_HOURS = 24.0 * 90


def history_hours_arg(raw):
    """`history_hours` の問い合わせ値。送られていない・読めないときは既定（読めない値は無視する）。"""
    hours = schedule_calc.DEFAULT_HISTORY_HOURS
    if raw is not None:
        try:
            hours = max(0.0, min(float(raw), MAX_HISTORY_HOURS))
        except (TypeError, ValueError):
            pass
    return hours


def sync_mode_of(raw):
    """元データが変わったときの扱い。知らない値は既定（自動）へ倒す。"""
    v = str(raw or '').strip().lower()
    return v if v in ('auto', 'confirm') else 'auto'


def payload(equipment, result, history, history_hours, revision, stale, persist_note, lot_warning,
            finish_columns, lot_conf, sync_raw, times_ok, timings, total_ms):
    """応答の本体。`timings` は呼び手が読んだ内訳（ここで結果の内訳・合計・行数を足す）。"""
    warnings = [w for w in list(result.get('warnings') or []) + [lot_warning] if w]
    if stale:
        warnings.append(STALE_WARNING)
    if persist_note:
        warnings.append(persist_note)
    actual_columns = list(finish_columns)
    for e in (result.get('entries') or []):
        for k in (e.get('actualSource') or {}):
            if k not in actual_columns:
                actual_columns.append(k)
    timings = dict(timings)
    timings.update(result.get('timings') or {})
    timings['total'] = round(total_ms, 1)
    timings['rowCount'] = len(result['entries'])
    return dict(
        ok=True, configured=True, equipment=equipment, entries=result['entries'], anchor=result.get('anchor'),
        anchorRounded=result.get('anchorRounded'), revision=revision, loadFactor=result.get('loadFactor'),
        historyHours=(result.get('historyHours') if history is not None else history_hours),
        historyKey=result.get('historyKey'), historyFrom=result.get('historyFrom'),
        actualColumns=actual_columns, lotIdentity=lot_conf,
        historyModes=schedule_calc.HISTORY_MODES, historyGroups=schedule_calc.HISTORY_GROUPS,
        historyDefault=schedule_calc.HISTORY_DEFAULT, sourceSyncMode=sync_mode_of(sync_raw),
        canEnterTimes=times_ok, timesDenied='' if times_ok else TIMES_DENIED,
        runMode=result.get('runMode'), strictTop=result.get('strictTop'),
        canSetRunMode=times_ok, runModes=[{'key': k, 'label': l, 'note': n} for k, l, n in RUN_MODES],
        warnings=warnings, timings=timings)
