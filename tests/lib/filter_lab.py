"""filter_lab.py: 一覧の絞り込みを製品の Rust で組み、一時の表に当てる（§9.799）。

WHERE を組むのは `filter_sql.rs`、数の読み方などの SQL の関数は `sqlfn.rs`。どちらも製品と同じ物を `core_ask` で聞く。
"""
import json

from core_ask import ask

DAY = '2026-10-16'   # 「N日以内」の基準の日（ここの網は日付の条件を使わない。使う網は試験表 `filter_sql`）


def picked(db, table, column, columns, filters, q=''):
    """絞った行の1列の値（書いた順）。`filters`＝画面から来る条件の並び。"""
    parts, params = ask('filter_sql', 'search_filter_where', list(columns), q, json.dumps(filters), DAY, {})
    where = ' WHERE ' + ' AND '.join(parts) if parts else ''
    return ask('sql', 'rows', str(db), f'SELECT [{column}] FROM [{table}]{where} ORDER BY rowid', params)
